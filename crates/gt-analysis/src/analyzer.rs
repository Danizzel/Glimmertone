use gt_core::{FeatureFrame, HOP, flags};

use crate::{
    History, Hop, decimate::Halver, levels::Levels, rhythm::Rhythm, scope::Scope, spectrum::Spectrum,
    wave::Wave,
};

/// Gleitkomma-Ton darf über 1 gehen, mehr als 12 dB darüber ist nie Musik.
const MAX_SAMPLE: f32 = 4.0;

/// Format der Quelle, wie es im Frame angezeigt wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceFormat {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
}

/// Die Abtastrate ist kein Vielfaches (1, 2, 4, 8) von 44,1 oder 48 kHz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnsupportedRate(pub u32);

impl std::fmt::Display for UnsupportedRate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Abtastrate {} Hz wird nicht unterstützt", self.0)
    }
}

impl std::error::Error for UnsupportedRate {}

/// Komplette Analyse eines Tonstroms.
pub struct Analyzer {
    halvers: Vec<Halver>,
    history: History,
    /// Neue Samples seit dem letzten Frame.
    pending: usize,
    frame: Box<FeatureFrame>,
    levels: Levels,
    spectrum: Spectrum,
    scope: Scope,
    wave: Wave,
    rhythm: Rhythm,
}

impl Analyzer {
    pub fn new(source: SourceFormat) -> Result<Self, UnsupportedRate> {
        let halvings = (0..4u32)
            .find(|n| [44_100, 48_000].iter().any(|base| base << n == source.rate))
            .ok_or(UnsupportedRate(source.rate))?;
        let rate = source.rate >> halvings;
        let mut frame = Box::new(FeatureFrame::silent());
        frame.sample_rate = rate;
        frame.hop = HOP as u32;
        frame.source_rate = source.rate;
        frame.source_channels = source.channels;
        frame.source_bits = source.bits;
        Ok(Self {
            halvers: (0..halvings).map(|_| Halver::new()).collect(),
            history: History::new(rate),
            pending: 0,
            frame,
            levels: Levels::new(rate),
            spectrum: Spectrum::new(rate),
            scope: Scope::new(rate),
            wave: Wave::new(rate),
            rhythm: Rhythm::new(rate),
        })
    }

    /// Nimmt Ton entgegen und ruft `sink` für jeden fertigen Frame auf.
    /// `time_100ns` ist der Zeitpunkt des ersten Samples (QPC), 0 = unbekannt.
    pub fn push(&mut self, input: &[[f32; 2]], time_100ns: i64, mut sink: impl FnMut(&FeatureFrame)) {
        let ticks = 1e7 / f64::from(self.frame.source_rate);
        for (i, sample) in input.iter().enumerate() {
            // Unsinnige Werte würden sich sonst in den Filtern festsetzen.
            let clean = sample.map(|x| if x.is_finite() { x.clamp(-MAX_SAMPLE, MAX_SAMPLE) } else { 0.0 });
            let Some(sample) = self.halvers.iter_mut().try_fold(clean, |x, halver| halver.push(x)) else {
                continue;
            };
            self.history.push(sample);
            self.pending += 1;
            if self.pending == HOP {
                self.pending = 0;
                self.frame.time_100ns =
                    if time_100ns == 0 { 0 } else { time_100ns + ((i + 1) as f64 * ticks) as i64 };
                self.step();
                sink(&self.frame);
                self.frame.frame_index += 1;
                self.frame.flags = 0;
            }
        }
    }

    /// Verkürzt den Tonpuffer um `seconds` und beginnt neu. So viel Ton darf dann außerhalb der Analyse liegen,
    /// ohne dass zusammen mehr als [`gt_core::MAX_BUFFER_SECONDS`] im Speicher ist.
    pub fn reserve(&mut self, seconds: f64) {
        let kept = (gt_core::MAX_BUFFER_SECONDS - seconds).max(0.0) * f64::from(self.frame.sample_rate);
        self.history.keep(kept as usize);
        self.reset();
    }

    fn step(&mut self) {
        let hop = Hop { history: &self.history };
        let frame = &mut *self.frame;
        frame.sample_pos = hop.end_pos();
        frame.flags &= flags::DISCONTINUITY;
        self.levels.process(&hop, frame);
        self.spectrum.process(&hop, frame);
        self.scope.process(&hop, frame);
        self.wave.process(&hop, frame);
        // Zuletzt, denn der Rhythmus nutzt das fertige Spektrum.
        self.rhythm.process(&hop, frame);
    }

    /// Nach einem Aussetzer: löscht allen Ton und alle Zustände. Der nächste Frame meldet die Lücke.
    pub fn reset(&mut self) {
        self.halvers.iter_mut().for_each(Halver::reset);
        self.history.clear();
        self.pending = 0;
        self.levels.reset();
        self.spectrum.reset();
        self.scope.reset();
        self.wave.reset();
        self.rhythm.reset();
        self.frame.flags = flags::DISCONTINUITY;
    }
}
