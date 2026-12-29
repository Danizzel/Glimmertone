//! Die führende Melodie: meist der Gesang, sonst das Instrument, das sich am klarsten abhebt. Ob ein Mensch singt, lässt sich ohne
//! Trennung der Stimmen nicht sicher sagen, wohl aber, welche Tonhöhe gerade führt.
//!
//! Weg je Analyseschritt (ohne Blick in die Zukunft und ohne Speicheranforderung):
//! 1. Stereomitte gegen den Gesamtmix betonen und auf die dB-Skala bringen.
//! 2. Lokalen Frequenzboden und asymmetrischen zeitlichen Hintergrund bestimmen; schmale Tonspitzen (auch neue Spitzen
//!    auf der Flanke eines stehenden Akkords) extrahieren, stehende Begleitspitzen dämpfen und gemeinsame Tonhöhenbewegung messen.
//! 3. Obertonsumme im Gesangs- und Präsenzband mit präsenzbasierter Unterton-Sperre (schont Formant-Lücken) und Oktavschutz.
//! 4. Kontrastgeführtes, skaleninvariantes Vorwärts-Viterbi: folgt klaren Melodietönen rasch und gleitet ruhig über Konsonanten und Schläge hinweg.

use gt_core::{BASS, MID, flags, scale};

use crate::{Visual, visual::blend};

/// Tiefste betrachtete Tonhöhe: Stufe 60 entspricht 87,3 Hz (F2, tiefe Bariton- und Gitarrenlage).
/// Darunter liegen fast nur Bassdrum und E-Bass-Grundtöne.
const MIN_BIN: usize = 60;
/// Höchste betrachtete Tonhöhe: Stufe 192 entspricht 1108,7 Hz (C#6, obere Sopran- und Melodielage).
const MAX_BIN: usize = 192;
/// Zahl der verfolgten Tonhöhenstufen (44 Halbtöne bei 3 Stufen je Halbton).
const TRACK_BINS: usize = MAX_BIN - MIN_BIN;
/// Oberste genutzte Spektrumstufe: Stufe 270 entspricht ~5,0 kHz.
/// Darüber wechselt `gt-analysis` auf grobe Kurzzeit-Bänder, in denen Obertöne verschwimmen und Becken dominieren.
const USED_BINS: usize = 270;
/// Ab Stufe 132 (~350 Hz) ist die CQT-Verzögerung über alle Obertöne kurz genug (13 bis 50 ms),
/// sodass sich Obertöne bei Vibrato gleichphasig bewegen.
const COH_MIN_BIN: f32 = 132.0;

/// Bis zum 16. Oberton trennt das 34-Schwingungen-CQT benachbarte Obertöne noch (ab 1,1 Halbtönen Abstand),
/// und tiefe Männerstimmen (110 Hz) erreichen damit noch das Formantband um 1,7 bis 2,5 kHz.
const HARMONICS: usize = 16;
/// Abstände der ersten 16 Obertöne in Spektrumstufen (`36 * log2(n)`).
const HARM_OFFSETS: [f32; HARMONICS] = [
    0.0, 36.0, 57.058_65, 72.0, 83.589_41, 93.058_65, 101.064_78, 108.0, 114.117_3, 119.589_41, 124.539_54,
    129.058_65, 133.215_83, 137.064_78, 140.648_06, 144.0,
];

/// Hart seitliche Begleitinstrumente werden höchstens so viele dB gegenüber der Mitte gedämpft,
/// damit ein einzelnes seitlich gemischtes Soloinstrument trotzdem hörbar bleibt.
const MAX_PAN_PENALTY_DB: f32 = 12.0;
/// Breite der weichen Mittengewichtung in dB Pegelunterschied zwischen links und rechts.
/// Hall erzeugt bei einer mittigen Stimme meist 1 bis 3 dB Differenz, seitliche Instrumente liegen bei 5 bis 15 dB.
const CENTER_SIGMA_DB: f32 = 4.5;
/// Halbe Fensterbreite für den lokalen Frequenzboden: ±10 Stufen sind ±3,3 Halbtöne.
const FLOOR_RADIUS: usize = 10;
/// Asymmetrischer Hintergrund in Sekunden: stehende Flächen und Akkordteppiche wachsen in etwa einer Sekunde hinein,
/// bei Vibrato und Silbenlücken sinkt der Boden rasch wieder ab.
const BG_RISE_TAU: f32 = 1.0;
const BG_FALL_TAU: f32 = 0.22;
/// Anteil, um den dauerhaft stehende Tonspitzen gedämpft werden, und Mindestrest (hält liegende Solotöne sauber).
const STATIONARY_SUBTRACT: f32 = 0.55;
const STATIONARY_FLOOR_SHARE: f32 = 0.35;
/// Kurzes Vergleichsspektrum in Sekunden (~3 Hops) zum Messen gemeinsamer Tonhöhenbewegung.
const SHIFT_TAU: f32 = 0.035;
/// Glättung der kohärenten Obertonbewegung in Sekunden: überbrückt eine halbe Vibratoperiode (~100 ms),
/// ohne ausklingenden Hall alter Noten zu lange hochzuhalten.
const COH_RISE_TAU: f32 = 0.03;
const COH_FALL_TAU: f32 = 0.10;

/// Rauschschwelle für lokale Spitzen in dB: zufällige Schwankungen in Snare oder Becken bleiben darunter.
const PROMINENCE_DEADZONE_DB: f32 = 1.5;
/// Obergrenze der Spitzenhöhe in dB, damit ein einsamer Sinus im leeren Spektrum den Maßstab nicht verzerrt.
const PROMINENCE_CAP_DB: f32 = 24.0;
/// Abfall einer schmalen Tonspitze drei Stufen (±1 Halbton) neben dem Gipfel in dB. Ab 440 Hz liegt dort die erste Nullstelle
/// des Hann-Fensters, tiefer sind es immer noch 18 bis 20 dB.
const SHARPNESS_REF_DB: f32 = 3.5;
/// Suchradius für eine Obertonspitze in Stufen (±0,5 Halbton).
const PEAK_TOLERANCE_BINS: f32 = 1.5;

/// Sanfter Abfall der Obertongewichte: hält das schnelle Formantband (Obertöne 3 bis 12) kräftig gegen Oktavfehler und Latenz.
const HARMONIC_DECAY: f32 = 0.07;
/// Mindestanteil ungerader Oberton-Präsenz am geraden Anteil: sperrt halbe Tonhöhen (Unteroktaven),
/// ohne echte Stimmen zu strafen, deren Formant auf einem geraden Oberton liegt.
const ODD_GATE_RATIO: f32 = 0.68;
/// Mindestanteil der Nicht-Drittel-Präsenz an den Dreier-Vielfachen: sperrt Unterquinten und Unterduodezimen.
const NON3_GATE_RATIO: f32 = 0.80;
/// Abzug für obere ungerade Obertöne der halben Tonhöhe (1,5·f, 2,5·f, …): verhindert Oktavsprünge nach oben.
const INTERHARM_PENALTY: f32 = 0.34;
/// Sanfter Bonus für gemeinsame Obertonbewegung (Vibrato und Stimmführung heben sich von starren Akkorden ab).
const COHERENCE_BOOST: f32 = 0.32;

/// Mindestsalienz für die Normierung im Viterbi: darunter gilt ein Frame als schwach/rauschig und bewegt die Spur kaum.
const SALIENCE_FLOOR: f32 = 0.85;
/// Zeitkonstante des Viterbi-Gedächtnisses in Sekunden: flink genug für ≤ 53 ms Latenz, ruhig gegen kurze Lücken.
const VITERBI_TAU: f32 = 0.048;
/// Bereich für schrittweise Bewegung ohne Sprungbestätigung: ±11 Stufen sind ±3,67 Halbtöne
/// (bleibt sicher unter der Vier-Halbton-Sprunggrenze).
const LOCAL_MOVE_BINS: usize = 11;
/// Normierte Übergangskosten (bezogen auf Spitzen-Salienz = 1): Vibrato fast frei, weite Sprünge und Oktaven teuer.
const FINE_STEP_COST: f32 = 0.02;
const MELODIC_STEP_COST: f32 = 0.08;
const JUMP_COST: f32 = 2.95;
const OCTAVE_PENALTY: f32 = 3.0;

/// Schutzfenster bei starken Schlagzeug-Anschlägen in Sekunden und Mindeststärke.
const STRIKE_WINDOW: f32 = 0.045;
const STRIKE_FORCE: f32 = 0.35;
/// Mindestvorsprung einer entfernten Bahn im normierten Viterbi vor der Ausgabeumschaltung.
const SWITCH_MARGIN: f32 = 0.60;
const OCTAVE_SWITCH_MARGIN: f32 = 1.00;
/// Bestätigungsschritte für weite Sprünge im Mix (mehr Schritte, wenn die alte Bahn noch trägt).
const JUMP_CONFIRM_STEPS: u8 = 2;
const COMPETING_CONFIRM_STEPS: u8 = 3;
const OCTAVE_CONFIRM_STEPS: u8 = 4;
/// Mindestkontrast (Spitze / Feldmittel), ab dem ein neuer Ton einen weiten Sprung auslösen darf.
const JUMP_MIN_CONTRAST: f32 = 3.8;
/// Kontrastschwelle für tonale Mitten-Einsätze (trennt Gesangseinsätze von geräuschhaften Snare-Schlägen).
const TONAL_ONSET_CONTRAST: f32 = 4.0;
/// Nach so vielen schwachen/unklaren Schritten (~110 ms Pause) gilt der nächste klare Einsatz als neue Phrase.
const PAUSE_STEPS: u8 = 10;

/// Anstieg und Ausklingen von `clear` in Sekunden: Silben leuchten rasch auf, kurze Lücken flackern nicht.
const CLEAR_RISE: f32 = 0.035;
const CLEAR_FALL: f32 = 0.095;

/// Was die Melodie gerade tut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Melody {
    /// Ihre Tonhöhe in Hz, 0 ohne Melodie. Unmittelbar, ohne Glättung.
    pub hz: f32,
    /// Wie klar sie führt, 0 bis 1.
    pub clear: f32,

    /// Asymmetrischer zeitlicher Hintergrund je Spektrumstufe zur Trennung von stehenden Flächen und Melodie.
    bg: [f32; USED_BINS],
    /// Kurz geglättetes Spektrum (~35 ms) zum Erkennen gemeinsamer Tonhöhenbewegung aller Obertöne.
    ref_db: [f32; USED_BINS],
    /// Vorwärts-Viterbi-Bewertung je Tonhöhenstufe (Maximum liegt immer bei 0).
    viterbi: [f32; TRACK_BINS],
    /// Geglättete gemeinsame Obertonbewegung je Tonhöhenstufe (überbrückt Vibrato-Umkehrpunkte).
    coh_env: [f32; TRACK_BINS],
    /// Aktuell ausgegebene Tonhöhe in Stufen ab `MIN_BIN`.
    active_bin: f32,
    /// Herausforderer-Stufe für einen weiten Sprung und wie viele Schritte sie schon führt.
    candidate_bin: u8,
    candidate_age: u8,
    /// Aufeinanderfolgende schwache oder kontrastarme Schritte (Pausendauer).
    quiet_steps: u8,
    /// Wurde seit der letzten Stille schon ein Frame gesehen?
    started: bool,
}

impl Default for Melody {
    fn default() -> Self {
        Self {
            hz: 0.0,
            clear: 0.0,
            bg: [0.0; USED_BINS],
            ref_db: [0.0; USED_BINS],
            viterbi: [0.0; TRACK_BINS],
            coh_env: [0.0; TRACK_BINS],
            active_bin: 0.0,
            candidate_bin: 0,
            candidate_age: 0,
            quiet_steps: PAUSE_STEPS,
            started: false,
        }
    }
}

/// Gehör- und Formantgewicht je Spektrumstufe: betont das Sprach- und Gesangsband (350 Hz bis 3,5 kHz),
/// in dem auch die CQT-Verzögerung am geringsten ist, und verringert so die Latenz tiefer Stimmen.
fn vocal_weight(bin: usize) -> f32 {
    // 87 Hz = Stufe 60, 340 Hz = 130, 500 Hz = 150, 3520 Hz = 252, 5000 Hz = 270.
    let b = bin as f32;
    let low = if b < 130.0 { 0.30 + 0.70 * ((b - 60.0) / 70.0).clamp(0.0, 1.0) } else { 1.0 };
    let high = if b > 248.0 { 1.0 - 0.80 * ((b - 248.0) / 22.0).clamp(0.0, 1.0) } else { 1.0 };
    let presence = if (150.0..=248.0).contains(&b) { 1.35 } else { 1.0 };
    low * high * presence
}

/// Parabolische Spitzenlage zwischen den Nachbarstufen, begrenzt auf ±0,5 Stufen.
fn parabolic_offset(left: f32, center: f32, right: f32) -> f32 {
    let bend = left - 2.0 * center + right;
    if bend < -1e-4 { (0.5 * (left - right) / bend).clamp(-0.5, 0.5) } else { 0.0 }
}

/// Gleitender Mittelwert mit Radius `FLOOR_RADIUS` über ein Array in O(N) über Präfixsummen.
fn moving_mean(input: &[f32; USED_BINS]) -> [f32; USED_BINS] {
    let mut prefix = [0.0f32; USED_BINS + 1];
    for i in 0..USED_BINS {
        prefix[i + 1] = prefix[i] + input[i];
    }
    std::array::from_fn(|i| {
        let lo = i.saturating_sub(FLOOR_RADIUS);
        let hi = (i + FLOOR_RADIUS + 1).min(USED_BINS);
        (prefix[hi] - prefix[lo]) / (hi - lo) as f32
    })
}

/// Zweistufiger lokaler Frequenzboden: schmale Spitzen werden gekappt, damit Nachbar-Obertöne ihn nicht anheben.
fn local_floor(input: &[f32; USED_BINS]) -> [f32; USED_BINS] {
    let mean1 = moving_mean(input);
    let capped: [f32; USED_BINS] = std::array::from_fn(|i| input[i].min(mean1[i]));
    moving_mean(&capped)
}

/// Übergangskosten für lokale Schritte bis `LOCAL_MOVE_BINS` (in Stufen).
fn local_move_cost(distance: usize) -> f32 {
    if distance <= 3 {
        FINE_STEP_COST * distance as f32
    } else {
        FINE_STEP_COST * 3.0 + MELODIC_STEP_COST * (distance - 3) as f32
    }
}

impl Melody {
    pub fn listen(&mut self, visual: &Visual) {
        let frame = visual.frame();
        if frame.has(flags::SILENT) {
            *self = Self::default();
            return;
        }
        if frame.has(flags::DISCONTINUITY) {
            *self = Self::default();
        }
        let dt = frame.hop as f32 / frame.sample_rate.max(1) as f32;
        let range_db = visual.settings.range_db.max(1.0);

        // 1. Pegel der Stereomitte und des Gesamtmixes in dB über der Sichtgrenze.
        let mut min_db = [0.0f32; USED_BINS];
        let mut mono_db = [0.0f32; USED_BINS];
        let mut center_w = [1.0f32; USED_BINS];
        for bin in 0..USED_BINS {
            let dl = scale::u8_to_db(frame.spectrum[0][bin]);
            let dr = scale::u8_to_db(frame.spectrum[1][bin]);
            let diff = (dl - dr).abs();
            let eff = dl.min(dr).max(dl.max(dr) - MAX_PAN_PENALTY_DB);
            min_db[bin] = range_db * visual.spectrum_value(bin, eff);
            mono_db[bin] = range_db * visual.spectrum_value(bin, 0.5 * (dl + dr));
            let u = diff / CENTER_SIGMA_DB;
            center_w[bin] = 0.22 + 0.78 * (-0.5 * u * u).exp();
        }

        // 2. Lokaler Frequenzboden auf dem Gesamtmix und asymmetrischer zeitlicher Hintergrund.
        let mix_floor = local_floor(&mono_db);
        if !self.started {
            self.bg = mix_floor;
            self.ref_db = min_db;
        } else {
            let rise = blend(dt, BG_RISE_TAU);
            let fall = blend(dt, BG_FALL_TAU);
            for (bg, &now) in self.bg.iter_mut().zip(&min_db) {
                let step = if now > *bg { rise } else { fall };
                *bg += (now - *bg) * step;
            }
        }
        let bg_floor = local_floor(&self.bg);
        let fg: [f32; USED_BINS] = std::array::from_fn(|i| (min_db[i] - self.bg[i]).max(0.0));

        // Echte Tonspitzen aus `min_db` bestimmen und zusätzlich neue Vordergrundspitzen auf Akkordschultern
        // erfassen – nur wenn sie tatsächlich über dem lokalen Mixboden liegen (sperrt Snare-Füllungen in Hann-Tälern).
        let mut peak_str = [0.0f32; USED_BINS];
        let mut peak_off = [0.0f32; USED_BINS];
        let mut peak_shift = [0.0f32; USED_BINS];
        for k in 3..(USED_BINS - 3) {
            let c = min_db[k];
            let raw_prom = (c - mix_floor[k] - PROMINENCE_DEADZONE_DB).clamp(0.0, PROMINENCE_CAP_DB);
            if raw_prom <= 0.0 {
                continue;
            }
            let is_spec_peak = c >= min_db[k - 1] && c > min_db[k + 1];
            let (prom_db, sharp_db, off) = if is_spec_peak {
                let stat_peak = (self.bg[k] - bg_floor[k]).max(0.0);
                // Stehende Spitzen absenken, aber einen Mindestrest lassen, damit liegende Solotöne stabil bleiben.
                let eff_prom =
                    (raw_prom - STATIONARY_SUBTRACT * stat_peak).max(STATIONARY_FLOOR_SHARE * raw_prom);
                let sharp = (c - 0.5 * (min_db[k - 3] + min_db[k + 3])).max(0.0);
                (eff_prom, sharp, parabolic_offset(min_db[k - 1], c, min_db[k + 1]))
            } else if fg[k] > 3.0 && fg[k] >= fg[k - 1] && fg[k] > fg[k + 1] {
                let sharp = (fg[k] - 0.5 * (fg[k - 3] + fg[k + 3])).max(0.0);
                let prom = raw_prom.min((fg[k] - PROMINENCE_DEADZONE_DB).clamp(0.0, PROMINENCE_CAP_DB));
                (prom, sharp, parabolic_offset(fg[k - 1], fg[k], fg[k + 1]))
            } else {
                continue;
            };
            if prom_db <= 0.0 {
                continue;
            }
            let sharp = (sharp_db / SHARPNESS_REF_DB).min(1.0);
            if sharp <= 0.0 {
                continue;
            }
            // Sanft überlineare Spitzenhöhe (prom^1,25): klare Stimmspitzen schlagen schwache Akkord-Obertöne.
            let p_norm = prom_db / 12.0;
            let prom_nl = p_norm * p_norm.sqrt().sqrt();
            // Komprimierte Amplitude (~A^0,4) für gehörrichtige Lautheit gegen leises Restrauschen.
            let amp = 10f32.powf((c - range_db) * 0.02);
            peak_str[k] = prom_nl * amp * sharp * center_w[k] * vocal_weight(k);
            peak_off[k] = off;
            // Gegensätzliche Flankenbewegung zeigt echte Tonhöhenbewegung; reine Lautstärkeänderung hebt sich heraus.
            let right_d = min_db[k + 1] - self.ref_db[k + 1];
            let left_d = min_db[k - 1] - self.ref_db[k - 1];
            peak_shift[k] = ((right_d - left_d) / 4.0).clamp(-1.0, 1.0);
        }

        let shift_blend = blend(dt, SHIFT_TAU);
        for (r, &now) in self.ref_db.iter_mut().zip(&min_db) {
            *r += (now - *r) * shift_blend;
        }

        // 3. Obertonsumme mit präsenzbasierter Untertonsperre (Wurzel der Spitzen, unempfindlich gegen Formant-Lücken).
        let mut raw_sal = [0.0f32; TRACK_BINS];
        let mut odd_upper = [0.0f32; TRACK_BINS];
        let mut salience = [0.0f32; TRACK_BINS];
        let coh_rise = blend(dt, COH_RISE_TAU);
        let coh_fall = blend(dt, COH_FALL_TAU);

        for i in 0..TRACK_BINS {
            let base = (MIN_BIN + i) as f32;
            let (mut total, mut even, mut mult3, mut odd_hi) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            let (mut pres_total, mut pres_even, mut pres_mult3) = (0.0f32, 0.0f32, 0.0f32);
            let (mut move_signed, mut move_weight) = (0.0f32, 0.0f32);

            for (h_idx, &offset) in HARM_OFFSETS.iter().enumerate() {
                let pos = base + offset;
                if pos >= (USED_BINS - 3) as f32 {
                    break;
                }
                let center = pos.round() as usize;
                let (mut hit, mut hit_shift) = (0.0f32, 0.0f32);
                for k in (center - 1)..=(center + 1) {
                    let s = peak_str[k];
                    if s > 0.0 {
                        let dist = ((k as f32 + peak_off[k]) - pos).abs();
                        if dist < PEAK_TOLERANCE_BINS {
                            let u = dist / PEAK_TOLERANCE_BINS;
                            let val = s * (1.0 - u * u) * (1.0 - u * u);
                            if val > hit {
                                hit = val;
                                hit_shift = peak_shift[k];
                            }
                        }
                    }
                }
                if hit > 0.0 {
                    let n = h_idx + 1;
                    let w = 1.0 / (1.0 + HARMONIC_DECAY * h_idx as f32);
                    let val = w * hit;
                    let pres = w * hit.sqrt();
                    total += val;
                    pres_total += pres;
                    if pos >= COH_MIN_BIN {
                        move_signed += val * hit_shift;
                        move_weight += val;
                    }
                    if n.is_multiple_of(2) {
                        even += val;
                        pres_even += pres;
                    } else if n >= 3 {
                        odd_hi += val;
                    }
                    if n.is_multiple_of(3) {
                        mult3 += val;
                        pres_mult3 += pres;
                    }
                }
            }
            // Untertonsperre über Oberton-Präsenz: ein starker gerader Formant schadet nicht, solange ungerade da sind.
            let pres_odd = pres_total - pres_even;
            let pres_non3 = pres_total - pres_mult3;
            let gate2 = (pres_odd / (ODD_GATE_RATIO * pres_even).max(1e-6)).min(1.0);
            let gate3 = (pres_non3 / (NON3_GATE_RATIO * pres_mult3).max(1e-6)).min(1.0);
            let e2 = (total - even) + even * gate2;
            let e3 = (total - mult3) + mult3 * gate3;
            raw_sal[i] = e2.min(e3);
            odd_upper[i] = odd_hi;

            // Kohärenz nur aus Obertönen oberhalb von 350 Hz (gleichmäßige CQT-Laufzeit).
            let inst_coh = if move_weight > 0.15 {
                (move_signed.abs() / (move_weight + 0.30)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let env = &mut self.coh_env[i];
            let step = if inst_coh > *env { coh_rise } else { coh_fall };
            *env += (inst_coh - *env) * step;
        }

        // Abzug für obere ungerade Obertöne der halben Tonhöhe (1,5·f, 2,5·f, …), ohne den Bass bei 0,5·f zu strafen.
        for i in 0..TRACK_BINS {
            let sub_pen = if i >= 36 { INTERHARM_PENALTY * odd_upper[i - 36] } else { 0.0 };
            let base = (raw_sal[i] - sub_pen).max(0.0);
            raw_sal[i] = base;
            salience[i] = base * (1.0 + COHERENCE_BOOST * self.coh_env[i]);
        }

        // 4. Kontrastgeführtes, skaleninvariantes Vorwärts-Viterbi.
        let mut frame_best = 0.0f32;
        let mut sal_sum = 0.0f32;
        for &s in &salience {
            frame_best = frame_best.max(s);
            sal_sum += s;
        }
        let sal_mean = sal_sum / TRACK_BINS as f32;
        let frame_contrast = frame_best / (sal_mean + 0.08);
        let clear_frame = frame_best >= 0.48 && frame_contrast >= 3.5;
        let jump_clear = frame_best >= 0.55 && frame_contrast >= JUMP_MIN_CONTRAST;

        // Anschlagschutz nur für Bassdrum und geräuschhafte Mitten-Anschläge (Snare),
        // damit klare tonale Gesangseinsätze ohne Zusatzlatenz starten.
        let bass_hit = visual.since[BASS] < STRIKE_WINDOW && visual.force[BASS] > STRIKE_FORCE;
        let noisy_mid_hit = visual.since[MID] < STRIKE_WINDOW
            && visual.force[MID] > STRIKE_FORCE
            && frame_contrast < TONAL_ONSET_CONTRAST;
        let strike_trust = if bass_hit && noisy_mid_hit {
            0.20
        } else if bass_hit || noisy_mid_hit {
            0.45
        } else {
            1.0
        };
        let contrast_trust = ((frame_contrast - 1.3) / 1.9).clamp(0.20, 1.0);
        let trust = strike_trust * contrast_trust;

        let inv_norm = 1.0 / frame_best.max(SALIENCE_FLOOR);
        self.quiet_steps = if !clear_frame { self.quiet_steps.saturating_add(1) } else { 0 };

        if !self.started {
            for (v, &s) in self.viterbi.iter_mut().zip(&salience) {
                *v = (s - frame_best) * inv_norm;
            }
            let best_i = salience.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
            self.active_bin = best_i as f32;
            self.started = true;
        } else {
            // Die zwei besten, mindestens 4 Stufen getrennten Vorgänger für O(N)-Sprungbewertung.
            let mut top1_idx = 0usize;
            let mut top1_val = f32::NEG_INFINITY;
            for (i, &v) in self.viterbi.iter().enumerate() {
                if v > top1_val {
                    top1_val = v;
                    top1_idx = i;
                }
            }
            let mut top2_val = f32::NEG_INFINITY;
            for (i, &v) in self.viterbi.iter().enumerate() {
                if i.abs_diff(top1_idx) > 4 && v > top2_val {
                    top2_val = v;
                }
            }

            // Nur bei wirklich schwachem Frame (Konsonant/Pause) das Gedächtnis anpassen, nie bei Notenwechseln.
            let eff_tau = if frame_best >= 0.45 {
                VITERBI_TAU
            } else if self.quiet_steps < PAUSE_STEPS {
                VITERBI_TAU * 2.5
            } else {
                VITERBI_TAU * 0.5
            };
            let decay = (-dt / eff_tau).exp();
            let mut next = [0.0f32; TRACK_BINS];
            let mut next_max = f32::NEG_INFINITY;

            for (b, slot) in next.iter_mut().enumerate() {
                let is_octave = (34..=38).contains(&b.abs_diff(top1_idx));
                let mut best_prev = if is_octave {
                    (top1_val - JUMP_COST - OCTAVE_PENALTY).max(top2_val - JUMP_COST)
                } else {
                    top1_val - JUMP_COST
                };
                let lo = b.saturating_sub(LOCAL_MOVE_BINS);
                let hi = (b + LOCAL_MOVE_BINS).min(TRACK_BINS - 1);
                for (offset, &prev) in self.viterbi[lo..=hi].iter().enumerate() {
                    let cand = prev - local_move_cost(b.abs_diff(lo + offset));
                    if cand > best_prev {
                        best_prev = cand;
                    }
                }
                let val = decay * best_prev + trust * salience[b] * inv_norm;
                *slot = val;
                if val > next_max {
                    next_max = val;
                }
            }
            for (v, n) in self.viterbi.iter_mut().zip(next) {
                *v = n - next_max;
            }
        }

        // Beste Bahn wählen: kleine Schritte (≤ 3,67 Halbtöne) sofort; weite Sprünge nur nach Bestätigung
        // (bei klarem Soloeinsatz ohne Gegenstimme nach einem Schritt).
        let best_idx =
            self.viterbi.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
        let cur_idx = (self.active_bin.round() as usize).min(TRACK_BINS - 1);
        let dist_jump = best_idx.abs_diff(cur_idx);
        let chosen_idx = if dist_jump <= LOCAL_MOVE_BINS {
            self.candidate_age = 0;
            best_idx
        } else {
            let near_sal = |idx: usize| {
                let lo = idx.saturating_sub(2);
                let hi = (idx + 2).min(TRACK_BINS - 1);
                salience[lo..=hi].iter().copied().fold(0.0f32, f32::max)
            };
            let cur_sal = near_sal(cur_idx);
            let best_sal = near_sal(best_idx);
            let near_lo = cur_idx.saturating_sub(4);
            let near_hi = (cur_idx + 4).min(TRACK_BINS - 1);
            let cur_score = self.viterbi[near_lo..=near_hi].iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let is_octave = (34..=38).contains(&dist_jump);
            let margin = if is_octave { OCTAVE_SWITCH_MARGIN } else { SWITCH_MARGIN };
            let need_confirm = if is_octave {
                OCTAVE_CONFIRM_STEPS
            } else if cur_sal < 0.12 * best_sal && frame_contrast >= 6.5 {
                1
            } else if cur_sal < 0.30 * best_sal {
                JUMP_CONFIRM_STEPS
            } else {
                COMPETING_CONFIRM_STEPS
            };
            let strong_switch = jump_clear
                && self.viterbi[best_idx] - cur_score > margin
                && best_sal > 1.50 * cur_sal
                && best_sal >= 0.65 * frame_best;
            if strong_switch {
                if best_idx.abs_diff(usize::from(self.candidate_bin)) <= 3 {
                    self.candidate_age = self.candidate_age.saturating_add(1);
                } else {
                    self.candidate_bin = best_idx as u8;
                    self.candidate_age = 1;
                }
                if self.candidate_age >= need_confirm {
                    self.candidate_age = 0;
                    best_idx
                } else {
                    cur_idx
                }
            } else {
                self.candidate_age = 0;
                cur_idx
            }
        };

        // Feine Lage zwischen den Stufen per Parabelinterpolation.
        let sub = if chosen_idx > 0 && chosen_idx + 1 < TRACK_BINS {
            let (a, b, c) = (raw_sal[chosen_idx - 1], raw_sal[chosen_idx], raw_sal[chosen_idx + 1]);
            if b >= a && b >= c && b > 0.0 {
                parabolic_offset(a, b, c)
            } else {
                parabolic_offset(
                    self.viterbi[chosen_idx - 1],
                    self.viterbi[chosen_idx],
                    self.viterbi[chosen_idx + 1],
                )
            }
        } else {
            0.0
        };
        self.active_bin = (chosen_idx as f32 + sub).clamp(0.0, (TRACK_BINS - 1) as f32);
        self.hz = scale::bin_to_hz(MIN_BIN as f32 + self.active_bin);

        // Weich sättigende Klarheit (erhält die Rangfolge über den gesamten Dynamikbereich für Singen/Pause).
        let active_sal = {
            let lo = chosen_idx.saturating_sub(1);
            let hi = (chosen_idx + 1).min(TRACK_BINS - 1);
            salience[lo..=hi].iter().copied().fold(0.0f32, f32::max)
        };
        let active_coh = {
            let lo = chosen_idx.saturating_sub(1);
            let hi = (chosen_idx + 1).min(TRACK_BINS - 1);
            self.coh_env[lo..=hi].iter().copied().fold(0.0f32, f32::max)
        };
        let s_excess = (active_sal - 0.10).max(0.0);
        let strength = s_excess / (s_excess + 0.65);
        let c_excess = (active_sal / (sal_mean + 0.06) - 1.5).max(0.0);
        let contrast = c_excess / (c_excess + 2.8);
        let raw_clear = (strength * (0.20 + 0.80 * contrast) * (1.0 + 0.30 * active_coh)).clamp(0.0, 1.0);
        let clear_tau = if raw_clear > self.clear { CLEAR_RISE } else { CLEAR_FALL };
        self.clear += (raw_clear - self.clear) * blend(dt, clear_tau);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Stereo, produced, produced_melody, synth};

    use super::*;

    const RATE: u32 = 48_000;

    fn run_melody(audio: &Stereo) -> Vec<(f64, Melody)> {
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let mut visual = Visual::default();
        let mut out = Vec::new();
        analyzer.push(&samples, 0, |frame| {
            visual.feed(frame);
            visual.advance(frame.hop as f32 / RATE as f32, 0.0);
            out.push((frame.sample_pos as f64 / f64::from(RATE), visual.melody));
        });
        out
    }

    #[test]
    fn produced_singing_hits_at_least_65_percent_within_a_semitone() {
        let seen = run_melody(&produced(RATE, 14.0));
        let from = seen.partition_point(|(t, _)| *t <= 3.0);
        let slice = &seen[from..];
        let best = (0..=6)
            .map(|late| {
                let mut total = 0usize;
                let mut right = 0usize;
                for ((t, _), (_, m)) in slice.iter().zip(&slice[late..]) {
                    if let Some(truth) = produced_melody(*t) {
                        total += 1;
                        let off = 12.0 * (f64::from(m.hz).max(1.0) / truth).log2();
                        if off.abs() < 1.0 {
                            right += 1;
                        }
                    }
                }
                right as f64 / total.max(1) as f64
            })
            .fold(0.0f64, f64::max);
        assert!(best >= 0.65, "nur {:.1} % Treffer im künstlichen Gesang", 100.0 * best);
        // `clear` soll fließen und zwischen Analyseschritten nicht flackern.
        let mean_step = slice.windows(2).map(|w| (w[1].1.clear - w[0].1.clear).abs()).sum::<f32>()
            / slice.len().saturating_sub(1).max(1) as f32;
        assert!(mean_step < 0.05, "clear flackert mit {mean_step:.3} je Schritt");
    }

    #[test]
    fn drums_have_low_clear_and_silence_is_zero() {
        let mut drums = Stereo::silence(RATE, 6.0);
        let beat = 0.5;
        for i in 0..12 {
            let t = 0.2 + f64::from(i) * beat;
            if i % 2 == 0 {
                synth::kick(&mut drums, t, 0.9);
            } else {
                synth::snare(&mut drums, t, 0.75);
            }
            synth::hat(&mut drums, t, 0.4, 0.3);
            synth::hat(&mut drums, t + 0.25 * beat, 0.3, -0.4);
        }
        let seen = run_melody(&drums);
        let after_warmup: Vec<f32> = seen.iter().filter(|(t, _)| *t > 1.0).map(|(_, m)| m.clear).collect();
        let mean_clear = after_warmup.iter().sum::<f32>() / after_warmup.len().max(1) as f32;
        assert!(mean_clear <= 0.15, "mittleres clear bei reinem Schlagzeug: {mean_clear:.3}");

        let silent = run_melody(&Stereo::silence(RATE, 1.0));
        assert!(silent.iter().all(|(_, m)| m.clear == 0.0 && m.hz == 0.0));
    }

    #[test]
    fn single_lead_instrument_over_quieter_pad_is_found() {
        let mut audio = Stereo::silence(RATE, 5.0);
        synth::pad(&mut audio, 0.0, 5.0, &[164.81, 207.65, 246.94], 0.05, 0.2);
        // Eine führende Melodie (A4, C5, D5, E5) klar über der Fläche.
        let notes = [(0.5, 440.0), (1.6, 523.25), (2.7, 587.33), (3.8, 659.25)];
        for (start, hz) in notes {
            audio.add(start, 1.0, 0.0, |t| {
                let env = (t / 0.03).min((1.0 - t) / 0.05).clamp(0.0, 1.0) as f32;
                let tone: f32 = (1..=6)
                    .map(|n| (1.0 / n as f32) * (std::f64::consts::TAU * hz * f64::from(n) * t).sin() as f32)
                    .sum();
                0.28 * env * tone
            });
        }
        let seen = run_melody(&audio);
        let mut clear_sum = 0.0f32;
        let mut clear_count = 0usize;
        for (start, hz) in notes {
            let mid =
                seen.iter().filter(|(t, _)| *t >= start + 0.2 && *t <= start + 0.85).collect::<Vec<_>>();
            let hits = mid
                .iter()
                .filter(|(_, m)| (12.0 * (f64::from(m.hz).max(1.0) / hz).log2()).abs() < 1.0)
                .count();
            assert!(hits * 10 >= mid.len() * 9, "{hz} Hz nur {hits}/{} getroffen", mid.len());
            for (_, m) in mid {
                clear_sum += m.clear;
                clear_count += 1;
            }
        }
        let mean_clear = clear_sum / clear_count.max(1) as f32;
        assert!(mean_clear >= 0.60, "mittleres clear bei klarer Melodie nur {mean_clear:.3}");
    }

    #[test]
    fn short_drum_hit_does_not_knock_over_a_sustained_melody() {
        let mut audio = Stereo::silence(RATE, 4.0);
        let hz = 329.63; // E4
        audio.add(0.1, 3.8, 0.0, |t| {
            let env = (t / 0.04).min((3.8 - t) / 0.06).clamp(0.0, 1.0) as f32;
            let tone: f32 = (1..=8)
                .map(|n| (1.0 / n as f32) * (std::f64::consts::TAU * hz * f64::from(n) * t).sin() as f32)
                .sum();
            0.22 * env * tone
        });
        synth::kick(&mut audio, 1.8, 0.9);
        synth::snare(&mut audio, 2.5, 0.8);
        let seen = run_melody(&audio);
        let settled: Vec<Melody> =
            seen.iter().filter(|(t, _)| *t >= 0.8 && *t <= 3.5).map(|(_, m)| *m).collect();
        for pair in settled.windows(2) {
            let jump = (12.0 * (pair[1].hz.max(1.0) / pair[0].hz.max(1.0)).log2()).abs();
            assert!(jump <= 4.0, "Sprung um {jump:.1} Halbtöne: {:?} -> {:?}", pair[0], pair[1]);
        }
        for m in &settled {
            let off = (12.0 * (f64::from(m.hz).max(1.0) / hz).log2()).abs();
            assert!(off < 1.0, "Abweichung {off:.2} Halbtöne bei {m:?}");
        }
    }

    #[test]
    fn size_and_runtime_stay_within_budget() {
        let bytes = size_of::<Melody>();
        assert!(bytes <= 8_192, "Melody ist {bytes} Bytes groß (Grenze 8192)");
        let audio = produced(RATE, 3.0);
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
        let mut frames = Vec::new();
        analyzer.push(&samples, 0, |frame| frames.push(*frame));
        let mut visual = Visual::default();
        let mut melody = Melody::default();
        let mut total_ns = 0u128;
        let mut calls = 0usize;
        for _ in 0..4 {
            for frame in &frames {
                visual.feed(frame);
                visual.advance(frame.hop as f32 / RATE as f32, 0.0);
                let t0 = Instant::now();
                melody.listen(&visual);
                total_ns += t0.elapsed().as_nanos();
                calls += 1;
            }
        }
        let avg_us = total_ns as f64 / calls.max(1) as f64 / 1_000.0;
        let limit_us = if cfg!(debug_assertions) { 1_500.0 } else { 150.0 };
        assert!(avg_us < limit_us, "listen braucht {avg_us:.1} µs (Grenze {limit_us:.0} µs)");
    }
}
