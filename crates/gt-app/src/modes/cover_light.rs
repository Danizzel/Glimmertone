//! Szene: Cover aus Licht. Das Albumcover ist ein Tuch aus über einer Million Staubkörnern, ohne Cover ist es eine Schallplatte.

use super::{ParamBlock, dust::Dust};
use crate::{
    Gpu, Mode, ModeInfo, Param,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Compute, shader_file},
};

const MOST: usize = 400;
/// Zwei `vec4f` je Punkt, wie im Shader.
const BYTES: usize = 32;
/// So viele Punkte treiben lose um das Bild, mal dem Regler „Staub", wie im Shader.
const LOOSE: f32 = 4000.0;
/// Nur jeder so vielte Punkt glitzert, wie im Shader.
const STAR: u32 = 24;

const PARAMS: &[Param] = &[
    Param { key: "side", name: "Punkte je Seite", min: 100.0, max: 400.0, default: 260.0, unit: "" },
    Param { key: "depth", name: "Tiefe", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "wave", name: "Basswelle", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "dust", name: "Staub", min: 0.0, max: 2.0, default: 1.0, unit: "" },
    Param { key: "turn", name: "Drehung", min: -80.0, max: 80.0, default: 0.0, unit: "°" },
    Param { key: "tilt", name: "Neigung", min: -80.0, max: 80.0, default: 14.0, unit: "°" },
    Param { key: "near", name: "Nähe", min: 0.5, max: 2.5, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const SIDE: usize = 0;
const DUST: usize = 3;
const TURN: usize = 4;
const TILT: usize = 5;
const NEAR: usize = 6;

pub struct CoverLight {
    params: ParamBlock,
    step: Compute,
    step_group: wgpu::BindGroup,
    dust: Dust,
}

impl CoverLight {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        // Neue Puffer sind leer, die Rechnung setzt dann jeden Punkt an seinen Platz.
        let most = MOST * MOST + (LOOSE * PARAMS[DUST].max) as usize;
        let buffer = gpu.buffer("Cover aus Licht", most * BYTES, wgpu::BufferUsages::STORAGE);
        let step_layout = gpu.layout("Cover aus Licht", &[(wgpu::ShaderStages::COMPUTE, bind::STORAGE_MUT)]);
        let step_group = gpu.bind_group("Cover aus Licht", &step_layout, &[buffer.as_entire_binding()]);
        let params = ParamBlock::with_dust(setup, PARAMS);
        let file = shader_file!("cover.wgsl");
        Self {
            step: params.compute(setup, file, "cs_step", &step_layout),
            step_group,
            dust: Dust::colored(setup, &params, file, &[&buffer]),
            params,
        }
    }
}

impl Mode for CoverLight {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "cover",
            name: "Cover aus Licht",
            description: "Das Albumcover als Tuch aus Lichtstaub. Tiefe Töne heben die Mitte an, hohe den Rand. \
                          Jeder Bassschlag läuft als Welle nach außen. Beim nächsten Stück setzt es sich neu zusammen.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn floats(&self) -> bool {
        true
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let sheet = (ctx.params[SIDE].round() as u32).pow(2);
        let loose = (LOOSE * ctx.params[DUST]).round() as u32;
        let step = Some((&self.step, &self.step_group));
        self.dust.draw(ctx, &self.params, step, sheet + loose, loose / 3 + sheet / STAR);
    }

    fn stage(&self) -> f32 {
        0.5
    }

    fn drag(&self, params: &mut [f32], by: [f32; 2]) {
        for (index, by) in [(TURN, by[0]), (TILT, by[1])] {
            params[index] = (params[index] + 120.0 * by).clamp(PARAMS[index].min, PARAMS[index].max);
        }
    }

    fn wheel(&self, params: &mut [f32], steps: f32) {
        super::zoom(PARAMS, params, NEAR, steps);
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        let [strew, show, points] = self.dust.shaders();
        super::refresh(gpu, &mut [&mut self.step, strew, show, points])
    }
}
