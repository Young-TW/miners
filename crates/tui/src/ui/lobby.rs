use miners_core::{GameMode, Player, Team};
use ratatui::{
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Cell, Paragraph, Row, Table, Wrap},
    Frame,
};

use crate::{app::App, theme};

use super::widgets;

pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let Some(snapshot) = &app.client.state().snapshot else {
        return;
    };
    let players = snapshot.players.clone();
    let teams = snapshot.teams.clone();
    let config = snapshot.config;
    let room = snapshot.room.clone();
    let local_player = app.client.state().player;
    let host = app.client.state().host;
    let is_host = app.client.state().is_host();

    let vertical = Layout::vertical([
        Constraint::Length(if area.height >= 7 { 2 } else { 1 }),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled(format!("ROOM {room}"), theme::title()),
                Span::raw("  ·  Assemble your teams"),
            ]),
            Line::from(Span::styled(
                format!(
                    "{} players · {} teams · {}×{} · {} mines · {}{}",
                    players.len(),
                    teams.len(),
                    config.width,
                    config.height,
                    config.mines,
                    match config.mode {
                        GameMode::Shared => "Shared",
                        GameMode::Race => "Race",
                    },
                    if config.no_guess { " · no-guess" } else { "" }
                ),
                theme::subtle(),
            )),
        ]),
        vertical[0],
    );

    let horizontal = vertical[1].width >= 76 && vertical[1].height >= 5;
    let (roster_area, details_area) = if horizontal {
        let split = Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(vertical[1]);
        (split[0], split[1])
    } else {
        let split = Layout::vertical([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(vertical[1]);
        (split[0], split[1])
    };
    draw_roster(
        frame,
        roster_area,
        app,
        &players,
        &teams,
        local_player,
        host,
    );
    draw_details(frame, details_area, &players, &teams, config, is_host);

    if app.lobby.editing_team {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::text_field_line(
                    "New team",
                    &app.lobby.new_team,
                    true,
                    vertical[2].width.saturating_sub(16),
                ),
                Line::from(Span::styled(
                    "Enter add · Esc cancel · Unicode names supported (1–24 characters)",
                    theme::subtle(),
                )),
            ]),
            vertical[2],
        );
    } else {
        let text = if is_host {
            "HOST: select any player and use ←/→ to assign · a add team · f one player per team · s start · d leave"
        } else {
            "Choose your team with t, or select yourself and use ←/→ · the host starts · d leave"
        };
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: false }), vertical[2]);
    }
}

fn draw_roster(
    frame: &mut Frame<'_>,
    area: Rect,
    app: &mut App,
    players: &[Player],
    teams: &[Team],
    local_player: u64,
    host: u64,
) {
    let selected = app
        .lobby
        .selected_player
        .min(players.len().saturating_sub(1));
    app.lobby
        .table
        .select((!players.is_empty()).then_some(selected));
    let rows = players.iter().enumerate().map(|(index, player)| {
        let team_name = teams
            .iter()
            .find(|team| team.id == player.team)
            .map(|team| team.name.as_str())
            .unwrap_or("Unknown");
        let mut labels = Vec::new();
        if player.id == local_player {
            labels.push("you");
        }
        if player.id == host {
            labels.push("host");
        }
        let name = if labels.is_empty() {
            player.name.clone()
        } else {
            format!("{} ({})", player.name, labels.join(", "))
        };
        let name_style = if index == selected {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        Row::new(vec![
            Cell::from(Line::from(Span::styled(name, name_style))),
            Cell::from(Line::from(Span::styled(
                team_name.to_owned(),
                Style::default().fg(theme::team(player.team)),
            ))),
            Cell::from(if player.connected {
                "online"
            } else {
                "offline"
            }),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Min(12),
            Constraint::Min(8),
            Constraint::Length(7),
        ],
    )
    .header(
        Row::new(vec!["Player", "Team", "Status"]).style(
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
    )
    .block(Block::bordered().title(format!(" Players & teams · {} ", players.len())))
    .row_highlight_style(theme::selected())
    .highlight_symbol("› ");
    frame.render_stateful_widget(table, area, &mut app.lobby.table);
}

fn draw_details(
    frame: &mut Frame<'_>,
    area: Rect,
    players: &[Player],
    teams: &[Team],
    config: miners_core::GameConfig,
    is_host: bool,
) {
    let mut lines = vec![
        Line::from(Span::styled("MATCH RULES", theme::title())),
        Line::from(match config.mode {
            GameMode::Shared => "One shared board · highest team score wins",
            GameMode::Race => "Private team boards · common mines · finish order wins",
        }),
        Line::from(if config.no_guess {
            "No-guess: server accepts only logic-verified layouts"
        } else {
            "Classic deterministic seeded generation"
        }),
        Line::from(Span::styled(
            "The generation seed and hidden mines stay on the server.",
            theme::subtle(),
        )),
        Line::from(""),
        Line::from(Span::styled("TEAMS", theme::title())),
    ];
    for team in teams {
        let members = players
            .iter()
            .filter(|player| player.team == team.id)
            .count();
        lines.push(Line::from(vec![
            Span::styled("● ", Style::default().fg(theme::team(team.id))),
            Span::raw(team.name.clone()),
            Span::styled(format!("  {members}"), theme::subtle()),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if is_host {
            "Any team sizes work. Start when everyone is ready."
        } else {
            "The host manages teams and starts the round."
        },
        theme::subtle(),
    )));
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .block(Block::bordered().title(" Room details "))
            .wrap(Wrap { trim: false }),
        area,
    );
}
