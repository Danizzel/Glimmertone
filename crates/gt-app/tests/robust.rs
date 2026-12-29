//! Ruckler, stehende Bilder und Größenwechsel dürfen keinen Modus dauerhaft aus dem Tritt bringen.
//! Wichtig vor allem für Modi, die ihren Zustand auf der Grafikkarte weiterrechnen: Ein kaputter Wert bliebe dort für immer.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;
use gt_signals::{Style, song};

fn frames(seconds: f64) -> Vec<FeatureFrame> {
    let audio = song(Style::Electronic, 48_000, seconds).audio;
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

#[test]
fn stutters_and_new_sizes_leave_no_damage() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    let mut all = modes::all(&renderer.setup(&gpu));
    let frames = frames(6.0);
    let sizes = [[640, 360], [1, 1], [180, 700], [640, 360]];
    let screens = sizes.map(|size| (size, Offscreen::new(&gpu, size, TextureFormat::Rgba8Unorm)));
    for mode in &mut all[modes::MEASURING..modes::KEYED] {
        let name = mode.info().name;
        let palette = Table::of(mode.default_palette(), &[]);
        let mut visual = Visual::default();
        let mut draw =
            |mode: &mut dyn gt_app::Mode, visual: &mut Visual, dt: f32, screen: usize, high: bool| {
                let (size, screen) = &screens[screen];
                // Alle Regler ganz oben oder in der Mitte.
                let params: Vec<f32> = mode.params().iter().map(|param| param.max).collect();
                let params = if high { params } else { mode::defaults(mode.params()) };
                visual.advance(dt, 0.0);
                let mut layers = [Layer { mode, params: &params, palette: &palette }];
                renderer.render(&gpu, *size, &screen.view(), &mut layers, 0.0, visual, dt, None);
            };
        for (i, frame) in frames.iter().enumerate() {
            visual.feed(frame);
            mode.feed(&gpu, &visual);
            // Ein Schritt dauert 1/94 s. Dazwischen stehende Bilder, lange Ruckler und andere Größen.
            let dt = [0.0, 0.0106, 0.7, 1e-6][i % 4];
            draw(mode.as_mut(), &mut visual, dt, i / 40 % sizes.len(), i < frames.len() / 2);
        }
        for frame in &frames[200..] {
            visual.feed(frame);
            mode.feed(&gpu, &visual);
            draw(mode.as_mut(), &mut visual, 0.0106, 0, false);
        }
        let brightness = |screen: &Offscreen| {
            let pixels = screen.read(&gpu);
            let sum: f64 =
                pixels.as_chunks::<4>().0.iter().map(|p| f64::from(p[0].max(p[1]).max(p[2]))).sum();
            sum / (pixels.len() / 4) as f64
        };
        let playing = brightness(&screens[0].1);
        assert!((4.0..200.0).contains(&playing), "{name}: Helligkeit {playing} nach Rucklern");
    }
}
