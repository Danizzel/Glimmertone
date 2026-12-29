//! Modus D: Vektorskop. Breite und Phase aus dem Punktraster.

use gt_core::{BASS, SCOPE_SIZE, flags};

use super::ParamBlock;
use crate::{
    Gpu, Label, Layout, Mode, ModeInfo, Param, Visual,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Pipeline, shader_file},
    visual::blend,
};

const PARAMS: &[Param] = &[
    Param { key: "trail", name: "Nachleuchten", min: 0.02, max: 2.0, default: 0.25, unit: "s" },
    Param { key: "contrast", name: "Kontrast", min: 0.4, max: 3.0, default: 1.0, unit: "" },
    Param { key: "light", name: "Helligkeit", min: 0.3, max: 3.0, default: 1.0, unit: "" },
];
const TRAIL: usize = 0;

/// Mitte und halbe Größe des Feldes in Bildhöhen, wie im Shader.
const CENTER_Y: f32 = 0.46;
const HALF: f32 = 0.40;
/// Zeile und halbe Breite der Korrelationsanzeige in Bildhöhen.
const METER_Y: f32 = 0.925;
const METER_HALF: f32 = 0.30;

/// So viele Richtungen hat die Hülle um die Wolke.
const DIRECTIONS: usize = 180;
/// Ab dieser Dichte (0 bis 255) gehört eine Stelle zur Hülle.
const HULL_DENSITY: f32 = 26.0;

/// So viele abgelöste Hüllen laufen zugleich nach außen, wie im Shader.
const ECHOES: usize = 8;
/// Danach ist eine abgelöste Hülle nicht mehr zu sehen, in Sekunden.
const FADED: f32 = 9.0;

/// Wie weit reicht die Wolke in jede Richtung? 0 ist die Mitte, 1 der Rand des Kreises. Richtung 0 ist oben, dann im
/// Uhrzeigersinn.
fn hull(density: &[f32]) -> [f32; DIRECTIONS] {
    let far: [f32; DIRECTIONS] = std::array::from_fn(|i| {
        let (sin, cos) = (i as f32 / DIRECTIONS as f32 * std::f32::consts::TAU).sin_cos();
        let half = 0.5 * SCOPE_SIZE as f32;
        let dense = |step: &usize| {
            let radius = *step as f32;
            let cell = |v: f32| ((half + v * radius) as usize).min(SCOPE_SIZE - 1);
            density[cell(-cos) * SCOPE_SIZE + cell(sin)] > HULL_DENSITY
        };
        (0..SCOPE_SIZE / 2).rev().find(dense).map_or(0.0, |step| (step as f32 + 1.0) / half)
    });
    // Einzelne Zacken glätten, aber nicht unter die Wolke fallen.
    std::array::from_fn(|i| {
        let sum: f32 = (0..9).map(|k| far[(i + DIRECTIONS + k - 4) % DIRECTIONS]).sum();
        (sum / 9.0).max(0.7 * far[i])
    })
}

pub struct Scope {
    params: ParamBlock,
    pipeline: Pipeline,
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
    /// Dichte mit Nachleuchten, 0 bis 255.
    density: Vec<f32>,
    hull_buffer: wgpu::Buffer,
    hull: [f32; DIRECTIONS],
    /// Alter und Form der Hüllen, die Bassschläge abgelöst haben.
    ages: [f32; ECHOES],
    echoes: [[f32; DIRECTIONS]; ECHOES],
    next: usize,
    struck: bool,
}

impl Scope {
    pub fn new(setup: &Setup) -> Self {
        let gpu = setup.gpu;
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let size = [SCOPE_SIZE as u32; 2];
        let texture = gpu.texture("Vektorskop", size, 1, wgpu::TextureFormat::R8Unorm, usage);
        let hull_buffer =
            gpu.buffer("Hülle", 4 * (DIRECTIONS + ECHOES + ECHOES * DIRECTIONS), wgpu::BufferUsages::STORAGE);
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = gpu.layout("Vektorskop", &[(fragment, bind::TEXTURE), (fragment, bind::STORAGE)]);
        let view = texture.create_view(&Default::default());
        let resources = [wgpu::BindingResource::TextureView(&view), hull_buffer.as_entire_binding()];
        let group = gpu.bind_group("Vektorskop", &layout, &resources);
        let params = ParamBlock::new(setup, PARAMS);
        let entry = ["vs_fullscreen", "fs_main"];
        let list = wgpu::PrimitiveTopology::TriangleList;
        let pipeline = params.pipeline(setup, shader_file!("scope.wgsl"), entry, list, Some(&layout));
        let density = vec![0.0; SCOPE_SIZE * SCOPE_SIZE];
        Self {
            params,
            pipeline,
            texture,
            group,
            density,
            hull_buffer,
            hull: [0.0; DIRECTIONS],
            ages: [FADED; ECHOES],
            echoes: [[0.0; DIRECTIONS]; ECHOES],
            next: 0,
            struck: false,
        }
    }
}

impl Mode for Scope {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo {
            id: "vektorskop",
            name: "Vektorskop",
            description: "Senkrechter Strich ist Mono, je breiter, desto mehr Stereo. Rot gestreift ist \
                          gegenphasig und verschwindet auf Mono-Lautsprechern. Bassschläge lösen die Hülle ab, sie läuft nach außen.",
        }
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn feed(&mut self, _gpu: &Gpu, visual: &Visual) {
        let frame = visual.frame();
        self.struck |= frame.onset[BASS] > 0.3;
        if frame.has(flags::SCOPE_UPDATED) {
            for (shown, now) in self.density.iter_mut().zip(frame.scope.as_flattened()) {
                *shown = shown.max(f32::from(*now));
            }
        }
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        let pixels: Vec<u8> = self.density.iter().map(|value| value.round() as u8).collect();
        let row = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SCOPE_SIZE as u32),
            rows_per_image: None,
        };
        ctx.gpu.queue.write_texture(self.texture.as_image_copy(), &pixels, row, self.texture.size());
        // Schnell nach außen, langsam zurück: Die Hülle atmet, statt zu zittern.
        for (shown, now) in self.hull.iter_mut().zip(hull(&self.density)) {
            *shown += (now - *shown) * blend(ctx.dt, if now > *shown { 0.04 } else { 0.45 });
        }
        for age in &mut self.ages {
            *age = (*age + ctx.dt).min(FADED);
        }
        if std::mem::take(&mut self.struck) {
            (self.ages[self.next], self.echoes[self.next]) = (0.0, self.hull);
            self.next = (self.next + 1) % ECHOES;
        }
        let shapes = [&self.hull[..], &self.ages, self.echoes.as_flattened()].concat();
        ctx.gpu.queue.write_buffer(&self.hull_buffer, 0, bytemuck::cast_slice(&shapes));
        let keep = (-ctx.dt / ctx.params[TRAIL].max(0.001)).exp();
        self.density.iter_mut().for_each(|value| *value *= keep);
        self.params.write(ctx.gpu, ctx.params);
        let mut pass = ctx.pass();
        pass.set_pipeline(self.pipeline.get());
        pass.set_bind_group(1, &self.params.group, &[]);
        pass.set_bind_group(2, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn glow(&self) -> f32 {
        0.6
    }

    fn stage(&self) -> f32 {
        0.7
    }

    fn labels(&self, layout: Layout, _params: &[f32], visual: &Visual) -> Vec<Label> {
        let [width, height] = layout.size;
        let at = |x: f32, y: f32, text: String, size: f32| Label {
            pos: [0.5 * width + x * height, y * height],
            text,
            align: egui::Align2::CENTER_CENTER,
            size,
        };
        let corner = 0.74 * HALF;
        vec![
            at(-corner, CENTER_Y - corner - 0.02, "L".into(), 1.4),
            at(corner, CENTER_Y - corner - 0.02, "R".into(), 1.4),
            at(0.0, CENTER_Y - HALF - 0.03, "Mono".into(), 1.0),
            at(-HALF - 0.075, CENTER_Y, "Gegenphase".into(), 1.0),
            at(HALF + 0.075, CENTER_Y, "Gegenphase".into(), 1.0),
            at(-METER_HALF, METER_Y + 0.032, "-1 gegenphasig".into(), 1.0),
            at(0.0, METER_Y + 0.032, "0 unabhängig".into(), 1.0),
            at(METER_HALF, METER_Y + 0.032, "+1 mono".into(), 1.0),
            at(METER_HALF + 0.14, METER_Y, format!("Breite {:.0} %", 100.0 * visual.width), 1.0),
        ]
    }

    fn read(&self, _pos: [f32; 2], _layout: Layout, _params: &[f32], visual: &Visual) -> Option<String> {
        let (width, correlation) = (100.0 * visual.width, visual.correlation);
        Some(format!("Breite {width:.0} % · Korrelation {correlation:+.2}").replace('.', ","))
    }

    fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        super::refresh(gpu, &mut [&mut self.pipeline])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wolke aus allen Rasterpunkten, für die `inside` gilt. Koordinaten von -1 bis 1, y nach oben.
    fn cloud(inside: impl Fn(f32, f32) -> bool) -> Vec<f32> {
        let at = |i: usize| (i as f32 + 0.5) / SCOPE_SIZE as f32 * 2.0 - 1.0;
        (0..SCOPE_SIZE * SCOPE_SIZE)
            .map(|i| if inside(at(i % SCOPE_SIZE), -at(i / SCOPE_SIZE)) { 255.0 } else { 0.0 })
            .collect()
    }

    #[test]
    fn the_hull_follows_the_cloud() {
        assert_eq!(hull(&cloud(|_, _| false)), [0.0; DIRECTIONS]);
        let round = hull(&cloud(|x, y| x.hypot(y) < 0.6));
        assert!(round.iter().all(|far| (far - 0.6).abs() < 0.05), "{round:.2?}");
        // Mono: oben und unten weit, zur Seite schmal.
        let mono = hull(&cloud(|x, y| x.abs() < 0.05 && y.abs() < 0.8));
        assert!(mono[0] > 0.5 && mono[DIRECTIONS / 2] > 0.5, "{} {}", mono[0], mono[DIRECTIONS / 2]);
        assert!(mono[DIRECTIONS / 4] < 0.1);
        // Rechts ist im Uhrzeigersinn ein Viertel nach oben.
        let right = hull(&cloud(|x, y| x > 0.0 && y.abs() < 0.1));
        assert!(right[DIRECTIONS / 4] > 0.9 && right[3 * DIRECTIONS / 4] < 0.1);
    }
}
