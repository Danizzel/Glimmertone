//! Rechenzeit und Verzögerung der ganzen Analyse. Aussagekräftig nur mit `--release`.

use std::time::Instant;

use gt_analysis::{Analyzer, SourceFormat};
use gt_core::{BASS, FeatureFrame, HIGH, HOP, MID};
use gt_signals::{Style, song, tone};

fn samples(audio: &gt_signals::Stereo) -> Vec<[f32; 2]> {
    audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect()
}

fn frames(rate: u32, input: &[[f32; 2]]) -> Vec<FeatureFrame> {
    let mut frames = Vec::new();
    let mut analyzer = Analyzer::new(SourceFormat { rate, channels: 2, bits: 32 }).unwrap();
    analyzer.push(input, 0, |frame| frames.push(*frame));
    frames
}

#[test]
#[ignore = "Messung, mit --release --nocapture"]
fn one_core_stays_mostly_free() {
    for rate in [44_100, 48_000, 96_000, 192_000] {
        let input = samples(&song(Style::Electronic, rate, 12.0).audio);
        let mut analyzer = Analyzer::new(SourceFormat { rate, channels: 2, bits: 32 }).unwrap();
        let hop = HOP * (rate as usize / 44_100).next_power_of_two();
        let mut times: Vec<f64> = input
            .chunks_exact(hop)
            .map(|packet| {
                let started = Instant::now();
                analyzer.push(packet, 0, |_| {});
                started.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let budget = 1e6 * hop as f64 / f64::from(rate);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{rate:>6} Hz: {mean:>5.0} µs je Schritt, 99 % unter {:>5.0} µs, {:.1} % eines Kerns",
            times[times.len() * 99 / 100],
            100.0 * mean / budget
        );
        assert!(mean / budget < 0.10);
    }
}

/// Vom Ereignis im Ton bis zum Ende des Schritts, der es meldet.
#[test]
#[ignore = "Messung, mit --release --nocapture"]
fn every_feature_is_quick() {
    let song = song(Style::Rock, 48_000, 20.0);
    let analyzed = frames(48_000, &samples(&song.audio));
    for (name, band, truth) in [
        ("Anschlag tief", BASS, &song.truth.kicks),
        ("Anschlag mittel", MID, &song.truth.snares),
        ("Anschlag hoch", HIGH, &song.truth.hats),
    ] {
        let mut delays: Vec<f64> = truth
            .iter()
            .filter_map(|at| {
                let seconds = |f: &FeatureFrame| f.sample_pos as f64 / 48_000.0;
                let hit = analyzed.iter().find(|f| f.onset[band] > 0.0 && seconds(f) > *at)?;
                Some(1e3 * (seconds(hit) - at)).filter(|delay| *delay < 80.0)
            })
            .collect();
        delays.sort_by(f64::total_cmp);
        println!(
            "{name}: Median {:.0} ms, 95 % unter {:.0} ms",
            delays[delays.len() / 2],
            delays[delays.len() * 95 / 100]
        );
    }
    // Ein Ton setzt nach 1 s ein. Wann ist er im Spektrum bis auf 6 dB da?
    for hz in [55.0, 110.0, 440.0, 1_760.0, 7_040.0] {
        let mut audio = gt_signals::Stereo::silence(48_000, 1.0);
        audio.append(&tone(48_000, hz, 0.5, 0.0, 1.0));
        let bin = gt_core::scale::hz_to_nearest_bin(hz as f32).unwrap();
        let analyzed = frames(48_000, &samples(&audio));
        let full = analyzed.last().unwrap().spectrum[0][bin];
        let seen = analyzed.iter().find(|f| f.spectrum[0][bin] + 15 >= full).unwrap();
        let level = analyzed.iter().find(|f| f.rms_db[0] > -12.0).unwrap();
        let delay = |f: &FeatureFrame| 1e3 * (f.sample_pos as f64 / 48_000.0 - 1.0);
        println!(
            "Ton {hz:>5} Hz: im Spektrum nach {:>3.0} ms, im Pegel nach {:.0} ms",
            delay(seen),
            delay(level)
        );
    }
}
