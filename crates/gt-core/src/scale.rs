//! Umrechnungen zwischen Frequenz, Spektrumstufe, dB und 8-Bit-Werten.

use crate::{BINS_PER_OCTAVE, SPECTRUM_BINS, SPECTRUM_F_MIN};

/// Kleinster Pegel im Spektrum. Der 8-Bit-Wert 0 bedeutet „so leise oder leiser".
pub const SPECTRUM_DB_MIN: f32 = -100.0;
/// Schrittweite des 8-Bit-Spektrums. 250 entspricht damit genau 0 dBFS, 255 sind +2 dB.
pub const SPECTRUM_DB_STEP: f32 = 0.4;
/// Untergrenze aller Pegelfelder in dBFS. Stille ergibt genau diesen Wert, nie `-inf`.
pub const LEVEL_DB_FLOOR: f32 = -120.0;

/// Mittenfrequenz einer Stufe. Bruchteile sind erlaubt, etwa zum Ablesen mit der Maus.
pub fn bin_to_hz(bin: f32) -> f32 {
    SPECTRUM_F_MIN * (bin / BINS_PER_OCTAVE as f32).exp2()
}

/// Stufe zu einer Frequenz, mit Nachkommastellen und ohne Begrenzung.
pub fn hz_to_bin(hz: f32) -> f32 {
    BINS_PER_OCTAVE as f32 * (hz / SPECTRUM_F_MIN).log2()
}

/// Nächstgelegene Stufe oder `None` außerhalb des Spektrums.
pub fn hz_to_nearest_bin(hz: f32) -> Option<usize> {
    let bin = hz_to_bin(hz).round();
    (bin >= 0.0 && bin < SPECTRUM_BINS as f32).then_some(bin as usize)
}

/// dBFS in den 8-Bit-Wert des Spektrums. NaN wird zu 0.
pub fn db_to_u8(db: f32) -> u8 {
    // Der Cast sättigt bei 0 und 255 und macht aus NaN eine 0.
    ((db - SPECTRUM_DB_MIN) / SPECTRUM_DB_STEP).round() as u8
}

/// 8-Bit-Wert des Spektrums zurück in dBFS.
pub fn u8_to_db(value: u8) -> f32 {
    SPECTRUM_DB_MIN + f32::from(value) * SPECTRUM_DB_STEP
}

/// Amplitude (1.0 = Vollaussteuerung) in dBFS, nach unten durch [`LEVEL_DB_FLOOR`] begrenzt.
pub fn amplitude_to_db(amplitude: f32) -> f32 {
    // `max` wählt bei NaN die Untergrenze.
    (20.0 * amplitude.abs().log10()).max(LEVEL_DB_FLOOR)
}

/// dBFS in Amplitude.
pub fn db_to_amplitude(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_covers_planned_range() {
        assert_eq!(bin_to_hz(0.0), 27.5);
        let top_edge = bin_to_hz(SPECTRUM_BINS as f32);
        assert!((17_700.0..17_800.0).contains(&top_edge), "{top_edge}");
    }

    #[test]
    fn known_notes_hit_their_bins() {
        assert_eq!(hz_to_nearest_bin(27.5), Some(0));
        assert_eq!(hz_to_nearest_bin(55.0), Some(36)); // A1
        assert_eq!(hz_to_nearest_bin(58.27), Some(39)); // A#1
        assert_eq!(hz_to_nearest_bin(440.0), Some(144)); // A4
        assert_eq!(hz_to_nearest_bin(20.0), None);
        assert_eq!(hz_to_nearest_bin(20_000.0), None);
    }

    #[test]
    fn every_bin_survives_the_round_trip() {
        for bin in 0..SPECTRUM_BINS {
            assert_eq!(hz_to_nearest_bin(bin_to_hz(bin as f32)), Some(bin));
        }
    }

    #[test]
    fn db_codes_are_exact_and_saturate() {
        assert_eq!(db_to_u8(0.0), 250);
        assert_eq!(db_to_u8(-100.0), 0);
        assert_eq!(db_to_u8(-500.0), 0);
        assert_eq!(db_to_u8(f32::NEG_INFINITY), 0);
        assert_eq!(db_to_u8(f32::NAN), 0);
        assert_eq!(db_to_u8(50.0), 255);
        for value in 0..=255 {
            assert_eq!(db_to_u8(u8_to_db(value)), value);
        }
    }

    #[test]
    fn silence_has_a_finite_level() {
        assert_eq!(amplitude_to_db(0.0), LEVEL_DB_FLOOR);
        assert_eq!(amplitude_to_db(f32::NAN), LEVEL_DB_FLOOR);
        assert!((amplitude_to_db(0.5) + 6.0206).abs() < 1e-3);
        assert!((db_to_amplitude(-6.0206) - 0.5).abs() < 1e-4);
    }
}
