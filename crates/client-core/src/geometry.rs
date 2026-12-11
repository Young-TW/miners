//! Board geometry expressed without frontend-specific rectangles or pointer types.

/// Available logical drawing area. Frontends can convert physical pixels or terminal cells into
/// this representation before fitting a board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardViewport {
    pub width: f32,
    pub height: f32,
}

impl BoardViewport {
    pub const ZERO: Self = Self::new(0.0, 0.0);

    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// A point relative to a board's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardPoint {
    pub x: f32,
    pub y: f32,
}

impl BoardPoint {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Square-cell layout shared by canvas, retained-mode GUI and terminal renderers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardLayout {
    pub columns: usize,
    pub rows: usize,
    pub cell_size: f32,
}

impl BoardLayout {
    pub const fn new(columns: usize, rows: usize, cell_size: f32) -> Self {
        Self {
            columns,
            rows,
            cell_size,
        }
    }

    /// Fits the whole board into `available`, preserving square cells and the board aspect ratio.
    ///
    /// One logical unit is only a fallback for an empty, non-finite or degenerately small
    /// viewport. Frontends remain responsible for scrolling if their platform requires it.
    pub fn fitted(available: BoardViewport, columns: usize, rows: usize) -> Self {
        let cell_size = if columns == 0
            || rows == 0
            || available.width <= 0.0
            || available.height <= 0.0
            || !available.width.is_finite()
            || !available.height.is_finite()
        {
            1.0
        } else {
            (available.width / columns as f32)
                .min(available.height / rows as f32)
                .max(1.0)
        };
        Self::new(columns, rows, cell_size)
    }

    pub fn width(self) -> f32 {
        self.columns as f32 * self.cell_size
    }

    pub fn height(self) -> f32 {
        self.rows as f32 * self.cell_size
    }

    pub fn size(self) -> BoardViewport {
        BoardViewport::new(self.width(), self.height())
    }

    /// Returns the top-left position of a cell relative to the board origin.
    pub fn cell_origin(self, index: u32) -> Option<BoardPoint> {
        let index = index as usize;
        if index >= self.columns.checked_mul(self.rows)? {
            return None;
        }
        Some(BoardPoint::new(
            (index % self.columns) as f32 * self.cell_size,
            (index / self.columns) as f32 * self.cell_size,
        ))
    }

    /// Converts a board-relative point into a cell index.
    ///
    /// The right and bottom outer borders are excluded, matching ordinary half-open grid
    /// coordinates and avoiding a spurious extra row or column.
    pub fn index_at(self, point: BoardPoint) -> Option<u32> {
        if self.cell_size <= 0.0
            || !self.cell_size.is_finite()
            || !point.x.is_finite()
            || !point.y.is_finite()
            || point.x < 0.0
            || point.y < 0.0
            || point.x >= self.width()
            || point.y >= self.height()
        {
            return None;
        }
        let x = (point.x / self.cell_size).floor() as usize;
        let y = (point.y / self.cell_size).floor() as usize;
        if x >= self.columns || y >= self.rows {
            return None;
        }
        u32::try_from(y * self.columns + x).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_board_uses_the_limiting_axis_and_preserves_square_cells() {
        let wide = BoardLayout::fitted(BoardViewport::new(600.0, 300.0), 20, 10);
        assert_eq!(wide.cell_size, 30.0);
        assert_eq!(wide.size(), BoardViewport::new(600.0, 300.0));

        let tall = BoardLayout::fitted(BoardViewport::new(300.0, 600.0), 20, 10);
        assert_eq!(tall.cell_size, 15.0);
        assert_eq!(tall.size(), BoardViewport::new(300.0, 150.0));

        assert!(
            BoardLayout::fitted(BoardViewport::new(1_200.0, 800.0), 20, 10).cell_size
                > wide.cell_size
        );
    }

    #[test]
    fn fitted_board_handles_empty_or_degenerate_viewports() {
        assert_eq!(
            BoardLayout::fitted(BoardViewport::ZERO, 0, 10).cell_size,
            1.0
        );
        assert_eq!(
            BoardLayout::fitted(BoardViewport::ZERO, 20, 10).cell_size,
            1.0
        );
        assert_eq!(
            BoardLayout::fitted(BoardViewport::new(f32::INFINITY, 300.0), 20, 10).cell_size,
            1.0
        );
    }

    #[test]
    fn cell_origins_cover_valid_indices_without_an_extra_row_or_column() {
        let layout = BoardLayout::new(2, 2, 30.0);
        assert_eq!(layout.cell_origin(0), Some(BoardPoint::new(0.0, 0.0)));
        assert_eq!(layout.cell_origin(3), Some(BoardPoint::new(30.0, 30.0)));
        assert_eq!(layout.cell_origin(4), None);
        assert_eq!(BoardLayout::new(0, 2, 30.0).cell_origin(0), None);
    }

    #[test]
    fn pointer_conversion_excludes_outer_edges_and_invalid_coordinates() {
        let layout = BoardLayout::new(2, 2, 30.0);
        assert_eq!(layout.index_at(BoardPoint::new(1.0, 1.0)), Some(0));
        assert_eq!(layout.index_at(BoardPoint::new(31.0, 31.0)), Some(3));
        assert_eq!(layout.index_at(BoardPoint::new(60.0, 60.0)), None);
        assert_eq!(layout.index_at(BoardPoint::new(-1.0, 0.0)), None);
        assert_eq!(layout.index_at(BoardPoint::new(f32::NAN, 0.0)), None);
        assert_eq!(
            BoardLayout::new(2, 2, 0.0).index_at(BoardPoint::new(0.0, 0.0)),
            None
        );
    }
}
