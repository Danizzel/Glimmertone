//! Setzt ein Bild zusammen: gemeinsame Werte, Modi, Nachbearbeitung.

use bytemuck::{Pod, Zeroable};
use gt_core::SPECTRUM_BINS;

use crate::{
    Gpu, Label, Mode, Output, Overlay, Visual,
    artwork::Artwork,
    cover::Image,
    gpu::bind,
    mode::{Layout, RenderCtx, begin_pass},
    overlay::draw_labels,
    palette::{PALETTE_STEPS, Table},
    post::{Look, Post},
    sound::{RIPPLES, Swing, WAVES, Wave},
};

/// Wie `Globals` in `shaders/common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    scale: f32,
    time: f32,
    bands: [f32; 4],
    hits: [f32; 4],
    stereo: [f32; 4],
    dt: f32,
    unused: f32,
    grid: [f32; 2],
    db: [f32; 4],
    mood: [f32; 4],
    force: [f32; 4],
    since: [f32; 4],
    pulse: [f32; 4],
    character: [f32; 4],
    tint: [f32; 4],
    body: [f32; 4],
    lead: [f32; 4],
    waves: [Wave; WAVES],
    swings: [Swing; WAVES],
}

/// Was die Modi beim Anlegen brauchen.
pub struct Setup<'a> {
    pub gpu: &'a Gpu,
    pub globals: &'a wgpu::BindGroupLayout,
}

/// Ein Modus im Bild. Zwei davon ergeben eine Überblendung.
pub struct Layer<'a> {
    pub mode: &'a mut dyn Mode,
    pub params: &'a [f32],
    pub palette: &'a Table,
}

/// Gemeinsame Werte mit eigener Palette, damit beim Überblenden beide Modi ihre Farben behalten.
struct Slot {
    palette: wgpu::Texture,
    group: wgpu::BindGroup,
    shown: Option<Table>,
}

/// So viele Sekunden hat ein Modus, um sich bei einem neuen Cover neu zusammenzusetzen.
const ASSEMBLE: f32 = 3.0;

pub struct Renderer {
    globals: wgpu::Buffer,
    spectrum: wgpu::Buffer,
    ripples: wgpu::Texture,
    layout: wgpu::BindGroupLayout,
    slots: [Slot; 2],
    artwork: Artwork,
    /// 1 bei einem neuen Cover, fällt in [`ASSEMBLE`] Sekunden auf 0.
    fresh: f32,
    post: Post,
    pub overlay: Overlay,
    /// Stärke des Glühens, 0 bis etwa 2.
    pub bloom: f32,
    /// Stärke des Covers im Hintergrund, 0 bis 1.
    pub backdrop: f32,
    /// Nur das Leuchtende zeigen, der Rest bleibt durchsichtig. Für den Desktop, mit der Stärke von 0 bis 1.
    pub see_through: Option<f32>,
    /// So stark dunkelt die Szene den Desktop hinter sich ab, 0 bis 1.
    pub shade: f32,
}

impl Renderer {
    pub fn new(gpu: &Gpu, output: Output) -> Self {
        let globals = gpu.uniform_buffer("Gemeinsame Werte", size_of::<Globals>());
        let spectrum =
            gpu.buffer("Spektrum", 2 * SPECTRUM_BINS * size_of::<[f32; 2]>(), wgpu::BufferUsages::STORAGE);
        let all = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let layout = gpu.layout(
            "Gemeinsame Werte",
            &[
                (all, bind::UNIFORM),
                (all, bind::STORAGE),
                (all, bind::TEXTURE),
                (all, bind::SAMPLER),
                (all, bind::TEXTURE),
                (all, bind::TEXTURE),
            ],
        );
        let artwork = Artwork::new(gpu);
        let table = |label, size, format| {
            gpu.texture(
                label,
                size,
                1,
                format,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            )
        };
        let ripples = table("Anschläge", [RIPPLES as u32, 1], wgpu::TextureFormat::Rgba16Float);
        let slots = [(); 2].map(|()| {
            let palette = table("Palette", [PALETTE_STEPS as u32, 2], wgpu::TextureFormat::Rgba16Float);
            let group = gpu.bind_group(
                "Gemeinsame Werte",
                &layout,
                &[
                    globals.as_entire_binding(),
                    spectrum.as_entire_binding(),
                    wgpu::BindingResource::TextureView(&palette.create_view(&Default::default())),
                    wgpu::BindingResource::Sampler(&gpu.linear_sampler()),
                    wgpu::BindingResource::TextureView(&artwork.sharp()),
                    wgpu::BindingResource::TextureView(&ripples.create_view(&Default::default())),
                ],
            );
            Slot { palette, group, shown: None }
        });
        Self {
            post: Post::new(gpu, output, artwork.soft()),
            artwork,
            fresh: 0.0,
            overlay: Overlay::new(gpu),
            bloom: 0.8,
            backdrop: 0.5,
            see_through: None,
            shade: 0.6,
            globals,
            spectrum,
            ripples,
            layout,
            slots,
        }
    }

    pub fn setup<'a>(&'a self, gpu: &'a Gpu) -> Setup<'a> {
        Setup { gpu, globals: &self.layout }
    }

    pub fn set_output(&mut self, gpu: &Gpu, output: Output) {
        self.post.set_output(gpu, output);
    }

    /// Neues Albumcover. Es blendet weich ein, außer `at_once` ist gesetzt.
    pub fn set_cover(&mut self, image: Option<&Image>, at_once: bool) {
        self.artwork.set(image);
        self.fresh = 1.0;
        if at_once {
            self.artwork.finish();
            self.fresh = 0.0;
        }
    }

    pub fn refresh_shaders(&mut self, gpu: &Gpu) -> Option<String> {
        self.post.refresh_shaders(gpu)
    }

    /// Zeichnet ein Bild nach `target`. `mix` ist das Gewicht des zweiten Modus.
    /// `ui` ist das Ergebnis eines egui-Durchlaufs mit [`Overlay::context`].
    #[expect(clippy::too_many_arguments, reason = "ein Bild braucht genau diese Angaben")]
    pub fn render(
        &mut self,
        gpu: &Gpu,
        size: [u32; 2],
        target: &wgpu::TextureView,
        layers: &mut [Layer],
        mix: f32,
        visual: &Visual,
        dt: f32,
        ui: Option<egui::FullOutput>,
    ) {
        self.overlay.resize(gpu, size);
        self.post.resize(gpu, size, self.overlay.view());
        let layout = Layout::new(size);
        self.upload(gpu, layout, visual, dt);
        self.artwork.advance(gpu, dt);
        self.fresh = (self.fresh - dt / ASSEMBLE).max(0.0);

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        gpu.mark(&mut encoder, "Anfang");
        for (i, layer) in layers.iter_mut().take(2).enumerate() {
            self.slots[i].show(gpu, layer.palette);
            let scene = self.post.scene(i);
            drop(begin_pass(&mut encoder, scene, wgpu::LoadOp::Clear(wgpu::Color::BLACK)));
            layer.mode.render(&mut RenderCtx {
                gpu,
                encoder: &mut encoder,
                scene,
                globals: &self.slots[i].group,
                visual,
                params: layer.params,
                layout,
                dt,
            });
            gpu.mark(&mut encoder, "zeichnen");
        }
        let (glow, stage) = match layers {
            [old, new, ..] => {
                self.post.cross_fade(&mut encoder, mix);
                let between = |old: f32, new: f32| old + (new - old) * mix;
                (between(old.mode.glow(), new.mode.glow()), between(old.mode.stage(), new.mode.stage()))
            }
            [only] => (only.mode.glow(), only.mode.stage()),
            [] => (0.0, 0.0),
        };
        let mood = &visual.mood;
        let look = Look {
            bloom: self.bloom * glow * (1.0 + 0.6 * mood.drop),
            backdrop: if self.see_through.is_some() {
                0.0
            } else {
                self.backdrop * stage * visual.presence * (0.35 + 0.65 * mood.energy + mood.drop)
            },
            punch: 0.06 * stage * mood.drop,
            turn: 0.12 * mood.flow,
            see_through: self.see_through,
            shade: self.shade,
            dt,
        };
        let has_ui = ui.is_some();
        if let Some(ui) = ui {
            self.overlay.paint(gpu, &mut encoder, ui);
        }
        self.post.finish(gpu, &mut encoder, target, &look, has_ui);
        gpu.queue.submit([encoder.finish()]);
    }

    /// egui-Durchlauf, der nur Beschriftung zeichnet. Für Bilder ohne Fenster.
    pub fn label_pass(&self, size: [u32; 2], labels: &[Label], alpha: f32) -> egui::FullOutput {
        self.overlay.context.run_pass(Overlay::headless_input(size), |context| {
            draw_labels(context, labels, Layout::new(size), alpha);
        })
    }

    fn upload(&self, gpu: &Gpu, layout: Layout, visual: &Visual, dt: f32) {
        let [bass, mid, high] = visual.bands;
        let [low_hit, mid_hit, high_hit] = visual.hits;
        let [left, right] = visual.levels;
        let (character, lead) = (visual.sound.character, visual.sound.lead);
        let (swings, swinging) = visual.sound.swings();
        let globals = Globals {
            size: layout.size,
            scale: layout.scale,
            time: visual.time as f32,
            bands: [bass, mid, high, left.max(right)],
            hits: [low_hit, mid_hit, high_hit, visual.presence],
            stereo: [visual.width, visual.correlation, left, right],
            dt,
            unused: 0.0,
            grid: layout.grid().map(|side| side as f32),
            db: [visual.reference_db(), visual.settings.range_db, visual.settings.tilt_db, visual.age],
            mood: [visual.mood.energy, visual.mood.drop, visual.mood.flow, self.fresh],
            force: [visual.force[0], visual.force[1], visual.force[2], 0.0],
            since: [visual.since[0], visual.since[1], visual.since[2], 0.0],
            pulse: [visual.pulse[0], visual.pulse[1], visual.pulse[2], 0.0],
            character: [character.bright, character.busy.min(1.0), character.wide, character.rich],
            tint: [visual.sound.tint, swinging as f32, 0.0, 0.0],
            body: [visual.sound.heave(), visual.sound.full(), visual.sound.strikes()[2], 0.0],
            lead: [lead.height(), lead.level(), lead.syllable, lead.pan],
            waves: visual.sound.waves(),
            swings,
        };
        gpu.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let spectrum = [&visual.spectrum, &visual.calm].map(|values| -> [[f32; 2]; SPECTRUM_BINS] {
            std::array::from_fn(|bin| [values[0][bin], values[1][bin]])
        });
        gpu.queue.write_buffer(&self.spectrum, 0, bytemuck::cast_slice(&spectrum));
        let ripples = visual
            .sound
            .ripples(visual.pulse)
            .map(|it| it.map(|value| half_from_f32(value * visual.presence)));
        write_rows(gpu, &self.ripples, bytemuck::cast_slice(&ripples));
    }
}

/// Füllt eine Textur mit den Zeilen in `bytes`.
fn write_rows(gpu: &Gpu, texture: &wgpu::Texture, bytes: &[u8]) {
    let layout = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(bytes.len() as u32 / texture.height()),
        rows_per_image: None,
    };
    gpu.queue.write_texture(texture.as_image_copy(), bytes, layout, texture.size());
}

impl Slot {
    /// Lädt die Palette nur hoch, wenn sie sich geändert hat.
    fn show(&mut self, gpu: &Gpu, table: &Table) {
        if self.shown.as_ref() == Some(table) {
            return;
        }
        // Oben der Verlauf, darunter die Farben von Bass bis Höhen.
        let rows = table.colors().iter().copied().chain(table.band_gradient());
        let texels: Vec<[u16; 4]> = rows.map(|c| c.map(half_from_f32)).collect();
        write_rows(gpu, &self.palette, bytemuck::cast_slice(&texels));
        self.shown = Some(table.clone());
    }
}

/// Wandelt in 16-Bit-Gleitkomma, abgerundet. Für nichtnegative Farbwerte unter 65504.
pub(crate) fn half_from_f32(value: f32) -> u16 {
    let bits = value.max(0.0).to_bits();
    let exponent = (bits >> 23) as i32 - 127 + 15;
    match exponent {
        // Kleiner als etwa 0,00006: für Farben praktisch schwarz.
        ..=0 => 0,
        1..=30 => ((exponent as u32) << 10 | (bits >> 13) & 0x3ff) as u16,
        _ => 0x7bff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_are_correct() {
        for (value, bits) in [(0.0, 0), (1.0, 0x3c00), (0.5, 0x3800), (2.6, 0x4133), (1e9, 0x7bff), (-1.0, 0)]
        {
            assert_eq!(half_from_f32(value), bits, "{value}");
        }
    }
}
