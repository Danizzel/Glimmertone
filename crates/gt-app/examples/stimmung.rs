//! Zeigt für Musikdateien, was als ruhig, voll und als Einsatz gilt. Eingabe: f32, stereo, 48 kHz, ohne Kopf.
//! Schreibt je Datei eine Tabelle `<name>.mood.csv` mit Zeit, drei Pegeln, Energie und Einsatz.

use std::path::Path;

use gt_analysis::{Analyzer, SourceFormat};

const RATE: u32 = 48_000;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for file in std::env::args().skip(1) {
        let bytes = std::fs::read(&file)?;
        let mut values = bytes.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes));
        let samples: Vec<[f32; 2]> = std::iter::from_fn(|| Some([values.next()?, values.next()?])).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 })?;
        let mut visual = gt_app::Visual::default();
        let mut table = String::new();
        analyzer.push(&samples, 0, |frame| {
            let before = visual.mood.drop;
            visual.feed(frame);
            let started = visual.mood.drop > before;
            visual.advance(frame.hop as f32 / RATE as f32, 0.0);
            if started || frame.frame_index % 20 == 0 {
                let time = frame.sample_pos as f64 / f64::from(RATE);
                let [bass, mid, high] = frame.band_rms_db;
                let (energy, started) = (visual.mood.energy, u8::from(started));
                table += &format!("{time:.2},{bass:.1},{mid:.1},{high:.1},{energy:.3},{started}\n");
            }
        });
        std::fs::write(Path::new(&file).with_extension("mood.csv"), table)?;
    }
    Ok(())
}
