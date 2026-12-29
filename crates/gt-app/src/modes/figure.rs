//! Szene: Klangfiguren. Chladnis Sandfiguren, aber als Körper: Staub sammelt sich auf Hüllen, die ineinanderliegen wie die Blätter
//! einer Blüte. Alle Töne zusammen verbiegen sie, jeder mit seiner eigenen Welle, darum hat jeder Klang seine eigene Figur. Ihr Bauplan
//! folgt langsam dem Charakter der Musik, so sieht jedes Stück etwas anders aus.

use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};

use super::{
    ParamBlock,
    dust::Dust,
    view::{View, loudest_text, openness, word},
};
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Compute, shader_file},
    sound::Character,
};

const MOST: usize = 400_000;
/// Zwei `vec4f` je Punkt, wie im Shader.
const BYTES: usize = 32;
/// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie im Shader.
const STAR: u32 = 24;
/// Abstand der Kamera, wie im Shader.
const AWAY: f32 = 4.2;

const PARAMS: &[Param] = &[
    Param { key: "count", name: "Punkte", min: 20.0, max: 400.0, default: 300.0, unit: "Tsd." },
    Param { key: "detail", name: "Feinheit", min: 0.4, max: 2.0, default: 1.0, unit: "" },
    Param { key: "jump", name: "Sprung", min: 0.0, max: 3.0, default: 1.0, unit: "" },
    Param { key: "voice", name: "Stimme", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "tilt", name: "Neigung", min: -80.0, max: 80.0, default: 34.0, unit: "°" },
    Param { key: "turn", name: "Drehung", min: -180.0, max: 180.0, default: 0.0, unit: "°" },
    Param { key: "near", name: "Nähe", min: 0.5, max: 2.5, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const COUNT: usize = 0;
const TILT: usize = 4;
const TURN: usize = 5;
const NEAR: usize = 6;

fn view_of(params: &[f32]) -> View {
    View::orbit(params[TURN], params[TILT], AWAY, 0.42 * AWAY * params[NEAR])
}

/// So hoch ist die Figur gerade, wie im Shader.
fn stretch(visual: &Visual) -> f32 {
    0.80 + 0.20 * openness(visual)
}

/// Wie im Shader.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Body {
    petals: f32,
    depth: f32,
    twist: f32,
    shells: f32,
    turn: f32,
    unused: [f32; 3],
}

/// Dunkle Musik hat wenige große Blätter, helle viele kleine. Breite Musik öffnet sie, dichter Rhythmus verdreht sie, viele Töne
/// zugleich legen die Hüllen enger.
fn body_of(character: &Character, flow: f32) -> Body {
    let busy = character.busy.min(1.0);
    Body {
        petals: 3.0 + 5.0 * character.bright,
        depth: 0.30 + 0.70 * character.wide,
        twist: 1.7 * busy,
        shells: 0.75 + 0.25 * busy + 0.30 * character.rich,
        turn: 0.05 * flow % TAU,
        unused: [0.0; 3],
    }
}

pub struct Figure {
    params: ParamBlock,
    step: Compute,
    step_group: wgpu::BindGroup,
    dust: Dust,
    body: wgpu::Buffer,
}

impl Figure {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let storage = wgpu::BufferUsages::STORAGE;
        let points = gpu.buffer("Klangfiguren", MOST * BYTES, storage);
        let body = gpu.buffer("Bauplan", size_of::<Body>(), storage);
        let compute = wgpu::ShaderStages::COMPUTE;
        let step_layout =
            gpu.layout("Klangfiguren", &[(compute, bind::STORAGE_MUT), (compute, bind::STORAGE)]);
        let resources = [&points, &body].map(wgpu::Buffer::as_entire_binding);
        let step_group = gpu.bind_group("Klangfiguren", &step_layout, &resources);
        let params = ParamBlock::with_dust(setup, PARAMS);
        let file = shader_file!("figure.wgsl");
        Self {
            step: params.compute(setup, file, "cs_step", &step_layout),
            step_group,
            dust: Dust::new(setup, &params, file, &[&body, &points]),
            body,
            params,
        }
    }
}

impl Mode for Figure {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "figuren",
            name: "Klangfiguren",
            description: "Ein Körper aus Hüllen wie eine Blüte. Jeder Ton verbiegt ihn mit seiner eigenen Welle, zusammen ergeben sie \
                          eine Figur, die nur dieser Klang hat, links und rechts wie im Stereobild. Zahl, Tiefe und Drehung der \
                          Blätter folgen langsam dem Charakter der Musik.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let body = body_of(&ctx.visual.sound.character, ctx.visual.mood.flow);
        ctx.gpu.queue.write_buffer(&self.body, 0, bytemuck::bytes_of(&body));
        let count = ((1_000.0 * ctx.params[COUNT]) as u32).min(MOST as u32);
        self.dust.draw(ctx, &self.params, Some((&self.step, &self.step_group)), count, count / STAR);
    }

    fn floats(&self) -> bool {
        true
    }

    fn stage(&self) -> f32 {
        0.3
    }

    fn labels(&self, layout: Layout, params: &[f32], visual: &Visual) -> Vec<Label> {
        let (view, tall) = (view_of(params), stretch(visual));
        let at = |x: f32, y: f32| [view.right[0] * x, y * tall, view.right[2] * x];
        [("links", -0.6), ("rechts", 0.6)].map(|(text, x)| word(&view, layout, text, at(x, -0.98))).into()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, params: &[f32], visual: &Visual) -> Option<String> {
        let view = view_of(params);
        // Senkrechte Ebene durch die Mitte, dem Betrachter zugewandt.
        let level = view.front[0].hypot(view.front[2]).max(1e-3);
        let [x, y, z] = view.on_plane(pos, layout, [view.front[0] / level, 0.0, view.front[2] / level])?;
        let aside = x.hypot(z);
        (aside < 1.2 && y.abs() < stretch(visual)).then(|| loudest_text(visual, x / aside.max(0.4)))?
    }

    fn drag(&self, params: &mut [f32], by: [f32; 2]) {
        super::turn(PARAMS, params, [TURN, TILT], by);
    }

    fn wheel(&self, params: &mut [f32], steps: f32) {
        super::zoom(PARAMS, params, NEAR, steps);
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        let [strew, show, points] = self.dust.shaders();
        super::refresh(gpu, &mut [&mut self.step, strew, show, points])
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, produced, tone};

    use super::*;

    /// Der Bauplan nach `audio`.
    fn built(audio: &Stereo) -> Body {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(frame.hop as f32 / 48_000.0, 0.0);
        });
        body_of(&visual.sound.character, visual.mood.flow)
    }

    #[test]
    fn different_music_builds_a_different_body() {
        // Ein tiefer Ton genau in der Mitte gegen eine breite, helle Mischung mit Schlagzeug.
        let (dark, dense) = (built(&tone(48_000, 98.0, 0.3, 0.0, 6.0)), built(&produced(48_000, 6.0)));
        assert!(dense.petals > dark.petals + 1.0, "Blätter: {} und {}", dark.petals, dense.petals);
        assert!(dense.depth > dark.depth + 0.1, "Tiefe: {} und {}", dark.depth, dense.depth);
        assert!(dense.twist > dark.twist + 0.3, "Drehung: {} und {}", dark.twist, dense.twist);
    }
}
