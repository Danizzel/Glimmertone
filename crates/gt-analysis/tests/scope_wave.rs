mod common;

use common::{analyze, analyze_with, analyzer, time};
use gt_core::{
    BANDS, BASS, FeatureFrame, HIGH, MAX_WAVE_COVERAGE, MID, SCOPE_SIZE, WAVE_POINTS, flags, scale,
};
use gt_signals::{Stereo, Style, antiphase, song, tone, wide_noise};

const RATES: [u32; 2] = [44_100, 48_000];

/// Prüft, welcher Anteil der Gesamtdichte innerhalb des Prädikats liegt, und liefert die vertikale/horizontale Ausdehnung.
fn scope_stats(frame: &FeatureFrame, pred: impl Fn(usize, usize) -> bool) -> (f64, usize, usize) {
    let mut total = 0u64;
    let mut inside = 0u64;
    let mut min_row = SCOPE_SIZE;
    let mut max_row = 0usize;
    let mut min_col = SCOPE_SIZE;
    let mut max_col = 0usize;
    for (row, cols) in frame.scope.iter().enumerate() {
        for (col, &val) in cols.iter().enumerate() {
            if val > 0 {
                let v = u64::from(val);
                total += v;
                if pred(row, col) {
                    inside += v;
                }
                min_row = min_row.min(row);
                max_row = max_row.max(row);
                min_col = min_col.min(col);
                max_col = max_col.max(col);
            }
        }
    }
    let ratio = if total > 0 { inside as f64 / total as f64 } else { 0.0 };
    let height = if min_row <= max_row { max_row - min_row + 1 } else { 0 };
    let width = if min_col <= max_col { max_col - min_col + 1 } else { 0 };
    (ratio, height, width)
}

#[test]
fn scope_directions_and_update_cadence() {
    let rate = 48_000;
    let mut analysis = analyzer(rate);

    // Mono: senkrechte Mittellinie (Spalten 47 und 48).
    let mono_frames = analyze_with(&mut analysis, &tone(rate, 440.0, 0.8, 0.0, 0.3));
    for (i, frame) in mono_frames.iter().enumerate() {
        let updated = frame.has(flags::SCOPE_UPDATED);
        assert_eq!(updated, i % 2 == 1, "Frame {i}: SCOPE_UPDATED");
        if !updated && i > 0 {
            assert_eq!(frame.scope, mono_frames[i - 1].scope);
        }
    }
    let mono = mono_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (ratio, height, width) = scope_stats(mono, |_, col| col == 47 || col == 48);
    assert_eq!(ratio, 1.0, "Mono außerhalb der Mittellinie: {ratio}");
    assert!(height >= SCOPE_SIZE - 2, "Mono Höhe: {height}");
    assert_eq!(width, 2);

    // Gegenphase: waagerechte Mittellinie (Zeilen 47 und 48).
    let anti_frames = analyze_with(&mut analysis, &antiphase(rate, 440.0, 0.8, 0.3));
    let anti = anti_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (ratio, height, width) = scope_stats(anti, |row, _| row == 47 || row == 48);
    assert_eq!(ratio, 1.0, "Gegenphase außerhalb der Waagerechten: {ratio}");
    assert_eq!(height, 2);
    assert!(width >= SCOPE_SIZE - 2, "Gegenphase Breite: {width}");

    // Nur links: Diagonale oben links <-> unten rechts (row ≈ col).
    let left_frames = analyze_with(&mut analysis, &tone(rate, 440.0, 0.8, -1.0, 1.5));
    let left = left_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (ratio, height, width) = scope_stats(left, |row, col| row.abs_diff(col) <= 2);
    assert_eq!(ratio, 1.0, "Nur links außerhalb der Diagonale: {ratio}");
    assert!(height >= SCOPE_SIZE - 4 && width >= SCOPE_SIZE - 4, "Links Ausdehnung: {height}x{width}");
    // Oben links und unten rechts tatsächlich belegt, oben rechts und unten links leer.
    assert!(left.scope[0..20].iter().flat_map(|r| &r[0..20]).any(|&v| v > 0));
    assert!(left.scope[76..96].iter().flat_map(|r| &r[76..96]).any(|&v| v > 0));
    assert!(left.scope[0..47].iter().flat_map(|r| &r[49..96]).all(|&v| v == 0));
    assert!(left.scope[49..96].iter().flat_map(|r| &r[0..47]).all(|&v| v == 0));

    // Nur rechts: Diagonale oben rechts <-> unten links (row + col ≈ 95).
    let right_frames = analyze_with(&mut analysis, &tone(rate, 440.0, 0.8, 1.0, 1.5));
    let right = right_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (ratio, height, width) = scope_stats(right, |row, col| (row + col).abs_diff(SCOPE_SIZE - 1) <= 2);
    assert_eq!(ratio, 1.0, "Nur rechts außerhalb der Diagonale: {ratio}");
    assert!(height >= SCOPE_SIZE - 4 && width >= SCOPE_SIZE - 4, "Rechts Ausdehnung: {height}x{width}");
    assert!(right.scope[0..20].iter().flat_map(|r| &r[76..96]).any(|&v| v > 0));
    assert!(right.scope[76..96].iter().flat_map(|r| &r[0..20]).any(|&v| v > 0));
    assert!(right.scope[0..47].iter().flat_map(|r| &r[0..47]).all(|&v| v == 0));
    assert!(right.scope[49..96].iter().flat_map(|r| &r[49..96]).all(|&v| v == 0));
}

#[test]
fn scope_auto_range_fills_grid_for_quiet_signal_and_connects_highs() {
    let rate = 48_000;
    let loud_frames = analyze(&tone(rate, 440.0, 0.8, 0.0, 1.0));
    let loud = loud_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (_, loud_height, _) = scope_stats(loud, |_, _| true);

    // Nach lautem Ton folgt ein leiser Ton (0,05): nach einigen Sekunden füllt er das Raster ebenso weit.
    let mut seq = tone(rate, 440.0, 0.8, 0.0, 0.5);
    seq.append(&tone(rate, 440.0, 0.05, 0.0, 5.0));
    let frames = analyze(&seq);
    let quiet = frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (_, quiet_height, _) = scope_stats(quiet, |_, _| true);
    assert!(
        quiet_height.abs_diff(loud_height) <= 2,
        "Leise Höhe {quiet_height} vs laut {loud_height} (scope_range = {})",
        quiet.scope_range
    );
    assert!((quiet.scope_range - 0.05).abs() < 0.005, "scope_range = {}", quiet.scope_range);

    // Sprung von leise (0,05) auf laut (0,8): scope_range steigt sofort, nichts liegt außerhalb.
    let mut jump = tone(rate, 440.0, 0.05, 0.0, 4.5);
    jump.append(&tone(rate, 440.0, 0.8, 0.0, 0.2));
    let jump_frames = analyze(&jump);
    let first_loud = jump_frames.iter().find(|f| time(f) > 4.55 && f.has(flags::SCOPE_UPDATED)).unwrap();
    assert!(first_loud.scope_range >= 0.79, "Sprung zu langsam: scope_range = {}", first_loud.scope_range);

    // Laute Höhen (10 kHz) bilden eine durchgehende Linie ohne Lücken.
    let high_frames = analyze(&tone(rate, 10_000.0, 0.8, 0.0, 0.3));
    let high = high_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let filled_rows = high.scope.iter().filter(|row| row[47] > 0 || row[48] > 0).count();
    assert!(filled_rows >= SCOPE_SIZE - 4, "10 kHz hatte Lücken: nur {filled_rows}/{SCOPE_SIZE} Zeilen");

    // Breite Wolke aus Rauschen ist klar sichtbar (viele belegte Zellen).
    let cloud_frames = analyze(&wide_noise(rate, 0.5, 0.5));
    let cloud = cloud_frames.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let lit_cells = cloud.scope.iter().flatten().filter(|&&v| v >= 20).count();
    assert!(lit_cells > 1_000, "Wolke zu schwach: nur {lit_cells} Zellen >= 20");

    // Untergrenze 0,01 bei langer Stille.
    let silence = analyze(&Stereo::silence(rate, 8.0));
    let last_silent = silence.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    assert!((last_silent.scope_range - 0.01).abs() < 1e-6, "Untergrenze: {}", last_silent.scope_range);

    // Auch von frisch angelegtem Analyzer aus füllt 0,05 das Raster nach einigen Sekunden.
    let fresh_quiet = analyze(&tone(rate, 440.0, 0.05, 0.0, 5.0));
    let fresh_last = fresh_quiet.iter().rfind(|f| f.has(flags::SCOPE_UPDATED)).unwrap();
    let (_, fresh_quiet_height, _) = scope_stats(fresh_last, |_, _| true);
    assert!(fresh_quiet_height.abs_diff(loud_height) <= 2);

    println!(
        "M4 scope: loud_h={loud_height} (range={:.4}), quiet_after_loud_h={quiet_height} (range={:.4}), fresh_quiet_h={fresh_quiet_height} (range={:.4}), jump_range={:.4}, high_rows={filled_rows}/{SCOPE_SIZE}, cloud_cells={lit_cells}, silence_range={:.4}",
        loud.scope_range,
        quiet.scope_range,
        fresh_last.scope_range,
        first_loud.scope_range,
        last_silent.scope_range
    );
}

#[test]
fn wave_data_limit_holds_on_20s_song() {
    for rate in RATES {
        let piece = song(Style::Rock, rate, 20.0);
        let frames = analyze(&piece.audio);
        let total_seconds = time(frames.last().unwrap());
        let rate_f = f64::from(rate);

        let mut all_windows: Vec<(f64, f64)> = Vec::new();
        let mut capture_spans: Vec<(f64, f64)> = Vec::new();

        for (i, frame) in frames.iter().enumerate() {
            let mut updated_any = false;
            let mut frame_windows = Vec::new();
            for band in 0..BANDS {
                if frame.has(flags::WAVE_UPDATED << band) {
                    updated_any = true;
                    let start = frame.wave_start[band] as f64 / rate_f;
                    let end = start + f64::from(frame.wave_seconds[band]);
                    assert!(end > start);
                    all_windows.push((start, end));
                    frame_windows.push((start, end));
                } else if i > 0 {
                    // Zwischen Aufnahmen bleiben Kurven und Positionen stehen.
                    assert_eq!(frame.wave[band], frames[i - 1].wave[band]);
                    assert_eq!(frame.wave_start[band], frames[i - 1].wave_start[band]);
                    assert_eq!(frame.wave_seconds[band], frames[i - 1].wave_seconds[band]);
                }
            }
            if updated_any {
                assert_eq!(frame_windows.len(), BANDS);
                let (bass_start, bass_end) = frame_windows[BASS];
                for &(start, end) in &frame_windows[1..] {
                    assert!(
                        start >= bass_start && end <= bass_end,
                        "{rate} Hz, Frame {i}: Teilband [{start:.6}, {end:.6}] außerhalb Bass [{bass_start:.6}, {bass_end:.6}]"
                    );
                }
                capture_spans.push((bass_start, bass_end));
            }
        }

        assert!(capture_spans.len() > 100, "Zu wenige Aufnahmen: {}", capture_spans.len());

        // Zwei aufeinanderfolgende Fenster berühren sich nie.
        let mut min_gap = f64::INFINITY;
        for pair in capture_spans.windows(2) {
            let gap = pair[1].0 - pair[0].1;
            min_gap = min_gap.min(gap);
            assert!(gap > 0.0, "{rate} Hz: Fenster berühren oder überlappen sich (Lücke {gap:.6} s)");
        }

        // Vereinigung aller Fenster aus wave_start und wave_seconds berechnen.
        all_windows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (start, end) in all_windows {
            if let Some(last) = merged.last_mut()
                && start <= last.1
            {
                last.1 = last.1.max(end);
                continue;
            }
            merged.push((start, end));
        }
        assert_eq!(merged.len(), capture_spans.len());

        let covered: f64 = merged.iter().map(|(s, e)| e - s).sum();
        let coverage = covered / total_seconds;
        println!(
            "M5 rate={rate}: captures={}, covered={covered:.3}s / {total_seconds:.3}s ({:.3}%), min_gap={:.2}ms",
            merged.len(),
            coverage * 100.0,
            min_gap * 1_000.0
        );
        assert!(
            coverage <= MAX_WAVE_COVERAGE,
            "{rate} Hz: Abdeckung {:.3} % überschreitet {:.0} %",
            coverage * 100.0,
            MAX_WAVE_COVERAGE * 100.0
        );
    }
}

#[test]
fn wave_100hz_bass_starts_at_rising_zero_and_shows_three_periods() {
    for rate in RATES {
        let frames = analyze(&tone(rate, 100.0, 0.5, 0.0, 1.0));
        let captures: Vec<_> =
            frames.iter().filter(|f| time(f) >= 0.3 && f.has(flags::WAVE_UPDATED << BASS)).collect();
        assert!(!captures.is_empty());

        let mut min_corr = 1.0f64;
        let mut worst_err = 0.0f64;
        for frame in &captures {
            let wave = &frame.wave[BASS];
            // Steigender Nulldurchgang am Anfang.
            assert!(wave[0].abs() <= 1, "{rate} Hz: Startwert {} nicht bei null", wave[0]);
            assert!(wave[1] > 0 && wave[4] > wave[1], "{rate} Hz: kein steigender Beginn: {:?}", &wave[..6]);
            assert_eq!(wave.iter().map(|&v| v.abs()).max(), Some(127));

            // Vergleich mit exaktem 3-Perioden-Sinus über die 192 Punkte.
            let mut dot = 0.0f64;
            let mut norm_w = 0.0f64;
            let mut norm_ref = 0.0f64;
            let mut max_err = 0.0f64;
            for (i, &sample) in wave.iter().enumerate() {
                let phase = 3.0 * std::f64::consts::TAU * i as f64 / (WAVE_POINTS - 1) as f64;
                let expected = 127.0 * phase.sin();
                let actual = f64::from(sample);
                dot += actual * expected;
                norm_w += actual * actual;
                norm_ref += expected * expected;
                max_err = max_err.max((actual - expected).abs());
            }
            let corr = dot / (norm_w * norm_ref).sqrt();
            min_corr = min_corr.min(corr);
            worst_err = worst_err.max(max_err);
            assert!(corr > 0.999, "{rate} Hz: Korrelation zu 3 Perioden nur {corr:.6}");
            assert!(max_err <= 3.0, "{rate} Hz: max. Abweichung {max_err:.1} Schritte");

            // Genau 3 positive und 3 negative Halbwellen.
            let mut rising = 0usize;
            for i in 0..WAVE_POINTS - 1 {
                if wave[i] <= 0 && wave[i + 1] > 0 {
                    rising += 1;
                }
            }
            assert_eq!(rising, 3, "{rate} Hz: {rising} steigende Nulldurchgänge statt 3");
        }
        println!(
            "M6 rate={rate}: captures={}, min_corr={min_corr:.6}, worst_err={worst_err:.2} i8-Schritte",
            captures.len()
        );
    }

    // Stille bleibt flach und leises Signal wird höchstens um 30 dB verstärkt.
    let quiet = analyze(&Stereo::silence(48_000, 0.3));
    let cap = quiet.iter().rfind(|f| f.has(flags::WAVE_UPDATED << BASS)).unwrap();
    assert!(cap.wave.iter().flatten().all(|&v| v == 0));

    let tiny = analyze(&tone(48_000, 100.0, scale::db_to_amplitude(-60.0), 0.0, 0.5));
    let cap = tiny.iter().rfind(|f| f.has(flags::WAVE_UPDATED << BASS)).unwrap();
    let peak = cap.wave[BASS].iter().map(|&v| v.abs()).max().unwrap();
    // -60 dBFS + 30 dB Verstärkung ≈ -30 dBFS ≈ 0,0316 * 127 ≈ 4 (mit LR4-Dämpfung bei 100 Hz ≈ 3..4).
    assert!((2..=5).contains(&peak), "Spitze bei -60 dBFS war {peak}");
}

#[test]
fn reset_restores_fresh_scope_and_wave_state() {
    let rate = 48_000;
    let loud_music = song(Style::Electronic, rate, 1.5).audio;
    let probe = tone(rate, 100.0, 0.25, -0.3, 0.5);

    let fresh_frames = analyze(&probe);

    let mut reused = analyzer(rate);
    let _ = analyze_with(&mut reused, &loud_music);
    let reused_frames = analyze_with(&mut reused, &probe);

    assert_eq!(fresh_frames.len(), reused_frames.len());
    for (i, (a, b)) in fresh_frames.iter().zip(&reused_frames).enumerate() {
        assert_eq!(a.has(flags::SCOPE_UPDATED), b.has(flags::SCOPE_UPDATED), "Frame {i}: SCOPE_UPDATED");
        assert_eq!(a.scope_range, b.scope_range, "Frame {i}: scope_range");
        assert_eq!(a.scope, b.scope, "Frame {i}: scope");
        for band in [BASS, MID, HIGH] {
            assert_eq!(
                a.has(flags::WAVE_UPDATED << band),
                b.has(flags::WAVE_UPDATED << band),
                "Frame {i}, Band {band}: WAVE_UPDATED"
            );
            assert_eq!(a.wave[band], b.wave[band], "Frame {i}, Band {band}: wave");
            assert_eq!(a.wave_seconds[band], b.wave_seconds[band], "Frame {i}, Band {band}: wave_seconds");
            if a.has(flags::WAVE_UPDATED << band) {
                assert_eq!(
                    a.sample_pos - a.wave_start[band],
                    b.sample_pos - b.wave_start[band],
                    "Frame {i}, Band {band}: relativer wave_start"
                );
            } else if i == 0 {
                assert_eq!(a.wave_start[band], b.wave_start[band], "Frame 0, Band {band}: wave_start");
            }
        }
    }
}
