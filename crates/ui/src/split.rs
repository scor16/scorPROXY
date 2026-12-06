//! Poignée réglable entre deux volets : glisser change la proportion, la valeur est gardée
//! par l'appelant (aucun état caché dans le widget).

use eframe::egui::{self, Sense, Ui};

use crate::theme::Theme;

/// Épaisseur de la poignée, identique en largeur et en hauteur.
pub const WIDTH: f32 = 5.0;

/// Parts minimale et maximale d'un volet, pour qu'aucun ne disparaisse.
pub const MIN_RATIO: f32 = 0.15;
pub const MAX_RATIO: f32 = 0.85;

/// Ajuste la proportion (part du premier volet) pour que la poignée passe sous le pointeur.
/// `rect` est la zone bornant les deux volets et la poignée.
pub fn drag_to(ratio: &mut f32, rect: egui::Rect, pointer_x: f32) {
    let total = (rect.width() - WIDTH).max(1.0);
    *ratio = ((pointer_x - rect.left()) / total).clamp(MIN_RATIO, MAX_RATIO);
}

/// Dessine une poignée verticale sur toute la longueur disponible et suit le glissement.
/// Renvoie vrai pendant le geste.
pub fn vertical(ui: &mut Ui, ratio: &mut f32, theme: &Theme, bounds: egui::Rect) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(WIDTH, ui.available_height()), Sense::drag());
    if response.dragged()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
    {
        drag_to(ratio, bounds, pointer.x);
    }
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let color = if response.hovered() || response.dragged() {
        theme.accent
    } else {
        theme.stroke
    };
    ui.painter().rect_filled(rect, 0.0, color);
    response.dragged()
}
