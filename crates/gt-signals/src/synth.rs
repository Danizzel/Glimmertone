//! Einfache Instrumente. Jede Funktion mischt einen Klang ab `at` Sekunden in das Signal.

use crate::{Stereo, sin};

/// Raster des Rauschens in Hz, unabhängig von der Abtastrate des Signals.
/// Das Rauschen endet bei 16 kHz und ist damit bei jeder Rate ab 44,1 kHz gleich.
const NOISE_RATE: f64 = 32_000.0;
/// Rasterpunkte je Seite für die Interpolation.
const NOISE_TAPS: i64 = 8;

/// Zufallswert von -1 bis 1, nur von `seed` und `index` abhängig (SplitMix64).
fn random(seed: u64, index: i64) -> f32 {
    let mut z = (index as u64).wrapping_add(seed << 40).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// Rauschen zur Zeit `t`, gleichmäßig bis 16 kHz (gefensterte Sinc-Interpolation).
pub fn noise(seed: u64, t: f64) -> f32 {
    use std::f64::consts::PI;
    let x = t * NOISE_RATE;
    let base = x.floor() as i64;
    (base - NOISE_TAPS + 1..=base + NOISE_TAPS)
        .map(|k| {
            let d = x - k as f64;
            let sinc = if d.abs() < 1e-9 { 1.0 } else { (PI * d).sin() / (PI * d) };
            let window = (0.5 * PI * d / NOISE_TAPS as f64).cos().powi(2);
            random(seed, k) * (sinc * window) as f32
        })
        .sum()
}

/// Rauschen ohne tiefe Anteile.
fn bright_noise(seed: u64, t: f64) -> f32 {
    noise(seed, t) - noise(seed, t - 1.0 / 44_100.0)
}

/// Abfall auf 1/e nach `seconds`.
fn decay(t: f64, seconds: f64) -> f32 {
    (-t / seconds).exp() as f32
}

/// Weicher Anfang und weiches Ende, damit nichts knackt.
fn fade(t: f64, length: f64, attack: f64, release: f64) -> f32 {
    ((t / attack).min((length - t) / release)).clamp(0.0, 1.0) as f32
}

/// Sägezahnähnlicher Klang aus `harmonics` Obertönen, `slope` dämpft die hohen.
fn saw(hz: f64, t: f64, harmonics: usize, slope: f32) -> f32 {
    (1..=harmonics)
        .map(|n| (n as f64 * hz, (n as f32).powf(-slope)))
        .take_while(|(hz, _)| *hz < 16_000.0)
        .map(|(hz, gain)| gain * sin(hz, t))
        .sum()
}

pub fn kick(out: &mut Stereo, at: f64, gain: f32) {
    out.add(at, 0.35, 0.0, |t| {
        // Tonhöhe fällt von 160 auf 48 Hz.
        let turns = 48.0 * t + 112.0 * 0.03 * (1.0 - (-t / 0.03).exp());
        let click = 0.25 * bright_noise(11, t) * decay(t, 0.003);
        gain * (sin(1.0, turns) * decay(t, 0.12) * fade(t, 0.35, 0.001, 0.05) + click)
    });
}

pub fn snare(out: &mut Stereo, at: f64, gain: f32) {
    out.add(at, 0.25, 0.0, |t| {
        let body = 0.5 * sin(190.0, t) * decay(t, 0.05);
        gain * (body + 0.6 * noise(12, t) * decay(t, 0.06)) * fade(t, 0.25, 0.0005, 0.05)
    });
}

pub fn hat(out: &mut Stereo, at: f64, gain: f32, pan: f32) {
    out.add(at, 0.08, pan, |t| gain * 0.5 * bright_noise(13, t) * decay(t, 0.015));
}

pub fn bass(out: &mut Stereo, at: f64, seconds: f64, hz: f64, gain: f32) {
    out.add(at, seconds, 0.0, |t| gain * 0.7 * saw(hz, t, 6, 1.6) * fade(t, seconds, 0.005, 0.02));
}

pub fn pluck(out: &mut Stereo, at: f64, hz: f64, gain: f32, pan: f32) {
    out.add(at, 0.5, pan, |t| gain * saw(hz, t, 8, 1.4) * decay(t, 0.13) * fade(t, 0.5, 0.002, 0.05));
}

/// Fläche aus mehreren Tönen, leicht nach links und rechts verteilt.
pub fn pad(out: &mut Stereo, at: f64, seconds: f64, notes: &[f64], gain: f32, attack: f64) {
    for (i, hz) in notes.iter().enumerate() {
        let pan = if i % 2 == 0 { -0.4 } else { 0.4 };
        out.add(at, seconds, pan, |t| gain * saw(*hz, t, 5, 1.8) * fade(t, seconds, attack, attack));
    }
}

/// Verzerrte Gitarre: Grundton und Quinte, übersteuert.
pub fn guitar(out: &mut Stereo, at: f64, seconds: f64, hz: f64, gain: f32, pan: f32) {
    // Kleine Verstimmung, damit linke und rechte Gitarre nicht identisch sind.
    let hz = hz * (1.0 + 0.002 * f64::from(pan));
    out.add(at, seconds, pan, |t| {
        let raw = saw(hz, t, 5, 1.0) + saw(hz * 1.5, t, 4, 1.0);
        gain * (2.5 * raw).tanh() * fade(t, seconds, 0.003, 0.02)
    });
}
