mod app;
mod icons;
mod lint;
mod node;
mod nth_embed;
mod process;
mod scaffold;
mod settings;
mod templates;
mod terminal;
mod theme;
mod ui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("IDE ide")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "IDE ide",
        options,
        Box::new(|cc| Ok(Box::new(app::IdeApp::new(cc)))),
    )
}
