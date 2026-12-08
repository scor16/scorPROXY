//! Éditeur d'un message HTTP : au repos, le texte est peint par le moteur TextMate (lignes
//! numérotées, une ligne par numéro) ; au clic, le champ egui prend la place pour la saisie,
//! dans le même cadre.
//!
//! Une seule mise en forme à la fois. Superposer un champ transparent sur des lignes peintes
//! supposait que les deux calculent la même position caractère par caractère : en pratique
//! les deux se chevauchaient dès qu'un texte défilait.

use eframe::egui::{self, Frame, Margin, Ui};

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

/// Défilement vertical de l'éditeur, propre au message : les lignes peintes et la poignée
/// de défilement le partagent, pour que la partie visible reste celle qu'on voit.
fn scroll_offset(ui: &mut Ui, id: egui::Id, content: f32, view: f32) -> f32 {
    let key = id.with("scroll");
    ui.ctx().data_mut(|data| {
        let offset = data
            .get_temp::<f32>(key)
            .unwrap_or(0.0)
            .clamp(0.0, (content - view).max(0.0));
        data.insert_temp(key, offset);
        offset
    })
}

/// Marge intérieure du cadre et largeur de la gouttière des numéros.
const MARGIN: f32 = 8.0;
const GUTTER: f32 = 40.0;

impl MessageEditor<'_> {
    /// Affiche le message coloré et, au clic, laisse éditer le texte dans le même cadre.
    ///
    /// Le texte au repos est peint par `fmt::paint_lines` (une ligne par numéro). En saisie,
    /// le champ egui prend la place : deux mises en forme, mais une seule à la fois, donc
    /// aucun chevauchement possible.
    pub fn show(self, ui: &mut Ui, theme: &Theme) {
        let id = ui.make_persistent_id(self.salt);
        // Le texte est coloré au repos, et pendant la frappe il n'est plus recouvert par un
        // champ egui qui afficherait le sien en blanc : le champ existe, reçoit la frappe et
        // le curseur, mais son texte reste invisible. Un clic dans le cadre le met en focus,
        // un clic ailleurs le rend.
        Frame::new()
            .fill(theme.sunken)
            .stroke(egui::Stroke::new(1.0, theme.stroke))
            .inner_margin(Margin::same(MARGIN as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(ui.available_height());
                // Rangée de sortie pour le pointeur au survol des lignes : la galley déborde
                // à droite sans décaler la peinture.
                let height = (ui.available_height() - 8.0).max(60.0);
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), height),
                    egui::Sense::click(),
                );
                {
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    let output = egui::TextEdit::multiline(self.text)
                        .id(id)
                        .font(egui::FontId::new(12.0, egui::FontFamily::Monospace))
                        .text_color(egui::Color32::TRANSPARENT)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .code_editor()
                        .show(&mut child);
                    if output.response.clicked() {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        ui.memory_mut(|memory| memory.surrender_focus(id));
                    }
                }
                {
                    let lines = match self.mode {
                        ViewMode::Pretty => fmt::draft_lines(self.text, theme),
                        ViewMode::Fancy => fmt::draft_lines_fancy(self.text, theme),
                        ViewMode::Raw => fmt::draft_lines_raw(self.text, theme),
                    };
                    // Défilement : la molette déplace le texte, les lignes hors cadre sont
                    // coupées. Une seule position sert à la fois aux lignes peintes et à la
                    // poignée du champ superposé.
                    let content = lines.len() as f32 * fmt::LINE_HEIGHT;
                    let mut offset = scroll_offset(ui, id, content, rect.height());
                    if response.hovered() {
                        let wheel = ui.ctx().input(|input| input.raw_scroll_delta.y);
                        if wheel != 0.0 {
                            let max = (content - rect.height()).max(0.0);
                            offset = (offset - wheel).clamp(0.0, max);
                            ui.ctx()
                                .data_mut(|data| data.insert_temp(id.with("scroll"), offset));
                        }
                    }
                    let mut paint = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    paint.set_clip_rect(rect);
                    fmt::paint_lines(
                        &paint,
                        rect.min - egui::vec2(0.0, offset),
                        GUTTER,
                        &lines,
                        theme,
                    );
                    if response.clicked() {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                    }
                }
            });
    }
}
