//! Farbtests: Bekannte lineare Farben müssen in SDR, scRGB und HDR10 rechnerisch richtig ankommen.

use gt_app::{
    Gpu, Layer, Mode, ModeInfo, Offscreen, Output, OutputKind, Param, Renderer, TextureFormat, Visual,
    cover::Image, mode::RenderCtx, palette::Table,
};

/// Füllt das ganze Bild mit einer Farbe.
#[derive(Default)]
struct Fill {
    color: [f32; 3],
    stage: f32,
}

impl Mode for Fill {
    fn info(&self) -> &'static ModeInfo {
        &ModeInfo { id: "farbe", name: "Farbe", description: "" }
    }

    fn params(&self) -> &'static [Param] {
        &[]
    }

    fn render(&mut self, ctx: &mut RenderCtx) {
        ctx.fill(self.color);
    }

    fn stage(&self) -> f32 {
        self.stage
    }
}

fn pixel(gpu: &Gpu, output: Output, color: [f32; 3]) -> Vec<u8> {
    let size = [32, 32];
    let screen = Offscreen::new(gpu, size, output.format);
    let mut renderer = Renderer::new(gpu, output);
    renderer.bloom = 0.0;
    let mut mode = Fill { color, ..Fill::default() };
    let palette = Table::fixed();
    let mut layers = [Layer { mode: &mut mode, params: &[], palette: &palette }];
    renderer.render(gpu, size, &screen.view(), &mut layers, 0.0, &Visual::default(), 0.01, None);
    let pixels = screen.read(gpu);
    let bytes = pixels.len() / (32 * 32);
    pixels[bytes * (16 * 32 + 16)..][..bytes].to_vec()
}

fn srgb(x: f32) -> f32 {
    if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

fn half(bytes: &[u8]) -> f32 {
    let bits = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
    let (exponent, fraction) = (bits >> 10 & 31, bits & 1023);
    if exponent == 0 { 0.0 } else { (1.0 + fraction as f32 / 1024.0) * 2f32.powi(exponent as i32 - 15) }
}

fn pq(nits: f32) -> f32 {
    let y = (nits / 10_000.0).powf(0.159_301_76);
    ((0.835_937_5 + 18.851_563 * y) / (1.0 + 18.6875 * y)).powf(78.84375)
}

#[test]
fn known_colors_arrive_correctly_in_every_output() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let color = [0.5, 0.2, 0.05];

    let sdr = pixel(&gpu, Output::sdr(TextureFormat::Rgba8Unorm), color);
    for (byte, linear) in sdr.iter().zip(color) {
        assert!((f32::from(*byte) - 255.0 * srgb(linear)).abs() <= 1.1, "{sdr:?}");
    }

    // Weiß des Desktops bei 200 nits, Monitor schafft 1000: 3,0 liegt unter dem Knick und bleibt gleich.
    let hdr = |kind, format| Output { kind, format, white_nits: 200.0, peak_nits: 1_000.0 };
    let bright = [3.0, 1.0, 0.5];
    let scrgb = pixel(&gpu, hdr(OutputKind::ScRgb, TextureFormat::Rgba16Float), bright);
    for (bytes, linear) in scrgb.chunks(2).zip(bright) {
        let expected = linear * 200.0 / 80.0;
        assert!((half(bytes) / expected - 1.0).abs() < 0.01, "{} statt {expected}", half(bytes));
    }

    // Grau bleibt in BT.2020 grau, daher lässt sich PQ direkt nachrechnen.
    let hdr10 = pixel(&gpu, hdr(OutputKind::Hdr10, TextureFormat::Rgb10a2Unorm), [2.0; 3]);
    let bits = u32::from_le_bytes(hdr10.try_into().unwrap());
    for shift in [0, 10, 20] {
        let value = (bits >> shift & 1023) as f32;
        assert!((value - 1023.0 * pq(400.0)).abs() <= 1.6, "{value} statt {}", 1023.0 * pq(400.0));
    }
}

#[test]
fn highlights_are_limited_to_the_peak_and_never_clip_hard() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let output = Output {
        kind: OutputKind::ScRgb,
        format: TextureFormat::Rgba16Float,
        white_nits: 200.0,
        peak_nits: 800.0,
    };
    let mut last = 0.0;
    for light in [2.9, 3.5, 5.0, 10.0, 20.0] {
        let nits = half(&pixel(&gpu, output, [light; 3])) * 80.0;
        assert!(nits > last && nits <= 801.0, "{light}: {nits} nits nach {last}");
        last = nits;
    }
}

/// Mitte der oberen Kante mit einem roten Cover dahinter.
fn with_cover(gpu: &Gpu, color: [f32; 3], stage: f32) -> [u8; 4] {
    let output = Output::sdr(TextureFormat::Rgba8Unorm);
    let size = [64, 64];
    let screen = Offscreen::new(gpu, size, output.format);
    let mut renderer = Renderer::new(gpu, output);
    (renderer.bloom, renderer.backdrop) = (0.0, 1.0);
    renderer.set_cover(Some(&Image { size: [1, 1], pixels: vec![255, 0, 0, 255] }), true);
    let mut visual = Visual::default();
    (visual.presence, visual.mood.energy) = (1.0, 1.0);
    let mut mode = Fill { color, stage };
    let palette = Table::fixed();
    let mut layers = [Layer { mode: &mut mode, params: &[], palette: &palette }];
    renderer.render(gpu, size, &screen.view(), &mut layers, 0.0, &visual, 0.01, None);
    let pixels = screen.read(gpu);
    std::array::from_fn(|k| pixels[4 * (4 * 64 + 32) + k])
}

#[test]
fn the_cover_fills_only_dark_places_of_modes_that_allow_it() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let black = with_cover(&gpu, [0.0; 3], 0.0);
    assert!(black[0] <= 1, "{black:?}");
    let red = with_cover(&gpu, [0.0; 3], 1.0);
    assert!(red[0] > 60 && red[1] < 30, "{red:?}");
    let [without, with] = [0.0, 1.0].map(|stage| with_cover(&gpu, [0.6; 3], stage));
    assert!(with[0].abs_diff(without[0]) < 12 && with[1].abs_diff(without[1]) < 3, "{without:?} {with:?}");
}

/// Ganzes Bild in einer Farbe, durchsichtig wie auf dem Desktop. Das Licht ist seit `seconds` da.
fn see_through(
    gpu: &Gpu,
    output: Output,
    color: [f32; 3],
    strength: f32,
    shade: f32,
    seconds: f32,
) -> Vec<u8> {
    let size = [128, 128];
    let screen = Offscreen::new(gpu, size, output.format);
    let mut renderer = Renderer::new(gpu, output);
    (renderer.bloom, renderer.backdrop, renderer.see_through) = (0.0, 1.0, Some(strength));
    renderer.shade = shade;
    renderer.set_cover(Some(&Image { size: [1, 1], pixels: vec![255, 0, 0, 255] }), true);
    let mut visual = Visual::default();
    (visual.presence, visual.mood.energy) = (1.0, 1.0);
    let mut mode = Fill { color, stage: 1.0 };
    let palette = Table::fixed();
    let mut layers = [Layer { mode: &mut mode, params: &[], palette: &palette }];
    renderer.render(gpu, size, &screen.view(), &mut layers, 0.0, &visual, seconds, None);
    screen.read(gpu)
}

#[test]
fn on_the_desktop_only_light_is_visible() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let sdr = Output::sdr(TextureFormat::Rgba8Unorm);
    // Schwarz und Stille sind ganz durchsichtig, auch ohne Rauschen und ohne Cover dahinter.
    assert!(see_through(&gpu, sdr, [0.0; 3], 1.0, 0.6, 5.0).iter().all(|byte| *byte == 0));
    assert!(see_through(&gpu, sdr, [0.6, 0.3, 0.1], 0.0, 0.6, 5.0).iter().all(|byte| *byte == 0));

    let color = [0.5, 0.2, 0.05];
    let pixels = see_through(&gpu, sdr, color, 1.0, 0.0, 5.0);
    let at = |x: usize, y: usize| &pixels[4 * (y * 128 + x)..][..4];
    // In der Mitte stimmt die Farbe, und die Deckkraft ist so groß wie der hellste Kanal.
    for (byte, linear) in at(64, 64).iter().zip([color[0], color[1], color[2], color[0]]) {
        assert!((f32::from(*byte) - 255.0 * srgb(linear)).abs() <= 1.1, "{:?}", at(64, 64));
    }
    // Zum Rand hin läuft das Licht aus, damit niemand die Kante des Fensters sieht.
    assert!(at(0, 64)[3] <= 6 && at(127, 64)[3] <= 6 && at(64, 0)[3] <= 6 && at(0, 0)[3] == 0);
    let row: Vec<u8> = (0..64).map(|x| at(x, 64)[3]).collect();
    assert!(row.windows(2).all(|pair| pair[0] <= pair[1].saturating_add(1)), "{row:?}");

    // In HDR genauso, nur linear und mit dem Weiß des Desktops.
    let hdr = Output {
        kind: OutputKind::ScRgb,
        format: TextureFormat::Rgba16Float,
        white_nits: 160.0,
        peak_nits: 800.0,
    };
    let pixels = see_through(&gpu, hdr, color, 1.0, 0.0, 5.0);
    let middle: Vec<f32> = pixels[8 * (64 * 128 + 64)..][..8].chunks(2).map(half).collect();
    for (found, wanted) in middle.iter().zip([2.0 * color[0], 2.0 * color[1], 2.0 * color[2], srgb(color[0])])
    {
        assert!((found - wanted).abs() < 0.01, "{middle:?}");
    }
}

#[test]
fn the_desktop_gets_darker_only_around_the_light() {
    let gpu = Gpu::headless().expect("Grafikkarte");
    let sdr = Output::sdr(TextureFormat::Rgba8Unorm);
    let shown = |shade, seconds| see_through(&gpu, sdr, [0.10, 0.04, 0.01], 1.0, shade, seconds);
    let (plain, shaded, at_once) = (shown(0.0, 5.0), shown(0.6, 5.0), shown(0.6, 0.006));
    let at = |pixels: &[u8], x: usize| -> [u8; 4] { std::array::from_fn(|k| pixels[4 * (64 * 128 + x) + k]) };
    let (before, after) = (at(&plain, 64), at(&shaded, 64));
    // Die Farbe bleibt, nur der Grund dahinter tritt zurück. Ein gutes Viertel davon bleibt aber stehen.
    assert!((0..3).all(|k| before[k].abs_diff(after[k]) <= 1), "{before:?} {after:?}");
    assert!(after[3] > before[3] + 40 && after[3] < 190, "{before:?} {after:?}");
    // Weit um das Licht kommt der Schatten träge, sonst pumpte der Hintergrund bei jedem Schlag.
    assert!(at(&at_once, 64)[3] + 25 < after[3], "{:?} {after:?}", at(&at_once, 64));
    // Am Rand des Fensters läuft auch die Abdunklung aus.
    assert!(at(&shaded, 0)[3] <= 6 && at(&shaded, 127)[3] <= 6);
}
