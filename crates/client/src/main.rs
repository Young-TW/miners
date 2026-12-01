use eframe::egui;
use miners_client::MinersApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Miners — Multiplayer Minesweeper")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([860.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Miners",
        options,
        Box::new(|context| Ok(Box::new(MinersApp::new(context)))),
    )
}
