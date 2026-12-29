//! Linkwitz-Riley-Frequenzweiche 4. Ordnung für Bass, Mitten und Höhen.

use std::f64::consts::{PI, SQRT_2};

use gt_core::{BANDS, BASS_MID_HZ, MID_HIGH_HZ};

/// Unterhalb dieses Betrags werden Filterzustände genullt, damit beim Ausklingen keine Denormals entstehen.
/// 1e-30 entspricht -600 dBFS und ist weit unterhalb jeder hörbaren oder messbaren Grenze.
const DENORMAL_FLOOR: f64 = 1e-30;

#[inline]
fn flush_tiny(x: f64) -> f64 {
    if x.abs() >= DENORMAL_FLOOR { x } else { 0.0 }
}

/// Biquad in transponierter Direktform II mit Zustand und Koeffizienten in f64.
#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn butterworth_lowpass(cutoff_hz: f64, rate: f64) -> Self {
        let k = (PI * cutoff_hz / rate).tan();
        let k2 = k * k;
        let norm = 1.0 / (1.0 + SQRT_2 * k + k2);
        Self {
            b0: k2 * norm,
            b1: 2.0 * k2 * norm,
            b2: k2 * norm,
            a1: 2.0 * (k2 - 1.0) * norm,
            a2: (1.0 - SQRT_2 * k + k2) * norm,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn butterworth_highpass(cutoff_hz: f64, rate: f64) -> Self {
        let k = (PI * cutoff_hz / rate).tan();
        let k2 = k * k;
        let norm = 1.0 / (1.0 + SQRT_2 * k + k2);
        Self {
            b0: norm,
            b1: -2.0 * norm,
            b2: norm,
            a1: 2.0 * (k2 - 1.0) * norm,
            a2: (1.0 - SQRT_2 * k + k2) * norm,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Allpass 2. Ordnung mit derselben Phasenverschiebung wie die Summe aus LR4-Tief- und Hochpass.
    fn allpass(cutoff_hz: f64, rate: f64) -> Self {
        let k = (PI * cutoff_hz / rate).tan();
        let k2 = k * k;
        let norm = 1.0 / (1.0 + SQRT_2 * k + k2);
        let a1 = 2.0 * (k2 - 1.0) * norm;
        let a2 = (1.0 - SQRT_2 * k + k2) * norm;
        Self { b0: a2, b1: a1, b2: 1.0, a1, a2, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = flush_tiny(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = flush_tiny(self.b2 * x - self.a2 * y);
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Teilt einen Kanal laufend in Bass (< 200 Hz), Mitten und Höhen (> 2500 Hz).
pub(crate) struct BandSplitter {
    low_lp: [Biquad; 2],
    low_hp: [Biquad; 2],
    /// Hält den Bass phasengleich zur oberen Trennstufe, damit alle drei Bänder flach summieren.
    bass_align: Biquad,
    high_lp: [Biquad; 2],
    high_hp: [Biquad; 2],
}

impl BandSplitter {
    pub fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        let low = f64::from(BASS_MID_HZ);
        let high = f64::from(MID_HIGH_HZ);
        Self {
            low_lp: [Biquad::butterworth_lowpass(low, rate); 2],
            low_hp: [Biquad::butterworth_highpass(low, rate); 2],
            bass_align: Biquad::allpass(high, rate),
            high_lp: [Biquad::butterworth_lowpass(high, rate); 2],
            high_hp: [Biquad::butterworth_highpass(high, rate); 2],
        }
    }

    pub fn reset(&mut self) {
        self.low_lp.iter_mut().for_each(Biquad::reset);
        self.low_hp.iter_mut().for_each(Biquad::reset);
        self.bass_align.reset();
        self.high_lp.iter_mut().for_each(Biquad::reset);
        self.high_hp.iter_mut().for_each(Biquad::reset);
    }

    /// Liefert `[Bass, Mitten, Höhen]` für das nächste Eingangssample.
    #[inline]
    pub fn process_sample(&mut self, sample: f32) -> [f32; BANDS] {
        let x = f64::from(sample);
        let bass = self.bass_align.tick(cascade(&mut self.low_lp, x));
        let above_bass = cascade(&mut self.low_hp, x);
        let mid = cascade(&mut self.high_lp, above_bass);
        let high = cascade(&mut self.high_hp, above_bass);
        [bass as f32, mid as f32, high as f32]
    }
}

#[inline]
fn cascade(stages: &mut [Biquad; 2], x: f64) -> f64 {
    let y = stages[0].tick(x);
    stages[1].tick(y)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use gt_core::{BASS, HIGH, MID};

    use super::*;

    fn measure_gains_db(rate: u32, hz: f64) -> ([f64; BANDS], f64) {
        let mut splitter = BandSplitter::new(rate);
        let warmup = rate as usize;
        let measure = rate as usize;
        let mut band_power = [0.0f64; BANDS];
        let mut sum_power = 0.0f64;
        for i in 0..warmup + measure {
            let x = (TAU * hz * i as f64 / f64::from(rate)).sin() as f32;
            let bands = splitter.process_sample(x);
            if i >= warmup {
                for (p, y) in band_power.iter_mut().zip(bands) {
                    *p += f64::from(y) * f64::from(y);
                }
                let s = f64::from(bands[0]) + f64::from(bands[1]) + f64::from(bands[2]);
                sum_power += s * s;
            }
        }
        let to_db = |p: f64| 10.0 * (2.0 * p / measure as f64).log10();
        (band_power.map(to_db), to_db(sum_power))
    }

    #[test]
    fn bands_sum_flat_and_cross_at_minus_6_db() {
        for rate in [44_100, 48_000] {
            for hz in [40.0, 100.0, 200.0, 1_000.0, 2_500.0, 10_000.0] {
                let (_, sum_db) = measure_gains_db(rate, hz);
                assert!(sum_db.abs() < 0.02, "{rate} Hz, {hz} Hz: Summe {sum_db:.4} dB");
            }
            let (at_low, _) = measure_gains_db(rate, f64::from(BASS_MID_HZ));
            assert!((at_low[BASS] + 6.02).abs() < 0.05, "{at_low:?}");
            assert!((at_low[MID] + 6.02).abs() < 0.05, "{at_low:?}");

            let (at_high, _) = measure_gains_db(rate, f64::from(MID_HIGH_HZ));
            assert!((at_high[MID] + 6.02).abs() < 0.05, "{at_high:?}");
            assert!((at_high[HIGH] + 6.02).abs() < 0.05, "{at_high:?}");
        }
    }

    #[test]
    fn long_decay_leaves_no_denormals() {
        let mut splitter = BandSplitter::new(48_000);
        let _ = splitter.process_sample(1.0);
        for _ in 0..480_000 {
            let out = splitter.process_sample(0.0);
            assert!(out.iter().all(|y| *y == 0.0 || y.is_normal()));
        }
        let all_biquads = [
            splitter.low_lp[0],
            splitter.low_lp[1],
            splitter.low_hp[0],
            splitter.low_hp[1],
            splitter.bass_align,
            splitter.high_lp[0],
            splitter.high_lp[1],
            splitter.high_hp[0],
            splitter.high_hp[1],
        ];
        for bq in all_biquads {
            assert_eq!(bq.z1, 0.0);
            assert_eq!(bq.z2, 0.0);
        }
    }
}
