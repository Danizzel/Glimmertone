//! Testbild: prüft Spektrum, Regler, Palette, Beschriftung und die HDR-Ausgabe.

use gt_core::{SPECTRUM_BINS, scale};

use super::ParamBlock;
use crate::{
    Label, Layout, Mode, ModeInfo, Param, Visual, mode::RenderCtx, renderer::Setup, shader::Pipeline,
    shader::shader_file,
};

const PARAMS: &[Param] = &[
    Param { key: "height", name: "Höhe", min: 0.1, max: 1.0, default: 0.8, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.2, max: 6.0, default: 1.0, unit: "" },
];

/// Oberkante der Farbfelder, wie im Shader.
const BARS_TOP: f32 = 0.86;

pub struct TestCard {
    params: ParamBlock,
    pipeline: Pipeline,
}

impl TestCard {
    pub fn new(setup: &Setup) -> Self {
        let params = ParamBlock::new(setup, PARAMS);
        let entry = ["vs_fullscreen", "fs_main"];
        let topology = wgpu::PrimitiveTopology::TriangleList;
        let pipeline = params.pipeline(setup, shader_file!("test_card.wgsl"), entry, topology, None);
        Self { params, pipeline }
    }
}

impl Mode for TestCard {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "testbild",
            name: "Testbild",
            description: "Spektrum links und rechts als Balken, unten Helligkeitsstufen von 0,25 bis 8.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let mut pass = ctx.pass();
        pass.set_pipeline(self.pipeline.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn labels(&self, layout: Layout, _params: &[f32], _visual: &Visual) -> Vec<Label> {
        [50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0]
            .into_iter()
            .map(|hz| Label {
                pos: [
                    (scale::hz_to_bin(hz) + 0.5) / SPECTRUM_BINS as f32 * layout.size[0],
                    BARS_TOP * layout.size[1] - 8.0 * layout.scale,
                ],
                text: super::short_hz(hz),
                align: egui::Align2::CENTER_BOTTOM,
                size: 1.0,
            })
            .collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let bin = (pos[0] / layout.size[0] * SPECTRUM_BINS as f32) as usize;
        let code = visual.frame().spectrum[0].get(bin)?;
        Some(format!("{:.0} Hz · {:.0} dB", scale::bin_to_hz(bin as f32), scale::u8_to_db(*code)))
    }

    fn refresh_shaders(&mut self, gpu: &crate::Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.pipeline])
    }
}
