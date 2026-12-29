//! Fensterfläche und Wechsel zwischen SDR und HDR.

use std::sync::Arc;

use winit::{dpi::PhysicalSize, window::Window};

use crate::{Gpu, Output, OutputKind, TextureFormat};

/// Annahme, falls Windows keine Helligkeit meldet.
const FALLBACK_WHITE_NITS: f32 = 200.0;
const FALLBACK_PEAK_NITS: f32 = 600.0;

pub struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub output: Output,
    /// Was der Monitor höchstens kann.
    pub monitor_peak_nits: f32,
}

/// Fläche eines Fensters, noch ohne Grafikkarte. Sie muss im Thread des Fensters entstehen.
pub struct Blank {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    size: PhysicalSize<u32>,
    see_through: bool,
}

impl Screen {
    /// `see_through` lässt den Desktop durchscheinen, wo nichts gezeichnet ist.
    pub fn blank(window: Arc<Window>, see_through: bool) -> Result<Blank, String> {
        let size = window.inner_size();
        let instance = if see_through { Gpu::new_see_through_instance() } else { Gpu::new_instance() };
        let surface = instance.create_surface(window).map_err(|e| format!("Fensterfläche: {e}"))?;
        Ok(Blank { instance, surface, size, see_through })
    }

    /// Sucht die Grafikkarte und richtet die Ausgabe ein. Dauert, geht aber in jedem Thread.
    pub fn open(blank: Blank) -> Result<(Gpu, Self), String> {
        let Blank { instance, surface, size, see_through } = blank;
        let gpu = Gpu::open(instance, Some(&surface))?;
        let format = sdr_format(&surface, &gpu)?;
        let alpha_mode = if see_through {
            let glass = wgpu::CompositeAlphaMode::PreMultiplied;
            let known = surface.get_capabilities(&gpu.adapter).alpha_modes.contains(&glass);
            known.then_some(glass).ok_or("Die Grafikkarte kann keine durchsichtigen Fenster")?
        } else {
            wgpu::CompositeAlphaMode::Auto
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Srgb,
            width: size.width.max(1),
            height: size.height.max(1),
            // Der Monitor gibt den Takt vor, so reißt das Bild nicht.
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode,
            view_formats: vec![],
        };
        let mut screen = Self { surface, config, output: Output::sdr(format), monitor_peak_nits: 0.0 };
        screen.follow_display(&gpu, 1.0)?;
        screen.configure(&gpu);
        Ok((gpu, screen))
    }

    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        if size.contains(&0) || size == self.size() {
            return;
        }
        [self.config.width, self.config.height] = size;
        self.configure(gpu);
    }

    pub fn configure(&self, gpu: &Gpu) {
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Fragt Windows, ob HDR an ist, und stellt die Ausgabe um. Liefert `true` bei einer Änderung.
    /// `peak` ist der gewünschte Anteil an der größten Helligkeit des Monitors.
    pub fn follow_display(&mut self, gpu: &Gpu, peak: f32) -> Result<bool, String> {
        let info = self.surface.display_hdr_info(&gpu.adapter);
        let hdr_on = info.coarse.and_then(|coarse| coarse.high_dynamic_range) == Some(true);
        let output = match self.hdr_choice(gpu).filter(|_| hdr_on) {
            Some((kind, format)) => {
                let positive = |nits: &f32| nits.is_finite() && *nits > 0.0;
                let luminance = info.luminance.unwrap_or_default();
                let white_nits = luminance.sdr_white_nits.filter(positive).unwrap_or(FALLBACK_WHITE_NITS);
                self.monitor_peak_nits = luminance.max_nits.filter(positive).unwrap_or(FALLBACK_PEAK_NITS);
                let room = (self.monitor_peak_nits - white_nits).max(0.0);
                Output { kind, format, white_nits, peak_nits: white_nits + room * peak.clamp(0.0, 1.0) }
            }
            None => {
                self.monitor_peak_nits = 0.0;
                Output::sdr(sdr_format(&self.surface, gpu)?)
            }
        };
        if output == self.output {
            return Ok(false);
        }
        let reconfigure = (output.kind, output.format) != (self.output.kind, self.output.format);
        self.output = output;
        if reconfigure {
            self.config.format = output.format;
            self.config.color_space = match output.kind {
                OutputKind::Sdr => wgpu::SurfaceColorSpace::Srgb,
                OutputKind::ScRgb => wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
                OutputKind::Hdr10 => wgpu::SurfaceColorSpace::Bt2100Pq,
            };
            self.configure(gpu);
        }
        Ok(true)
    }

    /// scRGB zuerst: Windows rechnet intern ohnehin damit. HDR10 ist der Ersatz.
    fn hdr_choice(&self, gpu: &Gpu) -> Option<(OutputKind, TextureFormat)> {
        let capabilities = self.surface.get_capabilities(&gpu.adapter);
        [
            (OutputKind::ScRgb, TextureFormat::Rgba16Float, wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR),
            (OutputKind::Hdr10, TextureFormat::Rgb10a2Unorm, wgpu::SurfaceColorSpaces::BT2100_PQ),
        ]
        .into_iter()
        // Zwei Bit Deckkraft reichen nicht für weiche Ränder.
        .filter(|(kind, ..)| {
            *kind == OutputKind::ScRgb || self.config.alpha_mode == wgpu::CompositeAlphaMode::Auto
        })
        .find(|(_, format, space)| capabilities.color_spaces(*format).contains(*space))
        .map(|(kind, format, _)| (kind, format))
    }

    /// Nächstes Bild oder `None`, wenn gerade keines möglich ist.
    pub fn next_image(&self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture::{Lost, Outdated, Suboptimal, Success};
        match self.surface.get_current_texture() {
            Success(image) | Suboptimal(image) => Some(image),
            Outdated | Lost => {
                self.configure(gpu);
                None
            }
            _ => None,
        }
    }
}

/// 8 Bit ohne automatische sRGB-Umrechnung, die macht der Shader selbst.
fn sdr_format(surface: &wgpu::Surface, gpu: &Gpu) -> Result<TextureFormat, String> {
    let formats = surface.get_capabilities(&gpu.adapter).formats;
    [TextureFormat::Bgra8Unorm, TextureFormat::Rgba8Unorm]
        .into_iter()
        .find(|format| formats.contains(format))
        .ok_or_else(|| "Der Monitor bietet kein passendes Bildformat an".into())
}
