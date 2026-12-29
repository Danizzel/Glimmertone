//! Pegel, Bänder, Stereobreite und Korrelation.

use std::f64::consts::PI;

use gt_core::{BANDS, CHANNELS, FeatureFrame, HOP, flags, scale};

use crate::{Hop, bands::BandSplitter};

/// Länge des gleitenden Leistungsfensters in Hops (85 ms bei 48 kHz, 93 ms bei 44,1 kHz).
/// Lang genug für stabile 40-Hz-Pegel und Korrelation, kurz genug für > 40 dB Abfall binnen 150 ms.
const WINDOW_HOPS: usize = 8;
/// Schwellwert für `flags::SILENT`: -96 dBFS in linearer Amplitude.
const SILENT_AMPLITUDE: f32 = 1.584_893_2e-5;
/// Kleinste berücksichtigte Leistung für Breite und Korrelation (vermeidet Division durch null).
const POWER_EPS: f64 = 1e-24;

#[derive(Clone, Copy, Default)]
struct HopPower {
    channel: [f64; CHANNELS],
    band: [f64; BANDS],
    lr: f64,
    mid: f64,
    side: f64,
}

/// Füllt `rms_db`, `peak_db`, `band_rms_db`, `band_peak_db`, `width`, `correlation` und `SILENT`.
pub struct Levels {
    splitter: [BandSplitter; CHANNELS],
    history: [HopPower; WINDOW_HOPS],
    /// Einseitiges Halbhann-Fenster: höchstes Gewicht auf dem neuesten Hop, weich abfallend.
    weights: [f64; WINDOW_HOPS],
    write: usize,
}

impl Levels {
    /// `rate` ist die Rate der Analyse (44,1 oder 48 kHz).
    pub fn new(rate: u32) -> Self {
        let mut weights = [0.0f64; WINDOW_HOPS];
        let mut sum = 0.0;
        for (age, slot) in weights.iter_mut().enumerate() {
            let w = 0.5 * (1.0 + (PI * age as f64 / WINDOW_HOPS as f64).cos());
            *slot = w;
            sum += w;
        }
        weights.iter_mut().for_each(|w| *w /= sum);
        Self {
            splitter: [BandSplitter::new(rate), BandSplitter::new(rate)],
            history: [HopPower::default(); WINDOW_HOPS],
            weights,
            write: 0,
        }
    }

    /// Vergisst alles nach einem Aussetzer.
    pub fn reset(&mut self) {
        self.splitter.iter_mut().for_each(BandSplitter::reset);
        self.history.fill(HopPower::default());
        self.write = 0;
    }

    pub fn process(&mut self, hop: &Hop, frame: &mut FeatureFrame) {
        let [left, right] = hop.new_samples();
        let mut peak = [0.0f32; CHANNELS];
        let mut band_peak = [0.0f32; BANDS];
        let mut current = HopPower::default();

        for (&l, &r) in left.iter().zip(right) {
            peak[0] = peak[0].max(l.abs());
            peak[1] = peak[1].max(r.abs());

            let lf = f64::from(l);
            let rf = f64::from(r);
            current.channel[0] += lf * lf;
            current.channel[1] += rf * rf;
            current.lr += lf * rf;
            let m = 0.5 * (lf + rf);
            let s = 0.5 * (lf - rf);
            current.mid += m * m;
            current.side += s * s;

            let bl = self.splitter[0].process_sample(l);
            let br = self.splitter[1].process_sample(r);
            for b in 0..BANDS {
                band_peak[b] = band_peak[b].max(bl[b].abs()).max(br[b].abs());
                let blf = f64::from(bl[b]);
                let brf = f64::from(br[b]);
                current.band[b] += blf * blf + brf * brf;
            }
        }

        let inv_hop = 1.0 / HOP as f64;
        current.channel.iter_mut().for_each(|p| *p *= inv_hop);
        current.band.iter_mut().for_each(|p| *p *= inv_hop);
        current.lr *= inv_hop;
        current.mid *= inv_hop;
        current.side *= inv_hop;

        self.history[self.write] = current;

        let mut avg = HopPower::default();
        for (age, &weight) in self.weights.iter().enumerate() {
            let idx = (self.write + WINDOW_HOPS - age) % WINDOW_HOPS;
            let h = &self.history[idx];
            avg.channel[0] += weight * h.channel[0];
            avg.channel[1] += weight * h.channel[1];
            for b in 0..BANDS {
                avg.band[b] += weight * h.band[b];
            }
            avg.lr += weight * h.lr;
            avg.mid += weight * h.mid;
            avg.side += weight * h.side;
        }
        self.write = (self.write + 1) % WINDOW_HOPS;

        // Ein Sinus mit Amplitude 1 hat Leistung 0,5; Faktor 2 legt ihn genau auf 0 dBFS.
        frame.rms_db = [power_to_db(2.0 * avg.channel[0]), power_to_db(2.0 * avg.channel[1])];
        frame.peak_db = [scale::amplitude_to_db(peak[0]), scale::amplitude_to_db(peak[1])];
        // Bei den Bändern summieren wir L² + R²: gleicher Sinus auf beiden Kanälen ergibt 1,0 (0 dB),
        // auf nur einem Kanal 0,5 (-3,01 dB).
        for b in 0..BANDS {
            frame.band_rms_db[b] = power_to_db(avg.band[b]);
            frame.band_peak_db[b] = scale::amplitude_to_db(band_peak[b]);
        }

        let ms_total = avg.mid + avg.side;
        frame.width = if ms_total > POWER_EPS { (avg.side / ms_total).clamp(0.0, 1.0) as f32 } else { 0.0 };

        let l_silent = avg.channel[0] <= POWER_EPS;
        let r_silent = avg.channel[1] <= POWER_EPS;
        frame.correlation = match (l_silent, r_silent) {
            (true, true) => 1.0,
            (true, false) | (false, true) => 0.0,
            (false, false) => (avg.lr / (avg.channel[0] * avg.channel[1]).sqrt()).clamp(-1.0, 1.0) as f32,
        };

        if peak[0].max(peak[1]) < SILENT_AMPLITUDE {
            frame.flags |= flags::SILENT;
        } else {
            frame.flags &= !flags::SILENT;
        }
    }
}

fn power_to_db(power: f64) -> f32 {
    if power <= 0.0 {
        return scale::LEVEL_DB_FLOOR;
    }
    (10.0 * power.log10() as f32).max(scale::LEVEL_DB_FLOOR)
}
