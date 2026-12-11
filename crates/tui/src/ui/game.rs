use miners_core::{CellState, CellView, GameMode, GamePhase, RaceStatus, RoomSnapshot, Team};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Paragraph, Wrap},
    Frame,
};

use crate::{app::App, board_view::BoardGeometry, input::Cursor, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MatchRegions {
    board: Rect,
    standings: Rect,
    sidebar: bool,
}

fn match_regions(area: Rect) -> MatchRegions {
    if area.width >= 90 && area.height >= 6 {
        let standings_width = (area.width / 4).clamp(28, 36);
        let regions = Layout::horizontal([Constraint::Min(1), Constraint::Length(standings_width)])
            .split(area);
        MatchRegions {
            board: regions[0],
            standings: regions[1],
            sidebar: true,
        }
    } else if area.height >= 6 {
        let standings_height = (area.height / 3).clamp(3, 12);
        let regions = Layout::vertical([Constraint::Min(1), Constraint::Length(standings_height)])
            .split(area);
        MatchRegions {
            board: regions[0],
            standings: regions[1],
            sidebar: false,
        }
    } else {
        MatchRegions {
            board: area,
            standings: Rect {
                width: 0,
                height: 0,
                ..area
            },
            sidebar: false,
        }
    }
}

pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let regions = match_regions(area);
    if !regions.standings.is_empty() {
        draw_standings(frame, regions.standings, app, regions.sidebar);
    }
    draw_board(frame, regions.board, app);
}

fn draw_board(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    if area.is_empty() {
        return;
    }
    let cursor = app.cursor;
    let mode = app.board.mode;
    let state = app.client.state();
    let Some(snapshot) = state.snapshot.as_ref() else {
        return;
    };
    let block = Block::bordered()
        .title(format!(
            " Minefield · {}×{} · {} safe left · {} ",
            snapshot.config.width,
            snapshot.config.height,
            snapshot.remaining_safe,
            mode.label()
        ))
        .title_bottom(" Enter reveal/chord · f flag · mouse supported ")
        .border_style(Style::default().fg(theme::BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let geometry = app
        .board
        .layout(inner, snapshot.config.width, snapshot.config.height, cursor);
    paint_visible_cells(frame, snapshot, state, cursor, geometry);
}

fn paint_visible_cells(
    frame: &mut Frame<'_>,
    snapshot: &RoomSnapshot,
    state: &miners_client_core::ClientState,
    cursor: Cursor,
    geometry: BoardGeometry,
) {
    if geometry.area.is_empty() {
        return;
    }
    let buffer = frame.buffer_mut();
    for visible_y in 0..geometry.visible_rows {
        let y = geometry.scroll_y.saturating_add(visible_y);
        for visible_x in 0..geometry.visible_columns {
            let x = geometry.scroll_x.saturating_add(visible_x);
            let Some(index) = miners_client_core::cell_index(snapshot, x, y) else {
                continue;
            };
            let Some(cell) = snapshot
                .cells
                .get(index as usize)
                .filter(|cell| cell.index == index)
            else {
                continue;
            };
            let base_x = geometry.area.x + visible_x.saturating_mul(geometry.cell_width);
            let base_y = geometry.area.y + visible_y;
            let mut style = cell_style(snapshot, cell);
            if state.is_pending(index) {
                style = style
                    .fg(theme::WARNING)
                    .add_modifier(Modifier::UNDERLINED | Modifier::BOLD);
            }
            if x == cursor.x && y == cursor.y {
                style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
            }
            for offset in 0..geometry.cell_width {
                if let Some(terminal_cell) = buffer.cell_mut((base_x + offset, base_y)) {
                    terminal_cell.set_symbol(" ");
                    terminal_cell.set_style(style);
                }
            }
            let center = base_x + geometry.cell_width / 2;
            if let Some(terminal_cell) = buffer.cell_mut((center, base_y)) {
                terminal_cell.set_symbol(cell_symbol(cell));
            }
        }
    }
}

fn cell_symbol(cell: &CellView) -> &'static str {
    match cell.state {
        CellState::Hidden => "·",
        CellState::Flagged => "F",
        CellState::Revealed if cell.mine => "*",
        CellState::Revealed => match cell.adjacent {
            1 => "1",
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            6 => "6",
            7 => "7",
            8 => "8",
            _ => " ",
        },
    }
}

fn cell_style(snapshot: &RoomSnapshot, cell: &CellView) -> Style {
    let mut style = theme::cell(cell.state);
    if let Some(team) = cell.player.and_then(|player| {
        snapshot
            .players
            .iter()
            .find(|candidate| candidate.id == player)
            .map(|candidate| candidate.team)
    }) {
        style = style.fg(theme::team(team));
    }
    match cell.state {
        CellState::Hidden => style.fg(ratatui::style::Color::DarkGray),
        CellState::Flagged if snapshot.phase == GamePhase::Finished => {
            // `mine` is public on finished cells. No hidden flag correctness is inferred locally.
            style.fg(if cell.mine {
                theme::SUCCESS
            } else {
                theme::DANGER
            })
        }
        CellState::Flagged => style,
        CellState::Revealed if cell.mine => style.fg(theme::DANGER).add_modifier(Modifier::BOLD),
        CellState::Revealed if cell.adjacent > 0 => style.patch(theme::number(cell.adjacent)),
        CellState::Revealed => style,
    }
}

fn draw_standings(frame: &mut Frame<'_>, area: Rect, app: &App, sidebar: bool) {
    let state = app.client.state();
    let Some(snapshot) = state.snapshot.as_ref() else {
        return;
    };
    let racing = snapshot.config.mode == GameMode::Race;
    let title = if racing {
        " Race standings "
    } else {
        " Scoreboard "
    };
    let mut lines = Vec::new();
    if snapshot.phase == GamePhase::Finished {
        let winners = snapshot
            .winners
            .iter()
            .filter_map(|winner| {
                snapshot
                    .teams
                    .iter()
                    .find(|team| team.id == *winner)
                    .map(|team| team.name.as_str())
            })
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(Line::from(Span::styled(
            "ROUND COMPLETE",
            Style::default()
                .fg(theme::SUCCESS)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(if winners.is_empty() {
            "No solving winner".to_owned()
        } else {
            format!(
                "Winner{}: {winners}",
                if snapshot.winners.len() == 1 { "" } else { "s" }
            )
        }));
        lines.push(Line::from(""));
    }
    lines.push(Line::from(vec![
        Span::styled(format!("{} ", snapshot.remaining_safe), theme::title()),
        Span::raw("safe cells left on your board"),
    ]));
    if racing {
        lines.push(Line::from(Span::styled(
            "Identical mines · private team boards",
            theme::subtle(),
        )));
    }
    lines.push(Line::from(""));

    for team in sorted_teams(snapshot) {
        let race = snapshot
            .race_teams
            .iter()
            .find(|candidate| candidate.id == team.id);
        let rank = snapshot
            .ranking
            .iter()
            .position(|id| *id == team.id)
            .map(|position| position + 1);
        let show_rank = race.is_some_and(|entry| {
            entry.status == RaceStatus::Completed || snapshot.phase == GamePhase::Finished
        });
        let prefix = if snapshot.winners.contains(&team.id) {
            "* "
        } else {
            ""
        };
        let rank = if show_rank {
            rank.map_or_else(String::new, |rank| format!("#{rank} "))
        } else {
            String::new()
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{rank}{prefix}{}", team.name),
                Style::default()
                    .fg(theme::team(team.id))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {}", team.score), theme::title()),
        ]));
        if let Some(race) = race {
            lines.push(Line::from(Span::styled(
                format!(
                    "  {} · {} safe left",
                    match race.status {
                        RaceStatus::Racing => "Racing",
                        RaceStatus::Completed => "Completed",
                        RaceStatus::Exploded => "Exploded",
                    },
                    race.remaining_safe
                ),
                match race.status {
                    RaceStatus::Racing => theme::subtle(),
                    RaceStatus::Completed => Style::default().fg(theme::SUCCESS),
                    RaceStatus::Exploded => Style::default().fg(theme::DANGER),
                },
            )));
        }
        if sidebar {
            lines.push(Line::from(Span::styled(
                format!(
                    "  {} safe · {} mines · {} correct / {} wrong flags",
                    team.stats.safe_revealed,
                    team.stats.mines_hit,
                    team.stats.correct_flags,
                    team.stats.wrong_flags
                ),
                theme::subtle(),
            )));
        }
    }

    if sidebar {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("PLAYERS", theme::title())));
        for player in &snapshot.players {
            let suffix = if player.id == state.player {
                " (you)"
            } else {
                ""
            };
            lines.push(Line::from(vec![
                Span::styled(
                    if player.connected { "+ " } else { "- " },
                    if player.connected {
                        Style::default().fg(theme::SUCCESS)
                    } else {
                        theme::subtle()
                    },
                ),
                Span::styled(
                    format!("{}{suffix}", player.name),
                    Style::default().fg(theme::team(player.team)),
                ),
            ]));
        }
    }
    if snapshot.phase == GamePhase::Finished && state.is_host() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "r: restart with preserved rules and a changed seed",
            Style::default().fg(theme::ACCENT),
        )));
    }

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(Block::bordered().title(title))
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn sorted_teams(snapshot: &RoomSnapshot) -> Vec<Team> {
    let mut teams = snapshot.teams.clone();
    if snapshot.config.mode == GameMode::Race {
        teams.sort_by_key(|team| {
            snapshot
                .ranking
                .iter()
                .position(|id| *id == team.id)
                .unwrap_or(usize::MAX)
        });
    } else {
        teams.sort_by(|left, right| {
            right
                .score
                .cmp(&left.score)
                .then_with(|| left.id.cmp(&right.id))
        });
    }
    teams
}

#[cfg(test)]
mod tests {
    use miners_core::{GameConfig, TeamStats};

    use super::*;

    fn snapshot(mode: GameMode) -> RoomSnapshot {
        RoomSnapshot {
            room: "ABC234".into(),
            revision: 0,
            phase: GamePhase::Playing,
            config: GameConfig {
                mode,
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

    fn team(id: u16, score: i32) -> Team {
        Team {
            id,
            name: format!("Team {id}"),
            score,
            stats: TeamStats::default(),
        }
    }

    #[test]
    fn shared_scores_and_race_ranking_use_server_order() {
        let mut shared = snapshot(GameMode::Shared);
        shared.teams = vec![team(1, -2), team(2, 8), team(3, 8)];
        assert_eq!(
            sorted_teams(&shared)
                .into_iter()
                .map(|team| team.id)
                .collect::<Vec<_>>(),
            vec![2, 3, 1]
        );

        let mut race = snapshot(GameMode::Race);
        race.teams = vec![team(1, -50), team(2, 900), team(3, 0)];
        race.ranking = vec![3, 1, 2];
        assert_eq!(
            sorted_teams(&race)
                .into_iter()
                .map(|team| team.id)
                .collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
    }

    #[test]
    fn match_layout_keeps_a_board_region_on_small_terminals() {
        let wide = match_regions(Rect::new(0, 0, 100, 20));
        assert!(wide.sidebar);
        assert_eq!(wide.board.width + wide.standings.width, 100);
        let stacked = match_regions(Rect::new(0, 0, 50, 12));
        assert!(!stacked.sidebar);
        assert!(!stacked.board.is_empty());
        assert!(!stacked.standings.is_empty());
        let tiny = match_regions(Rect::new(0, 0, 3, 1));
        assert_eq!(tiny.board, Rect::new(0, 0, 3, 1));
        assert!(tiny.standings.is_empty());
    }

    #[test]
    fn cell_symbols_only_use_public_cell_views() {
        let hidden = CellView {
            index: 0,
            state: CellState::Hidden,
            adjacent: 0,
            mine: false,
            player: None,
        };
        assert_eq!(cell_symbol(&hidden), "·");
        let public_mine = CellView {
            state: CellState::Revealed,
            mine: true,
            ..hidden.clone()
        };
        assert_eq!(cell_symbol(&public_mine), "*");
        let revealed_zero = CellView {
            state: CellState::Revealed,
            mine: false,
            ..hidden
        };
        assert_eq!(cell_symbol(&revealed_zero), " ");
    }
}
