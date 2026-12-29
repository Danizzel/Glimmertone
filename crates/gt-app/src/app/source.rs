//! Holt den Windows-Ton, analysiert ihn im Aufnahme-Thread und reicht die Merkmale weiter.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
};

use gt_analysis::{Analyzer, SourceFormat};
use gt_audio::{Capture, CaptureState, DeviceChoice, StreamFormat, now_100ns};
use gt_core::FeatureFrame;

/// So viele Frames warten höchstens, etwa bei verdecktem Fenster. Das sind rund fünf Sekunden.
const QUEUE: usize = 512;

pub struct Source {
    capture: Capture,
    /// Warum sich der Ton nicht analysieren lässt.
    analysis_error: Arc<Mutex<Option<String>>>,
    incoming: mpsc::Receiver<Box<FeatureFrame>>,
    /// Frames, deren Zeitpunkt wegen des Versatzes noch nicht gekommen ist.
    waiting: VecDeque<Box<FeatureFrame>>,
    /// Zeitpunkt des zuletzt gezeigten Frames.
    shown_100ns: Option<i64>,
}

impl Source {
    pub fn start(device: DeviceChoice) -> Self {
        let (sender, incoming) = mpsc::sync_channel(QUEUE);
        let analysis_error = Arc::new(Mutex::new(None));
        let error = analysis_error.clone();
        let mut current: Option<StreamFormat> = None;
        let mut analyzer: Option<Analyzer> = None;
        let capture = Capture::start(device, move |packet| {
            if current != Some(packet.format) {
                current = Some(packet.format);
                let StreamFormat { rate, channels, bits } = packet.format;
                let created = Analyzer::new(SourceFormat { rate, channels, bits });
                let message = created.as_ref().err().map(ToString::to_string);
                analyzer = created.ok();
                *error.lock().unwrap_or_else(|e| e.into_inner()) = message;
            }
            let Some(analyzer) = &mut analyzer else { return };
            if packet.discontinuity {
                analyzer.reset();
            }
            analyzer.push(packet.samples, packet.time_100ns, |frame| {
                // Ist die Schlange voll, schaut niemand zu. Dann darf der Frame verfallen.
                let _ = sender.try_send(Box::new(*frame));
            });
        });
        Self { capture, analysis_error, incoming, waiting: VecDeque::new(), shown_100ns: None }
    }

    pub fn select(&self, device: DeviceChoice) {
        self.capture.select(device);
    }

    pub fn state(&self) -> CaptureState {
        self.capture.state()
    }

    /// Übergibt alle fälligen Frames der Reihe nach und liefert das Alter des neuesten in Sekunden.
    /// `delay` in Sekunden verzögert das Bild, bis der Ton auch zu hören ist.
    pub fn poll(&mut self, delay: f32, mut show: impl FnMut(&FeatureFrame)) -> f32 {
        self.waiting.extend(self.incoming.try_iter());
        let due = now_100ns() - (f64::from(delay) * 1e7) as i64;
        while let Some(frame) = self.waiting.pop_front_if(|frame| frame.time_100ns <= due) {
            show(&frame);
            self.shown_100ns = Some(frame.time_100ns);
        }
        self.shown_100ns.map_or(f32::INFINITY, |shown| (due - shown) as f32 / 1e7)
    }

    /// Hinweis für das Bild, wenn gerade kein Ton ankommen kann.
    pub fn problem(&self) -> Option<String> {
        match self.state() {
            CaptureState::ExclusiveInUse { device } => Some(format!(
                "„{}“ ist exklusiv belegt, Windows gibt den Ton dann nicht weiter. Bitte den Exclusive Mode im Player ausschalten",
                device.name
            )),
            CaptureState::NoDevice => Some("Kein Ausgabegerät gefunden".into()),
            CaptureState::Error(message) => Some(message),
            CaptureState::Starting | CaptureState::Running { .. } => {
                self.analysis_error.lock().unwrap_or_else(|e| e.into_inner()).clone()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gt_audio::{PlayConfig, PlayMode, Playback, SampleFormat, find_output_device};

    use super::*;

    /// Ganzer Weg vom Windows-Ton bis zum Merkmal, nur auf dem virtuellen Kabel und leise.
    #[test]
    #[ignore = "Gerätetest auf virtuellem CABLE Input (VB-CABLE)"]
    fn windows_sound_becomes_features_quickly() {
        let device = find_output_device("CABLE Input").expect("VB-CABLE");
        let choice = DeviceChoice::Id(device.id);
        let tone = gt_signals::tone(48_000, 1_000.0, 0.01, 0.0, 2.0);
        let mut source = Source::start(choice.clone());
        let config = PlayConfig {
            device: choice,
            mode: PlayMode::Shared,
            format: SampleFormat::Float32,
            rate: 48_000,
            buffer_ms: None,
        };
        let playback = Playback::start(config, tone.left, tone.right).unwrap();
        let (mut ages, mut loudest) = (Vec::new(), 0);
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(1_500) {
            source.poll(0.0, |frame| {
                ages.push((now_100ns() - frame.time_100ns) as f32 / 1e4);
                let spectrum = &frame.spectrum[0];
                loudest = (0..spectrum.len()).max_by_key(|bin| spectrum[*bin]).unwrap();
            });
            std::thread::sleep(Duration::from_millis(1));
        }
        playback.stop().unwrap();
        assert!((gt_core::scale::bin_to_hz(loudest as f32) / 1_000.0 - 1.0).abs() < 0.02, "Stufe {loudest}");
        assert!(ages.len() > 100, "{} Frames", ages.len());
        ages.sort_by(f32::total_cmp);
        let (median, late) = (ages[ages.len() / 2], ages[ages.len() * 95 / 100]);
        println!("Hop-Ende bis Programm: Median {median:.1} ms, 95 % unter {late:.1} ms");
        assert!(median < 25.0 && late < 40.0, "Median {median} ms, 95 % {late} ms");
    }
}
