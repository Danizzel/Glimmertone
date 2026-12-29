//! Aufzählung, Auswahl und Fähigkeiten von Windows-Ausgabegeräten.

use wasapi::{CapabilityProbe, Device, DeviceEnumerator, DeviceState, Direction};

use crate::com::ComGuard;
use crate::error::{AudioError, is_not_found};
use crate::format::{SampleFormat, StreamFormat, parse_wave_format};

/// Auswahl des Zielgeräts für Loopback oder Wiedergabe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceChoice {
    Default,
    Id(String),
}

/// Beschreibung eines aktiven Windows-Ausgabegeräts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Im Exclusive Mode unterstütztes Stereo-Format eines Geräts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SupportedFormat {
    pub rate: u32,
    pub format: SampleFormat,
}

/// Übliche Abtastraten für die Exclusive-Prüfung.
const PROBE_RATES: &[u32] = &[32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000];

/// Listet alle aktiven Windows-Ausgabegeräte auf.
pub fn output_devices() -> Result<Vec<DeviceInfo>, AudioError> {
    let _com = ComGuard::new()?;
    let enumerator =
        DeviceEnumerator::new().map_err(|err| AudioError::from_wasapi("Geräte-Enumerator öffnen", err))?;

    let default_id = default_render_id(&enumerator);
    let collection = enumerator
        .get_device_collection(Direction::Render)
        .map_err(|err| AudioError::from_wasapi("Ausgabegeräte auflisten", err))?;

    let mut result = Vec::new();
    for entry in &collection {
        let device = entry.map_err(|err| AudioError::from_wasapi("Ausgabegerät lesen", err))?;
        result.push(device_info(&device, default_id.as_deref())?);
    }
    Ok(result)
}

/// Sucht ein aktives Ausgabegerät anhand der vollständigen ID oder eines Namensteils (ohne Groß-/Kleinschreibung).
pub fn find_output_device(query: &str) -> Result<DeviceInfo, AudioError> {
    let devices = output_devices()?;
    if let Some(exact) = devices.iter().find(|d| d.id == query || d.name.eq_ignore_ascii_case(query)) {
        return Ok(exact.clone());
    }
    let needle = query.to_lowercase();
    let mut matches = devices.into_iter().filter(|d| d.name.to_lowercase().contains(&needle));
    match (matches.next(), matches.next()) {
        (None, _) => Err(AudioError::DeviceNotFound(format!("kein Gerät passt zu „{query}“"))),
        (Some(single), None) => Ok(single),
        (Some(first), Some(second)) => {
            let mut names = vec![first.name, second.name];
            names.extend(matches.map(|d| d.name));
            Err(AudioError::InvalidArgument(format!("„{query}“ ist mehrdeutig: {}", names.join(", "))))
        }
    }
}

/// Liest das aktuelle Shared-Mischformat eines Ausgabegeräts.
pub fn device_mix_format(choice: &DeviceChoice) -> Result<(DeviceInfo, StreamFormat), AudioError> {
    let _com = ComGuard::new()?;
    let enumerator =
        DeviceEnumerator::new().map_err(|err| AudioError::from_wasapi("Geräte-Enumerator öffnen", err))?;
    let (device, info) = resolve_render_device(&enumerator, choice)?;
    let client =
        device.get_iaudioclient().map_err(|err| AudioError::from_wasapi("Audioclient aktivieren", err))?;
    let wave_fmt = client.get_mixformat().map_err(|err| AudioError::from_wasapi("Mischformat lesen", err))?;
    let parsed = parse_wave_format(&wave_fmt)?;
    Ok((info, parsed.stream_format()))
}

/// Ermittelt die vom Gerät im Exclusive Mode unterstützten Stereo-Formate.
///
/// Nutzt `wasapi::CapabilityProbe`, sodass nur Raten innerhalb deklarierter Treibergrenzen
/// abgefragt werden und Kanalmasken wiederverwendet werden.
pub fn supported_exclusive_formats(device_id: &str) -> Result<Vec<SupportedFormat>, AudioError> {
    let _com = ComGuard::new()?;
    let enumerator =
        DeviceEnumerator::new().map_err(|err| AudioError::from_wasapi("Geräte-Enumerator öffnen", err))?;
    let (device, _) = resolve_render_device(&enumerator, &DeviceChoice::Id(device_id.to_owned()))?;
    let mut probe = CapabilityProbe::new(&device)
        .map_err(|err| AudioError::from_wasapi("Exclusive-Formate prüfen", err))?;

    let mut supported = Vec::new();
    for &rate in PROBE_RATES {
        for wave_fmt in probe.supported_formats(rate as usize, 2) {
            if let Ok(parsed) = parse_wave_format(&wave_fmt) {
                let entry = SupportedFormat { rate: parsed.rate, format: parsed.sample };
                if !supported.contains(&entry) {
                    supported.push(entry);
                }
            }
        }
    }
    supported.sort();
    Ok(supported)
}

pub(crate) fn default_render_id(enumerator: &DeviceEnumerator) -> Option<String> {
    enumerator.get_default_device(Direction::Render).ok().and_then(|d| d.get_id().ok())
}

pub(crate) fn device_info(device: &Device, default_id: Option<&str>) -> Result<DeviceInfo, AudioError> {
    let id = device.get_id().map_err(|err| AudioError::from_wasapi("Geräte-ID lesen", err))?;
    let name = device.get_friendlyname().unwrap_or_else(|_| id.clone());
    let is_default = default_id == Some(id.as_str());
    Ok(DeviceInfo { id, name, is_default })
}

pub(crate) fn resolve_render_device(
    enumerator: &DeviceEnumerator,
    choice: &DeviceChoice,
) -> Result<(Device, DeviceInfo), AudioError> {
    let default_id = default_render_id(enumerator);
    let device = match choice {
        DeviceChoice::Default => enumerator.get_default_device(Direction::Render).map_err(|err| {
            if is_not_found(&err) {
                AudioError::DeviceNotFound("Kein Standard-Ausgabegerät aktiv".to_owned())
            } else {
                AudioError::from_wasapi("Standard-Ausgabegerät öffnen", err)
            }
        })?,
        DeviceChoice::Id(id) => {
            let dev = enumerator.get_device(id).map_err(|err| {
                if is_not_found(&err) {
                    AudioError::DeviceNotFound(id.clone())
                } else {
                    AudioError::from_wasapi("Ausgabegerät öffnen", err)
                }
            })?;
            if dev.get_direction() != Direction::Render {
                return Err(AudioError::InvalidArgument(format!("Gerät {id} ist kein Ausgabegerät")));
            }
            let state = dev.get_state().map_err(|err| AudioError::from_wasapi("Gerätestatus prüfen", err))?;
            if state != DeviceState::Active {
                return Err(AudioError::DeviceNotFound(format!("Gerät {id} ist nicht aktiv ({state})")));
            }
            dev
        }
    };
    let info = device_info(&device, default_id.as_deref())?;
    Ok((device, info))
}
