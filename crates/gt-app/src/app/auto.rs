//! Automatischer Wechsel zwischen den Modi.

use crate::Visual;

#[derive(Default)]
pub struct Auto {
    waited: f32,
}

impl Auto {
    /// Jede Bedienung beginnt die Wartezeit von vorn.
    pub fn touched(&mut self) {
        self.waited = 0.0;
    }

    /// Liefert `true`, wenn jetzt gewechselt werden soll.
    pub fn step(&mut self, dt: f32, seconds: f32, visual: &Visual) -> bool {
        // In der Stille gibt es nichts zu zeigen.
        if visual.presence < 0.2 {
            return false;
        }
        self.waited += dt;
        let due = self.waited >= seconds;
        if due {
            self.waited = 0.0;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zeitpunkte aller Wechsel in zwei Minuten, einer ist alle 30 Sekunden fällig.
    fn changes(touched_at: Option<f32>) -> Vec<f32> {
        let mut visual = Visual::default();
        visual.presence = 1.0;
        let (mut auto, dt) = (Auto::default(), 0.01);
        let mut changes = Vec::new();
        for i in 1..12_000 {
            let now = i as f32 * dt;
            if touched_at.is_some_and(|at| (now - at).abs() < 0.5 * dt) {
                auto.touched();
            }
            if auto.step(dt, 30.0, &visual) {
                changes.push(now);
            }
        }
        changes
    }

    #[test]
    fn it_changes_after_the_chosen_time() {
        let changes = changes(None);
        assert_eq!(changes.len(), 3);
        assert!((changes[0] - 30.0).abs() < 0.05, "{changes:?}");
    }

    #[test]
    fn any_input_starts_the_wait_again() {
        let changes = changes(Some(25.0));
        assert!((changes[0] - 55.0).abs() < 0.05, "{changes:?}");
    }

    #[test]
    fn silence_does_not_count() {
        let visual = Visual::default();
        let mut auto = Auto::default();
        assert!((0..10_000).all(|_| !auto.step(0.01, 15.0, &visual)));
    }
}
