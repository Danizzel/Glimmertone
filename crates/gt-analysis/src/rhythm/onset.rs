//! Mehrband-Anschlagserkennung über kurzen spektralen Fluss in logarithmischen Teilbändern (SuperFlux).

use std::{f64::consts::TAU, sync::Arc};

use gt_core::{BANDS, BASS, HIGH, HOP, MID};
use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex32};

use crate::Hop;

/// Kurzes Fenster für scharfe Zeitauflösung auch im Bass (~21–23 ms).
const WINDOW: usize = 1_024;
/// Zweifache Null-Auffüllung gibt feine Frequenzgrenzen (~22 Hz Abstand) bei gleicher Zeitauflösung.
const FFT_LEN: usize = 2_048;
const BINS: usize = FFT_LEN / 2 + 1;

/// Anzahl logarithmischer Teilbänder je Hauptband (2 im Bass: Sub-Bass 32–78 Hz und Kick-Druck 78–145 Hz,
/// 12 in den Mitten, 8 in den Höhen für ausgewogene Bewertung von Tönen und Rausch-Transienten).
const SUBBANDS_PER_BAND: [usize; BANDS] = [2, 12, 8];
const TOTAL_SUBBANDS: usize = 2 + 12 + 8;

/// Logarithmische Kompression je Band nach Normierung auf die Signal-Hüllkurve.
/// Ausgewogen zwischen Empfindlichkeit für Anschläge auf abklingenden Fahnen und Erhalt des
/// Akzentkontrasts zwischen Hauptschlägen und leisen Unterteilungen (z. B. 6/8-Achtel).
const LOG_GAMMA: [f32; BANDS] = [16.0, 18.0, 18.0];
/// Untergrenze der Normierungs-Hüllkurve (-80 dBFS), damit digitale Stille kein Rauschen verstärkt.
const ENV_FLOOR: f32 = 1e-4;
/// Effektivwert unter -96 dBFS gilt als Stille.
const SILENCE_RMS: f32 = 1.5e-5;
/// Länge des gleitenden Fensters für die adaptive Schwelle (~0,55 s).
const THRESH_WINDOW: usize = 51;

/// Absoluter Mindestfluss je Band, um Rundungs- und Fensterartefakte auszublenden.
const ABS_FLOOR: [f32; BANDS] = [0.22, 0.12, 0.12];
/// Mindestanteil der Band-Amplitude an der gesamten Band-Energie dieses Hops
/// (unterdrückt Sprung-Übersprechen von Einzeltönen am Start und weißes Rauschen im schmalen Bassband).
const MIN_BAND_SHARE: [f32; BANDS] = [0.16, 0.22, 0.14];
/// Mindestsperrzeit nach einem Anschlag in Sekunden (im Bass 135 ms gegen Schwebungsechos
/// zwischen Kick und gehaltenem Bass; erlaubt dennoch Achtel bis über 220 BPM).
const REFRACTORY_SEC: [f32; BANDS] = [0.135, 0.060, 0.050];

/// Ergebnis eines Hops aus der Anschlagserkennung.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnsetStep {
    /// Gemeldete Anschlagstärke je Band (0 = kein Anschlag in diesem Hop, sonst bis 1).
    pub onset: [f32; BANDS],
    /// Position des letzten Anschlags je Band in Samples.
    pub onset_pos: [u64; BANDS],
}

struct Subband {
    first: usize,
    weights: Vec<f32>,
}

pub struct OnsetDetector {
    plan: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    fft_in: Vec<f32>,
    fft_out_l: Vec<Complex32>,
    fft_out_r: Vec<Complex32>,
    fft_scratch: Vec<Complex32>,
    power_scale: f32,

    /// Alle 21 logarithmischen Teilbänder, geordnet nach Bass (0..1), Mitten (1..13), Höhen (13..21).
    subbands: Vec<Subband>,
    band_ranges: [(usize, usize); BANDS],

    /// Teilband-Amplituden der letzten beiden Hops für den SuperFlux-Vergleich.
    sub_curr: [f32; TOTAL_SUBBANDS],
    sub_prev1: [f32; TOTAL_SUBBANDS],
    sub_prev2: [f32; TOTAL_SUBBANDS],
    has_prev: u8,

    /// Langsam abklingende RMS-Hüllkurve für lautstärkeunabhängige Flusswerte.
    rms_env: f32,
    env_decay: f32,
    peak_decay: f32,

    /// Gleitendes Fenster der Flusswerte je Band für Quantile und Mittelwert.
    flux_ring: [Vec<f32>; BANDS],
    flux_pos: usize,
    flux_filled: usize,
    sort_buf: Vec<f32>,

    /// Zustand der Erkennung je Band.
    peak_env: [f32; BANDS],
    /// Langsame Hüllkurve der linearen Tiefband-Amplitude (unterdrückt kleine Schwebungs-Nachschwinger).
    bass_amp_env: f32,
    cooldown: [u32; BANDS],
    refractory_hops: [u32; BANDS],
    onset_pos: [u64; BANDS],
}

impl OnsetDetector {
    pub fn new(rate: u32) -> Self {
        let rate_f = rate as f32;
        let hop_sec = HOP as f32 / rate_f;
        let mut planner = RealFftPlanner::new();
        let plan = planner.plan_fft_forward(FFT_LEN);

        let window: Vec<f32> = (0..WINDOW)
            .map(|i| (0.5 - 0.5 * (TAU * (i as f64 + 0.5) / WINDOW as f64).cos()) as f32)
            .collect();
        let win_sum: f32 = window.iter().sum();
        let power_scale = (2.0 / win_sum).powi(2);

        let mut subbands = Vec::with_capacity(TOTAL_SUBBANDS);
        let mut band_ranges = [(0usize, 0usize); BANDS];

        // Bass in zwei Teilbändern: Sub-Bass (32–78 Hz) und Druckbereich (78–145 Hz, ab 112 Hz weich
        // abfallend gegen Snare-Körper um 190 Hz). Echte Kick-/Bass-Anschläge treffen 78–145 Hz sofort,
        // während Schwebungen zwischen 48-Hz-Kick und 55-Hz-Bass nur im Sub-Bass auftreten.
        let b_start = subbands.len();
        subbands.push(make_bass_subband(rate_f, 32.0, 72.0, 82.0));
        subbands.push(make_bass_subband(rate_f, 76.0, 112.0, 145.0));
        band_ranges[BASS] = (b_start, subbands.len());

        // Mitten ab 200 Hz (`BASS_MID_HZ`) bis 2500 Hz in 12 Terzbändern.
        let m_start = subbands.len();
        push_log_subbands(&mut subbands, rate_f, 200.0, 2_500.0, SUBBANDS_PER_BAND[MID]);
        band_ranges[MID] = (m_start, subbands.len());

        // Höhen (2500–16000 Hz) in 8 Terzbändern.
        let h_start = subbands.len();
        push_log_subbands(&mut subbands, rate_f, 2_500.0, 16_000.0, SUBBANDS_PER_BAND[HIGH]);
        band_ranges[HIGH] = (h_start, subbands.len());

        let refractory_hops = REFRACTORY_SEC.map(|sec| (sec / hop_sec).round().max(2.0) as u32);

        Self {
            fft_in: plan.make_input_vec(),
            fft_out_l: plan.make_output_vec(),
            fft_out_r: plan.make_output_vec(),
            fft_scratch: plan.make_scratch_vec(),
            plan,
            window,
            power_scale,
            subbands,
            band_ranges,
            sub_curr: [0.0; TOTAL_SUBBANDS],
            sub_prev1: [0.0; TOTAL_SUBBANDS],
            sub_prev2: [0.0; TOTAL_SUBBANDS],
            has_prev: 0,
            rms_env: ENV_FLOOR,
            env_decay: (-hop_sec / 1.5).exp(),
            peak_decay: (-hop_sec / 2.2).exp(),
            flux_ring: std::array::from_fn(|_| vec![0.0; THRESH_WINDOW]),
            flux_pos: 0,
            flux_filled: 0,
            sort_buf: vec![0.0; THRESH_WINDOW],
            peak_env: [0.0; BANDS],
            bass_amp_env: 0.0,
            cooldown: [0; BANDS],
            refractory_hops,
            onset_pos: [0; BANDS],
        }
    }

    pub fn reset(&mut self) {
        self.fft_in.fill(0.0);
        self.fft_out_l.fill(Complex32::ZERO);
        self.fft_out_r.fill(Complex32::ZERO);
        self.fft_scratch.fill(Complex32::ZERO);
        self.sub_curr = [0.0; TOTAL_SUBBANDS];
        self.sub_prev1 = [0.0; TOTAL_SUBBANDS];
        self.sub_prev2 = [0.0; TOTAL_SUBBANDS];
        self.has_prev = 0;
        self.rms_env = ENV_FLOOR;
        for ring in &mut self.flux_ring {
            ring.fill(0.0);
        }
        self.flux_pos = 0;
        self.flux_filled = 0;
        self.sort_buf.fill(0.0);
        self.peak_env = [0.0; BANDS];
        self.bass_amp_env = 0.0;
        self.cooldown = [0; BANDS];
        self.onset_pos = [0; BANDS];
    }

    pub fn process(&mut self, hop: &Hop) -> OnsetStep {
        let new = hop.new_samples();
        let energy: f32 =
            new[0].iter().zip(new[1]).map(|(l, r)| l * l + r * r).sum::<f32>() / (2.0 * HOP as f32);
        let rms = energy.sqrt();
        let silent = rms < SILENCE_RMS;

        // Hüllkurve mit sofortigem Anstieg und langsamem Abfall hält die Flusswerte pegelfest.
        self.rms_env = (self.rms_env * self.env_decay).max(rms).max(ENV_FLOOR);

        let latest = hop.history.latest(WINDOW);
        run_windowed_fft(
            &self.plan,
            latest[0],
            &self.window,
            &mut self.fft_in,
            &mut self.fft_out_l,
            &mut self.fft_scratch,
        );
        run_windowed_fft(
            &self.plan,
            latest[1],
            &self.window,
            &mut self.fft_in,
            &mut self.fft_out_r,
            &mut self.fft_scratch,
        );

        let p_scale = self.power_scale;
        for (sb_idx, sb) in self.subbands.iter().enumerate() {
            let mut power = 0.0f32;
            for (offset, &w) in sb.weights.iter().enumerate() {
                let k = sb.first + offset;
                let p = 0.5 * (self.fft_out_l[k].norm_sqr() + self.fft_out_r[k].norm_sqr());
                power += w * p;
            }
            self.sub_curr[sb_idx] = (power * p_scale).sqrt();
        }

        let inv_env = 1.0 / self.rms_env;
        let mut raw_flux = [0.0f32; BANDS];
        let mut band_amp = [0.0f32; BANDS];

        if !silent {
            for b in 0..BANDS {
                let (start, end) = self.band_ranges[b];
                let count = (end - start) as f32;
                let gamma = LOG_GAMMA[b];
                let mut flux_acc = 0.0f32;
                let mut power_acc = 0.0f32;
                for s in start..end {
                    let curr = self.sub_curr[s];
                    power_acc += curr * curr;
                    let mut prev = self.sub_prev1[s].max(self.sub_prev2[s]);
                    if b != BASS && self.has_prev > 0 {
                        if s > start {
                            prev = prev.max(self.sub_prev1[s - 1]).max(self.sub_prev2[s - 1]);
                        }
                        if s + 1 < end {
                            prev = prev.max(self.sub_prev1[s + 1]).max(self.sub_prev2[s + 1]);
                        }
                    }
                    let y_curr = (gamma * curr * inv_env).ln_1p();
                    let y_prev = (gamma * prev * inv_env).ln_1p();
                    let diff = (y_curr - y_prev).max(0.0);
                    if b == BASS {
                        // Druckbereich (78–145 Hz) höher gewichten als Sub-Bass (32–78 Hz),
                        // damit tiefe Schwebungs-Nachschwinger unterdrückt werden.
                        let w = if s == start { 0.32 } else { 0.68 };
                        flux_acc += w * diff;
                    } else {
                        flux_acc += diff;
                    }
                }
                raw_flux[b] = if b == BASS { flux_acc } else { flux_acc / count };
                band_amp[b] = power_acc.sqrt() * inv_env;
            }
        }

        let bass_amp_curr =
            (self.sub_curr[0] * self.sub_curr[0] + self.sub_curr[1] * self.sub_curr[1]).sqrt();
        let bass_prev0 = self.sub_prev1[0].max(self.sub_prev2[0]);
        let bass_prev1 = self.sub_prev1[1].max(self.sub_prev2[1]);
        let bass_prev = (bass_prev0 * bass_prev0 + bass_prev1 * bass_prev1).sqrt();
        let bass_amp_jump = (bass_amp_curr - bass_prev).max(0.0);
        self.bass_amp_env = (self.bass_amp_env * self.peak_decay).max(bass_amp_curr);

        self.sub_prev2 = self.sub_prev1;
        self.sub_prev1 = self.sub_curr;
        self.has_prev = self.has_prev.saturating_add(1).min(2);

        let total_band_amp =
            (band_amp[0] * band_amp[0] + band_amp[1] * band_amp[1] + band_amp[2] * band_amp[2])
                .sqrt()
                .max(1e-6);

        let mut onset = [0.0f32; BANDS];
        let filled = self.flux_filled;

        for b in 0..BANDS {
            self.cooldown[b] = self.cooldown[b].saturating_sub(1);
            self.peak_env[b] = (self.peak_env[b] * self.peak_decay).max(raw_flux[b]);

            let stats = if filled >= 5 {
                robust_stats(&self.flux_ring[b][..filled], &mut self.sort_buf[..filled])
            } else {
                FluxStats::default()
            };

            // Bei stationärem Rauschen liegt p70 im Einkanal-Bass über 0, während selbst schnelle
            // Achtel-Linien nur ~12–16 % der Hops belegen (p70 bleibt nahe 0).
            let median_gate = (stats.median * 2.8 + 4.5 * stats.mad).max(stats.median + 6.5 * stats.mad);
            let p70_gate = stats.p70 * 3.2 + 3.5 * (stats.p70 - stats.median);
            let mean_gate = stats.mean * 1.6 + ABS_FLOOR[b];
            let peak_gate = self.peak_env[b] * if b == BASS { 0.28 } else { 0.20 };
            let thresh = median_gate.max(p70_gate).max(mean_gate).max(peak_gate).max(ABS_FLOOR[b]);

            // Sofortige Auslösung an der steigenden Flanke spart 1 Hop (~11 ms) Verzögerung;
            // die Sperrzeit garantiert exakt einen Frame je Anschlag.
            // Im Bass muss zusätzlich ein spürbarer linearer Amplitudensprung vorliegen,
            // damit leise Schwebungs-Nachschwinger zwischen Kick und Bass nicht erneut auslösen.
            let band_share = band_amp[b] / total_band_amp;
            let enough_energy =
                band_share >= MIN_BAND_SHARE[b] && (b != BASS || bass_amp_jump >= 0.16 * self.bass_amp_env);
            if !silent && enough_energy && raw_flux[b] > thresh && self.cooldown[b] == 0 {
                let ref_peak = self.peak_env[b].max(ABS_FLOOR[b] * 2.5);
                onset[b] = (raw_flux[b] / ref_peak).clamp(0.10, 1.0);
                self.cooldown[b] = self.refractory_hops[b];

                // Korrektur der Fenster-Verzögerung (~0,75 Hops ~ 8 ms).
                let lag_samples = (0.75 * HOP as f32).round() as u64;
                self.onset_pos[b] = hop.end_pos().saturating_sub(lag_samples);
            }

            self.flux_ring[b][self.flux_pos] = raw_flux[b];
        }

        self.flux_pos = (self.flux_pos + 1) % THRESH_WINDOW;
        if self.flux_filled < THRESH_WINDOW {
            self.flux_filled += 1;
        }

        OnsetStep { onset, onset_pos: self.onset_pos }
    }
}

fn run_windowed_fft(
    plan: &Arc<dyn RealToComplex<f32>>,
    samples: &[f32],
    window: &[f32],
    input: &mut [f32],
    output: &mut [Complex32],
    scratch: &mut [Complex32],
) {
    for (slot, (&x, &w)) in input[..WINDOW].iter_mut().zip(samples.iter().zip(window)) {
        *slot = x * w;
    }
    input[WINDOW..].fill(0.0);
    plan.process_with_scratch(input, output, scratch).expect("Puffergrößen stammen vom selben FFT-Plan");
}

/// Ein breites Tiefen-Energieband mit flachem Durchlass bis `f_taper` und weichem Abfall bis `f_high`.
fn make_bass_subband(rate: f32, f_low: f32, f_taper: f32, f_high: f32) -> Subband {
    let df = rate / FFT_LEN as f32;
    let first = (f_low / df).ceil().max(1.0) as usize;
    let last = ((f_high / df).floor() as usize).min(BINS - 1);
    let weights: Vec<f32> = (first..=last)
        .map(|k| {
            let hz = k as f32 * df;
            if hz <= f_taper {
                1.0
            } else {
                let t = ((hz - f_taper) / (f_high - f_taper)).clamp(0.0, 1.0);
                (0.5 + 0.5 * (std::f32::consts::PI * t).cos()).powi(2)
            }
        })
        .collect();
    Subband { first, weights }
}

/// Erzeugt `count` logarithmisch verteilte Leistungs-Teilbänder (mit anteiligen Rändern).
fn push_log_subbands(out: &mut Vec<Subband>, rate: f32, f_low: f32, f_high: f32, count: usize) {
    let df = rate / FFT_LEN as f32;
    let ratio = (f_high / f_low).powf(1.0 / count as f32);
    for i in 0..count {
        let lo = f_low * ratio.powi(i as i32);
        let hi = lo * ratio;
        let first = (lo / df).floor().max(1.0) as usize;
        let last = ((hi / df).ceil() as usize).min(BINS - 1).max(first);
        let weights: Vec<f32> = (first..=last)
            .map(|k| {
                let bin_lo = (k as f32 - 0.5) * df;
                let bin_hi = (k as f32 + 0.5) * df;
                ((bin_hi.min(hi) - bin_lo.max(lo)) / df).clamp(0.0, 1.0)
            })
            .collect();
        out.push(Subband { first, weights });
    }
}

#[derive(Clone, Copy, Default)]
struct FluxStats {
    median: f32,
    mad: f32,
    p70: f32,
    mean: f32,
}

/// Liefert Median, MAD, 70.-Perzentil und Mittelwert ohne Speicheranforderung.
fn robust_stats(values: &[f32], scratch: &mut [f32]) -> FluxStats {
    let n = values.len();
    let mut sum = 0.0f32;
    for (dst, &v) in scratch.iter_mut().zip(values) {
        *dst = v;
        sum += v;
    }
    let mean = sum / n as f32;
    scratch.sort_unstable_by(f32::total_cmp);
    let median = scratch[n / 2];
    let p70 = scratch[(n * 7) / 10];
    for (dst, &v) in scratch.iter_mut().zip(values) {
        *dst = (v - median).abs();
    }
    scratch.sort_unstable_by(f32::total_cmp);
    let mad = scratch[n / 2];
    FluxStats { median, mad, p70, mean }
}
