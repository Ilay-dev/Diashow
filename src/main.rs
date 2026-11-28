#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod media;
mod theme;

use app::DiashowApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Diashow — Steuerung")
            .with_inner_size([780.0, 620.0])
            .with_min_inner_size([460.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Diashow",
        native_options,
        Box::new(|cc| Ok(Box::new(DiashowApp::new(cc)))),
    )
}
