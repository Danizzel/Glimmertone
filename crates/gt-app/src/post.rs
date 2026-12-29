//! Glühen, Tonemapping und Ausgabe.

use bytemuck::{Pod, Zeroable};

use crate::{
    Gpu,
    gpu::bind,
    mode::begin_pass,
    shader::{ADD, Pipeline, PipelineSpec, Reload, shader_file},
};

/// Format des linearen Bildes.
pub(crate) const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const BLOOM_LEVELS: u32 = 7;
/// Aus dieser Stufe des Glühens entsteht der Schatten auf dem Desktop: weich genug, dass er keine Linien nachzeichnet.
const SHADOW_LEVEL: usize = 2;
/// So träge folgt der Schatten dem Licht, in Sekunden. Schneller pumpte der Hintergrund bei jedem Schlag mit.
const SHADOW_SECONDS: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// Normaler Bildschirm, sRGB in einem 8-Bit-Format ohne eigene sRGB-Umrechnung.
    Sdr,
    /// HDR als lineares scRGB in `Rgba16Float`.
    ScRgb,
    /// HDR10 (BT.2020 mit PQ) in `Rgb10a2Unorm`.
    Hdr10,
}

/// Ziel der Ausgabe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Output {
    pub kind: OutputKind,
    pub format: wgpu::TextureFormat,
    /// Helligkeit des Desktop-Weiß in nits.
    pub white_nits: f32,
    /// Hellste Stelle in nits. In SDR ohne Bedeutung.
    pub peak_nits: f32,
}

impl Output {
    pub fn sdr(format: wgpu::TextureFormat) -> Self {
        Self { kind: OutputKind::Sdr, format, white_nits: 80.0, peak_nits: 80.0 }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    texel: [f32; 2],
    bloom: f32,
    mode: u32,
    peak: f32,
    white_nits: f32,
    overlay: f32,
    dither: f32,
    backdrop: f32,
    punch: f32,
    turn: f32,
    see_through: f32,
    shade: f32,
    unused: [f32; 3],
}

/// Wirkung der Nachbearbeitung in diesem Bild.
pub(crate) struct Look {
    pub bloom: f32,
    /// Helligkeit des Covers hinter dem Modus.
    pub backdrop: f32,
    /// Um so viel ist das Bild vergrößert.
    pub punch: f32,
    /// Drehung des Hintergrunds im Bogenmaß.
    pub turn: f32,
    /// Ohne Hintergrund, mit Deckkraft im Alphakanal. Der Wert ist die Stärke der Szene.
    pub see_through: Option<f32>,
    /// So stark dunkelt die Szene den Desktop hinter sich ab, 0 bis 1.
    pub shade: f32,
    /// Sekunden seit dem vorigen Bild.
    pub dt: f32,
}

/// Bilder in der Größe des Fensters.
struct Targets {
    size: [u32; 2],
    scenes: [wgpu::TextureView; 2],
    bloom: Vec<wgpu::TextureView>,
    /// Weiches, träges Abbild des Lichts, das den Desktop dahinter abdunkelt.
    shadow: wgpu::TextureView,
    /// Bindungen der Schritte: Verkleinern, Vergrößern, Überblenden, Ausgabe.
    down: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    up: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    copy: wgpu::BindGroup,
    cast: wgpu::BindGroup,
    last: wgpu::BindGroup,
    last_on_desktop: wgpu::BindGroup,
}

pub(crate) struct Post {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    down: Pipeline,
    up: Pipeline,
    copy: Pipeline,
    cast: Pipeline,
    last: Pipeline,
    output: Output,
    uniform: wgpu::Buffer,
    /// Weiches Cover.
    cover: wgpu::TextureView,
    targets: Option<Targets>,
}

fn pipeline(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    fragment: &'static str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> Pipeline {
    Pipeline::new(
        gpu,
        PipelineSpec {
            file: shader_file!("post.wgsl"),
            prelude: String::new(),
            vertex: "vs_screen",
            fragment,
            format,
            blend,
            topology: wgpu::PrimitiveTopology::TriangleList,
            layouts: vec![layout.clone()],
        },
    )
}

impl Post {
    pub fn new(gpu: &Gpu, output: Output, cover: wgpu::TextureView) -> Self {
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = gpu.layout(
            "Nachbearbeitung",
            &[
                (fragment, bind::UNIFORM),
                (fragment, bind::TEXTURE),
                (fragment, bind::SAMPLER),
                (fragment, bind::TEXTURE),
                (fragment, bind::TEXTURE),
                (fragment, bind::TEXTURE),
            ],
        );
        let fade = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::OneMinusConstant,
            operation: wgpu::BlendOperation::Add,
        };
        let slow = Some(wgpu::BlendState { color: fade, alpha: wgpu::BlendComponent::REPLACE });
        let fade = Some(wgpu::BlendState { color: fade, alpha: fade });
        let mut post = Self {
            sampler: gpu.linear_sampler(),
            down: pipeline(gpu, &layout, "fs_down", SCENE_FORMAT, None),
            up: pipeline(gpu, &layout, "fs_up", SCENE_FORMAT, Some(ADD)),
            copy: pipeline(gpu, &layout, "fs_copy", SCENE_FORMAT, fade),
            // Träge ist nur die Farbe, im Alphakanal steht das Licht von jetzt.
            cast: pipeline(gpu, &layout, "fs_shadow", SCENE_FORMAT, slow),
            last: pipeline(gpu, &layout, "fs_final", output.format, None),
            uniform: gpu.uniform_buffer("Ausgabe", size_of::<PostUniform>()),
            layout,
            output,
            cover,
            targets: None,
        };
        post.refresh_shaders(gpu);
        post
    }

    pub fn set_output(&mut self, gpu: &Gpu, output: Output) {
        if output.format != self.output.format {
            self.last = pipeline(gpu, &self.layout, "fs_final", output.format, None);
        }
        self.output = output;
    }

    pub fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        let all = [&mut self.down, &mut self.up, &mut self.copy, &mut self.cast, &mut self.last];
        all.into_iter()
            .filter_map(|p| {
                p.refresh(gpu);
                p.error().map(str::to_owned)
            })
            .next()
    }

    /// Legt die Bilder an, falls sich die Größe geändert hat.
    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2], overlay: &wgpu::TextureView) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let scenes = ["Bild", "Bild der Überblendung"]
            .map(|label| gpu.texture(label, size, 1, SCENE_FORMAT, usage).create_view(&Default::default()));
        let half = size.map(|v| (v / 2).max(1));
        let levels = BLOOM_LEVELS.min(32 - half[0].min(half[1]).leading_zeros());
        let bloom = gpu.texture("Glühen", half, levels, SCENE_FORMAT, usage);
        let level_size = |level: u32| half.map(|v| (v >> level).max(1));
        let bloom: Vec<_> = (0..levels)
            .map(|level| {
                bloom.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();

        let shadow_level = SHADOW_LEVEL.min(bloom.len() - 1);
        let shadow = gpu
            .texture("Schatten", level_size(shadow_level as u32), 1, SCENE_FORMAT, usage)
            .create_view(&Default::default());

        let bind = |uniform: &wgpu::Buffer,
                    source: &wgpu::TextureView,
                    glow: &wgpu::TextureView,
                    behind: &wgpu::TextureView| {
            use wgpu::BindingResource::{Sampler, TextureView};
            gpu.bind_group(
                "Nachbearbeitung",
                &self.layout,
                &[
                    uniform.as_entire_binding(),
                    TextureView(source),
                    Sampler(&self.sampler),
                    TextureView(glow),
                    TextureView(overlay),
                    TextureView(behind),
                ],
            )
        };
        let group = |uniform: &wgpu::Buffer, source: &wgpu::TextureView, glow: &wgpu::TextureView| {
            bind(uniform, source, glow, &self.cover)
        };
        let step = |source: &wgpu::TextureView, source_size: [u32; 2], unused: &wgpu::TextureView| {
            let uniform = gpu.uniform_buffer("Glühen", size_of::<PostUniform>());
            let data = PostUniform { texel: source_size.map(|v| 1.0 / v as f32), ..Zeroable::zeroed() };
            gpu.queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&data));
            let group = group(&uniform, source, unused);
            (uniform, group)
        };
        // Der Platz für `glow` bleibt in diesen Schritten ungenutzt, braucht aber ein Bild,
        // das nicht gerade beschrieben wird.
        let down = (0..levels as usize)
            .map(|i| match i {
                0 => step(&scenes[0], size, &scenes[1]),
                _ => step(&bloom[i - 1], level_size(i as u32 - 1), &scenes[1]),
            })
            .collect();
        let up = (1..levels as usize).map(|i| step(&bloom[i], level_size(i as u32), &scenes[1])).collect();
        let copy = group(&self.uniform, &scenes[1], &bloom[0]);
        let cast = group(&self.uniform, &bloom[shadow_level], &scenes[1]);
        let last = group(&self.uniform, &scenes[0], &bloom[0]);
        let last_on_desktop = bind(&self.uniform, &scenes[0], &bloom[0], &shadow);
        self.targets =
            Some(Targets { size, scenes, bloom, shadow, down, up, copy, cast, last, last_on_desktop });
    }

    fn targets(&self) -> &Targets {
        self.targets.as_ref().expect("resize läuft vor jedem Bild")
    }

    /// Bild für den Modus (0) oder den zweiten Modus einer Überblendung (1).
    pub fn scene(&self, index: usize) -> &wgpu::TextureView {
        &self.targets().scenes[index]
    }

    /// Mischt das zweite Bild mit Gewicht `mix` über das erste.
    pub fn cross_fade(&self, encoder: &mut wgpu::CommandEncoder, mix: f32) {
        let targets = self.targets();
        let mut pass = begin_pass(encoder, &targets.scenes[0], wgpu::LoadOp::Load);
        let mix = f64::from(mix);
        pass.set_blend_constant(wgpu::Color { r: mix, g: mix, b: mix, a: mix });
        draw(&mut pass, &self.copy, &targets.copy);
    }

    pub fn finish(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        look: &Look,
        overlay: bool,
    ) {
        let targets = self.targets();
        let hdr = self.output.kind != OutputKind::Sdr;
        let uniform = PostUniform {
            texel: targets.size.map(|v| 1.0 / v as f32),
            // Jede Stufe trägt etwa gleich viel bei.
            bloom: look.bloom / targets.bloom.len() as f32,
            mode: self.output.kind as u32,
            peak: if hdr { (self.output.peak_nits / self.output.white_nits).max(1.0) } else { 1.0 },
            white_nits: self.output.white_nits,
            overlay: f32::from(u8::from(overlay)),
            dither: match self.output.kind {
                OutputKind::Sdr => 1.0 / 255.0,
                OutputKind::ScRgb => 0.0,
                OutputKind::Hdr10 => 1.0 / 1023.0,
            },
            backdrop: look.backdrop,
            // Winzige Vergrößerungen machten feine Linien nur unscharf.
            punch: if look.punch > 2e-4 { look.punch } else { 0.0 },
            turn: look.turn,
            see_through: look.see_through.unwrap_or(-1.0),
            shade: look.shade,
            unused: [0.0; 3],
        };
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));

        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        for (view, (_, group)) in targets.bloom.iter().zip(&targets.down) {
            draw(&mut begin_pass(encoder, view, clear), &self.down, group);
        }
        for (view, (_, group)) in targets.bloom.iter().zip(&targets.up).rev() {
            draw(&mut begin_pass(encoder, view, wgpu::LoadOp::Load), &self.up, group);
        }
        let mut last = &targets.last;
        if look.see_through.is_some() {
            last = &targets.last_on_desktop;
            let mut pass = begin_pass(encoder, &targets.shadow, wgpu::LoadOp::Load);
            let new = f64::from(1.0 - (-look.dt / SHADOW_SECONDS).exp());
            pass.set_blend_constant(wgpu::Color { r: new, g: new, b: new, a: new });
            draw(&mut pass, &self.cast, &targets.cast);
        }
        gpu.mark(encoder, "glühen");
        draw(&mut begin_pass(encoder, target, clear), &self.last, last);
        gpu.mark(encoder, "ausgeben");
    }
}

fn draw(pass: &mut wgpu::RenderPass, pipeline: &Pipeline, group: &wgpu::BindGroup) {
    pass.set_pipeline(pipeline.get());
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}
