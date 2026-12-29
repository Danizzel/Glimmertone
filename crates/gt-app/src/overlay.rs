//! Beschriftung und Menü. egui zeichnet in ein eigenes Bild, die Ausgabe legt es über den Modus.

use std::sync::LazyLock;

use crate::{Gpu, Label, mode::Layout, mode::begin_pass};

/// egui mischt im sRGB-Raum, daher ein Format ohne automatische Umrechnung.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Eigene Farbe für Gewähltes und Hervorgehobenes.
const ACCENT: egui::Color32 = egui::Color32::from_rgb(255, 155, 69);
/// Farbe für Gewähltes, solange das Cover nichts anderes vorgibt.
pub(crate) fn accent(context: &egui::Context) -> egui::Color32 {
    context.data(|data| data.get_temp(egui::Id::NULL)).unwrap_or(ACCENT)
}

/// `None` stellt die eigene Farbe wieder her.
pub(crate) fn set_accent(context: &egui::Context, rgb: Option<u32>) {
    let color = rgb.map_or(ACCENT, |rgb| {
        let [_, r, g, b] = rgb.to_be_bytes();
        egui::Color32::from_rgb(r, g, b)
    });
    context.data_mut(|data| data.insert_temp(egui::Id::NULL, color));
    context.all_styles_mut(|style| style.visuals.selection.bg_fill = color.gamma_multiply(0.85));
}

/// Halbfette Schrift, für Titel und Überschriften.
pub static SEMIBOLD: LazyLock<egui::FontFamily> = LazyLock::new(|| egui::FontFamily::Name("Halbfett".into()));
/// Normale Schriftgröße bei 1080 Zeilen.
const LABEL_SIZE: f32 = 17.0;

pub struct Overlay {
    pub context: egui::Context,
    renderer: egui_wgpu::Renderer,
    view: wgpu::TextureView,
    size: [u32; 2],
}

impl Overlay {
    pub fn new(gpu: &Gpu) -> Self {
        let context = egui::Context::default();
        context.set_fonts(fonts());
        context.set_theme(egui::Theme::Dark);
        context.all_styles_mut(style);
        let renderer = egui_wgpu::Renderer::new(&gpu.device, FORMAT, Default::default());
        Self { context, renderer, view: target(gpu, [1, 1]), size: [1, 1] }
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub(crate) fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        if self.size != size {
            (self.size, self.view) = (size, target(gpu, size));
        }
    }

    /// Eingabe ohne Fenster, etwa für Bilder.
    pub fn headless_input(size: [u32; 2]) -> egui::RawInput {
        let size = egui::vec2(size[0] as f32, size[1] as f32);
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        }
    }

    /// Zeichnet das Ergebnis eines egui-Durchlaufs in das eigene Bild.
    pub(crate) fn paint(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        mut output: egui::FullOutput,
    ) {
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        let free = std::mem::take(&mut output.textures_delta.free);
        // egui prüft, dass niemand Texturänderungen vergisst.
        output.textures_delta.clear();
        let jobs = self.context.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.size,
            pixels_per_point: output.pixels_per_point,
        };
        let extra = self.renderer.update_buffers(&gpu.device, &gpu.queue, encoder, &jobs, &screen);
        debug_assert!(extra.is_empty(), "eigene egui-Callbacks gibt es nicht");
        let mut pass =
            begin_pass(encoder, &self.view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)).forget_lifetime();
        self.renderer.render(&mut pass, &jobs, &screen);
        drop(pass);
        for id in &free {
            self.renderer.free_texture(id);
        }
    }
}

fn target(gpu: &Gpu, size: [u32; 2]) -> wgpu::TextureView {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    gpu.texture("Beschriftung", size, 1, FORMAT, usage).create_view(&Default::default())
}

/// Ruhige Flächen mit runden Ecken, passend zur Leiste.
fn style(style: &mut egui::Style) {
    use egui::{Color32, CornerRadius, Stroke, TextStyle};
    for (text, size) in [(TextStyle::Body, 14.5), (TextStyle::Button, 14.5), (TextStyle::Small, 12.5)] {
        style.text_styles.insert(text, egui::FontId::proportional(size));
    }
    // Deutsche Zahlen mit Komma.
    style.number_formatter = egui::style::NumberFormatter::new(|value, decimals| {
        egui::emath::format_with_decimals_in_range(value, decimals).replace('.', ",")
    });
    let spacing = &mut style.spacing;
    spacing.icon_width = 18.0;
    spacing.icon_width_inner = 11.0;
    spacing.item_spacing = egui::vec2(9.0, 8.0);
    spacing.button_padding = egui::vec2(12.0, 6.0);
    spacing.interact_size.y = 28.0;
    spacing.slider_rail_height = 5.0;
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(Color32::from_rgb(242, 239, 236));
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.85);
    visuals.slider_trailing_fill = true;
    visuals.window_fill = Color32::from_rgb(24, 22, 25);
    visuals.window_stroke = Stroke::NONE;
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = Color32::from_rgb(12, 11, 13);
    let widgets = &mut visuals.widgets;
    for (widget, light) in [
        (&mut widgets.inactive, 20),
        (&mut widgets.hovered, 42),
        (&mut widgets.active, 62),
        (&mut widgets.open, 30),
    ] {
        widget.corner_radius = CornerRadius::same(8);
        widget.weak_bg_fill = Color32::from_white_alpha(light);
        widget.bg_stroke = Stroke::NONE;
        widget.expansion = 0.0;
    }
}

/// Segoe UI von Windows, sonst die Schrift von egui.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let folder = std::path::Path::new(&windows).join("Fonts");
    let mut load = |file: &str, name: &str| {
        let data = std::fs::read(folder.join(file)).ok()?;
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(data)));
        Some(name.to_owned())
    };
    let (regular, semibold) = (load("segoeui.ttf", "Segoe UI"), load("seguisb.ttf", "Segoe UI Semibold"));
    let normal = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    normal.splice(0..0, regular);
    // Fehlt die halbfette Schrift, dient die normale. Unbekannte Familien wären in egui ein Absturz.
    let strong = semibold.into_iter().chain(normal.iter().cloned()).collect();
    fonts.families.insert(SEMIBOLD.clone(), strong);
    fonts
}

/// `points` sind egui-Punkte je Pixel.
pub(crate) fn font(label: &Label, layout: Layout, points: f32) -> egui::FontId {
    egui::FontId::proportional(LABEL_SIZE * label.size * layout.scale.max(0.6) * points)
}

/// Zeichnet Beschriftungen mit der Deckkraft `alpha`.
pub(crate) fn draw_labels(context: &egui::Context, labels: &[Label], layout: Layout, alpha: f32) {
    let painter = context.layer_painter(egui::LayerId::background());
    let points = 1.0 / context.pixels_per_point();
    for label in labels {
        let pos = egui::pos2(label.pos[0] * points, label.pos[1] * points);
        let font = font(label, layout, points);
        // Dunkler Schatten, damit der Text auch über hellen Stellen lesbar bleibt.
        let shadow = egui::Color32::from_black_alpha((alpha * 170.0) as u8);
        let offset = egui::vec2(1.0, 1.0) * layout.scale.max(0.6) * points;
        painter.text(pos + offset, label.align, &label.text, font.clone(), shadow);
        painter.text(
            pos,
            label.align,
            &label.text,
            font,
            egui::Color32::from_white_alpha((alpha * 205.0) as u8),
        );
    }
}
