//! Outils du parcours de bout en bout : rendu de l'interface hors écran avec un vrai
//! pointeur simulé, clics aux positions relevées et lecture de la vue publiée.

#![allow(dead_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use scorproxy_core::settings::Settings;
use scorproxy_engine::{AppState, execute};

/// Entrée d'une image : taille de fenêtre, horodatage et événements de la passe.
pub fn raw(size: Vec2) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    }
}

/// Appui ou relâchement du pointeur à une position, après un déplacement.
pub fn press(input: &mut RawInput, at: Pos2, button: PointerButton, pressed: bool) {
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
static CLOCK: AtomicU64 = AtomicU64::new(1);

/// L'application rendue dans un contexte egui local, image par image.
pub struct Frame {
    ctx: egui::Context,
    app: scorproxy_ui::App,
    size: Vec2,
}

impl Frame {
    /// Taille de la fenêtre simulée.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Application pour lire les cibles relevées.
    pub fn app(&self) -> &scorproxy_ui::App {
        &self.app
    }
}

impl Frame {
    pub fn new(app: scorproxy_ui::App, size: Vec2) -> Self {
        Self {
            ctx: egui::Context::default(),
            app,
            size,
        }
    }

    /// Rend une image, puis attend le retour des commandes lancées dans les fils : sans
    /// nouvelle image à l'écran, c'est cette attente qui fait avancer l'état.
    pub fn run(&mut self, input: RawInput) {
        self.render(input);
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            if self.app.busy() {
                break;
            }
        }
        self.render(raw(self.size));
    }

    pub fn render(&mut self, input: RawInput) {
        let mut input = input;
        let tick = CLOCK.fetch_add(1, Ordering::Relaxed);
        input.time = Some(tick as f64 * 0.05);
        input.predicted_dt = 0.05;
        let app = &mut self.app;
        let mut frame = eframe::Frame::_new_kittest();
        let mut output = self.ctx.run_ui(input, |ui| {
            eframe::App::ui(app, ui, &mut frame);
        });
        // Aucun moteur de rendu ici : les textures demandées par la première image doivent
        // être consommées, sinon egui refuse de les abandonner.
        output.textures_delta.clear();
    }

    /// Clic à une position : appui puis relâchement sur deux images, comme une souris.
    pub fn click(&mut self, at: Pos2) {
        let size = self.size;
        let mut down = raw(size);
        press(&mut down, at, PointerButton::Primary, true);
        self.render(down);
        let mut up = raw(size);
        press(&mut up, at, PointerButton::Primary, false);
        self.run(up);
    }

    pub fn view(&self, state: &Arc<AppState>) -> serde_json::Value {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime
            .block_on(execute(state, "ui.inspect", &serde_json::Value::Null))
            .expect("vue publiée")
    }
}

/// Parcours complet : chaque étape reproduit ce que fait l'opérateur à la main.
pub fn parcours() {
    let state = AppState::new(Settings::from_env());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime
        .block_on(execute(&state, "demo.seed", &serde_json::Value::Null))
        .expect("flux de démonstration");

    let size = Vec2::new(1440.0, 900.0);
    let mut frame = Frame::new(scorproxy_ui::App::new(Arc::clone(&state)), size);

    // Première image : l'interface rend le journal.
    frame.render(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "traffic", "panneau de départ");
    assert_eq!(
        view["flows"].as_array().map(Vec::len),
        Some(3),
        "trois flux"
    );

    // Clic sur la rangée POST /form, à la position relevée à l'image : l'inspecteur doit
    // afficher la requête et la réponse de ce flux.
    let row = frame.app().hits.flow(2).expect("rangée du flux 2 relevée");
    frame.click(row.center());
    let view = frame.view(&state);
    assert_eq!(
        view["selected"], 2,
        "le clic sélectionne POST /form : {view}"
    );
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
    let view = frame.view(&state);
    assert_eq!(view["panel"], "replay", "le replay ramène sur Replay");
    assert_eq!(view["active_tab"], 2, "onglet du flux actif");
    assert!(
        view["tabs"]
            .as_array()
            .is_some_and(|tabs| tabs.iter().any(|tab| tab["flow"] == 2)),
        "onglet ouvert : {view}"
    );

    // Un autre clic dans le journal, après le détour par le replay : la sélection suit
    // toujours une rangée différente. Retour sur Traffic par le registre, puis une image
    // pour que le journal soit rendu et ses rangées relevées.
    runtime
        .block_on(execute(
            &state,
            "ui.panel",
            &serde_json::json!({ "panel": "traffic" }),
        ))
        .expect("retour");
    frame.render(raw(size));
    let view = frame.view(&state);
    assert_eq!(view["panel"], "traffic", "retour sur Traffic : {view}");
    let row = frame.app().hits.flow(1).expect("rangée du flux 1");
    frame.click(row.center());
    let view = frame.view(&state);
    assert_eq!(view["selected"].as_u64(), Some(1), "second clic : {view}");
    assert!(
        view["inspector"]["request_first_line"]
            .as_str()
            .is_some_and(|line| line.contains("GET /json")),
        "l'inspecteur suit le second clic : {view}"
    );
    // replay.draft pendant que l'interface affiche Traffic : une nouvelle image suffit, sans
    // attendre de clic ni de mouvement de souris.
    runtime
        .block_on(execute(
            &state,
            "replay.draft",
            &serde_json::json!({ "id": 2 }),
        ))
        .expect("brouillon du flux 2");
    frame.render(raw(size));
    let view = frame.view(&state);
    assert_eq!(
        view["active_tab"], 2,
        "le brouillon demandé devient l'onglet actif : {view}"
    );

    // Clic sur l'onglet de replay : il redevient actif et le panneau reste sur Replay.
    runtime
        .block_on(execute(
            &state,
            "replay.draft",
            &serde_json::json!({ "id": 1 }),
        ))
        .expect("second brouillon");
    frame.render(raw(size));
    let tab = frame.app().hits.tab(2).expect("onglet du flux 2 relevé");
    frame.click(tab.center());
    let view = frame.view(&state);
    assert_eq!(
        view["panel"], "replay",
        "le clic sur un onglet garde Replay"
    );
    assert_eq!(
        view["active_tab"], 2,
        "l'onglet cliqué devient actif : {view}"
    );
}
