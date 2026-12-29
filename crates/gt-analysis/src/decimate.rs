use std::f64::consts::PI;

/// Koeffizienten des Tiefpasses. Durchlass bis 17,7 kHz, Dämpfung etwa 80 dB.
const TAPS: usize = 63;

/// Halbiert die Abtastrate eines Stereosignals.
pub(crate) struct Halver {
    taps: [f32; TAPS],
    ring: [[f32; 2]; TAPS],
    write: usize,
    odd: bool,
}

impl Halver {
    pub fn new() -> Self {
        let mid = (TAPS / 2) as f64;
        let mut taps = std::array::from_fn(|i| {
            let d = i as f64 - mid;
            let sinc = if d == 0.0 { 0.5 } else { (0.5 * PI * d).sin() / (PI * d) };
            let x = d / (mid + 1.0);
            (sinc * bessel_i0(8.0 * (1.0 - x * x).sqrt()) / bessel_i0(8.0)) as f32
        });
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|tap| *tap /= sum);
        Self { taps, ring: [[0.0; 2]; TAPS], write: 0, odd: false }
    }

    /// Liefert für jedes zweite Eingangssample ein Ausgangssample.
    pub fn push(&mut self, sample: [f32; 2]) -> Option<[f32; 2]> {
        self.ring[self.write] = sample;
        self.write = (self.write + 1) % TAPS;
        self.odd = !self.odd;
        if self.odd {
            return None;
        }
        let mut out = [0.0; 2];
        for (i, tap) in self.taps.iter().enumerate() {
            let x = self.ring[(self.write + i) % TAPS];
            out[0] += tap * x[0];
            out[1] += tap * x[1];
        }
        Some(out)
    }

    pub fn reset(&mut self) {
        self.ring = [[0.0; 2]; TAPS];
        self.odd = false;
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_at(hz: f64, rate: f64) -> f64 {
        let mut halver = Halver::new();
        let out: Vec<f64> = (0..20_000)
            .filter_map(|i| {
                let x = (2.0 * PI * hz * f64::from(i) / rate).sin() as f32;
                halver.push([x, x]).map(|y| f64::from(y[0]))
            })
            .skip(100)
            .collect();
        (2.0 * out.iter().map(|x| x * x).sum::<f64>() / out.len() as f64).sqrt()
    }

    #[test]
    fn audible_range_passes_and_aliases_are_removed() {
        for hz in [50.0, 1_000.0, 10_000.0, 17_700.0] {
            let db = 20.0 * gain_at(hz, 88_200.0).log10();
            assert!(db.abs() < 0.1, "{hz} Hz: {db} dB");
        }
        for hz in [26_500.0, 30_000.0, 40_000.0] {
            let db = 20.0 * gain_at(hz, 88_200.0).log10();
            assert!(db < -70.0, "{hz} Hz: {db} dB");
        }
    }
}
