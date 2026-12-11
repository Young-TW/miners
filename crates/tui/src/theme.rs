use miners_core::{CellState, TeamId};
use ratatui::style::{Color, Modifier, Style};

pub const ACCENT: Color = Color::Cyan;
pub const MUTED: Color = Color::DarkGray;
pub const SUCCESS: Color = Color::Green;
pub const WARNING: Color = Color::Yellow;
pub const DANGER: Color = Color::Red;
pub const PANEL: Color = Color::Rgb(20, 24, 30);
pub const HIDDEN: Color = Color::Rgb(42, 48, 58);
pub const REVEALED: Color = Color::Rgb(18, 21, 26);
pub const BORDER: Color = Color::Rgb(70, 79, 91);

pub fn base() -> Style {
    Style::default().fg(Color::Gray).bg(Color::Reset)
}

pub fn title() -> Style {
    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
}

pub fn selected() -> Style {
    Style::default()
        .fg(Color::Black)
        .bg(ACCENT)
        .add_modifier(Modifier::BOLD)
}

pub fn subtle() -> Style {
    Style::default().fg(MUTED)
}

pub fn number(number: u8) -> Style {
    let color = match number {
        1 => Color::LightBlue,
        2 => Color::LightGreen,
        3 => Color::LightRed,
        4 => Color::LightMagenta,
        5 => Color::LightYellow,
        6 => Color::LightCyan,
        7 => Color::Rgb(244, 114, 182),
        _ => Color::White,
    };
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

pub fn team(team: TeamId) -> Color {
    const COLORS: [Color; 10] = [
        Color::LightRed,
        Color::LightBlue,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightMagenta,
        Color::LightCyan,
        Color::Rgb(255, 138, 101),
        Color::Rgb(212, 225, 87),
        Color::Rgb(188, 170, 164),
        Color::Rgb(236, 128, 173),
    ];
    COLORS[team as usize % COLORS.len()]
}

pub fn cell(state: CellState) -> Style {
    match state {
        CellState::Hidden | CellState::Flagged => Style::default().fg(Color::Gray).bg(HIDDEN),
        CellState::Revealed => Style::default().fg(Color::Gray).bg(REVEALED),
    }
}
