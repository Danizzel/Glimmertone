//! Wo klingt was? Findet Töne im Spektrum mit ihrer Höhe und ihrer Lage im Stereobild. Danach richten sich die Orte in den
//! Schau-Modi, die auf dem Prozessor entscheiden. Für die Shader steht dasselbe in `common.wgsl` (`pan_at`, `heard`).

use std::ops::Range;

use gt_core::{BANDS, SPECTRUM_BINS, scale};

use crate::{Visual, visual::band_bins};

/// Schwächere Anschläge zählen nicht.
const WEAKEST: f32 = 0.25;
/// So lange nach einem Anschlag wird sein Ton noch genauer. Tiefe Töne stehen erst nach 0,1 s zur Hälfte im Spektrum
/// (`gt_analysis::spectrum::delay`) und nach 0,2 s fast ganz.
const SETTLING: f32 = 0.22;
/// So lange wird ein Anschlag noch lauter, in Sekunden.
const RISING: f32 = 0.05;
/// So viele Analyseschritte zurück liegt der Vergleich, der zeigt, was neu klingt.
const BACK: usize = 4;
/// So viele Töne kann ein Anschlag in Bass, Mitten und Höhen haben. Ein Akkord liegt in den Mitten.
const MOST: [usize; BANDS] = [1, 3, 1];
/// Näher beieinander ist es derselbe Ton, in Stufen des Spektrums.
const SAME: f32 = 8.0;

type Values = [[f32; SPECTRUM_BINS]; 2];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Tone {
    /// Tonhöhe: 0 ist der tiefste Ton im Spektrum, 1 der höchste.
    pub height: f32,
    /// Lage im Stereobild, -1 links bis 1 rechts.
    pub pan: f32,
    /// Lautstärke, 0 bis 1.
    pub level: f32,
}

/// Lage im Stereobild aus den Pegeln beider Kanäle: -1 links, 0 Mitte, 1 rechts.
///
/// Mischpulte verteilen ein Signal meist mit gleichbleibender Leistung, also L = cos, R = sin eines Winkels.
pub(crate) fn pan_of(left_db: f32, right_db: f32) -> f32 {
    let ratio = scale::db_to_amplitude(right_db - left_db);
    ratio.atan() / std::f32::consts::FRAC_PI_4 - 1.0
}

/// In welchem Bereich liegt eine Tonhöhe?
pub(crate) fn band_of(height: f32) -> usize {
    let bin = (height * (SPECTRUM_BINS - 1) as f32) as usize;
    (0..BANDS).find(|band| band_bins(*band).contains(&bin)).unwrap_or(BANDS - 1)
}

/// Der Ton mit seiner Spitze in `top`, zwischen den Stufen genau bestimmt.
fn tone_at(values: &Values, top: usize, range_db: f32) -> Tone {
    let [left, right] = values;
    let both = |bin: usize| left[bin].max(right[bin]);
    let (a, b, c) = (both(top.saturating_sub(1)), both(top), both((top + 1).min(SPECTRUM_BINS - 1)));
    let bend = a - 2.0 * b + c;
    let off = if bend < -1e-4 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    Tone {
        height: ((top as f32 + off) / (SPECTRUM_BINS - 1) as f32).clamp(0.0, 1.0),
        pan: pan_of(range_db * left[top], range_db * right[top]),
        level: b,
    }
}

/// Welche Töne sind gerade dazugekommen? Die deutlichsten zuerst, höchstens `most`. Ein Rauschen ohne klare Spitze, etwa
/// ein Becken, liegt dort, wo der Schwerpunkt seines Klangs ist.
fn struck(now: &Values, before: &Values, bins: Range<usize>, most: usize, range_db: f32) -> Vec<Tone> {
    let both = |values: &Values, bin: usize| values[0][bin].max(values[1][bin]);
    // Neues zählt voll, was schon vorher klang nur halb.
    let score: Vec<f32> = bins.clone().map(|bin| both(now, bin) - 0.5 * both(before, bin)).collect();
    let best = score.iter().copied().fold(0.0, f32::max);
    if best < 0.05 {
        return Vec::new();
    }
    let around =
        |at: usize, reach: usize| &score[at.saturating_sub(reach)..(at + reach + 1).min(score.len())];
    let mut peaks: Vec<usize> = (0..score.len())
        .filter(|at| {
            let near = around(*at, 9);
            let mean = near.iter().sum::<f32>() / near.len() as f32;
            let highest = around(*at, 3).iter().all(|other| *other <= score[*at]);
            highest && score[*at] > 0.80 * best && score[*at] - mean > 0.10
        })
        .collect();
    peaks.sort_by(|a, b| score[*b].total_cmp(&score[*a]));
    peaks.dedup_by(|a, b| a.abs_diff(*b) < 3);
    if !peaks.is_empty() {
        return peaks.iter().take(most).map(|at| tone_at(now, bins.start + at, range_db)).collect();
    }
    let (mut weight, mut place, mut power) = (0.0, 0.0, [0.0f32; 2]);
    for (at, score) in score.iter().enumerate() {
        let share = (score.max(0.0) / best).powi(4);
        weight += share;
        place += share * (bins.start + at) as f32;
        for (power, values) in power.iter_mut().zip(now) {
            *power += share * scale::db_to_amplitude(range_db * (values[bins.start + at] - 1.0)).powi(2);
        }
    }
    let [left, right] = power.map(|power| 10.0 * power.max(1e-12).log10());
    vec![Tone {
        height: place / weight / (SPECTRUM_BINS - 1) as f32,
        pan: pan_of(left, right),
        level: bins.map(|bin| both(now, bin)).fold(0.0, f32::max),
    }]
}

/// Ein angeschlagener Ton. Er wird einige Bilder lang gemeldet, dabei wird sein Ort genauer.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    /// Bleibt in allen Meldungen gleich und steigt mit jedem neuen Ton.
    pub key: u32,
    /// Stärke des Anschlags, 0 bis 1. Sie wächst in den ersten Bildern noch.
    pub strength: f32,
    pub tone: Tone,
    /// Sekunden seit dem Anschlag. Die Töne eines Akkords werden nicht alle im selben Bild erkannt.
    pub age: f32,
}

struct Strike {
    band: usize,
    strength: f32,
    age: f32,
    before: Box<Values>,
    hits: Vec<Hit>,
}

/// Verfolgt, welche Töne angeschlagen werden.
pub(super) struct Strikes {
    /// Spektren der letzten Analyseschritte, ungeglättet.
    past: [Box<Values>; BACK],
    newest: usize,
    strikes: Vec<Strike>,
    next_key: u32,
}

impl Default for Strikes {
    fn default() -> Self {
        Self {
            past: std::array::from_fn(|_| Box::new([[0.0; SPECTRUM_BINS]; 2])),
            newest: 0,
            strikes: Vec::new(),
            next_key: 0,
        }
    }
}

impl Strikes {
    /// Nach jedem Analyseschritt.
    pub fn feed(&mut self, visual: &Visual) {
        let frame = visual.frame();
        let strengths = visual.newest_strike();
        for strike in self.strikes.iter_mut().filter(|strike| strike.age < RISING) {
            strike.strength = strike.strength.max(strengths[strike.band]);
        }
        let oldest = (self.newest + 1) % BACK;
        for (band, onset) in frame.onset.into_iter().enumerate() {
            if onset > WEAKEST {
                let before = self.past[oldest].clone();
                self.strikes.push(Strike {
                    band,
                    strength: strengths[band],
                    age: 0.0,
                    before,
                    hits: Vec::new(),
                });
            }
        }
        self.newest = oldest;
        for (values, codes) in self.past[self.newest].iter_mut().zip(&frame.spectrum) {
            for (bin, (value, code)) in values.iter_mut().zip(codes).enumerate() {
                *value = if *code == 0 { 0.0 } else { visual.spectrum_value(bin, scale::u8_to_db(*code)) };
            }
        }
    }

    /// In jedem Bild: alle Anschläge, deren Ort sich noch klärt.
    pub fn advance(&mut self, visual: &Visual, dt: f32) -> Vec<Hit> {
        let now = &self.past[self.newest];
        for strike in &mut self.strikes {
            strike.age += dt;
            strike.hits.iter_mut().for_each(|hit| (hit.age, hit.strength) = (strike.age, strike.strength));
            let most = MOST[strike.band];
            let found = struck(now, &strike.before, band_bins(strike.band), most, visual.settings.range_db);
            let near = |hit: &Hit, tone: &Tone| {
                (hit.tone.height - tone.height).abs() * (SPECTRUM_BINS as f32) < SAME
            };
            // Hat ein Treffer keinen klingenden Ton mehr, war er nur das Geräusch beim Anschlagen. Er rückt zu einem echten.
            let mut lost: Vec<usize> = (0..strike.hits.len())
                .filter(|at| !found.iter().any(|tone| near(&strike.hits[*at], tone)))
                .collect();
            for tone in found {
                let known = strike.hits.iter().position(|hit| near(hit, &tone));
                if let Some(at) = known.or_else(|| lost.pop()) {
                    let hit = &mut strike.hits[at];
                    // Verklingt der Anschlag schon, bleibt der Ort, wie er war.
                    if tone.level > 0.85 * hit.tone.level || known.is_none() {
                        hit.tone = tone;
                    }
                } else if strike.hits.len() < most {
                    let strength = strike.strength;
                    strike.hits.push(Hit { key: self.next_key, strength, tone, age: strike.age });
                    self.next_key = self.next_key.wrapping_add(1);
                }
            }
        }
        let hits = self.strikes.iter().flat_map(|strike| &strike.hits).copied().collect();
        self.strikes.retain(|strike| strike.age < SETTLING);
        hits
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_core::{BASS, HIGH, MID};
    use gt_signals::{Stereo, synth, tone};

    use super::*;

    const RATE: u32 = 48_000;

    /// Alle Anschläge mit dem Ort, den sie am Ende haben.
    fn hits_in(audio: &Stereo) -> Vec<Hit> {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let (mut visual, mut strikes) = (Visual::default(), Strikes::default());
        let mut hits: Vec<Hit> = Vec::new();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            strikes.feed(&visual);
            let dt = 512.0 / RATE as f32;
            visual.advance(dt, 0.0);
            for hit in strikes.advance(&visual, dt) {
                match hits.iter_mut().find(|known| known.key == hit.key) {
                    Some(known) => *known = hit,
                    None => {
                        assert!(hits.last().is_none_or(|last| last.key < hit.key));
                        hits.push(hit);
                    }
                }
            }
        });
        hits
    }

    fn height_of(hz: f32) -> f32 {
        scale::hz_to_bin(hz) / (SPECTRUM_BINS - 1) as f32
    }

    /// Ein Halbton in Tonhöhen.
    const SEMITONE: f32 = 3.0 / 335.0;

    #[test]
    fn struck_notes_are_found_at_their_pitch_and_place() {
        // Jeder Ton folgt auf einen anderen, der noch nachklingt.
        let mut audio = Stereo::silence(RATE, 3.4);
        let notes = [
            (0.4, 82.41, 0.0),
            (1.0, 130.81, 0.0),
            (1.6, 440.0, -0.8),
            (2.2, 987.77, 0.6),
            (2.8, 329.63, 0.0),
        ];
        for (at, hz, pan) in notes {
            audio.add(at, 0.8, pan, |t| {
                (0.3 * (-t / 0.25).exp() * (std::f64::consts::TAU * hz * t).sin() * (t / 0.004).min(1.0))
                    as f32
            });
        }
        let hits = hits_in(&audio);
        for (_, hz, pan) in notes {
            let height = height_of(hz as f32);
            let off = |hit: &&Hit| (hit.tone.height - height).abs();
            let hit = hits.iter().min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
            assert!(off(&hit) < 0.5 * SEMITONE, "{hz} Hz: {hit:?}");
            assert!((hit.tone.pan - pan).abs() < 0.12, "{hz} Hz bei {pan}: {hit:?}");
        }
    }

    #[test]
    fn a_chord_lights_up_as_three_tones() {
        let mut audio = Stereo::silence(RATE, 1.2);
        let chord = [261.63, 329.63, 392.0];
        for hz in chord {
            audio.add(0.4, 0.7, 0.0, |t| {
                (0.2 * (-t / 0.3).exp() * (std::f64::consts::TAU * hz * t).sin()) as f32
            });
        }
        let hits = hits_in(&audio);
        for hz in chord {
            let height = height_of(hz as f32);
            assert!(hits.iter().any(|hit| (hit.tone.height - height).abs() < SEMITONE), "{hz}: {hits:?}");
        }
    }

    #[test]
    fn drums_land_in_their_own_range() {
        let mut audio = Stereo::silence(RATE, 2.0);
        synth::kick(&mut audio, 0.5, 0.8);
        synth::hat(&mut audio, 1.2, 0.4, 0.7);
        let hits = hits_in(&audio);
        let kick = hits.iter().find(|hit| band_of(hit.tone.height) == BASS).expect("Bassschlag");
        assert!(kick.tone.height < height_of(130.0) && kick.tone.pan.abs() < 0.05, "{kick:?}");
        let hat = hits.iter().rfind(|hit| band_of(hit.tone.height) == HIGH).expect("Becken");
        assert!(hat.tone.height > height_of(4_000.0) && hat.tone.pan > 0.4, "{hat:?}");
    }

    #[test]
    fn a_steady_tone_is_placed_exactly() {
        let audio = tone(RATE, 440.0, 0.3, -0.5, 1.0);
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(0.0107, 0.0);
        });
        let found = tone_at(&visual.spectrum, 144, visual.settings.range_db);
        assert!((found.height - height_of(440.0)).abs() < 0.2 * SEMITONE, "{found:?}");
        assert!((found.pan + 0.41).abs() < 0.05, "{found:?}");
        assert_eq!(band_of(found.height), MID);
        assert_eq!([band_of(0.0), band_of(1.0)], [BASS, HIGH]);
    }
}
