use miners_core::{GameMode, GamePhase};
use ratatui::{
    layout::{Alignment, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Wrap},
    Frame,
};

use crate::{app::App, theme};

use super::centered_rect;

pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let area = centered_rect(area, 88, 32);
    if area.is_empty() {
        return;
    }
    let racing = app
        .client
        .state()
        .snapshot
        .as_ref()
        .is_some_and(|snapshot| snapshot.config.mode == GameMode::Race);
    let finished = app
        .client
        .state()
        .snapshot
        .as_ref()
        .is_some_and(|snapshot| snapshot.phase == GamePhase::Finished);

    let mut lines = vec![
        section("CONNECTION"),
        plain("Tab / Shift-Tab / ↑ / ↓   Move between fields and actions"),
        plain("Type, Ctrl-V/paste, ← →, Home/End, Backspace/Delete   Edit"),
        plain("Enter   Move to next field, toggle an option, or activate a button"),
        plain("F5 / F6 / F7   Create / join / reconnect the previous room"),
        plain("Alt-N   Choose another initial generation seed"),
        plain("Esc   Cancel an in-progress connection without waiting for a timeout"),
        plain(""),
        section("LOBBY"),
        plain("↑ ↓ / j k   Select a player · Home/End/PageUp/PageDown   Jump"),
        plain("t   Select your next team · ← → / h l   Assign the selected player"),
        plain("Self assignment is always available; only the host can arrange others."),
        plain("Host: a   Add a team · f   One player per team (FFA) · s   Start"),
        plain("While adding: Enter confirms and Esc cancels the team-name edit."),
        plain(""),
        section("BOARD"),
        plain("Arrows / h j k l   Move · Enter/Space   Reveal, or flag in flag mode"),
        plain("f   Flag/unflag once · c   Reveal a number to chord regardless of mode"),
        plain("m   Toggle flag mode · v   Toggle responsive fit / three-column pan"),
        plain("PageUp/PageDown   Move one visible page · Ctrl-Home/End   Board corners"),
        plain("Mouse: left reveal/chord, right flag, wheel moves; right always flags."),
        plain("Yellow underlined cells are awaiting ACK; moves are de-duplicated per cell."),
    ];
    if finished {
        lines.push(plain(
            "Host: r   Restart with the same dimensions/rules and a changed seed.",
        ));
    } else {
        lines.push(plain(
            "After completion, the host can press r to restart with a changed seed.",
        ));
    }
    lines.extend([
        plain(""),
        section("GENERAL"),
        plain("F1 (or ? outside text editing) opens this help · ↑ ↓ scroll · Esc closes"),
        plain("d   Confirm leaving the room · q   Confirm quit · Ctrl-C   Quit immediately"),
        plain("The status line shows server status, pending actions, ping RTT and action RTT."),
        plain(""),
        section("RULES & AUTHORITY"),
        plain("A reveal on a revealed number requests a chord; only the server checks flags."),
        plain("Safe reveal +1 · mine -5 · correct flag/auto-solved mine +10 · wrong flag -2."),
        plain("Reveal every safe cell to complete; marking every mine alone is not enough."),
    ]);
    if racing {
        lines.extend([
            plain("Race: each occupied team has a private board with identical mine layouts."),
            plain("First reveal of each safe coordinate across all teams earns an extra +1."),
            plain("Finish bonus: round(3BV * 3BV/s), server-timed; exploded teams get none."),
            plain("Completed teams rank by finish order; exploded teams follow, earliest last."),
            plain("Your completed/exploded race board stops accepting actions immediately."),
        ]);
    } else {
        lines.push(plain(
            "Shared: everyone uses one board; the highest-scoring teams share victory.",
        ));
    }
    lines.extend([
        plain("No-guess layouts are generated and verified by the server; failure is reported."),
        plain("Clients never receive the generation seed or hidden mine positions."),
        plain(""),
        Line::from(Span::styled(
            "Esc/F1 close · ↑/↓ and PageUp/PageDown scroll",
            Style::default().fg(theme::ACCENT),
        )),
    ]);

    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .title(" Miners help ")
        .title_bottom(" keyboard + mouse · server-authoritative ")
        .border_style(Style::default().fg(theme::ACCENT));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Left)
            .wrap(Wrap { trim: false })
            .scroll((app.help_scroll, 0)),
        inner,
    );
}

fn section(text: &'static str) -> Line<'static> {
    Line::from(Span::styled(text, theme::title()))
}

fn plain(text: &'static str) -> Line<'static> {
    Line::from(text)
}
