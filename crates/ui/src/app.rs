//! Application : shell, navigation, abonnement aux événements et exécution des actions.
//!
//! Le rendu ne modifie jamais l'état directement : un panel renvoie une `Action`, et
//! l'application lance la commande du registre dans une tâche courte, puis redessine.

use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use scorproxy_core::capture::Journal;
use scorproxy_core::model::ReplayRequest;
use scorproxy_engine::{AppState, execute};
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

/// Résultat d'une commande exécutée en arrière-plan, appliqué au tour suivant.
type Outcome = Arc<Mutex<Option<(Action, Result<Value, String>)>>>;

/// Fenêtre principale.
pub struct App {
    state: Arc<AppState>,
    data: Arc<Mutex<PanelData>>,
    panel: Panel,
    filter: String,
    app_state: Value,
    selected: Option<u64>,
    detail: Option<scorproxy_core::capture::Flow>,
    /// Résultat d'une commande exécutée en arrière-plan (appliqué au tour suivant).
    outcome: Outcome,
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
                    "flows.get",
                    &serde_json::json!({ "id": id }),
                ))
                && let Ok(mut outcome) = self.outcome.lock()
            {
                *outcome = Some((Action::SelectFlow(id), Ok(result)));
            }
        }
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

    /// Restaure les onglets de replay conservés dans les préférences.
    fn restore_tabs(data: &Arc<Mutex<PanelData>>) {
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
                data.tabs.push(ReplayTab {
                    flow_id,
                    title: title.to_string(),
                    request: request.to_string(),
                    result: None,
                    error: None,
                    busy: false,
                });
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
        Self::restore_tabs(&data);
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
        Self {
            state,
            data,
            panel: Panel::Traffic,
            filter: String::new(),
            app_state: Value::Null,
            selected: None,
            detail: None,
            outcome: Arc::new(Mutex::new(None)),
        }
    }

    /// Lance une commande hors du fil de rendu ; le résultat est appliqué au tour suivant.
    fn dispatch(&self, action: Action, ctx: &egui::Context) {
        let state = self.state.clone();
        let outcome = self.outcome.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let Ok(runtime) = runtime else { return };
            let (command, params, again) = match &action {
                Action::SelectFlow(id) => ("flows.get", serde_json::json!({ "id": id }), None),
                Action::DeleteFlow(id) => ("flows.delete", serde_json::json!({ "id": id }), None),
                Action::ClearFlows => ("flows.clear", Value::Null, None),
                Action::StartProxy => ("proxy.start", Value::Null, None),
                Action::StopProxy => ("proxy.stop", Value::Null, None),
                Action::SetPanel(panel) => {
                    ("ui.panel", serde_json::json!({ "panel": panel }), None)
                }
                Action::OpenReplay(id) => ("replay.draft", serde_json::json!({ "id": id }), None),
                Action::SendReplay(id) => ("replay.send", Value::Null, Some(*id)),
                Action::CloseTab(_) => ("app.state", Value::Null, None),
            };
            let result = if matches!(action, Action::SendReplay(_)) {
                Ok(Value::Null)
            } else {
                runtime.block_on(execute(&state, command, &params))
            };
            let _ = again;
            if let Ok(mut slot) = outcome.lock() {
                *slot = Some((action, result));
            }
            ctx.request_repaint();
        });
    }

    /// Applique le résultat d'une commande aux données affichées.
    fn settle(&mut self, action: Action, result: Result<Value, String>) {
        let touches_tabs = matches!(action, Action::OpenReplay(_) | Action::CloseTab(_));
        match (action, result) {
            (Action::SelectFlow(_), Ok(value)) => {
                if let Ok(flow) = serde_json::from_value::<scorproxy_core::capture::Flow>(value) {
                    self.detail = Some(flow);
                }
            }
            (Action::SetPanel(panel), _) => {
                self.panel = match panel.as_str() {
                    "replay" => Panel::Replay,
                    "settings" => Panel::Settings,
                    _ => Panel::Traffic,
                };
            }
            (Action::DeleteFlow(_) | Action::ClearFlows, _) => {
                self.selected = None;
                self.detail = None;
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
                        data.tabs.push(ReplayTab {
                            flow_id: id,
                            title: format!("{} {}", request.method, title),
                            request: panels::draft_text(&request),
                            result: None,
                            error: None,
                            busy: false,
                        });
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
                if let Ok(mut data) = self.data.lock()
                    && let Some(tab) = data.tabs.iter_mut().find(|tab| tab.flow_id == id)
                {
                    tab.error = Some(error);
                    tab.busy = false;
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
        let Ok(mut data) = self.data.lock() else {
            return;
        };
        data.flows = self.state.journal.summaries();
        let view = panels::describe_view(
            &data,
            self.panel.id(),
            self.selected,
            &self.filter,
            self.detail.as_ref(),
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
    // Les flux viennent directement du journal (`PanelData::flows` est resynchronisé à chaque
    // image) : l'abonnement ne sert qu'à réveiller la boucle de rendu et à vider le détail.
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
                        let cleared = matches!(event, scorproxy_core::capture::Event::FlowsCleared);
                        if cleared && let Ok(mut guard) = data.lock() {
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

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Ok(mut slot) = repaint().lock()
            && slot.is_none()
        {
            *slot = Some(ctx.clone());
        }
        if let Some((action, result)) = self.outcome.lock().ok().and_then(|mut slot| slot.take()) {
            self.settle(action, result);
        }
        self.read_state();
        let theme = theme::DARK;
        theme::apply(ctx, &theme);
        let mut requested: Option<Action> = None;

        egui::TopBottomPanel::top("bar")
            .frame(
                egui::Frame::new()
                    .fill(theme.titlebar)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("scorPROXY").strong());
                    for panel in [Panel::Traffic, Panel::Replay, Panel::Settings] {
                        if ui
                            .selectable_label(self.panel == panel, panel.label())
                            .clicked()
                        {
                            self.panel = panel;
                            requested = Some(Action::SetPanel(panel.id().to_string()));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = self.app_state["proxy"]["running"]
                            .as_bool()
                            .unwrap_or(false);
                        let label = if running {
                            "Arrêter le proxy"
                        } else {
                            "Démarrer le proxy"
                        };
                        if ui.button(label).clicked() {
                            requested = Some(if running {
                                Action::StopProxy
                            } else {
                                Action::StartProxy
                            });
                        }
                        ui.label(
                            RichText::new(if running {
                                "proxy à l'écoute"
                            } else {
                                "proxy arrêté"
                            })
                            .small()
                            .color(if running {
                                theme.ok
                            } else {
                                theme.danger
                            }),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} flux",
                                self.app_state["flows"].as_u64().unwrap_or(0)
                            ))
                            .small()
                            .color(theme.text_muted),
                        );
                    });
                });
            });

        let mut panel_action = None;
        match self.panel {
            Panel::Traffic => {
                // Journal en haut (toute la largeur), inspecteur en bas : même disposition
                // que l'application Tauri.
                let total = ctx.available_rect().height();
                let flows = PanelData {
                    flows: self.state.journal.summaries(),
                    ..PanelData::default()
                };
                egui::TopBottomPanel::bottom("inspector")
                    .resizable(true)
                    .default_height(total * 0.45)
                    .min_height(total * 0.2)
                    .show(ctx, |ui| {
                        if let Some(action) = panels::inspector(ui, self.detail.as_ref(), &theme) {
                            panel_action = Some(action);
                        }
                    });
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(action) =
                        panels::traffic(ui, &flows, &theme, self.selected, &mut self.filter)
                    {
                        panel_action = Some(action);
                    }
                });
            }
            Panel::Replay => {
                let mut data = match self.data.lock() {
                    Ok(data) => data,
                    Err(_) => return,
                };
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(action) = panels::replay(ui, &mut data, &theme) {
                        panel_action = Some(action);
                    }
                });
            }
            Panel::Settings => {
                let state = self.app_state.clone();
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(action) = panels::settings(ui, &state, &theme) {
                        panel_action = Some(action);
                    }
                });
            }
        }
        if let Some(action) = panel_action {
            match &action {
                Action::SelectFlow(id) => self.selected = Some(*id),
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
