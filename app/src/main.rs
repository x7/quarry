#![windows_subsystem = "windows"]

mod app;
mod bridge;
mod editor;
mod export;
mod grid;
mod home;
mod palette;
mod query;
mod sidebar;
mod store;
mod table;
mod theme;
mod widgets;

use quarry_core::Kind;

pub fn value_pretty(v: &str, kind: Kind) -> String {
    match kind {
        Kind::Json => quarry_core::value::pretty_json(v).unwrap_or_else(|| v.to_string()),
        _ => v.to_string(),
    }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Quarry").with_app_id("quarry").with_inner_size([1360.0, 860.0]).with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native("Quarry", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
