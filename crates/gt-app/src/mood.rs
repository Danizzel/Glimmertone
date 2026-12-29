//! Verlauf eines Stücks: ruhige Stellen, volle Teile und der Moment, in dem die Musik einsetzt.

use gt_core::{FeatureFrame, flags};

use crate::visual::blend;

/// Anteil von Bass, Mitten und Höhen an der empfundenen Lautstärke.
const WEIGHTS: [f32; 3] = [0.5, 1.0, 1.6];
/// Unterschied in dB zwischen ruhig und voll. Gleichmäßige Stücke sollen nicht ständig hin und her springen.
const SPAN: std::ops::RangeInclusive<f32> = 10.0..=20.0;
/// Um so viel dB müssen Lautstärke und Bass auf einmal steigen, damit es ein Einsatz ist.
const JUMP_DB: f32 = 5.0;
/// Mindestabstand zweier Einsätze in Sekunden, und so lange muss vorher schon Musik zu hören sein.
const PAUSE: f32 = 8.0;
/// So viel leiser als die vollste Stelle muss es davor im Mittel gewesen sein.
const CALM_DB: f32 = 4.0;
/// Bis genug vom Stück bekannt ist, gilt dieser Wert.
const UNKNOWN: f32 = 0.65;

/// Alle Werte 0 bis 1, wenn nicht anders gesagt.
#[derive(Clone, Copy, Debug)]
pub struct Mood {
    /// Wie voll die Musik im Vergleich zum Rest des Stücks ist: 0 ruhig, 1 Refrain oder Drop.
    pub energy: f32,
    /// Springt bei einem Einsatz auf 1 und klingt in gut zwei Sekunden ab.
    pub drop: f32,
    /// Eigene Zeit in Sekunden. Läuft bei voller Musik schneller als bei ruhiger.
    pub flow: f32,
    /// Leistung über kurze und mittlere Zeit, für alles und für den Bass.
    fast: [f32; 2],
    medium: f32,
    /// Was vorher zu hören war, in dB.
    before: [f32; 2],
    /// Lautstärke der letzten Sekunden in dB.
    recent: f32,
    /// Ruhigste und vollste Stelle bisher, in dB. Beide geben langsam nach.
    range: [f32; 2],
    heard: f32,
    since_drop: f32,
}

impl Default for Mood {
    fn default() -> Self {
        Self {
            energy: UNKNOWN,
            drop: 0.0,
            flow: 0.0,
            fast: [0.0; 2],
            medium: 0.0,
            before: [0.0; 2],
            recent: 0.0,
            range: [0.0; 2],
            heard: 0.0,
            since_drop: 0.0,
        }
    }
}

fn power(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

fn db(power: f32) -> f32 {
    10.0 * power.max(1e-12).log10()
}

impl Mood {
    /// Ein neues Stück hat eigene ruhige und volle Stellen.
    pub fn new_song(&mut self) {
        *self = Self { energy: self.energy, drop: self.drop, flow: self.flow, ..Self::default() };
    }

    /// Übernimmt einen Analyseschritt.
    pub(crate) fn feed(&mut self, frame: &FeatureFrame) {
        let dt = frame.hop as f32 / frame.sample_rate.max(1) as f32;
        if frame.has(flags::SILENT) {
            return;
        }
        let bands = frame.band_rms_db;
        let all: f32 = bands.iter().zip(WEIGHTS).map(|(band, weight)| weight * power(*band)).sum();
        let now = [all, power(bands[0])];
        if self.heard == 0.0 {
            (self.fast, self.medium, self.before) = (now, all, now.map(db));
            (self.range, self.recent) = ([db(all); 2], db(all));
        }
        self.heard += dt;
        self.since_drop += dt;
        self.medium += (all - self.medium) * blend(dt, 0.8);
        let mut jump = f32::INFINITY;
        for i in 0..2 {
            self.fast[i] += (now[i] - self.fast[i]) * blend(dt, 0.15);
            jump = jump.min(db(self.fast[i]) - self.before[i]);
            self.before[i] += (db(self.fast[i]) - self.before[i]) * blend(dt, 3.0);
        }

        let level = db(self.medium);
        let [low, high] = &mut self.range;
        *low = if level < *low { *low + (level - *low) * blend(dt, 2.0) } else { *low + 0.05 * dt };
        *high = if level > *high { *high + (level - *high) * blend(dt, 1.0) } else { *high - 0.05 * dt };
        let span = (*high - *low).clamp(*SPAN.start(), *SPAN.end());
        // Gleichmäßige Stücke bleiben etwas unter voll, der Rest ist für Stücke mit echten Unterschieden.
        let most = 0.75 + 0.25 * ((*high - *low) / 8.0).clamp(0.0, 1.0);
        let measured = (1.0 - (*high - level) / span).clamp(0.0, most);
        // Am Anfang ist noch nicht bekannt, was für dieses Stück ruhig oder voll ist.
        let known = ((self.heard - 3.0) / 6.0).clamp(0.0, 1.0);
        let target = UNKNOWN + (measured - UNKNOWN) * known;

        let now = db(self.fast[0]);
        let calm = self.recent < high.max(now) - CALM_DB;
        // Nach einem durchgehend leisen Anfang ist noch gar nichts Volles bekannt.
        let fuller = self.energy < 0.7 || now > *high + JUMP_DB;
        self.recent += (now - self.recent) * blend(dt, 5.0);
        if jump > JUMP_DB && calm && fuller && self.heard > PAUSE && self.since_drop > PAUSE {
            (self.drop, self.since_drop) = (1.0, 0.0);
            self.energy = self.energy.max(0.85);
        }
        // Voller wird es sofort, ruhiger erst nach einer Weile. Sonst pumpt das Bild mit jedem Akkord.
        self.energy += (target - self.energy) * blend(dt, if target > self.energy { 0.4 } else { 2.5 });
    }

    /// Wie voll die Musik gemessen am Stück gerade ist: 0 ruhig, 1 voll. Wie `fullness` in `common.wgsl`, dort zählt noch die Stille.
    pub(crate) fn fullness(&self) -> f32 {
        let t = ((self.energy - 0.10) / 0.75).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t) + self.drop).clamp(0.0, 1.0)
    }

    pub(crate) fn advance(&mut self, dt: f32) {
        self.drop *= (-dt / 0.9).exp();
        self.flow += dt * (0.35 + 1.1 * self.energy + 2.0 * self.drop);
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, Style, build_up, song};

    use super::*;

    const RATE: u32 = 48_000;

    /// Verlauf der Energie und Zeitpunkte der Einsätze.
    fn follow(audio: &Stereo) -> (Vec<(f64, f32)>, Vec<f64>) {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let (mut mood, mut energy, mut drops) = (Mood::default(), Vec::new(), Vec::new());
        analyzer.push(&samples, 0, |frame| {
            let at = frame.sample_pos as f64 / f64::from(RATE);
            let before = mood.drop;
            mood.feed(frame);
            if mood.drop > before {
                drops.push(at);
            }
            mood.advance(frame.hop as f32 / RATE as f32);
            energy.push((at, mood.energy));
        });
        (energy, drops)
    }

    #[test]
    fn the_moment_everything_starts_is_found_once() {
        let (_, drops) = follow(&build_up(RATE, 12.0, 30.0));
        assert_eq!(drops.len(), 1, "{drops:?}");
        assert!((12.0..12.6).contains(&drops[0]), "{drops:?}");
    }

    #[test]
    fn steady_music_has_no_such_moment() {
        for style in Style::ALL {
            let (energy, drops) = follow(&song(style, RATE, 30.0).audio);
            assert_eq!(drops, [0.0; 0], "{}", style.name());
            let late = energy.iter().filter(|(at, _)| *at > 12.0).map(|(_, energy)| *energy);
            let low = late.fold(1.0, f32::min);
            assert!(low > 0.5, "{}: {low}", style.name());
        }
    }

    #[test]
    fn quiet_parts_are_calm_and_the_way_there_is_smooth() {
        let mut audio = song(Style::Rock, RATE, 15.0).audio;
        let mut quiet = song(Style::Ambient, RATE, 12.0).audio;
        quiet.scale(0.2);
        audio.append(&quiet);
        audio.append(&song(Style::Rock, RATE, 8.0).audio);
        let (energy, drops) = follow(&audio);
        let at = |time: f64| energy.iter().find(|(at, _)| *at >= time).unwrap().1;
        assert!(at(14.0) > 0.7 && at(26.0) < 0.3 && at(30.0) > 0.7, "{} {} {}", at(14.0), at(26.0), at(30.0));
        assert_eq!(drops.len(), 1, "{drops:?}");
        // Nur ein Einsatz darf springen.
        let steps = energy.windows(2).filter(|w| (w[1].1 - w[0].1).abs() > 0.05).count();
        assert!(steps <= 1, "{steps} Sprünge");
    }

    #[test]
    fn silence_changes_nothing() {
        let mut mood = Mood::default();
        for _ in 0..1000 {
            mood.feed(&FeatureFrame::silent());
        }
        assert_eq!((mood.energy, mood.drop), (UNKNOWN, 0.0));
    }
}
