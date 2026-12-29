//! Modus B: 3D-Wasserfall. Spektren hintereinander wie eine Landschaft, vorn ist jetzt.

use bytemuck::{Pod, Zeroable};
use gt_core::{SPECTRUM_BINS, scale};

use super::ParamBlock;
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{OVER, Pipeline, shader_file},
};

/// Zeilen im Speicher.
const ROWS: u32 = 256;
/// Eine Zeile fasst so viele Analyseschritte zusammen, der lauteste Wert zählt.
const STEPS_PER_ROW: u32 = 4;
/// Je Abschnitt zwischen zwei Stufen ein Rechteck Fläche und eines Linie.
const VERTICES: u32 = 12 * (SPECTRUM_BINS as u32 - 1);

const PARAMS: &[Param] = &[
    Param { key: "seconds", name: "Tiefe", min: 1.5, max: 8.0, default: 4.0, unit: "s" },
    Param { key: "height", name: "Höhe", min: 0.1, max: 0.9, default: 0.34, unit: "" },
    Param { key: "yaw", name: "Drehung", min: -55.0, max: 55.0, default: 15.0, unit: "°" },
    Param { key: "pitch", name: "Neigung", min: 8.0, max: 55.0, default: 23.0, unit: "°" },
    Param { key: "zoom", name: "Zoom", min: 0.5, max: 3.0, default: 1.0, unit: "" },
    Param { key: "contrast", name: "Kontrast", min: 0.6, max: 5.0, default: 2.4, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const SECONDS: usize = 0;
const YAW: usize = 2;
const PITCH: usize = 3;
const ZOOM: usize = 4;

/// Halbe Breite, Tiefe und Abstand der Kamera in Bildhöhen.
const HALF_WIDTH: f32 = 0.62;
const DEPTH: f32 = 1.1;
const DISTANCE: f32 = 3.0;
/// Höhe des Bodens unter der Bildmitte.
const FLOOR: f32 = -0.10;

/// Kamera. Dieselbe Rechnung steht im Shader, hier dient sie Beschriftung und Maus.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Camera {
    yaw: [f32; 2],
    pitch: [f32; 2],
    zoom: f32,
    /// Halbe Breite, in schmalen Fenstern kleiner.
    half_width: f32,
    /// Bruchteil der Zeile, die gerade entsteht.
    part: f32,
    /// Zeilen in der eingestellten Tiefe.
    shown: f32,
    /// Neueste fertige Zeile und Zahl der gefüllten Zeilen.
    newest: f32,
    filled: f32,
    unused: [f32; 2],
}

impl Camera {
    fn new(params: &[f32], layout: Layout) -> Self {
        let turn = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            [cos, sin]
        };
        let fit = (layout.size[0] / layout.size[1] / (16.0 / 9.0)).min(1.0);
        Self {
            yaw: turn(params[YAW]),
            pitch: turn(params[PITCH]),
            zoom: params[ZOOM],
            half_width: HALF_WIDTH * fit,
            ..Self::zeroed()
        }
    }

    /// Bildpunkt zu Tonhöhe `u` und Alter `t` (beide 0 bis 1) auf dem Boden.
    fn floor(&self, u: f32, t: f32, layout: Layout) -> [f32; 2] {
        let (x, y, z) = ((2.0 * u - 1.0) * self.half_width, FLOOR, (t - 0.42) * DEPTH);
        let ([yaw_cos, yaw_sin], [pitch_cos, pitch_sin]) = (self.yaw, self.pitch);
        let (x, z) = (x * yaw_cos + z * yaw_sin, z * yaw_cos - x * yaw_sin);
        let (y, z) = (y * pitch_cos + z * pitch_sin, z * pitch_cos - y * pitch_sin);
        let scale = self.zoom * DISTANCE / (DISTANCE + z) * layout.size[1];
        [0.5 * layout.size[0] + x * scale, 0.5 * layout.size[1] - y * scale]
    }
}

pub struct Waterfall {
    params: ParamBlock,
    pipeline: Pipeline,
    history: wgpu::Texture,
    camera: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Lautester Wert je Stufe in der Zeile, die gerade entsteht.
    row: [u8; SPECTRUM_BINS],
    steps: u64,
    rate: f32,
}

impl Waterfall {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let size = [SPECTRUM_BINS as u32, ROWS];
        let history = gpu.texture("Wasserfall", size, 1, wgpu::TextureFormat::R8Unorm, usage);
        let camera = gpu.uniform_buffer("Kamera", size_of::<Camera>());
        let vertex = wgpu::ShaderStages::VERTEX;
        let layout = gpu.layout("Wasserfall", &[(vertex, bind::TEXTURE), (vertex, bind::UNIFORM)]);
        let view = history.create_view(&Default::default());
        let resources = [wgpu::BindingResource::TextureView(&view), camera.as_entire_binding()];
        let group = gpu.bind_group("Wasserfall", &layout, &resources);
        let params = ParamBlock::new(setup, PARAMS);
        let entry = ["vs_row", "fs_row"];
        let list = wgpu::PrimitiveTopology::TriangleList;
        let file = shader_file!("waterfall.wgsl");
        let pipeline = params.blended(setup, file, entry, list, Some(&layout), OVER);
        let row = [0; SPECTRUM_BINS];
        Self { params, pipeline, history, camera, group, row, steps: 0, rate: 93.75 }
    }
}

impl Mode for Waterfall {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "wasserfall",
            name: "3D-Wasserfall",
            description: "Das Spektrum als Landschaft: vorn ist jetzt, nach hinten wird es älter. Höhe und Farbe zeigen \
                          die Lautstärke. Ziehen dreht, das Mausrad zoomt.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, gpu: &Gpu, visual: &Visual) {
        let frame = visual.frame();
        let [left, right] = &frame.spectrum;
        for (loudest, (left, right)) in self.row.iter_mut().zip(left.iter().zip(right)) {
            *loudest = (*loudest).max(*left).max(*right);
        }
        self.rate = frame.sample_rate as f32 / frame.hop.max(1) as f32;
        self.steps += 1;
        if self.steps.is_multiple_of(u64::from(STEPS_PER_ROW)) {
            let index = (self.steps / u64::from(STEPS_PER_ROW)) % u64::from(ROWS);
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x: 0, y: index as u32, z: 0 },
                    ..self.history.as_image_copy()
                },
                &self.row,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SPECTRUM_BINS as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d { width: SPECTRUM_BINS as u32, height: 1, depth_or_array_layers: 1 },
            );
            self.row = [0; SPECTRUM_BINS];
        }
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        let steps_per_row = STEPS_PER_ROW as f32;
        let complete = self.steps / u64::from(STEPS_PER_ROW);
        let since = (self.steps % u64::from(STEPS_PER_ROW)) as f32 + (ctx.visual.age * self.rate).min(1.0);
        let shown = ctx.params[SECONDS] * self.rate / steps_per_row;
        let filled = complete.min(u64::from(ROWS) - 1) as f32;
        let camera = Camera {
            part: since / steps_per_row,
            shown,
            newest: (complete % u64::from(ROWS)) as f32,
            filled,
            ..Camera::new(ctx.params, ctx.layout)
        };
        ctx.gpu.queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        self.params.write(ctx.gpu, ctx.params);
        // Von hinten nach vorn, zuletzt das aktuelle Spektrum.
        let rows = shown.ceil().min(filled) as u32 + 1;
        let mut pass = ctx.pass();
        pass.set_pipeline(self.pipeline.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..VERTICES, ROWS - rows..ROWS);
    }

    fn glow(&self) -> f32 {
        0.5
    }

    fn labels(&self, layout: Layout, params: &[f32], _visual: &Visual) -> Vec<Label> {
        let camera = Camera::new(params, layout);
        let below = 16.0 * layout.scale;
        let label = |[x, y]: [f32; 2], text: String, align| Label { pos: [x, y], text, align, size: 1.0 };
        let hz = [50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0].map(|hz| {
            let [x, y] = camera.floor(scale::hz_to_bin(hz) / (SPECTRUM_BINS - 1) as f32, 0.0, layout);
            label([x, y + below], super::short_hz(hz), egui::Align2::CENTER_CENTER)
        });
        // Zeitachse auf der Seite, die der Kamera zugewandt ist.
        let (u, side, align) = if params[YAW] >= 0.0 {
            (1.0, 1.0, egui::Align2::LEFT_CENTER)
        } else {
            (0.0, -1.0, egui::Align2::RIGHT_CENTER)
        };
        let seconds = params[SECONDS];
        let times = (0..=seconds as usize).map(|ago| {
            let [x, y] = camera.floor(u, ago as f32 / seconds, layout);
            let text = if ago == 0 { "jetzt".into() } else { format!("-{ago} s") };
            label([x + side * below, y], text, align)
        });
        hz.into_iter().chain(times).collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, params: &[f32], visual: &Visual) -> Option<String> {
        // Abgelesen wird das aktuelle Spektrum an der Vorderkante.
        let camera = Camera::new(params, layout);
        let x_of = |bin: usize| camera.floor(bin as f32 / (SPECTRUM_BINS - 1) as f32, 0.0, layout)[0];
        if pos[0] < x_of(0) || pos[0] > x_of(SPECTRUM_BINS - 1) {
            return None;
        }
        let away = |bin: &usize| (x_of(*bin) - pos[0]).abs();
        let bin = (0..SPECTRUM_BINS).min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let [left, right] = &visual.frame().spectrum;
        let hz = scale::bin_to_hz(bin as f32);
        let db = scale::u8_to_db(left[bin].max(right[bin]));
        Some(format!("{hz:.0} Hz · {} · {db:.0} dB", super::note_name(hz)))
    }

    fn drag(&self, params: &mut [f32], [x, y]: [f32; 2]) {
        for (index, by) in [(YAW, -150.0 * x), (PITCH, 90.0 * y)] {
            params[index] = (params[index] + by).clamp(PARAMS[index].min, PARAMS[index].max);
        }
    }

    fn wheel(&self, params: &mut [f32], steps: f32) {
        super::zoom(PARAMS, params, ZOOM, steps);
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.pipeline])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_rows_always_lie_behind_newer_ones() {
        // Gezeichnet wird von hinten nach vorn. Das stimmt nur, wenn die Kamera vor allen Zeilen steht.
        let (yaw, pitch) = (PARAMS[YAW].max.to_radians(), PARAMS[PITCH].max.to_radians());
        assert!(DISTANCE * yaw.cos() * pitch.cos() > 0.42 * DEPTH);
    }

    #[test]
    fn the_whole_floor_is_visible_at_first() {
        for size in [[2560, 1440], [1920, 1080], [1600, 1200]] {
            let layout = Layout::new(size);
            let camera = Camera::new(&crate::mode::defaults(PARAMS), layout);
            for (u, t) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let [x, y] = camera.floor(u, t, layout);
                let (x, y) = (x / layout.size[0], y / layout.size[1]);
                let visible = (0.02..0.95).contains(&x) && (0.05..0.94).contains(&y);
                assert!(visible, "{size:?} {u} {t}: {x:.2} {y:.2}");
            }
        }
    }

    #[test]
    fn low_notes_stay_left_at_every_angle() {
        let layout = Layout::new([2560, 1440]);
        for yaw in [-55.0, 0.0, 55.0] {
            for pitch in [8.0, 55.0] {
                let mut params = crate::mode::defaults(PARAMS);
                (params[YAW], params[PITCH]) = (yaw, pitch);
                let camera = Camera::new(&params, layout);
                let x = |u: f32| camera.floor(u, 0.0, layout)[0];
                assert!((0..20).all(|i| x(i as f32 / 20.0) < x((i + 1) as f32 / 20.0)), "{yaw} {pitch}");
            }
        }
    }
}
