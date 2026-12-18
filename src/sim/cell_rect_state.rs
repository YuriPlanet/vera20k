//! State that `cell_rect` owns.

/// YRpp `CellSpreadEnumerator` (`Helpers/Enumerators.h`): cell offsets from
/// the center outward, ring by ring, clamped to its `Max` of 0x100. Ring 1 is
/// `(0,0), (-1,-1), (0,-1), (1,-1), (-1,0), (1,0), (-1,1), (0,1), (1,1)`.
/// Enumerated as it is walked, as the native enumerator is: a walk builds no
/// list.
pub fn cell_spread_offsets(spread: usize) -> CellSpreadOffsets {
    cell_spread_from_ring(spread, 0)
}

/// Largest radius handled by the extended cell spread walk.
pub const MAX_CELL_SPREAD: u16 = 256;

/// Start at the first offset in an outer ring without visiting the interior.
pub fn cell_spread_from_ring(spread: usize, first: usize) -> CellSpreadOffsets {
    let first = first.min(usize::from(MAX_CELL_SPREAD) + 1);
    CellSpreadOffsets {
        spread: spread.min(usize::from(MAX_CELL_SPREAD)),
        curspread: first,
        current: if first == 0 {
            (0, 0)
        } else {
            (-1, -(first as i16))
        },
        has_two: true,
        had_two: true,
    }
}

/// The walk [`cell_spread_offsets`] returns: the enumerator's state.
#[derive(Debug, Clone)]
pub struct CellSpreadOffsets {
    spread: usize,
    curspread: usize,
    current: (i16, i16),
    has_two: bool,
    had_two: bool,
}

impl Iterator for CellSpreadOffsets {
    type Item = (i16, i16);

    fn next(&mut self) -> Option<(i16, i16)> {
        if self.curspread > self.spread {
            return None;
        }
        let cell = self.current;
        self.step();
        Some(cell)
    }
}

impl CellSpreadOffsets {
    /// The enumerator's `operator++`: the cell after `current`.
    pub fn step(&mut self) {
        let current = &mut self.current;
        if *current == (0, 0) || (current.0 == 1 && current.1 == self.curspread as i16) {
            self.curspread += 1;
            *current = (-1, -(self.curspread as i16));
            self.has_two = true;
            self.had_two = true;
            return;
        }
        if self.has_two {
            current.0 += 1;
            self.has_two = current.0 == 0;
            return;
        }
        if current.0 < 0 {
            current.0 = -current.0;
            self.has_two = self.had_two;
            return;
        }
        current.1 += 1;
        let change_sign = current.1 > 0;
        if change_sign {
            current.1 = -current.1;
        }
        current.0 = (self.curspread as i16 + current.1)
            .wrapping_mul(-2)
            .wrapping_sub(1);
        let diff = current.0 - current.1;
        self.has_two = diff >= 0;
        self.had_two = self.has_two;
        if diff == -1 {
            current.0 += 1;
        } else if diff < 0 {
            current.0 = current
                .1
                .wrapping_neg()
                .wrapping_div(2)
                .wrapping_sub(self.curspread as i16);
        }
        if change_sign {
            current.1 = -current.1;
        }
    }
}
