//! Binaire de l'interface : fenêtre native egui, même moteur que la CLI et le canal.
//!
//! ```text
//! cargo run -p scorproxy-ui
//! ```

use std::sync::Arc;

use scorproxy_core::settings::Settings;
use scorproxy_engine::AppState;

/// Position de la fenêtre demandée par `SCORPROXY_POSITION=x,y` (points globaux).
fn position() -> Option<(f32, f32)> {
    let raw = std::env::var("SCORPROXY_POSITION").ok()?;
    let (x, y) = raw.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn main() -> eframe::Result<()> {
    let state = AppState::new(Settings::from_env());
    // Position imposée par `SCORPROXY_POSITION=x,y` (écran secondaire) : la fenêtre ne doit
    // pas s'ouvrir sur l'écran de travail de l'opérateur.
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("scorPROXY")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([960.0, 640.0]);
    if let Some((x, y)) = position() {
        viewport = viewport.with_position([x, y]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "scorPROXY",
        options,
        Box::new(move |_cc| Ok(Box::new(scorproxy_ui::App::new(Arc::clone(&state))))),
    )
}
