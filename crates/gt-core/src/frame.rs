use bytemuck::{Pod, Zeroable};

/// Kennung am Anfang jedes Frames.
pub const FRAME_MAGIC: u32 = u32::from_le_bytes(*b"SVFF");
/// Bei jeder Änderung am Layout oder an der Bedeutung eines Feldes erhöhen.
pub const FRAME_VERSION: u32 = 3;

pub const CHANNELS: usize = 2;
/// Samples je Kanal zwischen zwei Frames, bezogen auf die Rate der Analyse.
pub const HOP: usize = 512;
/// Tiefste Stufe des Spektrums (A0).
pub const SPECTRUM_F_MIN: f32 = 27.5;
pub const BINS_PER_OCTAVE: usize = 36;
/// Stufen je Kanal, 27,5 Hz bis 17,7 kHz.
pub const SPECTRUM_BINS: usize = 336;
/// Kantenlänge des Vektorskop-Rasters.
pub const SCOPE_SIZE: usize = 96;
/// Punkte je Wellenkurve.
pub const WAVE_POINTS: usize = 192;

/// Anzahl der Frequenzbereiche.
pub const BANDS: usize = 3;
pub const BASS: usize = 0;
pub const MID: usize = 1;
pub const HIGH: usize = 2;
/// Grenze zwischen Bass und Mitten in Hz.
pub const BASS_MID_HZ: f32 = 200.0;
/// Grenze zwischen Mitten und Höhen in Hz.
pub const MID_HIGH_HZ: f32 = 2_500.0;

/// Datengrenze: So viel Ton darf die Analyse höchstens im Speicher halten.
pub const MAX_BUFFER_SECONDS: f64 = 0.4;
/// Datengrenze: Diesen Anteil der Zeit dürfen alle Wellenkurven zusammen höchstens abdecken.
pub const MAX_WAVE_COVERAGE: f64 = 0.30;

/// Bits für [`FeatureFrame::flags`].
pub mod flags {
    /// `scope` wurde in diesem Frame neu berechnet.
    pub const SCOPE_UPDATED: u32 = 1 << 0;
    /// `wave[band]` wurde neu berechnet: `WAVE_UPDATED << band`.
    pub const WAVE_UPDATED: u32 = 1 << 1;
    /// Der Hop war digital still.
    pub const SILENT: u32 = 1 << 4;
    /// Vor diesem Frame fehlt Ton (Aussetzer, Gerätewechsel, Formatwechsel).
    pub const DISCONTINUITY: u32 = 1 << 5;
}

/// Alle Merkmale eines Analyseschritts.
///
/// Das Layout ist fest (`repr(C)`, ohne Lücken).
/// Pegel sind absolut; die Pegelanpassung passiert erst im Programm.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FeatureFrame {
    pub magic: u32,
    pub version: u32,
    pub size: u32,
    /// Siehe [`flags`].
    pub flags: u32,

    /// Fortlaufende Nummer seit Beginn der Analyse.
    pub frame_index: u64,
    /// Position des Hop-Endes in Samples je Kanal seit Beginn der Analyse, gezählt mit `sample_rate`.
    pub sample_pos: u64,
    /// Zeitpunkt des Hop-Endes in 100-ns-Schritten (QPC), 0 = unbekannt.
    pub time_100ns: i64,

    /// Rate der Analyse, 44,1 oder 48 kHz. Höhere Quellraten werden vorher halbiert.
    pub sample_rate: u32,
    /// Samples je Kanal zwischen zwei Frames, gezählt mit `sample_rate`.
    pub hop: u32,
    /// Format der Quelle, nur zur Anzeige.
    pub source_rate: u32,
    pub source_channels: u16,
    pub source_bits: u16,

    /// Effektivwert L/R in dBFS, bezogen auf einen Sinus mit Vollaussteuerung (= 0 dB).
    pub rms_db: [f32; CHANNELS],
    /// Spitzenwert L/R in dBFS.
    pub peak_db: [f32; CHANNELS],
    /// Effektivwert von Bass, Mitten, Höhen in dBFS, gleicher Bezug wie `rms_db`.
    pub band_rms_db: [f32; BANDS],
    /// Spitzenwert von Bass, Mitten, Höhen in dBFS.
    pub band_peak_db: [f32; BANDS],

    /// Stereobreite: 0 = mono, 1 = nur Seitensignal.
    pub width: f32,
    /// Korrelation L/R: 1 = mono, 0 = unabhängig, -1 = Gegenphase.
    pub correlation: f32,

    /// Stärke eines Anschlags je Bereich (0 = keiner, 1 = sehr stark).
    pub onset: [f32; BANDS],
    /// Amplitude am Rand des Vektorskop-Rasters. Passt sich langsam an, damit leise Musik es ausfüllt.
    pub scope_range: f32,
    /// Dauer jeder Wellenkurve in Sekunden.
    pub wave_seconds: [f32; BANDS],
    /// Füllt auf 8 Bytes auf, immer 0.
    pub unused: u32,

    /// Zeitpunkt des letzten Anschlags je Bereich in Samples (wie `sample_pos`).
    pub onset_pos: [u64; BANDS],
    /// Erstes Sample jeder Wellenkurve (wie `sample_pos`). Belegt die Datengrenze.
    pub wave_start: [u64; BANDS],

    /// Spektrum L/R in 0,4-dB-Schritten, siehe [`crate::scale`]. Ohne Phase.
    pub spectrum: [[u8; SPECTRUM_BINS]; CHANNELS],
    /// Wellenkurven für Bass, Mitten, Höhen (mono), am Nulldurchgang ausgerichtet.
    pub wave: [[i8; WAVE_POINTS]; BANDS],
    /// Dichte im Vektorskop, zeilenweise von oben links. Waagerecht (R-L)/2, rechts positiv; senkrecht
    /// (L+R)/2, oben positiv. Beide Achsen reichen von -`scope_range` bis +`scope_range`.
    pub scope: [[u8; SCOPE_SIZE]; SCOPE_SIZE],
}

pub const FRAME_BYTES: usize = size_of::<FeatureFrame>();

/// Grund, warum Bytes kein gültiger Frame sind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    Size { expected: usize, found: usize },
    Magic(u32),
    Version { expected: u32, found: u32 },
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size { expected, found } => {
                write!(f, "Frame hat {found} statt {expected} Bytes")
            }
            Self::Magic(found) => write!(f, "Kennung {found:#010x} ist kein FeatureFrame"),
            Self::Version { expected, found } => {
                write!(f, "Frame-Version {found}, erwartet wird {expected}")
            }
        }
    }
}

impl std::error::Error for FrameError {}

impl FeatureFrame {
    /// Stiller Frame mit gültigem Kopf.
    pub fn silent() -> Self {
        let floor = crate::scale::LEVEL_DB_FLOOR;
        Self {
            magic: FRAME_MAGIC,
            version: FRAME_VERSION,
            size: FRAME_BYTES as u32,
            flags: flags::SILENT,
            rms_db: [floor; CHANNELS],
            peak_db: [floor; CHANNELS],
            band_rms_db: [floor; BANDS],
            band_peak_db: [floor; BANDS],
            scope_range: 1.0,
            ..Self::zeroed()
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(self)
    }

    /// Liest einen Frame aus beliebig ausgerichteten Bytes und prüft den Kopf.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FrameError> {
        let size_error = |found| FrameError::Size { expected: FRAME_BYTES, found };
        let frame: Self = bytemuck::try_pod_read_unaligned(bytes).map_err(|_| size_error(bytes.len()))?;
        frame.validate()?;
        Ok(frame)
    }

    /// Prüft Kennung, Version und Größe. Die Version zuerst, sie erklärt eine falsche Größe.
    pub fn validate(&self) -> Result<(), FrameError> {
        if self.magic != FRAME_MAGIC {
            return Err(FrameError::Magic(self.magic));
        }
        if self.version != FRAME_VERSION {
            return Err(FrameError::Version { expected: FRAME_VERSION, found: self.version });
        }
        if self.size as usize != FRAME_BYTES {
            return Err(FrameError::Size { expected: FRAME_BYTES, found: self.size as usize });
        }
        Ok(())
    }

    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

impl Default for FeatureFrame {
    fn default() -> Self {
        Self::silent()
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    #[test]
    fn layout_is_fixed() {
        assert_eq!(align_of::<FeatureFrame>(), 8);
        assert_eq!(FRAME_BYTES, 10_648);
        assert_eq!(offset_of!(FeatureFrame, frame_index), 16);
        assert_eq!(offset_of!(FeatureFrame, sample_rate), 40);
        assert_eq!(offset_of!(FeatureFrame, source_rate), 48);
        assert_eq!(offset_of!(FeatureFrame, rms_db), 56);
        assert_eq!(offset_of!(FeatureFrame, width), 96);
        assert_eq!(offset_of!(FeatureFrame, onset), 104);
        assert_eq!(offset_of!(FeatureFrame, scope_range), 116);
        assert_eq!(offset_of!(FeatureFrame, wave_seconds), 120);
        assert_eq!(offset_of!(FeatureFrame, onset_pos), 136);
        assert_eq!(offset_of!(FeatureFrame, wave_start), 160);
        assert_eq!(offset_of!(FeatureFrame, spectrum), 184);
        assert_eq!(offset_of!(FeatureFrame, wave), 856);
        assert_eq!(offset_of!(FeatureFrame, scope), 1_432);
    }

    #[test]
    fn bytes_round_trip_even_unaligned() {
        let mut frame = FeatureFrame::silent();
        frame.frame_index = 42;
        frame.spectrum[1][335] = 250;
        frame.scope[95][95] = 7;
        let mut bytes = vec![0u8; FRAME_BYTES + 1];
        bytes[1..].copy_from_slice(frame.as_bytes());
        let read = FeatureFrame::from_bytes(&bytes[1..]).unwrap();
        assert_eq!(read.as_bytes(), frame.as_bytes());
    }

    #[test]
    fn foreign_data_is_rejected() {
        let mut frame = FeatureFrame::silent();
        frame.version = FRAME_VERSION + 1;
        assert_eq!(
            FeatureFrame::from_bytes(frame.as_bytes()).unwrap_err(),
            FrameError::Version { expected: FRAME_VERSION, found: FRAME_VERSION + 1 }
        );

        let zeros = vec![0u8; FRAME_BYTES];
        assert_eq!(FeatureFrame::from_bytes(&zeros).unwrap_err(), FrameError::Magic(0));

        let good = FeatureFrame::silent();
        assert_eq!(
            FeatureFrame::from_bytes(&good.as_bytes()[1..]).unwrap_err(),
            FrameError::Size { expected: FRAME_BYTES, found: FRAME_BYTES - 1 }
        );

        let mut wrong_size = good;
        wrong_size.size -= 8;
        assert!(matches!(FeatureFrame::from_bytes(wrong_size.as_bytes()), Err(FrameError::Size { .. })));
    }

    #[test]
    fn silent_frame_is_valid_and_quiet() {
        let frame = FeatureFrame::silent();
        frame.validate().unwrap();
        assert!(frame.has(flags::SILENT));
        assert!(frame.rms_db.iter().all(|db| *db == crate::scale::LEVEL_DB_FLOOR));
    }
}
