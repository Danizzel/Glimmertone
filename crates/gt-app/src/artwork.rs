//! Das Albumcover auf der Grafikkarte: einmal scharf für Modi, einmal weich als Hintergrund. Ein neues Cover blendet ein.

use crate::{
    Gpu,
    cover::Image,
    palette::{from_oklab, srgb_to_linear, to_oklab},
    renderer::half_from_f32,
    visual::blend,
};

/// Seitenlängen in Bildpunkten.
const SHARP: usize = 256;
const SOFT: usize = 32;
/// Das scharfe Cover gibt es auch halb so groß, viertel so groß und so weiter. Die kleinste Stufe hat 16 × 16 Punkte.
const LEVELS: u32 = 5;
/// Nach so vielen Sekunden ist ein neues Cover zu zwei Dritteln da.
const FADE: f32 = 0.7;
/// So hell ist der Hintergrund höchstens: je Farbkanal und als Leuchtdichte. Sonst wirken graue Cover viel heller als bunte.
const SOFT_PEAK: f32 = 0.3;
const SOFT_LUMINANCE: f32 = 0.08;
/// Weichzeichnen macht Farben grau, das gleicht es aus.
const VIVID: f32 = 1.5;

/// Lineares RGB, Alpha 1, wo es ein Cover gibt.
type Pixels = Vec<[f32; 4]>;

struct Picture {
    texture: wgpu::Texture,
    side: usize,
    shown: Pixels,
    target: Pixels,
    settled: bool,
}

pub(crate) struct Artwork {
    sharp: Picture,
    soft: Picture,
}

impl Artwork {
    pub fn new(gpu: &Gpu) -> Self {
        Self { sharp: Picture::new(gpu, SHARP, LEVELS), soft: Picture::new(gpu, SOFT, 1) }
    }

    pub fn sharp(&self) -> wgpu::TextureView {
        self.sharp.texture.create_view(&Default::default())
    }

    pub fn soft(&self) -> wgpu::TextureView {
        self.soft.texture.create_view(&Default::default())
    }

    /// `None` blendet das Cover aus.
    pub fn set(&mut self, image: Option<&Image>) {
        let sharp = image.and_then(|image| shrink(image, SHARP));
        self.soft.show(sharp.as_ref().map(soften));
        self.sharp.show(sharp);
    }

    /// Springt ohne Überblendung zum Ziel.
    pub fn finish(&mut self) {
        for picture in [&mut self.sharp, &mut self.soft] {
            picture.shown.clone_from(&picture.target);
        }
    }

    pub fn advance(&mut self, gpu: &Gpu, dt: f32) {
        self.sharp.advance(gpu, dt);
        self.soft.advance(gpu, dt);
    }
}

impl Picture {
    fn new(gpu: &Gpu, side: usize, levels: u32) -> Self {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let texture = gpu.texture("Cover", [side as u32; 2], levels, wgpu::TextureFormat::Rgba16Float, usage);
        let empty = vec![[0.0; 4]; side * side];
        Self { texture, side, shown: empty.clone(), target: empty, settled: true }
    }

    fn show(&mut self, pixels: Option<Pixels>) {
        self.target = pixels.unwrap_or_else(|| vec![[0.0; 4]; self.side * self.side]);
        self.settled = false;
    }

    fn advance(&mut self, gpu: &Gpu, dt: f32) {
        if self.settled {
            return;
        }
        let step = blend(dt, FADE);
        let mut rest = 0.0f32;
        for (shown, target) in self.shown.iter_mut().flatten().zip(self.target.iter().flatten()) {
            *shown += (target - *shown) * step;
            rest = rest.max((target - *shown).abs());
        }
        if rest < 0.002 {
            self.shown.clone_from(&self.target);
            self.settled = true;
        }
        let mut smaller = Pixels::new();
        for level in 0..self.texture.mip_level_count() {
            let side = self.side >> level;
            if level > 0 {
                smaller = halved(if level == 1 { &self.shown } else { &smaller }, side);
            }
            let pixels = if level == 0 { &self.shown } else { &smaller };
            let texels: Vec<[u16; 4]> = pixels.iter().map(|pixel| pixel.map(half_from_f32)).collect();
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo { mip_level: level, ..self.texture.as_image_copy() },
                bytemuck::cast_slice(&texels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((side * 8) as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: 1 },
            );
        }
    }
}

/// Mittelt je vier Punkte, übrig bleiben `side` × `side`.
fn halved(pixels: &Pixels, side: usize) -> Pixels {
    let average = |i: usize| {
        let first = 2 * (i / side * 2 * side + i % side);
        let four = [first, first + 1, first + 2 * side, first + 2 * side + 1];
        std::array::from_fn(|k| four.iter().map(|at| pixels[*at][k]).sum::<f32>() / 4.0)
    };
    (0..side * side).map(average).collect()
}

/// Mittelt das quadratische Mittelstück auf `side` × `side` Punkte.
fn shrink(image: &Image, side: usize) -> Option<Pixels> {
    let [width, height] = image.size.map(|v| v as usize);
    let edge = width.min(height);
    if edge == 0 || image.pixels.len() < 4 * width * height {
        return None;
    }
    let (left, top) = ((width - edge) / 2, (height - edge) / 2);
    let linear: [f32; 256] = std::array::from_fn(|byte| srgb_to_linear(byte as f32 / 255.0));
    // Mindestens ein Punkt je Feld, kleine Cover werden so vergrößert.
    let range = |i: usize| {
        let from = i * edge / side;
        from..((i + 1) * edge / side).max(from + 1)
    };
    let average = |i: usize| {
        let (rows, columns) = (range(i / side), range(i % side));
        let count = (rows.len() * columns.len()) as f32;
        let mut sum = [0.0; 3];
        for y in rows {
            for x in columns.clone() {
                let at = 4 * ((top + y) * width + left + x);
                (0..3).for_each(|k| sum[k] += linear[usize::from(image.pixels[at + k])]);
            }
        }
        let [r, g, b] = sum.map(|v| v / count);
        [r, g, b, 1.0]
    };
    Some((0..side * side).map(average).collect())
}

/// Stark weichgezeichnet und nicht zu hell.
fn soften(sharp: &Pixels) -> Pixels {
    let step = SHARP / SOFT;
    let mut pixels: Pixels = (0..SOFT * SOFT)
        .map(|i| {
            let (row, column) = (i / SOFT * step, i % SOFT * step);
            let sum = (0..step * step).fold([0.0f32; 4], |sum, k| {
                let pixel = sharp[(row + k / step) * SHARP + column + k % step];
                std::array::from_fn(|c| sum[c] + pixel[c])
            });
            sum.map(|v| v / (step * step) as f32)
        })
        .collect();
    const REACH: isize = 6;
    let weights: Vec<f32> = (-REACH..=REACH).map(|k| (-(k * k) as f32 / 9.0).exp()).collect();
    let total: f32 = weights.iter().sum();
    for stride in [1, SOFT] {
        pixels = (0..pixels.len())
            .map(|i| {
                let at = i / stride % SOFT;
                let mut sum = [0.0f32; 4];
                for (weight, k) in weights.iter().zip(-REACH..) {
                    let other = at.saturating_add_signed(k).min(SOFT - 1);
                    let pixel = pixels[i - at * stride + other * stride];
                    (0..4).for_each(|c| sum[c] += weight * pixel[c]);
                }
                sum.map(|v| v / total)
            })
            .collect();
    }
    for pixel in &mut pixels {
        let [light, a, b] = to_oklab([pixel[0], pixel[1], pixel[2]]);
        let rgb = from_oklab([light, VIVID * a, VIVID * b]);
        (0..3).for_each(|k| pixel[k] = rgb[k].max(0.0));
    }
    let peak = pixels.iter().flat_map(|pixel| &pixel[..3]).fold(0.0f32, |a, b| a.max(*b));
    let luminance = |p: &[f32; 4]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let brightest = pixels.iter().map(luminance).fold(0.0, f32::max);
    let scale = (SOFT_PEAK / peak.max(1e-3)).min(SOFT_LUMINANCE / brightest.max(1e-3)).min(1.6);
    pixels.iter().map(|[r, g, b, a]| [r * scale, g * scale, b * scale, *a]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(size: [u32; 2], color: impl Fn(u32, u32) -> [u8; 3]) -> Image {
        let pixel = |i: u32| {
            let [r, g, b] = color(i % size[0], i / size[0]);
            [r, g, b, 255]
        };
        Image { size, pixels: (0..size[0] * size[1]).flat_map(pixel).collect() }
    }

    #[test]
    fn covers_of_any_size_keep_their_colors() {
        for size in [[1, 1], [3, 7], [159, 161], [640, 640], [900, 300]] {
            let pixels = shrink(&image(size, |_, _| [255, 0, 0]), SHARP).unwrap();
            assert_eq!(pixels.len(), SHARP * SHARP);
            assert!(pixels.iter().all(|p| p[0] > 0.999 && p[1] == 0.0 && p[3] == 1.0), "{size:?}");
        }
        assert!(shrink(&Image { size: [0, 0], pixels: Vec::new() }, SHARP).is_none());
    }

    #[test]
    fn every_smaller_level_shows_the_same_picture() {
        let quarters =
            image([64, 64], |x, y| [if x < 32 { 255 } else { 0 }, if y < 32 { 255 } else { 0 }, 128]);
        let mut pixels = shrink(&quarters, SHARP).unwrap();
        let blue = pixels[0][2];
        for level in 1..LEVELS {
            let side = SHARP >> level;
            pixels = halved(&pixels, side);
            assert_eq!(pixels.len(), side * side);
            let corners = [0, side - 1, side * (side - 1), side * side - 1].map(|i| pixels[i]);
            let expected = [[1.0, 1.0], [0.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
            for (corner, [red, green]) in corners.iter().zip(expected) {
                let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
                assert!(
                    near(corner[0], red)
                        && near(corner[1], green)
                        && near(corner[2], blue)
                        && corner[3] == 1.0
                );
            }
        }
    }

    #[test]
    fn left_stays_left_and_the_background_is_never_glaring() {
        let half = image([320, 320], |x, _| if x < 160 { [255; 3] } else { [0, 0, 255] });
        let sharp = shrink(&half, SHARP).unwrap();
        assert!(sharp[0][0] > 0.99 && sharp[SHARP - 1][0] < 0.01);
        let soft = soften(&sharp);
        assert!(soft[0][0] > 4.0 * soft[SOFT - 1][0]);
        assert!(soft.iter().all(|p| p[..3].iter().all(|v| *v <= SOFT_PEAK + 1e-4)));
    }
}
