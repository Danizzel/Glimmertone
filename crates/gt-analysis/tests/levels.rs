mod common;

use common::{analyze, analyze_with, analyzer, time};
use gt_core::{BANDS, BASS, BASS_MID_HZ, FeatureFrame, HIGH, MID, MID_HIGH_HZ, flags, scale};
use gt_signals::{Stereo, antiphase, clicks, song, tone, wide_noise};

const RATES: [u32; 2] = [44_100, 48_000];
const LEVELS_DB: [f32; 3] = [-6.0, -20.0, -60.0];
const FREQS: [(f64, usize); 4] = [(40.0, BASS), (100.0, BASS), (1_000.0, MID), (10_000.0, HIGH)];

/// Zeit seit Beginn des aktuellen Signals, auch wenn der Analyzer per `reset` wiederverwendet wurde.
fn elapsed(frames: &[FeatureFrame], frame: &FeatureFrame) -> f64 {
    let start = frames[0].sample_pos - u64::from(frames[0].hop);
    (frame.sample_pos - start) as f64 / f64::from(frame.sample_rate)
}

/// Abstand in Oktaven von `hz` zur nächsten Grenze von `band` (0 für das passende Band).
fn octaves_to_band(hz: f64, band: usize) -> f64 {
    let low = f64::from(BASS_MID_HZ);
    let high = f64::from(MID_HIGH_HZ);
    match band {
        BASS => (hz / low).log2().max(0.0),
        MID => {
            if hz < low {
                (low / hz).log2()
            } else if hz > high {
                (hz / high).log2()
            } else {
                0.0
            }
        }
        HIGH => (high / hz).log2().max(0.0),
        _ => unreachable!(),
    }
}

#[test]
fn sine_rms_and_stopbands_are_accurate_after_300ms() {
    for rate in RATES {
        let mut analysis = analyzer(rate);
        for &(hz, matching_band) in &FREQS {
            let mut max_rms_err = 0.0f32;
            let mut max_band_err = 0.0f32;
            let mut min_stop_diff = f32::INFINITY;
            for &level_db in &LEVELS_DB {
                let amp = scale::db_to_amplitude(level_db);
                let frames = analyze_with(&mut analysis, &tone(rate, hz, amp, 0.0, 0.7));
                let steady: Vec<_> = frames.iter().filter(|f| elapsed(&frames, f) >= 0.3).collect();
                assert!(!steady.is_empty());

                for frame in &steady {
                    assert!(!frame.has(flags::SILENT));
                    for (ch, &rms_db) in frame.rms_db.iter().enumerate() {
                        let err = (rms_db - level_db).abs();
                        max_rms_err = max_rms_err.max(err);
                        assert!(
                            err <= 0.5,
                            "{rate} Hz, {hz} Hz, {level_db} dBFS, Kanal {ch}: rms_db = {rms_db:.3} (Abweichung {err:.3} dB)"
                        );
                    }
                    let band_err = (frame.band_rms_db[matching_band] - level_db).abs();
                    max_band_err = max_band_err.max(band_err);
                    // 100 Hz liegt genau eine Oktave unter 200 Hz (LR4 dämpft dort theoretisch um 0,527 dB);
                    // dieser Grenzfall hat einen eigenen Test.
                    if (hz - 100.0).abs() > 1.0 {
                        assert!(
                            band_err <= 0.5,
                            "{rate} Hz, {hz} Hz, {level_db} dBFS, Band {matching_band}: band_rms_db = {:.3} (Abweichung {band_err:.3} dB)",
                            frame.band_rms_db[matching_band]
                        );
                    }
                    for band in 0..BANDS {
                        if octaves_to_band(hz, band) > 2.0 {
                            let diff = frame.band_rms_db[matching_band] - frame.band_rms_db[band];
                            min_stop_diff = min_stop_diff.min(diff);
                            assert!(
                                diff >= 40.0,
                                "{rate} Hz, {hz} Hz, {level_db} dBFS: Band {band} nur {diff:.2} dB unter Band {matching_band}"
                            );
                        }
                    }
                }
            }
            println!(
                "M1 rate={rate} hz={hz}: max_rms_err={max_rms_err:.3} dB, max_band_err={max_band_err:.3} dB, min_stop_diff={min_stop_diff:.2} dB"
            );
        }
    }
}

#[test]
fn bass_band_100_hz_matches_lr4_response() {
    // Theoretische Dämpfung von LR4 bei f = fc / 2: 20 * log10(1 / (1 + 0,5^4)) = -0,5266 dB.
    let lr4_db = 20.0 * (16.0f32 / 17.0).log10();
    for rate in RATES {
        let mut analysis = analyzer(rate);
        for &level_db in &LEVELS_DB {
            let amp = scale::db_to_amplitude(level_db);
            let frames = analyze_with(&mut analysis, &tone(rate, 100.0, amp, 0.0, 0.7));
            for frame in frames.iter().filter(|f| elapsed(&frames, f) >= 0.3) {
                let err = (frame.band_rms_db[BASS] - (level_db + lr4_db)).abs();
                assert!(
                    err <= 0.1,
                    "{rate} Hz, 100 Hz, {level_db} dBFS: band_rms_db = {:.3} statt {:.3}",
                    frame.band_rms_db[BASS],
                    level_db + lr4_db
                );
            }
        }
    }
}

#[test]
fn band_level_scales_by_3_db_for_single_channel_and_silence_is_floor() {
    let stereo = analyze(&tone(48_000, 40.0, 1.0, 0.0, 0.5));
    let mono_left = analyze(&tone(48_000, 40.0, 1.0, -1.0, 0.5));
    let f_stereo = stereo.last().unwrap();
    let f_left = mono_left.last().unwrap();
    assert!(f_stereo.rms_db[0].abs() < 0.25, "{}", f_stereo.rms_db[0]);
    assert!(f_stereo.peak_db[0].abs() < 0.05, "{}", f_stereo.peak_db[0]);
    assert!(f_stereo.band_rms_db[BASS].abs() < 0.25, "{}", f_stereo.band_rms_db[BASS]);
    assert!(f_stereo.band_peak_db[BASS].abs() < 0.05, "{}", f_stereo.band_peak_db[BASS]);
    assert!((f_left.band_rms_db[BASS] + 3.01).abs() < 0.25, "{}", f_left.band_rms_db[BASS]);
    assert_eq!(f_left.rms_db[1], scale::LEVEL_DB_FLOOR);
    assert_eq!(f_left.peak_db[1], scale::LEVEL_DB_FLOOR);

    let quiet = analyze(&Stereo::silence(48_000, 0.2));
    for frame in &quiet {
        assert!(frame.has(flags::SILENT));
        assert_eq!(frame.rms_db, [scale::LEVEL_DB_FLOOR; 2]);
        assert_eq!(frame.peak_db, [scale::LEVEL_DB_FLOOR; 2]);
        assert_eq!(frame.band_rms_db, [scale::LEVEL_DB_FLOOR; BANDS]);
        assert_eq!(frame.band_peak_db, [scale::LEVEL_DB_FLOOR; BANDS]);
        assert_eq!(frame.correlation, 1.0);
        assert_eq!(frame.width, 0.0);
    }

    let below_threshold = analyze(&tone(48_000, 1_000.0, scale::db_to_amplitude(-97.0), 0.0, 0.1));
    assert!(below_threshold.iter().all(|f| f.has(flags::SILENT)));
    let above_threshold = analyze(&tone(48_000, 1_000.0, scale::db_to_amplitude(-90.0), 0.0, 0.1));
    assert!(above_threshold.iter().all(|f| !f.has(flags::SILENT)));
}

#[test]
fn stereo_width_and_correlation_match_test_signals() {
    for rate in RATES {
        let mut analysis = analyzer(rate);

        let mono = analyze_with(&mut analysis, &tone(rate, 440.0, 0.5, 0.0, 0.4));
        for f in mono.iter().filter(|f| elapsed(&mono, f) >= 0.15) {
            assert!((f.correlation - 1.0).abs() < 1e-4, "Mono Korrelation: {}", f.correlation);
            assert!(f.width.abs() < 1e-4, "Mono Breite: {}", f.width);
        }

        let anti = analyze_with(&mut analysis, &antiphase(rate, 440.0, 0.5, 0.4));
        for f in anti.iter().filter(|f| elapsed(&anti, f) >= 0.15) {
            assert!((f.correlation + 1.0).abs() < 1e-4, "Gegenphase Korrelation: {}", f.correlation);
            assert!((f.width - 1.0).abs() < 1e-4, "Gegenphase Breite: {}", f.width);
        }

        let wide = analyze_with(&mut analysis, &wide_noise(rate, 0.5, 1.0));
        let (mut min_c, mut max_c, mut min_w, mut max_w) = (1.0f32, -1.0f32, 1.0f32, 0.0f32);
        for f in wide.iter().filter(|f| elapsed(&wide, f) >= 0.2) {
            min_c = min_c.min(f.correlation);
            max_c = max_c.max(f.correlation);
            min_w = min_w.min(f.width);
            max_w = max_w.max(f.width);
            assert!(f.correlation.abs() <= 0.15, "Rauschen Korrelation: {}", f.correlation);
            assert!((f.width - 0.5).abs() <= 0.15, "Rauschen Breite: {}", f.width);
        }
        println!("M2 rate={rate} wide_noise: corr=[{min_c:.4}, {max_c:.4}], width=[{min_w:.4}, {max_w:.4}]");

        for pan in [-1.0f32, 1.0] {
            let one_side = analyze_with(&mut analysis, &tone(rate, 440.0, 0.5, pan, 0.4));
            for f in one_side.iter().filter(|f| elapsed(&one_side, f) >= 0.15) {
                assert!(f.correlation.abs() < 1e-4, "Einseitig Korrelation: {}", f.correlation);
                assert!((f.width - 0.5).abs() < 1e-4, "Einseitig Breite: {}", f.width);
            }
        }
    }
}

#[test]
fn clicks_raise_peak_in_the_same_frame_and_rms_decays_within_150ms() {
    for rate in RATES {
        let offset = 0.25;
        let track = clicks(rate, 120.0, offset, 1.0);
        let frames = analyze(&track);

        // Exakter Frame, der den ersten Klick enthält.
        let click_sample = (offset * f64::from(rate)).ceil() as u64;
        let click_idx = frames.iter().position(|f| f.sample_pos > click_sample).unwrap();
        assert!(frames[click_idx - 1].has(flags::SILENT));
        assert_eq!(frames[click_idx - 1].peak_db[0], scale::LEVEL_DB_FLOOR);
        assert!(
            frames[click_idx].peak_db[0] > -6.0,
            "{rate} Hz: peak_db im Klick-Frame nur {:.2} dB",
            frames[click_idx].peak_db[0]
        );
        assert!(
            frames[click_idx].rms_db[0] > -30.0,
            "{rate} Hz: rms_db stieg im Klick-Frame nur auf {:.2} dB",
            frames[click_idx].rms_db[0]
        );
        println!(
            "M3 rate={rate} click: prev_peak={:.2} -> click_peak={:.2} dB, prev_rms={:.2} -> click_rms={:.2} dB",
            frames[click_idx - 1].peak_db[0],
            frames[click_idx].peak_db[0],
            frames[click_idx - 1].rms_db[0],
            frames[click_idx].rms_db[0]
        );

        // Abfall nach Ende eines Tons: mindestens 40 dB binnen 150 ms.
        for hz in [40.0, 1_000.0, 10_000.0] {
            let mut signal = tone(rate, hz, 0.5, 0.0, 0.5);
            signal.append(&Stereo::silence(rate, 0.3));
            let frames = analyze(&signal);
            let before_end = frames.iter().rfind(|f| time(f) <= 0.5).unwrap();
            let after_150ms = frames.iter().find(|f| time(f) >= 0.65).unwrap();
            let drop = before_end.rms_db[0] - after_150ms.rms_db[0];
            let first_40db = frames
                .iter()
                .find(|f| time(f) > 0.5 && before_end.rms_db[0] - f.rms_db[0] >= 40.0)
                .map(|f| (time(f) - 0.5) * 1_000.0)
                .unwrap_or(f64::NAN);
            println!(
                "M3 rate={rate} hz={hz}: before={:.2} -> at_150ms={:.2} dB (drop={drop:.2} dB, >=40dB after {first_40db:.1} ms)",
                before_end.rms_db[0], after_150ms.rms_db[0]
            );
            assert!(
                drop >= 40.0,
                "{rate} Hz, {hz} Hz: Abfall nach 150 ms nur {drop:.2} dB ({:.2} -> {:.2})",
                before_end.rms_db[0],
                after_150ms.rms_db[0]
            );
        }
    }
}

#[test]
fn reset_restores_fresh_levels_state() {
    let rate = 48_000;
    let music = song(gt_signals::Style::Rock, rate, 1.5).audio;
    let probe = tone(rate, 100.0, 0.25, -0.5, 0.5);

    let fresh_frames = analyze(&probe);

    let mut reused = analyzer(rate);
    let _ = analyze_with(&mut reused, &music);
    let reused_frames = analyze_with(&mut reused, &probe);

    assert_eq!(fresh_frames.len(), reused_frames.len());
    for (i, (a, b)) in fresh_frames.iter().zip(&reused_frames).enumerate() {
        assert_eq!(a.rms_db, b.rms_db, "Frame {i}: rms_db");
        assert_eq!(a.peak_db, b.peak_db, "Frame {i}: peak_db");
        assert_eq!(a.band_rms_db, b.band_rms_db, "Frame {i}: band_rms_db");
        assert_eq!(a.band_peak_db, b.band_peak_db, "Frame {i}: band_peak_db");
        assert_eq!(a.width, b.width, "Frame {i}: width");
        assert_eq!(a.correlation, b.correlation, "Frame {i}: correlation");
        assert_eq!(a.has(flags::SILENT), b.has(flags::SILENT), "Frame {i}: SILENT");
    }
}
