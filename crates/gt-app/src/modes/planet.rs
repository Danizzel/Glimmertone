//! Szene: Klangkugel. Ein Planet aus Lichtstaub, dessen Oberfläche mit allen Tönen zugleich schwingt. Durch den Ring laufen die Anschläge.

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
    shader::{Compute, Pipeline, shader_file},
};

const MOST: usize = 400_000;
/// Zwei `vec4f` je Punkt, wie im Shader.
const BYTES: usize = 32;
/// Nur jeder so vielte Punkt ist auch ein großer Lichtpunkt, wie im Shader.
const STAR: u32 = 24;
/// Sterne im Hintergrund.
const STARS: u32 = 900;

const PARAMS: &[Param] = &[
    Param { key: "count", name: "Punkte", min: 20.0, max: 400.0, default: 260.0, unit: "Tsd." },
    Param { key: "lift", name: "Gebirge", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "jets", name: "Fontänen", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "spin", name: "Drehtempo", min: 0.0, max: 4.0, default: 1.0, unit: "" },
    Param { key: "voice", name: "Stimme", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "tilt", name: "Neigung", min: -80.0, max: 80.0, default: 12.0, unit: "°" },
    Param { key: "turn", name: "Drehung", min: -180.0, max: 180.0, default: 0.0, unit: "°" },
    Param { key: "near", name: "Nähe", min: 0.5, max: 2.5, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const COUNT: usize = 0;
const TILT: usize = 5;
const TURN: usize = 6;
const NEAR: usize = 7;

/// Abstand der Kamera, wie im Shader.
const AWAY: f32 = 1.7;
/// Halbmesser der Kugel in vollen Teilen und ihr Anteil daran in ganz ruhigen, wie im Shader.
const RADIUS: f32 = 0.225;
const CALM: f32 = 0.70;

fn view_of(params: &[f32]) -> View {
    View::orbit(params[TURN], params[TILT], AWAY, AWAY * params[NEAR])
}

pub struct Planet {
    params: ParamBlock,
    step: Compute,
    step_group: wgpu::BindGroup,
    dust: Dust,
    air: Pipeline,
}

impl Planet {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let buffer = gpu.buffer("Klangkugel", MOST * BYTES, wgpu::BufferUsages::STORAGE);
        let step_layout = gpu.layout("Klangkugel", &[(wgpu::ShaderStages::COMPUTE, bind::STORAGE_MUT)]);
        let step_group = gpu.bind_group("Klangkugel", &step_layout, &[buffer.as_entire_binding()]);
        let params = ParamBlock::with_dust(setup, PARAMS);
        let file = shader_file!("planet.wgsl");
        let list = wgpu::PrimitiveTopology::TriangleList;
        Self {
            step: params.compute(setup, file, "cs_step", &step_layout),
            step_group,
            dust: Dust::new(setup, &params, file, &[&buffer]),
            air: params.pipeline(setup, file, ["vs_fullscreen", "fs_air"], list, None),
            params,
        }
    }
}

impl Mode for Planet {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "kugel",
            name: "Klangkugel",
            description: "Ein Planet aus Licht, der mit der Musik schwingt: Tiefe Töne wölben ihn weit, hohe kräuseln ihn fein. Jeder \
                          Klang gibt eine eigene Landschaft, links und rechts wie im Stereobild. Anschläge laufen als Wellen durch den Ring.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let count = ((1_000.0 * ctx.params[COUNT]) as u32).min(MOST as u32);
        let step = Some((&self.step, &self.step_group));
        self.dust.draw(ctx, &self.params, step, count, count / STAR + STARS);
        let mut pass = ctx.pass();
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_pipeline(self.air.get());
        pass.draw(0..3, 0..1);
    }

    fn floats(&self) -> bool {
        true
    }

    fn stage(&self) -> f32 {
        0.3
    }

    fn labels(&self, layout: Layout, params: &[f32], visual: &Visual) -> Vec<Label> {
        let view = view_of(params);
        let size = CALM + (1.0 - CALM) * openness(visual);
        // Unter der Kugel, dem Betrachter zugewandt.
        let at = |x: f32, y: f32| [view.right[0] * x * size, y * size, view.right[2] * x * size];
        [("links", -0.30), ("rechts", 0.30)].map(|(text, x)| word(&view, layout, text, at(x, -0.42))).into()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, params: &[f32], visual: &Visual) -> Option<String> {
        let size = RADIUS * (CALM + (1.0 - CALM) * openness(visual));
        let [x, ..] = view_of(params).on_ball(pos, layout, size)?;
        loudest_text(visual, x)
    }

    fn drag(&self, params: &mut [f32], by: [f32; 2]) {
        super::turn(PARAMS, params, [TURN, TILT], by);
    }

    fn wheel(&self, params: &mut [f32], steps: f32) {
        super::zoom(PARAMS, params, NEAR, steps);
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        let [strew, show, points] = self.dust.shaders();
        super::refresh(gpu, &mut [&mut self.step, strew, show, points, &mut self.air])
    }
}
