//! Small, terminal-independent input and selection state transitions.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
}

impl Cursor {
    pub fn centered(width: u16, height: u16) -> Self {
        Self {
            x: width / 2,
            y: height / 2,
        }
    }

    pub fn clamp(&mut self, width: u16, height: u16) {
        self.x = self.x.min(width.saturating_sub(1));
        self.y = self.y.min(height.saturating_sub(1));
    }

    pub fn moved(self, direction: Direction, width: u16, height: u16) -> Self {
        if width == 0 || height == 0 {
            return Self::default();
        }
        let mut next = self;
        next.clamp(width, height);
        match direction {
            Direction::Up => next.y = next.y.saturating_sub(1),
            Direction::Down => next.y = (next.y + 1).min(height - 1),
            Direction::Left => next.x = next.x.saturating_sub(1),
            Direction::Right => next.x = (next.x + 1).min(width - 1),
        }
        next
    }

    pub fn page(self, down: bool, amount: u16, width: u16, height: u16) -> Self {
        if width == 0 || height == 0 {
            return Self::default();
        }
        Self {
            x: self.x.min(width - 1),
            y: if down {
                self.y.saturating_add(amount.max(1)).min(height - 1)
            } else {
                self.y.saturating_sub(amount.max(1))
            },
        }
    }
}

pub fn move_selection(selected: usize, delta: i32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let current = selected.min(len - 1) as i128;
    let length = len as i128;
    (current + i128::from(delta)).rem_euclid(length) as usize
}

pub fn cycle_index(current: Option<usize>, delta: i32, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let current = current.unwrap_or(if delta < 0 { 0 } else { len - 1 });
    Some(move_selection(current, delta, len))
}

/// Moves a UTF-8 cursor to the previous character boundary.
pub fn previous_boundary(text: &str, cursor: usize) -> usize {
    text.char_indices()
        .nth(cursor.saturating_sub(1))
        .map(|(byte, _)| byte)
        .unwrap_or(0)
}

/// Returns the byte offset for a character cursor clamped to the end of the string.
pub fn byte_offset(text: &str, cursor: usize) -> usize {
    text.char_indices()
        .nth(cursor)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_movement_never_leaves_bounds() {
        let cursor = Cursor::default();
        assert_eq!(cursor.moved(Direction::Left, 10, 8), cursor);
        assert_eq!(cursor.moved(Direction::Up, 10, 8), cursor);
        assert_eq!(
            Cursor { x: 9, y: 7 }.moved(Direction::Right, 10, 8),
            Cursor { x: 9, y: 7 }
        );
        assert_eq!(
            Cursor { x: 9, y: 7 }.moved(Direction::Down, 10, 8),
            Cursor { x: 9, y: 7 }
        );
        assert_eq!(
            Cursor { x: 99, y: 99 }.moved(Direction::Left, 10, 8),
            Cursor { x: 8, y: 7 }
        );
    }

    #[test]
    fn selection_wraps_without_signed_overflow() {
        assert_eq!(move_selection(0, -1, 4), 3);
        assert_eq!(move_selection(3, 1, 4), 0);
        assert_eq!(move_selection(99, 1, 4), 0);
        assert_eq!(move_selection(usize::MAX, i32::MIN, 2), 1);
        assert_eq!(move_selection(2, 1, 0), 0);
    }

    #[test]
    fn optional_team_cycle_handles_unknown_assignments() {
        assert_eq!(cycle_index(None, 1, 3), Some(0));
        assert_eq!(cycle_index(None, -1, 3), Some(2));
        assert_eq!(cycle_index(Some(2), 1, 3), Some(0));
        assert_eq!(cycle_index(Some(0), -1, 3), Some(2));
        assert_eq!(cycle_index(None, 1, 0), None);
    }

    #[test]
    fn utf8_boundaries_are_character_based() {
        let text = "A玩家🙂";
        assert_eq!(byte_offset(text, 0), 0);
        assert_eq!(byte_offset(text, 1), 1);
        assert_eq!(byte_offset(text, 2), 4);
        assert_eq!(byte_offset(text, 99), text.len());
        assert_eq!(previous_boundary(text, 3), 4);
    }
}
