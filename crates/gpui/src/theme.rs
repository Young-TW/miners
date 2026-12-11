use gpui::{rgb, Hsla};
use miners_core::TeamId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
}

impl Appearance {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Dark => "Light mode",
            Self::Light => "Dark mode",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window: Hsla,
    pub panel: Hsla,
    pub card: Hsla,
    pub inset: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub hidden: Hsla,
    pub revealed: Hsla,
    pub grid: Hsla,
}

pub fn palette(appearance: Appearance) -> Palette {
    let dark = appearance == Appearance::Dark;
    if dark {
        Palette {
            dark,
            window: color(0x101216),
            panel: color(0x171a20),
            card: color(0x1d2129),
            inset: color(0x13161c),
            border: color(0x343a46),
            text: color(0xf4f5f7),
            muted: color(0x9aa4b2),
            accent: color(0x0a84ff),
            accent_text: color(0xffffff),
            success: color(0x30d158),
            warning: color(0xffd60a),
            danger: color(0xff453a),
            hidden: color(0x303641),
            revealed: color(0x20252d),
            grid: color(0x11141a),
        }
    } else {
        Palette {
            dark,
            window: color(0xf3f4f6),
            panel: color(0xe9ebef),
            card: color(0xffffff),
            inset: color(0xf0f2f5),
            border: color(0xc9ced7),
            text: color(0x17191d),
            muted: color(0x5c6470),
            accent: color(0x007aff),
            accent_text: color(0xffffff),
            success: color(0x248a3d),
            warning: color(0x8a6300),
            danger: color(0xd70015),
            hidden: color(0xd4d9e1),
            revealed: color(0xf8f9fb),
            grid: color(0xb7bdc8),
        }
    }
}

pub fn team_color(team: TeamId) -> Hsla {
    const COLORS: [u32; 10] = [
        0xef5350, 0x42a5f5, 0x66bb6a, 0xffca28, 0xab47bc, 0x26c6da, 0xff8a65, 0xd4e157, 0x8d6e63,
        0xec80ad,
    ];
    color(COLORS[team as usize % COLORS.len()])
}

pub fn number_color(number: u8, palette: Palette) -> Hsla {
    let value = if palette.dark {
        match number {
            1 => 0x60a5fa,
            2 => 0x4ade80,
            3 => 0xf87171,
            4 => 0xc084fc,
            5 => 0xfb923c,
            6 => 0x2dd4bf,
            7 => 0xf472b6,
            _ => return palette.text,
        }
    } else {
        match number {
            1 => 0x0066e0,
            2 => 0x248a3d,
            3 => 0xd70015,
            4 => 0x7c3aa7,
            5 => 0xc24200,
            6 => 0x007a8c,
            7 => 0xc22672,
            _ => return palette.text,
        }
    };
    color(value)
}

fn color(value: u32) -> Hsla {
    rgb(value).into()
}
