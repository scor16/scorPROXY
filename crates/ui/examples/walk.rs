//! Parcours de bout en bout, hors écran et sans souris : l'interface est rendue dans un
//! contexte egui avec un vrai pointeur simulé, et chaque étape vérifie la vue publiée.
//!
//! ```text
//! cargo run -p scorproxy-ui --example walk
//! ```
//!
//! Étapes : trois flux arrivent ; `ui.select` replie l'inspecteur sur un flux ; le replay
//! ouvre un onglet et ramène sur le panneau Replay ; un vrai clic sur la rangée la plus
//! récente sélectionne ce flux et remplit l'inspecteur ; un vrai clic sur un onglet le
//! réactive. Code de sortie non nul si une étape échoue.

use std::sync::Arc;

use eframe::egui::{self, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use eframe::egui::Event;
use scorproxy_core::settings::Settings;
use scorproxy_engine::{AppState, execute};

/// Entrée d'une image : taille de fenêtre, horodatage et événements de la passe.
fn raw(size: Vec2) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    }
}

/// Appui ou relâchement du pointeur à une position, après un déplacement.
fn press(input: &mut RawInput, at: Pos2, button: PointerButton, pressed: bool) {
    input.events.push(Event::PointerMoved(at));
    input.events.push(Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

/// Horloge simulée : deux images ne partagent pas le même instant, et la souris doit voir
/// un appui puis un relâchement sur deux images distinctes pour former un clic.
static CLOCK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// L'application rendue dans un contexte egui local, image par image.
struct Frame {
    ctx: egui::Context,
    app: scorproxy_ui::App,
}

impl Frame {
    fn new(app: scorproxy_ui::App) -> Self {
        Self {
            ctx: egui::Context::default(),
            app,
        }
    }

    fn run(&mut self, input: RawInput) {
        let mut input = input;
        let tick = CLOCK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        input.time = Some(tick as f64 * 0.05);
        input.predicted_dt = 0.05;
        let app = &mut self.app;
        let _ = self.ctx.run(input, |ctx| {
            let mut frame = eframe::Frame::_new_kittest();
            eframe::App::update(app, ctx, &mut frame);
        });
    }

    fn view(&self, state: &Arc<AppState>) -> serde_json::Value {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime
            .block_on(execute(state, "ui.inspect", &serde_json::Value::Null))
            .expect("vue publiée")
    }
}

fn main() {
    let state = AppState::new(Settings::from_env());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime
        .block_on(execute(&state, "demo.seed", &serde_json::Value::Null))
        .expect("flux de démonstration");

    let size = Vec2::new(1440.0, 900.0);
    let mut frame = Frame::new(scorproxy_ui::App::new(Arc::clone(&state)));

    // Première image : l'interface rend le journal.
    frame.run(raw(size));
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "traffic", "panneau de départ");
    assert_eq!(view["flows"].as_array().map(Vec::len), Some(3), "trois flux");

    // Sélection par le registre (même commande que le clic) : l'inspecteur doit afficher
    // la requête et la réponse du flux.
    runtime
        .block_on(execute(
            &state,
            "ui.select",
            &serde_json::json!({ "id": 2 }),
        ))
        .expect("sélection");
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["selected"], 2, "flux sélectionné");
    let inspector = &view["inspector"];
    assert!(
        inspector["request_first_line"]
            .as_str()
            .is_some_and(|line| line.contains("POST /form")),
        "l'inspecteur affiche la requête du flux : {inspector}"
    );
    assert!(
        inspector["response_first_line"].as_str().is_some(),
        "l'inspecteur affiche la réponse du flux : {inspector}"
    );

    // Replay : le brouillon du flux ouvre un onglet et ramène sur Replay.
    runtime
        .block_on(execute(
            &state,
            "replay.draft",
            &serde_json::json!({ "id": 2 }),
        ))
        .expect("brouillon");
    frame.run(raw(size));
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "replay", "le replay ramène sur Replay");
    assert_eq!(view["active_tab"], 2, "onglet du flux actif");
    assert!(
        view["tabs"]
            .as_array()
            .is_some_and(|tabs| tabs.iter().any(|tab| tab["flow"] == 2)),
        "onglet ouvert : {view}"
    );

    // Clic simulé sur la rangée la plus récente du journal, à sa vraie position : un appui
    // et un relâchement sur deux images, comme une souris. L'inspecteur doit suivre.
    runtime
        .block_on(execute(
            &state,
            "ui.panel",
            &serde_json::json!({ "panel": "traffic" }),
        ))
        .expect("retour");
    frame.run(raw(size));
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "traffic", "retour sur Traffic");
    let newest = view["flows"]
        .as_array()
        .and_then(|flows| flows.first())
        .and_then(|flow| flow["id"].as_u64())
        .expect("premier flux");
    let rect = frame
        .app
        .hits
        .flow(newest)
        .expect("rangée du flux en tête relevée");
    let target = rect.center();
    let mut down = raw(size);
    press(&mut down, target, PointerButton::Primary, true);
    frame.run(down);
    let mut up = raw(size);
    press(&mut up, target, PointerButton::Primary, false);
    frame.run(up);
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(
        view["selected"].as_u64(),
        Some(newest),
        "le clic sélectionne la rangée sous le pointeur ({target:?}) : {view}"
    );
    assert!(
        view["inspector"]["request_first_line"].as_str().is_some(),
        "l'inspecteur affiche la requête après le clic : {view}"
    );

    // Clic sur l'onglet de replay : il redevient actif et le panneau reste sur Replay.
    runtime
        .block_on(execute(
            &state,
            "replay.draft",
            &serde_json::json!({ "id": 1 }),
        ))
        .expect("second brouillon");
    frame.run(raw(size));
    frame.run(raw(size));
    let tab = frame
        .app
        .hits
        .tab(2)
        .expect("onglet du flux 2 relevé");
    let mut down = raw(size);
    press(&mut down, tab.center(), PointerButton::Primary, true);
    frame.run(down);
    let mut up = raw(size);
    press(&mut up, tab.center(), PointerButton::Primary, false);
    frame.run(up);
    frame.run(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "replay", "le clic sur un onglet garde Replay");
    assert_eq!(view["active_tab"], 2, "l'onglet cliqué devient actif : {view}");

    println!("✓ parcours : trafic → inspecteur → replay");
}
