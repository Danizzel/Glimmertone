//! Einstellungen in `%APPDATA%\Glimmertone\einstellungen.toml`.

use std::{
    collections::BTreeMap,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{Mode, Param};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(rename = "modus")]
    pub mode: String,
    #[serde(rename = "gluehen")]
    pub bloom: f32,
    /// Stärke des Covers hinter Modi, die Platz dafür lassen.
    #[serde(rename = "hintergrund")]
    pub backdrop: f32,
    /// Hellste Stelle in HDR als Anteil dessen, was der Monitor kann.
    #[serde(rename = "hdr-spitze")]
    pub hdr_peak: f32,
    /// Beschriftung dauerhaft zeigen.
    #[serde(rename = "beschriftung")]
    pub labels: bool,
    /// Titel und Cover bei Songwechsel zeigen.
    #[serde(rename = "titel")]
    pub titles: bool,
    /// Von selbst zum nächsten Modus wechseln.
    #[serde(rename = "automatik")]
    pub auto: bool,
    #[serde(rename = "automatik-sekunden")]
    pub auto_seconds: f32,
    /// Palette je Modus, wenn sie vom Standard des Modus abweicht.
    #[serde(rename = "paletten")]
    pub palettes: BTreeMap<String, String>,
    #[serde(rename = "fenster")]
    pub window: WindowSettings,
    #[serde(rename = "desktop")]
    pub desktop: DesktopSettings,
    #[serde(rename = "ton")]
    pub sound: SoundSettings,
    /// Regler je Modus.
    #[serde(rename = "regler")]
    pub params: BTreeMap<String, BTreeMap<String, f32>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    /// Kennung des Ausgabegeräts, sonst gilt das Standardgerät von Windows.
    #[serde(rename = "geraet", skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// So viele Millisekunden kommt das Bild später, je Gerät. Funkkopfhörer brauchen am meisten.
    #[serde(rename = "versatz-ms")]
    pub delay_ms: BTreeMap<String, f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    #[serde(rename = "vollbild")]
    pub fullscreen: bool,
    #[serde(rename = "monitor", skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    #[serde(rename = "lage", skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    #[serde(rename = "groesse")]
    pub size: [u32; 2],
}

/// Die Szene auf dem Desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    #[serde(rename = "an")]
    pub on: bool,
    #[serde(rename = "szene", skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// So stark wird der Desktop rund um das Licht dunkler.
    #[serde(rename = "abdunkeln")]
    pub shade: f32,
    #[serde(rename = "lage", skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    #[serde(rename = "groesse", skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 2]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: String::new(),
            bloom: 0.8,
            backdrop: 0.5,
            hdr_peak: 1.0,
            labels: false,
            titles: true,
            auto: false,
            auto_seconds: 60.0,
            palettes: BTreeMap::new(),
            window: WindowSettings::default(),
            desktop: DesktopSettings::default(),
            sound: SoundSettings::default(),
            params: BTreeMap::new(),
        }
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self { fullscreen: false, monitor: None, position: None, size: [1600, 900] }
    }
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self { on: false, mode: None, shade: 0.6, position: None, size: None }
    }
}

/// Grenzen, auch für die Regler im Menü.
pub const BLOOM: RangeInclusive<f32> = 0.0..=2.0;
pub const BACKDROP: RangeInclusive<f32> = 0.0..=1.0;
pub const SHADE: RangeInclusive<f32> = 0.0..=1.0;
pub const HDR_PEAK: RangeInclusive<f32> = 0.0..=1.0;
pub const AUTO_SECONDS: RangeInclusive<f32> = 15.0..=300.0;
pub const DELAY_MS: RangeInclusive<f32> = 0.0..=500.0;

/// Ergebnis von [`Settings::load`].
#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    pub error: Option<String>,
    /// Sonst ginge beim Speichern etwas verloren, das nur noch in der alten Datei steht.
    pub safe_to_write: bool,
}

impl Settings {
    pub fn path() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Glimmertone").join("einstellungen.toml"))
    }

    /// Fehlt die Datei, gelten die Standardwerte. Ist sie kaputt, wird das gemeldet und eine Kopie aufgehoben,
    /// denn beim Beenden wird die Datei neu geschrieben.
    pub fn load(path: &Path) -> Loaded {
        let failed = |message, safe_to_write| Loaded {
            settings: Self::default(),
            error: Some(format!("{}{message}", path.display())),
            safe_to_write,
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Loaded { settings: Self::default(), error: None, safe_to_write: true };
            }
            Err(e) => return failed(format!(": {e}\nÄnderungen werden diesmal nicht gespeichert"), false),
        };
        let text = str::from_utf8(&bytes).map_err(|_| "kein UTF-8".to_owned());
        match text.and_then(|text| toml::from_str::<Self>(text).map_err(|e| e.message().to_owned())) {
            Ok(settings) => Loaded { settings: settings.checked(), error: None, safe_to_write: true },
            Err(e) => {
                let kept = path.with_extension("kaputt.toml");
                match std::fs::copy(path, &kept) {
                    Ok(_) => failed(format!(" ist fehlerhaft: {e}\nKopie in {}", kept.display()), true),
                    Err(copy) => failed(
                        format!(
                            " ist fehlerhaft: {e}\nKopie nicht möglich ({copy}), Änderungen werden diesmal \
                             nicht gespeichert"
                        ),
                        false,
                    ),
                }
            }
        }
    }

    /// Von Hand eingetragene Werte außerhalb des Sinnvollen würden Bild oder Ton lahmlegen.
    fn checked(mut self) -> Self {
        let standard = Self::default();
        let limit = |value: &mut f32, range: RangeInclusive<f32>, standard: f32| {
            *value = if value.is_finite() { value.clamp(*range.start(), *range.end()) } else { standard };
        };
        limit(&mut self.bloom, BLOOM, standard.bloom);
        limit(&mut self.hdr_peak, HDR_PEAK, standard.hdr_peak);
        limit(&mut self.auto_seconds, AUTO_SECONDS, standard.auto_seconds);
        limit(&mut self.desktop.shade, SHADE, standard.desktop.shade);
        self.sound.delay_ms.values_mut().for_each(|delay| limit(delay, DELAY_MS, 0.0));
        self
    }

    /// Gespeicherte Regler eines Modus, sonst die Standardwerte.
    pub fn params_of(&self, mode: &dyn Mode) -> Vec<f32> {
        values(mode, self.params.get(mode.info().id))
    }

    /// Kennung der Palette, mit der ein Modus gezeigt wird.
    pub fn palette_of(&self, mode: &dyn Mode) -> &str {
        self.palettes.get(mode.info().id).map_or(mode.default_palette(), String::as_str)
    }

    /// `None` oder der Standard des Modus löscht die eigene Wahl.
    pub fn set_palette(&mut self, mode: &dyn Mode, id: Option<&str>) {
        match id.filter(|id| *id != mode.default_palette()) {
            Some(id) => self.palettes.insert(mode.info().id.into(), id.into()),
            None => self.palettes.remove(mode.info().id),
        };
    }

    /// Merkt sich nur, was vom Standard abweicht. So wirken bessere Standardwerte später auch hier.
    pub fn keep_params(&mut self, mode: &dyn Mode, values: &[f32]) {
        let changed: BTreeMap<_, _> = mode
            .params()
            .iter()
            .zip(values)
            .filter(|(param, value)| param.default != **value)
            .map(|(param, value)| (param.key.to_owned(), *value))
            .collect();
        if changed.is_empty() {
            self.params.remove(mode.info().id);
        } else {
            self.params.insert(mode.info().id.to_owned(), changed);
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_file(path, self)
    }
}

/// Werte für alle Regler eines Modus. Was fehlt oder unsinnig ist, bekommt den Standard.
pub fn values(mode: &dyn Mode, saved: Option<&BTreeMap<String, f32>>) -> Vec<f32> {
    let value = |param: &Param| {
        let value = saved.and_then(|saved| saved.get(param.key)).filter(|value| value.is_finite());
        value.map_or(param.default, |value| value.clamp(param.min, param.max))
    };
    mode.params().iter().map(value).collect()
}

/// Schreibt erst eine Nebendatei, damit ein Absturz nie eine halbe Datei hinterlässt.
pub fn write_file(path: &Path, content: &impl Serialize) -> Result<(), String> {
    // Eigener Name je Prozess: Laufen zwei Fenster, schreiben sie sich nicht in dieselbe Nebendatei.
    let part = path.with_extension(format!("{}.neu", std::process::id()));
    let write = || -> Result<(), Box<dyn std::error::Error>> {
        std::fs::create_dir_all(path.parent().ok_or("kein Ordner")?)?;
        std::fs::write(&part, toml::to_string_pretty(content)?)?;
        std::fs::rename(&part, path)?;
        Ok(())
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let folder = std::env::temp_dir().join(format!("glimmertone-test-{}", std::process::id()));
        let path = folder.join("einstellungen.toml");
        let good = |settings| Loaded { settings, error: None, safe_to_write: true };
        assert_eq!(Settings::load(&path), good(Settings::default()));
        let settings = Settings {
            mode: "ring".into(),
            hdr_peak: 0.5,
            sound: SoundSettings {
                device: None,
                delay_ms: [("{0.0.0.00000000}.{ab-12}".to_owned(), 180.0)].into(),
            },
            params: [("ring".to_owned(), [("radius".to_owned(), 0.3)].into())].into(),
            palettes: [("ring".to_owned(), "eigene:Meer".to_owned())].into(),
            window: WindowSettings { position: Some([-1900, 40]), fullscreen: true, ..Default::default() },
            desktop: DesktopSettings {
                on: true,
                mode: Some("kugel".into()),
                shade: 0.25,
                position: Some([1400, 700]),
                size: Some([1100, 640]),
            },
            ..Default::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), good(settings));

        // Beim Beenden wird die Datei überschrieben, die Kopie bleibt. Auch bei Umlauten in alter Kodierung.
        let kept = folder.join("einstellungen.kaputt.toml");
        for broken in [b"modus = [".as_slice(), b"modus = \"gr\xfcn\""] {
            std::fs::write(&path, broken).unwrap();
            let loaded = Settings::load(&path);
            assert_eq!(loaded.settings, Settings::default());
            assert!(loaded.error.is_some() && loaded.safe_to_write);
            loaded.settings.save(&path).unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), broken);
        }

        // Ohne Kopie darf die alte Datei nicht überschrieben werden.
        std::fs::remove_file(&kept).unwrap();
        std::fs::create_dir(&kept).unwrap();
        std::fs::write(&path, "modus = [").unwrap();
        assert!(!Settings::load(&path).safe_to_write);
        // Lässt sich die Datei gar nicht lesen, gilt dasselbe. Hier ist es ein Ordner.
        assert!(!Settings::load(&kept).safe_to_write);

        // Ein gescheitertes Schreiben lässt keine Nebendatei liegen.
        assert!(Settings::default().save(&kept).is_err());
        let left = std::fs::read_dir(&folder).unwrap().flatten().map(|entry| entry.path());
        assert!(left.into_iter().all(|path| path.extension().is_some_and(|extension| extension == "toml")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn senseless_values_become_harmless() {
        let load = |text: &str| toml::from_str::<Settings>(text).unwrap().checked();
        let standard = Settings::default();
        let broken = load(
            "gluehen = nan\nhdr-spitze = nan\nautomatik-sekunden = inf\n[ton.versatz-ms]\na = -inf\n[desktop]\nabdunkeln = nan",
        );
        assert_eq!(
            (broken.bloom, broken.hdr_peak, broken.auto_seconds, broken.desktop),
            (standard.bloom, standard.hdr_peak, standard.auto_seconds, standard.desktop)
        );
        assert_eq!(broken.sound.delay_ms["a"], 0.0);
        let far = load(
            "gluehen = -3.0\nhdr-spitze = 9.0\nautomatik-sekunden = 0.0\n[ton.versatz-ms]\na = 6e5\nb = -20.0",
        );
        assert_eq!((far.bloom, far.hdr_peak, far.auto_seconds), (0.0, 1.0, 15.0));
        assert_eq!((far.sound.delay_ms["a"], far.sound.delay_ms["b"]), (500.0, 0.0));
    }

    #[test]
    fn unknown_and_missing_fields_are_fine() {
        let settings: Settings = toml::from_str("modus = \"ring\"\nneu = 1").unwrap();
        assert_eq!(settings.mode, "ring");
        assert_eq!(settings.window, WindowSettings::default());
    }
}
