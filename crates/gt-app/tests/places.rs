//! In jeder Schau-Szene und im Stereofeld leuchtet links Gespieltes links. Im Stereofeld, im Feuerwerk und beim Cover liegen hohe Töne
//! außerdem woanders als tiefe. In Partikelstrom, Klangkugel und Klangfiguren bewegt jeder Ton den ganzen Körper, siehe `shapes.rs`.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;
use gt_signals::Stereo;

const RATE: u32 = 48_000;
const SIZE: [u32; 2] = [480, 270];

/// Derselbe Ton, zweimal in der Sekunde neu angeschlagen.
fn notes(hz: f64, pan: f32) -> Vec<FeatureFrame> {
    let mut audio = Stereo::silence(RATE, 4.0);
    for i in 0..7 {
        audio.add(0.3 + 0.5 * f64::from(i), 0.45, pan, |t| {
            (0.4 * (t / 0.004).min(1.0) * (-t / 0.2).exp() * (std::f64::consts::TAU * hz * t).sin()) as f32
        });
    }
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

/// Mitte dessen, was in `lit` heller ist als in `other`: Seite, Höhe und Abstand von der Mitte in Bildhöhen.
fn center(lit: &[f64], other: &[f64]) -> [f64; 3] {
    let mut sum = [0.0; 4];
    for (i, (lit, other)) in lit.iter().zip(other).enumerate() {
        let more = (lit - other).max(0.0);
        let (x, y) = (i as u32 % SIZE[0], i as u32 / SIZE[0]);
        let side = (f64::from(x) + 0.5 - 0.5 * f64::from(SIZE[0])) / f64::from(SIZE[1]);
        let height = 0.5 - (f64::from(y) + 0.5) / f64::from(SIZE[1]);
        for (sum, value) in sum.iter_mut().zip([side, height, side.hypot(height), 1.0]) {
            *sum += more * value;
        }
    }
    [0, 1, 2].map(|i| sum[i] / sum[3].max(1e-9))
}

#[test]
fn every_scene_shows_where_a_tone_sits() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    // Leuchten und Hintergrund verteilen Licht über das ganze Bild, hier zählt nur die Szene.
    (renderer.bloom, renderer.backdrop) = (0.0, 0.0);
    let screen = Offscreen::new(&gpu, SIZE, TextureFormat::Rgba8Unorm);
    let count = modes::all(&renderer.setup(&gpu)).len();
    assert!(count > modes::KEYED);
    let plays =
        [(110.0, -0.8), (110.0, 0.8), (3_520.0, -0.8), (3_520.0, 0.8)].map(|(hz, pan)| notes(hz, pan));
    // Die Szenen und das Stereofeld, dort ist der Ort die Aussage.
    let placing = |renderer: &Renderer| {
        let all = modes::all(&renderer.setup(&gpu)).into_iter().enumerate();
        all.filter(|(i, mode)| (modes::MEASURING..modes::KEYED).contains(i) || mode.info().id == "stereofeld")
            .map(|(_, mode)| mode)
            .collect::<Vec<_>>()
    };
    // Jede Szene beginnt für jeden Ton neu.
    let mut pictures: Vec<Vec<Vec<f64>>> = Vec::new();
    for frames in &plays {
        let mut shows = placing(&renderer);
        let picture = |mode: &mut Box<dyn gt_app::Mode>| {
            let palette = Table::of(mode.default_palette(), &[]);
            let params = mode::defaults(mode.params());
            let mut visual = Visual::default();
            let mut light = vec![0.0f64; (SIZE[0] * SIZE[1]) as usize];
            for (i, frame) in frames.iter().enumerate() {
                visual.feed(frame);
                mode.feed(&gpu, &visual);
                visual.advance(0.0107, 0.0);
                let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
                renderer.render(&gpu, SIZE, &screen.view(), &mut layers, 0.0, &visual, 0.0107, None);
                // Nach zwei Sekunden hat sich jede Szene eingespielt.
                if i > 190 && i % 8 == 0 {
                    for (sum, pixel) in light.iter_mut().zip(screen.read(&gpu).as_chunks::<4>().0) {
                        *sum += f64::from(pixel[0].max(pixel[1]).max(pixel[2])).powi(2);
                    }
                }
            }
            light
        };
        pictures.push(shows.iter_mut().map(picture).collect());
    }
    let mut wrong = Vec::new();
    for (i, mode) in placing(&renderer).iter().enumerate() {
        let id = mode.info().id;
        let [low_left, low_right, high_left, high_right] = [0, 1, 2, 3].map(|play| &pictures[play][i]);
        // Nur die Seite ist anders, dann nur die Tonhöhe.
        let sides = [(low_left, low_right), (high_left, high_right)]
            .map(|(left, right)| center(right, left)[0] - center(left, right)[0]);
        let pitch = [(low_left, high_left), (low_right, high_right)].map(|(low, high)| {
            let (low, high) = (center(low, high), center(high, low));
            [high[1] - low[1], high[2] - low[2]]
        });
        // In diesen beiden liegen hohe Töne außen statt oben.
        let outward = usize::from(["feuerwerk", "cover"].contains(&id));
        let pitch = pitch.map(|both| both[outward]);
        let whole = ["partikel", "kugel", "figuren"].contains(&id);
        println!(
            "{id:10} links/rechts {:.2} {:.2}, tief/hoch {:.2} {:.2}",
            sides[0], sides[1], pitch[0], pitch[1]
        );
        let near = |apart: &f64| *apart < 0.10;
        if sides.iter().any(near) || !whole && pitch.iter().any(near) {
            wrong.push(id);
        }
    }
    assert!(wrong.is_empty(), "Töne liegen am falschen Ort: {wrong:?}");
}
