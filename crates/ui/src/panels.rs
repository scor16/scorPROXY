//! Panels : journal, inspecteur, replay à onglets, réglages.
//!
//! Chaque action écrit l'état par une commande du registre ; le panneau ne fait que lire et
//! envoyer (`app.send`). Les données du journal arrivent par la configuration d'egui, alimentée
//! par l'abonnement aux événements de capture.

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, RichText, Ui};
use scorproxy_core::capture::{Event, Flow, FlowSummary};
use scorproxy_core::model::{BodyKind, ReplayRequest, ReplayResponse};
use serde_json::json;

use crate::fmt;
use crate::theme::Theme;

/// Onglet de replay : brouillon éditable et dernière réponse.
pub struct ReplayTab {
    pub flow_id: u64,
    pub title: String,
    pub request: String,
    pub result: Option<ReplayResponse>,
    pub error: Option<String>,
    pub busy: bool,
}

/// Données partagées par les panels, alimentées par l'abonnement aux événements.
#[derive(Default)]
pub struct PanelData {
    pub flows: Vec<FlowSummary>,
    pub detail: Option<Flow>,
    pub tabs: Vec<ReplayTab>,
    pub active_tab: Option<u64>,
    pub toast: Option<(String, bool)>,
}

/// Action demandée par un panel ; exécutée par l'application hors du rendu.
pub enum Action {
    SelectFlow(u64),
    DeleteFlow(u64),
    ClearFlows,
    StartProxy,
    StopProxy,
    SetPanel(String),
    OpenReplay(u64),
    CloseTab(u64),
    SendReplay(u64),
}

/// Affiche le journal de trafic et renvoie l'action demandée.
pub fn traffic(
    ui: &mut Ui,
    data: &PanelData,
    theme: &Theme,
    selected: Option<u64>,
    filter: &mut String,
) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(filter)
                .hint_text("Filtrer — méthode, hôte, chemin, statut")
                .desired_width(320.0),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Vider").clicked() {
                action = Some(Action::ClearFlows);
            }
            ui.label(
                RichText::new(format!("{} flux", data.flows.len()))
                    .small()
                    .color(theme.text_muted),
            );
        });
    });
    ui.separator();

    let header = format!(
        "{:<5}{:<20}{:<9}{:<34}{:<10}{:<12}{:<10}",
        "ID", "HOST", "METHOD", "PATH & QUERY", "STATUT", "TAILLE", "TEMPS"
    );

    let needle = filter.trim().to_ascii_lowercase();
    let rows: Vec<&FlowSummary> = data
        .flows
        .iter()
        .rev()
        .filter(|flow| needle.is_empty() || matches(flow, &needle))
        .collect();

    egui::ScrollArea::both()
        .id_salt("replay-tab-edit")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.monospace(RichText::new(header).small().color(theme.text_muted));
            ui.separator();
            for flow in rows {
                let selected_row = selected == Some(flow.id);
                let text = format!(
                    "{:<5}{:<20}{:<9}{:<34}{:<10}{:<12}{:<10}",
                    flow.id,
                    short(&flow.host, 26),
                    flow.method,
                    short(&flow.target, 40),
                    flow.status
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "···".into()),
                    format_bytes(flow.response_size),
                    format_ms(flow.duration_ms),
                );
                let color = match flow.status {
                    Some(code) if code >= 500 => theme.danger,
                    Some(code) if code >= 400 => theme.warn,
                    _ => theme.text_secondary,
                };
                // Zone cliquable explicite : toute la largeur de la ligne, curseur main.
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 20.0),
                    egui::Sense::click(),
                );
                if selected_row {
                    ui.painter().rect_filled(rect, 0.0, theme.selected);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, theme.hover);
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().text(
                    rect.left_center() + egui::vec2(8.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &text,
                    egui::FontId::monospace(12.0),
                    color,
                );
                if response.clicked() {
                    action = Some(Action::SelectFlow(flow.id));
                }
                let row = response;
                row.context_menu(|ui| {
                    if ui.button("Supprimer").clicked() {
                        action = Some(Action::DeleteFlow(flow.id));
                        ui.close();
                    }
                    if ui.button("Replay").clicked() {
                        action = Some(Action::OpenReplay(flow.id));
                        ui.close();
                    }
                });
            }
        });
    action
}

/// Inspecteur : requête et réponse côte à côte, format des outils de référence.
pub fn inspector(ui: &mut Ui, detail: Option<&Flow>, theme: &Theme) -> Option<Action> {
    let Some(flow) = detail else {
        centered(ui, "Sélectionnez une requête", theme);
        return None;
    };
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("#{}", flow.summary.id))
                .monospace()
                .color(theme.text_muted),
        );
        ui.label(
            RichText::new(&flow.summary.method)
                .monospace()
                .strong()
                .color(theme.syn_key),
        );
        ui.label(
            RichText::new(
                flow.response
                    .as_ref()
                    .map(|r| r.status.to_string())
                    .unwrap_or_else(|| "···".into()),
            )
            .monospace()
            .color(theme.text_secondary),
        );
        ui.label(
            RichText::new(&flow.summary.host)
                .monospace()
                .color(theme.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Replay").clicked() {
                action = Some(Action::OpenReplay(flow.summary.id));
            }
            ui.label(
                RichText::new(format!(
                    "{} · {}",
                    format_bytes(flow.summary.response_size),
                    format_ms(flow.summary.duration_ms)
                ))
                .small()
                .color(theme.text_muted),
            );
        });
    });
    ui.separator();
    let half = (ui.available_width() - 12.0) / 2.0;
    ui.columns(2, |columns| {
        let left = &mut columns[0];
        left.set_width(half);
        left.label(
            RichText::new("Request")
                .small()
                .strong()
                .color(theme.text_muted),
        );
        scroll_job(
            left,
            "request",
            &fmt::message_job(&flow.request_start, &flow.request, theme),
            theme,
        );
        let right = &mut columns[1];
        right.set_width(half);
        right.label(
            RichText::new("Response")
                .small()
                .strong()
                .color(theme.text_muted),
        );
        match &flow.response {
            Some(response) => scroll_job(
                right,
                "response",
                &fmt::response_job(response, theme),
                theme,
            ),
            None => centered(right, "Réponse en attente", theme),
        }
    });
    action
}

/// Replay : onglets, éditeur de requête et réponse.
pub fn replay(ui: &mut Ui, data: &mut PanelData, theme: &Theme) -> Option<Action> {
    let mut action = None;
    if data.tabs.is_empty() {
        centered(
            ui,
            "Aucun onglet — choisissez « Replay » sur un flux",
            theme,
        );
        return None;
    }
    ui.horizontal_wrapped(|ui| {
        let active = data.active_tab;
        let mut close: Option<u64> = None;
        let mut pick: Option<u64> = None;
        for tab in &data.tabs {
            if ui
                .selectable_label(
                    active == Some(tab.flow_id),
                    RichText::new(&tab.title).monospace(),
                )
                .clicked()
            {
                pick = Some(tab.flow_id);
            }
            if ui.small_button("×").clicked() {
                close = Some(tab.flow_id);
            }
        }
        if let Some(id) = pick {
            data.active_tab = Some(id);
            action = Some(Action::OpenReplay(id));
        }
        if let Some(id) = close {
            data.active_tab = None;
            action = Some(Action::CloseTab(id));
        }
    });
    ui.separator();

    let Some(tab) = data
        .tabs
        .iter_mut()
        .find(|tab| Some(tab.flow_id) == data.active_tab)
    else {
        centered(ui, "Onglet introuvable", theme);
        return action;
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Requête")
                .small()
                .strong()
                .color(theme.text_muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if tab.busy { "Envoi…" } else { "Envoyer" };
            if ui
                .add_enabled(!tab.busy, egui::Button::new(label))
                .clicked()
            {
                action = Some(Action::SendReplay(tab.flow_id));
            }
        });
    });
    let half = (ui.available_width() - 12.0) / 2.0;
    ui.columns(2, |columns| {
        let left = &mut columns[0];
        left.set_width(half);
        crate::editor::MessageEditor {
            text: &mut tab.request,
            salt: "replay-edit",
            rows: 20,
        }
        .show(left, theme);
        let right = &mut columns[1];
        right.set_width(half);
        right.label(
            RichText::new("Response")
                .small()
                .strong()
                .color(theme.text_muted),
        );
        if let Some(error) = &tab.error {
            right.label(RichText::new(error).monospace().color(theme.danger));
        } else if let Some(result) = &tab.result {
            let start = result.status_line.clone();
            let message = scorproxy_core::capture::StoredMessage {
                headers: result.headers.clone(),
                body: result.body.clone(),
                size: result.size,
                kind: result.kind,
                duration_ms: Some(result.duration_ms),
                error: None,
            };
            scroll_job(
                right,
                "replay-response",
                &fmt::message_job(&start, &message, theme),
                theme,
            );
        } else {
            centered(right, "Ctrl + Entrée pour envoyer", theme);
        }
    });
    action
}

/// Réglages : état de l'application et pilotage du proxy.
pub fn settings(ui: &mut Ui, state: &serde_json::Value, theme: &Theme) -> Option<Action> {
    let mut action = None;
    ui.heading("Réglages");
    ui.separator();
    row(
        ui,
        "Proxy",
        state["proxy"]["listen"].as_str().unwrap_or("—"),
        theme,
    );
    let running = state["proxy"]["running"].as_bool().unwrap_or(false);
    ui.horizontal(|ui| {
        let label = if running {
            "Arrêter le proxy"
        } else {
            "Démarrer le proxy"
        };
        if ui.button(label).clicked() {
            action = Some(if running {
                Action::StopProxy
            } else {
                Action::StartProxy
            });
        }
        ui.label(
            RichText::new(if running { "à l'écoute" } else { "arrêté" })
                .small()
                .color(if running { theme.ok } else { theme.danger }),
        );
    });
    row(ui, "Flux", &state["flows"].to_string(), theme);
    row(ui, "Écho", state["echo"].as_str().unwrap_or("—"), theme);
    row(ui, "CA", state["ca_dir"].as_str().unwrap_or("—"), theme);
    action
}

fn row(ui: &mut Ui, label: &str, value: &str, theme: &Theme) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [120.0, 18.0],
            egui::Label::new(RichText::new(label).small().color(theme.text_muted)),
        );
        ui.label(RichText::new(value).monospace().color(theme.text));
    });
}

/// Zone défilante d'un job coloré, en lecture seule (sélectionnable).
fn scroll_job(ui: &mut Ui, salt: &str, job: &egui::text::LayoutJob, theme: &Theme) {
    egui::ScrollArea::both()
        .id_salt(salt)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(job.clone())
                    .selectable(true)
                    .wrap_mode(egui::TextWrapMode::Extend),
            );
            ui.allocate_space(egui::vec2(0.0, 8.0));
            let _ = theme;
        });
}

fn centered(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 3.0);
        ui.label(RichText::new(text).color(theme.text_muted));
    });
}

fn matches(flow: &FlowSummary, needle: &str) -> bool {
    let haystack = format!(
        "{} {} {} {} {}",
        flow.method,
        flow.host,
        flow.target,
        flow.status.unwrap_or(0),
        flow.status_text
    );
    haystack.to_ascii_lowercase().contains(needle)
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn format_bytes(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.2} MB", bytes as f64 / 1_048_576.0),
    }
}

pub fn format_ms(ms: Option<f64>) -> String {
    match ms {
        None => "—".into(),
        Some(value) if value < 10.0 => format!("{value:.1} ms"),
        Some(value) => format!("{value:.0} ms"),
    }
}

/// Construit une requête de replay depuis le texte édité (ligne de départ, entêtes, corps).
pub fn parse_request(text: &str) -> Result<ReplayRequest, String> {
    let mut lines = text
        .replace("\r\n", "\n")
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let start = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .ok_or("requête vide")?;
    let start_line = lines.remove(start).trim().to_string();
    let mut words = start_line.split_whitespace();
    let method = words.next().unwrap_or("GET").to_uppercase();
    let target = words
        .next()
        .ok_or("ligne de départ sans cible")?
        .to_string();
    let mut headers = Vec::new();
    let mut body = String::new();
    let mut in_headers = true;
    for line in lines {
        if in_headers {
            if line.trim().is_empty() {
                in_headers = false;
                continue;
            }
            match line.split_once(':') {
                Some((name, value)) => {
                    headers.push((name.trim().to_string(), value.trim().to_string()))
                }
                None => {
                    in_headers = false;
                    body.push_str(&line);
                    body.push('\n');
                }
            }
        } else {
            body.push_str(&line);
            body.push('\n');
        }
    }
    let url = if target.starts_with("http://") || target.starts_with("https://") {
        target
    } else {
        let host = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("host"))
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        format!("http://{host}{target}")
    };
    Ok(ReplayRequest {
        method,
        url,
        headers,
        body: scorproxy_core::model::base64_encode(body.trim_end_matches('\n').as_bytes()),
        insecure_tls: true,
        line: None,
    })
}

/// Texte éditable d'un brouillon de replay (identique à ce qui part sur le fil).
pub fn draft_text(request: &ReplayRequest) -> String {
    let target = path_and_query(&request.url);
    let body = scorproxy_core::model::base64_decode(&request.body)
        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
        .unwrap_or_default();
    let headers = request
        .headers
        .iter()
        .map(|(name, value)| format!("{}: {}", name, value))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "{} {} HTTP/1.1\n{headers}\n\n{body}",
        request.method, target
    )
}

fn path_and_query(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    match without_scheme.find('/') {
        Some(at) => without_scheme[at..].to_string(),
        None => "/".to_string(),
    }
}

/// Couleur d'un statut HTTP.
pub fn status_color(status: u16, theme: &Theme) -> Color32 {
    match status {
        500..=u16::MAX => theme.danger,
        400..=499 => theme.warn,
        200..=299 => theme.ok,
        _ => theme.text_secondary,
    }
}

/// Corps JSON détecté dans un brouillon (pour l'affichage du type).
pub fn body_kind(request: &ReplayRequest) -> BodyKind {
    let bytes = scorproxy_core::model::base64_decode(&request.body).unwrap_or_default();
    let head = String::from_utf8_lossy(&bytes).trim_start().chars().next();
    match head {
        Some('{') | Some('[') => BodyKind::Json,
        _ => BodyKind::Text,
    }
}

/// Réponse d'un envoi de replay, en objet (`Action::SendReplay`).
pub fn replay_params(request: &ReplayRequest) -> serde_json::Value {
    json!({ "request": request })
}

/// Vue texte de l'interface : ce qu'un agent lit par `ui.inspect` pour vérifier le rendu
/// sans capture d'écran (même rôle que `inspect_document` chez Wordcraft).
pub fn describe_view(
    data: &PanelData,
    panel: &str,
    selected: Option<u64>,
    filter: &str,
    detail: Option<&Flow>,
) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = data
        .flows
        .iter()
        .rev()
        .map(|flow| {
            json!({
                "id": flow.id,
                "method": flow.method,
                "host": flow.host,
                "target": flow.target,
                "status": flow.status,
                "size": flow.response_size,
                "ms": flow.duration_ms.map(|value| (value * 10.0).round() / 10.0),
                "selected": selected == Some(flow.id),
            })
        })
        .collect();
    let tabs: Vec<serde_json::Value> = data
        .tabs
        .iter()
        .map(|tab| {
            json!({
                "flow": tab.flow_id,
                "title": tab.title,
                "active": data.active_tab == Some(tab.flow_id),
                "request_first_line": tab.request.lines().next().unwrap_or_default(),
                "request_lines": tab.request.lines().count(),
                "status": tab.result.as_ref().map(|result| result.status),
                "error": tab.error,
                "busy": tab.busy,
            })
        })
        .collect();
    json!({
        "panel": panel,
        "flows": rows,
        "filter": filter,
        "selected": selected,
        "inspector": detail.map(|flow| json!({
            "id": flow.summary.id,
            "request_first_line": flow.request_start,
            "request_headers": flow.request.headers.len(),
            "response_first_line": flow.response_start,
            "response_headers": flow.response.as_ref().map(|response| response.message.headers.len()),
        })),
        "tabs": tabs,
        "active_tab": data.active_tab,
        "toast": data.toast.as_ref().map(|(text, error)| json!({ "text": text, "error": error })),
    })
}

/// Événement de capture → données des panels (une entrée par flux, la plus récente en tête).
pub fn apply_event(data: &mut PanelData, event: &Event) {
    match event {
        Event::FlowStarted { flow }
        | Event::FlowCompleted { flow }
        | Event::FlowFailed { flow } => {
            match data
                .flows
                .iter_mut()
                .find(|existing| existing.id == flow.id)
            {
                Some(existing) => *existing = flow.clone(),
                None => data.flows.push(flow.clone()),
            }
        }
        Event::FlowDeleted { id } => data.flows.retain(|flow| flow.id != *id),
        Event::FlowsCleared => data.flows.clear(),
    }
}

/// Résumé lisible d'une table d'entêtes (pour l'édition ligne à ligne).
pub fn header_map(headers: &[(String, String)]) -> BTreeMap<String, String> {
    headers.iter().cloned().collect()
}
