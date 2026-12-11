use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr;

use crate::{form::TextField, theme};

pub fn text_field_line(
    label: &str,
    field: &TextField,
    focused: bool,
    value_width: u16,
) -> Line<'static> {
    let marker = if focused { "› " } else { "  " };
    let label_style = if focused {
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(ratatui::style::Color::Gray)
    };
    let mut spans = vec![
        Span::styled(marker, label_style),
        Span::styled(format!("{label:<14}"), label_style),
    ];
    if focused {
        let left = visible_left(field.left(), value_width.saturating_sub(1) as usize);
        let remainder = field.right();
        let (cursor, right) = match remainder.chars().next() {
            Some(character) => (
                character.to_string(),
                remainder[character.len_utf8()..].to_owned(),
            ),
            None => (" ".to_owned(), String::new()),
        };
        spans.push(Span::raw(left.to_owned()));
        spans.push(Span::styled(
            cursor,
            Style::default().add_modifier(Modifier::REVERSED),
        ));
        spans.push(Span::raw(right));
    } else {
        spans.push(Span::styled(
            field.value().to_owned(),
            Style::default().fg(ratatui::style::Color::Gray),
        ));
    }
    Line::from(spans)
}

/// Keeps the display-cell caret in view without slicing through UTF-8 code points.
fn visible_left(left: &str, max_width: usize) -> &str {
    if UnicodeWidthStr::width(left) <= max_width {
        return left;
    }
    for (start, _) in left.char_indices() {
        if UnicodeWidthStr::width(&left[start..]) <= max_width {
            return &left[start..];
        }
    }
    &left[left.len()..]
}

pub fn option_line(label: &str, value: String, focused: bool) -> Line<'static> {
    let style = if focused {
        theme::title()
    } else {
        Style::default().fg(ratatui::style::Color::Gray)
    };
    Line::from(vec![
        Span::styled(if focused { "› " } else { "  " }, style),
        Span::styled(format!("{label:<14}"), style),
        Span::styled(value, if focused { theme::selected() } else { style }),
        if focused {
            Span::styled("  (←/→/Space)", theme::subtle())
        } else {
            Span::raw("")
        },
    ])
}

pub fn action_line(label: &str, shortcut: &str, focused: bool, enabled: bool) -> Line<'static> {
    let style = if !enabled {
        theme::subtle()
    } else if focused {
        theme::selected()
    } else {
        Style::default().fg(theme::ACCENT)
    };
    Line::from(vec![
        Span::styled(if focused { "› " } else { "  " }, style),
        Span::styled(format!(" {label:<24} "), style),
        Span::styled(shortcut.to_owned(), theme::subtle()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_text_keeps_caret_visible_with_unicode_and_combining_characters() {
        assert_eq!(visible_left("0123456789ABCDEF", 5), "BCDEF");
        assert_eq!(visible_left("short", 5), "short");
        assert_eq!(visible_left("AB玩家CDE", 4), "CDE");
        assert_eq!(visible_left("AB🙂🙂C", 4), "🙂C");
        assert_eq!(visible_left("abcd\u{301}", 4), "abcd\u{301}");
        assert_eq!(visible_left("abcd", 0), "");
    }
}
