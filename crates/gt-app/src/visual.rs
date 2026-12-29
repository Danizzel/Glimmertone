//! Von absoluten Merkmalen zu dem, was man sieht: Pegelanpassung, Glättung, Ausklingen bei Stille.

use std::ops::Range;

use crate::{melody::Melody, mood::Mood, sound::Sound};
use gt_core::{BANDS, BASS_MID_HZ, CHANNELS, FeatureFrame, MID_HIGH_HZ, SPECTRUM_BINS, flags, scale};

/// Einstellungen für alle Modi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualSettings {
    /// Anstieg in Sekunden.
    pub attack: f32,
    /// Ausklingen in Sekunden.
    pub release: f32,
    /// Sichtbarer Bereich des Spektrums in dB.
    pub range_db: f32,
    /// Anhebung der Höhen in dB pro Oktave. Musik fällt nach oben hin ab, das gleicht es aus.
    pub tilt_db: f32,
    /// So viele Sekunden braucht die Pegelanpassung, um leiser Musik zu folgen.
    pub adapt_seconds: f32,
}

impl Default for VisualSettings {
    fn default() -> Self {
        Self { attack: 0.008, release: 0.18, range_db: 55.0, tilt_db: 3.0, adapt_seconds: 5.0 }
    }
}

/// Leiseste Bezugsgröße. Darunter wird nicht weiter verstärkt, sonst würde Rauschen das Bild füllen.
const MIN_REFERENCE_DB: f32 = -45.0;
/// Unter diesem Pegel ruht die Anpassung.
const GATE_DB: f32 = -62.0;
/// Sichtbarer Bereich der Bandpegel in dB.
const BAND_RANGE_DB: f32 = 26.0;

/// Zwischen dem leisesten und dem lautesten sichtbaren Anschlag liegen so viele dB.
const STRIKE_RANGE_DB: f32 = 26.0;
/// So lange nach seinem Beginn wird ein Anschlag noch lauter.
pub(crate) const RISING_SECONDS: f32 = 0.05;
/// So viele Analyseschritte zurück reicht der Vergleich, der zeigt, was ein Anschlag hinzufügt.
const RESTING_STEPS: usize = 4;
/// Ein Bereich, in dem sonst kaum etwas klingt, zählt höchstens so viele dB leiser als der lauteste. Sonst wäre dort schon das
/// Klicken einer Bassdrum ein voller Anschlag.
const THIN_BAND_DB: f32 = 24.0;
/// So schnell verklingt ein Anschlag im Bild, wie in `common.wgsl`.
const HIT_FADE: f32 = 0.16;

/// So weit fließen benachbarte Tonstufen in den Szenen ineinander, etwa ein Halbton.
const BLUR_BINS: f32 = 2.6;
const BLUR_REACH: usize = 6;
/// So schnell folgt die Form der Szenen lauteren und leiseren Tönen, in Sekunden. Lauter merkt das Auge sofort, das Ausklingen darf
/// fließen.
const FORM_RISE: f32 = 0.028;
const FORM_FALL: f32 = 0.24;
/// Solange ein Anschlag so frisch ist, folgt sein Bereich ohne Verzögerung. Geglättet wird nur das Zittern dazwischen.
const STRIKE: f32 = 0.06;
const STRIKE_RISE: f32 = 0.004;
/// Ebenso für Anschläge.
const PULSE_RISE: f32 = 0.006;
const PULSE_FALL: f32 = 0.17;

/// Älter wird ein Anschlag nicht, danach ist er in jedem Bild verklungen.
const LONG_AGO: f32 = 60.0;

/// Kommt so lange kein neuer Analyseschritt, gilt die Quelle als still.
const LOST_SECONDS: f32 = 0.3;

/// Langsam nachgeführter Bezugspegel.
#[derive(Clone, Copy, Debug)]
struct Reference(f32);

impl Reference {
    fn follow(&mut self, db: f32, dt: f32, adapt_seconds: f32) {
        if db < GATE_DB {
            return;
        }
        // Lauter geht es schnell, sonst wäre das Bild übersteuert. Leiser geht es langsam,
        // damit leise Stellen sichtbar leiser bleiben.
        let tau = if db > self.0 { 0.25 } else { adapt_seconds };
        self.0 = (self.0 + (db - self.0) * blend(dt, tau)).max(MIN_REFERENCE_DB);
    }
}

/// Anteil, um den sich ein Wert mit Zeitkonstante `tau` in `dt` seinem Ziel nähert.
pub(crate) fn blend(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau.max(1e-4)).exp()
}

/// Tonstufen von Bass, Mitten oder Höhen.
pub(crate) fn band_bins(band: usize) -> Range<usize> {
    let [low, high] = [BASS_MID_HZ, MID_HIGH_HZ].map(|hz| scale::hz_to_bin(hz) as usize);
    [0..low, low..high, high..SPECTRUM_BINS][band].clone()
}

/// Sichtbarer Zustand zum Zeitpunkt eines Bildes. Alle Werte 0 bis 1, wenn nicht anders gesagt.
pub struct Visual {
    pub settings: VisualSettings,
    /// Spektrum L/R, angepasst und geglättet.
    pub spectrum: [[f32; SPECTRUM_BINS]; CHANNELS],
    /// Dasselbe für die Formen der Szenen: Nachbarstufen fließen ineinander, und nichts zittert.
    pub calm: [[f32; SPECTRUM_BINS]; CHANNELS],
    /// Bass, Mitten, Höhen.
    pub bands: [f32; BANDS],
    pub levels: [f32; CHANNELS],
    /// Klingt nach jedem Anschlag ab.
    pub hits: [f32; BANDS],
    /// Stärke des letzten Anschlags je Bereich, bleibt bis zum nächsten stehen. Anders als `hits` sagt sie, wie laut er war: Gemessen
    /// wird, was er zum Klang dazugibt.
    pub force: [f32; BANDS],
    /// Sekunden seit diesem Anschlag.
    pub since: [f32; BANDS],
    /// Anschläge als weiche Welle: in wenigen Bildern da, dann ausklingend. Damit bewegen sich die Szenen.
    pub pulse: [f32; BANDS],
    pub width: f32,
    /// -1 bis 1.
    pub correlation: f32,
    /// 1 bei Musik, klingt bei Stille auf 0 aus.
    pub presence: f32,
    /// Ruhige Stellen, volle Teile und Einsätze.
    pub mood: Mood,
    /// Die führende Melodie, meist der Gesang.
    pub melody: Melody,
    /// Der ganze Klang als Wellen, für die Szenen.
    pub sound: Sound,
    /// Sekunden seit dem ersten Bild.
    pub time: f64,
    /// Alter des neuesten Analyseschritts in Sekunden.
    pub age: f32,

    frame: Box<FeatureFrame>,
    /// Leistung je Bereich in den letzten Analyseschritten.
    past_power: [[f32; BANDS]; RESTING_STEPS],
    /// Leistung vor dem neuesten Anschlag, Sekunden seit ihm und seine Stärke.
    resting: [f32; BANDS],
    rising_for: [f32; BANDS],
    rising: [f32; BANDS],
    spectrum_reference: Reference,
    band_reference: [Reference; BANDS],
    quiet_seconds: f32,
}

impl Default for Visual {
    fn default() -> Self {
        Self::new(VisualSettings::default())
    }
}

impl Visual {
    pub fn new(settings: VisualSettings) -> Self {
        Self {
            settings,
            spectrum: [[0.0; SPECTRUM_BINS]; CHANNELS],
            calm: [[0.0; SPECTRUM_BINS]; CHANNELS],
            bands: [0.0; BANDS],
            levels: [0.0; CHANNELS],
            hits: [0.0; BANDS],
            force: [0.0; BANDS],
            since: [LONG_AGO; BANDS],
            pulse: [0.0; BANDS],
            width: 0.0,
            correlation: 1.0,
            presence: 0.0,
            mood: Mood::default(),
            melody: Melody::default(),
            sound: Sound::default(),
            time: 0.0,
            age: 0.0,
            frame: Box::default(),
            past_power: [[0.0; BANDS]; RESTING_STEPS],
            resting: [0.0; BANDS],
            rising_for: [LONG_AGO; BANDS],
            rising: [0.0; BANDS],
            spectrum_reference: Reference(-18.0),
            band_reference: [Reference(-15.0); BANDS],
            quiet_seconds: 10.0,
        }
    }

    /// Neuester Analyseschritt mit absoluten Werten.
    pub fn frame(&self) -> &FeatureFrame {
        &self.frame
    }

    /// Bezugspegel des Spektrums: Er liegt am oberen Rand des Bildes.
    pub fn reference_db(&self) -> f32 {
        self.spectrum_reference.0
    }

    fn tilt(&self, bin: usize) -> f32 {
        // Bezogen auf 1 kHz, unterhalb davon nur halb so stark, damit der Bass bleibt.
        let octaves = (scale::bin_to_hz(bin as f32) / 1_000.0).log2();
        self.settings.tilt_db * if octaves > 0.0 { octaves } else { 0.5 * octaves }
    }

    /// Absoluter Spektralwert (dBFS) in einen Bildwert von 0 bis 1.
    pub fn spectrum_value(&self, bin: usize, db: f32) -> f32 {
        let top = self.spectrum_reference.0;
        ((db + self.tilt(bin) - top) / self.settings.range_db + 1.0).clamp(0.0, 1.0)
    }

    /// Übernimmt einen Analyseschritt. Muss für jeden Frame in der richtigen Reihenfolge laufen.
    pub fn feed(&mut self, frame: &FeatureFrame) {
        *self.frame = *frame;
        self.mood.feed(frame);
        let dt = frame.hop as f32 / frame.sample_rate.max(1) as f32;
        let loudest = (0..SPECTRUM_BINS)
            .map(|bin| scale::u8_to_db(frame.spectrum[0][bin].max(frame.spectrum[1][bin])) + self.tilt(bin))
            .fold(f32::MIN, f32::max);
        self.spectrum_reference.follow(loudest, dt, self.settings.adapt_seconds);
        for (reference, db) in self.band_reference.iter_mut().zip(frame.band_rms_db) {
            reference.follow(db, dt, self.settings.adapt_seconds);
        }
        for (hit, onset) in self.hits.iter_mut().zip(frame.onset) {
            *hit = hit.max(onset);
        }
        self.weigh_strikes(dt);
        let mut melody = self.melody;
        melody.listen(self);
        self.melody = melody;
        let mut sound = self.sound;
        sound.listen(self);
        self.sound = sound;
        let quiet = frame.has(flags::SILENT);
        self.quiet_seconds = if quiet { self.quiet_seconds + dt } else { 0.0 };
    }

    /// Wie stark sind die neuesten Anschläge? Der Wert im Frame sagt nur, wie sicher einer erkannt ist.
    fn weigh_strikes(&mut self, dt: f32) {
        let power = self.frame.band_rms_db.map(|db| 10f32.powf(db / 10.0));
        let loudest =
            self.band_reference.iter().map(|reference| reference.0).fold(MIN_REFERENCE_DB, f32::max);
        for band in 0..BANDS {
            self.rising_for[band] = (self.rising_for[band] + dt).min(LONG_AGO);
            if self.frame.onset[band] > 0.0 {
                self.resting[band] = self.past_power.iter().map(|past| past[band]).fold(f32::MAX, f32::min);
                (self.rising_for[band], self.rising[band]) = (0.0, 0.0);
            }
            if self.rising_for[band] > RISING_SECONDS {
                continue;
            }
            let added = 10.0 * (power[band] - self.resting[band]).max(1e-12).log10();
            let full = self.band_reference[band].0.max(loudest - THIN_BAND_DB);
            let strength = ((added - full) / STRIKE_RANGE_DB + 1.0).clamp(0.0, 1.0);
            self.rising[band] = self.rising[band].max(strength);
            // Ein schwacher Anschlag löst einen starken erst ab, wenn der verklungen ist.
            if self.rising[band] > self.force[band] * (-self.since[band] / HIT_FADE).exp() {
                (self.force[band], self.since[band]) = (self.rising[band], self.rising_for[band]);
            }
        }
        self.past_power.rotate_left(1);
        self.past_power[RESTING_STEPS - 1] = power;
    }

    /// Stärke des neuesten Anschlags je Bereich. In den ersten 50 ms wächst sie noch.
    pub(crate) fn newest_strike(&self) -> [f32; BANDS] {
        self.rising
    }

    /// Rückt das Bild um `dt` Sekunden vor. `age` ist das Alter des neuesten Frames in Sekunden.
    pub fn advance(&mut self, dt: f32, age: f32) {
        self.time += f64::from(dt);
        self.mood.advance(dt);
        self.age = age.max(0.0);
        // Kommt nichts mehr an, klingt das Bild aus, statt stehen zu bleiben.
        let lost = age > LOST_SECONDS;
        if lost {
            self.quiet_seconds += dt;
        }
        let (attack, release) = (blend(dt, self.settings.attack), blend(dt, self.settings.release));
        let smooth = |value: &mut f32, target: f32| {
            *value += (target - *value) * if target > *value { attack } else { release };
        };
        for channel in 0..CHANNELS {
            for bin in 0..SPECTRUM_BINS {
                let code = self.frame.spectrum[channel][bin];
                let target =
                    if code == 0 || lost { 0.0 } else { self.spectrum_value(bin, scale::u8_to_db(code)) };
                smooth(&mut self.spectrum[channel][bin], target);
            }
        }
        self.settle(dt);
        let band_value = |db: f32, reference: Reference| {
            if lost { 0.0 } else { ((db - reference.0) / BAND_RANGE_DB + 1.0).clamp(0.0, 1.0) }
        };
        for band in 0..BANDS {
            smooth(
                &mut self.bands[band],
                band_value(self.frame.band_rms_db[band], self.band_reference[band]),
            );
        }
        let loudest = Reference(self.band_reference.iter().map(|r| r.0).fold(MIN_REFERENCE_DB, f32::max));
        for channel in 0..CHANNELS {
            smooth(&mut self.levels[channel], band_value(self.frame.rms_db[channel], loudest));
        }
        let fade = (-dt / HIT_FADE).exp();
        self.hits.iter_mut().for_each(|hit| *hit *= fade);
        self.since.iter_mut().for_each(|since| *since = (*since + dt).min(LONG_AGO));
        for ((pulse, force), since) in self.pulse.iter_mut().zip(self.force).zip(self.since) {
            let target = force * (-since / HIT_FADE).exp();
            *pulse += (target - *pulse) * blend(dt, if target > *pulse { PULSE_RISE } else { PULSE_FALL });
        }

        let calm = blend(dt, 0.12);
        self.width += (self.frame.width - self.width) * calm;
        self.correlation += (self.frame.correlation - self.correlation) * calm;

        // Eine kurze Pause im Stück soll das Bild nicht abschalten.
        let target = if self.quiet_seconds > 1.0 { 0.0 } else { 1.0 };
        self.presence += (target - self.presence) * blend(dt, if target > 0.0 { 0.15 } else { 0.7 });

        let mut sound = self.sound;
        sound.advance(self, dt);
        self.sound = sound;
    }

    /// Führt das beruhigte Spektrum nach.
    fn settle(&mut self, dt: f32) {
        let weights: [f32; 2 * BLUR_REACH + 1] = std::array::from_fn(|at| {
            let far = (at as f32 - BLUR_REACH as f32) / BLUR_BINS;
            (-0.5 * far * far).exp()
        });
        let sum: f32 = weights.iter().sum();
        let fall = blend(dt, FORM_FALL);
        let mut rise = [blend(dt, FORM_RISE); SPECTRUM_BINS];
        for (band, since) in self.since.iter().enumerate() {
            if *since < STRIKE {
                rise[band_bins(band)].fill(blend(dt, STRIKE_RISE));
            }
        }
        for (calm, sharp) in self.calm.iter_mut().zip(&self.spectrum) {
            // Das Mittel der vierten Potenzen, so bleibt ein einzelner Ton fast so hoch, wie er ist.
            let strong = sharp.map(|value| value.powi(4));
            for (bin, calm) in calm.iter_mut().enumerate() {
                let near = |(at, weight): (usize, &f32)| {
                    weight * strong[(bin + at).saturating_sub(BLUR_REACH).min(SPECTRUM_BINS - 1)]
                };
                let target = (weights.iter().enumerate().map(near).sum::<f32>() / sum).sqrt().sqrt();
                *calm += (target - *calm) * if target > *calm { rise[bin] } else { fall };
            }
        }
    }

    /// Seit einiger Zeit still: Das Programm darf die Bildrate senken.
    pub fn is_idle(&self) -> bool {
        self.presence < 0.004
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(db: f32) -> FeatureFrame {
        let mut frame = FeatureFrame::silent();
        (frame.sample_rate, frame.hop, frame.flags) = (48_000, 512, 0);
        frame.spectrum = [[scale::db_to_u8(db); SPECTRUM_BINS]; 2];
        frame.band_rms_db = [db; 3];
        frame.rms_db = [db; 2];
        frame
    }

    fn run(visual: &mut Visual, frame: &FeatureFrame, seconds: f32) {
        for _ in 0..(seconds * 93.75) as usize {
            visual.feed(frame);
            visual.advance(512.0 / 48_000.0, 0.0);
        }
    }

    #[test]
    fn quiet_and_loud_songs_fill_the_picture_alike() {
        let bin = 192; // etwa 1 kHz, dort wirkt die Höhenanhebung nicht
        let value = |db: f32| {
            let mut visual = Visual::default();
            run(&mut visual, &frame(db), 25.0);
            visual.spectrum[0][bin]
        };
        assert!((value(-8.0) - value(-30.0)).abs() < 0.05, "{} {}", value(-8.0), value(-30.0));
    }

    #[test]
    fn a_quiet_passage_stays_visibly_quieter() {
        let mut visual = Visual::default();
        run(&mut visual, &frame(-10.0), 10.0);
        let loud = visual.bands[0];
        run(&mut visual, &frame(-25.0), 1.0);
        assert!(visual.bands[0] < loud - 0.3);
    }

    #[test]
    fn a_strike_is_as_strong_as_the_sound_it_adds() {
        // Über einer leisen Fläche schlägt etwas an, die Analyse ist sich jedes Mal gleich sicher.
        let force = |db: f32| {
            let mut visual = Visual::default();
            run(&mut visual, &frame(-12.0), 5.0);
            run(&mut visual, &frame(-40.0), 0.2);
            let mut strike = frame(db);
            strike.onset = [1.0; BANDS];
            visual.feed(&strike);
            // Schon im ersten Bild steht die volle Stärke fest, im nächsten ändert sie sich nicht.
            let first = visual.force[0];
            run(&mut visual, &frame(db), 0.03);
            assert!((visual.force[0] - first).abs() < 0.05, "{first} {}", visual.force[0]);
            first
        };
        // Bei -39 dB über einer Fläche mit -40 dB kommt fast nichts dazu.
        let (loud, soft, weak) = (force(-12.0), force(-22.0), force(-39.0));
        assert!(loud > 0.9 && (0.4..0.75).contains(&soft) && weak < 0.1, "{loud} {soft} {weak}");
    }

    #[test]
    fn a_weak_strike_does_not_cut_a_strong_one_short() {
        let mut visual = Visual::default();
        run(&mut visual, &frame(-12.0), 5.0);
        run(&mut visual, &frame(-40.0), 0.2);
        for (db, seconds) in [(-12.0, 0.0), (-40.0, 0.06), (-30.0, 0.0)] {
            let mut strike = frame(db);
            strike.onset = [if seconds == 0.0 { 1.0 } else { 0.0 }; BANDS];
            visual.feed(&strike);
            visual.advance(0.01, 0.0);
            run(&mut visual, &frame(-40.0), seconds);
        }
        assert!(visual.force[0] > 0.9 && visual.since[0] > 0.05, "{} {}", visual.force[0], visual.since[0]);
    }

    #[test]
    fn the_picture_fades_when_the_source_disappears() {
        let mut visual = Visual::default();
        run(&mut visual, &frame(-10.0), 5.0);
        for i in 0..800 {
            visual.advance(0.01, i as f32 * 0.01);
        }
        assert!(visual.is_idle());
        assert!(visual.bands.iter().chain(&visual.spectrum[0]).all(|v| *v < 0.01));
    }

    #[test]
    fn silence_and_noise_floor_are_not_amplified() {
        let mut visual = Visual::default();
        run(&mut visual, &frame(-10.0), 5.0);
        let mut noise = frame(-85.0);
        run(&mut visual, &noise, 30.0);
        assert!(visual.spectrum[0].iter().all(|v| *v < 0.25));
        noise.flags = flags::SILENT;
        run(&mut visual, &noise, 8.0);
        assert!(visual.is_idle());
        run(&mut visual, &frame(-10.0), 1.0);
        assert!(visual.presence > 0.9);
    }
}
