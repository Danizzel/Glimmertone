//! Selbst erzeugte Prüfsignale und Musikstücke. Keine fremde Musik, nichts wird gespeichert.
//!
//! Alles entsteht im Speicher und ist reproduzierbar: gleiche Eingaben ergeben gleiche Samples.
//! Jede Funktion beschreibt den Ton über die Zeit in Sekunden, darum klingt er bei jeder Abtastrate gleich.

mod produced;
mod songs;
pub mod synth;

pub use produced::{produced, produced_melody, produced_with};
pub use songs::*;

use std::f64::consts::TAU;

/// Stereosignal, je Kanal ein Puffer. 1.0 ist Vollaussteuerung.
#[derive(Clone, Debug, PartialEq)]
pub struct Stereo {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Stereo {
    pub fn silence(rate: u32, seconds: f64) -> Self {
        let frames = (seconds * f64::from(rate)).round() as usize;
        Self { rate, left: vec![0.0; frames], right: vec![0.0; frames] }
    }

    pub fn frames(&self) -> usize {
        self.left.len()
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    /// Abwechselnd links und rechts, wie es Windows liefert.
    pub fn interleaved(&self) -> Vec<f32> {
        self.left.iter().zip(&self.right).flat_map(|(l, r)| [*l, *r]).collect()
    }

    /// Größter Betrag beider Kanäle.
    pub fn peak(&self) -> f32 {
        self.left.iter().chain(&self.right).fold(0.0, |max, x| max.max(x.abs()))
    }

    pub fn scale(&mut self, gain: f32) {
        self.left.iter_mut().chain(&mut self.right).for_each(|x| *x *= gain);
    }

    /// Hängt ein weiteres Signal mit gleicher Abtastrate an.
    pub fn append(&mut self, other: &Stereo) {
        assert_eq!(self.rate, other.rate, "Abtastraten müssen gleich sein");
        self.left.extend_from_slice(&other.left);
        self.right.extend_from_slice(&other.right);
    }

    /// Mischt eine Stimme dazu. `voice` bekommt die Zeit seit `start` in Sekunden.
    /// `pan` reicht von -1 (links) über 0 (Mitte, beide Kanäle voll) bis 1 (rechts).
    pub fn add(&mut self, start: f64, seconds: f64, pan: f32, mut voice: impl FnMut(f64) -> f32) {
        let rate = f64::from(self.rate);
        let first = (start * rate).ceil().max(0.0) as usize;
        let end = (((start + seconds) * rate).ceil().max(0.0) as usize).min(self.frames());
        let gain_left = (1.0 - pan).min(1.0);
        let gain_right = (1.0 + pan).min(1.0);
        for i in first..end {
            let x = voice(i as f64 / rate - start);
            self.left[i] += gain_left * x;
            self.right[i] += gain_right * x;
        }
    }
}

/// Sinus zur Zeit `t`. Die Phase wird in f64 gerechnet, damit lange Signale sauber bleiben.
pub(crate) fn sin(hz: f64, t: f64) -> f32 {
    ((hz * t).fract() * TAU).sin() as f32
}

/// Einzelton mit fester Amplitude und Lage.
pub fn tone(rate: u32, hz: f64, amplitude: f32, pan: f32, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    out.add(0.0, seconds, pan, |t| amplitude * sin(hz, t));
    out
}

/// Mehrere Töne gleichzeitig, jeder mit derselben Amplitude, in der Mitte.
pub fn chord(rate: u32, hz: &[f64], amplitude: f32, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    for hz in hz {
        out.add(0.0, seconds, 0.0, |t| amplitude * sin(*hz, t));
    }
    out
}

/// Gleitender Ton von `from` bis `to`, jede Oktave dauert gleich lang.
pub fn sweep(rate: u32, from: f64, to: f64, amplitude: f32, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    let growth = (to / from).ln() / seconds;
    out.add(0.0, seconds, 0.0, |t| {
        let turns = from * ((growth * t).exp() - 1.0) / growth;
        amplitude * (turns.fract() * TAU).sin() as f32
    });
    out
}

/// Frequenz von [`sweep`] zur Zeit `t`.
pub fn sweep_hz(from: f64, to: f64, seconds: f64, t: f64) -> f64 {
    from * (to / from).powf(t / seconds)
}

/// Tonleiter von tief links nach hoch rechts: vier Töne in der Sekunde, nach 16 Tönen beginnt sie von vorn.
pub fn ladder(rate: u32, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    for i in 0..(seconds / 0.25) as usize {
        let step = (i % 16) as f64 / 15.0;
        // Von 55 Hz sieben Oktaven hinauf.
        let hz = 55.0 * (7.0 * step).exp2();
        out.add(0.25 * i as f64, 0.24, (2.0 * step - 1.0) as f32, |t| {
            let edge = (t / 0.004).min((0.24 - t) / 0.02).clamp(0.0, 1.0);
            (0.45 * edge * (-t / 0.15).exp() * (std::f64::consts::TAU * hz * t).sin()) as f32
        });
    }
    out
}

/// Links und rechts dasselbe mit umgekehrtem Vorzeichen (Korrelation -1).
pub fn antiphase(rate: u32, hz: f64, amplitude: f32, seconds: f64) -> Stereo {
    let mut out = tone(rate, hz, amplitude, 0.0, seconds);
    out.right.iter_mut().for_each(|x| *x = -*x);
    out
}

/// Rauschen, links und rechts unabhängig (Korrelation etwa 0).
pub fn wide_noise(rate: u32, amplitude: f32, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    out.add(0.0, seconds, -1.0, |t| amplitude * synth::noise(1, t));
    out.add(0.0, seconds, 1.0, |t| amplitude * synth::noise(2, t));
    out
}

/// Klickspur. Der erste Klick liegt bei `offset` Sekunden.
pub fn clicks(rate: u32, bpm: f64, offset: f64, seconds: f64) -> Stereo {
    let mut out = Stereo::silence(rate, seconds);
    let mut at = offset;
    while at < seconds {
        out.add(at, 0.03, 0.0, |t| 0.8 * sin(1_000.0, t) * (-t * 200.0).exp() as f32);
        at += 60.0 / bpm;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn tone_has_requested_level_and_position() {
        let left = tone(48_000, 440.0, 0.5, -1.0, 1.0);
        assert_eq!(left.frames(), 48_000);
        assert!((rms(&left.left) - 0.5 / 2f32.sqrt()).abs() < 1e-3);
        assert_eq!(rms(&left.right), 0.0);
        let half = tone(48_000, 440.0, 0.5, 0.5, 1.0);
        assert!((rms(&half.left) / rms(&half.right) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn signals_do_not_depend_on_the_sample_rate() {
        for make in [|r| wide_noise(r, 0.5, 1.0), |r| sweep(r, 50.0, 10_000.0, 0.5, 1.0)] {
            let (a, b) = (rms(&make(44_100).left), rms(&make(96_000).left));
            assert!((a / b - 1.0).abs() < 0.03, "{a} {b}");
        }
    }

    #[test]
    fn click_track_has_the_right_number_of_clicks() {
        let track = clicks(44_100, 120.0, 0.25, 10.0);
        let gap = (0.1 * 44_100.0) as usize;
        let mut last = None;
        let mut count = 0;
        for (i, x) in track.left.iter().enumerate() {
            if x.abs() > 0.2 {
                count += usize::from(last.is_none_or(|l| i - l > gap));
                last = Some(i);
            }
        }
        assert_eq!(count, 20);
    }

    #[test]
    fn interleaving_and_append_keep_order() {
        let mut a = Stereo { rate: 8, left: vec![1.0], right: vec![2.0] };
        a.append(&Stereo { rate: 8, left: vec![3.0], right: vec![4.0] });
        assert_eq!(a.interleaved(), [1.0, 2.0, 3.0, 4.0]);
    }
}
