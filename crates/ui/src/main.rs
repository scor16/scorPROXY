//! Binaire de l'interface : fenêtre native egui, même moteur que la CLI et le canal.
//!
//! ```text
//! cargo run -p scorproxy-ui
//! ```

use std::sync::Arc;

use scorproxy_core::settings::Settings;
use scorproxy_engine::AppState;

fn main() -> eframe::Result<()> {
    let state = AppState::new(Settings::from_env());
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("scorPROXY")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "scorPROXY",
        options,
        Box::new(move |_cc| Ok(Box::new(scorproxy_ui::App::new(Arc::clone(&state))))),
    )
}
