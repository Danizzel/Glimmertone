//! Kamera der Szenen auf dem Prozessor, für Beschriftung und Ablesen. Im Shader macht `orbit` in `common.wgsl` dasselbe.

use gt_core::{SPECTRUM_BINS, scale};

use crate::{Label, Layout, Visual};

type Vec3 = [f32; 3];

fn dot(a: Vec3, b: Vec3) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Kreist um den Ursprung, y zeigt nach oben.
pub(super) struct View {
    eye: Vec3,
    pub right: Vec3,
    up: Vec3,
    pub front: Vec3,
    zoom: f32,
}

impl View {
    /// `turn` und `tilt` in Grad, `zoom` in Bildhöhen je Einheit im Abstand 1.
    pub fn orbit(turn: f32, tilt: f32, distance: f32, zoom: f32) -> Self {
        let ((st, ct), (sl, cl)) = (turn.to_radians().sin_cos(), tilt.to_radians().sin_cos());
        let front = [-st * cl, -sl, ct * cl];
        let right = [ct, 0.0, st];
        let up = [
            front[1] * right[2] - front[2] * right[1],
            front[2] * right[0] - front[0] * right[2],
            front[0] * right[1] - front[1] * right[0],
        ];
        Self { eye: front.map(|v| -v * distance), right, up, front, zoom }
    }

    /// Lage im Bild in Pixeln.
    pub fn pixel(&self, at: Vec3, layout: Layout) -> [f32; 2] {
        let to: Vec3 = std::array::from_fn(|k| at[k] - self.eye[k]);
        let scale = self.zoom / dot(to, self.front).max(0.02);
        let [width, height] = layout.size;
        [0.5 * width + dot(to, self.right) * scale * height, 0.5 * height - dot(to, self.up) * scale * height]
    }

    /// Auge und Blickrichtung (nicht normiert) durch ein Pixel.
    pub fn ray(&self, pos: [f32; 2], layout: Layout) -> (Vec3, Vec3) {
        let [width, height] = layout.size;
        let (x, y) = ((pos[0] - 0.5 * width) / height, (0.5 * height - pos[1]) / height);
        let way = std::array::from_fn(|k| self.front[k] * self.zoom + self.right[k] * x + self.up[k] * y);
        (self.eye, way)
    }

    /// Wo der Blick durch ein Pixel die Ebene durch den Ursprung mit dieser Senkrechten trifft.
    pub fn on_plane(&self, pos: [f32; 2], layout: Layout, normal: Vec3) -> Option<Vec3> {
        let (eye, way) = self.ray(pos, layout);
        let far = -dot(eye, normal) / dot(way, normal);
        (far.is_finite() && far > 0.0).then(|| std::array::from_fn(|k| eye[k] + way[k] * far))
    }

    /// Wo der Blick durch ein Pixel zuerst auf die Kugel um den Ursprung trifft, als Richtung vom Ursprung aus.
    pub fn on_ball(&self, pos: [f32; 2], layout: Layout, radius: f32) -> Option<Vec3> {
        let (eye, way) = self.ray(pos, layout);
        let (a, b, c) = (dot(way, way), dot(eye, way), dot(eye, eye) - radius * radius);
        let room = b * b - a * c;
        let far = (-b - room.max(0.0).sqrt()) / a;
        (room > 0.0 && far > 0.0).then(|| std::array::from_fn(|k| (eye[k] + way[k] * far) / radius))
    }
}

/// Wort an einer Stelle im Raum, mittig darauf.
pub(super) fn word(view: &View, layout: Layout, text: &str, at: Vec3) -> Label {
    let pos = view.pixel(at, layout);
    Label { pos, text: text.into(), align: egui::Align2::CENTER_CENTER, size: 1.0 }
}

/// Wie `openness` in `common.wgsl`.
pub(super) fn openness(visual: &Visual) -> f32 {
    visual.sound.full() * visual.presence
}

/// Was an einem Ort klingt: „440 Hz · A4 · -12 dB · links". Tonhöhe 0 bis 1, Seite -1 bis 1.
pub(super) fn tone_text(visual: &Visual, tone: f32, side: f32) -> Option<String> {
    if !(0.0..=1.0).contains(&tone) {
        return None;
    }
    let bin = tone * (SPECTRUM_BINS - 1) as f32;
    let [left, right] =
        visual.frame().spectrum.map(|spectrum| scale::u8_to_db(spectrum[bin.round() as usize]));
    let (db, place) = match side {
        ..-0.33 => (left, "links"),
        0.33.. => (right, "rechts"),
        _ => (left.max(right), "Mitte"),
    };
    let hz = scale::bin_to_hz(bin);
    Some(format!("{hz:.0} Hz · {} · {db:.0} dB · {place}", super::note_name(hz)))
}

/// Der lauteste Ton auf einer Seite (-1 bis 1), im selben Format. Für Szenen, in denen jeder Ton den ganzen Körper bewegt.
pub(super) fn loudest_text(visual: &Visual, side: f32) -> Option<String> {
    let [left, right] = &visual.frame().spectrum;
    let code = |bin: usize| match side {
        ..-0.33 => left[bin],
        0.33.. => right[bin],
        _ => left[bin].max(right[bin]),
    };
    let level = |bin: usize| visual.spectrum_value(bin, scale::u8_to_db(code(bin)));
    let top =
        (0..SPECTRUM_BINS).filter(|bin| code(*bin) > 0).max_by(|a, b| level(*a).total_cmp(&level(*b)))?;
    tone_text(visual, top as f32 / (SPECTRUM_BINS - 1) as f32, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_through_a_pixel_hits_what_is_drawn_there() {
        let layout = Layout::new([1920, 1080]);
        let view = View::orbit(25.0, 32.0, 1.6, 1.75);
        let near = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        for at in [[0.3, 0.0, 0.1], [-0.4, 0.0, -0.3], [0.0, 0.0, 0.0]] {
            let hit = view.on_plane(view.pixel(at, layout), layout, [0.0, 1.0, 0.0]).unwrap();
            assert!(near(hit, at), "{hit:?} statt {at:?}");
        }
        // Ein Punkt auf der Vorderseite der Kugel.
        let front = view.eye.map(|v| v / 1.6);
        let hit = view.on_ball(view.pixel(front.map(|v| 0.2 * v), layout), layout, 0.2).unwrap();
        assert!(near(hit, front), "{hit:?} statt {front:?}");
        assert!(view.on_ball([5.0, 5.0], layout, 0.2).is_none());
    }
}
