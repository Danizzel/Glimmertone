//! Szene: Partikelstrom. Über eine Million Staubkörner bilden eine kreisende, strömende Scheibe, durch die jeder Ton seine
//! Welle schickt.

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
};

const MOST: usize = 400_000;
/// Zwei `vec4f` je Punkt, wie im Shader.
const BYTES: usize = 32;
/// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie im Shader.
const STAR: u32 = 22;
const PARAMS: &[Param] = &[
    Param { key: "count", name: "Punkte", min: 20.0, max: 400.0, default: 220.0, unit: "Tsd." },
    Param { key: "swirl", name: "Wirbel", min: 0.0, max: 2.0, default: 0.5, unit: "" },
    Param { key: "wave", name: "Anschlagwelle", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "lift", name: "Höhe", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "voice", name: "Stimme", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "tilt", name: "Neigung", min: 5.0, max: 88.0, default: 30.0, unit: "°" },
    Param { key: "turn", name: "Drehung", min: -180.0, max: 180.0, default: 0.0, unit: "°" },
    Param { key: "near", name: "Nähe", min: 0.5, max: 2.5, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const COUNT: usize = 0;
const TILT: usize = 5;
const TURN: usize = 6;
const NEAR: usize = 7;

/// Abstand der Kamera und Bildhöhen je Einheit im Abstand 1, wie im Shader.
const AWAY: f32 = 1.6;
const ZOOM: f32 = 1.75;
/// Grundhalbmesser der Scheibe und ihre Breite in x, wie im Shader.
const RADIUS: f32 = 0.58;
const WIDE: f32 = 1.18;
/// So groß ist die Scheibe in ganz ruhigen Teilen, wie im Shader.
const CALM: f32 = 0.62;

fn view_of(params: &[f32]) -> View {
    View::orbit(params[TURN], params[TILT], AWAY, ZOOM * params[NEAR])
}

/// So groß ist die Scheibe gerade, ohne den kurzen Stoß eines Anschlags.
fn size_of_disc(visual: &Visual) -> f32 {
    CALM + (1.0 - CALM) * openness(visual)
}

pub struct Stream {
    params: ParamBlock,
    step: Compute,
    step_group: wgpu::BindGroup,
    dust: Dust,
}

impl Stream {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        // Neue Puffer sind leer, die Rechnung setzt dann jeden Punkt an seinen Anfang.
        let buffer = gpu.buffer("Partikel", MOST * BYTES, wgpu::BufferUsages::STORAGE);
        let step_layout = gpu.layout("Partikel", &[(wgpu::ShaderStages::COMPUTE, bind::STORAGE_MUT)]);
        let step_group = gpu.bind_group("Partikel", &step_layout, &[buffer.as_entire_binding()]);
        let params = ParamBlock::with_dust(setup, PARAMS);
        let file = shader_file!("stream.wgsl");
        Self {
            step: params.compute(setup, shader_file!("stream_step.wgsl"), "cs_step", &step_layout),
            step_group,
            dust: Dust::new(setup, &params, file, &[&buffer]),
            params,
        }
    }
}

impl Mode for Stream {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "partikel",
            name: "Partikelstrom",
            description: "Eine kreisende Scheibe aus Lichtstaub, durch die jeder Ton seine Welle schickt: Tiefe Töne wölben sie \
                          weit, hohe kräuseln sie fein. Jeder Klang formt eigene Falten, links und rechts wie im Stereobild. \
                          Anschläge laufen als Wellen nach außen.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let count = ((1_000.0 * ctx.params[COUNT]) as u32).min(MOST as u32);
        self.dust.draw(ctx, &self.params, Some((&self.step, &self.step_group)), count, count / STAR);
    }

    fn floats(&self) -> bool {
        true
    }

    fn stage(&self) -> f32 {
        0.4
    }

    fn labels(&self, layout: Layout, params: &[f32], visual: &Visual) -> Vec<Label> {
        let (view, size) = (view_of(params), size_of_disc(visual));
        // Links und rechts neben der Scheibe, dem Betrachter zugewandt.
        let at = |way: f32| [view.right[0] * way * size * 0.75, 0.0, view.right[2] * way * size * 0.75];
        [("links", -1.0), ("rechts", 1.0)].map(|(text, way)| word(&view, layout, text, at(way))).into()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, params: &[f32], visual: &Visual) -> Option<String> {
        let [x, _, z] = view_of(params).on_plane(pos, layout, [0.0, 1.0, 0.0])?;
        let radius = RADIUS * size_of_disc(visual);
        let reach = (x / (radius * WIDE)).hypot(z / radius);
        (reach <= 1.05).then(|| loudest_text(visual, (x / (radius * WIDE)).clamp(-1.0, 1.0)))?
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
