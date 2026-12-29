//! Die Stimme soll man sehen: Die Form steigt und sinkt mit der gesungenen Melodie, und jede Silbe leuchtet auf. Gemessen wird an einem
//! dichten Stück mit Schlagzeug, Bass, Gitarren und Hall, die gesungene Tonhöhe ist dort genau bekannt.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;
use gt_signals::{Stereo, produced, produced_melody};

const RATE: u32 = 48_000;
const SIZE: [u32; 2] = [320, 180];
const FPS: f64 = 60.0;
/// Die ersten Sekunden braucht das Bild, um den Umfang der Stimme zu lernen.
const FROM: f64 = 5.0;
const SECONDS: f64 = 8.0;
const BODIES: [&str; 3] = ["partikel", "kugel", "figuren"];

fn frames_of(audio: &Stereo) -> Vec<FeatureFrame> {
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

/// Wie weit oben das Licht im Mittel liegt (0 unten, 1 oben) und wie viel es ist, für jedes Bild.
fn watch(gpu: &Gpu, renderer: &mut Renderer, id: &str, voice: f32, frames: &[FeatureFrame]) -> Vec<[f64; 2]> {
    let screen = Offscreen::new(gpu, SIZE, TextureFormat::Rgba8Unorm);
    let mut all = modes::all(&renderer.setup(gpu));
    let mode = all.iter_mut().find(|mode| mode.info().id == id).unwrap();
    let palette = Table::of(mode.default_palette(), &[]);
    let mut params = mode::defaults(mode.params());
    params[mode.params().iter().position(|param| param.key == "voice").unwrap()] = voice;
    let mut visual = Visual::default();
    let mut frames = frames.iter().peekable();
    let mut seen = Vec::new();
    let time = |frame: &FeatureFrame| frame.sample_pos as f64 / f64::from(RATE);
    for step in 0..((FROM + SECONDS) * FPS) as usize {
        let now = step as f64 / FPS;
        while let Some(frame) = frames.next_if(|frame| time(frame) <= now) {
            visual.feed(frame);
            mode.feed(gpu, &visual);
        }
        let dt = (1.0 / FPS) as f32;
        visual.advance(dt, (now - time(visual.frame())) as f32);
        if now < FROM - 1.0 {
            continue;
        }
        let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
        renderer.render(gpu, SIZE, &screen.view(), &mut layers, 0.0, &visual, dt, None);
        if now >= FROM {
            let (mut light, mut high) = (0.0, 0.0);
            for (at, pixel) in screen.read(gpu).as_chunks::<4>().0.iter().enumerate() {
                let value = (f64::from(pixel[0].max(pixel[1]).max(pixel[2])) / 255.0).powi(2);
                light += value;
                high += value * (1.0 - (at / SIZE[0] as usize) as f64 / f64::from(SIZE[1]));
            }
            seen.push([high / light.max(1e-9), light]);
        }
    }
    seen
}

/// Wie eng zwei Reihen zusammenhängen, -1 bis 1.
fn together(pairs: &[(f64, f64)]) -> f64 {
    let count = pairs.len() as f64;
    let (a, b) = pairs.iter().fold((0.0, 0.0), |sum, pair| (sum.0 + pair.0 / count, sum.1 + pair.1 / count));
    let (mut both, mut left, mut right) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        both += (x - a) * (y - b);
        left += (x - a).powi(2);
        right += (y - b).powi(2);
    }
    both / (left * right).sqrt().max(1e-12)
}

#[test]
fn the_shape_rises_and_falls_with_the_melody() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    (renderer.bloom, renderer.backdrop) = (0.0, 0.0);
    let frames = frames_of(&produced(RATE, FROM + SECONDS + 0.1));
    let mut wrong = Vec::new();
    for id in BODIES {
        let [without, with] = [0.0, 1.0].map(|voice| watch(&gpu, &mut renderer, id, voice, &frames));
        // Die Form gleitet, darum kommt sie etwas nach der Stimme an.
        let follows = |seen: &[[f64; 2]]| {
            (0..18)
                .map(|late| {
                    let pair = |(step, seen): (usize, &[f64; 2])| {
                        let hz = produced_melody(FROM + (step as f64 - f64::from(late)) / FPS)?;
                        Some((hz.log2(), seen[0]))
                    };
                    (together(&seen.iter().enumerate().filter_map(pair).collect::<Vec<_>>()), late)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap()
        };
        let ((before, _), (now, late)) = (follows(&without), follows(&with));
        println!(
            "{id:10} Höhe im Bild folgt der Melodie: ohne {before:.2}, mit {now:.2}, {:.0} ms danach",
            f64::from(late) * 1e3 / FPS
        );
        if now < 0.55 || now < before + 0.2 {
            wrong.push(id);
        }
    }
    assert!(wrong.is_empty(), "folgt der Melodie nicht: {wrong:?}");
}
