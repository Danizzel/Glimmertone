//! Titel, Interpret und Cover, kurz eingeblendet bei Songwechsel.

use egui::{Color32, FontId, Rect, pos2, vec2};

use super::media::Song;
use crate::Layout;

const FADE_IN: f32 = 0.35;
const FADE_OUT: f32 = 0.65;
const SECONDS: f32 = 4.0 + FADE_OUT;

pub struct Title {
    song: Song,
    cover: Option<egui::TextureHandle>,
    age: f32,
}

impl Title {
    /// Neuer Titel. Kommt nur das Cover nach, läuft die Einblendung einfach weiter.
    pub fn update(current: &mut Option<Self>, context: &egui::Context, song: Song) {
        let cover = song.cover.as_ref().map(|cover| {
            let image =
                egui::ColorImage::from_rgba_unmultiplied(cover.size.map(|side| side as usize), &cover.pixels);
            context.load_texture("Cover", image, egui::TextureOptions::LINEAR)
        });
        let age = current.as_ref().filter(|old| old.is(&song)).map_or(0.0, |old| old.age);
        *current = Some(Self { song, cover, age });
    }

    pub fn is(&self, song: &Song) -> bool {
        (&self.song.title, &self.song.artist) == (&song.title, &song.artist)
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    pub fn cover(&self) -> Option<&egui::TextureHandle> {
        self.cover.as_ref()
    }

    pub fn advance(&mut self, dt: f32) {
        self.age = (self.age + dt).min(SECONDS);
    }

    pub fn alpha(&self) -> f32 {
        (self.age / FADE_IN).min((SECONDS - self.age) / FADE_OUT).clamp(0.0, 1.0)
    }

    /// `strength` blendet die Anzeige zusätzlich aus.
    pub fn draw(&self, context: &egui::Context, layout: Layout, strength: f32) {
        let alpha = self.alpha() * strength;
        if alpha <= 0.0 {
            return;
        }
        // Alles in Bildpunkten, egui rechnet in Punkten.
        let unit = layout.scale.max(0.6) / context.pixels_per_point();
        let [width, height] = layout.size.map(|v| v / context.pixels_per_point());
        let painter = context.layer_painter(egui::LayerId::background());
        let white = |strength: f32| Color32::from_white_alpha((255.0 * strength * alpha) as u8);
        let line = |text: &str, size: f32, strength: f32| {
            let font = FontId::proportional(size * unit);
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, white(strength));
            job.wrap = egui::text::TextWrapping::truncate_at_width(0.45 * width);
            painter.layout_job(job)
        };
        let title = line(&self.song.title, 27.0, 1.0);
        let artist = line(&self.song.artist, 19.0, 0.72);
        let (gap, side) = (14.0 * unit, 96.0 * unit);
        let picture = self.cover.as_ref().map(|cover| {
            let size = cover.resolution_vec2();
            (cover, size * (side / size.max_elem().max(1.0)))
        });
        let text_width = title.size().x.max(artist.size().x);
        let picture_width = picture.as_ref().map_or(0.0, |(_, size)| size.x + gap);
        let total = vec2(picture_width + text_width + 2.0 * gap, side + 2.0 * gap);
        let card = Rect::from_min_size(pos2(34.0 * unit, height - 34.0 * unit - total.y), total);
        painter.rect_filled(card, 10.0 * unit, Color32::from_black_alpha((190.0 * alpha) as u8));
        if let Some((cover, size)) = picture {
            let at = Rect::from_min_size(pos2(card.left() + gap, card.center().y - 0.5 * size.y), size);
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(cover.id(), at, whole, white(1.0));
        }
        let left = card.left() + gap + picture_width;
        let top = card.center().y - 0.5 * (title.size().y + artist.size().y);
        let below = top + title.size().y;
        painter.galley(pos2(left, top), title, Color32::WHITE);
        painter.galley(pos2(left, below), artist, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str) -> Song {
        Song { title: title.into(), artist: "Testband".into(), cover: None }
    }

    #[test]
    fn a_title_shows_for_about_four_seconds() {
        let context = egui::Context::default();
        let mut title = None;
        Title::update(&mut title, &context, song("Eins"));
        let shown = title.as_mut().unwrap();
        let visible = (0..1000)
            .filter(|_| {
                shown.advance(0.01);
                shown.alpha() > 0.5
            })
            .count();
        assert!((380..450).contains(&visible), "{visible} Hundertstel");

        // Ein nachgereichtes Cover startet die Anzeige nicht neu, ein neuer Titel schon.
        Title::update(&mut title, &context, song("Eins"));
        assert_eq!(title.as_ref().unwrap().alpha(), 0.0);
        Title::update(&mut title, &context, song("Zwei"));
        title.as_mut().unwrap().advance(1.0);
        assert_eq!(title.as_ref().unwrap().alpha(), 1.0);
    }
}
