use bevyban_core::Pos;

/// Per-cell visited markers that can be cleared in O(1).
///
/// A cell counts as marked when its stamp equals the current generation, so
/// starting a new pass only bumps the generation instead of clearing the
/// array. When the counter wraps, the array is cleared once so stale stamps
/// from 2^32 passes ago can't be mistaken for current ones.
/// see: http://sokobano.de/wiki/index.php?title=Solver#Calculation_of_player_reachable_positions
pub(crate) struct Stamps {
    marks: Vec<u32>,
    current: u32,
}

impl Stamps {
    pub(crate) fn new(size: usize) -> Self {
        Self {
            marks: vec![0; size],
            current: 0,
        }
    }

    /// Starts a new pass: every cell becomes unmarked.
    #[inline]
    pub(crate) fn next(&mut self) {
        self.current = self.current.wrapping_add(1);

        // Generation 0 is what fresh/cleared cells hold, so it is never used.
        if self.current == 0 {
            self.marks.fill(0);
            self.current = 1;
        }
    }

    #[inline]
    pub(crate) fn mark(&mut self, cell: Pos) {
        self.marks[cell.0] = self.current;
    }

    #[inline]
    pub(crate) fn is_marked(&self, cell: Pos) -> bool {
        self.marks[cell.0] == self.current
    }
}

#[cfg(test)]
mod tests {
    use super::Stamps;
    use bevyban_core::Pos;

    #[test]
    fn next_unmarks_everything() {
        let mut stamps = Stamps::new(4);
        stamps.next();
        stamps.mark(Pos(1));
        assert!(stamps.is_marked(Pos(1)));
        assert!(!stamps.is_marked(Pos(0)));

        stamps.next();
        assert!(!stamps.is_marked(Pos(1)));
    }

    #[test]
    fn wrap_does_not_resurrect_old_marks() {
        let mut stamps = Stamps::new(2);
        // Generation 1 marks cell 0.
        stamps.next();
        stamps.mark(Pos(0));

        // Jump to the last generation before the wrap.
        stamps.current = u32::MAX;
        stamps.mark(Pos(1));
        assert!(stamps.is_marked(Pos(1)));

        // Wrapping skips 0 and lands on 1 again; without the clear,
        // cell 0 would look marked.
        stamps.next();
        assert_eq!(stamps.current, 1);
        assert!(!stamps.is_marked(Pos(0)));
        assert!(!stamps.is_marked(Pos(1)));
    }
}
