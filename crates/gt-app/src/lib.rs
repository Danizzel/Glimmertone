//! Der Visualizer als Bibliothek, damit gt-tools ohne Fenster rendern kann.
//!
//! Weg eines Bildes: `FeatureFrame` → [`Visual`] (Pegelanpassung, Glättung) → [`Mode`] zeichnet linear in ein
//! HDR-Bild → [`Renderer`] legt Glühen, Tonemapping und Beschriftung darüber und schreibt SDR, scRGB oder HDR10.

mod app;
mod artwork;
pub mod cover;
mod gpu;
pub mod melody;
pub mod mode;
pub mod modes;
pub mod mood;
mod offscreen;
mod overlay;
pub mod palette;
mod post;
mod renderer;
mod shader;
pub mod sound;
pub mod visual;

pub use app::{Options, run};
pub use gpu::Gpu;
pub use mode::{Label, Layout, Mode, ModeInfo, Param};
pub use offscreen::Offscreen;
pub use overlay::Overlay;
pub use post::{Output, OutputKind};
pub use renderer::{Layer, Renderer, Setup};
pub use visual::Visual;
pub use wgpu::{Backends, TextureFormat};
