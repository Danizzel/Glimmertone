//! Gemeinsame Helfer der Integrationstests.
#![allow(dead_code)]

use gt_analysis::{Analyzer, SourceFormat};
use gt_core::{FeatureFrame, SPECTRUM_BINS, scale};
use gt_signals::Stereo;

pub fn analyzer(rate: u32) -> Analyzer {
    Analyzer::new(SourceFormat { rate, channels: 2, bits: 32 }).unwrap()
}

/// Schickt ein Signal in üblichen Paketgrößen durch die komplette Analyse.
pub fn analyze(signal: &Stereo) -> Vec<FeatureFrame> {
    analyze_with(&mut analyzer(signal.rate), signal)
}

/// Wie [`analyze`], nutzt aber eine vorhandene Analyse weiter. Das spart bei vielen Signalen Zeit.
pub fn analyze_with(analyzer: &mut Analyzer, signal: &Stereo) -> Vec<FeatureFrame> {
    analyzer.reset();
    let samples: Vec<[f32; 2]> = signal.left.iter().zip(&signal.right).map(|(l, r)| [*l, *r]).collect();
    let mut frames = Vec::new();
    for packet in samples.chunks(480) {
        analyzer.push(packet, 0, |frame| frames.push(*frame));
    }
    frames
}

/// Ende des Hops in Sekunden.
pub fn time(frame: &FeatureFrame) -> f64 {
    frame.sample_pos as f64 / f64::from(frame.sample_rate)
}

/// Spektrum eines Kanals in dB.
pub fn spectrum_db(frame: &FeatureFrame, channel: usize) -> [f32; SPECTRUM_BINS] {
    frame.spectrum[channel].map(scale::u8_to_db)
}

/// Lauteste Stufe eines Kanals.
pub fn loudest_bin(frame: &FeatureFrame, channel: usize) -> usize {
    let spectrum = &frame.spectrum[channel];
    (0..SPECTRUM_BINS).max_by_key(|bin| (spectrum[*bin], std::cmp::Reverse(*bin))).unwrap()
}
