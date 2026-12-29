//! Ein Stück, so dicht wie eine fertige Produktion: Gesang, breite Gitarren, Streicher, Hall und ein Begrenzer. Die Stücke in
//! `songs.rs` sind dagegen dünn und trocken, daran sieht man nicht, wie ein Bild bei echter Musik wirkt.

use std::f64::consts::TAU;

use crate::{Stereo, sin, synth};

const BPM: f64 = 122.0;
/// Takte je Abschnitt: Strophe und Refrain wechseln sich ab, los geht es mit dem Refrain.
const PART: usize = 4;
/// Grundtöne in Hz und Dreiklang als Verhältnisse je Takt: Am, F, C, G.
const CHORDS: [(f64, [f64; 3]); 4] = [
    (55.0, [1.0, 1.189, 1.498]),
    (43.65, [1.0, 1.26, 1.498]),
    (65.41, [1.0, 1.26, 1.498]),
    (49.0, [1.0, 1.26, 1.498]),
];
/// Melodie als Verhältnis zum Akkordgrundton, acht Achtel je Takt, 0 = Pause.
const MELODY: [f64; 8] = [8.0, 8.0, 9.0, 0.0, 9.0, 12.0, 0.0, 10.0];

/// Gesang: Sägezahn mit Vibrato, dessen Obertöne um die Formanten eines Vokals liegen.
fn voice(out: &mut Stereo, at: f64, seconds: f64, hz: f64, gain: f32, pan: f32, vowel: usize) {
    let formants = [[700.0, 1_200.0, 2_800.0], [400.0, 2_000.0, 2_900.0], [500.0, 900.0, 2_600.0]][vowel % 3];
    out.add(at, seconds, pan, |t| {
        let turns = hz * (t - 0.012 / (TAU * 5.5) * (TAU * 5.5 * t).cos());
        let sung: f32 = (1..=16)
            .map(f64::from)
            .filter(|n| n * hz < 7_000.0)
            .map(|n| {
                let near = |f: f64| (-((n * hz - f) / (0.18 * f)).powi(2)).exp();
                let weight = 0.15 / n + formants.map(near).iter().sum::<f64>() * 0.6;
                weight as f32 * sin(n, turns)
            })
            .sum();
        let breath = 0.05 * synth::noise(31, at + t);
        gain * (sung + breath) * ((t / 0.03).min((seconds - t) / 0.06).clamp(0.0, 1.0) as f32)
    });
}

/// Hall: vier Kammfilter und zwei Allpässe je Seite, links und rechts verschieden lang. So streut jeder Ton im Stereobild.
fn room(dry: &[f32], rate: u32, spread: usize) -> Vec<f32> {
    let length = |ms: f64| (ms * 1e-3 * f64::from(rate)) as usize + spread;
    let mut wet = vec![0.0; dry.len()];
    for ms in [29.7, 37.1, 41.1, 43.7] {
        let (mut line, mut at, mut dull) = (vec![0.0f32; length(ms)], 0, 0.0);
        for (wet, dry) in wet.iter_mut().zip(dry) {
            let back = line[at];
            dull += 0.6 * (back - dull);
            line[at] = dry + 0.80 * dull;
            at = (at + 1) % line.len();
            *wet += 0.25 * back;
        }
    }
    for ms in [5.0, 1.7] {
        let (mut line, mut at) = (vec![0.0f32; length(ms)], 0);
        for wet in &mut wet {
            let back = line[at];
            let into = *wet + 0.7 * back;
            line[at] = into;
            at = (at + 1) % line.len();
            *wet = back - 0.7 * into;
        }
    }
    wet
}

/// Tonhöhe der ersten Stimme in [`produced`] in Hz, `None` in den Pausen.
pub fn produced_melody(at: f64) -> Option<f64> {
    let eighth = 30.0 / BPM;
    let count = (at / eighth) as usize;
    let (bar, i) = (count / 8, count % 8);
    let note = MELODY[(i + bar) % 8];
    (note > 0.0 && at - count as f64 * eighth < 0.96 * eighth).then(|| 0.5 * CHORDS[bar % 4].0 * note)
}

/// Strophe und Refrain im Wechsel, je acht Sekunden.
pub fn produced(rate: u32, seconds: f64) -> Stereo {
    mixed(rate, seconds, 1.0, None)
}

/// Dasselbe Stück mit einem anderen, noch trockenen Gesang und um den Faktor `key` höher.
pub fn produced_with(lead: &Stereo, key: f64) -> Stereo {
    mixed(lead.rate, lead.seconds(), key, Some(lead))
}

fn mixed(rate: u32, seconds: f64, key: f64, lead: Option<&Stereo>) -> Stereo {
    let beat = 60.0 / BPM;
    let mut out = Stereo::silence(rate, seconds);
    for bar in 0..(seconds / (4.0 * beat)).ceil() as usize {
        let start = 4.0 * beat * bar as f64;
        let (root, triad) = CHORDS[bar % 4];
        let root = root * key;
        let chorus = (bar / PART).is_multiple_of(2);
        let chord = |octave: f64| triad.map(|step| root * octave * step);

        for (at, gain) in [(0.0, 0.9), (1.75, 0.5), (2.0, 0.85), (2.75, 0.55)] {
            synth::kick(&mut out, start + at * beat, gain);
        }
        for at in [1.0, 3.0] {
            synth::snare(&mut out, start + at * beat, if chorus { 0.8 } else { 0.55 });
        }
        for i in 0..16 {
            // Sechzehntel, jede etwas anders laut.
            let gain = [0.45, 0.16, 0.30, 0.20][i % 4];
            synth::hat(&mut out, start + 0.25 * beat * i as f64, gain, 0.35);
            synth::hat(&mut out, start + 0.25 * beat * (i as f64 + 0.03), 0.6 * gain, -0.6);
        }
        for i in 0..8 {
            let at = start + 0.5 * beat * f64::from(i);
            synth::bass(&mut out, at, 0.46 * beat, root * if i % 4 == 3 { 2.0 } else { 1.0 }, 0.42);
        }
        synth::pad(&mut out, start, 4.0 * beat, &chord(4.0), 0.06, 0.15);
        if chorus {
            for pan in [-0.95, 0.95] {
                for i in 0..4 {
                    synth::guitar(&mut out, start + f64::from(i) * beat, 0.95 * beat, 2.0 * root, 0.12, pan);
                }
                // Streicher, auf jeder Seite anders verstimmt.
                let strings = chord(8.0).map(|hz| hz * (1.0 + 0.003 * f64::from(pan)));
                synth::pad(&mut out, start, 4.0 * beat, &strings, 0.05, 0.08);
            }
        }
        for i in 0..8 {
            let note = MELODY[(i + bar) % 8];
            let at = start + 0.5 * beat * i as f64;
            if note > 0.0 && lead.is_none() {
                voice(&mut out, at, 0.48 * beat, 0.5 * root * note, 0.20, 0.0, i);
                if chorus {
                    voice(&mut out, at + 0.012, 0.48 * beat, 0.75 * root * note, 0.09, -0.6, i + 1);
                    voice(&mut out, at + 0.019, 0.48 * beat, 0.625 * root * note, 0.09, 0.6, i + 2);
                }
            }
            synth::pluck(&mut out, at + 0.25 * beat, 8.0 * root * triad[i % 3], 0.08, [-0.5, 0.7][i % 2]);
        }
    }
    if let Some(lead) = lead {
        for (out, lead) in [(&mut out.left, &lead.left), (&mut out.right, &lead.right)] {
            out.iter_mut().zip(lead).for_each(|(out, lead)| *out += lead);
        }
    }
    let (left, right) = (room(&out.left, rate, 0), room(&out.right, rate, 23));
    for (dry, wet) in [(&mut out.left, left), (&mut out.right, right)] {
        for (dry, wet) in dry.iter_mut().zip(wet) {
            // Laut gemacht wie auf einer CD.
            *dry = 0.9 * (1.9 * (*dry + 0.45 * wet)).tanh();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_loud_and_dense() {
        let audio = produced(48_000, 10.0);
        let rms = |x: &[f32]| 10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).log10();
        // Der Refrain ist so laut wie eine fertige Produktion und nirgends still.
        let quietest = audio.left[..7 * 48_000].chunks(4_800).map(rms).fold(f32::MAX, f32::min);
        assert!(
            (-16.0..-5.0).contains(&rms(&audio.left)) && quietest > -20.0,
            "{} {quietest}",
            rms(&audio.left)
        );
        assert!(audio.left.iter().chain(&audio.right).all(|x| x.abs() <= 0.9));
        assert_ne!(audio.left, audio.right);
    }
}
