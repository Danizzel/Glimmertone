//! Log-Spektrum links und rechts, 36 Stufen pro Oktave.
//!
//! - Unter etwa 5 kHz hat jede Stufe ihr eigenes Fenster, gewonnen aus einer einzigen großen FFT mit vorab berechneten Kernen
//!   (Constant-Q nach Brown/Puckette). Oben ist es ein Hann-Fenster mit 34 Schwingungen, das trennt Halbtöne.
//! - Für tiefe Töne wäre das zu träge, sie kämen 150 bis 200 ms nach dem Schlag. Dort hat das Fenster die Form eines
//!   Gammatonfilters, wie im Ohr: Das Neueste zählt am meisten, Älteres klingt aus. Das ist doppelt so schnell, trennt aber schlechter.
//!   Darum prüfen die tiefen Stufen zusätzlich, ob der Ton, den sie hören, wirklich ihrer ist ([`Kernel::apply`]).
//!   Beides läuft nach oben gleitend aus, sonst sähe man eine Naht.
//! - Darüber liegen die Stufen weiter auseinander als eine kurze FFT auflöst. Dort wird die Leistung aufsummiert.

use std::{f64::consts::TAU, ops::Range, sync::Arc};

use gt_core::{BINS_PER_OCTAVE, FeatureFrame, SPECTRUM_BINS, scale};
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};

use crate::Hop;

const LONG_FFT: usize = 32_768;
const SHORT_FFT: usize = 2_048;
/// Fenster der kurzen FFT, zwei Hops lang. Kürzer dürfte es nicht sein, sonst fehlte Ton zwischen den Hops.
const SHORT_WINDOW: usize = 1_024;
/// Schwingungen je Hann-Fenster.
const CYCLES: f64 = 34.0;
/// Bandbreite der Gammatonfenster als Anteil der Tonhöhe, am unteren und oberen Ende von `DEEP_HZ`. Unten zählt die Schnelligkeit, dort
/// gleicht das Schärfen die Breite aus. So ist ein Ton einen Halbton daneben überall 18 bis 20 dB leiser.
const WIDTHS: [f64; 2] = [0.055, 0.035];
/// Darunter bleibt die Bandbreite gleich, sonst würde der tiefste Bass wieder träge.
const LOWEST_HZ: f64 = 80.0;
/// Bis hierhin schärfen die Stufen ganz, ab dort gar nicht.
const DEEP_HZ: [f64; 2] = [87.0, 220.0];
/// Bis hierhin gilt das Gammatonfenster, ab dort das Hann-Fenster.
const LOW_HZ: [f64; 2] = [220.0, 440.0];
/// Kernteile unter diesem Anteil des größten fallen weg.
const THRESHOLD: f32 = 3e-4;

/// Gewichte einer Stufe im Spektrum der langen FFT.
struct Kernel {
    first: usize,
    weights: Vec<Complex32>,
    /// Mitte der Stufe, gezählt ab `first`, und ihre Bandbreite, beide in Bins der langen FFT.
    center: f32,
    width: f32,
    /// Wie stark sie Nachbartöne zusätzlich dämpft, 0 bis 1.
    sharpen: f32,
}

impl Kernel {
    /// Betrag der Stufe, 1.0 = Sinus mit Vollaussteuerung.
    fn apply(&self, spectrum: &[Complex32]) -> f32 {
        let bins = &spectrum[self.first..self.first + self.weights.len()];
        let parts = bins.iter().zip(&self.weights).map(|(x, w)| x * w);
        if self.sharpen == 0.0 {
            return parts.sum::<Complex32>().norm();
        }
        let (mut sum, mut moment) = (Complex32::ZERO, Complex32::ZERO);
        for (i, part) in parts.enumerate() {
            sum += part;
            moment += part * (i as f32 - self.center);
        }
        // Der Schwerpunkt sagt, welchen Ton die Stufe wirklich hört. Liegt er daneben, ist es der Nachbar, und sie dämpft ihn ein
        // zweites Mal so stark, wie es das Fenster schon tut. Das trennt doppelt so gut und kostet keine Zeit.
        let off = (moment / sum).re / self.width;
        sum.norm() * (1.0 + off * off).powf(-1.5 * self.sharpen)
    }
}

/// Stufe, die über die Leistung der kurzen FFT läuft.
struct PowerBand {
    first: usize,
    weights: Vec<f32>,
}

struct Fft {
    plan: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Fft {
    fn new(planner: &mut RealFftPlanner<f32>, len: usize) -> Self {
        let plan = planner.plan_fft_forward(len);
        Self {
            input: plan.make_input_vec(),
            output: plan.make_output_vec(),
            scratch: plan.make_scratch_vec(),
            plan,
        }
    }

    /// Legt `samples` an das Ende des Eingangs, davor stehen Nullen.
    fn run(&mut self, samples: impl ExactSizeIterator<Item = f32>) -> &[Complex32] {
        let start = self.input.len() - samples.len();
        self.input[..start].fill(0.0);
        self.input[start..].iter_mut().zip(samples).for_each(|(slot, x)| *slot = x);
        self.plan
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("Puffergrößen stammen vom selben Plan");
        &self.output
    }
}

/// Füllt `spectrum`.
pub struct Spectrum {
    long: Fft,
    short: Fft,
    short_window: Vec<f32>,
    /// Ein Kern je Stufe, beginnend bei Stufe 0.
    kernels: Vec<Kernel>,
    /// Alle Stufen nach `kernels`.
    bands: Vec<PowerBand>,
}

fn bin_hz(bin: f64) -> f64 {
    f64::from(gt_core::SPECTRUM_F_MIN) * (bin / BINS_PER_OCTAVE as f64).exp2()
}

fn hann(x: f64) -> f64 {
    0.5 - 0.5 * (TAU * x).cos()
}

impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let rate_hz = f64::from(rate);
        let mut planner = RealFftPlanner::new();
        let mut long = Fft::new(&mut planner, LONG_FFT);
        let short = Fft::new(&mut planner, SHORT_FFT);

        // Ab hier ist der Abstand der Stufen größer als die Auflösung der kurzen FFT (2 / Fensterdauer).
        let resolution = 2.0 * rate_hz / SHORT_WINDOW as f64;
        let split = (0..SPECTRUM_BINS)
            .find(|bin| bin_hz(*bin as f64 + 0.5) - bin_hz(*bin as f64 - 0.5) > resolution)
            .unwrap_or(SPECTRUM_BINS);

        let max_window = crate::History::new(rate).capacity();
        let kernels =
            (0..split).map(|bin| make_kernel(&mut long, bin_hz(bin as f64), rate_hz, max_window)).collect();

        let short_window: Vec<f32> =
            (0..SHORT_WINDOW).map(|i| hann((i as f64 + 0.5) / SHORT_WINDOW as f64) as f32).collect();
        let bands = (split..SPECTRUM_BINS).map(|bin| make_band(bin, rate_hz, &short_window)).collect();
        Self { long, short, short_window, kernels, bands }
    }

    /// Hält keinen Zustand zwischen den Hops, nur Arbeitspuffer. Die werden geleert.
    pub fn reset(&mut self) {
        for fft in [&mut self.long, &mut self.short] {
            fft.input.fill(0.0);
            fft.output.fill(Complex32::ZERO);
            fft.scratch.fill(Complex32::ZERO);
        }
    }

    pub fn process(&mut self, hop: &Hop, frame: &mut FeatureFrame) {
        let long = hop.history.latest(hop.history.capacity());
        let short = hop.history.latest(SHORT_WINDOW);
        for (channel, out) in frame.spectrum.iter_mut().enumerate() {
            let (low, high) = out.split_at_mut(self.kernels.len());

            let spectrum = self.long.run(long[channel].iter().copied());
            for (slot, kernel) in low.iter_mut().zip(&self.kernels) {
                *slot = scale::db_to_u8(scale::amplitude_to_db(kernel.apply(spectrum)));
            }

            let windowed = short[channel].iter().zip(&self.short_window).map(|(x, w)| x * w);
            let spectrum = self.short.run(windowed);
            for (slot, band) in high.iter_mut().zip(&self.bands) {
                let bins = &spectrum[band.first..band.first + band.weights.len()];
                let power: f32 = bins.iter().zip(&band.weights).map(|(x, w)| w * x.norm_sqr()).sum();
                *slot = scale::db_to_u8(scale::amplitude_to_db(power.sqrt()));
            }
        }
    }
}

/// Bandbreite des Gammatonfensters für den Ton `hz`.
fn bandwidth(hz: f64) -> f64 {
    let [low, high] = WIDTHS;
    (low + (high - low) * rise(hz, DEEP_HZ)) * hz.max(LOWEST_HZ)
}

/// Gleitet von 0 am unteren Ende des Bereichs zu 1 am oberen.
fn rise(hz: f64, [from, to]: [f64; 2]) -> f64 {
    let share = ((hz / from).log2() / (to / from).log2()).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// Gewicht eines Samples im Fenster für den Ton `hz`. `age` ist sein Alter in Sekunden, `longest` das des ältesten.
fn window(hz: f64, age: f64, longest: f64) -> f64 {
    let hann = |length: f64| if age < length { 2.0 / length * hann(age / length) } else { 0.0 };
    let gammatone = || {
        let decay = TAU * bandwidth(hz);
        // Am Ende des Puffers läuft es weich aus.
        let rest = ((longest - age) / (0.1 * longest)).min(1.0);
        0.5 * decay.powi(3) * age * age * (-decay * age).exp() * rest
    };
    // Beide haben die Fläche 1, daher lassen sie sich mischen.
    let length = (CYCLES / hz).min(longest);
    match rise(hz, LOW_HZ) {
        0.0 => gammatone(),
        1.0 => hann(length),
        share => (1.0 - share) * gammatone() + share * hann(length),
    }
}

/// So viele Sekunden nach seinem Anfang steht ein Ton zur Hälfte im Spektrum. Tiefe Töne brauchen länger. Wer Spektren nebeneinander
/// zeigt, gleicht das damit aus, sonst stünde ein Schlag schief im Bild.
pub fn delay(bin: usize) -> f32 {
    const STEP: f64 = 5e-4;
    let hz = shortest(bin_hz(bin as f64), 48_000.0);
    let (mut there, mut age) = (0.0, 0.0);
    while there < 0.5 {
        there += STEP * window(hz, age + 0.5 * STEP, gt_core::MAX_BUFFER_SECONDS);
        age += STEP;
    }
    age as f32
}

/// Ab dieser Höhe bleibt das Fenster gleich lang. Kürzer dürfte es nicht werden, sonst fehlte Ton zwischen den Hops.
fn shortest(hz: f64, rate: f64) -> f64 {
    hz.min(CYCLES * rate / SHORT_WINDOW as f64)
}

/// Kern für den Ton `hz`. Das Fenster ist höchstens `longest` Samples lang und endet beim neuesten.
fn make_kernel(fft: &mut Fft, hz: f64, rate: f64, longest: usize) -> Kernel {
    let turns = hz / rate;
    let heard = shortest(hz, rate);
    let age = |i: usize| ((longest - i) as f64 - 0.5) / rate;
    let shape: Vec<f64> = (0..longest).map(|i| window(heard, age(i), longest as f64 / rate)).collect();
    // Ein Sinus mit Amplitude 1 ergibt nach Fenster und Drehung die halbe Fenstersumme.
    let gain = 2.0 / shape.iter().sum::<f64>();
    let rotated = |part: fn(f64) -> f64| -> Vec<f32> {
        shape
            .iter()
            .enumerate()
            .map(|(i, w)| (gain * w * part((turns * i as f64).fract() * TAU)) as f32)
            .collect()
    };
    // Parseval: Summe x·k über die Zeit = Summe X·conj(K) / N über die Frequenz. Der Kern ist
    // k = cos - i·sin, sein negativer Frequenzanteil ist vernachlässigbar.
    let cos = fft.run(rotated(f64::cos).into_iter()).to_vec();
    let sin = fft.run(rotated(f64::sin).into_iter()).to_vec();
    let weights: Vec<Complex32> =
        cos.iter().zip(&sin).map(|(c, s)| (c + Complex32::i() * s).conj() / LONG_FFT as f32).collect();
    let Range { start, end } = significant(&weights, THRESHOLD);
    Kernel {
        first: start,
        weights: weights[start..end].to_vec(),
        center: (turns * LONG_FFT as f64 - start as f64) as f32,
        width: (bandwidth(hz) / rate * LONG_FFT as f64) as f32,
        sharpen: 1.0 - rise(hz, DEEP_HZ) as f32,
    }
}

/// Bereich, außerhalb dessen alle Gewichte vernachlässigbar sind.
fn significant(weights: &[Complex32], threshold: f32) -> Range<usize> {
    let limit = threshold * weights.iter().map(|w| w.norm()).fold(0.0, f32::max);
    let start = weights.iter().position(|w| w.norm() >= limit).unwrap_or(0);
    let end = weights.iter().rposition(|w| w.norm() >= limit).map_or(0, |i| i + 1);
    start..end
}

/// Summiert die Leistung zwischen den Mitten zu den Nachbarstufen, mit anteiligen Rändern.
fn make_band(bin: usize, rate: f64, window: &[f32]) -> PowerBand {
    let fft_bin = |bin: f64| bin_hz(bin) * SHORT_FFT as f64 / rate;
    let (low, high) = (fft_bin(bin as f64 - 0.5), fft_bin(bin as f64 + 0.5));
    let first = (low + 0.5).floor() as usize;
    let last = ((high + 0.5).floor() as usize).min(SHORT_FFT / 2);
    // Ein Sinus mit Amplitude 1 verteilt diese Leistung auf seine Hauptkeule.
    let sine_power = SHORT_FFT as f64 * window.iter().map(|w| f64::from(w * w)).sum::<f64>() / 4.0;
    let weights = (first..=last)
        .map(|k| {
            let covered = (k as f64 + 0.5).min(high) - (k as f64 - 0.5).max(low);
            (covered.max(0.0) / sine_power) as f32
        })
        .collect();
    PowerBand { first, weights }
}
