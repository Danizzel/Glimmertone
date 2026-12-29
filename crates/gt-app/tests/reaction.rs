//! Die Szenen zeigen Musik sofort: Ein Anschlag steht im Bild, sobald die Analyse ihn kennt, starke sind größer als schwache,
//! und Bassdrum, Snare und Becken sehen verschieden aus. Ruhige Teile sehen ruhig aus.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;
use gt_signals::{Stereo, Style, song, synth};

const RATE: u32 = 48_000;
const SIZE: [u32; 2] = [480, 270];
/// Kantenlänge der Felder, in denen verglichen wird. So zählt das Bild und nicht das einzelne Staubkorn.
const CELL: usize = 10;
const CELLS: [usize; 2] = [SIZE[0] as usize / CELL, SIZE[1] as usize / CELL];
const DT: f64 = 1.0 / 165.0;
const SCENES: [&str; 4] = ["partikel", "kugel", "figuren", "feuerwerk"];

/// Hier trifft ein Anschlag den ganzen Körper. Sein Licht muss sofort da sein, die Form darf nicht springen, das wäre anstrengend
/// für die Augen. Ob sie ruhig genug fließt, misst `tests/comfort.rs`.
const FLOWING: [&str; 4] = ["partikel", "kugel", "figuren", "cover"];

/// Zeitpunkt des Anschlags in Sekunden.
const STRIKE: f64 = 2.6;

fn analyze(audio: &Stereo) -> Vec<FeatureFrame> {
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

/// Ein Anschlag über einer leisen Fläche, eine gute halbe Sekunde nach dem letzten davor.
fn strike(kind: usize, gain: f32) -> Vec<FeatureFrame> {
    let mut audio = Stereo::silence(RATE, STRIKE + 0.6);
    synth::pad(&mut audio, 0.0, STRIKE + 0.6, &[220.0, 277.18, 329.63], 0.05, 0.3);
    // Vorher läuft derselbe Schlagzeugsatz, sonst hätte sich die Pegelanpassung nur auf die Fläche eingestellt.
    for (i, at) in [0.4, 0.7, 1.0, 1.3, 1.6, 1.9].into_iter().enumerate() {
        match i % 3 {
            0 => synth::kick(&mut audio, at, 0.9),
            1 => synth::snare(&mut audio, at, 0.7),
            _ => synth::hat(&mut audio, at, 0.7, 0.0),
        }
    }
    match kind {
        0 => synth::kick(&mut audio, STRIKE, 0.9 * gain),
        1 => synth::snare(&mut audio, STRIKE, 0.7 * gain),
        _ => synth::hat(&mut audio, STRIKE, 0.7 * gain, 0.0),
    }
    analyze(&audio)
}

struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    screen: Offscreen,
}

impl Stage {
    fn new() -> Self {
        let gpu = Gpu::headless().unwrap();
        let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
        // Leuchten und Hintergrund verteilen Licht über das ganze Bild, hier zählt nur die Szene.
        (renderer.bloom, renderer.backdrop) = (0.0, 0.0);
        let screen = Offscreen::new(&gpu, SIZE, TextureFormat::Rgba8Unorm);
        Self { gpu, renderer, screen }
    }

    /// Spielt die Merkmale ab `from` Sekunden als Bilder, `see` bekommt Zeit, Merkmale und Helligkeit je Feld.
    fn play(
        &mut self,
        id: &str,
        frames: &[FeatureFrame],
        from: f64,
        mut see: impl FnMut(f64, &Visual, &[f64]),
    ) {
        let mut all = modes::all(&self.renderer.setup(&self.gpu));
        let mode = all.iter_mut().find(|mode| mode.info().id == id).unwrap();
        let palette = Table::of(mode.default_palette(), &[]);
        let params = mode::defaults(mode.params());
        let mut visual = Visual::default();
        let time = |frame: &FeatureFrame| frame.sample_pos as f64 / f64::from(RATE);
        let end = time(frames.last().unwrap());
        let mut queue = frames.iter().peekable();
        for step in 0..(end / DT) as usize {
            let now = step as f64 * DT;
            while let Some(frame) = queue.next_if(|frame| time(frame) <= now) {
                visual.feed(frame);
                mode.feed(&self.gpu, &visual);
            }
            visual.advance(DT as f32, (now - time(visual.frame())) as f32);
            // Eine Sekunde Vorlauf genügt allen Szenen.
            if now < from - 1.0 {
                continue;
            }
            let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
            let view = self.screen.view();
            self.renderer.render(&self.gpu, SIZE, &view, &mut layers, 0.0, &visual, DT as f32, None);
            if now >= from {
                see(now, &visual, &cells(&self.screen.read(&self.gpu)));
            }
        }
    }
}

/// Mittlere Helligkeit je Feld.
fn cells(pixels: &[u8]) -> Vec<f64> {
    let mut sums = vec![0.0; CELLS[0] * CELLS[1]];
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % SIZE[0] as usize / CELL, i / SIZE[0] as usize / CELL);
        sums[y * CELLS[0] + x] += f64::from(pixel[0].max(pixel[1]).max(pixel[2])) / (CELL * CELL) as f64;
    }
    sums
}

/// Was ein Anschlag im Bild ändert.
struct Answer {
    /// Änderung je Bild, das erste ist das, in dem die Analyse den Anschlag meldet.
    change: Vec<f64>,
    /// Felder, die vorher dunkel waren und jetzt leuchten, je Bild. So wächst die Form.
    grown: Vec<f64>,
    /// Was in den ersten 60 ms heller wurde.
    lit: Vec<f64>,
}

/// Größter Wert und nach wie vielen Millisekunden der Anteil `share` davon erreicht ist.
fn reached(values: &[f64], share: f64) -> (f64, f64) {
    let most = values.iter().copied().fold(0.0, f64::max);
    let at = values.iter().position(|value| *value >= share * most).unwrap_or(values.len());
    (most, 1e3 * DT * at as f64)
}

fn answer(stage: &mut Stage, id: &str, kind: usize, gain: f32) -> Answer {
    let mut before: Vec<Vec<f64>> = Vec::new();
    let mut after: Vec<Vec<f64>> = Vec::new();
    let mut heard = false;
    stage.play(id, &strike(kind, gain), STRIKE - 0.25, |now, visual, seen| {
        heard |= now >= STRIKE && visual.frame().onset[kind] > 0.0;
        if heard { after.push(seen.to_vec()) } else { before.push(seen.to_vec()) }
    });
    assert!(heard, "Anschlag {kind} mit {gain} nicht erkannt");
    let rest: Vec<f64> = (0..before[0].len())
        .map(|i| before.iter().map(|b| b[i]).sum::<f64>() / before.len() as f64)
        .collect();
    let change = |seen: &Vec<f64>| seen.iter().zip(&rest).map(|(a, b)| (a - b).abs()).sum::<f64>();
    // Etwas ändert sich immer, auch ohne Anschlag.
    let calm = before.iter().map(change).sum::<f64>() / before.len() as f64;
    after.truncate((0.35 / DT) as usize);
    let lit = (0..rest.len())
        .map(|i| after.iter().take(10).map(|seen| (seen[i] - rest[i]).max(0.0)).sum::<f64>())
        .collect();
    let grown = |seen: &Vec<f64>| {
        seen.iter().zip(&rest).filter(|(a, b)| **b < 10.0 && **a > 2.0 * **b + 12.0).count() as f64
    };
    Answer {
        grown: after.iter().map(grown).collect(),
        change: after.iter().map(|seen| (change(seen) - calm).max(0.0)).collect(),
        lit,
    }
}

const KINDS: [&str; 3] = ["Bassdrum", "Snare", "Becken"];

#[test]
fn a_strike_is_seen_at_once() {
    let mut stage = Stage::new();
    let mut slow = Vec::new();
    // Das Stereofeld zeigt Lautstärke durch die Höhe seiner Hügel, und das Cover ist auch in ruhigen Teilen zu sehen. Die Vergleiche der
    // Helligkeit unten passen dort nicht.
    for id in SCENES.into_iter().chain(["stereofeld", "cover"]) {
        for (kind, name) in KINDS.iter().enumerate() {
            let answer = answer(&mut stage, id, kind, 1.0);
            // Die Bassdrum fällt von 160 auf 48 Hz. Im Stereofeld hat jede Tonlage ihre eigene Zeile, die unteren leuchten darum zu
            // Recht erst nach und nach. Dort zählt, wann die ersten da sind.
            let share = if id == "stereofeld" && kind == 0 { 0.3 } else { 0.6 };
            let (light, light_ms) = reached(&answer.change, share);
            let (shape, shape_ms) = reached(&answer.grown, share);
            println!(
                "{id:10} {name:9} Licht {light:6.0} nach {light_ms:3.0} ms, Form {shape:4.0} Felder nach {shape_ms:3.0} ms"
            );
            let shape_late = !FLOWING.contains(&id) && (shape_ms > 25.0 || shape < 8.0);
            if light_ms > 25.0 || light < 300.0 || shape_late {
                slow.push(format!("{id} {name}"));
            }
        }
    }
    assert!(slow.is_empty(), "zu träge oder zu schwach: {slow:?}");
}

#[test]
fn a_strong_strike_shows_more_than_a_weak_one() {
    let mut stage = Stage::new();
    let mut alike = Vec::new();
    for id in SCENES {
        for (kind, name) in KINDS.iter().enumerate() {
            // Was in den ersten 60 ms heller wird.
            let [strong, weak] =
                [1.0, 0.3].map(|gain| answer(&mut stage, id, kind, gain).lit.iter().sum::<f64>());
            println!("{id:10} {name:9} stark {strong:7.0}, schwach {weak:7.0}: {:.1}", strong / weak);
            if strong < 1.8 * weak {
                alike.push(format!("{id} {name}"));
            }
        }
    }
    assert!(alike.is_empty(), "stark und schwach sehen gleich aus: {alike:?}");
}

#[test]
fn kick_snare_and_cymbal_look_different() {
    let mut stage = Stage::new();
    let mut mixed = Vec::new();
    for id in SCENES {
        let places = [0, 1, 2].map(|kind| {
            let lit = answer(&mut stage, id, kind, 1.0).lit;
            let sum = lit.iter().sum::<f64>().max(1e-9);
            lit.into_iter().map(|light| light / sum).collect::<Vec<f64>>()
        });
        for (a, b) in [(0, 1), (1, 2), (0, 2)] {
            // 1 heißt: genau dieselben Stellen.
            let shared: f64 = places[a].iter().zip(&places[b]).map(|(a, b)| a.min(*b)).sum();
            println!("{id:10} {} und {}: {shared:.2} gemeinsam", KINDS[a], KINDS[b]);
            // Eine Snare rauscht bis in die Höhen und hat einen Körper im Bass, sie leuchtet dort zu Recht mit.
            let snare = KINDS[a] == "Snare" || KINDS[b] == "Snare";
            let most = match id {
                "feuerwerk" => [0.6, 0.8][usize::from(snare)],
                // Hier trifft jeder Schlag den ganzen Körper, nur sein Muster ist ein anderes.
                _ => 0.9,
            };
            if shared > most {
                mixed.push(format!("{id} {} und {}", KINDS[a], KINDS[b]));
            }
        }
    }
    assert!(mixed.is_empty(), "sehen gleich aus: {mixed:?}");
}

#[test]
fn calm_parts_look_calmer_than_full_ones() {
    let mut stage = Stage::new();
    let mut audio = song(Style::Rock, RATE, 10.0).audio;
    let mut calm = song(Style::Rock, RATE, 5.0).audio;
    calm.scale(0.12);
    audio.append(&calm);
    let frames = analyze(&audio);
    let mut same = Vec::new();
    for id in SCENES {
        let mut light = [0.0; 2];
        stage.play(id, &frames, 8.5, |now, _, seen| match now {
            ..9.5 => light[0] += seen.iter().sum::<f64>(),
            13.5..14.5 => light[1] += seen.iter().sum::<f64>(),
            _ => {}
        });
        let ratio = light[0] / light[1];
        println!("{id:10} voll zu ruhig {ratio:.1}");
        // Ganz dunkel darf es aber auch nicht werden, leise Musik soll man sehen.
        if !(2.0..=30.0).contains(&ratio) {
            same.push(id);
        }
    }
    assert!(same.is_empty(), "ruhig und voll unterscheiden sich falsch: {same:?}");
}
