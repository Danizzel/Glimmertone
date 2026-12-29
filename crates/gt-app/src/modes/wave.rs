//! Modus F: Wellenform. Bass, Mitten und Höhen getrennt, aus der ausgedünnten Kurve der Analyse.

use gt_core::{BANDS, WAVE_POINTS, flags};

use super::ParamBlock;
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Pipeline, shader_file},
};

const PARAMS: &[Param] = &[
    Param { key: "height", name: "Höhe", min: 0.3, max: 1.0, default: 0.9, unit: "" },
    Param { key: "width", name: "Linienstärke", min: 1.0, max: 8.0, default: 2.6, unit: "" },
    Param { key: "fill", name: "Füllung", min: 0.0, max: 1.0, default: 0.35, unit: "" },
    Param { key: "fade", name: "Überblendung", min: 0.02, max: 0.3, default: 0.09, unit: "s" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const FADE: usize = 3;

/// Bildanteil links und rechts, wie im Shader.
const SIDES: [f32; 2] = [0.075, 0.965];

type Curves = [[f32; WAVE_POINTS]; BANDS];

/// So viele Stücke zeichnet der Shader zwischen zwei Punkten der Analyse, sonst sähe man Ecken.
const FINER: usize = 4;
const DRAWN: usize = (WAVE_POINTS - 1) * FINER + 1;

/// Runde Kurve durch alle Punkte (Catmull-Rom).
fn smooth(points: &[f32; WAVE_POINTS]) -> [f32; DRAWN] {
    let at = |i: isize| points[i.clamp(0, WAVE_POINTS as isize - 1) as usize];
    std::array::from_fn(|step| {
        let (i, f) = ((step / FINER) as isize, (step % FINER) as f32 / FINER as f32);
        let [a, b, c, d] = [-1, 0, 1, 2].map(|off| at(i + off));
        b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)))
    })
}

/// Zwei Aufnahmen je Bereich und die Überblendung dazwischen. Mehr wird nie gespeichert.
struct Blend {
    from: Curves,
    to: Curves,
    progress: [f32; BANDS],
}

impl Blend {
    fn new() -> Self {
        Self { from: [[0.0; WAVE_POINTS]; BANDS], to: [[0.0; WAVE_POINTS]; BANDS], progress: [1.0; BANDS] }
    }

    fn take(&mut self, visual: &Visual) {
        let frame = visual.frame();
        for band in 0..BANDS {
            if frame.has(flags::WAVE_UPDATED << band) {
                // Von dem aus weiter, was gerade zu sehen ist.
                self.from[band] = self.shown(band);
                self.to[band] = frame.wave[band].map(|y| f32::from(y) / 127.0);
                self.progress[band] = 0.0;
            }
        }
    }

    fn shown(&self, band: usize) -> [f32; WAVE_POINTS] {
        let progress = self.progress[band];
        let mix = progress * progress * (3.0 - 2.0 * progress);
        std::array::from_fn(|i| self.from[band][i] + (self.to[band][i] - self.from[band][i]) * mix)
    }

    fn advance(&mut self, dt: f32, seconds: f32) {
        self.progress
            .iter_mut()
            .for_each(|progress| *progress = (*progress + dt / seconds.max(0.001)).min(1.0));
    }
}

pub struct Wave {
    params: ParamBlock,
    pipeline: Pipeline,
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    blend: Blend,
}

impl Wave {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let buffer = gpu.buffer("Wellenform", 4 * BANDS * DRAWN, wgpu::BufferUsages::STORAGE);
        let layout = gpu.layout("Wellenform", &[(wgpu::ShaderStages::FRAGMENT, bind::STORAGE)]);
        let group = gpu.bind_group("Wellenform", &layout, &[buffer.as_entire_binding()]);
        let params = ParamBlock::new(setup, PARAMS);
        let entry = ["vs_fullscreen", "fs_main"];
        let list = wgpu::PrimitiveTopology::TriangleList;
        let pipeline = params.pipeline(setup, shader_file!("wave.wgsl"), entry, list, Some(&layout));
        Self { params, pipeline, buffer, group, blend: Blend::new() }
    }
}

/// Mitte der Bahn in Bildanteilen, Höhen oben, wie im Shader.
fn center(band: usize) -> f32 {
    (2.5 - band as f32) / BANDS as f32
}

impl Mode for Wave {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "wellenform",
            name: "Wellenform",
            description: "Die Schwingung selbst, getrennt nach Bass (rot), Mitten (gelb) und Höhen (blau). Je höher \
                          der Ausschlag, desto lauter der Bereich.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, _gpu: &Gpu, visual: &Visual) {
        self.blend.take(visual);
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        self.blend.advance(ctx.dt, ctx.params[FADE]);
        let curves: [[f32; DRAWN]; BANDS] = std::array::from_fn(|band| {
            let height = ctx.visual.bands[band] * ctx.visual.presence;
            smooth(&self.blend.shown(band)).map(|y| y * height)
        });
        ctx.gpu.queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(curves.as_flattened()));
        self.params.write(ctx.gpu, ctx.params);
        let mut pass = ctx.pass();
        pass.set_pipeline(self.pipeline.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn default_palette(&self) -> &'static str {
        crate::palette::FIXED
    }

    fn labels(&self, layout: Layout, _params: &[f32], visual: &Visual) -> Vec<Label> {
        let [width, height] = layout.size;
        let label = |x: f32, y: f32, text: String, align| Label { pos: [x, y], text, align, size: 1.0 };
        ["Bass", "Mitten", "Höhen"]
            .into_iter()
            .enumerate()
            .flat_map(|(band, name)| {
                let y = center(band) * height;
                let ms = 1e3 * visual.frame().wave_seconds[band];
                [
                    label(SIDES[0] * width - 14.0 * layout.scale, y, name.into(), egui::Align2::RIGHT_CENTER),
                    label(
                        SIDES[1] * width,
                        y + 0.145 * height,
                        if ms > 0.0 { format!("{ms:.0} ms") } else { String::new() },
                        egui::Align2::RIGHT_CENTER,
                    ),
                ]
            })
            .collect()
    }

    fn read(&self, pos: [f32; 2], layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let band = 2 - ((pos[1] / layout.size[1] * 3.0) as usize).min(2);
        let db = visual.frame().band_peak_db[band];
        Some(format!("{} · Spitze {db:.0} dBFS", ["Bass", "Mitten", "Höhen"][band]))
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.pipeline])
    }
}

#[cfg(test)]
mod tests {
    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::tone;

    use super::*;

    /// Ein gehaltener Ton muss im Bild stehen bleiben, obwohl jede Aufnahme an einer anderen Stelle beginnt.
    #[test]
    fn steady_tones_stand_still() {
        for (hz, band) in [(60.0, 0), (110.0, 0), (700.0, 1), (6_000.0, 2)] {
            let audio = tone(48_000, hz, 0.4, 0.0, 2.0);
            let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
            let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
            let (mut visual, mut blend) = (Visual::default(), Blend::new());
            let mut moved: Vec<f32> = Vec::new();
            let mut before = [0.0; WAVE_POINTS];
            analyzer.push(&samples, 0, |frame| {
                visual.feed(frame);
                blend.take(&visual);
                blend.advance(512.0 / 48_000.0, 0.09);
                let now = blend.shown(band);
                if frame.sample_pos > 48_000 {
                    moved.push(now.iter().zip(before).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max));
                }
                before = now;
            });
            let most = moved.iter().copied().fold(0.0, f32::max);
            assert!(before.iter().any(|y| *y > 0.8), "{hz} Hz ist nicht zu sehen");
            assert!(most < 0.12, "{hz} Hz bewegt sich um {most}");
        }
    }
}
