//! Ton rein, Merkmale raus. Reine Berechnung ohne Windows-Aufrufe.
//!
//! Der [`Analyzer`] halbiert hohe Abtastraten auf 44,1 oder 48 kHz, legt die letzten 0,4 s in eine
//! [`History`] und ruft für jeden Hop nacheinander die Teile auf. Jeder Teil hat dieselbe Form:
//! `new(rate)`, `reset()` und `process(&Hop, &mut FeatureFrame)` und füllt nur seine eigenen Felder.

mod analyzer;
mod bands;
mod decimate;
mod history;
pub mod levels;
pub mod rhythm;
pub mod scope;
pub mod spectrum;
pub mod wave;

pub use analyzer::{Analyzer, SourceFormat, UnsupportedRate};
pub use history::{History, Hop};
