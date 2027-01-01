#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod io;
mod project;
mod renderer;
mod theme;

use app::CertGenApp;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("cert-gen — 證書批次產生器")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "cert-gen",
        options,
        Box::new(|cc| Ok(Box::new(CertGenApp::new(cc)))),
    )
}
