mod common;

use common::{analyze_with, analyzer};
use gt_core::{BANDS, BASS, FeatureFrame, MID};
use gt_signals::{Style, Truth, song, tone, wide_noise};

/// Sample-Startposition des aktuell analysierten Signals (da `sample_pos` über `reset` weiterläuft).
fn signal_base(frames: &[FeatureFrame]) -> u64 {
    frames[0].sample_pos - u64::from(frames[0].hop)
}

/// Hop-Ende in Sekunden seit Beginn des aktuellen Signals.
fn rel_time(frame: &FeatureFrame, base: u64) -> f64 {
    (frame.sample_pos - base) as f64 / f64::from(frame.sample_rate)
}

/// Berechnet die bekannten Bass-Einsätze aus `songs.rs` (zusätzlich zu den Kicks) für die Fehlalarm-Prüfung.
fn expected_bass_events(style: Style, truth: &Truth) -> Vec<f64> {
    let beat = 60.0 / truth.bpm;
    let mut events = truth.kicks.clone();
    for &db in &truth.downbeats {
        match style {
            Style::Electronic => {
                for i in 0..4 {
                    events.push(db + (f64::from(i) + 0.5) * beat);
                }
            }
            Style::HipHop => {
                events.push(db);
                events.push(db + 2.5 * beat);
            }
            Style::Rock => {
                for i in 0..8 {
                    events.push(db + f64::from(i) * 0.5 * beat);
                }
            }
            _ => {}
        }
    }
    events
}

#[test]
fn onsets_hit_kicks_snares_and_stay_clean() {
    let mut errors = Vec::new();
    for rate in [44_100u32, 48_000] {
        let mut analysis = analyzer(rate);
        for style in [Style::Electronic, Style::Rock, Style::HipHop] {
            let built = song(style, rate, 16.0);
            let frames = analyze_with(&mut analysis, &built.audio);
            let base = signal_base(&frames);

            for b in 0..BANDS {
                for pair in frames.windows(2) {
                    if !(0.0..=1.0).contains(&pair[0].onset[b]) {
                        errors.push(format!("{style:?}@{rate} Band {b}: onset außerhalb [0,1]"));
                        break;
                    }
                    if pair[0].onset[b] > 0.0 && pair[1].onset[b] > 0.0 {
                        errors.push(format!("{style:?}@{rate} Band {b}: zwei aufeinanderfolgende Anschläge"));
                        break;
                    }
                }
            }

            let onset_times = |band: usize| -> Vec<f64> {
                frames.iter().filter(|f| f.onset[band] > 0.0).map(|f| rel_time(f, base)).collect()
            };
            let onset_pos_times = |band: usize| -> Vec<f64> {
                frames
                    .iter()
                    .filter(|f| f.onset[band] > 0.0)
                    .map(|f| f.onset_pos[band].saturating_sub(base) as f64 / f64::from(f.sample_rate))
                    .collect()
            };

            let bass_frame_t = onset_times(BASS);
            let bass_pos_t = onset_pos_times(BASS);
            let mid_frame_t = onset_times(MID);
            let mid_pos_t = onset_pos_times(MID);

            let recall = |truth_t: &[f64], det: &[f64]| -> f64 {
                let valid: Vec<f64> = truth_t.iter().copied().filter(|&t| t < 15.8).collect();
                let hits = valid.iter().filter(|&&t| det.iter().any(|&d| (d - t).abs() <= 0.030)).count();
                hits as f64 / valid.len() as f64
            };

            let kick_rec_frame = recall(&built.truth.kicks, &bass_frame_t);
            let kick_rec_pos = recall(&built.truth.kicks, &bass_pos_t);
            let snare_rec_frame = recall(&built.truth.snares, &mid_frame_t);
            let snare_rec_pos = recall(&built.truth.snares, &mid_pos_t);

            let bass_truth = expected_bass_events(style, &built.truth);
            let false_bass =
                bass_pos_t.iter().filter(|&&d| !bass_truth.iter().any(|&t| (d - t).abs() <= 0.035)).count();
            let fp_rate =
                if bass_pos_t.is_empty() { 0.0 } else { false_bass as f64 / bass_pos_t.len() as f64 };

            println!(
                "ONSET {:11}@{rate} | kick_rec={:.1}% (pos {:.1}%) snare_rec={:.1}% (pos {:.1}%) bass_fp={:.1}% ({false_bass}/{})",
                style.name(),
                kick_rec_frame * 100.0,
                kick_rec_pos * 100.0,
                snare_rec_frame * 100.0,
                snare_rec_pos * 100.0,
                fp_rate * 100.0,
                bass_pos_t.len(),
            );

            if kick_rec_frame < 0.90 || kick_rec_pos < 0.90 {
                errors.push(format!(
                    "{style:?}@{rate}: Kick-Treffer {:.1}% / pos {:.1}% < 90%",
                    kick_rec_frame * 100.0,
                    kick_rec_pos * 100.0
                ));
            }
            if snare_rec_frame < 0.90 || snare_rec_pos < 0.90 {
                errors.push(format!(
                    "{style:?}@{rate}: Snare-Treffer {:.1}% / pos {:.1}% < 90%",
                    snare_rec_frame * 100.0,
                    snare_rec_pos * 100.0
                ));
            }
            if fp_rate > 0.15 {
                errors.push(format!(
                    "{style:?}@{rate}: Bass-Fehlalarme {:.1}% ({false_bass}/{}) > 15%",
                    fp_rate * 100.0,
                    bass_pos_t.len()
                ));
            }
        }

        for hz in [110.0, 440.0, 3_500.0] {
            let frames = analyze_with(&mut analysis, &tone(rate, hz, 0.5, 0.0, 4.0));
            let base = signal_base(&frames);
            let mut details = Vec::new();
            for f in &frames {
                for b in 0..BANDS {
                    if f.onset[b] > 0.0 {
                        details.push(format!("b={b}@{:.3}s({:.2})", rel_time(f, base), f.onset[b]));
                    }
                }
            }
            let total_onsets = details.len();
            let late_onsets: usize = frames
                .iter()
                .filter(|f| rel_time(f, base) > 0.15)
                .map(|f| f.onset.iter().filter(|&&v| v > 0.0).count())
                .sum();
            println!("TONE {hz:6.1}Hz@{rate} | total_onsets={total_onsets} late={late_onsets} {details:?}");
            if total_onsets != 1 || late_onsets != 0 {
                errors.push(format!(
                    "Einzelton {hz} Hz@{rate}: {total_onsets} Anschläge (spät: {late_onsets}), erwartet 1"
                ));
            }
        }

        let noise_frames = analyze_with(&mut analysis, &wide_noise(rate, 0.4, 6.0));
        let base = signal_base(&noise_frames);
        let mut noise_by_band = [0usize; BANDS];
        for f in noise_frames.iter().filter(|f| rel_time(f, base) > 0.6) {
            for b in 0..BANDS {
                if f.onset[b] > 0.0 {
                    noise_by_band[b] += 1;
                }
            }
        }
        let noise_late: usize = noise_by_band.iter().sum();
        println!("NOISE@{rate} | late_onsets={noise_late} by_band={noise_by_band:?}");
        if noise_late != 0 {
            errors.push(format!("Rauschen@{rate}: {noise_late} späte Anschläge"));
        }
    }
    assert!(errors.is_empty(), "Fehler in Anschlag-Tests:\n{}", errors.join("\n"));
}

#[test]
fn reset_restores_fresh_state() {
    let song_a = song(Style::Electronic, 48_000, 10.0).audio;
    let song_b = song(Style::Waltz, 48_000, 12.0).audio;

    let mut fresh = analyzer(48_000);
    let expected = analyze_with(&mut fresh, &song_b);

    let mut reused = analyzer(48_000);
    let _ = analyze_with(&mut reused, &song_a);
    let actual = analyze_with(&mut reused, &song_b);

    assert_eq!(expected.len(), actual.len());
    let sample_shift = actual[0].sample_pos - expected[0].sample_pos;
    for (i, (e, a)) in expected.iter().zip(&actual).enumerate() {
        assert_eq!(e.onset, a.onset, "Frame {i}: onset weicht ab");
        for b in 0..BANDS {
            if e.onset_pos[b] == 0 {
                assert_eq!(a.onset_pos[b], 0, "Frame {i} Band {b}: onset_pos nicht zurückgesetzt");
            } else {
                assert_eq!(
                    a.onset_pos[b],
                    e.onset_pos[b] + sample_shift,
                    "Frame {i} Band {b}: onset_pos weicht ab"
                );
            }
        }
    }
}
