use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
    canvas, div, fill, outline, point, prelude::*, px, quad, size, App, Bounds, Context, Hsla,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, TextAlign, TextRun,
    Window,
};
use miners_client_core::{BoardLayout, BoardPoint, BoardViewport, ClientState};
use miners_core::{Action, CellState, CellView, PlayerId, RoomSnapshot, TeamId};

use crate::{
    app::MinersView,
    theme::{number_color, team_color, Palette},
};

const MIN_CELL_SIZE: f32 = 12.0;

struct BoardVisuals {
    pending: Vec<u32>,
    local_player: PlayerId,
    hovered: Option<u32>,
}

#[derive(Default)]
pub struct BoardViewState {
    pub(crate) area: Rc<Cell<Option<Bounds<Pixels>>>>,
    hovered: Rc<Cell<Option<u32>>>,
}

impl BoardViewState {
    pub fn render(
        &self,
        snapshot: &RoomSnapshot,
        state: &ClientState,
        palette: Palette,
        cx: &mut Context<MinersView>,
    ) -> impl IntoElement {
        let area = self.area.clone();
        let paint_snapshot = snapshot.clone();
        let pending: Vec<u32> = state.pending.values().map(|action| action.index).collect();
        let local_player = state.player;
        let hovered = self.hovered.get();
        let hover_cell = self.hovered.clone();
        let hover_leave = self.hovered.clone();
        let canvas_area = self.area.clone();
        let min_width = f32::from(snapshot.config.width) * MIN_CELL_SIZE;
        let min_height = f32::from(snapshot.config.height) * MIN_CELL_SIZE;

        div()
            .id("gpui-minefield")
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_x_scroll()
            .overflow_y_scroll()
            .bg(palette.inset)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.board_click(event.position, false, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.board_click(event.position, true, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let next = this
                    .client
                    .state()
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| index_at(canvas_area.get(), event.position, snapshot));
                if hover_cell.get() != next {
                    hover_cell.set(next);
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(move |_, hovered: &bool, _, cx| {
                if !hovered && hover_leave.take().is_some() {
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        area.set(Some(bounds));
                        let visuals = BoardVisuals {
                            pending,
                            local_player,
                            hovered,
                        };
                        (paint_snapshot, visuals)
                    },
                    move |bounds, (snapshot, visuals), window, cx| {
                        paint_board(bounds, &snapshot, &visuals, palette, window, cx);
                    },
                )
                .size_full()
                .min_w(px(min_width))
                .min_h(px(min_height)),
            )
    }
}

fn paint_board(
    area: Bounds<Pixels>,
    snapshot: &RoomSnapshot,
    visuals: &BoardVisuals,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let (board, layout) = fitted_board(area, snapshot);
    let cell_size = layout.cell_size;
    if cell_size <= 0.0 {
        return;
    }
    window.paint_quad(quad(
        board,
        px(10.0),
        palette.hidden,
        px(1.0),
        palette.border,
        Default::default(),
    ));

    let style = window.text_style();
    let font = style.font();
    for cell in &snapshot.cells {
        let Some(rect) = cell_bounds(board, layout, cell.index) else {
            continue;
        };
        let background = if cell.state == CellState::Revealed {
            palette.revealed
        } else {
            palette.hidden
        };
        window.paint_quad(quad(
            inset(rect, px(0.6)),
            px((cell_size * 0.08).clamp(0.0, 3.0)),
            background,
            px(if cell_size >= 12.0 { 0.5 } else { 0.0 }),
            palette.grid,
            Default::default(),
        ));

        if cell.index == visuals.hovered.unwrap_or(u32::MAX) {
            window.paint_quad(outline(
                inset(rect, px(1.0)),
                palette.accent,
                Default::default(),
            ));
        }
        if visuals.pending.contains(&cell.index) {
            window.paint_quad(quad(
                inset(rect, px(1.0)),
                px(0.0),
                gpui::transparent_black(),
                px(2.0),
                palette.warning,
                Default::default(),
            ));
        }
        if let Some(player) = cell.player {
            let team = player_team(snapshot, player);
            if let Some(team) = team {
                let strip = Bounds::new(
                    point(rect.left(), rect.bottom() - px(3.0)),
                    size(rect.size.width, px(3.0)),
                );
                window.paint_quad(fill(strip, team_color(team)));
            }
            if player == visuals.local_player {
                window.paint_quad(fill(
                    Bounds::new(
                        point(rect.left() + px(2.0), rect.top() + px(2.0)),
                        size(px(3.0), px(3.0)),
                    ),
                    palette.accent,
                ));
            }
        }

        let (text, color) = cell_text(cell, snapshot, palette);
        if text.is_empty() {
            continue;
        }
        let font_size = px((cell_size * 0.56).clamp(7.0, 30.0));
        let text: SharedString = text.into();
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let _ = line.paint(
            rect.origin,
            rect.size.height,
            TextAlign::Center,
            Some(rect.size.width),
            window,
            cx,
        );
    }
}

fn cell_text(cell: &CellView, snapshot: &RoomSnapshot, palette: Palette) -> (String, Hsla) {
    match cell.state {
        CellState::Hidden => (String::new(), palette.text),
        CellState::Flagged => {
            let color = cell
                .player
                .and_then(|player| player_team(snapshot, player))
                .map(team_color)
                .unwrap_or(palette.danger);
            ("⚑".into(), color)
        }
        CellState::Revealed if cell.mine => ("✹".into(), palette.danger),
        CellState::Revealed if cell.adjacent > 0 => (
            cell.adjacent.to_string(),
            number_color(cell.adjacent, palette),
        ),
        CellState::Revealed => (String::new(), palette.text),
    }
}

fn fitted_board(area: Bounds<Pixels>, snapshot: &RoomSnapshot) -> (Bounds<Pixels>, BoardLayout) {
    let viewport = BoardViewport::new(area.size.width.into(), area.size.height.into());
    let columns = usize::from(snapshot.config.width);
    let rows = usize::from(snapshot.config.height);
    let fitted = BoardLayout::fitted(viewport, columns, rows);
    // The containing scroll viewport enforces the same minimum canvas dimensions. Keeping this
    // lower bound here as well makes direct geometry tests and pointer conversion agree.
    let layout = BoardLayout::new(columns, rows, fitted.cell_size.max(MIN_CELL_SIZE));
    let width = px(layout.width());
    let height = px(layout.height());
    let origin = point(
        area.left() + (area.size.width - width).max(px(0.0)) / 2.0,
        area.top() + (area.size.height - height).max(px(0.0)) / 2.0,
    );
    (Bounds::new(origin, size(width, height)), layout)
}

pub fn index_at(
    area: Option<Bounds<Pixels>>,
    position: Point<Pixels>,
    snapshot: &RoomSnapshot,
) -> Option<u32> {
    let (board, layout) = fitted_board(area?, snapshot);
    if position.x < board.left()
        || position.y < board.top()
        || position.x >= board.right()
        || position.y >= board.bottom()
    {
        return None;
    }
    layout.index_at(BoardPoint::new(
        (position.x - board.left()).into(),
        (position.y - board.top()).into(),
    ))
}

fn cell_bounds(board: Bounds<Pixels>, layout: BoardLayout, index: u32) -> Option<Bounds<Pixels>> {
    let origin = layout.cell_origin(index)?;
    Some(Bounds::new(
        point(board.left() + px(origin.x), board.top() + px(origin.y)),
        size(px(layout.cell_size), px(layout.cell_size)),
    ))
}

fn inset(bounds: Bounds<Pixels>, amount: Pixels) -> Bounds<Pixels> {
    Bounds::new(
        point(bounds.left() + amount, bounds.top() + amount),
        size(
            (bounds.size.width - amount * 2.0).max(px(0.0)),
            (bounds.size.height - amount * 2.0).max(px(0.0)),
        ),
    )
}

fn player_team(snapshot: &RoomSnapshot, player: PlayerId) -> Option<TeamId> {
    snapshot
        .players
        .iter()
        .find(|candidate| candidate.id == player)
        .map(|candidate| candidate.team)
}

pub fn timestamped_action(index: u32, flag: bool) -> (u32, Action, Instant) {
    (
        index,
        if flag {
            Action::Flag { index }
        } else {
            Action::Reveal { index }
        },
        Instant::now(),
    )
}

#[cfg(test)]
mod tests {
    use miners_core::{GameConfig, Match};

    use super::*;

    #[test]
    fn pointer_conversion_uses_the_same_fitted_geometry() {
        let game = Match::new(GameConfig {
            width: 2,
            height: 2,
            mines: 1,
            ..GameConfig::default()
        })
        .unwrap();
        let snapshot = game.snapshot("ABC234");
        let area = Bounds::new(point(px(10.0), px(20.0)), size(px(80.0), px(60.0)));
        assert_eq!(
            index_at(Some(area), point(px(25.0), px(25.0)), &snapshot),
            Some(0)
        );
        assert_eq!(
            index_at(Some(area), point(px(65.0), px(75.0)), &snapshot),
            Some(3)
        );
        assert_eq!(
            index_at(Some(area), point(px(10.0), px(80.0)), &snapshot),
            None
        );
    }

    #[test]
    fn action_adapter_preserves_matching_reveal_and_flag_requests() {
        let (_, reveal, _) = timestamped_action(7, false);
        let (_, flag, _) = timestamped_action(7, true);
        assert_eq!(reveal, Action::Reveal { index: 7 });
        assert_eq!(flag, Action::Flag { index: 7 });
    }
}
