//! In diesen Szenen bewegt jeder Ton den ganzen Körper. Darum muss jeder Klang seine eigene Form haben, und derselbe Klang immer dieselbe.

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{Gpu, Layer, Offscreen, Output, Renderer, TextureFormat, Visual, mode, modes, palette::Table};
use gt_core::FeatureFrame;
use gt_signals::{Stereo, synth};

const RATE: u32 = 48_000;
const SIZE: [u32; 2] = [480, 270];
/// Kantenlänge der Felder, in denen verglichen wird. So zählt die Form und nicht das einzelne Staubkorn.
const CELL: usize = 6;
const BODIES: [&str; 3] = ["partikel", "kugel", "figuren"];
/// So viel vom Licht muss bei einem anderen Klang mindestens woanders liegen. Umriss, Ring und Größe bleiben ja gleich. Eine Szene, in der
/// zwei Akkorde kaum zu unterscheiden sind, liegt bei 0,02 bis 0,04.
const APART: f64 = 0.07;

fn chord(notes: &[f64]) -> Vec<FeatureFrame> {
    let mut audio = Stereo::silence(RATE, 2.5);
    synth::pad(&mut audio, 0.0, 2.5, notes, 0.3, 0.2);
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 }).unwrap();
    let mut frames = Vec::new();
    analyzer.push(&samples, 0, |frame| frames.push(*frame));
    frames
}

/// Helligkeit je Feld über die letzte halbe Sekunde.
fn picture(gpu: &Gpu, renderer: &mut Renderer, id: &str, frames: &[FeatureFrame]) -> Vec<f64> {
    let screen = Offscreen::new(gpu, SIZE, TextureFormat::Rgba8Unorm);
    let mut all = modes::all(&renderer.setup(gpu));
    let mode = all.iter_mut().find(|mode| mode.info().id == id).unwrap();
    let palette = Table::of(mode.default_palette(), &[]);
    let params = mode::defaults(mode.params());
    let mut visual = Visual::default();
    let mut cells = vec![0.0; SIZE[0] as usize / CELL * (SIZE[1] as usize / CELL)];
    for (i, frame) in frames.iter().enumerate() {
        visual.feed(frame);
        mode.feed(gpu, &visual);
        visual.advance(0.0107, 0.0);
        let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette: &palette }];
        renderer.render(gpu, SIZE, &screen.view(), &mut layers, 0.0, &visual, 0.0107, None);
        if i + 47 > frames.len() && i % 6 == 0 {
            for (at, pixel) in screen.read(gpu).as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (at % SIZE[0] as usize / CELL, at / SIZE[0] as usize / CELL);
                cells[y * (SIZE[0] as usize / CELL) + x] +=
                    f64::from(pixel[0].max(pixel[1]).max(pixel[2])).sqrt();
            }
        }
    }
    cells
}

/// Anteil des Lichts, der an anderen Stellen liegt: 0 dasselbe Bild, 1 nichts gemeinsam.
fn apart(a: &[f64], b: &[f64]) -> f64 {
    let (all_a, all_b) = (a.iter().sum::<f64>(), b.iter().sum::<f64>());
    0.5 * a.iter().zip(b).map(|(a, b)| (a / all_a - b / all_b).abs()).sum::<f64>()
}

#[test]
fn every_sound_has_its_own_shape() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    // Leuchten und Hintergrund verteilen Licht über das ganze Bild, hier zählt nur die Szene.
    (renderer.bloom, renderer.backdrop) = (0.0, 0.0);
    // A-Moll, F-Dur, derselbe A-Moll eine Oktave höher und ein enger, reibender Klang.
    let sounds = [
        ("a-Moll", vec![110.0, 220.0, 261.63, 329.63]),
        ("F-Dur", vec![87.31, 220.0, 261.63, 349.23]),
        ("a-Moll hoch", vec![220.0, 440.0, 523.25, 659.26]),
        ("eng", vec![98.0, 207.65, 233.08, 246.94]),
    ];
    let frames = sounds.each_ref().map(|(_, notes)| chord(notes));
    let mut wrong = Vec::new();
    for id in BODIES {
        let shown = frames.each_ref().map(|frames| picture(&gpu, &mut renderer, id, frames));
        let again = apart(&shown[0], &picture(&gpu, &mut renderer, id, &frames[0]));
        println!("{id:10} zweimal a-Moll: {again:.3}");
        if again > 0.01 {
            wrong.push(format!("{id} zeigt denselben Klang verschieden"));
        }
        for a in 0..sounds.len() {
            for b in a + 1..sounds.len() {
                let far = apart(&shown[a], &shown[b]);
                println!("{id:10} {} und {}: {far:.3}", sounds[a].0, sounds[b].0);
                if far < APART {
                    wrong.push(format!("{id} {} wie {}", sounds[a].0, sounds[b].0));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
