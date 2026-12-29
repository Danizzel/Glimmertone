//! Farben aus dem Albumcover.

use std::f32::consts::TAU;

use crate::palette::{Stop, hex_to_linear, in_gamut, linear_to_srgb, to_oklab};

/// Bild in RGBA, 8 Bit, sRGB.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}

const HUES: usize = 36;
/// Weniger bunte Bildpunkte zählen nicht als Farbe.
const MIN_CHROMA: f32 = 0.045;
/// So viel vom Bild muss bunt sein, sonst gilt es als grau.
const MIN_SHARE: f32 = 0.03;

/// Palette aus den ein bis zwei wichtigsten Farben, von dunkel nach hell. `None` bei grauen Covern.
pub fn stops(image: &Image) -> Option<Vec<Stop>> {
    let mut weight = [0.0f32; HUES];
    let mut chroma = [0.0f32; HUES];
    let (mut colorful, mut all) = (0usize, 0usize);
    for pixel in image.pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 127) {
        all += 1;
        let rgb = u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]);
        let [light, a, b] = to_oklab(hex_to_linear(rgb));
        let strength = a.hypot(b);
        if strength < MIN_CHROMA || !(0.12..0.97).contains(&light) {
            continue;
        }
        colorful += 1;
        let hue = ((b.atan2(a) / TAU).rem_euclid(1.0) * HUES as f32) as usize % HUES;
        weight[hue] += strength;
        chroma[hue] += strength * strength;
    }
    if all == 0 || (colorful as f32) < MIN_SHARE * all as f32 {
        return None;
    }
    // Benachbarte Töne gehören zusammen.
    let around = |values: &[f32; HUES], hue: usize| {
        values[(hue + HUES - 1) % HUES] + 2.0 * values[hue] + values[(hue + 1) % HUES]
    };
    let strongest = |allowed: &dyn Fn(usize) -> bool| {
        (0..HUES)
            .filter(|hue| allowed(*hue))
            .max_by(|a, b| around(&weight, *a).total_cmp(&around(&weight, *b)))
    };
    let first = strongest(&|_| true)?;
    let apart = |hue: usize| {
        let distance = hue.abs_diff(first);
        distance.min(HUES - distance)
    };
    let second = strongest(&|hue| apart(hue) >= HUES / 7)
        .filter(|hue| around(&weight, *hue) > 0.15 * around(&weight, first));

    let angle = |hue: usize| (hue as f32 + 0.5) / HUES as f32 * TAU;
    let strength = |hue: usize| (around(&chroma, hue) / around(&weight, hue)).clamp(0.09, 0.22);
    let (main, main_chroma) = (angle(first), strength(first));
    // Ohne zweite Farbe reicht eine leichte Drehung ins Warme, sonst wirkt der Verlauf flach.
    let (accent, accent_chroma) =
        second.map_or((main + 0.35, main_chroma), |hue| (angle(hue), strength(hue)));
    let stop =
        |at, light, hue: f32, chroma: f32, glow| Stop { at, rgb: to_hex(light, hue, chroma), light: glow };
    Some(vec![
        stop(0.0, 0.05, main, 0.01, 1.0),
        stop(0.20, 0.22, main, 0.6 * main_chroma, 1.0),
        stop(0.44, 0.42, main, main_chroma, 1.0),
        stop(0.64, 0.60, main, main_chroma, 1.0),
        stop(0.82, 0.76, accent, accent_chroma, 1.3),
        stop(1.0, 0.95, accent, 0.035, 2.6),
    ])
}

/// Kräftige, helle Farbe der Palette für gewählte Knöpfe in der Leiste.
pub fn accent(stops: &[Stop]) -> Option<u32> {
    stops.iter().rev().nth(1).map(|stop| stop.rgb)
}

/// Oklab-Farbe als sRGB.
fn to_hex(light: f32, hue: f32, chroma: f32) -> u32 {
    let [r, g, b] = in_gamut(light, hue, chroma).map(|v| (255.0 * linear_to_srgb(v)).round() as u32);
    r << 16 | g << 8 | b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Table;

    /// Bild aus Farben mit ihrem Anteil in Hundertsteln.
    fn cover(parts: &[(u32, usize)]) -> Image {
        let pixel = |rgb: u32| [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255];
        let pixels: Vec<u8> = parts.iter().flat_map(|(rgb, count)| pixel(*rgb).repeat(count * 4)).collect();
        Image { size: [20, 20], pixels }
    }

    fn hue_of(rgb: u32) -> f32 {
        let [_, a, b] = to_oklab(hex_to_linear(rgb));
        b.atan2(a)
    }

    fn hue_distance(a: u32, b: u32) -> f32 {
        let distance = (hue_of(a) - hue_of(b)).rem_euclid(TAU);
        distance.min(TAU - distance)
    }

    #[test]
    fn the_main_colors_of_the_cover_return() {
        for (main, accent) in [(0xc02030, 0x2050d0), (0x208040, 0xe0b020), (0x702090, 0x20b0b0)] {
            let stops = stops(&cover(&[(main, 50), (accent, 25), (0x101010, 25)])).unwrap();
            assert!(hue_distance(stops[2].rgb, main) < 0.25, "{main:06x} wurde {:06x}", stops[2].rgb);
            assert!(hue_distance(stops[4].rgb, accent) < 0.25, "{accent:06x} wurde {:06x}", stops[4].rgb);
        }
    }

    #[test]
    fn gray_covers_have_no_colors() {
        assert_eq!(stops(&cover(&[(0x000000, 40), (0x808080, 30), (0xffffff, 30)])), None);
        // Ein winziger bunter Fleck macht noch kein buntes Cover.
        assert_eq!(stops(&cover(&[(0x303030, 98), (0xff0000, 2)])), None);
        assert_eq!(stops(&Image { size: [0, 0], pixels: Vec::new() }), None);
        assert_eq!(stops(&Image { size: [1, 1], pixels: vec![255, 0, 0, 0] }), None);
    }

    #[test]
    fn every_cover_palette_gets_steadily_brighter() {
        for main in [0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0x7a5230] {
            for accent in [main, 0x0040ff, 0xffd000] {
                let table = Table::new(&stops(&cover(&[(main, 60), (accent, 40)])).unwrap());
                let light = |c: &[f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                let steady = table.colors().windows(2).all(|w| light(&w[1]) >= light(&w[0]) - 1e-3);
                assert!(steady, "{main:06x} {accent:06x}");
            }
        }
    }
}
