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
use crate::theme::{self, Theme};

/// Onglet de replay : brouillon éditable et dernière réponse.
pub struct ReplayTab {
    pub flow_id: u64,
    pub title: String,
    /// Texte complet du brouillon (ligne de départ, entêtes, corps), seule source de vérité.
    pub request: String,
    /// Méthode et URL de la rangée, relues du brouillon quand il change à la main.
    pub method: String,
    pub url: String,
    /// Dernier brouillon dont `method` et `url` ont été lus : évite une relecture inutile.
    pub line_cache: String,
    pub result: Option<ReplayResponse>,
    pub error: Option<String>,
    pub busy: bool,
}

impl ReplayTab {
    /// Onglet neuf pour un flux : brouillon et rangée alignés dès la construction.
    pub fn new(flow_id: u64, title: String, draft: &ReplayRequest) -> Self {
        let request = draft_text(draft);
        Self {
            flow_id,
            title,
            request: request.clone(),
            method: draft.method.clone(),
            url: draft.url.clone(),
            line_cache: request,
            result: None,
            error: None,
            busy: false,
        }
    }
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

/// Affichage d'un message : replié et coloré (Pretty), aligné (Fancy), ou octet pour octet
/// sans couleur (Raw).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Pretty,
    Fancy,
    Raw,
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::Pretty, ViewMode::Fancy, ViewMode::Raw];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Pretty => "PRETTY",
            ViewMode::Fancy => "TOO PRETTY",
            ViewMode::Raw => "RAW",
        }
    }
}

/// Action demandée par un panel ; exécutée par l'application hors du rendu.
pub enum Action {
    SelectFlow(u64),
    DeleteFlow(u64),
    ClearFlows,
    StartProxy,
    StopProxy,
    /// Nouvelle adresse d'écoute (`proxy.listen`).
    SetListen(String),
    /// Rejoue le flux avec la requête capturée telle quelle, sans passer par l'éditeur.
    ReplayFlow(u64),
    SetPanel(String),
    OpenReplay(u64),
    CloseTab(u64),
    SendReplay(u64),
}

/// Colonnes du journal, dans l'ordre d'affichage : libellé, largeur fixe (None : souple).
struct Column {
    label: &'static str,
    width: Option<f32>,
    align_right: bool,
}

fn flow_columns(width: f32) -> Vec<Column> {
    // Les colonnes fixes prennent 412 points, marges comprises. Le reste va à l'hôte
    // (40 %, au moins 150 points pour un nom d'hôte complet) puis au chemin.
    let fixed: f32 = 46.0 + 62.0 + 56.0 + 68.0 + 76.0 + 76.0 + 24.0;
    let free = (width - fixed).max(280.0);
    let host = (free * 0.4).max(150.0);
    vec![
        Column {
            label: "ID",
            width: Some(46.0),
            align_right: true,
        },
        Column {
            label: "Hôte",
            width: Some(host),
            align_right: false,
        },
        Column {
            label: "Méthode",
            width: Some(62.0),
            align_right: false,
        },
        Column {
            label: "Statut",
            width: Some(56.0),
            align_right: true,
        },
        Column {
            label: "Taille",
            width: Some(68.0),
            align_right: true,
        },
        Column {
            label: "Temps",
            width: Some(76.0),
            align_right: true,
        },
        Column {
            label: "Envoyé",
            width: Some(76.0),
            align_right: true,
        },
        Column {
            label: "Chemin & requête",
            width: None,
            align_right: false,
        },
    ]
}

/// x gauche de chaque colonne, puis la largeur de la dernière.
fn column_edges(columns: &[Column], width: f32) -> Vec<f32> {
    let fixed: f32 = columns.iter().map(|c| c.width.unwrap_or(0.0)).sum();
    let mut x = 12.0;
    let mut edges = Vec::with_capacity(columns.len() + 1);
    for column in columns {
        edges.push(x);
        x += column.width.unwrap_or((width - fixed - 12.0).max(120.0));
    }
    edges.push(x);
    edges
}

thread_local! {
    /// Rangées du journal de la dernière image (identifiant, rectangle), relevées pour le
    /// parcours de bout en bout.
    static FLOW_ROWS: std::cell::RefCell<Vec<(u64, egui::Rect)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Onglets de replay de la dernière image (identifiant, rectangle).
    static TAB_RECTS: std::cell::RefCell<Vec<(u64, egui::Rect)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Bouton Replay de l'inspecteur à la dernière image.
    static INSPECTOR_REPLAY: std::cell::Cell<Option<egui::Rect>> =
        const { std::cell::Cell::new(None) };
}

/// Bouton Replay de l'inspecteur dessiné à la dernière image.
pub fn last_inspector_replay() -> Option<egui::Rect> {
    INSPECTOR_REPLAY.with(|rect| rect.get())
}

/// Rangées du journal dessinées à la dernière image.
pub fn last_flow_rows() -> Vec<(u64, egui::Rect)> {
    FLOW_ROWS.with(|rows| rows.borrow().clone())
}

/// Onglets de replay dessinés à la dernière image.
pub fn last_tab_rects() -> Vec<(u64, egui::Rect)> {
    TAB_RECTS.with(|tabs| tabs.borrow().clone())
}

/// Affiche le journal de trafic et renvoie l'action demandée.
pub fn traffic(
    ui: &mut Ui,
    data: &mut PanelData,
    theme: &Theme,
    selected: Option<u64>,
    filter: &mut String,
) -> Option<Action> {
    let mut action = None;
    // Barre de filtre : loupe discrète, champ sans cadre au repos, actions à droite.
    egui::Frame::new()
        .fill(theme.raised)
        .inner_margin(egui::Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("⌕").color(theme.text_muted));
                ui.add(
                    egui::TextEdit::singleline(filter)
                        .frame(egui::Frame::NONE)
                        .hint_text("Filtrer — méthode, hôte, chemin, statut")
                        .desired_width(ui.available_width() - 120.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::button(ui, "Vider", theme::ButtonKind::Small, true).clicked() {
                        action = Some(Action::ClearFlows);
                    }
                    ui.label(theme.label_weak(format!("{} flux", data.flows.len())));
                });
            });
        });
    theme::hairline(ui, theme.stroke);

    let needle = filter.trim().to_ascii_lowercase();
    let rows: Vec<&FlowSummary> = data
        .flows
        .iter()
        .rev()
        .filter(|flow| needle.is_empty() || matches(flow, &needle))
        .collect();
    // La table occupe la largeur du panneau : demander la largeur pendant le rendu
    // intérieur d'une zone défilante fausse les colonnes (egui réserve alors des barres de
    // défilement, l'hôte perd sa place).
    let available = ui.available_width();
    FLOW_ROWS.with(|rows| rows.borrow_mut().clear());

    egui::ScrollArea::both()
        .id_salt("flow-table")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Largeur acquise au premier passage de l'image. egui calcule une image avec
            // une largeur nulle, puis la redemande : si la zone est demandée deux fois dans
            // l'image, une fois vide et une fois pleine, les deux `Ui` gardent leur mémoire de
            // largeur et la table reste comprimée. On abandonne l'image et on garde la
            // largeur mesurée.
            let width = if ui.available_width() > 0.0 {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::unique("flow-table-width"), ui.available_width())
                });
                ui.available_width()
            } else {
                ui.ctx()
                    .data(|data| data.get_temp::<f32>(egui::Id::unique("flow-table-width")))
                    .map(|width| width.max(available))
                    .unwrap_or(available)
            };
            let columns = flow_columns(width);
            let edges = column_edges(&columns, width);
            // Entête collant : fond de panneau, micro-capitales, trait bas.
            let (header_rect, _) =
                ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
            ui.painter().rect_filled(header_rect, 0.0, theme.raised);
            for (column, start) in columns.iter().zip(&edges) {
                let text = ui.painter().layout_no_wrap(
                    column.label.to_uppercase(),
                    egui::FontId::new(9.0, egui::FontFamily::Monospace),
                    theme.text_faint,
                );
                let origin = header_rect.left();
                let x = if column.align_right {
                    let stop = if column.width.is_some() {
                        origin + start + column.width.unwrap_or(0.0) - 8.0
                    } else {
                        header_rect.right() - 8.0
                    };
                    stop - text.size().x
                } else {
                    origin + start + 4.0
                };
                ui.painter().galley(
                    egui::pos2(x, header_rect.center().y - text.size().y / 2.0),
                    text,
                    theme.text_faint,
                );
            }
            let line = egui::Rect::from_min_size(
                egui::pos2(header_rect.left(), header_rect.bottom() - 1.0),
                egui::vec2(width, 1.0),
            );
            ui.painter().rect_filled(line, 0.0, theme.stroke);

            for (at, flow) in rows.iter().enumerate() {
                let selected_row = selected == Some(flow.id);
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(width, 26.0), egui::Sense::click());
                if selected_row {
                    ui.painter().rect_filled(rect, 0.0, theme.selected);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, theme.hover);
                } else if at % 2 == 1 {
                    ui.painter()
                        .rect_filled(rect, 0.0, theme.bg.gamma_multiply(0.86));
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let family = egui::FontFamily::Monospace;
                let normal = egui::FontId::new(12.0, family.clone());
                let faint = egui::FontId::new(11.0, family.clone());
                // Cellules : texte, police, alignement, demi-teinte.
                let status = flow
                    .status
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "···".into());
                let cells: [(String, egui::FontId, bool, Option<Color32>); 8] = [
                    (
                        flow.id.to_string(),
                        faint.clone(),
                        true,
                        Some(theme.text_faint),
                    ),
                    (
                        flow.host.clone(),
                        normal.clone(),
                        false,
                        Some(theme.text_secondary),
                    ),
                    (
                        flow.method.clone(),
                        normal.clone(),
                        false,
                        Some(method_color(&flow.method, theme)),
                    ),
                    (
                        status,
                        faint.clone(),
                        true,
                        Some(status_color(flow.status.unwrap_or(0), theme)),
                    ),
                    (
                        format_bytes(flow.response_size),
                        faint.clone(),
                        true,
                        Some(theme.text_faint),
                    ),
                    (
                        format_ms(flow.duration_ms),
                        faint.clone(),
                        true,
                        Some(theme.text_faint),
                    ),
                    (
                        sent_at(flow.timestamp),
                        faint.clone(),
                        true,
                        Some(theme.text_faint),
                    ),
                    (flow.target.clone(), normal.clone(), false, Some(theme.text)),
                ];
                for ((index, (text, font, align_right, color)), start) in
                    cells.into_iter().enumerate().zip(&edges)
                {
                    let stop = edges[index + 1] - 8.0;
                    // Les bords de colonne sont comptés depuis le début de la table, pas depuis
                    // le bord de l'écran : sans ce décalage, la première colonne disparaît
                    // sous le rail et le texte se superpose au reste (premier caractère coupé).
                    let left = rect.left() + start + 4.0;
                    let right = rect.left() + stop;
                    let clip = egui::Rect::from_x_y_ranges(left..=right, rect.y_range());
                    let painter = ui.painter().with_clip_rect(clip);
                    let color = color.unwrap_or(theme.text);
                    if align_right {
                        let galley = painter.layout_no_wrap(text, font, color);
                        painter.galley(
                            egui::pos2(
                                right - galley.size().x,
                                rect.center().y - galley.size().y / 2.0,
                            ),
                            galley,
                            color,
                        );
                    } else {
                        painter.text(
                            egui::pos2(left, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            text,
                            font,
                            color,
                        );
                    }
                }
                FLOW_ROWS.with(|rows| rows.borrow_mut().push((flow.id, rect)));
                if response.clicked() {
                    action = Some(Action::SelectFlow(flow.id));
                }
                response.context_menu(|ui| {
                    if ui.button("Ouvrir dans le rejeu").clicked() {
                        action = Some(Action::OpenReplay(flow.id));
                        ui.close();
                    }
                    if ui.button("Supprimer").clicked() {
                        action = Some(Action::DeleteFlow(flow.id));
                        ui.close();
                    }
                });
            }
        });
    action
}

/// Couleur d'une méthode : lecture, écriture, suppression.
fn method_color(method: &str, theme: &Theme) -> Color32 {
    match method.to_ascii_uppercase().as_str() {
        "POST" | "PUT" | "PATCH" => theme.text,
        "DELETE" => theme.danger,
        _ => theme.text_secondary,
    }
}

/// Heure d'envoi (`HH:MM:SS`) depuis l'horodatage du flux.
fn sent_at(timestamp: i64) -> String {
    let seconds = (timestamp / 1000).rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

/// Inspecteur : barre de résumé et deux volets (requête, réponse), messages numérotés.
pub fn inspector(
    ui: &mut Ui,
    detail: Option<&Flow>,
    split: &mut f32,
    theme: &Theme,
) -> Option<Action> {
    let Some(flow) = detail else {
        centered(ui, "Sélectionnez une requête", theme);
        return None;
    };
    let mut action = None;
    INSPECTOR_REPLAY.with(|rect| rect.set(None));
    egui::Frame::new()
        .fill(theme.raised)
        .inner_margin(egui::Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme.label_weak(format!("#{}", flow.summary.id)));
                ui.label(
                    RichText::new(&flow.summary.method)
                        .font(egui::FontId::new(10.0, egui::FontFamily::Monospace))
                        .strong()
                        .color(method_color(&flow.summary.method, theme)),
                );
                if let Some(code) = flow.response.as_ref().map(|r| r.status) {
                    theme::pill(ui, &code.to_string(), status_color(code, theme), None);
                }
                ui.label(
                    RichText::new(format!("{}{}", flow.summary.host, flow.summary.target))
                        .monospace()
                        .size(11.0)
                        .color(theme.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = theme::button(ui, "Replay  ⌘R", theme::ButtonKind::Small, true);
                    INSPECTOR_REPLAY.with(|rect| rect.set(Some(button.rect)));
                    if button.clicked() {
                        action = Some(Action::OpenReplay(flow.summary.id));
                    }
                    ui.label(theme.label_weak(format!(
                        "{} · {}",
                        format_bytes(flow.summary.response_size),
                        format_ms(flow.summary.duration_ms)
                    )));
                });
            });
        });
    theme::hairline(ui, theme.stroke);
    let bounds = ui.available_rect_before_wrap();
    let height = bounds.height();
    let half = ((bounds.width() - crate::split::WIDTH) * *split).max(120.0);
    let request = fmt::stored_lines(&flow.request_start, &flow.request, theme);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            egui::vec2(half, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                pane_head(ui, theme, "Requête", None, None);
                numbered_lines(ui, "request-lines", &request, theme);
            },
        );
        crate::split::vertical(ui, split, theme, bounds);
        let half = ((bounds.width() - crate::split::WIDTH) * *split).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(
                (bounds.width() - crate::split::WIDTH - half).max(120.0),
                height,
            ),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let status = flow.response.as_ref().map(|r| r.status);
                pane_head(ui, theme, "Réponse", status, None);
                match &flow.response {
                    Some(response) => {
                        let start = format!(
                            "{} {} {}",
                            response.http_version, response.status, response.reason
                        );
                        let lines = fmt::stored_lines(&start, &response.message, theme);
                        numbered_lines(ui, "response-lines", &lines, theme);
                    }
                    None => centered(ui, "Réponse en attente", theme),
                }
            },
        );
    });
    action
}

/// Replay : onglets, éditeur de requête et réponse.
pub fn replay(
    ui: &mut Ui,
    data: &mut PanelData,
    filter: &mut String,
    split: &mut f32,
    mode: &mut ViewMode,
    theme: &Theme,
) -> Option<Action> {
    let mut action = None;
    if data.tabs.is_empty() {
        // Nouvel onglet depuis le panneau : filtre (même champ que Traffic, partagé) puis
        // liste des flux.
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("Filtrer — méthode, hôte, chemin, statut")
                    .desired_width(320.0),
            );
            ui.label(
                RichText::new("⌘R : ouvrir la requête de la sélection")
                    .small()
                    .color(theme.text_muted),
            );
        });
        ui.separator();
        let mut rows = PanelData {
            flows: data.flows.clone(),
            ..PanelData::default()
        };
        if let Some(action) = traffic(ui, &mut rows, theme, None, filter) {
            return Some(action);
        }
        return None;
    }
    // Barre d'onglets, façon Caido : onglet actif sombre et souligné d'accent, fermeture
    // par le « × », fermeture globale à droite.
    let mut pick: Option<u64> = None;
    let mut close: Option<u64> = None;
    let mut close_all = false;
    TAB_RECTS.with(|tabs| tabs.borrow_mut().clear());
    egui::Frame::new().fill(theme.titlebar).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for tab in &data.tabs {
                let active = data.active_tab == Some(tab.flow_id);
                let font = egui::FontId::new(11.0, egui::FontFamily::Monospace);
                let galley =
                    ui.painter()
                        .layout_no_wrap(tab.title.clone(), font.clone(), theme.text);
                let width = (galley.size().x + 34.0).min(240.0);
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
                TAB_RECTS.with(|tabs| tabs.borrow_mut().push((tab.flow_id, rect)));
                if response.clicked() {
                    pick = Some(tab.flow_id);
                }
                if active {
                    ui.painter().rect_filled(rect, 0.0, theme.bg);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), 2.0)),
                        0.0,
                        theme.accent,
                    );
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, theme.hover);
                }
                ui.painter().line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    egui::Stroke::new(1.0, theme.stroke),
                );
                let mut clip = rect.shrink2(egui::vec2(10.0, 0.0));
                clip.max.x -= 16.0;
                ui.painter().with_clip_rect(clip).text(
                    rect.left_center() + egui::vec2(10.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &tab.title,
                    font,
                    if active { theme.text } else { theme.text_muted },
                );
                let close_rect = egui::Rect::from_center_size(
                    rect.right_center() - egui::vec2(10.0, 0.0),
                    egui::vec2(14.0, 14.0),
                );
                let close_response = ui.interact(
                    close_rect,
                    ui.scope_id().with(("tab-close", tab.flow_id)),
                    egui::Sense::click(),
                );
                if close_response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                ui.painter().text(
                    close_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::new(12.0, egui::FontFamily::Proportional),
                    if close_response.hovered() {
                        theme.text
                    } else {
                        theme.text_faint
                    },
                );
                if close_response.clicked() {
                    close = Some(tab.flow_id);
                } else if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
            ui.add_space(8.0);
            if theme::button(ui, "Fermer tout", theme::ButtonKind::Ghost, true).clicked() {
                close_all = true;
            }
        });
    });
    if let Some(id) = pick {
        data.active_tab = Some(id);
        action = Some(Action::OpenReplay(id));
    }
    if let Some(id) = close {
        data.active_tab = None;
        action = Some(Action::CloseTab(id));
    }
    if close_all {
        for tab in data.tabs.drain(..) {
            action = Some(Action::CloseTab(tab.flow_id));
        }
        data.active_tab = None;
        return action;
    }

    let Some(tab) = data
        .tabs
        .iter_mut()
        .find(|tab| Some(tab.flow_id) == data.active_tab)
    else {
        centered(ui, "Aucun onglet actif", theme);
        return action;
    };
    // Rangée de requête : méthode, URL, envoi. La ligne de départ du brouillon reste seule
    // source de vérité : la rangée la réécrit, elle ne tient pas un état parallèle.
    if !tab.request.is_empty() {
        if tab.line_cache != tab.request {
            if let Ok(draft) = parse_request(&tab.request) {
                tab.method = draft.method;
                tab.url = draft.url;
            }
            tab.line_cache = tab.request.clone();
        }
        let mut send = false;
        egui::Frame::new()
            .fill(theme.raised)
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let methods = [
                        "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "TRACE",
                    ];
                    let mut method = tab.method.clone();
                    egui::ComboBox::from_id_salt(("method", tab.flow_id))
                        .selected_text(
                            RichText::new(&method)
                                .font(egui::FontId::new(10.0, egui::FontFamily::Monospace)),
                        )
                        .width(92.0)
                        .show_ui(ui, |ui| {
                            for candidate in methods {
                                if ui
                                    .selectable_label(
                                        method == candidate,
                                        RichText::new(candidate).monospace(),
                                    )
                                    .clicked()
                                {
                                    method = candidate.to_string();
                                }
                            }
                        });
                    let width = (ui.available_width() - 140.0).max(200.0);
                    let edited = ui.add(
                        egui::TextEdit::singleline(&mut tab.url)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(width)
                            .hint_text("http://hôte/chemin"),
                    );
                    if edited.changed() || method != tab.method {
                        tab.method = method;
                        tab.request = rewrite_draft(&tab.request, &tab.method, &tab.url);
                        tab.line_cache = tab.request.clone();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        send = theme::button(
                            ui,
                            if tab.busy { "Envoi…" } else { "Envoyer" },
                            theme::ButtonKind::Solid,
                            !tab.busy,
                        )
                        .clicked();
                        ui.menu_button(
                            RichText::new(mode.label())
                                .font(egui::FontId::new(9.5, egui::FontFamily::Monospace))
                                .color(theme.text_secondary),
                            |ui| {
                                for candidate in ViewMode::ALL {
                                    if ui
                                        .selectable_label(*mode == candidate, candidate.label())
                                        .clicked()
                                    {
                                        *mode = candidate;
                                        ui.close();
                                    }
                                }
                            },
                        );
                    });
                });
            });
        if send {
            action = Some(Action::SendReplay(tab.flow_id));
        }
    }

    // Deux volets : éditeur de requête à gauche, réponse à droite, poignée réglable.
    let bounds = ui.available_rect_before_wrap();
    let height = bounds.height();
    let ratio = *split;
    let half = ((bounds.width() - crate::split::WIDTH) * ratio).max(120.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            egui::vec2(half, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                pane_head(ui, theme, "Requête", None, None);
                // Le brouillon est un message comme un autre : la coloration suit le mode
                // choisi, et l'édition se fait dans le même cadre (texte plein au focus).
                crate::editor::MessageEditor {
                    text: &mut tab.request,
                    salt: "replay-edit",
                    mode: *mode,
                }
                .show(ui, theme);
            },
        );
        crate::split::vertical(ui, split, theme, bounds);
        let half = ((bounds.width() - crate::split::WIDTH) * *split).max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(
                (bounds.width() - crate::split::WIDTH - half).max(120.0),
                height,
            ),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let status = tab.result.as_ref().map(|result| result.status);
                let meta = tab.result.as_ref().map(|result| {
                    format!(
                        "{} · {}",
                        format_bytes(result.size),
                        format_ms(Some(result.duration_ms))
                    )
                });
                pane_head(ui, theme, "Réponse", status, meta.as_deref());
                if let Some(error) = &tab.error {
                    egui::Frame::new()
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            ui.label(RichText::new(error).monospace().color(theme.danger));
                        });
                } else if let Some(result) = &tab.result {
                    let start = if result.status_line.is_empty() {
                        format!(
                            "{} {} {}",
                            result.http_version, result.status, result.reason
                        )
                    } else {
                        result.status_line.clone()
                    };
                    let body = scorproxy_core::model::base64_decode(&result.body)
                        .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
                        .unwrap_or_else(|| result.body.clone());
                    let body = match mode {
                        // Pretty : JSON replié sur deux espaces.
                        ViewMode::Pretty => Some(fmt::pretty_body(&body, result.kind)),
                        // Texte brut : octet pour octet, sans reformatage.
                        ViewMode::Raw => Some(body.clone()),
                        // Fancy : entêtes alignés, corps replié quelle que soit sa taille.
                        ViewMode::Fancy => Some(fmt::fancy_body(&body, result.kind)),
                    };
                    let lines = fmt::message_lines_with(
                        &start,
                        &result.headers,
                        body.as_deref(),
                        result.kind,
                        *mode,
                        theme,
                    );
                    numbered_lines(ui, "replay-response", &lines, theme);
                } else {
                    centered(ui, "Appuyez sur Envoyer pour rejouer la requête", theme);
                }
            },
        );
    });
    action
}

/// Entête d'un volet : titre en micro-capitales, statut, méta à droite.
pub fn pane_head(ui: &mut Ui, theme: &Theme, title: &str, status: Option<u16>, meta: Option<&str>) {
    egui::Frame::new()
        .fill(theme.bg)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme.label(title));
                if let Some(status) = status {
                    theme::pill(ui, &status.to_string(), status_color(status, theme), None);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(meta) = meta {
                        ui.label(theme.label_weak(meta));
                    }
                });
            });
        });
    hairline_color(ui, theme.stroke);
}

/// Message numéroté : gouttière, texte coloré, défilement. Le fond de survol et le clic de
/// copie sont calculés sur la rangée sous le pointeur (`fmt::LINE_HEIGHT`).
pub fn numbered_lines(ui: &mut Ui, salt: &str, lines: &[fmt::Line], theme: &Theme) {
    egui::ScrollArea::both()
        .id_salt(salt)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Une ligne par numéro, hauteur fixe : la galley peut s'étendre à droite (pas de
            // repli), elle ne change pas la hauteur de la rangée.
            let rows = lines.len();
            let content = lines
                .iter()
                .map(|line| line.job.text.len())
                .max()
                .unwrap_or(0);
            let width = (ui.available_width()).max((content as f32) * 7.2 + 48.0);
            let top = ui.cursor().min;
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(width, rows as f32 * fmt::LINE_HEIGHT),
                egui::Sense::click(),
            );
            let row = response
                .hover_pos()
                .map(|pos| ((pos.y - top.y) / fmt::LINE_HEIGHT).floor());
            if let Some(row) = row
                && row >= 0.0
                && (row as usize) < rows
            {
                let y = top.y + row * fmt::LINE_HEIGHT;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(rect.left(), y),
                        egui::vec2(rect.width(), fmt::LINE_HEIGHT),
                    ),
                    0.0,
                    theme.hover,
                );
            }
            fmt::paint_lines(ui, top, 40.0, lines, theme);
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                let at = ((pos.y - top.y) / fmt::LINE_HEIGHT).floor();
                if at >= 0.0
                    && let Some(line) = lines.get(at as usize)
                    && !line.text.is_empty()
                {
                    ui.ctx().copy_text(line.text.clone());
                }
            }
            if let Some(pos) = response.hover_pos()
                && let Some(lint) = fmt::lint_at(lines, pos, top.y)
            {
                response.clone().on_hover_text(lint.to_string());
            }
        });
}

/// Trait fin dans la couleur voulue.
fn hairline_color(ui: &mut Ui, color: egui::Color32) {
    theme::hairline(ui, color);
}

/// Réécrit méthode et URL dans le brouillon, entêtes et corps conservés.
fn rewrite_draft(text: &str, method: &str, url: &str) -> String {
    let mut lines: Vec<String> = text
        .replace("\r\n", "\n")
        .lines()
        .map(str::to_string)
        .collect();
    let target = path_and_query(url);
    let new_start = format!("{method} {target} HTTP/1.1");
    match lines.first_mut() {
        Some(first) => *first = new_start,
        None => lines.push(new_start),
    }
    lines.join("\n")
}

/// Réglages : l'état de l'application en rangées (libellé, valeur), pilotage du proxy.
pub fn settings(
    ui: &mut Ui,
    state: &serde_json::Value,
    listen_edit: &mut String,
    theme: &Theme,
) -> Option<Action> {
    let mut action = None;
    let running = state["proxy"]["running"].as_bool().unwrap_or(false);
    egui::ScrollArea::vertical()
        .id_salt("settings")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // En-tête : le nom de l'écran, en grand, comme une page de profil.
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.label(
                    RichText::new("Réglages")
                        .size(30.0)
                        .color(theme.text)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                    ui.add_space(22.0);
                    if running {
                        theme::led(ui, theme.ok);
                        ui.label(theme.label("capture active"));
                    } else {
                        theme::led(ui, theme.text_faint);
                        ui.label(theme.label("capture arrêtée"));
                    }
                });
            });
            ui.add_space(14.0);
            theme::hairline(ui, theme.stroke);

            let section = |ui: &mut Ui, title: &str| {
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.label(theme.label_weak(title));
                });
                ui.add_space(2.0);
            };

            section(ui, "Proxy");
            setting_row(ui, "Adresse d'écoute", theme, |ui| {
                // Champ éditable seulement proxy arrêté : changer de port à chaud ferait
                // croire à un proxy qui répond sur l'ancien port.
                let response = ui.add_enabled(
                    !running,
                    egui::TextEdit::singleline(listen_edit)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(200.0),
                );
                let valid = listen_edit.parse::<std::net::SocketAddr>().is_ok();
                let current = state["proxy"]["listen"].as_str().unwrap_or("");
                let apply =
                    theme::button(ui, "Appliquer", theme::ButtonKind::Small, !running && valid)
                        .clicked();
                let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (apply || enter) && valid && listen_edit != current {
                    action = Some(Action::SetListen(listen_edit.clone()));
                }
                if !valid {
                    ui.label(theme.label("adresse invalide").color(theme.danger));
                }
            });
            setting_row(ui, "État", theme, |ui| {
                theme::led(ui, if running { theme.ok } else { theme.danger });
                ui.label(
                    RichText::new(if running { "à l'écoute" } else { "arrêté" })
                        .color(if running { theme.ok } else { theme.danger }),
                );
                let started = theme::button(
                    ui,
                    if running { "Arrêter" } else { "Démarrer" },
                    theme::ButtonKind::Default,
                    true,
                )
                .clicked();
                if started {
                    action = Some(if running {
                        Action::StopProxy
                    } else {
                        Action::StartProxy
                    });
                }
            });

            section(ui, "Journal");
            setting_row(ui, "Flux capturés", theme, |ui| {
                ui.label(theme.value(state["flows"].to_string()));
            });
            setting_row(ui, "Écho", theme, |ui| {
                ui.label(theme.value(state["echo"].as_str().unwrap_or("—")));
            });

            section(ui, "Certificats");
            setting_row(ui, "Autorité", theme, |ui| {
                ui.label(
                    RichText::new(state["ca_dir"].as_str().unwrap_or("—"))
                        .monospace()
                        .size(11.0)
                        .color(theme.text_secondary),
                );
            });

            ui.add_space(30.0);
            ui.horizontal(|ui| {
                ui.add_space(22.0);
                ui.label(theme.label_weak("scorPROXY · interface native"));
            });
            ui.add_space(30.0);
        });
    action
}

/// Rangée de réglage : libellé fixe à gauche, contenu à droite, trait fin entre les rangées.
fn setting_row(ui: &mut Ui, label: &str, theme: &Theme, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(22, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([190.0, 22.0], egui::Label::new(theme.label(label)));
                ui.horizontal(|ui| content(ui));
            });
        });
    theme::hairline(ui, theme.raised);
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
    detail: Option<&scorproxy_core::capture::FlowRecord>,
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
        "inspector": detail.map(|record| json!({
            "id": record.id,
            "request_first_line": record.request_start,
            "request_headers": record.request.headers.len(),
            "response_first_line": record.response_start,
            "response_headers": record.response.as_ref().map(|response| response.message.headers.len()),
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
