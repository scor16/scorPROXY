//! Le rendu et l'édition passent par le même chemin : chaque ligne du message est peinte par
//! le moteur TextMate (voir `fmt`). Le champ de saisie est superposé aux lignes exactement
//! (même origine, même interligne, même police), transparent au repos et plein pendant la
//! frappe.
//!
//! Afficher et éditer dans deux mises en forme différentes était la source des écarts : une
//! ligne affichée dans une galley n'est jamais à la position attendue par un champ texte.

use eframe::egui::{self, Color32, Frame, Margin, Ui};

use crate::fmt;
use crate::panels::ViewMode;
use crate::theme::Theme;

/// Éditeur d'un message HTTP (ligne de départ, entêtes, corps).
pub struct MessageEditor<'a> {
    pub text: &'a mut String,
    /// Identité egui (un éditeur par onglet ou par message).
    pub salt: &'a str,
    pub mode: ViewMode,
}

/// Marge intérieure du cadre et largeur de la gouttière des numéros.
const MARGIN: f32 = 8.0;
const GUTTER: f32 = 40.0;

impl MessageEditor<'_> {
    /// Affiche le message et le champ de saisie superposés.
    pub fn show(self, ui: &mut Ui, theme: &Theme) {
        let id = ui.make_persistent_id(self.salt);
        let focused = ui.memory(|memory| memory.has_focus(id));
        Frame::new()
            .fill(theme.sunken)
            .stroke(egui::Stroke::new(1.0, theme.stroke))
            .inner_margin(Margin::same(MARGIN as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(ui.available_height());
                let lines = match self.mode {
                    ViewMode::Pretty => fmt::draft_lines(self.text, theme),
                    ViewMode::Fancy => fmt::draft_lines_fancy(self.text, theme),
                    ViewMode::Raw => fmt::draft_lines_raw(self.text, theme),
                };
                let origin = ui.cursor().min;
                let width = ui.available_width();
                // Hauteur fixée par les lignes : le champ prend exactement la même place.
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(width, lines.len() as f32 * fmt::LINE_HEIGHT + 4.0),
                    egui::Sense::click(),
                );
                fmt::paint_lines(ui, rect.min, GUTTER, &lines, theme);
                if response.clicked() && !focused {
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                }
                // Le champ couvre le texte au-dessus des lignes peintes : transparent au
                // repos (les couleurs et la gouttière restent visibles), plein en saisie.
                let text_width = (width - GUTTER - 8.0).max(40.0);
                let mut overlay = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_min_size(
                            origin + egui::vec2(GUTTER + 8.0, 0.0),
                            egui::vec2(text_width, rect.height()),
                        ))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let text_color = if focused {
                    theme.text
                } else {
                    Color32::TRANSPARENT
                };
                overlay.add_sized(
                    egui::vec2(text_width, rect.height()),
                    egui::TextEdit::multiline(self.text)
                        .id(id)
                        .font(egui::FontId::new(12.0, egui::FontFamily::Monospace))
                        .text_color(text_color)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .code_editor(),
                );
            });
    }
}
