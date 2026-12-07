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

/// Modes de lancement : fenêtre seule, avec le canal de contrôle, ou la démonstration du
/// parcours de bout en bout.
#[derive(Clone)]
enum Mode {
    Window,
    WithControl(std::net::SocketAddr),
    /// `--demo` : rejoue le parcours dans la fenêtre, à la cadence d'une étape par pause.
    Demo {
        control: Option<std::net::SocketAddr>,
    },
}

fn main() -> eframe::Result<()> {
    let state = AppState::new(Settings::from_env());
    // `scorproxy-ui --control 127.0.0.1:7981` : la fenêtre sert aussi le canal, pour être
    // inspectée et pilotée de l'extérieur (tests, CLI).
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match args.first().map(String::as_str) {
        Some("--demo") => {
            // `--demo --control 127.0.0.1:7981` : parcours visible et canal ouvert.
            let control = args
                .windows(2)
                .find(|pair| pair[0] == "--control")
                .and_then(|pair| pair[1].parse().ok());
            Mode::Demo { control }
        }
        Some("--control") => {
            let addr = std::env::args()
                .nth(2)
                .and_then(|value| value.parse().ok())
                .unwrap_or_else(|| "127.0.0.1:7981".parse().expect("adresse du canal"));
            Mode::WithControl(addr)
        }
        _ => Mode::Window,
    };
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
    let control = match &mode {
        Mode::WithControl(addr) => Some(*addr),
        Mode::Demo { control } => *control,
        Mode::Window => None,
    };
    if let Some(addr) = control {
        let key = Settings::from_env()
            .ca_dir
            .parent()
            .map(|dir| dir.join("control-key"))
            .unwrap_or_else(|| "control-key".into());
        let token = scorproxy_control::Token::load_or_create(&key).expect("jeton du canal");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime du canal");
        let server = runtime
            .block_on(scorproxy_control::serve(addr, Arc::clone(&state), token))
            .expect("canal de contrôle");
        eprintln!("canal de contrôle : {}", server.addr);
        std::mem::forget(server);
        std::mem::forget(runtime);
    }
    if matches!(mode, Mode::Demo { .. }) {
        // Flux de démonstration avant la première image : le parcours part d'un journal
        // rempli, comme après une session de capture, et sans onglets d'une session passée.
        state.start_fresh();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de la démonstration");
        let _ = runtime.block_on(scorproxy_engine::execute(
            &state,
            "demo.seed",
            &serde_json::Value::Null,
        ));
        return eframe::run_native(
            "scorPROXY · démonstration",
            options,
            Box::new(move |_cc| {
                Ok(Box::new(scorproxy_ui::demo::Demo::new(
                    scorproxy_ui::App::new(Arc::clone(&state)),
                )))
            }),
        );
    }
    eframe::run_native(
        "scorPROXY",
        options,
        Box::new(move |_cc| Ok(Box::new(scorproxy_ui::App::new(Arc::clone(&state))))),
    )
}
