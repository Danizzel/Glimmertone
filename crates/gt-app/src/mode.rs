//! Schnittstelle für die Modi.

use crate::{Gpu, Visual};

pub struct ModeInfo {
    /// Fester Name für Dateien und Befehle.
    pub id: &'static str,
    pub name: &'static str,
    /// Ein Satz: Was zeigt der Modus, was bedeutet die Farbe?
    pub description: &'static str,
}

/// Regler eines Modus. Im Shader steht der Wert als `p.<key>` bereit.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub key: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Einheit zur Anzeige, etwa „s" oder „dB".
    pub unit: &'static str,
}

pub fn defaults(params: &[Param]) -> Vec<f32> {
    params.iter().map(|param| param.default).collect()
}

/// Text im Bild, Lage in Pixeln.
#[derive(Clone, Debug)]
pub struct Label {
    pub pos: [f32; 2],
    pub text: String,
    pub align: egui::Align2,
    /// Größe relativ zur normalen Beschriftung.
    pub size: f32,
}

/// Maße des Bildes, für Beschriftung und Ablesen.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub size: [f32; 2],
    /// Pixel je Einheit: 1 bei 1080 Zeilen.
    pub scale: f32,
}

impl Layout {
    pub fn new(size: [u32; 2]) -> Self {
        let size = size.map(|v| v as f32);
        Self { size, scale: size[0].min(size[1] * 16.0 / 9.0) / 1_920.0 }
    }

    /// In so viele Pixel wird Lichtstaub gezählt. Mehr als 6 Millionen sähe man nicht, der Speicher wüchse aber weiter.
    pub(crate) fn grid(self) -> [u32; 2] {
        let [width, height] = self.size;
        let shrink = (6e6 / (width * height).max(1.0)).sqrt().min(1.0);
        [width, height].map(|side| (side * shrink).floor().max(1.0) as u32)
    }
}

/// Was ein Modus zum Zeichnen braucht.
pub struct RenderCtx<'a> {
    pub gpu: &'a Gpu,
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Lineares HDR-Bild, schon geleert. 1.0 ist das Weiß des Desktops, mehr leuchtet in HDR heller.
    pub scene: &'a wgpu::TextureView,
    /// Gemeinsame Werte, Spektrum und Palette, siehe `shaders/common.wgsl`.
    pub globals: &'a wgpu::BindGroup,
    pub visual: &'a Visual,
    pub params: &'a [f32],
    pub layout: Layout,
    pub dt: f32,
}

impl RenderCtx<'_> {
    /// Durchgang auf das HDR-Bild, der das Vorhandene behält.
    pub fn pass(&mut self) -> wgpu::RenderPass<'_> {
        let mut pass = begin_pass(self.encoder, self.scene, wgpu::LoadOp::Load);
        pass.set_bind_group(0, self.globals, &[]);
        pass
    }

    /// Rechnung vor dem Zeichnen.
    pub fn compute(&mut self) -> wgpu::ComputePass<'_> {
        let mut pass = self.encoder.begin_compute_pass(&Default::default());
        pass.set_bind_group(0, self.globals, &[]);
        pass
    }

    /// Füllt das ganze Bild mit einer linearen Farbe.
    pub fn fill(&mut self, [r, g, b]: [f32; 3]) {
        let [r, g, b] = [r, g, b].map(f64::from);
        begin_pass(self.encoder, self.scene, wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }));
    }
}

pub(crate) fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}

pub trait Mode: Send {
    fn info(&self) -> &'static ModeInfo;

    fn params(&self) -> &'static [Param];

    /// Bekommt jeden Analyseschritt genau einmal, auch wenn der Modus gerade nicht zu sehen ist.
    /// Für Modi mit Verlauf. `visual.frame()` ist der neue Schritt, die geglätteten Werte stammen vom letzten Bild.
    fn feed(&mut self, _gpu: &Gpu, _visual: &Visual) {}

    fn render(&mut self, ctx: &mut RenderCtx);

    /// Kennung der Palette, solange der Nutzer keine andere wählt. [`crate::palette::FIXED`] steht für Farben mit
    /// fester Bedeutung, sonst gelten die Farben des Albumcovers.
    fn default_palette(&self) -> &'static str {
        crate::palette::COVER
    }

    /// Wie sehr der Rest des Bildes mitspielt, 0 bis 1: das weiche Cover im Hintergrund und der Stoß, wenn die Musik
    /// einsetzt. Bilder mit Achsen bleiben bei 0, dort muss jeder Punkt an seinem Ort stehen.
    fn stage(&self) -> f32 {
        0.0
    }

    /// Leuchtender Staub ohne Boden und Himmel, der auch durchsichtig auf dem Desktop schweben kann.
    fn floats(&self) -> bool {
        false
    }

    /// Wie stark dieser Modus glüht, malgenommen mit der Einstellung des Nutzers.
    /// Flächige Bilder brauchen weniger, sonst verschwinden Einzelheiten im Schein.
    fn glow(&self) -> f32 {
        1.0
    }

    /// Achsen und Namen für das aktuelle Bild.
    fn labels(&self, _layout: Layout, _params: &[f32], _visual: &Visual) -> Vec<Label> {
        Vec::new()
    }

    /// Was liegt unter der Maus? Etwa „440 Hz · A4 · -12 dB".
    fn read(&self, _pos: [f32; 2], _layout: Layout, _params: &[f32], _visual: &Visual) -> Option<String> {
        None
    }

    /// Ziehen mit gedrückter Maustaste, `by` in Bildanteilen. Verändert die Regler.
    fn drag(&self, _params: &mut [f32], _by: [f32; 2]) {}

    /// Mausrad, positiv ist nach vorn.
    fn wheel(&self, _params: &mut [f32], _steps: f32) {}

    /// Wartet auf Shader, die noch übersetzt werden, lädt geänderte neu und meldet Fehler.
    fn refresh_shaders(&mut self, _gpu: &Gpu) -> Option<String> {
        None
    }
}
