//! Bei dichter Musik darf das Bild leben, aber nicht flimmern. Gemessen wird mit einem Stück, das so voll ist wie eine fertige
//! Produktion.
//!
//! In den Szenen, in denen jeder Ton den ganzen Körper bewegt, darf die Form außerdem nicht springen, denn das strengt die
//! Augen an. Das Licht darf und soll sofort kommen, siehe `tests/reaction.rs`.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;

const RATE: u32 = 48_000;
const SIZE: [u32; 2] = [480, 270];
/// Kantenlänge der Felder in Pixeln. Ein einzelnes Staubkorn stört das Auge nicht, eine Fläche schon.
const CELL: usize = 10;
const CELLS: [usize; 2] = [SIZE[0] as usize / CELL, SIZE[1] as usize / CELL];
const FPS: f64 = 82.5;
/// Beginn und Länge der Messung in Sekunden, darin wechseln Strophe und Refrain.
const FROM: f64 = 6.0;
const SECONDS: f64 = 4.0;
const VIEWS: [&str; 6] = ["partikel", "kugel", "figuren", "feuerwerk", "cover", "stereofeld"];

const FLOWING: [&str; 4] = ["partikel", "kugel", "figuren", "cover"];
/// Höchstens so viel vom Licht darf je Sekunde an eine andere Stelle ziehen, in den schnellsten fünf Prozent der Zeit. Als jeder
/// Anschlag die Form versetzte, waren es 3,3 bis 4,8.
const MOVES: f32 = 2.6;
/// Über so viele Bilder wird das gemessen, zusammen 36 ms.
const APART: usize = 3;

/// Leuchtdichte je Feld, 0 bis 1.
fn cells(pixels: &[u8]) -> Vec<f32> {
    let linear: Vec<f32> = (0..=255u8).map(|v| (f32::from(v) / 255.0).powf(2.2)).collect();
    let mut sums = vec![0.0; CELLS[0] * CELLS[1]];
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % SIZE[0] as usize / CELL, i / SIZE[0] as usize / CELL);
        let [r, g, b, _] = pixel.map(|v| linear[usize::from(v)]);
        sums[y * CELLS[0] + x] += (0.2126 * r + 0.7152 * g + 0.0722 * b) / (CELL * CELL) as f32;
    }
    sums
}

/// Wie oft es in einem Feld hin und her geht, wenn nur Änderungen ab `least` zählen.
fn turns(values: impl Iterator<Item = f32>, least: impl Fn(f32) -> f32) -> usize {
    let (mut count, mut rising, mut edge) = (0, None, None::<f32>);
    for value in values {
        let last = *edge.get_or_insert(value);
        let far = (value - last).abs() >= least(value.max(last));
        match rising {
            // In der bisherigen Richtung wandert der Rand mit.
            Some(up) if (value > last) == up => edge = Some(value),
            _ if far => {
                count += usize::from(rising.is_some());
                (rising, edge) = (Some(value > last), Some(value));
            }
            _ => {}
        }
    }
    count
}

/// Anteil des Lichts, der je Sekunde an eine andere Stelle zieht. Ob es insgesamt heller wird, zählt nicht. 95 Prozent der Zeit ist es
/// weniger.
fn moves(seen: &[Vec<f32>]) -> f32 {
    let shapes: Vec<Vec<f32>> = seen
        .iter()
        .map(|picture| {
            let all = picture.iter().sum::<f32>().max(1e-6);
            picture.iter().map(|light| light / all).collect()
        })
        .collect();
    let mut speeds: Vec<f32> = shapes
        .iter()
        .zip(&shapes[APART..])
        .map(|(a, b)| {
            0.5 * a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() * FPS as f32 / APART as f32
        })
        .collect();
    speeds.sort_by(f32::total_cmp);
    speeds[speeds.len() * 95 / 100]
}

#[test]
fn dense_music_does_not_flicker() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    let screen = Offscreen::new(&gpu, SIZE, TextureFormat::Rgba8Unorm);
    let audio = gt_signals::produced(RATE, FROM + SECONDS + 0.1);
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut frames: Vec<FeatureFrame> = Vec::new();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    let time = |frame: &FeatureFrame| frame.sample_pos as f64 / f64::from(RATE);

    let mut restless = Vec::new();
    for id in VIEWS {
        let mut all = modes::all(&renderer.setup(&gpu));
        let mode = all.iter_mut().find(|mode| mode.info().id == id).unwrap();
        let palette = Table::of(mode.default_palette(), &[]);
        let params = mode::defaults(mode.params());
        let mut visual = Visual::default();
        let mut queue = frames.iter().peekable();
        let mut seen: Vec<Vec<f32>> = Vec::new();
        for step in 0..((FROM + SECONDS) * FPS) as usize {
            let now = step as f64 / FPS;
            while let Some(frame) = queue.next_if(|frame| time(frame) <= now) {
                visual.feed(frame);
                mode.feed(&gpu, &visual);
            }
            visual.advance((1.0 / FPS) as f32, (now - time(visual.frame())) as f32);
            if now < FROM - 1.5 {
                continue;
            }
            let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
            let dt = (1.0 / FPS) as f32;
            renderer.render(&gpu, SIZE, &screen.view(), &mut layers, 0.0, &visual, dt, None);
            if now >= FROM {
                seen.push(cells(&screen.read(&gpu)));
            }
        }
        let cell = |i: usize| seen.iter().map(move |picture| picture[i]);
        let count = CELLS[0] * CELLS[1];
        let mean = |i: usize| cell(i).sum::<f32>() / seen.len() as f32;
        let lit: Vec<usize> = (0..count).filter(|i| mean(*i) > 0.004).collect();
        // Unruhe: Richtungswechsel um mehr als ein Viertel der Helligkeit, je Sekunde und beleuchtetem Feld.
        let unrest = lit.iter().map(|i| turns(cell(*i), |top| 0.25 * top + 0.002)).sum::<usize>() as f64
            / (lit.len().max(1) as f64 * SECONDS);
        // Blitzen nach WCAG: mehr als drei Wechselpaare je Sekunde um mindestens ein Zehntel der größten Leuchtdichte.
        let flashing = (0..count).filter(|i| turns(cell(*i), |_| 0.10) as f64 > 6.0 * SECONDS).count();
        let flashing = flashing as f64 / count as f64;
        let light = (0..count).map(mean).sum::<f32>() / count as f32;
        let glare = (0..count).filter(|i| cell(*i).fold(0.0, f32::max) > 0.6).count() as f64 / count as f64;
        let moves = moves(&seen);
        println!(
            "{id:10} Unruhe {unrest:4.1}/s, Form zieht {moves:4.2}/s, blitzt auf {:4.1} %, grell auf {:4.1} %, im Mittel {:.3} hell",
            100.0 * flashing,
            100.0 * glare,
            light
        );
        let jumps = FLOWING.contains(&id) && moves > MOVES;
        if unrest > 5.0 || flashing > 0.01 || glare > 0.02 || jumps {
            restless.push(id);
        }
    }
    assert!(restless.is_empty(), "zu unruhig bei dichter Musik: {restless:?}");
}
