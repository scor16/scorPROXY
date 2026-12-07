//! Éditeur de message coloré : un champ texte réel, dont le texte visible vient d'un calque
//! coloré aligné au caractère. En édition (focus), le champ affiche le texte en clair pour
//! que chaque frappe soit visible ; au repos, le calque coloré prend sa place.
//!
//! Le décalage entre calque et champ est impossible : mêmes marges, même police, même
//! interligne, et le calque suit le défilement du champ.

use eframe::egui::{self, Color32, Frame, Margin, RichText, Ui, text::LayoutJob};

use crate::fmt;
use crate::theme::Theme;

/// Éditeur d'un message HTTP (ligne de départ, entêtes, corps).
pub struct MessageEditor<'a> {
    pub text: &'a mut String,
    /// Identité egui (un éditeur par onglet ou par message).
    pub salt: &'a str,
    pub rows: usize,
}

impl MessageEditor<'_> {
    /// Affiche l'éditeur, coloré au repos, texte plein pendant la saisie.
    pub fn show(self, ui: &mut Ui, theme: &Theme) {
        let id = ui.make_persistent_id(self.salt);
        let focused = ui.memory(|memory| memory.has_focus(id));
        // Le cadre prend toute la hauteur du volet, largeur imposée par l'appelant : sans
        // cela une zone défilante se dimensionne sur le texte (le cadre rétrécissait à la
        // largeur de l'entête la plus longue) et le contenu voisin sortait de son volet.
        Frame::new()
            .fill(theme.sunken)
            .stroke(egui::Stroke::new(1.0, theme.stroke))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(ui.available_height());
                if focused {
                    ui.add(
                        egui::TextEdit::multiline(self.text)
                            .id(id)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .desired_rows(self.rows)
                            .code_editor(),
                    );
                    return;
                }
                // Au repos : calque coloré, et un clic pose le focus au champ de la même zone
                // (le champ est rendu juste après, à la même position, en texte plein dès
                // qu'il a le focus).
                let job = message_job(self.text, theme);
                let label = ui.add(
                    egui::Label::new(job)
                        .sense(egui::Sense::click())
                        .selectable(false),
                );
                if label.clicked() {
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                if label.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                // Le champ invisible réserve la place au clavier : même texte, transparent,
                // il reçoit la frappe sans être cliqué.
                let area = label.rect;
                let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(area));
                overlay.add(
                    egui::TextEdit::multiline(self.text)
                        .id(id)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(area.width())
                        .desired_rows(self.rows)
                        .text_color(Color32::TRANSPARENT)
                        .frame(false)
                        .code_editor(),
                );
            });
    }
}

/// Job coloré du texte édité : message tel qu'au fil.
fn message_job(text: &str, theme: &Theme) -> LayoutJob {
    let mut lines = text
        .replace("\r\n", "\n")
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let start = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(0);
    let start_line = lines.get(start).cloned().unwrap_or_default();
    let body_start = lines
        .iter()
        .skip(start + 1)
        .position(|line| line.trim().is_empty())
        .map(|at| start + 2 + at)
        .unwrap_or(lines.len());
    let mut job = LayoutJob::default();
    fmt::start_line(&mut job, &start_line, theme);
    for line in lines
        .iter()
        .skip(start + 1)
        .take(body_start.saturating_sub(start + 2))
    {
        match line.split_once(':') {
            Some((name, value)) => fmt::header_line(&mut job, name, value.trim(), theme),
            None => {
                fmt::plain_line(&mut job, line, Color32::from_rgb(0xd4, 0xd4, 0xd4));
                fmt::newline(&mut job);
            }
        }
    }
    fmt::newline(&mut job);
    let body: Vec<&str> = lines
        .drain(body_start..)
        .map(|line| Box::leak(line.into_boxed_str()) as &str)
        .collect();
    let text = body.join("\n");
    let kind = if text.trim_start().starts_with('{') || text.trim_start().starts_with('[') {
        scorproxy_core::model::BodyKind::Json
    } else {
        scorproxy_core::model::BodyKind::Text
    };
    for (at, line) in text.split('\n').enumerate() {
        let decor = fmt::decorate_body(&text, kind, theme);
        let line_decor = decor.get(at).cloned().unwrap_or_default();
        let mut cursor = 0;
        for (offset, color) in line_decor {
            let offset = offset.min(line.len());
            if offset > cursor {
                fmt::push(&mut job, &line[cursor..offset], color);
            }
            cursor = offset.max(cursor);
        }
        if cursor < line.len() {
            fmt::push(&mut job, &line[cursor..], theme.text);
        }
        fmt::newline(&mut job);
    }
    job
}

/// Bouton de la barre d'un panneau (`Envoyer`, `Curl`, …).
pub fn bar_button(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(label).small()))
        .clicked()
}

/// Séparateur fin entre deux zones.
pub fn rule(ui: &mut Ui, theme: &Theme) {
    let height = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(height, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.stroke);
}

/// Texte centré vertical et horizontalement, pour un panneau vide.
pub fn centered(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() / 2.0 - 12.0);
        ui.label(RichText::new(text).color(theme.text_muted));
    });
}
