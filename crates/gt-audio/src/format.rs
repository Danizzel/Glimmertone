//! Sample-Formate, Kanalabbildung, `WAVEFORMATEX`/`WAVEFORMATEXTENSIBLE`-Auswertung und Puffer-Ausrichtung.
//!
//! Reine Berechnungen ohne Windows-Gerätezugriff, daher vollständig per Unit-Tests prüfbar.

use std::fmt;
use std::mem::size_of;

use wasapi::{SampleType, WaveFormat};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_UNSUPPORTED_FORMAT, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};

use crate::error::AudioError;

/// 100-Nanosekunden-Einheiten pro Sekunde (WASAPI-Zeitbasis).
pub const HNS_PER_SEC: i64 = 10_000_000;
/// 100-Nanosekunden-Einheiten pro Millisekunde.
pub const HNS_PER_MS: i64 = 10_000;

/// Format eines laufenden Audio-Stroms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamFormat {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
}

/// Unterstützte Sample-Darstellungen für Ein- und Ausgabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SampleFormat {
    /// 16-Bit-PCM, vorzeichenbehaftet, Little-Endian.
    Pcm16,
    /// 24-Bit-PCM, gepackt in 3 Bytes, Little-Endian.
    Pcm24,
    /// 24-Bit-PCM, linksbündig im 32-Bit-Container, Little-Endian.
    Pcm24In32,
    /// 32-Bit-PCM, vorzeichenbehaftet, Little-Endian.
    Pcm32,
    /// 32-Bit IEEE-Gleitkomma, Little-Endian.
    Float32,
}

impl SampleFormat {
    pub const ALL: [Self; 5] = [Self::Pcm16, Self::Pcm24, Self::Pcm24In32, Self::Pcm32, Self::Float32];

    pub const fn store_bits(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
            Self::Pcm24In32 | Self::Pcm32 | Self::Float32 => 32,
        }
    }

    pub const fn valid_bits(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 | Self::Pcm24In32 => 24,
            Self::Pcm32 | Self::Float32 => 32,
        }
    }

    pub const fn bytes_per_sample(self) -> usize {
        (self.store_bits() / 8) as usize
    }

    pub const fn sample_type(self) -> SampleType {
        match self {
            Self::Float32 => SampleType::Float,
            Self::Pcm16 | Self::Pcm24 | Self::Pcm24In32 | Self::Pcm32 => SampleType::Int,
        }
    }

    /// Kurzname für die Kommandozeile (`16`, `24`, `24in32`, `32`, `float`).
    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Pcm16 => "16",
            Self::Pcm24 => "24",
            Self::Pcm24In32 => "24in32",
            Self::Pcm32 => "32",
            Self::Float32 => "float",
        }
    }

    pub fn from_cli_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "16" => Some(Self::Pcm16),
            "24" => Some(Self::Pcm24),
            "24in32" => Some(Self::Pcm24In32),
            "32" => Some(Self::Pcm32),
            "float" => Some(Self::Float32),
            _ => None,
        }
    }

    /// Erzeugt ein `WaveFormat` (`WAVEFORMATEXTENSIBLE`) für dieses Sample-Format.
    pub fn to_wave_format(self, rate: u32, channels: u16, channel_mask: Option<u32>) -> WaveFormat {
        WaveFormat::new(
            usize::from(self.store_bits()),
            usize::from(self.valid_bits()),
            self.sample_type(),
            rate as usize,
            usize::from(channels),
            channel_mask,
        )
    }
}

impl fmt::Display for SampleFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pcm16 => write!(f, "PCM 16"),
            Self::Pcm24 => write!(f, "PCM 24"),
            Self::Pcm24In32 => write!(f, "PCM 24-in-32"),
            Self::Pcm32 => write!(f, "PCM 32"),
            Self::Float32 => write!(f, "Float 32"),
        }
    }
}

/// Vollständig geprüftes Stromformat aus einem `WAVEFORMATEX` oder `WAVEFORMATEXTENSIBLE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedFormat {
    pub sample: SampleFormat,
    pub rate: u32,
    pub channels: u16,
    pub block_align: usize,
}

impl ParsedFormat {
    pub const fn stream_format(self) -> StreamFormat {
        StreamFormat { rate: self.rate, channels: self.channels, bits: self.sample.valid_bits() }
    }
}

/// Liest und prüft ein `wasapi::WaveFormat` (sowohl `WAVEFORMATEX` als auch `WAVEFORMATEXTENSIBLE`).
pub fn parse_wave_format(wave_fmt: &WaveFormat) -> Result<ParsedFormat, AudioError> {
    let wf = &wave_fmt.wave_fmt;
    let format_tag = wf.Format.wFormatTag;
    let channels = wf.Format.nChannels;
    let rate = wf.Format.nSamplesPerSec;
    let store_bits = wf.Format.wBitsPerSample;
    let block_align = usize::from(wf.Format.nBlockAlign);

    if channels == 0 || rate == 0 {
        return Err(AudioError::UnsupportedFormat {
            message: format!("Ungültiges Audioformat: {rate} Hz, {channels} Kanäle"),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        });
    }

    let (sample_type, valid_bits) = if u32::from(format_tag) == WAVE_FORMAT_EXTENSIBLE {
        // SAFETY: Bei `WAVE_FORMAT_EXTENSIBLE` beschreibt `Samples` für PCM/Float `wValidBitsPerSample`.
        let raw_valid = unsafe { wf.Samples.wValidBitsPerSample };
        // Laut Microsoft-Spezifikation bedeutet 0: alle Speicherbits sind gültig.
        let valid = if raw_valid == 0 { store_bits } else { raw_valid };
        let sub = wf.SubFormat;
        let kind = if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            SampleType::Float
        } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
            SampleType::Int
        } else {
            return Err(AudioError::UnsupportedFormat {
                message: format!("Nicht unterstütztes WAVEFORMATEXTENSIBLE-Unterformat {sub:?}"),
                hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
            });
        };
        (kind, valid)
    } else if u32::from(format_tag) == WAVE_FORMAT_IEEE_FLOAT {
        (SampleType::Float, store_bits)
    } else if u32::from(format_tag) == WAVE_FORMAT_PCM {
        (SampleType::Int, store_bits)
    } else {
        return Err(AudioError::UnsupportedFormat {
            message: format!("Nicht unterstütztes Format-Tag {format_tag:#06x}"),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        });
    };

    // Bei reinem WAVEFORMATEX kann `nBlockAlign` 4 Bytes pro Kanal bei 24 Bit anzeigen (24-in-32).
    let effective_store_bits = if u32::from(format_tag) != WAVE_FORMAT_EXTENSIBLE
        && block_align == usize::from(channels) * 4
        && store_bits == 24
    {
        32
    } else {
        store_bits
    };

    let sample = match (sample_type, effective_store_bits, valid_bits) {
        (SampleType::Float, 32, 32) => SampleFormat::Float32,
        (SampleType::Int, 16, 16) => SampleFormat::Pcm16,
        (SampleType::Int, 24, 24) => SampleFormat::Pcm24,
        (SampleType::Int, 32, 24) => SampleFormat::Pcm24In32,
        (SampleType::Int, 32, 32) => SampleFormat::Pcm32,
        _ => {
            return Err(AudioError::UnsupportedFormat {
                message: format!(
                    "Nicht unterstütztes Sample-Format: {sample_type} {valid_bits}/{effective_store_bits} Bit"
                ),
                hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
            });
        }
    };

    let expected_align = usize::from(channels) * sample.bytes_per_sample();
    if block_align != expected_align {
        return Err(AudioError::UnsupportedFormat {
            message: format!(
                "BlockAlign ({block_align} Bytes) passt nicht zu {channels} Kanälen × {} Bytes",
                sample.bytes_per_sample()
            ),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        });
    }

    Ok(ParsedFormat { sample, rate, channels, block_align })
}

/// Parst rohe Bytes eines `WAVEFORMATEX`- oder `WAVEFORMATEXTENSIBLE`-Puffers.
pub fn parse_wave_format_bytes(blob: &[u8]) -> Result<ParsedFormat, AudioError> {
    if blob.len() < size_of::<WAVEFORMATEX>() {
        return Err(AudioError::UnsupportedFormat {
            message: format!("Format-Header zu kurz ({} Bytes)", blob.len()),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        });
    }
    // SAFETY: Längenprüfung oben garantiert mindestens `size_of::<WAVEFORMATEX>()` Bytes;
    // `read_unaligned` erlaubt beliebige Ausrichtung.
    let header: WAVEFORMATEX = unsafe { std::ptr::read_unaligned(blob.as_ptr().cast()) };
    if u32::from(header.wFormatTag) == WAVE_FORMAT_EXTENSIBLE {
        const EXT_EXTRA: usize = size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
        if usize::from(header.cbSize) < EXT_EXTRA
            || blob.len() < size_of::<WAVEFORMATEX>() + usize::from(header.cbSize)
        {
            return Err(AudioError::UnsupportedFormat {
                message: "Unvollständiger WAVEFORMATEXTENSIBLE-Header".to_owned(),
                hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
            });
        }
        // SAFETY: `blob.len() >= size_of::<WAVEFORMATEXTENSIBLE>()` wurde geprüft.
        let ext: WAVEFORMATEXTENSIBLE = unsafe { std::ptr::read_unaligned(blob.as_ptr().cast()) };
        return parse_wave_format(&WaveFormat { wave_fmt: ext });
    }
    let wf = WaveFormat {
        wave_fmt: WAVEFORMATEXTENSIBLE {
            Format: header,
            Samples: Default::default(),
            SubFormat: Default::default(),
            dwChannelMask: 0,
        },
    };
    parse_wave_format(&wf)
}

/// Wandelt rohe WASAPI-Bytes in Stereo-`f32` um.
///
/// Mono wird auf beide Kanäle kopiert; bei mehr als zwei Kanälen zählen die ersten beiden.
/// Gibt die Anzahl geschriebener Stereo-Frames zurück.
pub fn decode_to_stereo(format: ParsedFormat, raw: &[u8], out: &mut [[f32; 2]]) -> usize {
    let frame_bytes = format.block_align;
    let sample_bytes = format.sample.bytes_per_sample();
    let channels = usize::from(format.channels);
    if frame_bytes == 0 || channels == 0 {
        return 0;
    }

    let frames = (raw.len() / frame_bytes).min(out.len());
    for (dst, frame) in out[..frames].iter_mut().zip(raw.chunks_exact(frame_bytes)) {
        let left = decode_sample(format.sample, &frame[..sample_bytes]);
        let right = if channels == 1 {
            left
        } else {
            decode_sample(format.sample, &frame[sample_bytes..sample_bytes * 2])
        };
        *dst = [left, right];
    }
    frames
}

#[inline]
fn decode_sample(format: SampleFormat, bytes: &[u8]) -> f32 {
    match format {
        SampleFormat::Float32 => {
            let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if v.is_finite() { v } else { 0.0 }
        }
        SampleFormat::Pcm16 => {
            let s = i16::from_le_bytes([bytes[0], bytes[1]]);
            f32::from(s) / 32_768.0
        }
        SampleFormat::Pcm24 => {
            // 24 Bit vorzeichenrichtig in i32 schieben und durch 2^23 teilen.
            let s = i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) >> 8;
            s as f32 / 8_388_608.0
        }
        SampleFormat::Pcm24In32 => {
            // Die unteren 8 Füllbits werden laut Spezifikation ignoriert.
            let s = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) >> 8;
            s as f32 / 8_388_608.0
        }
        SampleFormat::Pcm32 => {
            let s = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            (f64::from(s) / 2_147_483_648.0) as f32
        }
    }
}

/// Wandelt planare Stereo-Samples (`left`, `right`) in rohe Ausgabe-Bytes im gewünschten Format um.
///
/// Gibt die Anzahl geschriebener Frames zurück. `out` muss mindestens `frames * 2 * bytes_per_sample`
/// Bytes fassen.
pub fn encode_from_stereo(format: SampleFormat, left: &[f32], right: &[f32], out: &mut [u8]) -> usize {
    let sample_bytes = format.bytes_per_sample();
    let frame_bytes = sample_bytes * 2;
    let frames = left.len().min(right.len()).min(out.len() / frame_bytes);

    for (i, frame) in out[..frames * frame_bytes].chunks_exact_mut(frame_bytes).enumerate() {
        encode_sample(format, left[i], &mut frame[..sample_bytes]);
        encode_sample(format, right[i], &mut frame[sample_bytes..]);
    }
    frames
}

#[inline]
fn encode_sample(format: SampleFormat, sample: f32, dst: &mut [u8]) {
    let clamped = if sample.is_finite() { f64::from(sample).clamp(-1.0, 1.0) } else { 0.0 };
    match format {
        SampleFormat::Float32 => {
            dst.copy_from_slice(&(clamped as f32).to_le_bytes());
        }
        SampleFormat::Pcm16 => {
            let s = (clamped * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
            dst.copy_from_slice(&s.to_le_bytes());
        }
        SampleFormat::Pcm24 => {
            let s = (clamped * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
            let bytes = s.to_le_bytes();
            dst.copy_from_slice(&bytes[..3]);
        }
        SampleFormat::Pcm24In32 => {
            let s = ((clamped * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32) << 8;
            dst.copy_from_slice(&s.to_le_bytes());
        }
        SampleFormat::Pcm32 => {
            let s = (clamped * 2_147_483_648.0).round().clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
            dst.copy_from_slice(&s.to_le_bytes());
        }
    }
}

/// Wandelt Millisekunden in 100-ns-Einheiten um.
pub fn ms_to_hns(ms: f64) -> i64 {
    if !ms.is_finite() || ms <= 0.0 { 0 } else { (ms * HNS_PER_MS as f64).round() as i64 }
}

/// Wandelt eine Frame-Anzahl bei `rate` Hz nach Microsoft-Formel in 100-ns-Einheiten um.
pub fn frames_to_hns(frames: u32, rate: u32) -> i64 {
    if frames == 0 || rate == 0 {
        return 0;
    }
    ((HNS_PER_SEC as f64 * f64::from(frames) / f64::from(rate)) + 0.5) as i64
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn lcm_u64(a: u64, b: u64) -> u64 {
    if a == 0 || b == 0 { 0 } else { (a / gcd_u64(a, b)) * b }
}

/// Berechnet eine auf `align_bytes` und `block_align` ausgerichtete Pufferperiode in 100-ns-Einheiten.
///
/// Das Ergebnis liegt nahe an `desired_hns`, aber niemals unter `min_period_hns`.
/// Viele Audio-Hardware-Treiber (z. B. Intel HDA) verlangen Puffergrößen als Vielfaches von 128 Bytes.
pub fn align_buffer_period_hns(
    desired_hns: i64,
    min_period_hns: i64,
    rate: u32,
    block_align: u32,
    align_bytes: u32,
) -> i64 {
    if rate == 0 || block_align == 0 {
        return desired_hns.max(min_period_hns).max(0);
    }

    let target_hns = desired_hns.max(min_period_hns).max(1);
    let align_step_bytes = lcm_u64(u64::from(block_align), u64::from(align_bytes.max(1)));
    let align_frames = (align_step_bytes / u64::from(block_align)).max(1);

    let desired_frames = ((target_hns as f64 * f64::from(rate)) / HNS_PER_SEC as f64).round() as u64;
    let min_frames = ((min_period_hns.max(0) as f64 * f64::from(rate)) / HNS_PER_SEC as f64).ceil() as u64;

    // Nächstgelegenes Vielfaches von `align_frames`, mindestens aber `min_frames` und `align_frames`.
    let mut segments = (desired_frames + align_frames / 2) / align_frames;
    let min_segments = min_frames.div_ceil(align_frames).max(1);
    if segments < min_segments {
        segments = min_segments;
    }

    let aligned_frames = (segments * align_frames).min(u64::from(u32::MAX)) as u32;
    frames_to_hns(aligned_frames, rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0;

    #[test]
    fn sample_formats_round_trip_accurately() {
        let left = [-1.0_f32, -0.5, -0.001, 0.0, 0.001, 0.5, 0.999];
        let right = [0.999_f32, 0.25, 0.0, -0.25, -0.75, 0.125, -1.0];

        for fmt in SampleFormat::ALL {
            let parsed = ParsedFormat {
                sample: fmt,
                rate: 48_000,
                channels: 2,
                block_align: fmt.bytes_per_sample() * 2,
            };
            let mut raw = vec![0u8; left.len() * parsed.block_align];
            assert_eq!(encode_from_stereo(fmt, &left, &right, &mut raw), left.len());

            let mut decoded = vec![[0.0_f32; 2]; left.len()];
            assert_eq!(decode_to_stereo(parsed, &raw, &mut decoded), left.len());

            let tol = match fmt {
                SampleFormat::Pcm16 => 1.0 / 32_768.0 + 1e-6,
                SampleFormat::Pcm24 | SampleFormat::Pcm24In32 => 1.0 / 8_388_608.0 + 1e-7,
                SampleFormat::Pcm32 | SampleFormat::Float32 => 1e-6,
            };
            for i in 0..left.len() {
                assert!(
                    (decoded[i][0] - left[i]).abs() <= tol,
                    "{fmt} links[{i}]: erwartet {}, bekommen {}",
                    left[i],
                    decoded[i][0]
                );
                assert!(
                    (decoded[i][1] - right[i]).abs() <= tol,
                    "{fmt} rechts[{i}]: erwartet {}, bekommen {}",
                    right[i],
                    decoded[i][1]
                );
            }
        }
    }

    #[test]
    fn pcm16_and_pcm24_extremes_and_padding_bits() {
        // Exakte Grenzwerte: -1.0 -> MIN, +1.0 -> MAX, NaN -> 0.
        let mut raw16 = [0u8; 8];
        encode_from_stereo(SampleFormat::Pcm16, &[-1.0, 1.0], &[f32::NAN, 2.0], &mut raw16);
        assert_eq!(i16::from_le_bytes([raw16[0], raw16[1]]), i16::MIN);
        assert_eq!(i16::from_le_bytes([raw16[2], raw16[3]]), 0);
        assert_eq!(i16::from_le_bytes([raw16[4], raw16[5]]), i16::MAX);
        assert_eq!(i16::from_le_bytes([raw16[6], raw16[7]]), i16::MAX);

        // 24-in-32: untere 8 Füllbits dürfen beim Dekodieren keinen Einfluss haben.
        let parsed =
            ParsedFormat { sample: SampleFormat::Pcm24In32, rate: 48_000, channels: 2, block_align: 8 };
        let mut raw24_32 = [0u8; 8];
        encode_from_stereo(SampleFormat::Pcm24In32, &[-1.0], &[0.5], &mut raw24_32);
        // Füllbytes (Byte 0 und Byte 4) mit Störbits versehen.
        raw24_32[0] = 0xAB;
        raw24_32[4] = 0xCD;
        let mut out = [[0.0_f32; 2]; 1];
        decode_to_stereo(parsed, &raw24_32, &mut out);
        assert_eq!(out[0][0], -1.0);
        assert!((out[0][1] - 0.5).abs() < 1e-6);

        // 24-Bit gepackt: genaue 3-Byte-Kodierung prüfen (-1.0 = 0x800000, +max = 0x7FFFFF).
        let mut raw24 = [0u8; 6];
        encode_from_stereo(SampleFormat::Pcm24, &[-1.0], &[1.0], &mut raw24);
        assert_eq!(&raw24[0..3], &[0x00, 0x00, 0x80]);
        assert_eq!(&raw24[3..6], &[0xFF, 0xFF, 0x7F]);
    }

    #[test]
    fn channel_mapping_mono_stereo_and_multichannel() {
        // Mono -> beide Kanäle identisch.
        let mono_fmt =
            ParsedFormat { sample: SampleFormat::Float32, rate: 48_000, channels: 1, block_align: 4 };
        let mut mono_raw = Vec::new();
        mono_raw.extend_from_slice(&0.25_f32.to_le_bytes());
        mono_raw.extend_from_slice(&(-0.75_f32).to_le_bytes());
        let mut out = [[0.0_f32; 2]; 2];
        assert_eq!(decode_to_stereo(mono_fmt, &mono_raw, &mut out), 2);
        assert_eq!(out, [[0.25, 0.25], [-0.75, -0.75]]);

        // 6 Kanäle (5.1) -> nur Kanal 0 und 1 zählen.
        let surround_fmt =
            ParsedFormat { sample: SampleFormat::Pcm16, rate: 48_000, channels: 6, block_align: 12 };
        let frame_vals: [i16; 6] = [16_384, -16_384, 32_767, -32_768, 12_345, -12_345];
        let mut raw_51 = Vec::new();
        for v in frame_vals {
            raw_51.extend_from_slice(&v.to_le_bytes());
        }
        let mut out_51 = [[0.0_f32; 2]; 1];
        assert_eq!(decode_to_stereo(surround_fmt, &raw_51, &mut out_51), 1);
        assert_eq!(out_51[0], [0.5, -0.5]);
    }

    #[test]
    fn parse_waveformat_ex_and_extensible() {
        // WAVEFORMATEXTENSIBLE für alle fünf Formate inkl. Mehrkanal.
        for fmt in SampleFormat::ALL {
            let wf = fmt.to_wave_format(96_000, 6, None);
            let parsed = parse_wave_format(&wf).unwrap();
            assert_eq!(parsed.sample, fmt);
            assert_eq!(parsed.rate, 96_000);
            assert_eq!(parsed.channels, 6);
            assert_eq!(parsed.block_align, 6 * fmt.bytes_per_sample());
            assert_eq!(parsed.stream_format().bits, fmt.valid_bits());
        }

        // WAVEFORMATEXTENSIBLE mit wValidBitsPerSample == 0 bedeutet „alle Bits gültig".
        let mut ext = SampleFormat::Pcm32.to_wave_format(48_000, 2, None);
        ext.wave_fmt.Samples = WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: 0 };
        let parsed = parse_wave_format(&ext).unwrap();
        assert_eq!(parsed.sample, SampleFormat::Pcm32);

        // Reines WAVEFORMATEX (Float 32 und PCM 16) aus Rohbytes.
        let plain_f32 = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 2,
            nSamplesPerSec: 44_100,
            nAvgBytesPerSec: 44_100 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: `plain_f32` ist eine gepackte C-Struktur ohne ungültige Bitmuster.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&plain_f32 as *const WAVEFORMATEX).cast::<u8>(),
                size_of::<WAVEFORMATEX>(),
            )
        };
        let parsed_blob = parse_wave_format_bytes(bytes).unwrap();
        assert_eq!(parsed_blob.sample, SampleFormat::Float32);
        assert_eq!(parsed_blob.rate, 44_100);

        // Zu kurzer Puffer wird abgelehnt.
        assert!(parse_wave_format_bytes(&bytes[..4]).is_err());

        // Unbekanntes SubFormat wird abgelehnt.
        let mut bad = SampleFormat::Pcm16.to_wave_format(48_000, 2, None);
        bad.wave_fmt.SubFormat = windows::core::GUID::zeroed();
        assert!(parse_wave_format(&bad).is_err());
    }

    #[test]
    fn buffer_period_alignment_respects_hardware_alignment_and_minimum() {
        // 24-Bit gepackt Stereo: block_align = 6 Bytes. lcm(6, 128) = 384 Bytes = 64 Frames.
        let rate = 48_000;
        let block_align = 6;
        let min_period = 30_000; // 3 ms = 144 Frames -> nächstes Vielfaches von 64 ist 192 Frames (4 ms).
        let hns = align_buffer_period_hns(20_000, min_period, rate, block_align, 128);
        let frames = (hns as f64 * f64::from(rate) / HNS_PER_SEC as f64).round() as u32;
        assert_eq!(frames, 192);
        assert_eq!((frames * block_align) % 128, 0);
        assert!(hns >= min_period);

        // 16-Bit Stereo bei 44,1 kHz, 10 ms gewünscht, 128-Byte-Ausrichtung (lcm(4, 128) = 128 = 32 Frames).
        let hns_441 = align_buffer_period_hns(100_000, 30_000, 44_100, 4, 128);
        let frames_441 = (hns_441 as f64 * 44_100.0 / HNS_PER_SEC as f64).round() as u32;
        assert_eq!((frames_441 * 4) % 128, 0);
        assert!((frames_441 as i32 - 441).abs() <= 16, "frames={frames_441}");

        // Exakte Frame->HNS-Umrechnung nach Microsoft-Formel.
        assert_eq!(frames_to_hns(480, 48_000), 100_000);
        assert_eq!(frames_to_hns(441, 44_100), 100_000);
        assert_eq!(ms_to_hns(10.0), 100_000);
        assert_eq!(ms_to_hns(-5.0), 0);
        assert_eq!(ms_to_hns(f64::NAN), 0);
    }

    #[test]
    fn sample_format_cli_names_round_trip() {
        for fmt in SampleFormat::ALL {
            assert_eq!(SampleFormat::from_cli_name(fmt.cli_name()), Some(fmt));
        }
        assert_eq!(SampleFormat::from_cli_name("FLOAT"), Some(SampleFormat::Float32));
        assert_eq!(SampleFormat::from_cli_name("8"), None);
    }

    #[test]
    fn pcm32_and_float32_extremes_and_non_finite() {
        let mut raw32 = [0u8; 16];
        let encoded = encode_from_stereo(
            SampleFormat::Pcm32,
            &[-1.0, 1.0],
            &[f32::INFINITY, f32::NEG_INFINITY],
            &mut raw32,
        );
        assert_eq!(encoded, 2);
        assert_eq!(i32::from_le_bytes(raw32[0..4].try_into().unwrap()), i32::MIN);
        assert_eq!(i32::from_le_bytes(raw32[4..8].try_into().unwrap()), 0);
        assert_eq!(i32::from_le_bytes(raw32[8..12].try_into().unwrap()), i32::MAX);
        assert_eq!(i32::from_le_bytes(raw32[12..16].try_into().unwrap()), 0);

        // NaN/Inf in rohen Float32-Daten werden beim Dekodieren sicher zu 0.
        let parsed_f32 =
            ParsedFormat { sample: SampleFormat::Float32, rate: 48_000, channels: 2, block_align: 8 };
        let mut raw_f32 = Vec::new();
        raw_f32.extend_from_slice(&f32::NAN.to_le_bytes());
        raw_f32.extend_from_slice(&f32::INFINITY.to_le_bytes());
        let mut out = [[1.0_f32; 2]; 1];
        assert_eq!(decode_to_stereo(parsed_f32, &raw_f32, &mut out), 1);
        assert_eq!(out[0], [0.0, 0.0]);
    }

    #[test]
    fn decode_ignores_trailing_partial_frame_bytes() {
        let fmt = ParsedFormat { sample: SampleFormat::Pcm24, rate: 48_000, channels: 2, block_align: 6 };
        let mut raw = [0u8; 9]; // 1 vollständiger Frame (6 Bytes) + 3 Restbytes.
        encode_from_stereo(SampleFormat::Pcm24, &[0.5], &[-0.5], &mut raw[..6]);
        let mut out = [[0.0_f32; 2]; 4];
        assert_eq!(decode_to_stereo(fmt, &raw, &mut out), 1);
        assert!((out[0][0] - 0.5).abs() < 1e-6);
        assert!((out[0][1] + 0.5).abs() < 1e-6);
        assert_eq!(decode_to_stereo(fmt, &[], &mut out), 0);
    }

    #[test]
    fn parse_extensible_24in32_and_reject_malformed_headers() {
        let wf = SampleFormat::Pcm24In32.to_wave_format(192_000, 2, Some(0x3));
        // SAFETY: `WAVEFORMATEXTENSIBLE` ist eine gepackte C-Struktur ohne Padding-Lücken.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&wf.wave_fmt as *const WAVEFORMATEXTENSIBLE).cast::<u8>(),
                size_of::<WAVEFORMATEXTENSIBLE>(),
            )
        };
        let parsed = parse_wave_format_bytes(bytes).unwrap();
        assert_eq!(parsed.sample, SampleFormat::Pcm24In32);
        assert_eq!(parsed.rate, 192_000);
        assert_eq!(parsed.block_align, 8);
        assert_eq!(parsed.stream_format().bits, 24);

        // Abgeschnittener WAVEFORMATEXTENSIBLE-Puffer muss abgelehnt werden.
        assert!(parse_wave_format_bytes(&bytes[..size_of::<WAVEFORMATEX>() + 4]).is_err());

        // Falsches nBlockAlign muss abgelehnt werden.
        let mut bad_align = SampleFormat::Pcm16.to_wave_format(48_000, 2, None);
        bad_align.wave_fmt.Format.nBlockAlign = 6;
        assert!(parse_wave_format(&bad_align).is_err());
    }

    #[test]
    fn buffer_alignment_across_rates_and_block_sizes() {
        for rate in [44_100_u32, 48_000, 96_000, 192_000] {
            for fmt in SampleFormat::ALL {
                let block_align = (fmt.bytes_per_sample() * 2) as u32;
                let min_hns = 30_000;
                let hns = align_buffer_period_hns(100_000, min_hns, rate, block_align, 128);
                let frames = (hns as f64 * f64::from(rate) / HNS_PER_SEC as f64).round() as u32;
                assert!(hns >= min_hns, "{rate} Hz {fmt}: {hns} < {min_hns}");
                assert_eq!(
                    (frames * block_align) % 128,
                    0,
                    "{rate} Hz {fmt}: {frames} * {block_align} nicht durch 128 teilbar"
                );
            }
        }
    }
}
