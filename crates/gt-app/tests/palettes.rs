//! Eine Palette muss in jedem Modus wirken, in SDR wie in HDR.

use std::borrow::Cow;

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::{
    Gpu, Layer, Offscreen, Output, OutputKind, Renderer, TextureFormat, Visual, mode, modes,
    palette::{Palette, Stop, Table},
};
use gt_signals::{Style, song};

const SIZE: [u32; 2] = [640, 360];
const WHITE: f32 = 200.0;

/// Von Schwarz zu einer einzigen Farbe, die in HDR dreimal so hell wie Weiß leuchtet.
fn single(rgb: u32) -> Table {
    let stops = vec![
        Stop { at: 0.0, rgb: 0, light: 1.0 },
        Stop { at: 0.6, rgb, light: 1.0 },
        Stop { at: 1.0, rgb, light: 3.0 },
    ];
    let own = Palette { id: "eigene:Test".into(), name: "Test".into(), stops: Cow::Owned(stops) };
    Table::of("eigene:Test", &[own])
}

/// Mittleres Rot, mittleres Blau und hellster Wert je Modus, linear mit 1,0 als Weiß.
fn measure(gpu: &Gpu, output: Output, palette: &Table) -> Vec<(&'static str, [f32; 3])> {
    let mut renderer = Renderer::new(gpu, output);
    let mut all = modes::all(&renderer.setup(gpu));
    all.truncate(modes::KEYED);
    let screen = Offscreen::new(gpu, SIZE, output.format);
    let mut visual = Visual::default();
    let audio = song(Style::Electronic, 48_000, 10.0).audio;
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
    let dt = 512.0 / 48_000.0;
    let mut sums = vec![[0.0f32; 3]; all.len()];
    analyzer.push(&samples, 0, |frame| {
        visual.feed(frame);
        all.iter_mut().for_each(|mode| mode.feed(gpu, &visual));
        visual.advance(dt, 0.0);
        let now = frame.sample_pos as f32 / 48_000.0;
        // Erst zeichnen, wenn sich die Pegelanpassung eingestellt hat.
        if now < 8.0 {
            return;
        }
        for (mode, sum) in all.iter_mut().zip(&mut sums) {
            let params = mode::defaults(mode.params());
            let mut layers = [Layer { mode: mode.as_mut(), params: &params, palette }];
            renderer.render(gpu, SIZE, &screen.view(), &mut layers, 0.0, &visual, dt, None);
            // Einige Bilder reichen, das Auslesen ist langsam.
            if now > 9.4 && (now * 5.0).fract() < 5.0 * dt {
                for pixel in colors(&screen.read(gpu), output.kind) {
                    sum[0] += pixel[0];
                    sum[1] += pixel[2];
                    sum[2] = pixel.iter().fold(sum[2], |max, v| max.max(*v));
                }
            }
        }
    });
    all.iter().map(|mode| mode.info().name).zip(sums).collect()
}

fn colors(bytes: &[u8], kind: OutputKind) -> Vec<[f32; 3]> {
    let half = |bytes: &[u8]| {
        let bits = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let (exponent, fraction) = (bits >> 10 & 31, bits & 1023);
        let value = if exponent == 0 { 0.0 } else { 1.0 + fraction as f32 / 1024.0 };
        value * 2f32.powi(exponent as i32 - 15) * 80.0 / WHITE
    };
    match kind {
        OutputKind::Sdr => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [0, 1, 2].map(|i| gt_app::palette::srgb_to_linear(f32::from(p[i]) / 255.0)))
            .collect(),
        _ => bytes.as_chunks::<8>().0.iter().map(|p| [0, 2, 4].map(|i| half(&p[i..]))).collect(),
    }
}

#[test]
fn every_mode_uses_the_chosen_palette_in_sdr_and_hdr() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let hdr = Output {
        kind: OutputKind::ScRgb,
        format: TextureFormat::Rgba16Float,
        white_nits: WHITE,
        peak_nits: 1_000.0,
    };
    let mut failed = Vec::new();
    for output in [Output::sdr(TextureFormat::Rgba8Unorm), hdr] {
        let red = measure(&gpu, output, &single(0xff2010));
        let blue = measure(&gpu, output, &single(0x1030ff));
        for ((name, [red_r, red_b, peak]), (_, [blue_r, blue_b, _])) in red.into_iter().zip(blue) {
            let line = format!(
                "{name:<16} {:?}: Rot/Blau {:.1}, umgekehrt {:.1}, Spitze {peak:.2}",
                output.kind,
                red_r / red_b,
                blue_b / blue_r
            );
            println!("{line}");
            let bright = output.kind == OutputKind::Sdr || peak > 1.15;
            if red_r < 2.0 * red_b || blue_b < 2.0 * blue_r || !bright {
                failed.push(line);
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
