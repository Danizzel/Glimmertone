//! Der Klang als Ganzes, für die Szenen. Ein Ton hat dort keinen eigenen Platz, sondern eine eigene Welle, die durch den ganzen Körper
//! läuft: tiefe groß und weit, hohe fein. Alle zusammen ergeben ein Muster, das nur dieser Klang hat. Im Shader macht `sound_at` in
//! `common.wgsl` das Bild daraus.
//!
//! Licht sofort, Form fließend: Ein Anschlag leuchtet im ersten Bild auf (`strike`), die Form gleitet mit Schwung zum neuen Klang (`level`).
//! Spränge auch sie, wäre jeder Schlag ein Schnitt durch das ganze Bild, und das strengt die Augen an.

use bytemuck::{Pod, Zeroable};
use gt_core::{BANDS, BASS, SPECTRUM_BINS, flags, scale};

use crate::{
    Visual,
    modes::tones::{band_of, pan_of},
    visual::blend,
};

/// So viele Wellen laufen höchstens zugleich, wie im Shader.
pub const WAVES: usize = 16;
/// Jeder Halbton hat seine eigene Welle. So viele Stufen des Spektrums umfasst er, seine Tonhöhe liegt auf der mittleren.
const STEPS: usize = 3;
const NOTES: usize = SPECTRUM_BINS / STEPS;
/// Leiser gilt ein Halbton als still.
const QUIET: f32 = 0.08;
/// So viele Halbtöne daneben darf kein lauterer liegen, sonst gehört er zu diesem. Ganz oben hört man keine einzelnen Töne mehr, nur noch
/// Zischen und Glanz. Dort genügen wenige Wellen, die übrigen gehören den leisen Instrumenten darunter.
const APART: usize = 2;
const APART_HIGH: usize = 6;
const HIGH_NOTE: usize = 90;
/// So viele Halbtöne zu beiden Seiten zählen als Umgebung. Was sich davon abhebt, ist ein Ton und bekommt eher eine Welle als Rauschen.
const AROUND: usize = 7;
/// Eine Welle weicht einem lauteren Nachbarn erst, wenn er deutlich oder so viele Sekunden lang ohne Pause lauter ist. Sonst sprängen bei
/// Rauschen die Wellen hin und her.
const KEEP: f32 = 0.80;
const PATIENCE: f32 = 0.15;
/// So schnell wachsen und vergehen Wellen, in Sekunden. Bei einem frischen Anschlag wachsen sie sofort.
const GROW: f32 = 0.05;
const FADE: f32 = 0.35;
const FRESH: f32 = 0.06;
const AT_ONCE: f32 = 0.001;
/// Oktaven im Spektrum, wie im Shader.
const OCTAVES: f32 = SPECTRUM_BINS as f32 / 36.0;
/// So träge gleitet die Form zu lauteren und leiseren Tönen, in Sekunden. Nach dem 1,7-Fachen ist der halbe Weg geschafft.
const SWELL: f32 = 0.10;
const SINK: f32 = 0.16;
/// Dasselbe für Anschläge, die als Welle durch den Körper laufen, für die Bassdrum im ganzen Körper und für die Fülle der Musik.
const SOFT: f32 = 0.022;
const HEAVE: f32 = 0.07;
const OPEN: f32 = 0.18;
/// So viele zurückliegende Werte der Anschläge merkt sich der Klang, einen je Schritt. Zusammen sind es 1,6 Sekunden.
const TRAIL: usize = 64;
const TRAIL_STEP: f32 = 0.025;
/// So viele Stufen hat ihre Welle vom Ursprung bis zu diesem Abstand, wie im Shader.
pub const RIPPLES: usize = 256;
const FARTHEST: f32 = 2.0;
/// So viele Sekunden braucht eine Szene, um sich einer anderen Musik anzupassen.
const LEARN: f32 = 6.0;
/// So schnell folgt die Farbe der Harmonie, in Sekunden.
const TINTING: f32 = 1.2;
/// Und eine Welle ihrer Lage im Stereobild.
const PANNING: f32 = 0.15;
/// Bis hierhin gilt eine Melodie als unklar, ab da als klar. In dichter Musik liegt `clear` beim Singen in der Mitte bei 0,63, in Gesangspausen
/// bei 0,41, weil die Begleitung weiterspielt (gemessen mit `examples/melodie.rs`).
const UNCLEAR: f32 = 0.36;
const CLEAR: f32 = 0.66;
/// So träge steigt und sinkt die Form mit der Melodie, in Sekunden. Nach dem 1,7-Fachen ist der halbe Weg geschafft, wie bei der übrigen Form.
/// Schneller (0,062) käme sie nur 35 ms früher an, das Bild wäre aber ein Fünftel unruhiger.
const RISE: f32 = 0.095;
/// So schnell tritt sie hervor und zurück.
const APPEAR: f32 = 0.10;
const LEAVE: f32 = 0.20;
/// Eine Melodie bewegt sich um ihre Mitte, und die ist bei jeder Stimme anders. So viele Sekunden braucht das Bild, um sie zu lernen.
const MIDDLE: f32 = 7.0;
/// Davon geht das Bild aus, solange es die Stimme nicht kennt (etwa c1). So liegt schon der erste Ton höher oder tiefer.
const USUAL: f32 = 39.0;
/// So viele Halbtöne über der Mitte ist die Form fast ganz oben. Das reicht für eine Oktave Umfang.
const REACH: f32 = 7.0;
/// Eine Silbe leuchtet sofort auf und verklingt so schnell, in Sekunden.
const SYLLABLE: f32 = 0.22;
/// So viele Teiltöne zählen für die Lautstärke der Melodie. Die oberen sind im Spektrum viel schneller da als der Grundton.
const PARTIALS: usize = 10;

/// Eine Welle, wie im Shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Wave {
    /// Tonhöhe, 0 bis 1.
    pub height: f32,
    /// Lautstärke, 0 bis 1, ohne Sprünge.
    pub level: f32,
    /// Lage im Stereobild, -1 bis 1.
    pub pan: f32,
    /// Wie stark sie gerade angeschlagen ist, 0 bis 1.
    pub strike: f32,
}

/// Eine Welle, so weit vorgerechnet, wie es an jeder Stelle eines Körpers gleich ist. Der Shader rechnet sie für Millionen Körner aus.
/// Wie `Swing` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Swing {
    /// Richtung, in die sie läuft, so lang, wie sie fein ist. Dazu ihre Phase in der Mitte.
    way: [f32; 3],
    start: f32,
    /// Lage im Stereobild, Gewicht und wie viel davon sie einer führenden Melodie überlässt.
    pan: f32,
    strong: f32,
    shy: f32,
    /// Lautstärke ohne das Muster und Anschlag.
    loud: f32,
    strike: f32,
    unused: [f32; 3],
}

impl Swing {
    fn new(wave: Wave) -> Self {
        let step = |from: f32, to: f32, x: f32| {
            let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let octave = wave.height * OCTAVES;
        // Die Richtung kommt aus der Note. Dieselbe eine Oktave höher läuft etwas gedreht, sonst sähen beide fast gleich aus.
        let turn = octave * (std::f32::consts::TAU + 0.45);
        let way = [turn.cos(), 0.9 * (octave * 2.4 + 0.6).sin(), turn.sin()];
        // Tiefe Töne wölben den ganzen Körper, hohe kräuseln ihn fein.
        let fine = 2.0 * (0.42 * octave).exp2();
        let long = fine / way.iter().map(|x| x * x).sum::<f32>().sqrt();
        // Bässe wiegen weniger, sonst sähe man neben ihnen keine leisen Instrumente.
        let power = wave.level * wave.level / (1.0 + 0.15 * fine);
        let low = step(3.4, 2.2, octave);
        Self {
            way: way.map(|x| x * long),
            start: 1.7 * octave,
            pan: wave.pan,
            strong: power * (1.0 - 0.3 * low),
            shy: power * 0.35 * low,
            loud: wave.level.powi(3),
            // Ein Becken schlägt nur wenige Wellen an, eine Snare fast alle. Darum zählen hohe mehr, und ganz oben steht eine für viele Töne.
            strike: wave.strike * (0.7 + 1.1 * wave.height + 1.6 * step(0.76, 0.84, wave.height)),
            unused: [0.0; 3],
        }
    }
}

/// Ein klingender Ton und seine Welle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Voice {
    pub wave: Wave,
    /// Wie laut er in diesem Moment ist, 0 bis 1. `wave.level` gleitet dorthin.
    pub now: f32,
    /// Wie schnell `wave.level` sich gerade ändert, je Sekunde.
    speed: f32,
}

/// Ein Wert, der mit Schwung zu seinem Ziel gleitet: ohne Sprung, ohne Knick und ohne Überschwingen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glide {
    value: f32,
    speed: f32,
}

impl Glide {
    /// Rückt um `dt` Sekunden vor. `tau` ist die Trägheit in Sekunden. Genau gerechnet, also bei jeder Bildrate gleich.
    fn toward(&mut self, target: f32, dt: f32, tau: f32) {
        let off = self.value - target;
        let push = (self.speed + off / tau) * dt;
        let fade = (-dt / tau).exp();
        self.value = target + (off + push) * fade;
        self.speed = (self.speed - push / tau) * fade;
    }
}

/// Charakter der Musik über die letzten Sekunden, alles 0 bis 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Character {
    /// Wo der Schwerpunkt des Klangs liegt: dunkel oder hell.
    pub bright: f32,
    /// Wie viel angeschlagen wird: Flächen oder dichter Rhythmus.
    pub busy: f32,
    /// Wie breit es im Stereobild klingt.
    pub wide: f32,
    /// Wenige klare Töne oder viele zugleich.
    pub rich: f32,
    /// Wie `busy`, springt aber bei jedem Anschlag ein Stück.
    struck: f32,
    /// Sekunden Musik, aus denen das bekannt ist.
    heard: f32,
}

/// Die führende Melodie, wie die Szenen sie zeigen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lead {
    height: Glide,
    level: Glide,
    /// Silben als Licht, 0 bis 1.
    pub syllable: f32,
    pub pan: f32,
    /// Mitte ihrer Tonhöhen in Halbtönen und wie viele Sekunden sie schon bekannt ist.
    middle: f32,
    heard: f32,
    /// Lautstärke ihrer Teiltöne, sofort und träge. Der Unterschied ist die Silbe.
    loud: f32,
    before: f32,
}

impl Lead {
    /// -1 tief, 0 in der Mitte ihres Umfangs, 1 hoch. Fließend.
    pub fn height(&self) -> f32 {
        self.height.value
    }

    /// Wie deutlich eine Melodie führt, 0 bis 1. Fließend.
    pub fn level(&self) -> f32 {
        self.level.value.clamp(0.0, 1.0)
    }

    fn advance(&mut self, visual: &Visual, dt: f32) {
        let melody = &visual.melody;
        let clear = ((melody.clear - UNCLEAR) / (CLEAR - UNCLEAR)).clamp(0.0, 1.0);
        let clear = clear * clear * (3.0 - 2.0 * clear);
        let sings = melody.hz > 0.0 && clear > 0.15;
        self.level.toward(clear, dt, if clear > self.level.value { APPEAR } else { LEAVE });
        let bin = scale::hz_to_bin(melody.hz.max(1.0));
        if sings {
            let note = bin / STEPS as f32;
            if self.heard == 0.0 {
                self.middle = 0.5 * (note + USUAL);
            }
            self.heard += dt;
            self.middle += (note - self.middle) * blend(dt, MIDDLE.min(1.0 + self.heard));
            let way = (note - self.middle) / REACH;
            // Einer unklaren Melodie folgt die Form träger, sonst spränge sie in jeder Gesangspause zum Bass.
            self.height.toward(way / (1.0 + way * way).sqrt() * 1.2, dt, RISE / clear);
        }
        // Zwischen den Teiltönen klingt die Begleitung, darüber hinaus ragt nur die Melodie.
        let at = |bin: f32| {
            let bin = (bin.round().max(0.0) as usize).min(SPECTRUM_BINS - 1);
            visual.spectrum[0][bin].min(visual.spectrum[1][bin])
        };
        let (mut sum, mut left, mut right) = (0.0, 0.0, 0.0);
        for n in 1..=PARTIALS {
            let place = bin + 36.0 * (n as f32).log2();
            let gap = 18.0 * (1.0 + 1.0 / n as f32).log2();
            sum += (at(place) - 0.5 * (at(place - gap) + at(place + gap))).max(0.0);
            let place = (place.round() as usize).min(SPECTRUM_BINS - 1);
            left += visual.calm[0][place];
            right += visual.calm[1][place];
        }
        let loud = if sings { (4.0 * sum / PARTIALS as f32).min(1.0) } else { 0.0 };
        self.loud += (loud - self.loud) * blend(dt, if loud > self.loud { 0.010 } else { 0.05 });
        self.before += (self.loud - self.before) * blend(dt, 0.16);
        let fresh = (2.2 * (self.loud - self.before)).clamp(0.0, 1.0);
        self.syllable = fresh.max(self.syllable * (-dt / SYLLABLE).exp());
        let range = visual.settings.range_db / PARTIALS as f32;
        self.pan += (pan_of(range * left, range * right) - self.pan) * blend(dt, PANNING);
    }
}

#[derive(Clone, Copy)]
pub struct Sound {
    /// Jeder Ton behält seinen Platz, solange er klingt.
    pub voices: [Voice; WAVES],
    pub character: Character,
    /// Mitte der Farben, 0 bis 1. Sie folgt der Harmonie und der Klangfarbe.
    pub tint: f32,
    /// Sekunden, die jeder Halbton schon leiser ist als ein Nachbar.
    beaten: [f32; NOTES],
    /// Anschläge tief, mittel, hoch ohne harte Kante.
    strikes: [Glide; BANDS],
    /// Dieselben Werte früher, der neueste zuerst, und wie viele Sekunden er alt ist.
    past: [[f32; BANDS]; TRAIL - 1],
    past_age: f32,
    heave: Glide,
    full: Glide,
    pub lead: Lead,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            voices: Default::default(),
            character: Character::default(),
            tint: 0.0,
            beaten: [0.0; NOTES],
            strikes: Default::default(),
            past: [[0.0; BANDS]; TRAIL - 1],
            past_age: 0.0,
            heave: Glide::default(),
            full: Glide::default(),
            lead: Lead::default(),
        }
    }
}

impl Sound {
    /// Lernt aus einem neuen Frame.
    pub fn listen(&mut self, visual: &Visual) {
        let frame = visual.frame();
        if frame.has(flags::SILENT) {
            return;
        }
        let dt = frame.hop as f32 / frame.sample_rate.max(1) as f32;
        let (mut sum, mut place, mut squares) = (0.0, 0.0, 0.0);
        for bin in 0..SPECTRUM_BINS {
            let weight = visual.calm[0][bin].max(visual.calm[1][bin]).powi(3);
            sum += weight;
            place += weight * bin as f32;
            squares += weight * weight;
        }
        if sum < 1e-3 {
            return;
        }
        let center = place / sum / SPECTRUM_BINS as f32;
        // Auf so viele Stufen verteilt sich der Klang.
        let spread = sum * sum / squares.max(1e-6) / SPECTRUM_BINS as f32;
        let strikes: f32 = frame.onset.iter().filter(|onset| **onset > 0.25).count() as f32 / dt;
        let own = &mut self.character;
        own.heard += dt;
        // Am Anfang eines Stücks zählt jeder Eindruck viel, später wenig.
        let share = blend(dt, LEARN.min(0.5 + own.heard));
        own.bright += (((center - 0.33) / 0.24).clamp(0.0, 1.0) - own.bright) * share;
        own.struck += ((strikes / 11.0).min(8.0) - own.struck) * share;
        own.busy += (own.struck - own.busy) * blend(dt, 0.8);
        // Die Breite ist ein Verhältnis von Energien und selbst bei breiten Mischungen klein. Die Wurzel macht Amplituden daraus.
        own.wide += (((visual.width.sqrt() - 0.08) / 0.40).clamp(0.0, 1.0) - own.wide) * share;
        own.rich += ((spread / 0.55).min(1.0) - own.rich) * share;
    }

    pub fn waves(&self) -> [Wave; WAVES] {
        self.voices.map(|voice| voice.wave)
    }

    /// Dieselben Wellen für `sound_at`, die klingenden zuerst, und ihre Zahl.
    pub fn swings(&self) -> ([Swing; WAVES], usize) {
        let mut swings = [Swing::default(); WAVES];
        let heard = self.waves().into_iter().filter(|wave| wave.level >= 0.01 || wave.strike >= 0.01);
        let count = swings.iter_mut().zip(heard).map(|(slot, wave)| *slot = Swing::new(wave)).count();
        (swings, count)
    }

    /// Wie stark die Bassdrum den Körper gerade hebt und wie voll die Musik ist, beides 0 bis 1 und fließend.
    pub fn heave(&self) -> f32 {
        self.heave.value
    }

    pub fn full(&self) -> f32 {
        self.full.value
    }

    /// Verlauf der Anschläge: jetzt, dann alle [`TRAIL_STEP`] Sekunden zurück. Dazu das Alter des zweiten Werts.
    fn trail(&self) -> ([[f32; BANDS]; TRAIL], f32) {
        let now = self.strikes();
        (std::array::from_fn(|at| if at == 0 { now } else { self.past[at - 1] }), self.past_age)
    }

    /// Anschläge tief, mittel und hoch, fließend.
    pub fn strikes(&self) -> [f32; BANDS] {
        self.strikes.map(|strike| strike.value)
    }

    /// Wellen, die von Anschlägen ausgehen und nach außen laufen, für Abstände vom Ursprung bis [`FARTHEST`], 1 ist der Rand. Der Abstand
    /// ist also Zeit: Man sieht den Rhythmus der letzten Sekunde, und jeder Schlag läuft zu Ende, auch wenn der nächste schon da ist. Hohe
    /// laufen schneller. Zuerst die Welle für die Form, dann dieselbe als Licht: Es leuchtet mit `pulse` im ersten Bild am Ursprung auf. Als
    /// Drittes die Welle nur der tiefen Anschläge, der vierte Wert ist frei.
    ///
    /// Das rechnet der Prozessor einmal je Bild. Läse jedes der Millionen Körner selbst im Verlauf nach, dauerte das Streuen doppelt so lange.
    pub fn ripples(&self, pulse: [f32; BANDS]) -> [[f32; 4]; RIPPLES] {
        let (trail, age) = self.trail();
        std::array::from_fn(|step| {
            let far = FARTHEST * step as f32 / (RIPPLES - 1) as f32;
            let (mut waves, mut light) = ([0.0; BANDS], 0.0);
            for band in 0..BANDS {
                let ago = far / [0.80, 1.00, 1.25][band];
                let at = (ago - age).max(0.0) / TRAIL_STEP + (ago / age.max(1e-4)).min(1.0);
                let i = (at as usize).min(TRAIL - 2);
                let struck =
                    trail[i][band] + (trail[i + 1][band] - trail[i][band]) * (at - i as f32).min(1.0);
                waves[band] = struck * [1.0, 0.7, 0.4][band] * (-ago * [0.9, 1.2, 1.7][band]).exp();
                let off = far / [0.46, 0.36, 0.26][band];
                light += pulse[band] * [0.6, 0.5, 0.4][band] * (-off * off).exp();
            }
            let wave: f32 = waves.iter().sum();
            [wave, light + wave, waves[BASS], 0.0]
        })
    }

    /// Merkt sich die Anschläge. So läuft jeder als Welle bis zum Rand, auch wenn der nächste schon da ist.
    fn remember(&mut self, visual: &Visual, dt: f32) {
        let before = self.strikes();
        for (strike, pulse) in self.strikes.iter_mut().zip(visual.pulse) {
            strike.toward(pulse, dt, SOFT);
        }
        let after = self.strikes();
        self.past_age += dt;
        while self.past_age > TRAIL_STEP {
            self.past_age -= TRAIL_STEP;
            // Der Schritt lag zwischen dem letzten Bild und diesem.
            let share = (self.past_age / dt.max(1e-6)).clamp(0.0, 1.0);
            self.past.rotate_right(1);
            self.past[0] = std::array::from_fn(|band| after[band] + (before[band] - after[band]) * share);
        }
        self.heave.toward(visual.pulse[BASS], dt, HEAVE);
        self.full.toward(visual.mood.fullness(), dt, OPEN);
    }

    /// Führt die Wellen für das nächste Bild nach. Töne blenden ein und aus, keine Welle wandert zu einem anderen Ton.
    pub fn advance(&mut self, visual: &Visual, dt: f32) {
        self.remember(visual, dt);
        self.lead.advance(visual, dt);
        let levels: [f32; NOTES] = std::array::from_fn(|note| {
            bins_of(note).map(|bin| visual.calm[0][bin].max(visual.calm[1][bin])).fold(0.0, f32::max)
        });
        // Die Nachbarn zählen etwas mit, so gewinnt bei gleich lauten Halbtönen der mittlere.
        let levels: [f32; NOTES] = std::array::from_fn(|note| {
            0.8 * levels[note] + 0.1 * (levels[note.saturating_sub(1)] + levels[(note + 1).min(NOTES - 1)])
        });
        let near = |note: usize| levels[beside(note)].iter().copied().fold(0.0, f32::max);
        // Leise Instrumente neben lauten: Wer sich von seiner Umgebung abhebt, zählt mehr.
        let stands_out = |note: usize| {
            let around = note.saturating_sub(AROUND)..(note + AROUND + 1).min(NOTES);
            let many = around.len() as f32;
            (levels[note] - levels[around].iter().sum::<f32>() / many).max(0.0)
        };
        let rank = |note: usize| levels[note] * (0.35 + 2.6 * stands_out(note)).min(1.0);
        for (note, beaten) in self.beaten.iter_mut().enumerate() {
            *beaten = if levels[note] < near(note) { *beaten + dt } else { 0.0 };
        }
        let fade = blend(dt, FADE);
        let mut taken = [false; NOTES];
        for voice in self.voices.iter_mut().filter(|voice| voice.now > 0.0 || voice.wave.level > 0.0) {
            let note = note_of(voice.wave.height);
            let stays =
                levels[note] > QUIET && levels[note] >= KEEP * near(note) && self.beaten[note] < PATIENCE;
            let target = if stays { levels[note] } else { 0.0 };
            let fresh = visual.since[band_of(voice.wave.height)] < FRESH;
            let grow = blend(dt, if fresh { AT_ONCE } else { GROW });
            voice.now += (target - voice.now) * if target > voice.now { grow } else { fade };
            if stays {
                taken[beside(note)].fill(true);
                voice.wave.pan += (pan_of_note(visual, note) - voice.wave.pan) * blend(dt, PANNING);
            } else if voice.now.max(voice.wave.level) < 0.03 {
                *voice = Voice::default();
            }
        }
        // Neue Töne, die lautesten zuerst. Ist alles belegt, weicht die leiseste verklingende Welle.
        while let Some(note) = (0..NOTES)
            .filter(|note| !taken[*note] && levels[*note] > 1.5 * QUIET && levels[*note] >= near(*note))
            .max_by(|a, b| rank(*a).total_cmp(&rank(*b)))
        {
            taken[beside(note)].fill(true);
            let size = |voice: &Voice| voice.now.max(voice.wave.level);
            let Some(slot) = self.voices.iter_mut().min_by(|a, b| size(a).total_cmp(&size(b))) else { break };
            if size(slot) > 0.35 * levels[note] {
                break;
            }
            let height = (note * STEPS) as f32 / (SPECTRUM_BINS - 1) as f32;
            let fresh = visual.since[band_of(height)] < FRESH;
            let now = levels[note] * blend(dt, if fresh { AT_ONCE } else { GROW });
            let wave = Wave { height, level: 0.0, pan: pan_of_note(visual, note), strike: 0.0 };
            *slot = Voice { wave, now, speed: 0.0 };
        }

        let (mut x, mut y, mut sum) = (0.0, 0.0, 0.0);
        for voice in &mut self.voices {
            let mut level = Glide { value: voice.wave.level, speed: voice.speed };
            level.toward(voice.now, dt, if voice.now > level.value { SWELL } else { SINK });
            (voice.wave.level, voice.speed) = (level.value.max(0.0), level.speed);
            let wave = &mut voice.wave;
            // Stärkere Potenz, damit man starke und schwache Schläge auseinanderhält.
            wave.strike = visual.pulse[band_of(wave.height)].powf(1.6) * voice.now;
            let weight = wave.level.powi(3);
            let (sin, cos) = (std::f32::consts::TAU * OCTAVES * wave.height).sin_cos();
            (x, y, sum) = (x + weight * cos, y + weight * sin, sum + weight);
        }
        if sum > 0.01 {
            // Verwandte Akkorde liegen nah beieinander, ganz andere weit auseinander.
            let way = 2.5 * (x + 0.6 * y) / sum;
            let harmony = 0.5 + 0.5 * way / (1.0 + way * way).sqrt();
            let target = (0.65 * harmony + 0.35 * self.character.bright).clamp(0.0, 1.0);
            self.tint += (target - self.tint) * blend(dt, TINTING);
        }
    }
}

/// Halbtöne, die sich mit diesem eine Welle teilen.
fn beside(note: usize) -> std::ops::Range<usize> {
    let apart = if note < HIGH_NOTE { APART } else { APART_HIGH };
    note.saturating_sub(apart)..(note + apart + 1).min(NOTES)
}

fn note_of(height: f32) -> usize {
    (((height * (SPECTRUM_BINS - 1) as f32).round() as usize + STEPS / 2) / STEPS).min(NOTES - 1)
}

fn bins_of(note: usize) -> std::ops::Range<usize> {
    (note * STEPS).saturating_sub(STEPS / 2)..(note * STEPS + STEPS / 2 + 1).min(SPECTRUM_BINS)
}

/// Lage eines Halbtons im Stereobild.
fn pan_of_note(visual: &Visual, note: usize) -> f32 {
    let level = |channel: usize| visual.calm[channel][bins_of(note)].iter().copied().fold(0.0, f32::max);
    let range = visual.settings.range_db;
    pan_of(range * level(0), range * level(1))
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, produced, synth, tone};

    use super::*;

    /// Der Klang am Ende von `audio`.
    fn after(audio: &Stereo) -> Sound {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(frame.hop as f32 / 48_000.0, 0.0);
        });
        visual.sound
    }

    #[test]
    fn the_same_music_always_gives_the_same_waves() {
        let audio = produced(48_000, 3.0);
        let (once, again) = (after(&audio), after(&audio));
        assert_eq!((once.voices, once.character, once.tint), (again.voices, again.character, again.tint));
    }

    #[test]
    fn a_tone_becomes_one_wave_at_its_height_and_side() {
        let waves = after(&tone(48_000, 440.0, 0.3, -1.0, 1.0)).waves();
        let loud = waves.iter().max_by(|a, b| a.level.total_cmp(&b.level)).unwrap();
        // 440 Hz liegt vier Oktaven über dem tiefsten Ton.
        assert!((loud.height * (SPECTRUM_BINS - 1) as f32 - 144.0).abs() < 0.1, "{loud:?}");
        assert!(loud.pan < -0.9, "{loud:?}");
    }

    #[test]
    fn waves_fade_in_and_out_but_never_wander() {
        let audio = produced(48_000, 4.0);
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        let mut before = [Wave::default(); WAVES];
        let mut most = 0;
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(frame.hop as f32 / 48_000.0, 0.0);
            let now = visual.sound.waves();
            most = most.max(now.iter().filter(|wave| wave.level > 0.1).count());
            // Was laut war, klingt auf derselben Höhe weiter.
            for old in before.iter().filter(|wave| wave.level > 0.35) {
                assert!(
                    now.iter().any(|wave| wave.height == old.height && wave.level > 0.8 * old.level),
                    "{old:?}"
                );
            }
            before = now;
        });
        assert!(most > 8, "höchstens {most} Wellen bei dichter Musik");
    }

    /// Spielt `audio` mit 165 Bildern je Sekunde ab, `see` bekommt jedes Bild.
    fn play(audio: &Stereo, mut see: impl FnMut(f64, &Visual)) {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
        let mut frames = Vec::new();
        analyzer.push(&samples, 0, |frame| frames.push(*frame));
        let mut frames = frames.iter().peekable();
        let mut visual = Visual::default();
        for step in 0..(samples.len() as f64 / 48_000.0 * 165.0) as usize {
            let now = step as f64 / 165.0;
            while let Some(frame) = frames.next_if(|frame| frame.sample_pos as f64 / 48_000.0 <= now) {
                visual.feed(frame);
            }
            visual.advance(1.0 / 165.0, 0.0);
            see(now, &visual);
        }
    }

    /// Führt 165-mal je Sekunde eine Melodie vor, `sung` sagt ihre Tonhöhe. Ihre Teiltöne stehen im Spektrum.
    fn sing(seconds: f32, sung: impl Fn(f32) -> Option<f32>, mut see: impl FnMut(f32, &Lead)) {
        let mut visual = Visual::default();
        let mut lead = Lead::default();
        for step in 0..(seconds * 165.0) as usize {
            let now = step as f32 / 165.0;
            let hz = sung(now);
            (visual.melody.hz, visual.melody.clear) = (hz.unwrap_or(0.0), hz.map_or(0.0, |_| 0.9));
            visual.spectrum = [[0.0; SPECTRUM_BINS]; 2];
            for n in 1..=PARTIALS {
                let Some(hz) = hz else { break };
                let bin = (scale::hz_to_bin(hz * n as f32).round() as usize).min(SPECTRUM_BINS - 1);
                visual.spectrum.iter_mut().for_each(|side| side[bin] = 0.6);
            }
            lead.advance(&visual, 1.0 / 165.0);
            see(now, &lead);
        }
    }

    #[test]
    fn the_shape_follows_the_melody_up_and_down_without_jumps() {
        // Eine Oktave auf und ab, jeder Ton 0,6 s lang.
        let notes = [220.0, 330.0, 440.0, 330.0];
        let (mut before, mut jump, mut seen) = (0.0, 0.0f32, [0.0; 4]);
        let sung = |now: f32| Some(notes[(now / 0.6) as usize % 4]);
        sing(7.2, sung, |now, lead| {
            jump = jump.max((lead.height() - before).abs());
            before = lead.height();
            seen[(now / 0.6) as usize % 4] = lead.height();
        });
        assert!(seen[0] < -0.35 && seen[2] > 0.35, "tief und hoch: {seen:?}");
        assert!(seen[0] < seen[1] && seen[1] < seen[2], "dazwischen: {seen:?}");
        assert!(jump < 0.06, "springt um {jump} in einem Bild");
    }

    #[test]
    fn a_high_voice_starts_higher_than_a_low_one() {
        let first = [131.0, 523.0].map(|hz| {
            let mut height = 0.0;
            sing(0.5, |_| Some(hz), |_, lead| height = lead.height());
            height
        });
        assert!(first[0] < -0.2 && first[1] > 0.2, "{first:?}");
    }

    #[test]
    fn syllables_light_up_at_once_and_without_melody_all_is_calm() {
        // Zwei Silben, dann Schluss.
        let sung = |now: f32| (now < 0.3 || (0.6..0.9).contains(&now)).then_some(294.0);
        let (mut soon, mut held, mut over) = (0.0f32, 1.0f32, 1.0f32);
        sing(2.5, sung, |now, lead| {
            if (0.6..0.625).contains(&now) {
                soon = soon.max(lead.syllable);
            } else if (0.55..0.6).contains(&now) {
                held = held.min(lead.syllable);
            } else if now > 2.0 {
                over = lead.level().max(lead.syllable);
            }
        });
        assert!(soon > 0.5, "die Silbe leuchtet nach 25 ms erst mit {soon}");
        assert!(held < 0.35, "die Pause davor ist noch {held} hell");
        assert!(over < 0.02, "ohne Melodie bleibt {over}");
    }

    #[test]
    fn a_strike_lights_up_at_once_but_the_shape_glides() {
        let mut audio = Stereo::silence(48_000, 3.0);
        synth::pad(&mut audio, 0.0, 3.0, &[220.0, 277.18, 329.63], 0.05, 0.3);
        for at in [0.5, 1.0, 1.5, 2.0, 2.5] {
            synth::kick(&mut audio, at, 0.9);
            synth::snare(&mut audio, at + 0.25, 0.7);
        }
        let mut before = Sound::default();
        let (mut light, mut shape, mut size) = (0.0f32, 0.0f32, 0.0f32);
        play(&audio, |now, visual| {
            let sound = visual.sound;
            // Am Anfang stellt sich der Pegel noch ein.
            if now > 1.2 {
                for voice in &sound.voices {
                    let old = before.voices.iter().find(|old| old.wave.height == voice.wave.height);
                    let old = old.map_or(Wave::default(), |old| old.wave);
                    light = light.max(voice.wave.strike - old.strike);
                    shape = shape.max((voice.wave.level - old.level).abs());
                }
                size = size.max((sound.heave() - before.heave()).abs());
            }
            before = sound;
        });
        assert!(light > 0.15, "das Licht braucht zu lange: höchstens {light} je Bild");
        assert!(shape < 0.04, "die Form springt um {shape}");
        assert!(size < 0.05, "die Größe springt um {size}");
    }

    #[test]
    fn every_strike_travels_to_the_edge_even_if_the_next_one_comes() {
        let mut audio = Stereo::silence(48_000, 2.2);
        for at in [0.3, 0.9, 1.2, 1.6, 1.9] {
            synth::kick(&mut audio, at, 0.9);
        }
        let mut seen = Vec::new();
        play(&audio, |now, visual| {
            if seen.is_empty() && now > 2.1 {
                let (trail, age) = visual.sound.trail();
                let bass: Vec<f32> = trail.iter().map(|strikes| strikes[BASS]).collect();
                for at in 1..TRAIL - 1 {
                    if bass[at] > 0.2 && bass[at] >= bass[at - 1] && bass[at] > bass[at + 1] {
                        seen.push(now - f64::from(age + (at - 1) as f32 * TRAIL_STEP));
                    }
                }
            }
        });
        // Der neueste zuerst. Die Welle beginnt sofort, ihr höchster Punkt kommt etwa eine Zehntelsekunde nach dem Schlag.
        assert_eq!(seen.len(), 4, "{seen:?}");
        for (seen, at) in seen.iter().zip([1.9, 1.6, 1.2, 0.9]) {
            assert!((0.0..0.14).contains(&(seen - at)), "{seen} statt {at}");
        }
    }

    #[test]
    fn gliding_is_the_same_at_every_frame_rate() {
        let [slow, fast] = [30, 240].map(|fps| {
            let mut glide = Glide::default();
            (0..fps / 5).for_each(|_| glide.toward(1.0, 1.0 / fps as f32, SWELL));
            glide.value
        });
        assert!((slow - fast).abs() < 1e-3 && (0.4..0.8).contains(&slow), "{slow} {fast}");
    }

    #[test]
    fn different_music_has_a_different_character() {
        // Ein tiefer Ton genau in der Mitte gegen eine breite, helle Mischung mit Schlagzeug.
        let dark = after(&tone(48_000, 98.0, 0.3, 0.0, 6.0));
        let dense = after(&produced(48_000, 6.0));
        let (a, b) = (dark.character, dense.character);
        assert!(b.bright > a.bright + 0.2 && b.busy > a.busy + 0.2, "{a:?} {b:?}");
        assert!(b.wide > a.wide + 0.2 && b.rich > a.rich + 0.2, "{a:?} {b:?}");
    }

    #[test]
    fn the_colour_follows_the_harmony() {
        // Dieselbe Klangfarbe, nur die Note ist eine andere.
        let [a, d_sharp] = [110.0, 155.56].map(|hz| after(&tone(48_000, hz, 0.3, 0.0, 5.0)).tint);
        assert!((a - d_sharp).abs() > 0.2, "{a} {d_sharp}");
    }
}
