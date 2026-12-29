//! Modus 1: Spektrum-Ring um einen Kern. Bass bewegt den Kern und löst bei jedem Anschlag eine Welle aus, Höhen
//! streuen Funken.

use bytemuck::{Pod, Zeroable};
use gt_core::{BASS, SPECTRUM_BINS, scale};

use super::{ParamBlock, Random};
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Pipeline, shader_file},
    visual::RISING_SECONDS,
};

const MAX_WAVES: usize = 8;
const MAX_SPARKS: usize = 4_096;
/// Ab dieser Stufe (etwa 4 kHz) streut der Ring Funken.
const SPARK_FIRST_BIN: usize = 258;

const PARAMS: &[Param] = &[
    Param { key: "radius", name: "Größe", min: 0.12, max: 0.36, default: 0.24, unit: "" },
    Param { key: "reach", name: "Ausschlag", min: 0.05, max: 0.35, default: 0.19, unit: "" },
    Param { key: "lines", name: "Linien je Seite", min: 56.0, max: 336.0, default: 168.0, unit: "" },
    Param { key: "core", name: "Kern", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "waves", name: "Wellen", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "sparks", name: "Funken", min: 0.0, max: 3.0, default: 1.0, unit: "" },
];
const RADIUS: usize = 0;
const REACH: usize = 1;
const SPARKS: usize = 5;

/// Welle: Alter in Sekunden, Stärke.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Waves {
    waves: [[f32; 4]; MAX_WAVES],
}

/// Wie `Spark` im Shader. Längen in Bildhöhen, Mitte des Rings ist 0.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SparkData {
    position: [f32; 2],
    size: f32,
    light: f32,
}

struct Spark {
    position: [f32; 2],
    velocity: [f32; 2],
    age: f32,
    life: f32,
    strength: f32,
}

pub struct Ring {
    params: ParamBlock,
    body: Pipeline,
    spark_pipeline: Pipeline,
    group: wgpu::BindGroup,
    wave_buffer: wgpu::Buffer,
    spark_buffer: wgpu::Buffer,
    shocks: Shocks,
    sparks: Vec<Spark>,
    random: Random,
    /// Bruchteile von Funken, die noch entstehen müssen.
    pending: f32,
}

/// Wellen, die nach außen laufen. Jeder Bassschlag löst eine aus, je lauter, desto heller.
#[derive(Default)]
struct Shocks {
    /// Alter in Sekunden und Stärke, die jüngste zuletzt.
    waves: Vec<[f32; 2]>,
    /// Bassschlag seit dem letzten Bild.
    struck: bool,
}

impl Shocks {
    fn advance(&mut self, visual: &Visual, dt: f32) {
        self.waves.iter_mut().for_each(|wave| wave[0] += dt);
        self.waves.retain(|wave| wave[0] < 2.2);
        if std::mem::take(&mut self.struck) {
            if self.waves.len() == MAX_WAVES {
                self.waves.remove(0);
            }
            self.waves.push([0.0, 0.0]);
        }
        // Wie laut der Schlag ist, steht erst nach ein paar Bildern ganz fest.
        if let Some([age, strength]) = self.waves.last_mut()
            && *age < RISING_SECONDS
        {
            // Hoch drei, sonst sähe ein halb so lauter Schlag fast gleich aus.
            let force = visual.newest_strike()[BASS].powi(3);
            *strength = strength.max((0.15 + 0.85 * force) * visual.presence);
        }
    }
}

impl Ring {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let wave_buffer = gpu.uniform_buffer("Wellen", size_of::<Waves>());
        let spark_buffer =
            gpu.buffer("Funken", MAX_SPARKS * size_of::<SparkData>(), wgpu::BufferUsages::STORAGE);
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = gpu.layout("Ring", &[(both, bind::UNIFORM), (both, bind::STORAGE)]);
        let group = gpu.bind_group(
            "Ring",
            &layout,
            &[wave_buffer.as_entire_binding(), spark_buffer.as_entire_binding()],
        );
        let params = ParamBlock::new(setup, PARAMS);
        let pipeline = |entry| {
            let topology = wgpu::PrimitiveTopology::TriangleList;
            params.pipeline(setup, shader_file!("ring.wgsl"), entry, topology, Some(&layout))
        };
        let body = pipeline(["vs_fullscreen", "fs_ring"]);
        let spark_pipeline = pipeline(["vs_spark", "fs_spark"]);
        Self {
            params,
            body,
            spark_pipeline,
            group,
            wave_buffer,
            spark_buffer,
            shocks: Shocks::default(),
            sparks: Vec::with_capacity(MAX_SPARKS),
            random: Random::default(),
            pending: 0.0,
        }
    }

    fn update_sparks(&mut self, visual: &Visual, params: &[f32], dt: f32) {
        let drag = (-1.4 * dt).exp();
        for spark in &mut self.sparks {
            spark.age += dt;
            for axis in 0..2 {
                spark.velocity[axis] *= drag;
                spark.position[axis] += spark.velocity[axis] * dt;
            }
        }
        self.sparks.retain(|spark| spark.age < spark.life);

        // Ein Anschlag in den Höhen streut viele, gehaltene Höhen nur wenige Funken.
        let rate =
            (30.0 * visual.bands[2] + 900.0 * visual.hits[2].powi(2)) * params[SPARKS] * visual.presence;
        // Setzt die Musik ein, sprüht der ganze Ring.
        let rate =
            rate * (0.5 + 0.7 * visual.mood.energy) + 5_000.0 * visual.mood.drop.powi(3) * params[SPARKS];
        self.pending += rate * dt;
        while self.pending >= 1.0 {
            self.pending -= 1.0;
            let channel = usize::from(self.random.chance() < 0.5);
            let bin =
                SPARK_FIRST_BIN + (self.random.chance() * (SPECTRUM_BINS - SPARK_FIRST_BIN) as f32) as usize;
            let level = visual.spectrum[channel][bin];
            // Laute Stufen streuen häufiger, dadurch zeigen die Funken, wo die Höhen sitzen.
            if self.sparks.len() == MAX_SPARKS || self.random.chance() > level * level {
                continue;
            }
            let [x, y] = direction(channel, (bin as f32 + self.random.chance()) / SPECTRUM_BINS as f32);
            let start = params[RADIUS] + reach(params, visual) * level;
            let speed = 0.05 + 0.30 * self.random.chance() * level;
            let drift = 0.06 * (self.random.chance() - 0.5);
            let life = 0.5 + 1.1 * self.random.chance();
            let strength = 0.35 + 0.65 * level * self.random.chance();
            self.sparks.push(Spark {
                position: [x * start, y * start],
                velocity: [x * speed - y * drift, y * speed + x * drift],
                age: 0.0,
                life,
                strength,
            });
        }
    }
}

/// Bei ruhigen Stellen bleibt der Ring klein, bei vollen greift er weit aus. Wie `reach` im Shader.
fn reach(params: &[f32], visual: &Visual) -> f32 {
    params[REACH] * (0.65 + 0.45 * visual.mood.energy + 0.35 * visual.mood.drop)
}

/// Richtung einer Frequenz im Ring: `at` 0 (tief) ist unten, 1 (hoch) oben, Kanal 0 links.
fn direction(channel: usize, at: f32) -> [f32; 2] {
    let (sin, cos) = (at * std::f32::consts::PI).sin_cos();
    [if channel == 0 { -sin } else { sin }, cos]
}

impl Mode for Ring {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "ring",
            name: "Spektrum-Ring",
            description: "Spektrum um einen Kern: Bass unten, Höhen oben, linker Kanal links. Bass bewegt den Kern, \
                          jeder Bassschlag löst eine Welle aus, Höhen streuen Funken.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, _gpu: &Gpu, visual: &Visual) {
        self.shocks.struck |= visual.frame().onset[BASS] > 0.0;
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.shocks.advance(ctx.visual, ctx.dt);
        self.update_sparks(ctx.visual, ctx.params, ctx.dt);
        self.params.write(ctx.gpu, ctx.params);
        let mut waves = Waves::zeroed();
        for (slot, [age, strength]) in waves.waves.iter_mut().zip(&self.shocks.waves) {
            *slot = [*age, *strength, 0.0, 0.0];
        }
        ctx.gpu.queue.write_buffer(&self.wave_buffer, 0, bytemuck::bytes_of(&waves));
        let sparks: Vec<SparkData> = self
            .sparks
            .iter()
            .map(|spark| {
                let left = 1.0 - spark.age / spark.life;
                SparkData {
                    position: spark.position,
                    size: 0.0011 + 0.0011 * spark.strength,
                    light: spark.strength * left * left,
                }
            })
            .collect();
        if !sparks.is_empty() {
            ctx.gpu.queue.write_buffer(&self.spark_buffer, 0, bytemuck::cast_slice(&sparks));
        }

        let mut pass = ctx.pass();
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.set_pipeline(self.body.get());
        pass.draw(0..3, 0..1);
        pass.set_pipeline(self.spark_pipeline.get());
        pass.draw(0..6, 0..sparks.len() as u32);
    }

    fn stage(&self) -> f32 {
        1.0
    }

    fn labels(&self, layout: Layout, params: &[f32], _visual: &Visual) -> Vec<Label> {
        let at = |x: f32, y: f32| {
            [0.5 * layout.size[0] + x * layout.size[1], 0.5 * layout.size[1] + y * layout.size[1]]
        };
        let radius = params[RADIUS] + params[REACH] + 0.035;
        let hz = [100.0, 1_000.0, 5_000.0].into_iter().flat_map(|hz| {
            [0, 1].map(|channel| {
                let [x, y] = direction(channel, (scale::hz_to_bin(hz) + 0.5) / SPECTRUM_BINS as f32);
                Label {
                    pos: at(x * radius, y * radius),
                    text: super::short_hz(hz),
                    align: egui::Align2::CENTER_CENTER,
                    size: 0.9,
                }
            })
        });
        let sides = [("L", -1.0), ("R", 1.0)].map(|(text, side)| Label {
            pos: at(side * (radius + 0.09), 0.0),
            text: text.into(),
            align: egui::Align2::CENTER_CENTER,
            size: 1.4,
        });
        hz.chain(sides).collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let (x, y) = (pos[0] - 0.5 * layout.size[0], pos[1] - 0.5 * layout.size[1]);
        let bin = x.abs().atan2(y) / std::f32::consts::PI * SPECTRUM_BINS as f32;
        let index = (bin as usize).min(SPECTRUM_BINS - 1);
        let (channel, side) = if x < 0.0 { (0, "links") } else { (1, "rechts") };
        let hz = scale::bin_to_hz(bin - 0.5);
        let db = scale::u8_to_db(visual.frame().spectrum[channel][index]);
        Some(format!("{hz:.0} Hz · {} · {db:.0} dB {side}", super::note_name(hz)))
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.body, &mut self.spark_pipeline])
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, synth};

    use super::*;

    const RATE: u32 = 48_000;

    /// Zeitpunkt und Stärke aller Wellen, die `audio` bei 100 Bildern pro Sekunde auslöst.
    fn waves(audio: &Stereo) -> Vec<(f64, f32)> {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let (mut visual, mut shocks) = (Visual::default(), Shocks::default());
        let mut seen: Vec<(f64, f32)> = Vec::new();
        for (i, picture) in samples.chunks(RATE as usize / 100).enumerate() {
            analyzer.push(picture, 0, |frame| {
                visual.feed(frame);
                shocks.struck |= frame.onset[BASS] > 0.0;
            });
            visual.advance(0.01, 0.0);
            shocks.advance(&visual, 0.01);
            match shocks.waves.last() {
                Some([age, strength]) if *age == 0.0 => seen.push((i as f64 / 100.0, *strength)),
                Some([_, strength]) => seen.last_mut().unwrap().1 = *strength,
                None => {}
            }
        }
        seen
    }

    #[test]
    fn every_bass_strike_sends_a_wave_as_bright_as_it_is_loud() {
        let mut audio = Stereo::silence(RATE, 8.0);
        for i in 0..14 {
            let at = 0.5 + 0.5 * f64::from(i);
            synth::kick(&mut audio, at, if i % 2 == 0 { 0.8 } else { 0.3 });
            synth::hat(&mut audio, at + 0.25, 0.4, 0.0);
        }
        let waves = waves(&audio);
        assert_eq!(waves.len(), 14, "{waves:?}");
        for (i, (at, strength)) in waves.iter().enumerate() {
            let late = at - (0.5 + 0.5 * i as f64);
            assert!((0.0..0.05).contains(&late), "Welle {i} kommt {late:.3} s nach dem Schlag");
            // Die ersten Schläge braucht die Pegelanpassung.
            let right = if i % 2 == 0 { 0.9..=1.0 } else { 0.3..=0.8 };
            assert!(i < 4 || right.contains(strength), "Welle {i}: {strength}");
        }
    }

    #[test]
    fn hats_alone_send_no_wave() {
        let mut audio = Stereo::silence(RATE, 4.0);
        (0..12).for_each(|i| synth::hat(&mut audio, 0.5 + 0.25 * f64::from(i), 0.5, 0.0));
        assert_eq!(waves(&audio), []);
    }
}
