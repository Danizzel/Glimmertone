//! `FeatureFrame` und Konstanten. Einzige Definition im ganzen Projekt.
//!
//! Ein Frame enthält nur fertige Merkmale, nie rohes Audio (docs/AUFBAU.md, Datengrenze).

mod frame;
pub mod scale;

pub use frame::*;
