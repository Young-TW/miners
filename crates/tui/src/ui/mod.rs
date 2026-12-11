mod connection;
mod game;
mod help;
mod lobby;
mod widgets;

use miners_core::GamePhase;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Paragraph},
    Frame,
};

use crate::{
    app::{App, Modal},
    form::Focus,
    theme,
};

pub fn draw(frame: &mut Frame<'_>, app: &mut App) {
    // Only a board successfully laid out later in this frame may accept mouse input.
    app.board.invalidate_geometry();
    let area = frame.area();
    if area.is_empty() {
        return;
    }
    frame.render_widget(Block::default().style(theme::base()), area);
    if area.width < 16 || area.height < 4 {
        frame.render_widget(
            Paragraph::new("MINERS\nResize the terminal\nCtrl-C: quit")
                .style(theme::title())
                .alignment(Alignment::Center),
            area,
        );
        return;
    }

    let regions = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(area);
    draw_header(frame, regions[0], app);

    if app.client.has_connection() && !app.client.state().online {
        connection::draw_connecting(frame, regions[1], app);
    } else if !app.client.state().online {
        connection::draw(frame, regions[1], app);
    } else if let Some(snapshot) = &app.client.state().snapshot {
        match snapshot.phase {
            GamePhase::Lobby => lobby::draw(frame, regions[1], app),
            GamePhase::Playing | GamePhase::Finished => game::draw(frame, regions[1], app),
        }
    } else {
        frame.render_widget(
            Paragraph::new("Waiting for the initial room snapshot…").alignment(Alignment::Center),
            regions[1],
        );
    }

    draw_footer(frame, regions[2], app);
    if app.help_open {
        help::draw(frame, area, app);
    }
    if let Some(modal) = app.modal {
        draw_modal(frame, area, modal);
    }
}

fn draw_header(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let state = app.client.state();
    let connection = if state.online {
        let room = state
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.room.as_str())
            .unwrap_or("------");
        format!(
            "  ONLINE · ROOM {room} · REV {}",
            state.snapshot.as_ref().map_or(0, |s| s.revision)
        )
    } else if app.client.has_connection() {
        "  CONNECTING…".into()
    } else {
        "  OFFLINE".to_owned()
    };
    let line = Line::from(vec![
        Span::styled(" MINERS ", theme::title()),
        Span::styled("MULTIPLAYER MINESWEEPER", theme::subtle()),
        Span::styled(
            connection,
            if state.online {
                Style::default().fg(theme::SUCCESS)
            } else {
                theme::subtle()
            },
        ),
    ]);
    frame.render_widget(
        Paragraph::new(line).block(Block::default().style(Style::default().bg(theme::PANEL))),
        area,
    );
}

fn draw_footer(frame: &mut Frame<'_>, area: Rect, app: &App) {
    if area.height == 0 {
        return;
    }
    let state = app.client.state();
    let mut status_spans = Vec::new();
    if let Some(local) = &app.local_status {
        status_spans.push(Span::styled(local, Style::default().fg(theme::WARNING)));
        // A local hint must never hide a subsequent command/authorization/generation failure.
        if !state.status.is_empty() && state.status.as_str() != local.as_str() {
            status_spans.push(Span::raw(" · "));
            status_spans.push(Span::styled(&state.status, theme::subtle()));
        }
    } else {
        status_spans.push(Span::styled(&state.status, theme::subtle()));
    }
    if state.online {
        status_spans.push(Span::styled(
            format!(
                "  ·  Pending {} · Ping {} · Action {}",
                state.pending.len(),
                duration(state.ping_rtt),
                duration(state.action_rtt)
            ),
            theme::subtle(),
        ));
    }
    let controls = footer_controls(app);
    let text = ratatui::text::Text::from(vec![
        Line::from(status_spans),
        Line::from(Span::styled(controls, theme::subtle())),
    ]);
    frame.render_widget(
        Paragraph::new(text).block(Block::default().style(Style::default().bg(theme::PANEL))),
        area,
    );
}

fn footer_controls(app: &App) -> &'static str {
    if app.client.has_connection() && !app.client.state().online {
        return "Esc cancel · q quit · F1 help";
    }
    if !app.client.state().online {
        return "Tab/↑↓ focus · Enter edit/activate · F5 create · F6 join · F7 reconnect · F1 help";
    }
    match app.client.state().snapshot.as_ref().map(|s| s.phase) {
        Some(GamePhase::Lobby) if app.lobby.editing_team => "Enter add team · Esc cancel",
        Some(GamePhase::Lobby) => {
            "↑↓ player · ←→ assign team · t my team · a add · f FFA · s start · d leave · F1 help"
        }
        Some(GamePhase::Playing | GamePhase::Finished) => {
            "Arrows/hjkl move · Enter reveal · f flag · c chord · m flag mode · v fit/pan · r restart · d leave"
        }
        None => "F1 help · q quit",
    }
}

fn duration(value: Option<std::time::Duration>) -> String {
    value.map_or_else(|| "—".into(), |rtt| format!("{}ms", rtt.as_millis()))
}

/// A centered rectangle that never exceeds the frame or overflows terminal coordinates.
pub(crate) fn centered_rect(area: Rect, max_width: u16, max_height: u16) -> Rect {
    if area.is_empty() {
        return Rect {
            width: 0,
            height: 0,
            ..area
        };
    }
    let width = area.width.min(max_width);
    let height = area.height.min(max_height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub(crate) fn focused_scroll(focus: Focus, visible: u16) -> u16 {
    let row = focus.row();
    if visible == 0 || row < visible {
        0
    } else {
        row.saturating_add(1).saturating_sub(visible)
    }
}

fn draw_modal(frame: &mut Frame<'_>, area: Rect, modal: Modal) {
    let area = centered_rect(area, 58, 7);
    if area.is_empty() {
        return;
    }
    let (title, question, confirm) = match modal {
        Modal::Quit => (
            "Quit Miners?",
            "The current connection will be closed.",
            "quit",
        ),
        Modal::Disconnect => (
            "Leave this room?",
            "Unexpected disconnects can be rejoined, but this intentional leave clears reconnect metadata.",
            "leave room",
        ),
    };
    frame.render_widget(ratatui::widgets::Clear, area);
    let block = Block::bordered()
        .title(title)
        .border_style(Style::default().fg(theme::WARNING));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(question),
            Line::from(""),
            Line::from(vec![
                Span::styled("Y / Enter", theme::title()),
                Span::raw(format!(" {confirm}   ")),
                Span::styled("N / Esc", theme::title()),
                Span::raw(" cancel"),
            ]),
        ])
        .wrap(ratatui::widgets::Wrap { trim: false }),
        inner,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_modal_never_exceeds_tiny_or_offset_frames() {
        assert_eq!(
            centered_rect(Rect::new(7, 9, 80, 24), 58, 7),
            Rect::new(18, 17, 58, 7)
        );
        assert_eq!(
            centered_rect(Rect::new(3, 4, 2, 1), 58, 7),
            Rect::new(3, 4, 2, 1)
        );
        assert_eq!(
            centered_rect(Rect::new(3, 4, 0, 0), 58, 7),
            Rect::new(3, 4, 0, 0)
        );
    }

    #[test]
    fn form_focus_is_never_scrolled_above_the_viewport() {
        assert_eq!(focused_scroll(Focus::Server, 5), 0);
        assert_eq!(focused_scroll(Focus::Height, 5), 0);
        assert_eq!(focused_scroll(Focus::Mines, 5), 1);
        assert_eq!(focused_scroll(Focus::Quit, 5), 8);
        assert_eq!(focused_scroll(Focus::Quit, 0), 0);
    }

    #[test]
    fn complete_disconnected_ui_handles_tiny_terminals_and_unicode() {
        use ratatui::{backend::TestBackend, Terminal};

        for (width, height) in [(1, 1), (3, 2), (15, 3), (16, 4), (30, 5), (80, 24)] {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            let (mut app, _receiver) = App::offline();
            app.form.player.set("玩家🙂Player");
            app.form.focus = Focus::Player;
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();

            app.help_open = true;
            app.help_scroll = u16::MAX;
            app.modal = Some(Modal::Quit);
            terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        }
    }
}
