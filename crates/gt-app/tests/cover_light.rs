//! „Cover aus Licht" zeigt die Farben des Covers am richtigen Platz und setzt sich bei einem neuen zusammen.

use gt_app::{
    Gpu, Layer, Mode, Offscreen, Output, Renderer, TextureFormat, Visual,
    cover::Image,
    mode, modes,
    palette::{COVER, Table, srgb_to_linear},
};

const SIZE: [u32; 2] = [640, 360];

fn cover(left: [u8; 3], right: [u8; 3]) -> Image {
    let row = |x: usize| if x < 8 { left } else { right };
    let pixels = (0..16 * 16).flat_map(|i| {
        let [r, g, b] = row(i % 16);
        [r, g, b, 255]
    });
    Image { size: [16, 16], pixels: pixels.collect() }
}

struct Scene {
    gpu: Gpu,
    renderer: Renderer,
    mode: Box<dyn Mode>,
    screen: Offscreen,
    visual: Visual,
}

impl Scene {
    /// Zeichnet so viele Sekunden und liefert die Summe je Farbe (linear) für linken Rand, linke Hälfte, rechte Hälfte.
    fn run(&mut self, seconds: f32) -> [[f32; 3]; 3] {
        let dt = 1.0 / 60.0;
        let params = mode::defaults(self.mode.params());
        let palette = Table::of(COVER, &[]).for_cover();
        for _ in 0..(seconds / dt) as usize {
            self.visual.advance(dt, 0.0);
            let mut layers = [Layer { mode: self.mode.as_mut(), params: &params, palette: &palette }];
            let view = self.screen.view();
            self.renderer.render(&self.gpu, SIZE, &view, &mut layers, 0.0, &self.visual, dt, None);
        }
        let mut sums = [[0.0; 3]; 3];
        for (i, pixel) in self.screen.read(&self.gpu).as_chunks::<4>().0.iter().enumerate() {
            let x = i % SIZE[0] as usize;
            let part = if x < 100 { 0 } else { 1 + usize::from(x >= SIZE[0] as usize / 2) };
            (0..3).for_each(|k| sums[part][k] += srgb_to_linear(f32::from(pixel[k]) / 255.0));
        }
        sums
    }
}

#[test]
fn the_cover_keeps_its_colors_and_gathers_again_after_a_change() {
    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
    renderer.backdrop = 0.0;
    let mut all = modes::all(&renderer.setup(&gpu));
    all.retain(|mode| mode.info().id == "cover");
    let screen = Offscreen::new(&gpu, SIZE, TextureFormat::Rgba8Unorm);
    renderer.set_cover(Some(&cover([230, 20, 20], [20, 20, 230])), true);
    let mut scene = Scene { gpu, renderer, mode: all.remove(0), screen, visual: Visual::default() };

    let [edge, left, right] = scene.run(1.5);
    assert!(left[0] > 4.0 * right[0] && right[2] > 4.0 * left[2], "links {left:?}, rechts {right:?}");

    scene.renderer.set_cover(Some(&cover([20, 230, 20], [20, 230, 20])), false);
    let [scattered, ..] = scene.run(0.9);
    let light = |sum: [f32; 3]| sum.iter().sum::<f32>();
    assert!(light(scattered) > 3.0 * light(edge), "Rand vorher {edge:?}, verstreut {scattered:?}");

    let [calm, left, right] = scene.run(5.0);
    assert!(light(calm) < 0.5 * light(scattered), "Rand {calm:?}, verstreut {scattered:?}");
    for half in [left, right] {
        assert!(half[1] > 4.0 * half[0].max(half[2]), "{half:?}");
    }
}
