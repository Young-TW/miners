//! Native-looking light and dark themes with rounded, macOS-inspired surfaces.

use eframe::egui::{
    self, Button, Color32, Context, CornerRadius, FontId, Frame, Margin, Response, RichText,
    Stroke, TextStyle, Ui, Vec2,
};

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
            Self::Dark => "Use light theme",
            Self::Light => "Use dark theme",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark_mode: bool,
    pub window: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub inset: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub board_hidden: Color32,
    pub board_revealed: Color32,
    pub grid: Color32,
}

impl Palette {
    fn for_appearance(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Dark => Self {
                dark_mode: true,
                window: Color32::from_rgb(15, 17, 21),
                panel: Color32::from_rgb(23, 26, 32),
                card: Color32::from_rgb(29, 32, 39),
                inset: Color32::from_rgb(19, 21, 27),
                hover: Color32::from_rgb(43, 47, 57),
                border: Color32::from_rgb(51, 56, 67),
                text: Color32::from_rgb(245, 247, 250),
                muted: Color32::from_rgb(154, 164, 178),
                accent: Color32::from_rgb(10, 132, 255),
                accent_text: Color32::WHITE,
                success: Color32::from_rgb(48, 209, 88),
                warning: Color32::from_rgb(255, 214, 10),
                danger: Color32::from_rgb(255, 69, 58),
                board_hidden: Color32::from_rgb(51, 57, 69),
                board_revealed: Color32::from_rgb(25, 28, 35),
                grid: Color32::from_rgb(24, 27, 34),
            },
            Appearance::Light => Self {
                dark_mode: false,
                window: Color32::from_rgb(245, 245, 247),
                panel: Color32::from_rgb(250, 250, 252),
                card: Color32::WHITE,
                inset: Color32::from_rgb(242, 242, 247),
                hover: Color32::from_rgb(229, 233, 240),
                border: Color32::from_rgb(214, 217, 224),
                text: Color32::from_rgb(29, 29, 31),
                muted: Color32::from_rgb(110, 110, 115),
                accent: Color32::from_rgb(0, 122, 255),
                accent_text: Color32::BLACK,
                success: Color32::from_rgb(36, 138, 61),
                warning: Color32::from_rgb(178, 80, 0),
                danger: Color32::from_rgb(215, 0, 21),
                board_hidden: Color32::from_rgb(214, 220, 231),
                board_revealed: Color32::from_rgb(248, 249, 252),
                grid: Color32::from_rgb(190, 198, 211),
            },
        }
    }
}

pub fn apply(context: &Context, appearance: Appearance) {
    let palette = Palette::for_appearance(appearance);
    let mut visuals = if palette.dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = palette.dark_mode;
    visuals.override_text_color = Some(palette.text);
    visuals.hyperlink_color = palette.accent;
    visuals.faint_bg_color = palette.inset;
    visuals.extreme_bg_color = palette.inset;
    visuals.code_bg_color = palette.inset;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.danger;
    visuals.panel_fill = palette.panel;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0_f32, palette.border);
    visuals.window_corner_radius = CornerRadius::same(18);
    visuals.menu_corner_radius = CornerRadius::same(12);
    visuals.selection.bg_fill = palette.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, palette.accent_text);

    visuals.widgets.noninteractive = egui::style::WidgetVisuals {
        bg_fill: palette.card,
        weak_bg_fill: palette.card,
        bg_stroke: Stroke::new(1.0_f32, palette.border),
        fg_stroke: Stroke::new(1.0_f32, palette.text),
        corner_radius: CornerRadius::same(12),
        expansion: 0.0,
    };
    visuals.widgets.inactive = egui::style::WidgetVisuals {
        bg_fill: palette.card,
        weak_bg_fill: palette.card,
        bg_stroke: Stroke::new(1.0_f32, palette.border),
        fg_stroke: Stroke::new(1.0_f32, palette.text),
        corner_radius: CornerRadius::same(10),
        expansion: 0.0,
    };
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        bg_fill: palette.hover,
        weak_bg_fill: palette.hover,
        bg_stroke: Stroke::new(1.0_f32, palette.accent),
        fg_stroke: Stroke::new(1.0_f32, palette.text),
        corner_radius: CornerRadius::same(10),
        expansion: 1.0,
    };
    visuals.widgets.active = egui::style::WidgetVisuals {
        bg_fill: palette.accent,
        weak_bg_fill: palette.accent,
        bg_stroke: Stroke::new(1.0_f32, palette.accent),
        fg_stroke: Stroke::new(1.0_f32, palette.accent_text),
        corner_radius: CornerRadius::same(10),
        expansion: 1.0,
    };
    visuals.widgets.open = egui::style::WidgetVisuals {
        bg_fill: palette.hover,
        weak_bg_fill: palette.hover,
        bg_stroke: Stroke::new(1.0_f32, palette.accent),
        fg_stroke: Stroke::new(1.0_f32, palette.text),
        corner_radius: CornerRadius::same(10),
        expansion: 0.0,
    };

    let mut style = (*context.style()).clone();
    style.visuals = visuals;
    style.animation_time = 0.12;
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.interact_size = Vec2::new(40.0, 34.0);
    style.spacing.window_margin = Margin::same(20);
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(27.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(15.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.5));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.5));
    context.set_style(style);
}

pub fn palette(context: &Context) -> Palette {
    Palette::for_appearance(if context.style().visuals.dark_mode {
        Appearance::Dark
    } else {
        Appearance::Light
    })
}

pub fn central_frame(context: &Context) -> Frame {
    Frame::new()
        .fill(palette(context).window)
        .inner_margin(Margin::symmetric(24, 20))
}

pub fn toolbar_frame(context: &Context) -> Frame {
    let palette = palette(context);
    Frame::new()
        .fill(palette.panel)
        .inner_margin(Margin::symmetric(22, 10))
}

pub fn panel_frame(context: &Context) -> Frame {
    let palette = palette(context);
    Frame::new()
        .fill(palette.panel)
        .inner_margin(Margin::symmetric(18, 16))
}

pub fn card(context: &Context) -> Frame {
    let palette = palette(context);
    Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
        .outer_margin(Margin::symmetric(0, 6))
}

pub fn inset_card(context: &Context) -> Frame {
    Frame::new()
        .fill(palette(context).inset)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
}

pub fn primary_button(context: &Context, text: impl Into<String>) -> Button<'static> {
    let palette = palette(context);
    Button::new(
        RichText::new(text.into())
            .color(palette.accent_text)
            .strong(),
    )
    .fill(palette.accent)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(10))
}

pub fn accent_button(context: &Context, text: impl Into<String>) -> Button<'static> {
    primary_button(context, text)
}

pub fn pill(ui: &mut Ui, text: impl Into<String>, color: Color32) -> Response {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 24);
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).strong().color(color));
        })
        .response
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(15.0).strong());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_toggle_is_reversible() {
        assert_eq!(Appearance::Dark.toggled(), Appearance::Light);
        assert_eq!(Appearance::Dark.toggled().toggled(), Appearance::Dark);
    }

    #[test]
    fn applying_an_appearance_updates_egui_visuals() {
        let context = Context::default();
        apply(&context, Appearance::Dark);
        assert!(context.style().visuals.dark_mode);
        assert_eq!(palette(&context).window, Color32::from_rgb(15, 17, 21));
        assert_eq!(
            context.style().visuals.window_corner_radius,
            CornerRadius::same(18)
        );

        apply(&context, Appearance::Light);
        assert!(!context.style().visuals.dark_mode);
        assert_eq!(palette(&context).card, Color32::WHITE);
    }

    #[test]
    fn each_appearance_has_a_distinct_palette() {
        let dark = Palette::for_appearance(Appearance::Dark);
        let light = Palette::for_appearance(Appearance::Light);
        assert_ne!(dark.window, light.window);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.accent_text, light.accent_text);
        assert_eq!(dark.accent, Color32::from_rgb(10, 132, 255));
        assert_eq!(light.accent, Color32::from_rgb(0, 122, 255));
    }

    #[test]
    fn light_theme_text_contrasts_with_surfaces_and_accent_controls() {
        let context = Context::default();
        apply(&context, Appearance::Light);
        let palette = palette(&context);
        let style = context.style();
        let visuals = &style.visuals;

        assert_eq!(palette.accent_text, Color32::BLACK);
        assert_eq!(visuals.override_text_color, Some(palette.text));
        assert_eq!(visuals.widgets.active.fg_stroke.color, palette.accent_text);
        assert_eq!(visuals.selection.stroke.color, palette.accent_text);
        for widget in [
            &visuals.widgets.noninteractive,
            &visuals.widgets.inactive,
            &visuals.widgets.hovered,
            &visuals.widgets.open,
        ] {
            assert_eq!(widget.fg_stroke.color, palette.text);
        }

        for background in [
            palette.window,
            palette.panel,
            palette.card,
            palette.inset,
            palette.hover,
            palette.board_revealed,
        ] {
            assert!(
                contrast_ratio(palette.text, background) >= 4.5,
                "ordinary text lacks contrast on {background:?}"
            );
        }
        assert!(contrast_ratio(palette.muted, palette.card) >= 4.5);
        assert!(contrast_ratio(palette.accent_text, palette.accent) >= 4.5);
    }

    fn contrast_ratio(left: Color32, right: Color32) -> f32 {
        let left = relative_luminance(left);
        let right = relative_luminance(right);
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }

    fn relative_luminance(color: Color32) -> f32 {
        fn channel(value: u8) -> f32 {
            let value = f32::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }

        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }
}
