use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, Ui, Vec2,
};
use miners_core::{Action, CellState, CellView, PlayerId, RaceStatus, RoomSnapshot, TeamId};

use crate::state::ClientState;

const HIDDEN: Color32 = Color32::from_rgb(39, 51, 66);
const REVEALED: Color32 = Color32::from_rgb(15, 24, 34);
const GRID: Color32 = Color32::from_rgb(10, 15, 22);
const TEXT: Color32 = Color32::from_rgb(222, 230, 237);

/// Paints the board as one canvas and returns at most one requested action.
///
/// This intentionally avoids allocating one egui widget per hidden cell. Even a 100x100 board
/// only needs the background, grid lines and the visible decorations on ordinary frames.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    snapshot: &RoomSnapshot,
    state: &ClientState,
    cell_size: f32,
    flag_mode: bool,
) -> Option<(u32, Action)> {
    let width = usize::from(snapshot.config.width);
    let height = usize::from(snapshot.config.height);
    let size = Vec2::new(width as f32 * cell_size, height as f32 * cell_size);
    let local_team = snapshot
        .players
        .iter()
        .find(|player| player.id == state.player)
        .map(|player| player.team);
    let team_finished = snapshot
        .race_teams
        .iter()
        .any(|team| Some(team.id) == local_team && team.status != RaceStatus::Racing);
    let mut requested = None;
    ScrollArea::both()
        .id_salt("minefield-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 2.0, HIDDEN);

            for cell in &snapshot.cells {
                let cell_rect = cell_rect(rect, snapshot, cell.index, cell_size);
                paint_cell(&painter, cell_rect, cell, snapshot, state, cell_size);
            }
            paint_grid(&painter, rect, width, height, cell_size);

            let hovered = response
                .hover_pos()
                .and_then(|position| position_to_index(rect, position, cell_size, width, height));
            if let Some(index) = hovered {
                let cell_rect = cell_rect(rect, snapshot, index, cell_size);
                painter.rect_stroke(
                    cell_rect,
                    0.0,
                    Stroke::new(1.5_f32, Color32::WHITE),
                    egui::StrokeKind::Inside,
                );
                let cell = &snapshot.cells[index as usize];
                let text = match cell.state {
                    CellState::Hidden => "Left-click: reveal   Right-click: flag",
                    CellState::Flagged => "Right-click to remove this flag",
                    CellState::Revealed if cell.mine => "A mine was detonated here (-5)",
                    CellState::Revealed => "Click to chord when adjacent flags match the number",
                };
                response.clone().on_hover_text(text);
            }

            for pending in state.pending.values() {
                if pending.index < snapshot.cells.len() as u32 {
                    let rect = cell_rect(rect, snapshot, pending.index, cell_size);
                    painter.rect_stroke(
                        rect,
                        0.0,
                        Stroke::new(2.0_f32, Color32::YELLOW),
                        egui::StrokeKind::Inside,
                    );
                }
            }

            let secondary = response.secondary_clicked();
            if (response.clicked() || secondary)
                && snapshot.phase == miners_core::GamePhase::Playing
                && !team_finished
            {
                if let Some(position) = response.interact_pointer_pos() {
                    if let Some(index) = position_to_index(rect, position, cell_size, width, height)
                    {
                        let flag = secondary || flag_mode;
                        requested = Some((
                            index,
                            if flag {
                                Action::Flag { index }
                            } else {
                                Action::Reveal { index }
                            },
                        ));
                    }
                }
            }
        });
    requested
}

fn paint_cell(
    painter: &egui::Painter,
    rect: Rect,
    cell: &CellView,
    snapshot: &RoomSnapshot,
    state: &ClientState,
    cell_size: f32,
) {
    if cell.state != CellState::Hidden {
        let fill = if cell.state == CellState::Revealed {
            REVEALED
        } else {
            HIDDEN
        };
        painter.rect_filled(rect, 0.0, fill);
    }
    if let Some(player) = cell.player {
        if let Some(team) = player_team(snapshot, player) {
            let strip = Rect::from_min_size(
                Pos2::new(rect.left(), rect.bottom() - 3.0),
                Vec2::new(rect.width(), 3.0),
            );
            painter.rect_filled(strip, 0.0, team_color(team));
        }
    }
    if state.player == cell.player.unwrap_or(0) && cell.player.is_some() {
        painter.circle_filled(rect.left_top() + Vec2::splat(3.0), 1.5, Color32::WHITE);
    }

    match cell.state {
        CellState::Hidden => {}
        CellState::Flagged => paint_flag(painter, rect, cell, snapshot),
        CellState::Revealed if cell.mine => paint_mine(painter, rect, cell_size),
        CellState::Revealed => {
            if cell.adjacent > 0 {
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    cell.adjacent.to_string(),
                    FontId::proportional(cell_size * 0.58),
                    number_color(cell.adjacent),
                );
            }
        }
    }
}

fn paint_flag(painter: &egui::Painter, rect: Rect, cell: &CellView, snapshot: &RoomSnapshot) {
    let color = cell
        .player
        .and_then(|player| player_team(snapshot, player))
        .map(team_color)
        .unwrap_or(Color32::LIGHT_RED);
    let pole_x = rect.center().x - rect.width() * 0.05;
    let top = rect.top() + rect.height() * 0.2;
    let bottom = rect.bottom() - rect.height() * 0.2;
    painter.line_segment(
        [Pos2::new(pole_x, top), Pos2::new(pole_x, bottom)],
        Stroke::new(1.5_f32, TEXT),
    );
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(pole_x, top),
            Pos2::new(
                rect.right() - rect.width() * 0.17,
                top + rect.height() * 0.16,
            ),
            Pos2::new(pole_x, top + rect.height() * 0.32),
        ],
        color,
        Stroke::NONE,
    ));
}

fn paint_mine(painter: &egui::Painter, rect: Rect, cell_size: f32) {
    let center = rect.center();
    let radius = cell_size * 0.25;
    for direction in 0..8 {
        let angle = direction as f32 * std::f32::consts::TAU / 8.0;
        let unit = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment(
            [center + unit * radius * 0.8, center + unit * radius * 1.55],
            Stroke::new(1.5_f32, Color32::from_rgb(255, 128, 90)),
        );
    }
    painter.circle_filled(center, radius, Color32::from_rgb(7, 10, 15));
    painter.circle_filled(
        center - Vec2::splat(radius * 0.25),
        radius * 0.25,
        Color32::LIGHT_RED,
    );
}

fn paint_grid(painter: &egui::Painter, rect: Rect, width: usize, height: usize, cell_size: f32) {
    for x in 0..=width {
        let px = rect.left() + x as f32 * cell_size;
        painter.line_segment(
            [Pos2::new(px, rect.top()), Pos2::new(px, rect.bottom())],
            Stroke::new(0.6_f32, GRID),
        );
    }
    for y in 0..=height {
        let py = rect.top() + y as f32 * cell_size;
        painter.line_segment(
            [Pos2::new(rect.left(), py), Pos2::new(rect.right(), py)],
            Stroke::new(0.6_f32, GRID),
        );
    }
}

fn cell_rect(board: Rect, snapshot: &RoomSnapshot, index: u32, size: f32) -> Rect {
    let width = u32::from(snapshot.config.width);
    let x = index % width;
    let y = index / width;
    Rect::from_min_size(
        board.min + Vec2::new(x as f32 * size, y as f32 * size),
        Vec2::splat(size),
    )
}

fn position_to_index(
    rect: Rect,
    position: Pos2,
    size: f32,
    width: usize,
    height: usize,
) -> Option<u32> {
    // egui rectangles include their maximum edge, but board cells do not include the outer
    // right/bottom border. Reject it explicitly and guard against invalid zoom values.
    if size <= 0.0
        || !size.is_finite()
        || !rect.contains(position)
        || position.x >= rect.right()
        || position.y >= rect.bottom()
    {
        return None;
    }
    let x = ((position.x - rect.left()) / size).floor().max(0.0) as usize;
    let y = ((position.y - rect.top()) / size).floor().max(0.0) as usize;
    if x >= width || y >= height {
        return None;
    }
    Some((y * width + x) as u32)
}

pub fn team_color(team: TeamId) -> Color32 {
    const PALETTE: [Color32; 10] = [
        Color32::from_rgb(239, 83, 80),
        Color32::from_rgb(66, 165, 245),
        Color32::from_rgb(102, 187, 106),
        Color32::from_rgb(255, 202, 40),
        Color32::from_rgb(171, 71, 188),
        Color32::from_rgb(38, 198, 218),
        Color32::from_rgb(255, 138, 101),
        Color32::from_rgb(212, 225, 87),
        Color32::from_rgb(141, 110, 99),
        Color32::from_rgb(236, 128, 173),
    ];
    PALETTE[team as usize % PALETTE.len()]
}

fn player_team(snapshot: &RoomSnapshot, player: PlayerId) -> Option<TeamId> {
    snapshot
        .players
        .binary_search_by_key(&player, |candidate| candidate.id)
        .ok()
        .map(|index| snapshot.players[index].team)
}

fn number_color(number: u8) -> Color32 {
    match number {
        1 => Color32::from_rgb(96, 165, 250),
        2 => Color32::from_rgb(74, 222, 128),
        3 => Color32::from_rgb(248, 113, 113),
        4 => Color32::from_rgb(192, 132, 252),
        5 => Color32::from_rgb(251, 146, 60),
        6 => Color32::from_rgb(45, 212, 191),
        7 => Color32::from_rgb(244, 114, 182),
        _ => TEXT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_conversion_excludes_right_and_bottom_edges() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::splat(60.0));
        assert_eq!(
            position_to_index(rect, Pos2::new(11.0, 21.0), 30.0, 2, 2),
            Some(0)
        );
        assert_eq!(
            position_to_index(rect, Pos2::new(41.0, 51.0), 30.0, 2, 2),
            Some(3)
        );
        assert_eq!(position_to_index(rect, rect.max, 30.0, 2, 2), None);
        assert_eq!(position_to_index(rect, rect.min, 0.0, 2, 2), None);
    }

    #[test]
    fn team_colors_cover_arbitrary_ids_without_allocation() {
        assert_eq!(team_color(10), team_color(0));
        assert_ne!(team_color(1), team_color(2));
    }
}
