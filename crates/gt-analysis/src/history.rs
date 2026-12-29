use gt_core::{HOP, MAX_BUFFER_SECONDS};

/// Die letzten höchstens 0,4 s Ton, links und rechts. Der einzige lange Tonpuffer der Analyse.
pub struct History {
    /// Jedes Sample liegt doppelt im Abstand `capacity`, damit jeder Ausschnitt zusammenhängt.
    data: [Vec<f32>; 2],
    capacity: usize,
    /// So viele der neuesten Samples bleiben erhalten, ältere werden sofort genullt.
    kept: usize,
    write: usize,
    end_pos: u64,
}

impl History {
    pub fn new(rate: u32) -> Self {
        let capacity = (MAX_BUFFER_SECONDS * f64::from(rate)).floor() as usize;
        Self {
            data: [vec![0.0; 2 * capacity], vec![0.0; 2 * capacity]],
            capacity,
            kept: capacity,
            write: 0,
            end_pos: 0,
        }
    }

    /// Länge in Samples je Kanal.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub(crate) fn push(&mut self, sample: [f32; 2]) {
        for (data, x) in self.data.iter_mut().zip(sample) {
            data[self.write] = x;
            data[self.write + self.capacity] = x;
            if self.kept < self.capacity {
                let expired = (self.write + self.capacity - self.kept) % self.capacity;
                data[expired] = 0.0;
                data[expired + self.capacity] = 0.0;
            }
        }
        self.write = (self.write + 1) % self.capacity;
        self.end_pos += 1;
    }

    /// Die neuesten `len` Samples, ältestes zuerst: `[links, rechts]`.
    pub fn latest(&self, len: usize) -> [&[f32]; 2] {
        assert!(len <= self.capacity);
        let end = self.write + self.capacity;
        [&self.data[0][end - len..end], &self.data[1][end - len..end]]
    }

    /// Hält nur noch so viel Ton. Platz für andere Puffer, damit alle zusammen in der Datengrenze bleiben.
    pub(crate) fn keep(&mut self, len: usize) {
        self.kept = len.clamp(1, self.capacity);
        self.clear();
    }

    /// Überschreibt allen Ton mit Nullen. Die Position läuft weiter.
    pub fn clear(&mut self) {
        self.data.iter_mut().for_each(|data| data.fill(0.0));
    }

    /// Position nach dem neuesten Sample.
    pub fn end_pos(&self) -> u64 {
        self.end_pos
    }
}

/// Ein Analyseschritt: Es sind genau [`HOP`] neue Samples angekommen.
#[derive(Clone, Copy)]
pub struct Hop<'a> {
    pub history: &'a History,
}

impl<'a> Hop<'a> {
    /// Nur die neuen Samples dieses Schritts: `[links, rechts]`.
    pub fn new_samples(&self) -> [&'a [f32]; 2] {
        self.history.latest(HOP)
    }

    /// Position nach dem letzten neuen Sample.
    pub fn end_pos(&self) -> u64 {
        self.history.end_pos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_is_contiguous_across_the_wrap() {
        let mut history = History::new(100);
        assert_eq!(history.capacity(), 40);
        for i in 0..95 {
            history.push([i as f32, -(i as f32)]);
        }
        let expected: Vec<f32> = (55..95).map(|i| i as f32).collect();
        assert_eq!(history.latest(40)[0], expected);
        assert_eq!(history.latest(2)[1], [-93.0, -94.0]);
        assert_eq!(history.end_pos(), 95);
    }

    #[test]
    fn buffer_respects_the_data_limit() {
        for rate in [44_100, 48_000] {
            let seconds = History::new(rate).capacity() as f64 / f64::from(rate);
            assert!(seconds <= MAX_BUFFER_SECONDS);
        }
    }

    #[test]
    fn a_shorter_history_forgets_older_sound_at_once() {
        let mut history = History::new(100);
        (0..60).for_each(|_| history.push([1.0, 1.0]));
        history.keep(25);
        for i in 0..200 {
            history.push([1.0, 1.0]);
            let kept = history.latest(40)[0].iter().filter(|x| **x != 0.0).count();
            assert_eq!(kept, (i + 1).min(25));
            assert!(history.latest(kept)[1].iter().all(|x| *x == 1.0));
        }
    }

    #[test]
    fn clear_leaves_no_audio_behind() {
        let mut history = History::new(48_000);
        (0..50_000).for_each(|_| history.push([0.5, 0.5]));
        history.clear();
        assert!(history.data.iter().flatten().all(|x| *x == 0.0));
    }
}
