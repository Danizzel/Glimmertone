mod common;

use common::{analyze, analyze_with, analyzer, loudest_bin, spectrum_db};
use gt_analysis::spectrum;
use gt_core::{FeatureFrame, SPECTRUM_BINS, scale};
use gt_signals::{Stereo, chord, song, sweep, tone};

const RATES: [u32; 5] = [44_100, 48_000, 88_200, 96_000, 192_000];

#[test]
fn single_tones_land_in_their_bin_with_the_right_level() {
    let mut analysis = analyzer(48_000);
    // Jede siebte Stufe, dazwischen und darauf, über den ganzen Bereich.
    for bin in (0..SPECTRUM_BINS - 1).step_by(7) {
        for offset in [0.0, 0.4] {
            let hz = f64::from(scale::bin_to_hz(bin as f32 + offset));
            let frame = *analyze_with(&mut analysis, &tone(48_000, hz, 0.5, 0.0, 0.45)).last().unwrap();
            let found = loudest_bin(&frame, 0);
            assert!(found.abs_diff(bin) <= 1, "{hz:.1} Hz: Stufe {found} statt {bin}");
            if offset == 0.0 {
                let level = spectrum_db(&frame, 0)[bin];
                assert!((level + 6.0).abs() < 1.0, "{hz:.1} Hz: {level} dB statt -6 dB");
            }
        }
    }
}

#[test]
fn neighbouring_bass_notes_are_separated() {
    // Nacheinander: A1 und A#1 liegen drei Stufen auseinander.
    for (hz, bin) in [(55.0, 36), (58.27, 39)] {
        let frame = *analyze(&tone(44_100, hz, 0.5, 0.0, 0.6)).last().unwrap();
        assert_eq!(loudest_bin(&frame, 0), bin);
    }
    // Gleichzeitig: über die Zeit gemittelt gibt es zwei Spitzen mit einer Senke dazwischen.
    for rate in [44_100, 48_000] {
        let frames = analyze(&chord(rate, &[55.0, 58.27], 0.4, 3.0));
        let mean: Vec<f32> = (0..60)
            .map(|bin| {
                let steady = &frames[45..];
                steady.iter().map(|f| spectrum_db(f, 0)[bin]).sum::<f32>() / steady.len() as f32
            })
            .collect();
        let dip = mean[37].min(mean[38]);
        let (low, high) = (
            mean[34..=36].iter().cloned().fold(-200.0, f32::max),
            mean[39..=41].iter().cloned().fold(-200.0, f32::max),
        );
        // Mehr als 2,8 dB sind bei 0,4 s Fenster und 1,07 Hz Stufenabstand rechnerisch nicht möglich.
        assert!(low - dip > 2.0 && high - dip > 2.0, "{:?}", &mean[30..46]);
    }
}

#[test]
fn low_notes_appear_quickly() {
    for hz in [41.2, 55.0, 82.4, 110.0, 164.8, 220.0] {
        let mut audio = Stereo::silence(48_000, 0.5);
        audio.append(&tone(48_000, hz, 0.5, 0.0, 0.5));
        let bin = scale::hz_to_nearest_bin(hz as f32).unwrap();
        let frames = analyze(&audio);
        // Bis der Ton auf 6 dB da ist.
        let there = frames.iter().find(|frame| spectrum_db(frame, 0)[bin] > -12.0).unwrap();
        let late = there.sample_pos as f64 / 48_000.0 - 0.5;
        assert!(late < 0.125, "{hz} Hz erst nach {:.0} ms", 1e3 * late);
    }
}

#[test]
fn the_delay_of_every_note_is_known() {
    // Das Spektrogramm rückt jede Stufe um `delay` zurecht. Stimmte es nicht, stünde ein Schlag dort schief.
    for bin in [12, 36, 57, 72, 90, 108, 120, 144, 180, 216, 240] {
        let hz = f64::from(scale::bin_to_hz(bin as f32));
        let mut audio = Stereo::silence(48_000, 0.5);
        audio.append(&tone(48_000, hz, 0.5, 0.0, 0.5));
        let frames = analyze(&audio);
        let there = frames.iter().find(|frame| spectrum_db(frame, 0)[bin] > -12.0).unwrap();
        let late = there.sample_pos as f32 / 48_000.0 - 0.5;
        // Ein Hop dauert 10,7 ms, bis dahin steht der Ton noch nicht im Bild.
        let more = late - spectrum::delay(bin);
        assert!((-0.001..0.014).contains(&more), "{hz:.0} Hz: {:.0} ms später als vorhergesagt", 1e3 * more);
    }
}

#[test]
fn a_loud_bass_note_does_not_fill_the_picture() {
    let frame = *analyze(&tone(48_000, 55.0, 1.0, 0.0, 0.6)).last().unwrap();
    let spectrum = spectrum_db(&frame, 0);
    // Ab einer Quinte Abstand ist der Ton mindestens 50 dB leiser.
    for (bin, level) in spectrum.iter().enumerate().filter(|(bin, _)| bin.abs_diff(36) >= 21) {
        assert!(*level < -50.0, "Stufe {bin}: {level} dB");
    }
}

#[test]
fn channels_stay_apart() {
    let frame = *analyze(&tone(48_000, 1_000.0, 0.5, -1.0, 0.5)).last().unwrap();
    assert!(frame.spectrum[0].iter().any(|v| *v > 200));
    assert!(frame.spectrum[1].iter().all(|v| *v == 0));
}

#[test]
fn the_picture_is_the_same_at_every_rate() {
    let mean = |rate: u32| -> Vec<f32> {
        let frames = analyze(&song(gt_signals::Style::Rock, rate, 4.0).audio);
        (0..SPECTRUM_BINS)
            .map(|bin| frames.iter().map(|f| spectrum_db(f, 0)[bin]).sum::<f32>() / frames.len() as f32)
            .collect()
    };
    let reference = mean(48_000);
    for rate in RATES {
        for (bin, (a, b)) in mean(rate).iter().zip(&reference).enumerate() {
            // Leise Stufen schwanken stärker, weil ein Hop bei 44,1 und 48 kHz verschieden lang ist.
            let limit = if *b > -60.0 { 2.0 } else { 4.0 };
            assert!(
                (a - b).abs() < limit || a.max(*b) < -80.0,
                "{rate} Hz, Stufe {bin}: {a:.1} statt {b:.1} dB"
            );
        }
    }
}

#[test]
fn unsupported_rates_are_reported() {
    use gt_analysis::{Analyzer, SourceFormat, UnsupportedRate};
    let result = Analyzer::new(SourceFormat { rate: 22_050, channels: 2, bits: 16 });
    assert_eq!(result.err(), Some(UnsupportedRate(22_050)));
}

#[test]
fn the_change_of_windows_leaves_no_seam() {
    // Der Ton rutscht schnell durch den Bereich, in dem die Fenster und das Schärfen ineinander übergehen (87 bis 440 Hz).
    let mut audio = sweep(48_000, 900.0, 40.0, 0.5, 0.5);
    audio.append(&Stereo::silence(48_000, 0.5));
    let frames = analyze(&audio);
    // Der Median, denn wo sich Anfang und Ende des Tons gerade auslöschen, hat jedes Spektrum einzelne tiefe Kerben.
    let jump = |bin: usize| {
        let step = |frame: &FeatureFrame| {
            let [below, above] = [bin - 1, bin].map(|bin| scale::u8_to_db(frame.spectrum[0][bin]));
            (above - below).abs()
        };
        // Nur wo etwas zu sehen ist.
        let mut loud: Vec<f32> =
            frames.iter().filter(|f| scale::u8_to_db(f.spectrum[0][bin]) > -40.0).map(step).collect();
        loud.sort_by(f32::total_cmp);
        loud[loud.len() / 2]
    };
    let around = |hz: f32| scale::hz_to_bin(hz).round() as usize;
    // Weiter oben gibt es nur ein Fenster. Stärker als dort darf es am Übergang nicht springen.
    let worst = |bins: std::ops::RangeInclusive<usize>| bins.map(jump).fold(0.0, f32::max);
    let (seam, elsewhere) = (worst(around(60.0)..=around(400.0)), worst(around(450.0)..=around(700.0)));
    println!("Größter üblicher Sprung am Übergang {seam:.2} dB, daneben {elsewhere:.2} dB");
    assert!(seam <= elsewhere, "{seam} dB statt höchstens {elsewhere} dB");
}
