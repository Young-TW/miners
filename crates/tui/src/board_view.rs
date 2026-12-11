//! Responsive terminal-cell board geometry shared by rendering and mouse hit testing.

use miners_client_core::cell_index;
use miners_core::RoomSnapshot;
use ratatui::layout::Rect;

use crate::input::Cursor;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    Fit,
    Pan,
}

impl ViewMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Fit => Self::Pan,
            Self::Pan => Self::Fit,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Pan => "pan",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BoardGeometry {
    /// The actual visible board pixels in terminal cells, excluding the surrounding block.
    pub area: Rect,
    pub cell_width: u16,
    pub scroll_x: u16,
    pub scroll_y: u16,
    pub visible_columns: u16,
    pub visible_rows: u16,
}

impl BoardGeometry {
    /// Uses the same visible origin and cell width as the most recent render.
    pub fn index_at(self, column: u16, row: u16, snapshot: &RoomSnapshot) -> Option<u32> {
        if column < self.area.x
            || row < self.area.y
            || column >= self.area.right()
            || row >= self.area.bottom()
            || self.cell_width == 0
        {
            return None;
        }
        let x = self
            .scroll_x
            .checked_add((column - self.area.x) / self.cell_width)?;
        let y = self.scroll_y.checked_add(row - self.area.y)?;
        (x < snapshot.config.width && y < snapshot.config.height)
            .then(|| cell_index(snapshot, x, y))
            .flatten()
    }
}

#[derive(Debug, Default)]
pub struct BoardView {
    pub mode: ViewMode,
    offset_x: u16,
    offset_y: u16,
    pub geometry: BoardGeometry,
}

impl BoardView {
    pub fn toggle_mode(&mut self) {
        self.mode = self.mode.toggled();
        self.reset_scroll();
    }

    pub fn reset_scroll(&mut self) {
        self.offset_x = 0;
        self.offset_y = 0;
    }

    /// Prevents mouse input from using coordinates that belonged to a previous frame.
    pub fn invalidate_geometry(&mut self) {
        self.geometry = BoardGeometry::default();
    }

    /// Produces a clipped layout and advances scrolling just enough to keep the cursor visible.
    /// In fit mode cells shrink from three columns to one before horizontal panning is necessary.
    pub fn layout(&mut self, area: Rect, columns: u16, rows: u16, cursor: Cursor) -> BoardGeometry {
        if columns == 0 || rows == 0 || area.width == 0 || area.height == 0 {
            self.offset_x = 0;
            self.offset_y = 0;
            self.geometry = BoardGeometry {
                area: Rect {
                    width: 0,
                    height: 0,
                    ..area
                },
                cell_width: 1,
                ..BoardGeometry::default()
            };
            return self.geometry;
        }
        if self.mode == ViewMode::Pan && area.width < 3 {
            self.invalidate_geometry();
            return self.geometry;
        }

        let cell_width = match self.mode {
            ViewMode::Fit => (area.width / columns).clamp(1, 3),
            ViewMode::Pan => 3,
        };
        let visible_columns = (area.width / cell_width).min(columns).max(1);
        let visible_rows = area.height.min(rows).max(1);
        self.offset_x = scroll_to_cursor(cursor.x, self.offset_x, visible_columns, columns);
        self.offset_y = scroll_to_cursor(cursor.y, self.offset_y, visible_rows, rows);

        let board_width = columns.saturating_mul(cell_width);
        let visible_width = visible_columns.saturating_mul(cell_width);
        let x = if board_width <= area.width {
            area.x + (area.width - board_width) / 2
        } else {
            area.x
        };
        let y = if rows <= area.height {
            area.y + (area.height - rows) / 2
        } else {
            area.y
        };
        self.geometry = BoardGeometry {
            area: Rect::new(x, y, visible_width, visible_rows),
            cell_width,
            scroll_x: self.offset_x,
            scroll_y: self.offset_y,
            visible_columns,
            visible_rows,
        };
        self.geometry
    }

    pub fn page_amount(&self) -> u16 {
        self.geometry.visible_rows.max(1)
    }
}

fn scroll_to_cursor(cursor: u16, offset: u16, visible: u16, total: u16) -> u16 {
    if visible == 0 || total <= visible {
        return 0;
    }
    let max = total - visible;
    let mut offset = offset.min(max);
    if cursor < offset {
        offset = cursor;
    } else if cursor >= offset.saturating_add(visible) {
        offset = cursor.saturating_add(1).saturating_sub(visible);
    }
    offset.min(max)
}

#[cfg(test)]
mod tests {
    use miners_core::{GameConfig, RoomSnapshot};

    use super::*;

    fn snapshot(width: u16, height: u16) -> RoomSnapshot {
        RoomSnapshot {
            room: "ABC234".into(),
            revision: 0,
            phase: miners_core::GamePhase::Playing,
            config: GameConfig {
                width,
                height,
                ..GameConfig::default()
            },
            players: Vec::new(),
            teams: Vec::new(),
            cells: Vec::new(),
            remaining_safe: 0,
            winners: Vec::new(),
            race_teams: Vec::new(),
            ranking: Vec::new(),
        }
    }

    #[test]
    fn fit_centers_small_boards_and_respects_terminal_aspect() {
        let mut view = BoardView::default();
        let geometry = view.layout(Rect::new(4, 2, 40, 20), 5, 4, Cursor::default());
        assert_eq!(geometry.cell_width, 3);
        assert_eq!(geometry.area.width, 15);
        assert_eq!(geometry.area.height, 4);
        assert_eq!(geometry.area.x, 4 + (40 - 15) / 2);
        assert_eq!(geometry.area.y, 2 + (20 - 4) / 2);
        assert_eq!(geometry.scroll_x, 0);
    }

    #[test]
    fn fit_shrinks_then_pans_when_columns_still_do_not_fit() {
        let mut view = BoardView::default();
        let wide = view.layout(Rect::new(0, 0, 39, 10), 20, 5, Cursor::default());
        assert_eq!(wide.cell_width, 1);
        assert_eq!(wide.visible_columns, 20);
        let narrow = view.layout(Rect::new(0, 0, 10, 10), 100, 5, Cursor { x: 99, y: 0 });
        assert_eq!(narrow.cell_width, 1);
        assert_eq!(narrow.visible_columns, 10);
        assert_eq!(narrow.scroll_x, 90);
    }

    #[test]
    fn pan_keeps_cursor_visible_at_every_edge() {
        let mut view = BoardView {
            mode: ViewMode::Pan,
            ..BoardView::default()
        };
        let area = Rect::new(0, 0, 15, 3);
        let mut geometry = view.layout(area, 100, 100, Cursor { x: 0, y: 0 });
        assert_eq!((geometry.scroll_x, geometry.scroll_y), (0, 0));
        geometry = view.layout(area, 100, 100, Cursor { x: 99, y: 99 });
        assert_eq!((geometry.scroll_x, geometry.scroll_y), (95, 97));
        geometry = view.layout(area, 100, 100, Cursor { x: 96, y: 97 });
        assert_eq!((geometry.scroll_x, geometry.scroll_y), (95, 97));
        geometry = view.layout(area, 100, 100, Cursor { x: 0, y: 0 });
        assert_eq!((geometry.scroll_x, geometry.scroll_y), (0, 0));
    }

    #[test]
    fn mouse_hit_testing_uses_scroll_and_excludes_outer_edges() {
        let mut view = BoardView::default();
        let area = Rect::new(2, 3, 10, 2);
        let geometry = view.layout(area, 100, 100, Cursor { x: 15, y: 90 });
        let snapshot = snapshot(100, 100);
        let first = geometry.index_at(geometry.area.x, geometry.area.y, &snapshot);
        assert_eq!(
            first,
            Some(u32::from(geometry.scroll_y) * 100 + u32::from(geometry.scroll_x))
        );
        assert_eq!(
            geometry.index_at(geometry.area.right(), geometry.area.y, &snapshot),
            None
        );
        assert_eq!(
            geometry.index_at(geometry.area.x, geometry.area.bottom(), &snapshot),
            None
        );
    }

    #[test]
    fn zero_sized_terminal_regions_are_inert() {
        let mut view = BoardView::default();
        let geometry = view.layout(Rect::new(0, 0, 0, 0), 100, 100, Cursor::default());
        assert_eq!(geometry.area.width, 0);
        assert_eq!(geometry.cell_width, 1);
        assert_eq!(geometry.index_at(0, 0, &snapshot(100, 100)), None);
    }

    #[test]
    fn narrow_pan_regions_and_invalidated_frames_reject_mouse_hits() {
        let snapshot = snapshot(100, 100);
        let mut view = BoardView {
            mode: ViewMode::Pan,
            ..BoardView::default()
        };
        let valid = view.layout(Rect::new(4, 5, 12, 4), 100, 100, Cursor::default());
        assert!(valid.index_at(4, 5, &snapshot).is_some());

        let narrow = view.layout(Rect::new(4, 5, 2, 4), 100, 100, Cursor::default());
        assert!(narrow.area.is_empty());
        assert_eq!(narrow.index_at(4, 5, &snapshot), None);

        view.invalidate_geometry();
        assert_eq!(view.geometry.index_at(4, 5, &snapshot), None);
    }

    #[test]
    fn scrolling_arithmetic_handles_integer_extremes() {
        assert_eq!(scroll_to_cursor(u16::MAX, u16::MAX, 10, u16::MAX), 65_525);
        assert_eq!(scroll_to_cursor(0, 0, 0, 100), 0);
        assert_eq!(scroll_to_cursor(5, 50, 20, 10), 0);
    }
}
