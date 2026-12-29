//! Szene: Feuerwerk über einem See. Am Ufer stehen feste Batterien, links der linke Kanal, rechts der rechte. Jeder Anschlag knallt im
//! selben Moment über seiner Batterie, und seine Blüte entsteht ganz aus dem Klang: Note, Mitklang und Charakter bestimmen stetig Form,
//! Sternzahl, Schweife, Ringe, Blätter, zweites Aufbrechen und Knistern. Farben kommen aus Harmonie und Note. Am Ufer wogt ein
//! Funkenvorhang mit dem ganzen Klang, und gehaltene Töne schweben als Lichtkugeln darüber.

use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use gt_core::{BINS_PER_OCTAVE, HIGH, SPECTRUM_BINS};

use super::{
    ParamBlock,
    dust::Dust,
    tones::{Strikes, Tone, band_of},
    view::{View, tone_text, word},
};
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual, gpu::bind, mode::RenderCtx, renderer::Setup,
    shader::Pipeline, shader::shader_file,
};

const MOST: u32 = 400_000;
/// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie im Shader.
const STAR: u32 = 16;
/// So viele Schüsse sind gleichzeitig zu sehen, wie im Shader.
const SHOTS: usize = 48;
/// Tonlagen der Batterien auf jeder Seite: feste Plätze am Ufer, damit nichts hin und her springt.
const BATTERIES: [f32; 7] = [0.155, 0.36, 0.455, 0.55, 0.65, 0.775, 0.925];
/// So viele Explosionen beleuchten Rauch und Wasser, wie im Shader.
const GLOWS: usize = 10;
/// Ab dieser Stärke steigt eine ganze Salve.
const SALVO: f32 = 0.72;
/// Abstand des tiefsten Tons von der Mitte und Breite des Tonumfangs in Bildhöhen, wie im Shader.
const INNER: f32 = 0.045;
const SPAN: f32 = 0.74;
/// Höhe des Ufers und Abstand der Kamera, wie im Shader.
const LAKE: f32 = -0.27;
const AWAY: f32 = 2.4;
/// Nach dieser Zeit platzt eine Rakete, wie im Shader.
const CLIMB: f32 = 0.012;
/// So lange wird ein Schuss noch stärker, wenn sein Anschlag es wird.
const GROWS: f32 = 0.04;
/// Verglüht, egal wie lange die Blüte lebt.
const OLD: f32 = 60.0;
/// Oktaven im Spektrum, um aus der Tonhöhe stetig den Notennamen zu gewinnen.
const OCTAVES: f32 = (SPECTRUM_BINS - 1) as f32 / BINS_PER_OCTAVE as f32;

const PARAMS: &[Param] = &[
    Param { key: "count", name: "Punkte", min: 20.0, max: 400.0, default: 300.0, unit: "Tsd." },
    Param { key: "size", name: "Größe", min: 0.3, max: 2.0, default: 1.0, unit: "" },
    Param { key: "jets", name: "Funkenvorhang", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "tilt", name: "Neigung", min: -4.5, max: 60.0, default: -2.0, unit: "°" },
    Param { key: "turn", name: "Drehung", min: -180.0, max: 180.0, default: 0.0, unit: "°" },
    Param { key: "near", name: "Nähe", min: 0.5, max: 2.5, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const COUNT: usize = 0;
const TILT: usize = 3;
const TURN: usize = 4;
const NEAR: usize = 5;

/// Gestalt und Farbe einer Blüte, stetig aus dem Klang beim Anschlag abgeleitet. Wie im Shader, dort stehen die Felder direkt im Schuss.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Bloom {
    /// So lange ist sie zu sehen, in Sekunden.
    life: f32,
    /// Grundfarbe in `band_palette` (0 bis 1) und Verlauf von innen nach außen.
    tint: f32,
    tint_span: f32,
    /// Sternzahl, Ausdehnung, Luftwiderstand und Schwerkraft.
    stars: f32,
    wide: f32,
    drag: f32,
    fall: f32,
    /// Schweiflänge (s), Ring-Anteil (0 Kugel bis 1 Saturnring), Blatt-Tiefe und Blattzahl.
    tail: f32,
    ring: f32,
    petal: f32,
    lobes: f32,
    /// Kontrastierender Kern, zweites Aufbrechen, Knistern und Drehlage.
    core: f32,
    split: f32,
    crackle: f32,
    spin: f32,
}

/// Ein Schuss. Alles Weitere rechnet der Shader daraus.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Shot {
    /// Stärke im linken und im rechten Kanal, 0 bis 1.
    power: [f32; 2],
    /// Tonlage der Batterie am Ufer.
    tone: f32,
    /// Sekunden seit dem Anschlag, bei späteren Schüssen einer Salve erst einmal kleiner als 0.
    age: f32,
    /// Neigung zur Seite, -1 bis 1.
    lean: f32,
    bloom: Bloom,
}

impl Shot {
    /// Anteil der Lebenszeit, der vorbei ist.
    fn done(&self) -> f32 {
        (self.age - CLIMB) / self.bloom.life
    }
}

/// Was der Shader in jedem Bild neu bekommt.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Scene {
    shots: [Shot; SHOTS],
    /// Schein der hellsten Explosionen: Ort, Licht und Farbton.
    glows: [[f32; 4]; GLOWS],
}

pub struct Firework {
    params: ParamBlock,
    dust: Dust,
    lake: Pipeline,
    lake_group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    shots: [Shot; SHOTS],
    /// Welcher Anschlag hat den Schuss ausgelöst?
    keys: [Option<u32>; SHOTS],
    strikes: Strikes,
    /// Nummer des nächsten Anschlags, der noch nicht abgeschossen ist.
    next_key: u32,
    dropped: bool,
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Nummer der Batterie, zu der eine Tonlage gehört. Sie bleibt immer im eigenen Bereich.
fn battery_of(height: f32) -> usize {
    let own = (0..BATTERIES.len()).filter(|battery| band_of(BATTERIES[*battery]) == band_of(height));
    let far = |battery: usize| (BATTERIES[battery] - height).abs();
    own.min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap_or(0)
}

/// Anteil links und rechts: Was in der Mitte liegt, zählt auf beiden Seiten voll, was nur in einem Kanal klingt, nur dort.
fn shares(pan: f32) -> [f32; 2] {
    [-1.0, 1.0].map(|side: f32| (1.0 + side * pan).clamp(0.0, 1.0))
}

fn power_of(tone: Tone, strength: f32) -> [f32; 2] {
    shares(tone.pan).map(|share| strength * (0.4 + 0.6 * tone.level) * share)
}

/// Misst über ein weich gewichtetes Fenster (±10 Stufen), wie tonal (1) oder rauschhaft (0, etwa Becken/Snare) die Gegend ist.
/// Die Dreiecksgewichtung vermeidet Kanten-Sprünge beim Verschieben der Tonhöhe.
fn purity_bin(visual: &Visual, center: usize) -> f32 {
    let level = |bin: usize| visual.spectrum[0][bin].max(visual.spectrum[1][bin]);
    let start = center.saturating_sub(10);
    let end = (center + 10).min(SPECTRUM_BINS - 1);
    let (mut peak, mut sum, mut weight_sum) = (0.0f32, 0.0f32, 0.0f32);
    for bin in start..=end {
        let weight = 1.0 - center.abs_diff(bin) as f32 / 11.0;
        let v = level(bin);
        peak = peak.max(v * weight);
        sum += v * weight;
        weight_sum += weight;
    }
    let mean = sum / weight_sum.max(1e-4);
    let flatness = (mean / peak.max(0.05)).clamp(0.0, 1.0);
    // Stille Gegenden gelten nicht als Rauschen, erst kräftiges flaches Spektrum zählt als Rauschen.
    let noise = smoothstep(0.54, 0.86, flatness) * smoothstep(0.04, 0.16, peak);
    1.0 - noise
}

fn purity_at(visual: &Visual, height: f32) -> f32 {
    let pos = height.clamp(0.0, 1.0) * (SPECTRUM_BINS - 1) as f32;
    let lo = (pos.floor() as usize).min(SPECTRUM_BINS - 1);
    let hi = (lo + 1).min(SPECTRUM_BINS - 1);
    let frac = pos - lo as f32;
    purity_bin(visual, lo) * (1.0 - frac) + purity_bin(visual, hi) * frac
}

/// Bildet eine Blüte stetig aus Tonhöhe, Pegel, Notennamen, gleichzeitig klingenden Wellen und Charakter der Musik.
/// Nichts springt bei kleinen Änderungen des Klangs, und derselbe Klang ergibt immer dieselbe Blüte.
fn bloom_of(height: f32, level: f32, strength: f32, visual: &Visual) -> Bloom {
    let height = height.clamp(0.0, 1.0);
    let octave = height * OCTAVES;
    let (note_sin, note_cos) = (TAU * octave).sin_cos();
    let purity = purity_at(visual, height);
    let noise = 1.0 - purity;
    let ch = visual.sound.character;
    let busy = ch.busy.clamp(0.0, 1.0);
    let calm = 1.0 - busy;

    // Gleichzeitig klingende Wellen: Stimmenzahl, Spannweite und Schwerpunkt auf dem Notenkreis.
    let (mut sum_w, mut sum_w2, mut mean_h, mut mean_h2) = (0.0, 0.0, 0.0, 0.0);
    let (mut chord_x, mut chord_y, mut rel_x, mut rel_y) = (0.0, 0.0, 0.0, 0.0);
    for voice in &visual.sound.voices {
        // Hier zählt der Moment des Anschlags, nicht die fließende Form.
        let (tone, now) = (voice.wave.height, voice.now);
        if now < 0.04 {
            continue;
        }
        let wt = now * now;
        sum_w += wt;
        sum_w2 += wt * wt;
        mean_h += wt * tone;
        mean_h2 += wt * tone * tone;
        let (ws, wc) = (TAU * tone * OCTAVES).sin_cos();
        chord_x += wt * wc;
        chord_y += wt * ws;
        let (rs, rc) = (TAU * (tone - height) * OCTAVES).sin_cos();
        rel_x += wt * rc;
        rel_y += wt * rs;
    }
    let (poly, spread, chord_a, chord_b, rel_align, rel_twist) = if sum_w > 1e-4 {
        let eff = sum_w * sum_w / sum_w2.max(1e-6);
        let poly = ((eff - 1.0) / 5.0).clamp(0.0, 1.0);
        let avg = mean_h / sum_w;
        let var = (mean_h2 / sum_w - avg * avg).max(0.0);
        let spread = (var.sqrt() / 0.28).clamp(0.0, 1.0);
        (
            poly,
            spread,
            (chord_x / sum_w).clamp(-1.0, 1.0),
            (chord_y / sum_w).clamp(-1.0, 1.0),
            (rel_x / sum_w).clamp(-1.0, 1.0),
            (rel_y / sum_w).clamp(-1.0, 1.0),
        )
    } else {
        (0.0, 0.0, note_cos, note_sin, 1.0, 0.0)
    };

    // Stetige Drehung des Formenkompasses aus Charakter, Spannweite und Oktavlage:
    // Verschiedene Stile und Akkorde landen in ganz eigenen Formenwelten, innerhalb jedes Stücks dreht jede Note weiter.
    let style_turn = 1.55 * ch.wide + 1.45 * ch.bright + 1.35 * busy + 1.05 * spread + 0.95 * height;
    let (st, ct) = style_turn.sin_cos();
    let nx = note_cos * ct - note_sin * st;
    let ny = note_sin * ct + note_cos * st;
    let cx = chord_a * ct - chord_b * st;
    let cy = chord_b * ct + chord_a * st;
    let raw_u = 0.65 * nx + 0.35 * cx;
    let raw_v = 0.65 * ny + 0.35 * cy;
    let norm = 1.0 / (raw_u * raw_u + raw_v * raw_v + 0.04).sqrt();
    let (u, v) = (raw_u * norm, raw_v * norm);

    // Fünf Grundformen gleichmäßig rund um den Kreis, dazwischen weiche Mischformen:
    // Weide/Palme, Saturnring, Blätterblüte, Päonie mit Kern, Kreuzsterne.
    let w_willow = smoothstep(0.10, 0.92, u);
    let w_ring = smoothstep(0.10, 0.92, 0.309 * u + 0.951 * v);
    let w_petal = smoothstep(0.10, 0.92, -0.809 * u + 0.588 * v);
    let w_peony = smoothstep(0.10, 0.92, -0.809 * u - 0.588 * v);
    let w_split = smoothstep(0.10, 0.92, 0.309 * u - 0.951 * v);

    // Wenige klare Stimmen am Weiden-Pol ergeben eine markante Palme, volle Akkorde eine breite Weide.
    let palm = w_willow * (1.0 - 0.70 * poly) * (0.45 + 0.55 * purity);
    // Tiefe Töne und ruhige Musik tragen weiter, schnelle Rhythmen bleiben knackig.
    let weight = (0.42 * (1.0 - height) + 0.34 * calm + 0.24 * strength).clamp(0.0, 1.0);

    let ring = (w_ring * (0.50 + 0.50 * purity) * (0.65 + 0.35 * ch.wide)).clamp(0.0, 1.0);
    let petal = (w_petal * (0.55 + 0.45 * purity) * (1.0 - 0.45 * ring)).clamp(0.0, 1.0);
    let split = (w_split * (0.45 + 0.55 * purity) * (1.0 - 0.55 * ring)).clamp(0.0, 1.0);
    let core = (0.95 * w_peony + 0.94 * ring + 0.55 * petal * (0.35 + 0.65 * poly)).clamp(0.0, 1.0)
        * (1.0 - 0.80 * palm)
        * (1.0 - 0.75 * split);
    // Echtes Knistern nur bei breitem Rauschen (Becken, Snare); klare Töne bleiben gestochen scharf.
    let crackle = (0.95 * noise + 0.14 * busy * noise + 0.12 * w_willow * ch.rich).clamp(0.0, 1.0);

    // Blattzahl 3 bis 8: dunkle, enge Klänge wenige große Blätter, helle, weite Klänge viele feine.
    let lobes = (3.0 + 2.6 * ch.bright + 1.8 * spread + 0.7 * (0.5 + 0.5 * rel_align)).clamp(3.0, 8.0);

    // Sternzahl: Palme und Kreuzsterne wenige starke Arme (13 bis 24), Päonie und Ring dichte Kugeln (100 bis 130).
    let base_stars =
        68.0 + 50.0 * w_peony + 44.0 * ring + 14.0 * poly + 10.0 * petal - 54.0 * palm - 52.0 * split;
    let stars = base_stars.clamp(13.0, 130.0);

    // Schweiflänge: lang bei Weide und Palme, kurz beim Ring (damit er offen und hohl bleibt), mittel bei Blüte und Kreuzstern.
    let raw_tail = 0.28 + 1.15 * w_willow + 0.25 * calm * (0.3 + 0.7 * level) + 0.28 * petal + 0.18 * split
        - 0.14 * ring
        - 0.06 * w_peony
        - 0.14 * noise;
    let tail = raw_tail.clamp(0.14, 1.50);

    // Ausdehnung, Bremsung, Fall und Lebenszeit.
    let wide = (0.19 + 0.21 * weight + 0.08 * w_willow + 0.04 * petal - 0.04 * noise).clamp(0.16, 0.46);
    let drag = (4.3 - 1.85 * weight - 0.50 * w_willow + 0.55 * noise).clamp(2.1, 5.0);
    let fall = (0.15 + 0.15 * w_willow + 0.08 * palm + 0.05 * weight - 0.04 * split).clamp(0.14, 0.35);
    // Etwas knapper bei dichten Stücken, damit Blüten klar voreinander stehen statt zu verschwimmen.
    let life = (1.20 + 0.95 * weight + 0.55 * w_willow + 0.30 * calm - 0.25 * noise).clamp(1.15, 2.95);

    // Farbe aus Harmonie (visual.sound.tint) plus Versatz aus Notennamen und Intervall im Akkord:
    // Grundton, Terz und Quinte eines Akkords leuchten in harmonisch abgestuften Farben der Palette statt einfarbig.
    let center = 0.5 + 0.50 * (visual.sound.tint - 0.5);
    let note_wave = (TAU * octave + 0.65).sin();
    let note_shift = (0.45 + 0.09 * ch.rich) * (0.70 * note_wave + 0.30 * rel_twist);
    let tint = (center + note_shift).clamp(0.02, 0.98);
    // Farbverlauf innen-zu-außen: klar gerichtet, ohne dass Kern und Hülle sich im Staub zu Grau mischen.
    let span_dir = 0.62 * note_cos + 0.38 * rel_twist;
    let tint_span = (0.28 + 0.20 * core + 0.12 * spread) * span_dir.clamp(-1.0, 1.0);

    // Feste Drehlage aus Tonhöhe und Harmonie.
    let spin = TAU * (0.43 * octave + 0.18 * chord_b) + 0.7 * rel_twist;

    Bloom {
        life,
        tint,
        tint_span,
        stars,
        wide,
        drag,
        fall,
        tail,
        ring,
        petal,
        lobes,
        core,
        split,
        crackle,
        spin,
    }
}

/// Die Explosionen, die gerade am hellsten sind.
fn glows_of(shots: &[Shot; SHOTS]) -> [[f32; 4]; GLOWS] {
    let mut all = [[0.0; 4]; 2 * SHOTS];
    for (at, glow) in all.iter_mut().enumerate() {
        let (shot, side) = (&shots[at / 2], at % 2);
        let (since, power) = (shot.age - CLIMB, shot.power[side]);
        if since > 0.0 && since < shot.bloom.life {
            let way = 2.0 * side as f32 - 1.0;
            let x = way * (INNER + SPAN * shot.tone + 0.10 * shot.lean);
            // Sehr hohe Anschläge (Becken) kommen fast ständig, ihr Schein stünde sonst wie Nebel im Bild.
            let share = 1.0 - 0.55 * smoothstep(0.68, 0.88, shot.tone);
            let light = share * power * power * (since / 0.02).min(1.0) * (-2.0 * since).exp();
            *glow = [x, LAKE + 0.16 + 0.44 * power - 0.05 * since, light, shot.bloom.tint];
        }
    }
    all.sort_by(|a, b| b[2].total_cmp(&a[2]));
    std::array::from_fn(|at| all[at])
}

fn view_of(params: &[f32]) -> View {
    View::orbit(params[TURN], params[TILT], AWAY, AWAY * params[NEAR])
}

impl Firework {
    pub fn new(setup: &Setup) -> Self {
        let buffer = setup.gpu.buffer("Feuerwerk", size_of::<Scene>(), wgpu::BufferUsages::STORAGE);
        let lake_layout = setup.gpu.layout("See", &[(wgpu::ShaderStages::FRAGMENT, bind::STORAGE)]);
        let params = ParamBlock::with_dust(setup, PARAMS);
        let file = shader_file!("firework.wgsl");
        let list = wgpu::PrimitiveTopology::TriangleList;
        Self {
            dust: Dust::new(setup, &params, file, &[&buffer]),
            lake: params.pipeline(setup, file, ["vs_fullscreen", "fs_lake"], list, Some(&lake_layout)),
            lake_group: setup.gpu.bind_group("See", &lake_layout, &[buffer.as_entire_binding()]),
            params,
            buffer,
            shots: [Shot { age: OLD, bloom: Bloom { life: 1.0, ..Bloom::zeroed() }, ..Shot::zeroed() };
                SHOTS],
            keys: [None; SHOTS],
            strikes: Strikes::default(),
            next_key: 0,
            dropped: false,
        }
    }

    /// Lädt eine Batterie. Schwache Schüsse verdrängen nichts, was noch gut zu sehen ist.
    fn fire(&mut self, battery: usize, power: [f32; 2], age: f32, lean: f32, bloom: Bloom, key: Option<u32>) {
        let done = |slot: &usize| self.shots[*slot].done();
        let slot = (0..SHOTS).max_by(|a, b| done(a).total_cmp(&done(b))).unwrap_or(0);
        if done(&slot) < 0.6 && power[0].max(power[1]) < 0.5 {
            return;
        }
        self.keys[slot] = key;
        self.shots[slot] = Shot { power, tone: BATTERIES[battery], age, lean, bloom };
    }

    /// Links und rechts daneben noch ein Schuss derselben Blüte, kurz nacheinander.
    fn salvo(&mut self, battery: usize, power: [f32; 2], age: f32, bloom: Bloom) {
        for (lean, wait) in [(-1.0, 0.07), (1.0, 0.13)] {
            self.fire(battery, power.map(|power| 0.72 * power), age - wait, lean, bloom, None);
        }
    }

    fn answer(&mut self, visual: &Visual, dt: f32) {
        for hit in self.strikes.advance(visual, dt) {
            let (battery, power) = (battery_of(hit.tone.height), power_of(hit.tone, hit.strength));
            if hit.key >= self.next_key {
                self.next_key = hit.key + 1;
                let bloom = bloom_of(hit.tone.height, hit.tone.level, hit.strength, visual);
                self.fire(battery, power, hit.age, 0.0, bloom, Some(hit.key));
                // Sehr starke Schläge bekommen eine Salve, Becken nicht, die kommen zu oft.
                if hit.strength > SALVO && band_of(hit.tone.height) != HIGH {
                    self.salvo(battery, power, hit.age, bloom);
                }
            } else if let Some(slot) = self.keys.iter().position(|key| *key == Some(hit.key)) {
                // Der Schlag wird in den ersten Bildern noch lauter, dann knallt es höher.
                let shot = &mut self.shots[slot];
                if shot.age < GROWS {
                    for (old, new) in shot.power.iter_mut().zip(power) {
                        *old = old.max(new);
                    }
                }
            }
        }
        // Setzt die Musik ein, feuern alle Batterien, in deren Bereich etwas klingt, drei Salven.
        let dropping = visual.mood.drop > 0.9;
        if dropping && !self.dropped {
            for (battery, tone) in BATTERIES.into_iter().enumerate() {
                let bin = (tone * (SPECTRUM_BINS - 1) as f32) as usize;
                let level = visual.calm[0][bin].max(visual.calm[1][bin]);
                if level > 0.2 {
                    for (wave, lean) in [0.0, -0.8, 0.8].into_iter().enumerate() {
                        let strength = 1.0 - 0.12 * wave as f32;
                        let bloom = bloom_of(tone, level, strength, visual);
                        self.fire(battery, [strength; 2], -0.26 * wave as f32, lean, bloom, None);
                    }
                }
            }
        }
        self.dropped = dropping;
    }
}

impl Mode for Firework {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "feuerwerk",
            name: "Feuerwerk",
            description: "Feste Batterien am Ufer, links und rechts wie im Stereobild. Jeder Anschlag knallt sofort, und seine Blüte \
                          entsteht aus Note, Akkord und Klangfarbe: Weide, Palme, Ring, Blätter, Kreuzstern und alles dazwischen. \
                          Unten wogt ein Funkenvorhang, und gehaltene Töne schweben als Lichter über dem See.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, _gpu: &Gpu, visual: &Visual) {
        self.strikes.feed(visual);
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        for shot in &mut self.shots {
            shot.age = (shot.age + ctx.dt).min(OLD);
        }
        self.answer(ctx.visual, ctx.dt);
        let scene = Scene { shots: self.shots, glows: glows_of(&self.shots) };
        ctx.gpu.queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&scene));

        let mut pass = ctx.pass();
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_pipeline(self.lake.get());
        pass.set_bind_group(2, &self.lake_group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        let count = ((1_000.0 * ctx.params[COUNT]) as u32).min(MOST);
        self.dust.draw(ctx, &self.params, None, count, count / STAR);
    }

    fn stage(&self) -> f32 {
        0.3
    }

    fn labels(&self, layout: Layout, params: &[f32], _visual: &Visual) -> Vec<Label> {
        let view = view_of(params);
        let at = |x: f32| [x, LAKE - 0.08, 0.0];
        [("links", -0.42), ("rechts", 0.42)].map(|(text, x)| word(&view, layout, text, at(x))).into()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, params: &[f32], visual: &Visual) -> Option<String> {
        let [x, y, _] = view_of(params).on_plane(pos, layout, [0.0, 0.0, 1.0])?;
        let tone = (x.abs() - INNER).max(0.0) / SPAN;
        (y > LAKE - 0.02).then(|| tone_text(visual, tone, (x / 0.15).clamp(-1.0, 1.0)))?
    }

    fn drag(&self, params: &mut [f32], by: [f32; 2]) {
        super::turn(PARAMS, params, [TURN, TILT], by);
    }

    fn wheel(&self, params: &mut [f32], steps: f32) {
        super::zoom(PARAMS, params, NEAR, steps);
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        let [strew, show, points] = self.dust.shaders();
        super::refresh(gpu, &mut [strew, show, points, &mut self.lake])
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_core::{BASS, MID, scale};
    use gt_signals::{Stereo, Style, chord, song, synth, tone};

    use super::*;

    const RATE: u32 = 48_000;

    fn visual_after(audio: &Stereo) -> Visual {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(frame.hop as f32 / RATE as f32, 0.0);
        });
        visual
    }

    fn height_of(hz: f32) -> f32 {
        scale::hz_to_bin(hz) / (SPECTRUM_BINS - 1) as f32
    }

    /// Normierter Abstand zweier Blüten über alle Form- und Farbmerkmale.
    fn distance(a: Bloom, b: Bloom) -> f32 {
        let parts = [
            (a.stars - b.stars) / 117.0,
            (a.wide - b.wide) / 0.30,
            (a.drag - b.drag) / 2.90,
            (a.fall - b.fall) / 0.21,
            (a.tail - b.tail) / 1.36,
            a.ring - b.ring,
            a.petal - b.petal,
            (a.lobes - b.lobes) / 5.0,
            a.core - b.core,
            a.split - b.split,
            a.crackle - b.crackle,
            a.tint - b.tint,
            (a.tint_span - b.tint_span) / 1.0,
            (a.life - b.life) / 1.80,
        ];
        (parts.iter().map(|d| d * d).sum::<f32>() / parts.len() as f32).sqrt()
    }

    #[test]
    fn scene_layout_matches_shader() {
        assert_eq!(size_of::<Shot>(), 80);
        assert_eq!(size_of::<Scene>(), SHOTS * 80 + GLOWS * 16);
    }

    #[test]
    fn every_tone_has_a_battery_in_its_own_range() {
        for step in 0..=100 {
            let height = step as f32 / 100.0;
            assert_eq!(band_of(BATTERIES[battery_of(height)]), band_of(height), "{height}");
        }
        assert_eq!([0.0, 0.5, 1.0].map(|height| band_of(BATTERIES[battery_of(height)])), [BASS, MID, HIGH]);
    }

    #[test]
    fn different_sounds_make_distinct_blooms_and_neighbors_stay_similar() {
        // Derselbe Klang ergibt immer genau dieselbe Blüte.
        let a_minor = visual_after(&chord(RATE, &[220.0, 261.63, 329.63], 0.25, 2.5));
        let once = bloom_of(height_of(220.0), 0.8, 0.8, &a_minor);
        let again = bloom_of(
            height_of(220.0),
            0.8,
            0.8,
            &visual_after(&chord(RATE, &[220.0, 261.63, 329.63], 0.25, 2.5)),
        );
        assert_eq!(once, again);

        // Verschiedene Klänge: Akkorde, andere Note, Rauschschlag und gegensätzliche Stile.
        let f_major = visual_after(&chord(RATE, &[174.61, 220.0, 261.63, 349.23], 0.22, 2.5));
        let d_sharp = visual_after(&tone(RATE, 311.13, 0.3, 0.0, 2.5));
        let mut hat_audio = Stereo::silence(RATE, 1.5);
        synth::hat(&mut hat_audio, 1.44, 0.7, 0.0);
        let hat = visual_after(&hat_audio);
        let rock = visual_after(&song(Style::Rock, RATE, 5.0).audio);
        let ambient = visual_after(&song(Style::Ambient, RATE, 5.0).audio);

        let blooms = [
            ("a-Moll", once),
            ("F-Dur", bloom_of(height_of(174.61), 0.8, 0.8, &f_major)),
            ("D#4", bloom_of(height_of(311.13), 0.8, 0.8, &d_sharp)),
            ("Becken", bloom_of(height_of(6_500.0), 0.7, 0.7, &hat)),
            ("Rock", bloom_of(height_of(392.0), 0.8, 0.8, &rock)),
            ("Ambient", bloom_of(height_of(261.63), 0.8, 0.8, &ambient)),
        ];
        for i in 0..blooms.len() {
            for j in i + 1..blooms.len() {
                let d = distance(blooms[i].1, blooms[j].1);
                assert!(
                    d > 0.16,
                    "{} und {} sind zu ähnlich ({d:.3}): {:?} vs {:?}",
                    blooms[i].0,
                    blooms[j].0,
                    blooms[i].1,
                    blooms[j].1
                );
            }
        }
        // Selbst bei gleicher Note unterscheiden sich Rock und Ambient deutlich durch ihren Charakter.
        let rock_a = bloom_of(height_of(440.0), 0.8, 0.8, &rock);
        let ambient_a = bloom_of(height_of(440.0), 0.8, 0.8, &ambient);
        assert!(
            distance(rock_a, ambient_a) > 0.18,
            "Rock vs Ambient bei A4: {:.3}",
            distance(rock_a, ambient_a)
        );

        // Benachbarte Töne ergeben ähnliche Blüten, weit entfernte deutlich andere.
        let neighbor_quarter = bloom_of(height_of(226.45), 0.8, 0.8, &a_minor);
        let neighbor_half = bloom_of(height_of(233.08), 0.8, 0.8, &a_minor);
        let far_tritone = bloom_of(height_of(311.13), 0.8, 0.8, &a_minor);
        assert!(
            distance(once, neighbor_quarter) < distance(once, neighbor_half)
                && distance(once, neighbor_half) < distance(once, far_tritone),
            "Viertelton {:.3}, Halbton {:.3}, Tritonus {:.3}",
            distance(once, neighbor_quarter),
            distance(once, neighbor_half),
            distance(once, far_tritone),
        );
        // Stetigkeit über alle Tonhöhen: kein feiner Schritt (~11 Cent) darf springen.
        let mut prev = bloom_of(0.0, 0.8, 0.8, &rock);
        for step in 1..=1_000 {
            let next = bloom_of(step as f32 / 1_000.0, 0.8, 0.8, &rock);
            let jump = distance(prev, next);
            assert!(jump < 0.04, "Sprung bei Schritt {step}: {jump:.3}");
            prev = next;
        }
    }
}
