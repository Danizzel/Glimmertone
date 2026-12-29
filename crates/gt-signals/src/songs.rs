//! Kurze, selbst erzeugte Musikstücke mit bekanntem Tempo und Takt.

use crate::{Stereo, synth};

/// Stilrichtung eines Teststücks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Electronic,
    HipHop,
    Rock,
    /// Flächen ohne Schlag.
    Ambient,
    /// 3/4-Takt.
    Waltz,
    /// 6/8-Takt, gezählt in zwei punktierten Vierteln.
    SixEight,
}

impl Style {
    pub const ALL: [Style; 6] =
        [Self::Electronic, Self::HipHop, Self::Rock, Self::Ambient, Self::Waltz, Self::SixEight];

    pub fn name(self) -> &'static str {
        match self {
            Self::Electronic => "elektronisch",
            Self::HipHop => "hiphop",
            Self::Rock => "rock",
            Self::Ambient => "ambient",
            Self::Waltz => "walzer",
            Self::SixEight => "sechsachtel",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == name)
    }
}

/// Sollwerte eines Stücks. Alle Zeiten in Sekunden.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Truth {
    /// 0 = ohne festes Tempo.
    pub bpm: f64,
    /// Wie im `FeatureFrame`: 4 = 4/4, 3 = 3/4, 2 = 6/8, 0 = kein Takt.
    pub beats_per_bar: u32,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
    pub kicks: Vec<f64>,
    pub snares: Vec<f64>,
    pub hats: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub style: Style,
    pub audio: Stereo,
    pub truth: Truth,
}

/// Größter Betrag jedes Stücks.
pub const SONG_PEAK: f32 = 0.8;

fn midi(note: i32) -> f64 {
    440.0 * 2f64.powf(f64::from(note - 69) / 12.0)
}

fn notes<const N: usize>(root: i32, steps: [i32; N]) -> [f64; N] {
    steps.map(|step| midi(root + step))
}

const MAJOR: [i32; 3] = [0, 4, 7];
const MINOR: [i32; 3] = [0, 3, 7];

/// Grundton (MIDI, tiefe Lage) und Dreiklang je Takt: Am, F, C, G.
const PROGRESSION: [(i32, [i32; 3]); 4] = [(33, MINOR), (29, MAJOR), (36, MAJOR), (31, MAJOR)];

struct Sequencer {
    out: Stereo,
    truth: Truth,
    lead_in: f64,
    /// Sekunden je Schlag.
    beat: f64,
}

impl Sequencer {
    fn new(rate: u32, seconds: f64, bpm: f64, beats_per_bar: u32, lead_in: f64) -> Self {
        let beat = 60.0 / bpm;
        let count = ((seconds - lead_in) / beat).ceil().max(0.0) as usize;
        let beats: Vec<f64> = (0..count).map(|i| lead_in + i as f64 * beat).collect();
        let downbeats = beats.iter().copied().step_by(beats_per_bar as usize).collect();
        let truth = Truth { bpm, beats_per_bar, beats, downbeats, ..Truth::default() };
        Self { out: Stereo::silence(rate, seconds), truth, lead_in, beat }
    }

    fn bars(&self) -> usize {
        self.truth.downbeats.len()
    }

    /// Zeit eines Schlags innerhalb eines Takts, Bruchteile erlaubt.
    fn at(&self, bar: usize, beat: f64) -> f64 {
        self.lead_in + (bar as f64 * f64::from(self.truth.beats_per_bar) + beat) * self.beat
    }

    fn kick(&mut self, bar: usize, beat: f64, gain: f32) {
        let at = self.at(bar, beat);
        if at < self.out.seconds() {
            synth::kick(&mut self.out, at, gain);
            self.truth.kicks.push(at);
        }
    }

    fn snare(&mut self, bar: usize, beat: f64, gain: f32) {
        let at = self.at(bar, beat);
        if at < self.out.seconds() {
            synth::snare(&mut self.out, at, gain);
            self.truth.snares.push(at);
        }
    }

    fn hat(&mut self, bar: usize, beat: f64, gain: f32, pan: f32) {
        let at = self.at(bar, beat);
        if at < self.out.seconds() {
            synth::hat(&mut self.out, at, gain, pan);
            self.truth.hats.push(at);
        }
    }

    fn finish(mut self, style: Style) -> Song {
        let peak = self.out.peak();
        if peak > 0.0 {
            self.out.scale(SONG_PEAK / peak);
        }
        Song { style, audio: self.out, truth: self.truth }
    }
}

/// Leise Flächen ohne Schlag, dann setzt nach `quiet` Sekunden alles auf einmal ein.
pub fn build_up(rate: u32, quiet: f64, seconds: f64) -> Stereo {
    let mut out = song(Style::Ambient, rate, quiet.min(seconds)).audio;
    out.scale(0.22);
    out.append(&song(Style::Electronic, rate, (seconds - quiet).max(0.0)).audio);
    out
}

/// Erzeugt ein Stück von `seconds` Länge im üblichen Tempo der Stilrichtung.
pub fn song(style: Style, rate: u32, seconds: f64) -> Song {
    let bpm = match style {
        Style::Electronic => 128.0,
        Style::HipHop => 88.0,
        Style::Rock => 140.0,
        Style::Ambient => 0.0,
        Style::Waltz => 108.0,
        Style::SixEight => 72.0,
    };
    song_at(style, rate, seconds, bpm)
}

/// Wie [`song`], aber mit eigenem Tempo. Es beginnt mit einer kurzen Pause, damit der Taktanfang
/// nicht zufällig auf dem ersten Sample liegt. [`Style::Ambient`] hat kein Tempo.
pub fn song_at(style: Style, rate: u32, seconds: f64, bpm: f64) -> Song {
    match style {
        Style::Electronic => electronic(rate, seconds, bpm),
        Style::HipHop => hip_hop(rate, seconds, bpm),
        Style::Rock => rock(rate, seconds, bpm),
        Style::Ambient => ambient(rate, seconds),
        Style::Waltz => waltz(rate, seconds, bpm),
        Style::SixEight => six_eight(rate, seconds, bpm),
    }
}

fn electronic(rate: u32, seconds: f64, bpm: f64) -> Song {
    let mut s = Sequencer::new(rate, seconds, bpm, 4, 0.30);
    for bar in 0..s.bars() {
        let (root, triad) = PROGRESSION[bar % 4];
        let (start, beat) = (s.at(bar, 0.0), s.beat);
        synth::pad(&mut s.out, start, 4.0 * beat, &notes(root + 24, triad), 0.10, 0.03);
        for i in 0..4 {
            let i = f64::from(i);
            s.kick(bar, i, 0.9);
            s.hat(bar, i + 0.5, 0.45, 0.35);
            let at = s.at(bar, i + 0.5);
            synth::bass(&mut s.out, at, 0.45 * beat, midi(root), 0.45);
        }
        s.snare(bar, 1.0, 0.4);
        s.snare(bar, 3.0, 0.4);
        for i in 0..8usize {
            let at = s.at(bar, i as f64 * 0.5);
            let note = root + 36 + triad[i % 3] + if i % 4 == 3 { 12 } else { 0 };
            synth::pluck(&mut s.out, at, midi(note), 0.13, if i % 2 == 0 { -0.7 } else { 0.7 });
        }
    }
    s.finish(Style::Electronic)
}

fn hip_hop(rate: u32, seconds: f64, bpm: f64) -> Song {
    let mut s = Sequencer::new(rate, seconds, bpm, 4, 0.45);
    for bar in 0..s.bars() {
        let (root, triad) = PROGRESSION[bar % 4];
        let (start, beat) = (s.at(bar, 0.0), s.beat);
        for at in [0.0, 1.5, 2.5] {
            s.kick(bar, at, if at == 0.0 { 0.95 } else { 0.7 });
        }
        s.snare(bar, 1.0, 0.65);
        s.snare(bar, 3.0, 0.65);
        for i in 0..4 {
            s.hat(bar, f64::from(i), 0.35, -0.3);
            // Leicht verzögerte Achtel (Swing).
            s.hat(bar, f64::from(i) + 0.58, 0.22, -0.3);
        }
        synth::bass(&mut s.out, start, 1.4 * beat, midi(root), 0.55);
        synth::bass(&mut s.out, start + 2.5 * beat, 1.2 * beat, midi(root), 0.45);
        synth::pad(&mut s.out, start, 3.5 * beat, &notes(root + 24, triad), 0.12, 0.02);
    }
    s.finish(Style::HipHop)
}

fn rock(rate: u32, seconds: f64, bpm: f64) -> Song {
    let mut s = Sequencer::new(rate, seconds, bpm, 4, 0.20);
    for bar in 0..s.bars() {
        let (root, _) = PROGRESSION[bar % 4];
        for at in [0.0, 2.0, 2.5] {
            s.kick(bar, at, 0.85);
        }
        s.snare(bar, 1.0, 0.75);
        s.snare(bar, 3.0, 0.75);
        for i in 0..8 {
            let at = s.at(bar, f64::from(i) * 0.5);
            let length = 0.46 * s.beat;
            s.hat(bar, f64::from(i) * 0.5, if i % 2 == 0 { 0.4 } else { 0.25 }, 0.3);
            synth::bass(&mut s.out, at, length, midi(root), 0.35);
            for pan in [-0.9, 0.9] {
                synth::guitar(&mut s.out, at, length, midi(root + 12), 0.13, pan);
            }
        }
    }
    s.finish(Style::Rock)
}

fn ambient(rate: u32, seconds: f64) -> Song {
    let mut out = Stereo::silence(rate, seconds);
    // Unregelmäßige Einsätze mit langem Anschwellen, damit kein Tempo entsteht.
    let gaps = [3.7, 2.9, 4.6, 3.3, 5.1];
    let mut at = 0.0;
    let mut i = 0;
    while at < seconds {
        let (root, triad) = PROGRESSION[(i * 3) % 4];
        synth::pad(&mut out, at, 7.0, &notes(root + 24, triad), 0.10, 2.4);
        synth::pad(&mut out, at + 1.1, 6.0, &notes(root + 43, [0]), 0.05, 2.2);
        at += gaps[i % gaps.len()];
        i += 1;
    }
    let peak = out.peak();
    if peak > 0.0 {
        out.scale(SONG_PEAK / peak);
    }
    Song { style: Style::Ambient, audio: out, truth: Truth::default() }
}

fn waltz(rate: u32, seconds: f64, bpm: f64) -> Song {
    let mut s = Sequencer::new(rate, seconds, bpm, 3, 0.35);
    for bar in 0..s.bars() {
        let (root, triad) = PROGRESSION[bar % 4];
        let (start, beat) = (s.at(bar, 0.0), s.beat);
        s.kick(bar, 0.0, 0.7);
        synth::bass(&mut s.out, start, 0.9 * beat, midi(root), 0.5);
        for i in [1.0, 2.0] {
            s.hat(bar, i, 0.35, 0.2);
            let at = s.at(bar, i);
            for (k, hz) in notes(root + 24, triad).into_iter().enumerate() {
                synth::pluck(&mut s.out, at, hz, 0.2, k as f32 * 0.4 - 0.4);
            }
        }
        synth::pad(&mut s.out, start, 3.0 * beat, &notes(root + 36, triad), 0.05, 0.05);
    }
    s.finish(Style::Waltz)
}

fn six_eight(rate: u32, seconds: f64, bpm: f64) -> Song {
    let mut s = Sequencer::new(rate, seconds, bpm, 2, 0.40);
    for bar in 0..s.bars() {
        let (root, triad) = PROGRESSION[bar % 4];
        let (start, beat) = (s.at(bar, 0.0), s.beat);
        s.kick(bar, 0.0, 0.85);
        s.snare(bar, 1.0, 0.6);
        synth::bass(&mut s.out, start, 1.8 * beat, midi(root), 0.45);
        for i in 0..6usize {
            let eighth = i as f64 / 3.0;
            s.hat(bar, eighth, if i % 3 == 0 { 0.4 } else { 0.25 }, -0.2);
            let at = s.at(bar, eighth);
            let note = root + 24 + triad[[0, 1, 2, 2, 1, 0][i]];
            synth::pluck(&mut s.out, at, midi(note), 0.22, 0.4);
        }
    }
    s.finish(Style::SixEight)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_reproducible_and_clean() {
        for style in Style::ALL {
            let a = song(style, 44_100, 6.0);
            assert_eq!(a, song(style, 44_100, 6.0));
            assert_eq!(a.audio.frames(), 6 * 44_100);
            assert!((a.audio.peak() - SONG_PEAK).abs() < 1e-3, "{style:?}");
            assert!(a.audio.left.iter().chain(&a.audio.right).all(|x| x.is_finite()));
        }
    }

    #[test]
    fn truth_matches_tempo_and_meter() {
        for style in Style::ALL {
            let truth = song(style, 8_000, 20.0).truth;
            assert_eq!(Style::from_name(style.name()), Some(style));
            if style == Style::Ambient {
                assert_eq!(truth, Truth::default());
                continue;
            }
            let step = truth.beats[1] - truth.beats[0];
            assert!((60.0 / step - truth.bpm).abs() < 1e-6);
            assert_eq!(truth.downbeats[1], truth.beats[truth.beats_per_bar as usize]);
            // Auf jeder Eins liegt ein tiefer Schlag.
            for downbeat in &truth.downbeats {
                assert!(truth.kicks.iter().any(|kick| (kick - downbeat).abs() < 1e-9));
            }
        }
    }

    #[test]
    fn a_kick_is_really_there() {
        let song = song(Style::Electronic, 48_000, 4.0);
        let energy = |from: f64, to: f64| -> f32 {
            let range = (from * 48_000.0) as usize..(to * 48_000.0) as usize;
            song.audio.left[range].iter().map(|x| x * x).sum()
        };
        assert_eq!(energy(0.0, 0.29), 0.0);
        let kick = song.truth.kicks[0];
        assert!(energy(kick, kick + 0.05) > 10.0);
    }
}
