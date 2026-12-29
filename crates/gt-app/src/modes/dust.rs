//! Gemeinsamer Baustein: Lichtstaub. Eine Rechnung streut Körner und zählt sie je Pixel, statt sie einzeln zu zeichnen.
//! Das ist bei über einer Million viel schneller. Siehe `dust.wgsl` und `dust_show.wgsl`.

use super::ParamBlock;
use crate::{
    Gpu,
    gpu::bind,
    mode::RenderCtx,
    renderer::Setup,
    shader::{Compute, Pipeline, Reload, ShaderFile, shader_file},
};

/// Punkte je Arbeitsgruppe, wie in den Shadern.
pub(super) const GROUP: u32 = 256;

pub(super) struct Dust {
    /// Zähler und danach die Puffer des Modus.
    layout: wgpu::BindGroupLayout,
    show_layout: wgpu::BindGroupLayout,
    sources: Vec<wgpu::Buffer>,
    strew: Compute,
    show: Pipeline,
    points: Pipeline,
    /// So viele Zahlen hat jedes Pixel.
    numbers: usize,
    counter: Option<Counter>,
}

struct Counter {
    size: [u32; 2],
    buffer: wgpu::Buffer,
    strew: wgpu::BindGroup,
    show: wgpu::BindGroup,
}

impl Dust {
    /// `file` streut in `cs_dust` und setzt in `vs_point` die großen Lichtpunkte. Die Puffer in `sources` liest es ab
    /// Bindung 1. Die Regler müssen mit [`ParamBlock::with_dust`] angelegt sein.
    pub fn new(setup: &Setup, params: &ParamBlock, file: ShaderFile, sources: &[&wgpu::Buffer]) -> Self {
        Self::with(setup, params, file, sources, (1, "fs_dust"))
    }

    /// Jedes Korn hat seine eigene Farbe statt eines Farbtons der Palette und wird mit `scatter_color` gestreut.
    pub fn colored(setup: &Setup, params: &ParamBlock, file: ShaderFile, sources: &[&wgpu::Buffer]) -> Self {
        Self::with(setup, params, file, sources, (2, "fs_color"))
    }

    fn with(
        setup: &Setup,
        params: &ParamBlock,
        file: ShaderFile,
        sources: &[&wgpu::Buffer],
        (numbers, fragment): (usize, &'static str),
    ) -> Self {
        let gpu = setup.gpu;
        let compute = wgpu::ShaderStages::COMPUTE;
        let both = compute | wgpu::ShaderStages::VERTEX;
        let entries: Vec<_> = std::iter::once((compute, bind::STORAGE_MUT))
            .chain(sources.iter().map(|_| (both, bind::STORAGE)))
            .collect();
        let layout = gpu.layout("Staub", &entries);
        let show_layout = gpu.layout("Staub", &[(wgpu::ShaderStages::FRAGMENT, bind::STORAGE)]);
        let entry = ["vs_fullscreen", fragment];
        let list = wgpu::PrimitiveTopology::TriangleList;
        let show = shader_file!("dust_show.wgsl");
        Self {
            strew: params.compute(setup, file, "cs_dust", &layout),
            points: params.pipeline(setup, file, ["vs_point", "fs_point"], list, Some(&layout)),
            show: params.pipeline(setup, show, entry, list, Some(&show_layout)),
            sources: sources.iter().map(|buffer| (*buffer).clone()).collect(),
            layout,
            show_layout,
            numbers,
            counter: None,
        }
    }

    fn counter(&self, gpu: &Gpu, size: [u32; 2]) -> Counter {
        let bytes = 4 * self.numbers * size[0] as usize * size[1] as usize;
        let buffer = gpu.buffer("Staub", bytes, wgpu::BufferUsages::STORAGE);
        let resources: Vec<_> =
            std::iter::once(&buffer).chain(&self.sources).map(wgpu::Buffer::as_entire_binding).collect();
        let strew = gpu.bind_group("Staub", &self.layout, &resources);
        let show = gpu.bind_group("Staub", &self.show_layout, &[buffer.as_entire_binding()]);
        Counter { size, buffer, strew, show }
    }

    /// Bewegt mit `step` die Punkte, streut den Staub in `count` Rechnungen und zeichnet ihn. Darüber kommen `sparks`
    /// große Lichtpunkte. Ohne `step` stehen die Orte schon fest.
    pub fn draw(
        &mut self,
        ctx: &mut RenderCtx,
        params: &ParamBlock,
        step: Option<(&Compute, &wgpu::BindGroup)>,
        count: u32,
        sparks: u32,
    ) {
        let size = ctx.layout.grid();
        if self.counter.as_ref().is_none_or(|counter| counter.size != size) {
            self.counter = Some(self.counter(ctx.gpu, size));
        }
        let Some(counter) = &self.counter else { return };
        ctx.encoder.clear_buffer(&counter.buffer, 0, None);
        ctx.gpu.mark(ctx.encoder, "leeren");
        let rules = step
            .map(|step| ("bewegen", step))
            .into_iter()
            .chain([("streuen", (&self.strew, &counter.strew))]);
        for (name, (rule, group)) in rules {
            let mut pass = ctx.compute();
            pass.set_bind_group(1, &params.group, &[]);
            pass.set_pipeline(rule.get());
            pass.set_bind_group(2, group, &[]);
            pass.dispatch_workgroups(count.div_ceil(GROUP), 1, 1);
            drop(pass);
            ctx.gpu.mark(ctx.encoder, name);
        }
        let mut pass = ctx.pass();
        pass.set_bind_group(1, &params.group, &[]);
        pass.set_pipeline(self.show.get());
        pass.set_bind_group(2, &counter.show, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        ctx.gpu.mark(ctx.encoder, "Staub");
        // Ein eigener Durchgang, denn seine Bindungen enthalten auch den Zähler zum Schreiben.
        let mut pass = ctx.pass();
        pass.set_bind_group(1, &params.group, &[]);
        pass.set_pipeline(self.points.get());
        pass.set_bind_group(2, &counter.strew, &[]);
        pass.draw(0..6, 0..sparks);
        drop(pass);
        ctx.gpu.mark(ctx.encoder, "Funken");
    }

    /// Zum Neuladen in der Entwicklung.
    pub fn shaders(&mut self) -> [&mut dyn Reload; 3] {
        [&mut self.strew, &mut self.show, &mut self.points]
    }
}
