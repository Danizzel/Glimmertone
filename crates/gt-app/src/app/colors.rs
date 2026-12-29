//! Farben eines Modus im Fenster. Neue Farben blenden weich ein, etwa bei Songwechsel.

use crate::palette::{COVER, FIXED, PALETTES, Palette, Stop, Table};

const SECONDS: f32 = 1.2;

pub struct Colors {
    from: Table,
    to: Table,
    shown: Table,
    progress: f32,
}

impl Colors {
    pub fn new(table: Table) -> Self {
        Self { from: table.clone(), to: table.clone(), shown: table, progress: 1.0 }
    }

    pub fn shown(&self) -> &Table {
        &self.shown
    }

    pub fn set(&mut self, table: Table, soft: bool) {
        if !soft {
            *self = Self::new(table);
        } else if table != self.to {
            *self = Self { from: self.shown.clone(), to: table, shown: self.shown.clone(), progress: 0.0 };
        }
    }

    pub fn advance(&mut self, dt: f32) {
        if self.progress < 1.0 {
            self.progress = (self.progress + dt / SECONDS).min(1.0);
            // Am Ende genau das Ziel, ohne Rundungsfehler.
            self.shown =
                if self.progress < 1.0 { self.from.mix(&self.to, self.progress) } else { self.to.clone() };
        }
    }
}

/// Farben zu einer Kennung. Fehlt die eigene Palette, gilt der Standard des Modus, ohne buntes Cover die erste Palette.
pub fn table(id: &str, default: &str, own: &[Palette], cover: Option<&[Stop]>) -> Table {
    let known = [FIXED, COVER].contains(&id) || PALETTES.iter().chain(own).any(|palette| palette.id == id);
    let id = if known { id } else { default };
    if id == COVER {
        return Table::new(cover.unwrap_or(&PALETTES[0].stops)).for_cover();
    }
    Table::of(id, own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_change_softly_and_arrive() {
        let [glut, eis] = ["glut", "eis"].map(|id| table(id, "glut", &[], None));
        let mut colors = Colors::new(glut.clone());
        colors.set(eis.clone(), true);
        assert!(*colors.shown() == glut);
        let mut biggest: f32 = 0.0;
        for _ in 0..200 {
            let before = colors.shown().colors()[200];
            colors.advance(0.01);
            let after = colors.shown().colors()[200];
            biggest = before.iter().zip(after).map(|(a, b)| (a - b).abs()).fold(biggest, f32::max);
        }
        assert!(*colors.shown() == eis);
        assert!(biggest < 0.03, "Sprung um {biggest}");
        colors.set(glut.clone(), false);
        assert!(*colors.shown() == glut);
    }

    #[test]
    fn missing_covers_and_palettes_fall_back() {
        let glut = table("glut", "glut", &[], None);
        assert!(table(COVER, COVER, &[], None) == glut.clone().for_cover());
        assert!(table("eigene:gelöscht", "glut", &[], None) == glut);
        assert!(table("eigene:gelöscht", FIXED, &[], None) == Table::fixed());
        let stops = [Stop { at: 0.0, rgb: 0, light: 1.0 }, Stop { at: 1.0, rgb: 0x00ff00, light: 2.0 }];
        assert!(table(COVER, COVER, &[], Some(&stops)) == Table::new(&stops).for_cover());
        // Cover-Farben gelten nur, wo sie gewählt sind.
        assert!(table("glut", COVER, &[], Some(&stops)) == glut);
    }
}
