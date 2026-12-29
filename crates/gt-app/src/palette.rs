//! Farbverläufe. Gemischt wird in Oklab, damit Zwischentöne nicht grau werden.

use std::{
    borrow::Cow,
    f32::consts::{PI, TAU},
};

use gt_core::BANDS;

pub const PALETTE_STEPS: usize = 256;

/// Farbstufe: Lage 0 bis 1, sRGB-Farbe, Leuchtkraft (1 = Weiß des Desktops, mehr nutzt HDR).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: f32,
    pub rgb: u32,
    pub light: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// Fester Name für die Einstellungen, bei eigenen Paletten mit [`OWN`] davor.
    pub id: Cow<'static, str>,
    pub name: Cow<'static, str>,
    pub stops: Cow<'static, [Stop]>,
}

/// Kennung für die festen Farben eines Modus.
pub const FIXED: &str = "modus";
/// Kennung für Farben aus dem Albumcover.
pub const COVER: &str = "cover";
/// Anfang der Kennung eigener Paletten.
pub const OWN: &str = "eigene:";

const fn stop(at: f32, rgb: u32, light: f32) -> Stop {
    Stop { at, rgb, light }
}

pub const PALETTES: &[Palette] = &[
    Palette {
        id: Cow::Borrowed("glut"),
        name: Cow::Borrowed("Glut"),
        stops: Cow::Borrowed(&[
            stop(0.0, 0x020208, 1.0),
            stop(0.18, 0x1a1038, 1.0),
            stop(0.40, 0x6b1c6b, 1.0),
            stop(0.62, 0xd1434f, 1.0),
            stop(0.80, 0xff9238, 1.3),
            stop(1.0, 0xffe9b8, 2.6),
        ]),
    },
    Palette {
        id: Cow::Borrowed("eis"),
        name: Cow::Borrowed("Eis"),
        stops: Cow::Borrowed(&[
            stop(0.0, 0x01040a, 1.0),
            stop(0.22, 0x0b1f45, 1.0),
            stop(0.48, 0x12609a, 1.0),
            stop(0.74, 0x27c1d9, 1.2),
            stop(1.0, 0xe4fbff, 2.6),
        ]),
    },
    Palette {
        id: Cow::Borrowed("aurora"),
        name: Cow::Borrowed("Aurora"),
        stops: Cow::Borrowed(&[
            stop(0.0, 0x020609, 1.0),
            stop(0.22, 0x0f2a4a, 1.0),
            stop(0.45, 0x0e7c7b, 1.0),
            stop(0.68, 0x3ddc97, 1.1),
            stop(0.86, 0xc9f27b, 1.5),
            stop(1.0, 0xfff6d6, 2.6),
        ]),
    },
];

pub fn find(id: &str) -> Option<&'static Palette> {
    PALETTES.iter().find(|palette| palette.id == id)
}

/// sRGB-Kurve.
pub fn linear_to_srgb(x: f32) -> f32 {
    if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB-Kurve rückwärts.
pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

pub fn hex_to_linear(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| srgb_to_linear(((rgb >> shift) & 0xff) as f32 / 255.0))
}

pub(crate) fn to_oklab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub(crate) fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
}

/// Neue Stufe in der Mitte zwischen zweien, ohne den Verlauf zu verändern.
pub fn between(a: Stop, b: Stop) -> Stop {
    let (at, light) = (0.5 * (a.at + b.at), 0.5 * (a.light + b.light));
    let color = sample(&[a, b], at).map(|v| linear_to_srgb((v / light.max(1e-3)).min(1.0)));
    let [r, g, b] = color.map(|v| (255.0 * v).round() as u32);
    Stop { at, rgb: r << 16 | g << 8 | b, light }
}

/// Linearer Farbwert an der Stelle `at`.
pub fn sample(stops: &[Stop], at: f32) -> [f32; 3] {
    let last = stops.len() - 1;
    let i = stops.iter().rposition(|stop| stop.at <= at).unwrap_or(0).min(last.saturating_sub(1));
    let (a, b) = (stops[i], stops[(i + 1).min(last)]);
    let f = if b.at > a.at { ((at - a.at) / (b.at - a.at)).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (to_oklab(hex_to_linear(a.rgb)), to_oklab(hex_to_linear(b.rgb)));
    let mixed = from_oklab(std::array::from_fn(|k| x[k] + f * (y[k] - x[k])));
    let light = a.light + f * (b.light - a.light);
    mixed.map(|v| v.max(0.0) * light)
}

/// Bass, Mitten und Höhen in den festen Farben: rot, gelb, blau.
const FIXED_BANDS: [[f32; 3]; BANDS] = [[1.0, 0.07, 0.10], [1.0, 0.42, 0.05], [0.08, 0.62, 1.0]];
/// Woher Bass, Mitten und Höhen ihre Farbe im Verlauf nehmen, und wie hell sie sind (Oklab).
const BAND_AT: [f32; BANDS] = [0.42, 0.64, 0.84];
const BAND_LIGHT: [f32; BANDS] = [0.56, 0.70, 0.86];
/// So weit liegen die Farbtöne von Bass und Höhen mindestens auseinander, im Bogenmaß.
const BAND_SPREAD: f32 = 1.4;
/// Blassere Farben gelten als grau, dort trennt nur die Helligkeit.
const BAND_GRAY: f32 = 0.03;

/// Drei Farben aus einem Verlauf, die man immer auseinanderhält: Liegen ihre Farbtöne zu nah beieinander, rücken Bass und
/// Höhen zu beiden Seiten weg, die Mitten behalten den Ton dazwischen.
fn band_colors(stops: &[Stop]) -> [[f32; 3]; BANDS] {
    let picked = BAND_AT.map(|at| to_oklab(sample(stops, at)));
    let chroma = picked.map(|[_, a, b]| a.hypot(b));
    let hue = picked.map(|[_, a, b]| b.atan2(a));
    let colorful = chroma.iter().copied().fold(0.0, f32::max) > BAND_GRAY;
    let gap = (hue[2] - hue[0] + PI).rem_euclid(TAU) - PI;
    let middle = hue[0] + 0.5 * gap;
    let half = 0.5 * gap.abs().max(BAND_SPREAD) * if gap < 0.0 { -1.0 } else { 1.0 };
    std::array::from_fn(|band| {
        let strength = if colorful { chroma[band].clamp(0.13, 0.24) } else { 0.0 };
        in_gamut(BAND_LIGHT[band], middle + half * (band as f32 - 1.0), strength)
    })
}

/// Lineare Farbe aus Helligkeit, Farbton und Buntheit in Oklab. Zu bunte Farben verlieren Buntheit statt Helligkeit.
pub(crate) fn in_gamut(light: f32, hue: f32, mut chroma: f32) -> [f32; 3] {
    loop {
        let color = from_oklab([light, chroma * hue.cos(), chroma * hue.sin()]);
        if chroma < 0.002 || color.iter().all(|v| (-0.001..=1.001).contains(v)) {
            return color.map(|v| v.clamp(0.0, 1.0));
        }
        chroma *= 0.95;
    }
}

/// Fertige Tabelle für die Grafikkarte.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// Der Verlauf, linear RGBA. Alpha 0 heißt: Der Modus nimmt seine festen Farben.
    /// Alpha 2 heißt: Die Farben sollen aus dem Cover kommen, ein Modus darf es auch selbst zeigen.
    colors: Vec<[f32; 4]>,
    /// Bass, Mitten und Höhen, linear.
    bands: [[f32; 3]; BANDS],
}

impl Table {
    pub fn new(stops: &[Stop]) -> Self {
        let color = |i| {
            let [r, g, b] = sample(stops, i as f32 / (PALETTE_STEPS - 1) as f32);
            [r, g, b, 1.0]
        };
        Self { colors: (0..PALETTE_STEPS).map(color).collect(), bands: band_colors(stops) }
    }

    /// Feste Farben des Modus, für alles Übrige die erste Palette.
    pub fn fixed() -> Self {
        let mut table = Self::new(&PALETTES[0].stops);
        table.colors.iter_mut().for_each(|color| color[3] = 0.0);
        table.bands = FIXED_BANDS;
        table
    }

    /// Merkt sich, dass diese Farben für das Cover stehen.
    pub fn for_cover(mut self) -> Self {
        self.colors.iter_mut().for_each(|color| color[3] = 2.0);
        self
    }

    /// Palette mit dieser Kennung. Farben aus dem Cover kennt nur der Aufrufer, ohne sie gilt die erste Palette.
    pub fn of(id: &str, own: &[Palette]) -> Self {
        if id == FIXED {
            return Self::fixed();
        }
        let found = PALETTES.iter().chain(own).find(|palette| palette.id == id);
        Self::new(&found.unwrap_or(&PALETTES[0]).stops)
    }

    /// Übergang zu `other`, `mix` von 0 bis 1.
    pub fn mix(&self, other: &Self, mix: f32) -> Self {
        let blend = |a: f32, b: f32| a + (b - a) * mix;
        let colors = self.colors.iter().zip(&other.colors);
        Self {
            colors: colors.map(|(a, b)| std::array::from_fn(|k| blend(a[k], b[k]))).collect(),
            bands: std::array::from_fn(|i| {
                std::array::from_fn(|k| blend(self.bands[i][k], other.bands[i][k]))
            }),
        }
    }

    pub fn colors(&self) -> &[[f32; 4]] {
        &self.colors
    }

    /// Übergang von der Farbe des Basses (0) über die Mitten (0,5) zu den Höhen (1), so lang wie der Verlauf.
    pub fn band_gradient(&self) -> Vec<[f32; 4]> {
        let bands = self.bands.map(to_oklab);
        let color = |i| {
            let at = 2.0 * i as f32 / (PALETTE_STEPS - 1) as f32;
            let from = (at as usize).min(BANDS - 2);
            let mix = at - from as f32;
            let lab = std::array::from_fn(|k| bands[from][k] + (bands[from + 1][k] - bands[from][k]) * mix);
            let [r, g, b] = from_oklab(lab).map(|v| v.max(0.0));
            [r, g, b, 1.0]
        };
        (0..PALETTE_STEPS).map(color).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_are_hit_exactly() {
        for palette in PALETTES {
            for stop in palette.stops.iter() {
                let expected = hex_to_linear(stop.rgb).map(|v| v * stop.light);
                for (a, b) in sample(&palette.stops, stop.at).iter().zip(expected) {
                    assert!((a - b).abs() < 2e-3, "{} bei {}: {a} statt {b}", palette.id, stop.at);
                }
            }
        }
    }

    #[test]
    fn a_new_stop_keeps_the_gradient() {
        for pair in PALETTES.iter().flat_map(|palette| palette.stops.windows(2)) {
            let middle = between(pair[0], pair[1]);
            let (before, after) = (sample(pair, middle.at), sample(&[pair[0], middle, pair[1]], middle.at));
            // Weiß mit mehr Leuchtkraft passt nicht immer ganz in 8 Bit.
            let near = before.iter().zip(after).all(|(a, b)| (a - b).abs() < 0.01 + 0.03 * a);
            assert!(near, "{before:?} {after:?}");
        }
    }

    #[test]
    fn bass_mids_and_highs_never_look_alike() {
        let single = |rgb| vec![stop(0.0, 0, 1.0), stop(0.6, rgb, 1.0), stop(1.0, rgb, 2.0)];
        let own = [0xff2010, 0x1030ff, 0x20c040, 0x7a5230, 0x808080].map(single);
        for stops in PALETTES.iter().map(|palette| palette.stops.to_vec()).chain(own) {
            let bands = band_colors(&stops).map(to_oklab);
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                let apart = (0..3).map(|k| (bands[a][k] - bands[b][k]).powi(2)).sum::<f32>().sqrt();
                assert!(apart > 0.13, "{a} und {b}: {apart} bei {:06x}", stops[1].rgb);
            }
        }
        let table = Table::fixed();
        let gradient = table.band_gradient();
        for (at, band) in [(0, 0), (255, 2)] {
            for k in 0..3 {
                assert!((gradient[at][k] - FIXED_BANDS[band][k]).abs() < 0.02, "{gradient:?}");
            }
        }
    }

    #[test]
    fn palettes_get_steadily_brighter() {
        for palette in PALETTES {
            let luminance: Vec<f32> = Table::new(&palette.stops)
                .colors()
                .iter()
                .map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2])
                .collect();
            assert!(luminance.windows(2).all(|w| w[1] >= w[0] - 1e-4), "{}", palette.id);
        }
    }
}
