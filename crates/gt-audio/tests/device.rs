//! Gerätetests für `gt-audio`, ausschließlich auf dem virtuellen Gerät „CABLE Input" (VB-CABLE).
//!
//! Ausführen mit:
//! `cargo test -p gt-audio --test device -- --ignored --test-threads=1 --nocapture`

use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gt_audio::{
    Capture, CaptureState, DeviceChoice, DeviceInfo, PlayConfig, PlayMode, Playback, SampleFormat,
    StreamFormat, output_devices, supported_exclusive_formats,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

fn qpc_now_100ns() -> i64 {
    let mut counter = 0i64;
    let mut freq = 0i64;
    // SAFETY: Beide Zeiger zeigen auf gültige lokale Variablen.
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    if freq <= 0 { 0 } else { ((i128::from(counter) * 10_000_000) / i128::from(freq)) as i64 }
}

/// Nur VB-CABLE („CABLE Input") darf getestet werden – niemals Realtek oder ein DAC.
fn require_cable_input() -> DeviceInfo {
    let devices = output_devices().expect("Ausgabegeräte konnten nicht abgefragt werden");
    devices
        .into_iter()
        .find(|d| d.name.contains("CABLE Input"))
        .expect("Virtuelles Gerät „CABLE Input“ (VB-CABLE) nicht gefunden – Test abgebrochen")
}

/// Wartet, bis `Capture` den Zustand `Running` erreicht. Bricht sofort ab, falls `CABLE Input`
/// bereits exklusiv belegt ist.
fn wait_until_running(capture: &Capture, timeout: Duration) -> StreamFormat {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match capture.state() {
            CaptureState::Running { format, .. } => return format,
            CaptureState::ExclusiveInUse { device } => {
                panic!("Gerät „{}“ ist bereits exklusiv belegt – Test abgebrochen", device.name);
            }
            CaptureState::Error(err) => {
                panic!("Loopback-Fehler beim Start auf CABLE Input: {err}");
            }
            CaptureState::NoDevice => {
                panic!("Gerät CABLE Input wurde als nicht verfügbar gemeldet");
            }
            CaptureState::Starting => thread::sleep(Duration::from_millis(20)),
        }
    }
    panic!("Loopback auf CABLE Input erreichte Running nicht innerhalb von {timeout:?}");
}

/// Bestimmt die dominierende Frequenz per Hann-gefenstertem DFT + parabolischer Interpolation
/// im Bereich `min_hz..=max_hz` sowie den Nulldurchgangs-Schätzwert.
fn estimate_tone_hz(samples: &[f32], rate: u32, min_hz: f64, max_hz: f64) -> f64 {
    let n = samples.len().min(8_192);
    let slice = &samples[..n];
    let n_f = n as f64;
    let bin_hz = f64::from(rate) / n_f;
    let k_min = (min_hz / bin_hz).floor().max(1.0) as usize;
    let k_max = (max_hz / bin_hz).ceil().min((n / 2 - 2) as f64) as usize;

    let mag_at = |k: usize| -> f64 {
        let mut re = 0.0_f64;
        let mut im = 0.0_f64;
        let step = TAU * k as f64 / n_f;
        for (i, &x) in slice.iter().enumerate() {
            // Hann-Fenster reduziert spektrales Übersprechen für exakte Gipfel-Interpolation.
            let win = 0.5 * (1.0 - (TAU * i as f64 / n_f).cos());
            let v = f64::from(x) * win;
            let angle = step * i as f64;
            re += v * angle.cos();
            im -= v * angle.sin();
        }
        (re * re + im * im).sqrt()
    };

    let mut best_k = k_min;
    let mut best_mag = -1.0_f64;
    for k in k_min..=k_max {
        let m = mag_at(k);
        if m > best_mag {
            best_mag = m;
            best_k = k;
        }
    }

    let left = mag_at(best_k.saturating_sub(1)).max(1e-12).ln();
    let center = best_mag.max(1e-12).ln();
    let right = mag_at(best_k + 1).max(1e-12).ln();
    let denom = left - 2.0 * center + right;
    let delta = if denom.abs() > 1e-12 { 0.5 * (left - right) / denom } else { 0.0 };
    (best_k as f64 + delta.clamp(-0.5, 0.5)) * bin_hz
}

fn peak_and_sine_rms_db(samples: &[f32]) -> (f64, f64) {
    let mut peak = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    for &x in samples {
        let v = f64::from(x).abs();
        if v > peak {
            peak = v;
        }
        sum_sq += v * v;
    }
    let rms = (sum_sq / samples.len().max(1) as f64).sqrt();
    let peak_db = if peak > 0.0 { 20.0 * peak.log10() } else { -120.0 };
    // Bezug auf einen Sinus mit Vollaussteuerung (Spitze 1.0 => RMS 1/sqrt(2) => 0 dBFS).
    let sine_rms_db = if rms > 0.0 { 20.0 * (rms * std::f64::consts::SQRT_2).log10() } else { -120.0 };
    (peak_db, sine_rms_db)
}

#[test]
#[ignore = "Gerätetest auf virtuellem CABLE Input (VB-CABLE)"]
fn shared_loopback_measures_frequency_and_level() {
    let dev = require_cable_input();
    let recorded: Arc<Mutex<Vec<[f32; 2]>>> = Arc::new(Mutex::new(Vec::with_capacity(48_000 * 3)));
    let pkt_ages_ms: Arc<Mutex<Vec<(usize, f64, f64)>>> = Arc::new(Mutex::new(Vec::with_capacity(256)));
    let first_audio_at: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

    let rec_cb = Arc::clone(&recorded);
    let age_cb = Arc::clone(&pkt_ages_ms);
    let first_cb = Arc::clone(&first_audio_at);
    let capture = Capture::start(DeviceChoice::Id(dev.id.clone()), move |pkt| {
        let now_qpc = qpc_now_100ns();
        let has_signal = pkt.samples.iter().any(|&[l, r]| l.abs() > 1e-4 || r.abs() > 1e-4);
        if has_signal {
            let mut slot = first_cb.lock().unwrap();
            if slot.is_none() {
                *slot = Some(Instant::now());
            }
            let pkt_dur_100ns =
                ((pkt.samples.len() as i128 * 10_000_000) / i128::from(pkt.format.rate)) as i64;
            let first_age_ms = (now_qpc - pkt.time_100ns) as f64 / 10_000.0;
            let end_age_ms = (now_qpc - (pkt.time_100ns + pkt_dur_100ns)) as f64 / 10_000.0;
            age_cb.lock().unwrap().push((pkt.samples.len(), first_age_ms, end_age_ms));
        }
        rec_cb.lock().unwrap().extend_from_slice(pkt.samples);
    });

    let format = wait_until_running(&capture, Duration::from_secs(2));
    // Sicherstellen, dass nicht bereits fremder Ton auf CABLE Input läuft.
    thread::sleep(Duration::from_millis(120));
    recorded.lock().unwrap().clear();
    pkt_ages_ms.lock().unwrap().clear();
    *first_audio_at.lock().unwrap() = None;

    let target_hz = 1_000.0;
    let target_db = -40.0_f32;
    let amplitude = 10_f32.powf(target_db / 20.0);
    let sig = gt_signals::tone(format.rate, target_hz, amplitude, 0.0, 1.5);

    let play_started = Instant::now();
    let playback = Playback::start(
        PlayConfig {
            device: DeviceChoice::Id(dev.id),
            mode: PlayMode::Shared,
            format: SampleFormat::Float32,
            rate: format.rate,
            buffer_ms: None,
        },
        sig.left,
        sig.right,
    )
    .expect("Shared-Wiedergabe auf CABLE Input fehlgeschlagen");

    playback.wait().expect("Shared-Wiedergabe brach mit Fehler ab");
    thread::sleep(Duration::from_millis(120));
    drop(capture);

    let start_latency_ms = first_audio_at
        .lock()
        .unwrap()
        .map(|t| t.saturating_duration_since(play_started).as_secs_f64() * 1_000.0);

    let ages = pkt_ages_ms.lock().unwrap();
    let mut first_ages: Vec<f64> = ages.iter().map(|x| x.1).collect();
    let mut end_ages: Vec<f64> = ages.iter().map(|x| x.2).collect();
    first_ages.sort_by(f64::total_cmp);
    end_ages.sort_by(f64::total_cmp);
    let median_first_ms = first_ages.get(first_ages.len() / 2).copied().unwrap_or(f64::NAN);
    let median_end_ms = end_ages.get(end_ages.len() / 2).copied().unwrap_or(f64::NAN);
    let avg_pkt_frames =
        if ages.is_empty() { 0.0 } else { ages.iter().map(|x| x.0 as f64).sum::<f64>() / ages.len() as f64 };
    let avg_pkt_ms = avg_pkt_frames * 1_000.0 / f64::from(format.rate);

    let all = recorded.lock().unwrap();
    // Zusammenhängenden Signalbereich bestimmen (niemals einzelne Samples nahe 0 herausfiltern).
    let first_idx = all
        .iter()
        .position(|&[l, r]| l.abs() > 5e-4 || r.abs() > 5e-4)
        .expect("Kein Tonsignal über Loopback empfangen");
    let last_idx = all.iter().rposition(|&[l, r]| l.abs() > 5e-4 || r.abs() > 5e-4).unwrap_or(first_idx);
    let active = &all[first_idx..=last_idx];
    let min_needed = (format.rate as usize) / 2;
    assert!(
        active.len() >= min_needed,
        "Zu wenig Ton über Loopback empfangen: {} aktive Samples (erwartet >= {min_needed})",
        active.len()
    );

    // Ein- und Ausschwingbereich (je 150 ms) ausblenden, nur den stabilen Mittelteil messen.
    let trim = ((format.rate as usize) * 15 / 100).min(active.len() / 4);
    let steady = &active[trim..active.len() - trim];
    let left: Vec<f32> = steady.iter().map(|s| s[0]).collect();
    let right: Vec<f32> = steady.iter().map(|s| s[1]).collect();

    let hz_l = estimate_tone_hz(&left, format.rate, 200.0, 4_000.0);
    let hz_r = estimate_tone_hz(&right, format.rate, 200.0, 4_000.0);
    let (peak_l_db, rms_l_db) = peak_and_sine_rms_db(&left);
    let (peak_r_db, rms_r_db) = peak_and_sine_rms_db(&right);

    println!(
        "Test 1 (Shared Loopback): Gerät=„{}“, Format={} Hz/{}K/{} Bit",
        dev.name, format.rate, format.channels, format.bits
    );
    println!(
        "  Paketgröße: {avg_pkt_frames:.1} Frames ({avg_pkt_ms:.2} ms) über {} Pakete | \
         Alter (QPC->Callback) Median: Anfang {median_first_ms:.2} ms, Ende {median_end_ms:.2} ms | \
         Anlaufzeit Playback->Loopback: {start_latency_ms:.1?} ms",
        ages.len()
    );
    println!("  Frequenz: L={hz_l:.2} Hz, R={hz_r:.2} Hz (Soll {target_hz:.1} Hz)");
    println!(
        "  Pegel:    L Spitze={peak_l_db:.2} dBFS / Sinus-RMS={rms_l_db:.2} dBFS, \
         R Spitze={peak_r_db:.2} dBFS / Sinus-RMS={rms_r_db:.2} dBFS (Soll {target_db:.1} dBFS)"
    );

    assert!((hz_l - target_hz).abs() < 5.0, "Frequenz L weicht ab: {hz_l:.2} Hz");
    assert!((hz_r - target_hz).abs() < 5.0, "Frequenz R weicht ab: {hz_r:.2} Hz");
    assert!(
        (rms_l_db - f64::from(target_db)).abs() <= 1.0,
        "Pegel L (RMS) weicht um mehr als 1 dB ab: {rms_l_db:.2} dBFS (Soll {target_db:.1})"
    );
    assert!(
        (rms_r_db - f64::from(target_db)).abs() <= 1.0,
        "Pegel R (RMS) weicht um mehr als 1 dB ab: {rms_r_db:.2} dBFS (Soll {target_db:.1})"
    );
    assert!(
        (peak_l_db - f64::from(target_db)).abs() <= 1.0,
        "Spitzenpegel L weicht um mehr als 1 dB ab: {peak_l_db:.2} dBFS"
    );
    assert!(
        (peak_r_db - f64::from(target_db)).abs() <= 1.0,
        "Spitzenpegel R weicht um mehr als 1 dB ab: {peak_r_db:.2} dBFS"
    );
}

#[test]
#[ignore = "Gerätetest auf virtuellem CABLE Input (VB-CABLE)"]
fn exclusive_mode_reports_in_use_and_recovers() {
    let dev = require_cable_input();
    let capture = Capture::start(DeviceChoice::Id(dev.id.clone()), |_| {});
    let _format = wait_until_running(&capture, Duration::from_secs(2));

    let supported = supported_exclusive_formats(&dev.id)
        .expect("Exclusive-Formate von CABLE Input konnten nicht abgefragt werden");
    assert!(!supported.is_empty(), "CABLE Input meldet keine unterstützten Exclusive-Formate");
    // 48 kHz / 16 Bit bevorzugen, sonst erstes unterstütztes Format nehmen.
    let chosen = supported
        .iter()
        .copied()
        .find(|f| f.rate == 48_000 && f.format == SampleFormat::Pcm16)
        .or_else(|| supported.iter().copied().find(|f| f.rate == 48_000))
        .unwrap_or(supported[0]);

    let amplitude = 10_f32.powf(-45.0 / 20.0);
    let sig = gt_signals::tone(chosen.rate, 440.0, amplitude, 0.0, 3.0);

    let playback = Playback::start(
        PlayConfig {
            device: DeviceChoice::Id(dev.id),
            mode: PlayMode::Exclusive,
            format: chosen.format,
            rate: chosen.rate,
            buffer_ms: None,
        },
        sig.left,
        sig.right,
    )
    .expect("Exclusive-Wiedergabe auf CABLE Input fehlgeschlagen");

    let enter_start = Instant::now();
    let mut enter_dur = None;
    while enter_start.elapsed() < Duration::from_secs(3) {
        if matches!(capture.state(), CaptureState::ExclusiveInUse { .. }) {
            enter_dur = Some(enter_start.elapsed());
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    let info = playback.info().clone();
    playback.stop().expect("Exclusive-Wiedergabe konnte nicht gestoppt werden");

    let enter_dur = enter_dur.unwrap_or_else(|| {
        panic!("Loopback meldete ExclusiveInUse nicht innerhalb von 3 s (Zustand: {:?})", capture.state())
    });

    let recover_start = Instant::now();
    let mut recover_dur = None;
    while recover_start.elapsed() < Duration::from_secs(3) {
        if matches!(capture.state(), CaptureState::Running { .. }) {
            recover_dur = Some(recover_start.elapsed());
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }

    let recover_dur = recover_dur.unwrap_or_else(|| {
        panic!(
            "Loopback lief nach Ende von Exclusive Mode nicht innerhalb von 3 s wieder (Zustand: {:?})",
            capture.state()
        )
    });

    println!(
        "Test 2 (ExclusiveInUse & Erholung): Gerät=„{}“, Format={} @ {} Hz (Puffer {} Frames, event={})",
        dev.name, info.format, info.rate, info.buffer_frames, info.event_driven
    );
    println!("  ExclusiveInUse erkannt nach: {:.1} ms (< 3000 ms)", enter_dur.as_secs_f64() * 1_000.0);
    println!("  Wieder Running nach Ende:    {:.1} ms (< 3000 ms)", recover_dur.as_secs_f64() * 1_000.0);

    drop(capture);
}

#[test]
#[ignore = "Gerätetest auf virtuellem CABLE Input (VB-CABLE)"]
fn silence_packets_arrive_at_realtime_pace() {
    let dev = require_cable_input();
    let events: Arc<Mutex<Vec<(Instant, usize, f32)>>> = Arc::new(Mutex::new(Vec::with_capacity(512)));

    let cb_events = Arc::clone(&events);
    let capture = Capture::start(DeviceChoice::Id(dev.id), move |pkt| {
        let peak = pkt.samples.iter().fold(0.0_f32, |m, &[l, r]| m.max(l.abs()).max(r.abs()));
        cb_events.lock().unwrap().push((Instant::now(), pkt.samples.len(), peak));
    });

    let format = wait_until_running(&capture, Duration::from_secs(2));
    // Kurz warten, damit die 50-ms-Schwelle überschritten ist und der Stille-Takt stabil läuft.
    thread::sleep(Duration::from_millis(150));

    let window_start = Instant::now();
    thread::sleep(Duration::from_secs(1));
    let window_end = Instant::now();
    let elapsed = window_end.duration_since(window_start);

    drop(capture);

    let log = events.lock().unwrap();
    let mut frames = 0usize;
    let mut packets = 0usize;
    let mut max_peak = 0.0_f32;
    for &(at, len, peak) in log.iter() {
        if at >= window_start && at <= window_end {
            frames += len;
            packets += 1;
            max_peak = max_peak.max(peak);
        }
    }

    let expected = f64::from(format.rate) * elapsed.as_secs_f64();
    let ratio = frames as f64 / expected;
    let deviation_pct = (ratio - 1.0) * 100.0;

    println!(
        "Test 3 (Stille-Takt): Gerät=„{}“, Rate={} Hz, Fenster={:.3} s",
        dev.name,
        format.rate,
        elapsed.as_secs_f64()
    );
    println!(
        "  Empfangen: {frames} Frames in {packets} Paketen (Soll {expected:.0}, Abweichung {deviation_pct:+.2} %, max. Spitze {max_peak})"
    );

    assert_eq!(max_peak, 0.0, "Stille-Pakete enthielten Nicht-Null-Samples (Spitze {max_peak})");
    assert!(packets >= 10, "Zu wenige Stille-Pakete über 1 s: {packets}");
    assert!(
        (0.90..=1.10).contains(&ratio),
        "Stille-Takt außerhalb ±10 %: {frames} statt {expected:.0} Frames ({deviation_pct:+.2} %)"
    );
}
