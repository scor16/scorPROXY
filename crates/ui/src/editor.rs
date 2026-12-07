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
        let mut focused = ui.memory(|memory| memory.has_focus(id));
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
                if focused {
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    let output = egui::TextEdit::multiline(self.text)
                        .id(id)
                        .font(egui::FontId::new(12.0, egui::FontFamily::Monospace))
                        .text_color(theme.text)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .code_editor()
                        .show(&mut child);
                    // La perte de focus (clic ailleurs, Échap) rend la vue colorée : on lit
                    // ce que la mémoire d'egui sait du champ pour cette image.
                    focused = output.response.has_focus();
                    if output.response.clicked_elsewhere()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        ui.memory_mut(|memory| memory.surrender_focus(id));
                        focused = false;
                    }
                }
                if !focused {
                    let lines = match self.mode {
                        ViewMode::Pretty => fmt::draft_lines(self.text, theme),
                        ViewMode::Fancy => fmt::draft_lines_fancy(self.text, theme),
                        ViewMode::Raw => fmt::draft_lines_raw(self.text, theme),
                    };
                    // Défilement : les lignes au-delà du cadre sont coupées, comme le champ
                    // de saisie qui prend leurs mêmes dimensions.
                    let visible = ((rect.height() / fmt::LINE_HEIGHT).floor() as usize).max(1);
                    let shown: Vec<fmt::Line> = lines.into_iter().take(visible).collect();
                    let mut paint = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    paint.set_clip_rect(rect);
                    fmt::paint_lines(&paint, rect.min, GUTTER, &shown, theme);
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
