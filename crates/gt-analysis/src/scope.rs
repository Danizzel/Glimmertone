//! Vektorskop-Raster.

use gt_core::{FeatureFrame, HOP, SCOPE_SIZE, flags};

use crate::Hop;

/// Samples pro Aktualisierung (jeder zweite Frame).
const UPDATE_SAMPLES: usize = 2 * HOP;
/// Untere Grenze für `scope_range`, damit Rauschen in der Stille nicht aufgeblasen wird.
const MIN_RANGE: f32 = 0.01;
/// Zeitkonstante für das Absinken von `scope_range` in Sekunden (mehrere Sekunden für 26 dB Abfall).
const RANGE_DECAY_SECONDS: f64 = 1.2;
/// Schwellwert unterhalb dessen ein Frame als still gilt (-96 dBFS).
const SILENT_AMPLITUDE: f32 = 1.584_893_2e-5;
/// Höchstzahl an Zwischenpunkten je Sample-Übergang.
const MAX_SUBSTEPS: usize = 48;
/// Spreizfaktor der logarithmischen Dichtekompression für Strich und Wolke zugleich.
const DENSITY_GAIN: f32 = 8.0;

/// Füllt `scope` in jedem zweiten Frame und setzt dann `SCOPE_UPDATED`.
pub struct Scope {
    decay: f32,
    range: f32,
    /// Wechselt pro Hop; bei `true` liegen zwei frische Hops vor und das Raster wird berechnet.
    ready: bool,
    /// Nach `reset` wird das alte Raster im weiterverwendeten Frame beim ersten Hop gelöscht.
    just_reset: bool,
    density: Box<[[f32; SCOPE_SIZE]; SCOPE_SIZE]>,
}

impl Scope {
    /// `rate` ist die Rate der Analyse (44,1 oder 48 kHz).
    pub fn new(rate: u32) -> Self {
        let dt = UPDATE_SAMPLES as f64 / f64::from(rate);
        Self {
            decay: (-dt / RANGE_DECAY_SECONDS).exp() as f32,
            range: 1.0,
            ready: false,
            just_reset: false,
            density: Box::new([[0.0; SCOPE_SIZE]; SCOPE_SIZE]),
        }
    }

    /// Vergisst alles nach einem Aussetzer.
    pub fn reset(&mut self) {
        self.range = 1.0;
        self.ready = false;
        self.just_reset = true;
        self.clear_density();
    }

    pub fn process(&mut self, hop: &Hop, frame: &mut FeatureFrame) {
        if !self.ready {
            self.ready = true;
            frame.flags &= !flags::SCOPE_UPDATED;
            if self.just_reset {
                frame.scope = [[0; SCOPE_SIZE]; SCOPE_SIZE];
                frame.scope_range = self.range;
                self.just_reset = false;
            }
            return;
        }
        self.ready = false;
        self.just_reset = false;

        let [left, right] = hop.history.latest(UPDATE_SAMPLES);
        let mut peak = 0.0f32;
        for (&l, &r) in left.iter().zip(right) {
            let x = 0.5 * (r - l);
            let y = 0.5 * (l + r);
            peak = peak.max(x.abs()).max(y.abs());
        }

        // Sofort hoch bei lauterem Signal, langsam abwärts bis zur Untergrenze.
        self.range = (self.range * self.decay).max(peak).max(MIN_RANGE);
        frame.scope_range = self.range;
        frame.flags |= flags::SCOPE_UPDATED;

        if peak < SILENT_AMPLITUDE {
            frame.scope = [[0; SCOPE_SIZE]; SCOPE_SIZE];
            return;
        }

        self.clear_density();
        let inv_range = 1.0 / self.range;
        let max_coord = (SCOPE_SIZE - 1) as f32;
        let to_grid = |l: f32, r: f32| -> (f32, f32) {
            let x = 0.5 * (r - l) * inv_range;
            let y = 0.5 * (l + r) * inv_range;
            let gx = (0.5 * x + 0.5).clamp(0.0, 1.0) * max_coord;
            let gy = (-0.5 * y + 0.5).clamp(0.0, 1.0) * max_coord;
            (gx, gy)
        };

        let (mut prev_x, mut prev_y) = to_grid(left[0], right[0]);
        self.splat(prev_x, prev_y, 1.0);
        for (&l, &r) in left[1..].iter().zip(&right[1..]) {
            let (gx, gy) = to_grid(l, r);
            let dist = (gx - prev_x).abs().max((gy - prev_y).abs());
            let steps = (dist.ceil() as usize).clamp(1, MAX_SUBSTEPS);
            let weight = 1.0 / steps as f32;
            let inv_steps = weight;
            for s in 1..=steps {
                let t = s as f32 * inv_steps;
                self.splat(prev_x + t * (gx - prev_x), prev_y + t * (gy - prev_y), weight);
            }
            prev_x = gx;
            prev_y = gy;
        }

        let mut max_density = 0.0f32;
        for row in self.density.iter() {
            for &value in row {
                max_density = max_density.max(value);
            }
        }
        if max_density <= 0.0 {
            frame.scope = [[0; SCOPE_SIZE]; SCOPE_SIZE];
            return;
        }

        let inv_log_max = 255.0 / (DENSITY_GAIN * max_density).ln_1p();
        for (dst_row, src_row) in frame.scope.iter_mut().zip(self.density.iter()) {
            for (dst, &d) in dst_row.iter_mut().zip(src_row.iter()) {
                *dst = if d > 0.0 { ((DENSITY_GAIN * d).ln_1p() * inv_log_max).round() as u8 } else { 0 };
            }
        }
    }

    fn clear_density(&mut self) {
        for row in self.density.iter_mut() {
            row.fill(0.0);
        }
    }

    /// Bilineare Verteilung auf die vier umliegenden Zellen.
    #[inline]
    fn splat(&mut self, gx: f32, gy: f32, weight: f32) {
        let last = SCOPE_SIZE - 2;
        let ix = (gx.floor() as usize).min(last);
        let iy = (gy.floor() as usize).min(last);
        let fx = (gx - ix as f32).clamp(0.0, 1.0);
        let fy = (gy - iy as f32).clamp(0.0, 1.0);
        let wx0 = 1.0 - fx;
        let wy0 = 1.0 - fy;
        self.density[iy][ix] += weight * wx0 * wy0;
        self.density[iy][ix + 1] += weight * fx * wy0;
        self.density[iy + 1][ix] += weight * wx0 * fy;
        self.density[iy + 1][ix + 1] += weight * fx * fy;
    }
}
