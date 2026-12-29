//! Wellenkurven für Bass, Mitten und Höhen.

use gt_core::{BANDS, BASS, FeatureFrame, HIGH, MID, WAVE_POINTS, flags, scale};

use crate::{Hop, bands::BandSplitter};

/// Abstand zwischen zwei Aufnahmen in Hops.
/// Bei 48 kHz: 30 ms / 106,67 ms = 28,125 %; bei 44,1 kHz: 30 ms / 116,10 ms = 25,84 % (beides < 30 %).
const CAPTURE_HOPS: usize = 10;
/// Länge des lokalen Bandpuffers in Sekunden (unter der Grenze von 0,4 s). Vor dem Bassfenster bleiben 30 ms für
/// die Suche nach dem Nulldurchgang, das reicht für eine ganze Schwingung ab 34 Hz.
const BUFFER_SECONDS: f64 = 0.060;
/// Fensterdauern für Bass, Mitten und Höhen in Sekunden (als f32 wie in `FeatureFrame`).
const WINDOW_SECONDS: [f32; BANDS] = [0.030, 0.012, 0.004];
/// Höchste erlaubte Verstärkung der Wellenkurve in dB, damit Stille flach bleibt.
const MAX_GAIN_DB: f32 = 30.0;
const WAVE_FLAGS_MASK: u32 =
    (flags::WAVE_UPDATED << BASS) | (flags::WAVE_UPDATED << MID) | (flags::WAVE_UPDATED << HIGH);

/// Füllt `wave`, `wave_start`, `wave_seconds` und setzt `WAVE_UPDATED << band`.
pub struct Wave {
    rate: u32,
    splitter: BandSplitter,
    /// Doppelte Ringpuffer wie in `History`, damit der Ausschnitt immer zusammenhängt.
    ring: [Vec<f32>; BANDS],
    capacity: usize,
    write: usize,
    hops_since_capture: usize,
    just_reset: bool,
    min_peak: f32,
    scratch: [f32; WAVE_POINTS],
}

impl Wave {
    /// `rate` ist die Rate der Analyse (44,1 oder 48 kHz).
    pub fn new(rate: u32) -> Self {
        // +1 Sample als rechter Rand für die lineare Interpolation über die volle Spanne.
        let capacity = (BUFFER_SECONDS * f64::from(rate)).round() as usize + 1;
        Self {
            rate,
            splitter: BandSplitter::new(rate),
            ring: std::array::from_fn(|_| vec![0.0; 2 * capacity]),
            capacity,
            write: 0,
            hops_since_capture: 0,
            just_reset: false,
            min_peak: scale::db_to_amplitude(-MAX_GAIN_DB),
            scratch: [0.0; WAVE_POINTS],
        }
    }

    /// Vergisst alles nach einem Aussetzer und nullt den lokalen Tonpuffer.
    pub fn reset(&mut self) {
        self.splitter.reset();
        self.ring.iter_mut().for_each(|buf| buf.fill(0.0));
        self.write = 0;
        self.hops_since_capture = 0;
        self.just_reset = true;
    }

    pub fn process(&mut self, hop: &Hop, frame: &mut FeatureFrame) {
        let [left, right] = hop.new_samples();
        for (&l, &r) in left.iter().zip(right) {
            let bands = self.splitter.process_sample(0.5 * (l + r));
            for (ring, x) in self.ring.iter_mut().zip(bands) {
                ring[self.write] = x;
                ring[self.write + self.capacity] = x;
            }
            self.write = (self.write + 1) % self.capacity;
        }

        self.hops_since_capture += 1;
        if self.hops_since_capture < CAPTURE_HOPS {
            frame.flags &= !WAVE_FLAGS_MASK;
            if self.just_reset {
                frame.wave = [[0; WAVE_POINTS]; BANDS];
                frame.wave_start = [0; BANDS];
                frame.wave_seconds = [0.0; BANDS];
                self.just_reset = false;
            }
            return;
        }
        self.hops_since_capture = 0;
        self.just_reset = false;

        let rate = f64::from(self.rate);
        let end_pos = hop.end_pos();
        // Globale Sample-Position des ältesten Samples (Index 0 im aktuellen Ausschnitt).
        let origin = end_pos.saturating_sub(self.capacity as u64);
        let last_idx = (self.capacity - 1) as f64;

        let bass_samples = f64::from(WINDOW_SECONDS[BASS]) * rate;
        let bass_max_start = (last_idx - bass_samples).max(0.0);
        let bass_pos = find_rising_zero(self.slice(BASS), 0.0, bass_max_start, bass_max_start);
        let bass_start = origin + bass_pos.round() as u64;
        self.capture_band(BASS, bass_pos, bass_samples, bass_start, frame);

        // Mitten und Höhen bleiben streng innerhalb des gerundeten Bassfensters, damit die Vereinigung
        // aller drei Fenster nie größer ist als das Bassfenster selbst.
        let bass_rel = (bass_start - origin) as f64;
        for band in [MID, HIGH] {
            let band_samples = f64::from(WINDOW_SECONDS[band]) * rate;
            let max_offset =
                ((f64::from(WINDOW_SECONDS[BASS]) - f64::from(WINDOW_SECONDS[band])) * rate).floor().max(0.0);
            let min_pos = bass_rel;
            let max_pos = (bass_rel + max_offset).min(last_idx - band_samples).max(min_pos);
            let preferred = 0.5 * (min_pos + max_pos);
            let pos = find_rising_zero(self.slice(band), min_pos, max_pos, preferred);
            let start = (origin + pos.round() as u64).clamp(bass_start, bass_start + max_offset as u64);
            self.capture_band(band, pos, band_samples, start, frame);
        }
    }

    fn slice(&self, band: usize) -> &[f32] {
        let end = self.write + self.capacity;
        &self.ring[band][end - self.capacity..end]
    }

    fn capture_band(
        &mut self,
        band: usize,
        start_pos: f64,
        span_samples: f64,
        wave_start: u64,
        frame: &mut FeatureFrame,
    ) {
        let end = self.write + self.capacity;
        let buf = &self.ring[band][end - self.capacity..end];
        let step = span_samples / (WAVE_POINTS - 1) as f64;
        let mut peak = 0.0f32;
        for (i, slot) in self.scratch.iter_mut().enumerate() {
            let y = sample_linear(buf, start_pos + i as f64 * step);
            *slot = y;
            peak = peak.max(y.abs());
        }

        let scale_factor = 127.0 / peak.max(self.min_peak);
        for (dst, &y) in frame.wave[band].iter_mut().zip(&self.scratch) {
            *dst = (y * scale_factor).round().clamp(-127.0, 127.0) as i8;
        }
        frame.wave_start[band] = wave_start;
        frame.wave_seconds[band] = WINDOW_SECONDS[band];
        frame.flags |= flags::WAVE_UPDATED << band;
    }
}

/// Sucht im Bereich `[min_pos, max_pos]` den stärksten steigenden Nulldurchgang (interpoliert).
/// Gibt es keinen, wird die steigende Stelle am nächsten an null gewählt, sonst `fallback`.
fn find_rising_zero(buf: &[f32], min_pos: f64, max_pos: f64, fallback: f64) -> f64 {
    let first = (min_pos.floor() as usize).min(buf.len().saturating_sub(2));
    let last = (max_pos.ceil() as usize).min(buf.len().saturating_sub(2));

    let mut best: Option<(f64, f32)> = None;
    for i in first..=last {
        let a = buf[i];
        let b = buf[i + 1];
        if a <= 0.0 && b > 0.0 {
            let slope = b - a;
            let pos = i as f64 + f64::from(-a / slope);
            if pos >= min_pos && pos <= max_pos {
                let better = match best {
                    None => true,
                    Some((prev_pos, prev_slope)) => {
                        slope > prev_slope * 1.001
                            || ((slope - prev_slope).abs() <= prev_slope * 0.001
                                && (pos - fallback).abs() < (prev_pos - fallback).abs())
                    }
                };
                if better {
                    best = Some((pos, slope));
                }
            }
        }
    }
    if let Some((pos, _)) = best {
        return pos;
    }

    // Kein Nulldurchgang im Bereich: bei Stille den Standardpunkt nehmen, sonst kleinster Betrag mit Steigung.
    let first_idx = (min_pos.ceil() as usize).min(buf.len().saturating_sub(1));
    let last_idx = (max_pos.floor() as usize).min(buf.len().saturating_sub(1));
    if first_idx > last_idx || buf[first_idx..=last_idx].iter().all(|x| *x == 0.0) {
        return fallback.clamp(min_pos, max_pos);
    }

    let mut best_rising: Option<(usize, f32)> = None;
    let mut best_any = (first_idx, buf[first_idx].abs());
    for i in first_idx..=last_idx {
        let mag = buf[i].abs();
        if mag < best_any.1 {
            best_any = (i, mag);
        }
        if i + 1 < buf.len() && buf[i + 1] > buf[i] && best_rising.is_none_or(|(_, m)| mag < m) {
            best_rising = Some((i, mag));
        }
    }
    best_rising.map_or(best_any.0, |(i, _)| i) as f64
}

#[inline]
fn sample_linear(buf: &[f32], pos: f64) -> f32 {
    let last = buf.len() - 1;
    let clamped = pos.clamp(0.0, last as f64);
    let i = (clamped.floor() as usize).min(last - 1);
    let frac = (clamped - i as f64) as f32;
    buf[i] + frac * (buf[i + 1] - buf[i])
}
