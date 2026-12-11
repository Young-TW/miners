mod app;
mod board;
mod theme;

use gpui::{
    px, size, App, AppContext, Bounds, QuitMode, TaskExt, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;

use crate::app::MinersView;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1180.0), px(800.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(MinersView::new);
                    focus_root(window, cx, &view);
                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

fn focus_root(window: &mut Window, cx: &mut App, view: &gpui::Entity<MinersView>) {
    let focus = view.read(cx).focus_handle().clone();
    window.focus(&focus, cx);
}
