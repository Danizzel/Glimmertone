//! Anschläge in Bass, Mitten und Höhen.

mod onset;

use gt_core::FeatureFrame;

use crate::Hop;

use self::onset::OnsetDetector;

/// Füllt `onset` und `onset_pos`.
pub struct Rhythm {
    onset: OnsetDetector,
}

impl Rhythm {
    /// `rate` ist die Rate der Analyse (44,1 oder 48 kHz).
    pub fn new(rate: u32) -> Self {
        Self { onset: OnsetDetector::new(rate) }
    }

    /// Vergisst alles nach einem Aussetzer.
    pub fn reset(&mut self) {
        self.onset.reset();
    }

    pub fn process(&mut self, hop: &Hop, frame: &mut FeatureFrame) {
        let step = self.onset.process(hop);
        frame.onset = step.onset;
        frame.onset_pos = step.onset_pos;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gt_core::{FeatureFrame, HOP};
    use gt_signals::{Style, song};

    use super::Rhythm;
    use crate::{History, Hop, spectrum::Spectrum};

    #[test]
    fn direct_reset_matches_fresh_instance_bit_for_bit() {
        let a = song(Style::Electronic, 48_000, 8.0).audio;
        let b = song(Style::Waltz, 48_000, 10.0).audio;

        let run = |rhythm: &mut Rhythm, audio: &gt_signals::Stereo| -> Vec<FeatureFrame> {
            let mut history = History::new(audio.rate);
            let mut spectrum = Spectrum::new(audio.rate);
            let mut frame = FeatureFrame::silent();
            frame.sample_rate = audio.rate;
            frame.hop = HOP as u32;
            let mut out = Vec::new();
            for (i, (&l, &r)) in audio.left.iter().zip(&audio.right).enumerate() {
                history.push([l, r]);
                if (i + 1) % HOP == 0 {
                    let hop = Hop { history: &history };
                    frame.sample_pos = hop.end_pos();
                    spectrum.process(&hop, &mut frame);
                    rhythm.process(&hop, &mut frame);
                    out.push(frame);
                }
            }
            out
        };

        let mut fresh = Rhythm::new(48_000);
        let mut reused = Rhythm::new(48_000);
        let _ = run(&mut reused, &a);
        reused.reset();

        let expected = run(&mut fresh, &b);
        let actual = run(&mut reused, &b);
        assert_eq!(expected.len(), actual.len());
        for (i, (e, a)) in expected.iter().zip(&actual).enumerate() {
            assert_eq!(e.as_bytes(), a.as_bytes(), "Frame {i} weicht nach reset() ab");
        }
    }

    #[test]
    fn process_stays_under_hop_time_budget() {
        let audio = song(Style::Electronic, 48_000, 20.0).audio;
        let mut history = History::new(48_000);
        let mut spectrum = Spectrum::new(48_000);
        let mut rhythm = Rhythm::new(48_000);
        let mut frame = FeatureFrame::silent();
        frame.sample_rate = 48_000;
        frame.hop = HOP as u32;

        // Erst Spektren vorab erzeugen, dann ausschließlich `Rhythm::process` messen.
        let mut spectra = Vec::new();
        for (i, (&l, &r)) in audio.left.iter().zip(&audio.right).enumerate() {
            history.push([l, r]);
            if (i + 1) % HOP == 0 {
                let hop = Hop { history: &history };
                spectrum.process(&hop, &mut frame);
                spectra.push(frame.spectrum);
            }
        }

        history.clear();
        let mut hop_ns = Vec::with_capacity(spectra.len());
        let mut hops = 0usize;
        for (i, (&l, &r)) in audio.left.iter().zip(&audio.right).enumerate() {
            history.push([l, r]);
            if (i + 1) % HOP == 0 && hops < spectra.len() {
                let hop = Hop { history: &history };
                frame.sample_pos = hop.end_pos();
                frame.spectrum = spectra[hops];
                let t0 = Instant::now();
                rhythm.process(&hop, &mut frame);
                hop_ns.push(t0.elapsed().as_nanos());
                hops += 1;
            }
        }

        let total_ns: u128 = hop_ns.iter().sum();
        hop_ns.sort_unstable();
        let avg_us = total_ns as f64 / hops as f64 / 1_000.0;
        let p50_us = hop_ns[hops / 2] as f64 / 1_000.0;
        let p99_us = hop_ns[(hops * 99) / 100] as f64 / 1_000.0;
        let max_us = *hop_ns.last().unwrap_or(&0) as f64 / 1_000.0;
        println!(
            "PERF_RHYTHM hops={hops} avg={avg_us:.2} us p50={p50_us:.2} us p99={p99_us:.2} us max={max_us:.2} us"
        );
        assert!(avg_us < 100.0, "Mittlere Rechenzeit {avg_us:.2} us >= 100 us");
    }
}
