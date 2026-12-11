use miners_core::GameMode;
use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
    Frame,
};

use crate::{app::App, form::Focus, theme};

use super::{centered_rect, focused_scroll, widgets};

pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let area = centered_rect(area, 78, 18);
    if area.is_empty() {
        return;
    }
    let block = Block::bordered()
        .title(" Connect to Miners ")
        .title_bottom(" Tab moves · Enter edits/activates · Alt-N changes seed ")
        .border_style(ratatui::style::Style::default().fg(theme::BORDER));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }

    let form = &app.form;
    let can_reconnect = app.client.can_reconnect();
    let value_width = inner.width.saturating_sub(16);
    let lines = vec![
        widgets::text_field_line(
            "Server",
            &form.server,
            form.focus == Focus::Server,
            value_width,
        ),
        widgets::text_field_line(
            "Player name",
            &form.player,
            form.focus == Focus::Player,
            value_width,
        ),
        widgets::text_field_line(
            "Room code",
            &form.room,
            form.focus == Focus::Room,
            value_width,
        ),
        widgets::text_field_line(
            "Width",
            &form.width,
            form.focus == Focus::Width,
            value_width,
        ),
        widgets::text_field_line(
            "Height",
            &form.height,
            form.focus == Focus::Height,
            value_width,
        ),
        widgets::text_field_line(
            "Mines",
            &form.mines,
            form.focus == Focus::Mines,
            value_width,
        ),
        widgets::text_field_line(
            "Seed (decimal)",
            &form.seed,
            form.focus == Focus::Seed,
            value_width,
        ),
        widgets::option_line(
            "Mode",
            match form.mode {
                GameMode::Shared => "Shared board".into(),
                GameMode::Race => "Team race".into(),
            },
            form.focus == Focus::Mode,
        ),
        widgets::option_line(
            "No-guess",
            if form.no_guess { "ON" } else { "OFF" }.into(),
            form.focus == Focus::NoGuess,
        ),
        widgets::action_line("Create room", "F5", form.focus == Focus::Create, true),
        widgets::action_line("Join room", "F6", form.focus == Focus::Join, true),
        widgets::action_line(
            "Reconnect previous room",
            "F7",
            form.focus == Focus::Reconnect,
            can_reconnect,
        ),
        widgets::action_line("Quit", "", form.focus == Focus::Quit, true),
    ];
    let scroll = focused_scroll(form.focus, inner.height);
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
}

pub fn draw_connecting(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let area = centered_rect(area, 70, 10);
    if area.is_empty() {
        return;
    }
    let block = Block::bordered()
        .title(" Connecting ")
        .border_style(ratatui::style::Style::default().fg(theme::ACCENT));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled("Server  ", theme::title()),
                Span::raw(app.form.server.value()),
            ]),
            Line::from(""),
            Line::from("Resolving, connecting and performing the protocol handshake…"),
            Line::from("The lobby appears after the authoritative room snapshot arrives."),
            Line::from(""),
            Line::from(vec![
                Span::styled("Esc", theme::title()),
                Span::raw(" cancel connection   "),
                Span::styled("q", theme::title()),
                Span::raw(" quit"),
            ]),
        ])
        .alignment(Alignment::Left)
        .wrap(Wrap { trim: false }),
        inner,
    );
}
