//! Application : shell, navigation, abonnement aux événements et exécution des actions.
//!
//! Le rendu ne modifie jamais l'état directement : un panel renvoie une `Action`, et
//! l'application lance la commande du registre dans une tâche courte, puis redessine.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use scorproxy_core::capture::Journal;
use scorproxy_core::model::ReplayRequest;
use scorproxy_engine::{AppState, CommandId, execute};
use serde_json::Value;

use crate::panels::{self, Action, PanelData, ReplayTab};
use crate::theme;

/// Panneaux de l'application.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Traffic,
    Replay,
    Settings,
}

impl Panel {
    fn label(self) -> &'static str {
        match self {
            Panel::Traffic => "Traffic",
            Panel::Replay => "Replay",
            Panel::Settings => "Réglages",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Panel::Traffic => "traffic",
            Panel::Replay => "replay",
            Panel::Settings => "settings",
        }
    }

    /// Pictogramme du rail de navigation (glyphes monochromes, sans police d'icônes).
    fn glyph(self) -> &'static str {
        match self {
            // Lettres, pas de symboles : les polices par défaut d'egui n'ont pas les
            // pictogrammes, et un carré de substitution occupe une ligne entière.
            Panel::Traffic => "T",
            Panel::Replay => "R",
            Panel::Settings => "S",
        }
    }

    fn from_id(id: &str) -> Self {
        match id {
            "replay" => Panel::Replay,
            "settings" => Panel::Settings,
            _ => Panel::Traffic,
        }
    }
}

/// Chemin des onglets conservés (répertoire de données de l'application).
fn tabs_path() -> std::path::PathBuf {
    scorproxy_core::settings::Settings::from_env()
        .ca_dir
        .parent()
        .map(|dir| dir.join("replay-tabs.json"))
        .unwrap_or_else(|| std::path::PathBuf::from("replay-tabs.json"))
}

/// Contexte egui, partagé avec l'abonnement pour réveiller la boucle de rendu.
static REPAINT: std::sync::OnceLock<Mutex<Option<egui::Context>>> = std::sync::OnceLock::new();

fn repaint() -> &'static Mutex<Option<egui::Context>> {
    REPAINT.get_or_init(|| Mutex::new(None))
}

/// Zones cliquables relevées à la dernière image (journal et onglets de replay).
#[derive(Default, Clone)]
pub struct Hits {
    /// Rangées du journal : identifiant du flux et rectangle à l'écran.
    pub flows: Vec<(u64, egui::Rect)>,
    /// Barre d'onglets du replay : identifiant du flux et rectangle.
    pub tabs: Vec<(u64, egui::Rect)>,
    /// Bouton Replay de l'inspecteur, quand un flux est sélectionné.
    pub inspector_replay: Option<egui::Rect>,
}

impl Hits {
    /// Rangée du flux dans le journal.
    pub fn flow(&self, id: u64) -> Option<egui::Rect> {
        self.flows
            .iter()
            .find(|(flow, _)| *flow == id)
            .map(|(_, rect)| *rect)
    }

    /// Onglet du flux dans le replay.
    pub fn tab(&self, id: u64) -> Option<egui::Rect> {
        self.tabs
            .iter()
            .find(|(flow, _)| *flow == id)
            .map(|(_, rect)| *rect)
    }
}

/// Résultat d'une commande exécutée en arrière-plan, appliqué au tour suivant.
type Outcome = Arc<Mutex<Option<(Action, Result<Value, String>)>>>;

/// Fenêtre principale.
pub struct App {
    state: Arc<AppState>,
    data: Arc<Mutex<PanelData>>,
    panel: Panel,
    filter: String,
    /// Cartes des zones cliquables de la dernière image : journal (une par flux) et onglets
    /// du replay. Publiques pour le parcours de bout en bout (`examples/walk.rs`), qui clique
    /// à une vraie position sans souris.
    pub hits: Hits,
    /// Affichage des messages de replay : Pretty, Too pretty ou Raw.
    view_mode: panels::ViewMode,
    /// Proportion du volet de gauche (requête) dans l'inspecteur et dans le replay, réglée à
    /// la poignée. Gardée pour la session : préférence d'affichage, pas un état moteur. Par
    /// défaut la réponse garde la place du texte long : 35 % à la requête, 40 % dans le
    /// replay (dont l'éditeur est plus utile large).
    split_detail: f32,
    split_replay: f32,
    /// Texte du champ d'adresse d'écoute (Réglages), borné à la longueur du champ.
    listen_edit: String,
    /// Adresse affichée par le moteur dans la vue publiée : le champ ne se resynchronise
    /// que si elle change (une réécriture par image réinitialiserait le curseur).
    listen_shown: String,
    app_state: Value,
    /// Résultat d'une commande exécutée en arrière-plan (appliqué au tour suivant).
    outcome: Outcome,
    /// Trace des étapes (`SCORPROXY_TRACE`) : démonstration et diagnostic.
    trace: bool,
}

impl App {
    /// État moteur de l'application (captures, tests).
    pub fn state(&self) -> Arc<AppState> {
        self.state.clone()
    }

    /// Identifiants des flux présents, du plus ancien au plus récent (captures, tests).
    pub fn flow_ids(&self) -> Vec<u64> {
        self.state
            .journal
            .summaries()
            .iter()
            .map(|flow| flow.id)
            .collect()
    }

    /// Sélectionne le flux le plus récent (captures, tests).
    pub fn select_last(&self) {
        let last = self.data.lock().ok().and_then(|data| {
            data.flows
                .iter()
                .max_by_key(|flow| flow.id)
                .map(|flow| flow.id)
        });
        if let Some(id) = last {
            // Le résultat de `flows.get` est appliqué comme une sélection normale.
            let state = self.state.clone();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime
                && let Ok(result) = runtime.block_on(execute(
                    &state,
                    "ui.select",
                    &serde_json::json!({ "id": id }),
                ))
                && let Ok(mut outcome) = self.outcome.lock()
            {
                *outcome = Some((Action::SelectFlow(id), Ok(result)));
            }
        }
    }

    /// Journalise une étape du parcours quand `SCORPROXY_TRACE` est posé.
    pub fn trace_step(&self, message: &str) {
        if self.trace {
            eprintln!("scorPROXY · {message}");
        }
    }

    /// Envoie le brouillon de l'onglet actif et attend la réponse (démonstration).
    pub fn send_active(&mut self) {
        let tab = self.data.lock().ok().and_then(|data| {
            data.tabs
                .iter()
                .find(|tab| Some(tab.flow_id) == data.active_tab)
                .map(|tab| tab.flow_id)
        });
        let Some(id) = tab else { return };
        if let Ok(mut data) = self.data.lock()
            && let Some(tab) = data.tabs.iter_mut().find(|tab| tab.flow_id == id)
        {
            tab.busy = true;
        }
        self.act_for_demo(Action::SendReplay(id));
    }

    /// Exécute une action de l'interface et applique son résultat dans la même image : point
    /// d'entrée des démonstrations, qui doivent voir l'état à chaque pas. Une seule commande
    /// par action, la même que le canal de contrôle.
    pub fn act_for_demo(&mut self, action: Action) {
        let state = self.state.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let Ok(runtime) = runtime else { return };
        let result = match self.planned(&action) {
            Some((command, params)) => runtime.block_on(execute(&state, command, &params)),
            None => Ok(Value::Null),
        };
        self.settle(action, result);
    }

    /// Commande du registre et paramètres d'une action (hors envoi de rejeu, différé).
    fn planned(&self, action: &Action) -> Option<(CommandId, Value)> {
        Some(match action {
            // La sélection passe par `ui.select` : le moteur la garde, la fenêtre la relit.
            Action::SelectFlow(id) => ("ui.select", serde_json::json!({ "id": id })),
            Action::DeleteFlow(id) => ("flows.delete", serde_json::json!({ "id": id })),
            Action::ClearFlows => ("flows.clear", Value::Null),
            Action::StartProxy => ("proxy.start", Value::Null),
            Action::StopProxy => ("proxy.stop", Value::Null),
            Action::SetListen(listen) => ("proxy.listen", serde_json::json!({ "listen": listen })),
            Action::SetPanel(panel) => ("ui.panel", serde_json::json!({ "panel": panel })),
            Action::ReplayFlow(id) | Action::OpenReplay(id) => {
                ("replay.draft", serde_json::json!({ "id": id }))
            }
            Action::CloseTab(_) => return None,
            Action::SendReplay(id) => {
                // Brouillon de l'onglet, lu sous le verrou puis libéré avant de rendre le
                // plan : le tuple ne peut pas retenir l'emprunt.
                let text = self.data.lock().ok().and_then(|data| {
                    data.tabs
                        .iter()
                        .find(|tab| tab.flow_id == *id)
                        .map(|tab| tab.request.clone())
                })?;
                match panels::parse_request(&text) {
                    Ok(request) => ("replay.send", panels::replay_params(&request)),
                    Err(_) => return None,
                }
            }
        })
    }

    /// Ouvre directement un panneau (captures, tests) et, pour le replay, un onglet sur le
    /// flux indiqué.
    pub fn open_panel(app: &App, panel: &str) {
        let target = match panel {
            "replay" => Some(Panel::Replay),
            "settings" => Some(Panel::Settings),
            "traffic" => Some(Panel::Traffic),
            _ => None,
        };
        if let Some(target) = target
            && let Ok(mut slot) = app.outcome.lock()
        {
            *slot = Some((
                Action::SetPanel(target.id().to_string()),
                Ok(serde_json::Value::Null),
            ));
        }
    }

    /// Ouvre un onglet de replay sur un flux (captures, tests).
    pub fn open_replay(app: &App, flow_id: u64) {
        let state = app.state.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime
            && let Ok(result) = runtime.block_on(execute(
                &state,
                "replay.draft",
                &serde_json::json!({ "id": flow_id }),
            ))
            && let Ok(mut slot) = app.outcome.lock()
        {
            *slot = Some((Action::OpenReplay(flow_id), Ok(result)));
        }
    }

    /// Lit le journal du moteur et alimente le panneau Traffic : c'est le chemin qu'emprunte
    /// un flux injecté par `demo.seed` ou une capture arrivée pendant l'arrêt du panneau.
    pub fn sync_traffic(&self) {
        let flows = self.state.journal.summaries();
        if let Ok(mut data) = self.data.lock() {
            data.flows = flows;
        }
    }

    /// Ajoute à la fenêtre un onglet de rejeu demandé depuis le canal et l'active. Aucune
    /// action : l'onglet ne fait que refléter `replay.draft`, déjà exécuté par le canal.
    fn sync_tabs(state: &Arc<AppState>, data: &Arc<Mutex<PanelData>>) {
        let Ok(mut data) = data.lock() else { return };
        let flow_id = match state.active_replay.lock() {
            Ok(slot) => match *slot {
                Some(id) => id,
                None => return,
            },
            Err(_) => return,
        };
        if !data.tabs.iter().any(|tab| tab.flow_id == flow_id) {
            let title = state
                .journal
                .get(flow_id)
                .map(|record| format!("{} {}{}", record.method, record.host, record.target))
                .unwrap_or_else(|| format!("flux {flow_id}"));
            let draft = state
                .journal
                .get(flow_id)
                .map(|record| scorproxy_core::model::replay_from_record(&record))
                .unwrap_or(ReplayRequest {
                    method: "GET".into(),
                    url: String::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    insecure_tls: true,
                    line: None,
                });
            data.tabs.push(ReplayTab::new(flow_id, title, &draft));
        }
        data.active_tab = Some(flow_id);
    }

    /// Restaure les onglets de replay conservés dans les préférences.
    fn restore_tabs(state: &Arc<AppState>, data: &Arc<Mutex<PanelData>>) {
        // La démonstration et les essais repartent sans les onglets d'une session passée :
        // un onglet restauré garde son texte mais plus son flux, et ouvre sur un vide.
        if state.fresh_tabs.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let path = tabs_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(saved) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return;
        };
        let Some(items) = saved.get("tabs").and_then(|value| value.as_array()) else {
            return;
        };
        let Ok(mut data) = data.lock() else { return };
        for item in items {
            let flow_id = item.get("flow").and_then(|v| v.as_u64());
            let title = item.get("title").and_then(|v| v.as_str());
            let request = item.get("request").and_then(|v| v.as_str());
            if let (Some(flow_id), Some(title), Some(request)) = (flow_id, title, request) {
                let mut tab = ReplayTab::new(
                    flow_id,
                    title.to_string(),
                    &ReplayRequest {
                        method: "GET".into(),
                        url: String::new(),
                        headers: Vec::new(),
                        body: String::new(),
                        insecure_tls: true,
                        line: None,
                    },
                );
                tab.request = request.to_string();
                tab.line_cache = String::new();
                data.tabs.push(tab);
            }
        }
        data.active_tab = saved
            .get("active")
            .and_then(|v| v.as_u64())
            .or_else(|| data.tabs.first().map(|tab| tab.flow_id));
    }

    /// Enregistre les onglets de replay (brouillons édités compris).
    fn save_tabs(&self) {
        let Ok(data) = self.data.lock() else { return };
        let tabs: Vec<Value> = data
            .tabs
            .iter()
            .map(|tab| serde_json::json!({ "flow": tab.flow_id, "title": tab.title, "request": tab.request }))
            .collect();
        let value = serde_json::json!({ "tabs": tabs, "active": data.active_tab });
        let path = tabs_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, value.to_string());
    }

    /// Construit l'application autour d'un état moteur partagé (même instance que la CLI ou
    /// le canal de contrôle).
    pub fn new(state: Arc<AppState>) -> Self {
        let data = Arc::new(Mutex::new(PanelData::default()));
        subscribe(state.journal.clone(), data.clone());
        Self::restore_tabs(&state, &data);
        // Démarrage automatique : ouvrir l'application suffit pour capturer, comme dans
        // l'application Tauri. L'écoute est abandonnée si le port est pris, sans bloquer.
        let auto = state.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime {
                let _ = runtime.block_on(execute(&auto, "proxy.start", &Value::Null));
            }
        });
        // Le panneau actif appartient au moteur : l'interface repart de ce qu'il portait
        // (interface relancée, commande venue du canal pendant l'arrêt).
        let panel = state
            .panel
            .lock()
            .map(|panel| Panel::from_id(&panel))
            .unwrap_or(Panel::Traffic);
        let listen = state.listen_now();
        Self {
            state,
            data,
            panel,
            filter: String::new(),
            hits: Hits::default(),
            view_mode: panels::ViewMode::default(),
            split_detail: 0.35,
            split_replay: 0.4,
            listen_edit: listen.clone(),
            listen_shown: listen,
            app_state: Value::Null,
            outcome: Arc::new(Mutex::new(None)),
            trace: std::env::var_os("SCORPROXY_TRACE").is_some(),
        }
    }

    /// Une commande lancée par l'interface attend encore son résultat.
    pub fn busy(&self) -> bool {
        self.outcome
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    /// Prend le résultat de la demande précédente, s'il est arrivé.
    fn poll_outcome(&mut self) {
        if let Some((action, result)) = self.outcome.lock().ok().and_then(|mut slot| slot.take()) {
            self.settle(action, result);
        }
    }

    /// Lance une commande hors du fil de rendu ; le résultat est appliqué au tour suivant.
    fn dispatch(&self, action: Action, ctx: &egui::Context) {
        let state = self.state.clone();
        let outcome = self.outcome.clone();
        // La commande est décidée ici, dans le fil de rendu : elle ne lit que l'action.
        let plan = self.planned(&action);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(runtime) = runtime else { return };
            let (command, params) = match plan {
                Some(plan) => plan,
                // Envoi de rejeu : l'application relit le brouillon puis appelle
                // `replay.send` elle-même (voir `update`).
                None => ("app.state", Value::Null),
            };
            let result = if matches!(action, Action::SendReplay(_)) {
                Ok(Value::Null)
            } else {
                runtime.block_on(execute(&state, command, &params))
            };
            if let Ok(mut slot) = outcome.lock() {
                *slot = Some((action, result));
            }
            ctx.request_repaint();
        });
    }

    /// Applique le résultat d'une commande aux données affichées.
    fn settle(&mut self, action: Action, result: Result<Value, String>) {
        let touches_tabs = matches!(
            action,
            Action::OpenReplay(_) | Action::CloseTab(_) | Action::ReplayFlow(_)
        );
        match (action, result) {
            (Action::SetPanel(panel), _) => {
                self.panel = Panel::from_id(&panel);
            }
            (Action::SetListen(listen), Ok(_)) => {
                self.listen_edit = listen.clone();
                self.listen_shown = listen;
            }
            (Action::ReplayFlow(id), _) => {
                self.panel = Panel::Replay;
                let _ = id;
            }
            (Action::DeleteFlow(_) | Action::ClearFlows, _) => {
                self.select(None);
            }
            (Action::OpenReplay(id), Ok(value)) => {
                if let (Ok(request), Ok(mut data)) = (
                    serde_json::from_value::<ReplayRequest>(value),
                    self.data.lock(),
                ) {
                    if !data.tabs.iter().any(|tab| tab.flow_id == id) {
                        let title = request
                            .url
                            .split_once("://")
                            .map(|(_, rest)| rest.to_string())
                            .unwrap_or_else(|| request.url.clone());
                        data.tabs.push(ReplayTab::new(
                            id,
                            format!("{} {}", request.method, title),
                            &request,
                        ));
                    }
                    data.active_tab = Some(id);
                    self.panel = Panel::Replay;
                }
            }
            (Action::SendReplay(id), Ok(value)) => {
                let response =
                    serde_json::from_value::<scorproxy_core::model::ReplayResponse>(value).ok();
                if let (Some(response), Ok(mut data)) = (response, self.data.lock())
                    && let Some(tab) = data.tabs.iter_mut().find(|tab| tab.flow_id == id)
                {
                    tab.result = Some(response);
                    tab.error = None;
                    tab.busy = false;
                }
            }
            (Action::SendReplay(id), Err(error)) => {
                if let Ok(mut data) = self.data.lock() {
                    match data.tabs.iter_mut().find(|tab| tab.flow_id == id) {
                        Some(tab) => {
                            tab.error = Some(error);
                            tab.busy = false;
                        }
                        // Envoi venu d'ailleurs que la fenêtre (canal, scénario) : l'erreur
                        // s'affiche dans le panneau plutôt que de disparaître.
                        None => data.toast = Some((error, true)),
                    }
                }
            }
            (Action::CloseTab(id), _) => {
                if let Ok(mut data) = self.data.lock() {
                    data.tabs.retain(|tab| tab.flow_id != id);
                    data.active_tab = data.tabs.first().map(|tab| tab.flow_id);
                }
            }
            (_, Err(error)) => {
                if let Ok(mut data) = self.data.lock() {
                    data.toast = Some((error, true));
                }
            }
            _ => {}
        }
        if touches_tabs {
            self.save_tabs();
        }
    }

    /// Publie la vue texte (`ui.inspect`) : l'interface se laisse inspecter sans capture.
    fn publish_view(&mut self) {
        let flows = self.state.journal.summaries();
        let Ok(mut data) = self.data.lock() else {
            return;
        };
        data.flows = flows;
        let selected = self.selected();
        let detail = selected.and_then(|id| self.state.journal.get(id));
        let view = panels::describe_view(
            &data,
            self.panel.id(),
            selected,
            &self.filter,
            detail.as_ref(),
        );
        drop(data);
        let state = self.state.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let _ = runtime.block_on(execute(
                &state,
                "ui.publish",
                &serde_json::json!({ "view": view }),
            ));
        }
    }

    /// Relit le journal du moteur (Traffic) et abandonne une sélection disparue.
    fn read_traffic(&mut self) {
        self.sync_traffic();
        let flows = match self.data.lock() {
            Ok(data) => data.flows.clone(),
            Err(_) => return,
        };
        if let Some(id) = self.selected()
            && !flows.iter().any(|flow| flow.id == id)
        {
            self.select(None);
        }
    }

    /// Flux sélectionné, lu dans le moteur : le clic et `ui.select` écrivent le même champ.
    fn selected(&self) -> Option<u64> {
        self.state
            .selection
            .lock()
            .ok()
            .and_then(|slot| *slot)
            .filter(|id| self.state.journal.get(*id).is_some())
    }

    /// Change la sélection par la commande du registre, jamais en direct.
    fn select(&self, id: Option<u64>) {
        let state = self.state.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let _ = runtime.block_on(execute(
                &state,
                "ui.select",
                &serde_json::json!({ "id": id }),
            ));
        }
    }

    /// Rafraîchit l'état du moteur (proxy, compteurs).
    fn read_state(&mut self) {
        let state = self.state.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Some(value) = runtime.ok().and_then(|runtime| {
            runtime
                .block_on(execute(&state, "app.state", &Value::Null))
                .ok()
        }) {
            self.app_state = value;
        }
    }
}

/// S'abonne au journal et alimente les panels à chaque événement.
fn subscribe(journal: Journal, data: Arc<Mutex<PanelData>>) {
    // Le panneau Traffic et l'inspecteur lisent le journal directement à chaque image.
    // L'abonnement ne sert qu'à réveiller la fenêtre et à oublier un détail vidé avec le
    // journal.
    let repaint = repaint();
    let mut events = journal.subscribe();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let Ok(runtime) = runtime else { return };
        runtime.block_on(async move {
            loop {
                match events.recv().await {
                    Ok(event) => {
                        if matches!(event, scorproxy_core::capture::Event::FlowsCleared)
                            && let Ok(mut guard) = data.lock()
                        {
                            guard.detail = None;
                        }
                        if let Some(ctx) = repaint.lock().ok().and_then(|slot| slot.clone()) {
                            ctx.request_repaint();
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    });
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_tabs();
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        if let Ok(mut slot) = repaint().lock()
            && slot.is_none()
        {
            *slot = Some(ctx.clone());
            // Une commande venue du canal doit redessiner la fenêtre sans attendre un
            // mouvement de souris. Le brouillon étant demandé par le canal, il n'a pas
            // transité par un clic : la fenêtre reprend l'onglet actif du moteur.
            let wake_ctx = ctx.clone();
            let wake_state = Arc::clone(&self.state);
            let wake_data = Arc::clone(&self.data);
            self.state.on_wake(move || {
                App::sync_tabs(&wake_state, &wake_data);
                wake_ctx.request_repaint();
            });
        }
        // Les actions demandées s'exécutent dans un fil (le registre ne bloque pas le
        // rendu), mais le test hors écran rend une image : sans runtime, le résultat ne
        // reviendrait jamais. On attend donc le résultat de la demande précédente avant de
        // rendre, une image de retard au plus. Sur une vraie fenêtre, le réveil du fil rend
        // l'attente invisible.
        self.poll_outcome();
        self.read_state();
        // Le panneau actif vit dans le moteur (`ui.panel`) : une commande venue du canal le
        // change, et l'interface doit suivre à l'image suivante.
        if let Some(panel) = self.app_state["panel"].as_str() {
            let panel = Panel::from_id(panel);
            if panel != self.panel {
                self.panel = panel;
                if panel == Panel::Traffic {
                    self.read_traffic();
                } else if panel == Panel::Replay {
                    Self::sync_tabs(&self.state, &self.data);
                }
            }
        }
        let default_listen = self.state.listen_now();
        if default_listen != self.listen_shown {
            self.listen_shown = default_listen.clone();
            if !ctx.egui_wants_keyboard_input() {
                self.listen_edit = default_listen.clone();
            }
        }
        let theme = theme::DARK;
        theme::apply(ctx, &theme);
        let mut requested: Option<Action> = None;

        let running = self.app_state["proxy"]["running"]
            .as_bool()
            .unwrap_or(false);
        let listen = self.app_state["proxy"]["listen"]
            .as_str()
            .unwrap_or("—")
            .to_string();
        // Rail de navigation à gauche : icône, libellé en micro-capitales, accent sur le
        // bord gauche du panneau actif.
        egui::Panel::left("rail")
            .exact_size(62.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme.raised))
            .show(root, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for panel in [Panel::Traffic, Panel::Replay, Panel::Settings] {
                    let on = self.panel == panel;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(62.0, 58.0), egui::Sense::click());
                    if on {
                        ui.painter().rect_filled(rect, 0.0, theme.bg);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                rect.left_top(),
                                egui::vec2(2.0, rect.height()),
                            ),
                            0.0,
                            theme.accent,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 0.0, theme.hover);
                    }
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    ui.painter().line_segment(
                        [rect.left_bottom(), rect.right_bottom()],
                        egui::Stroke::new(1.0, theme.stroke),
                    );
                    let glyph = panel.glyph();
                    ui.painter().text(
                        egui::pos2(rect.center().x, rect.top() + 22.0),
                        egui::Align2::CENTER_CENTER,
                        glyph,
                        egui::FontId::new(15.0, egui::FontFamily::Proportional),
                        if on { theme.text } else { theme.text_muted },
                    );
                    ui.painter().text(
                        egui::pos2(rect.center().x, rect.bottom() - 15.0),
                        egui::Align2::CENTER_CENTER,
                        panel.label().to_uppercase(),
                        egui::FontId::new(8.5, egui::FontFamily::Monospace),
                        if on { theme.text } else { theme.text_muted },
                    );
                    if response.clicked() && !on {
                        self.panel = panel;
                        requested = Some(Action::SetPanel(panel.id().to_string()));
                    }
                }
            });
        // Barre de titre : nom, état de capture, puis proxy et compteurs à droite.
        egui::Panel::top("bar")
            .frame(
                egui::Frame::new()
                    .fill(theme.titlebar)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(root, |ui| {
                ui.set_height(40.0);
                ui.horizontal_centered(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("scorPROXY")
                            .font(egui::FontId::new(11.5, egui::FontFamily::Proportional))
                            .strong()
                            .color(theme.text)
                            .extra_letter_spacing(0.6),
                    );
                    theme::divider(ui, theme.stroke_strong);
                    theme::led(ui, if running { theme.ok } else { theme.text_faint });
                    ui.label(theme.label(if running {
                        "capture active"
                    } else {
                        "capture arrêtée"
                    }));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::button(
                            ui,
                            if running { "Arrêter" } else { "Démarrer" },
                            theme::ButtonKind::Ghost,
                            true,
                        )
                        .clicked()
                        {
                            requested = Some(if running {
                                Action::StopProxy
                            } else {
                                Action::StartProxy
                            });
                        }
                        ui.label(theme.label_weak(if running {
                            format!("Proxy {listen}")
                        } else {
                            format!("Proxy arrêté · {listen}")
                        }));
                        theme::led(ui, if running { theme.ok } else { theme.danger });
                        theme::divider(ui, theme.stroke_strong);
                        ui.label(theme.label_weak(format!(
                            "{} flux",
                            self.app_state["flows"].as_u64().unwrap_or(0)
                        )));
                    });
                });
            });
        let mut panel_action = None;
        match self.panel {
            Panel::Traffic => {
                // Journal en haut (toute la largeur), inspecteur en bas : même disposition
                // que l'application Tauri.
                // Le panneau lit le journal directement : un flux injecté hors interface
                // (`demo.seed`, capture arrivée pendant l'arrêt du panneau) s'affiche sans
                // attendre un événement.
                let mut flows = PanelData {
                    flows: self.state.journal.summaries(),
                    ..PanelData::default()
                };
                let mut hits = Hits::default();
                let selected = self.selected();
                let journal = self.state.journal.clone();
                let mut detail: Option<scorproxy_core::capture::Flow> = None;
                egui::CentralPanel::default().show(root, |ui| {
                    egui::Panel::bottom("inspector")
                        .resizable(true)
                        .default_size((ui.available_height() - 5.0) * 0.45)
                        .min_size(160.0)
                        .frame(
                            egui::Frame::new()
                                .fill(theme.bg)
                                .stroke(egui::Stroke::new(1.0, theme.stroke)),
                        )
                        .show(ui, |ui| {
                            if let Some(id) = selected
                                && let Some(record) = journal.get(id)
                            {
                                // Le détail vient du journal, pas d'un instantané : un flux
                                // cliqué pendant sa réception se complète à l'image suivante.
                                detail = Some(record.to_flow());
                            }
                            if let Some(action) = panels::inspector(
                                ui,
                                detail.as_ref(),
                                &mut self.split_detail,
                                &theme,
                            ) {
                                panel_action = Some(action);
                            }
                            self.hits.inspector_replay = panels::last_inspector_replay();
                        });
                    if let Some(action) =
                        panels::traffic(ui, &mut flows, &theme, selected, &mut self.filter)
                    {
                        panel_action = Some(action);
                    }
                    hits.flows = panels::last_flow_rows();
                });
                self.hits = hits;
            }
            Panel::Replay => {
                let mut data = match self.data.lock() {
                    Ok(data) => data,
                    Err(_) => return,
                };
                egui::CentralPanel::default().show(root, |ui| {
                    if let Some(action) = panels::replay(
                        ui,
                        &mut data,
                        &mut self.filter,
                        &mut self.split_replay,
                        &mut self.view_mode,
                        &theme,
                    ) {
                        panel_action = Some(action);
                    }
                });
                drop(data);
                self.hits = Hits {
                    tabs: panels::last_tab_rects(),
                    ..Hits::default()
                };
            }
            Panel::Settings => {
                let state = self.app_state.clone();
                egui::CentralPanel::default().show(root, |ui| {
                    if let Some(action) =
                        panels::settings(ui, &state, &mut self.listen_edit, &theme)
                    {
                        panel_action = Some(action);
                    }
                });
                self.hits = Hits::default();
            }
        }
        // Démonstration : le repère du pointeur simulé est dessiné à la position envoyée
        // avec les événements, qui ne passe pas par le pointeur système.
        if let Some(position) = ctx.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerMoved(position) => Some(*position),
                _ => None,
            })
        }) {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::unique("pointer-marker"),
            ));
            painter.circle_filled(position, 5.0, theme.accent);
            painter.circle_stroke(position, 8.0, egui::Stroke::new(1.0, theme.text_secondary));
        }
        // Raccourci ⌘R (Ctrl+R ailleurs) : ouvre la requête dans Replay. Le flux vient de
        // la sélection, sinon du plus récent. Ignoré pendant une saisie, sans quoi il
        // volerait la frappe d'un champ.
        if !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::R))
        {
            let flow = self
                .selected()
                .or_else(|| self.state.journal.summaries().last().map(|flow| flow.id));
            if let Some(id) = flow {
                requested = Some(Action::OpenReplay(id));
            }
        }
        if let Some(action) = panel_action {
            match &action {
                Action::SelectFlow(id) => self.select(Some(*id)),
                Action::SendReplay(id) => {
                    // Le brouillon édité est relu au moment de l'envoi.
                    let request = self
                        .data
                        .lock()
                        .ok()
                        .and_then(|data| {
                            data.tabs
                                .iter()
                                .find(|tab| tab.flow_id == *id)
                                .map(|tab| panels::parse_request(&tab.request))
                        })
                        .unwrap_or_else(|| Err("onglet introuvable".into()));
                    match request {
                        Ok(request) => {
                            let outcome = self.outcome.clone();
                            let state = self.state.clone();
                            let ctx2 = ctx.clone();
                            let id = *id;
                            std::thread::spawn(move || {
                                let runtime = tokio::runtime::Builder::new_current_thread()
                                    .enable_all()
                                    .build();
                                let result = match runtime {
                                    Ok(runtime) => runtime.block_on(execute(
                                        &state,
                                        "replay.send",
                                        &panels::replay_params(&request),
                                    )),
                                    Err(error) => Err(error.to_string()),
                                };
                                match result.and_then(|value| {
                                    serde_json::from_value::<scorproxy_core::model::ReplayResponse>(
                                        value,
                                    )
                                    .map_err(|e| e.to_string())
                                }) {
                                    Ok(response) => {
                                        if let Ok(mut slot) = outcome.lock() {
                                            *slot = Some((
                                                Action::SendReplay(id),
                                                Ok(serde_json::to_value(response)
                                                    .unwrap_or_default()),
                                            ));
                                        }
                                    }
                                    Err(error) => {
                                        if let Ok(mut slot) = outcome.lock() {
                                            *slot = Some((Action::SendReplay(id), Err(error)));
                                        }
                                    }
                                }
                                ctx2.request_repaint();
                            });
                        }
                        Err(error) => {
                            if let Ok(mut data) = self.data.lock() {
                                data.toast = Some((error, true));
                            }
                        }
                    }
                }
                _ => requested = Some(action),
            }
        }
        if let Some(action) = requested {
            self.dispatch(action, ctx);
        }
        self.publish_view();
        if ctx.input(|input| input.pointer.any_released() || !input.raw.events.is_empty()) {
            self.save_tabs();
        }
    }
}
