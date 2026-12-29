//! Modus A: Spektrogramm. Jeder Ton über die Zeit, rechts ist jetzt.

use gt_core::{SPECTRUM_BINS, scale};

use super::ParamBlock;
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Pipeline, shader_file},
};

/// Spalten im Speicher. Reicht für 20 s bei 94 Schritten pro Sekunde.
const COLUMNS: u32 = 2_048;
/// Bytes vor den Verzögerungen in `Position`, siehe Shader.
const HEAD: usize = 16;
/// Bereich des Verlaufs in Bildanteilen: links, oben, rechts, unten. Rechts davon steht das aktuelle Spektrum.
const AREA: [f32; 4] = [0.045, 0.04, 0.90, 0.95];

const PARAMS: &[Param] = &[
    Param { key: "seconds", name: "Zeitfenster", min: 2.0, max: 20.0, default: 8.0, unit: "s" },
    Param { key: "contrast", name: "Kontrast", min: 0.6, max: 4.0, default: 2.2, unit: "" },
    Param { key: "sharpness", name: "Schärfe", min: 0.0, max: 2.0, default: 0.8, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];

pub struct Spectrogram {
    params: ParamBlock,
    pipeline: Pipeline,
    history: wgpu::Texture,
    group: wgpu::BindGroup,
    position: wgpu::Buffer,
    /// Zahl aller bisher geschriebenen Spalten.
    written: u64,
    /// Spalten pro Sekunde.
    rate: f32,
}

impl Spectrogram {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let history = gpu.texture(
            "Verlauf",
            [COLUMNS, SPECTRUM_BINS as u32],
            1,
            wgpu::TextureFormat::Rg8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let delays: [f32; SPECTRUM_BINS] = std::array::from_fn(gt_analysis::spectrum::delay);
        let position = gpu.uniform_buffer("Verlauf", HEAD + size_of_val(&delays));
        gpu.queue.write_buffer(&position, HEAD as u64, bytemuck::cast_slice(&delays));
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = gpu.layout("Verlauf", &[(fragment, bind::TEXTURE), (fragment, bind::UNIFORM)]);
        let group = gpu.bind_group(
            "Verlauf",
            &layout,
            &[
                wgpu::BindingResource::TextureView(&history.create_view(&Default::default())),
                position.as_entire_binding(),
            ],
        );
        let params = ParamBlock::new(setup, PARAMS);
        let pipeline = params.pipeline(
            setup,
            shader_file!("spectrogram.wgsl"),
            ["vs_fullscreen", "fs_main"],
            wgpu::PrimitiveTopology::TriangleList,
            Some(&layout),
        );
        Self { params, pipeline, history, group, position, written: 0, rate: 93.75 }
    }
}

/// Lage einer Stufe im Bild, von unten nach oben.
fn y_of(bin: f32, layout: Layout) -> f32 {
    let [_, top, _, bottom] = AREA;
    (bottom - (bin + 0.5) / SPECTRUM_BINS as f32 * (bottom - top)) * layout.size[1]
}

impl Mode for Spectrogram {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "spektrogramm",
            name: "Spektrogramm",
            description: "Jeder Ton über die Zeit, hohe Töne oben, rechts ist jetzt. Je heller, desto lauter.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, gpu: &Gpu, visual: &Visual) {
        let frame = visual.frame();
        let column: [[u8; 2]; SPECTRUM_BINS] =
            std::array::from_fn(|bin| [frame.spectrum[0][bin], frame.spectrum[1][bin]]);
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x: (self.written % u64::from(COLUMNS)) as u32, y: 0, z: 0 },
                ..self.history.as_image_copy()
            },
            bytemuck::cast_slice(&column),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(2), rows_per_image: None },
            wgpu::Extent3d { width: 1, height: SPECTRUM_BINS as u32, depth_or_array_layers: 1 },
        );
        self.written += 1;
        self.rate = frame.sample_rate as f32 / frame.hop.max(1) as f32;
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.params.write(ctx.gpu, ctx.params);
        let head = (self.written % u64::from(COLUMNS)) as f32;
        let filled = self.written.min(u64::from(COLUMNS)) as f32;
        let position = [head, self.rate, filled, 0.0];
        ctx.gpu.queue.write_buffer(&self.position, 0, bytemuck::bytes_of(&position));
        let mut pass = ctx.pass();
        pass.set_pipeline(self.pipeline.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn glow(&self) -> f32 {
        0.3
    }

    fn labels(&self, layout: Layout, params: &[f32], _visual: &Visual) -> Vec<Label> {
        let [left, _, right, bottom] = AREA;
        let hz = super::hz_axis(left * layout.size[0] - 10.0 * layout.scale, |bin| y_of(bin, layout));
        hz.chain(super::time_axis(params[0], layout, [left, right], bottom)).collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let [_, top, _, bottom] = AREA;
        let y = pos[1] / layout.size[1];
        let bin = (bottom - y) / (bottom - top) * SPECTRUM_BINS as f32 - 0.5;
        let index = (bin.round() >= 0.0).then_some(bin.round() as usize).filter(|i| *i < SPECTRUM_BINS)?;
        let spectrum = &visual.frame().spectrum;
        let db = scale::u8_to_db(spectrum[0][index].max(spectrum[1][index]));
        let hz = scale::bin_to_hz(bin);
        Some(format!("{hz:.0} Hz · {} · {db:.0} dB", super::note_name(hz)))
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.pipeline])
    }
}
