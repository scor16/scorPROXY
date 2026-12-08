//! Thème de l'interface : palette « VS Code Dark+ » de l'application Tauri et widgets
//! partagés (micro-capitales, voyants, pastilles, boutons, champs). Aucune couleur en dur
//! dans les panels.

use eframe::egui::{
    self, Color32, FontFamily, FontId, Response, RichText, Sense, Stroke, TextStyle, Ui, Visuals,
    text::LayoutJob,
};

/// Couleurs de l'interface.
pub struct Theme {
    pub bg: Color32,
    pub raised: Color32,
    pub sunken: Color32,
    pub titlebar: Color32,
    pub tabs: Color32,
    pub stroke: Color32,
    pub stroke_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub selected: Color32,
    pub hover: Color32,
    /// Syntaxe : clé, chaîne, nombre, mot-clé.
    pub syn_key: Color32,
    pub syn_string: Color32,
    pub syn_number: Color32,
    pub syn_keyword: Color32,
}

pub const DARK: Theme = Theme {
    bg: Color32::from_rgb(0x1e, 0x1e, 0x1e),
    raised: Color32::from_rgb(0x25, 0x25, 0x26),
    sunken: Color32::from_rgb(0x18, 0x18, 0x18),
    titlebar: Color32::from_rgb(0x32, 0x32, 0x33),
    tabs: Color32::from_rgb(0x2d, 0x2d, 0x2d),
    stroke: Color32::from_rgb(0x2b, 0x2b, 0x2b),
    stroke_strong: Color32::from_rgb(0x3c, 0x3c, 0x3c),
    text: Color32::from_rgb(0xd4, 0xd4, 0xd4),
    text_secondary: Color32::from_rgb(0xa8, 0xa8, 0xa8),
    text_muted: Color32::from_rgb(0x8a, 0x8a, 0x8a),
    text_faint: Color32::from_rgb(0x6a, 0x6a, 0x6a),
    accent: Color32::from_rgb(0x00, 0x7a, 0xcc),
    ok: Color32::from_rgb(0x89, 0xd1, 0x85),
    warn: Color32::from_rgb(0xcc, 0xa7, 0x00),
    danger: Color32::from_rgb(0xf1, 0x4c, 0x4c),
    selected: Color32::from_rgb(0x37, 0x37, 0x3d),
    hover: Color32::from_rgb(0x2a, 0x2a, 0x2c),
    syn_key: Color32::from_rgb(0x9c, 0xdc, 0xfe),
    syn_string: Color32::from_rgb(0xce, 0x91, 0x78),
    syn_number: Color32::from_rgb(0xb5, 0xce, 0xa8),
    syn_keyword: Color32::from_rgb(0x56, 0x9c, 0xd6),
};

impl Theme {
    /// Étiquette en micro-capitales monospace, l'identité de la barre latérale et des entêtes.
    pub fn label(&self, text: impl Into<String>) -> RichText {
        RichText::new(text.into().to_uppercase())
            .font(FontId::new(9.5, FontFamily::Monospace))
            .color(self.text_muted)
    }

    /// Variante plus discrète des micro-capitales (entêtes de table).
    pub fn label_weak(&self, text: impl Into<String>) -> RichText {
        RichText::new(text.into().to_uppercase())
            .font(FontId::new(9.0, FontFamily::Monospace))
            .color(self.text_faint)
    }

    /// Valeur monospace, en teinte secondaire.
    pub fn value(&self, text: impl Into<String>) -> RichText {
        RichText::new(text.into())
            .font(FontId::new(11.5, FontFamily::Monospace))
            .color(self.text)
    }
}

/// Applique le thème aux styles d'egui : fonds, traits, texte, sélection, espacements.
pub fn apply(ctx: &egui::Context, theme: &Theme) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = theme.bg;
    visuals.window_fill = theme.bg;
    visuals.extreme_bg_color = theme.sunken;
    visuals.faint_bg_color = theme.raised;
    visuals.override_text_color = Some(theme.text);
    visuals.selection.bg_fill = theme.accent;
    visuals.selection.stroke = Stroke::new(1.0, theme.text);
    visuals.widgets.noninteractive.bg_fill = theme.bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme.stroke);
    visuals.widgets.inactive.bg_fill = theme.raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.stroke_strong);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::ZERO;
    visuals.widgets.hovered.bg_fill = theme.hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.text_faint);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::ZERO;
    visuals.widgets.active.bg_fill = theme.selected;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme.accent);
    visuals.widgets.active.corner_radius = egui::CornerRadius::ZERO;
    visuals.widgets.open.bg_fill = theme.raised;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, theme.stroke_strong);
    visuals.window_corner_radius = egui::CornerRadius::ZERO;
    visuals.menu_corner_radius = egui::CornerRadius::ZERO;
    visuals.window_stroke = Stroke::new(1.0, theme.stroke_strong);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;
    // Thème sombre forcé : l'interface ne suit pas la préférence système, sa palette est
    // sombre par construction.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, visuals);

    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    for (at, size) in [
        (TextStyle::Body, 12.5),
        (TextStyle::Button, 10.0),
        (TextStyle::Small, 9.5),
        (TextStyle::Heading, 16.0),
    ] {
        style
            .text_styles
            .insert(at, FontId::new(size, FontFamily::Proportional));
    }
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    style.spacing.item_spacing = egui::vec2(8.0, 4.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 20.0;
    style.visuals.striped = false;
    ctx.set_style_of(egui::Theme::Dark, style);
}

/// Trait fin de 1 px sur toute la largeur disponible.
pub fn hairline(ui: &mut Ui, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

/// Trait vertical de séparation dans une rangée horizontale (barre de titre) : un seul point
/// de large. `hairline` y consommerait toute la largeur restante.
pub fn divider(ui: &mut Ui, color: Color32) {
    let height = (ui.available_height() - 4.0).clamp(8.0, 18.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, height), Sense::hover());
    ui.painter().vline(
        rect.center().x.round(),
        rect.y_range(),
        egui::Stroke::new(1.0, color),
    );
}

/// Trait vertical de 1 px, hauteur de la rangée.
pub fn vrule(ui: &mut Ui, color: Color32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, height), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

/// Voyant carré de 6 px, l'état en un point de couleur.
pub fn led(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

/// Pastille encadrée (statut HTTP, compteur), chiffres tabulaires.
pub fn pill(ui: &mut Ui, text: &str, color: Color32, border: Option<Color32>) {
    let font = FontId::new(9.5, FontFamily::Monospace);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_uppercase(), font, color);
    let size = egui::vec2((galley.size().x + 10.0).max(30.0), 16.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if let Some(border) = border {
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            0.0,
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// Bouton de l'interface : capitales monospace, cadre de 1 px, variante pleine en accent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Default,
    Solid,
    Ghost,
    Small,
}

pub fn button(ui: &mut Ui, label: &str, kind: ButtonKind, enabled: bool) -> Response {
    let theme = &DARK;
    let height = match kind {
        ButtonKind::Small => 22.0,
        _ => 28.0,
    };
    let font = FontId::new(
        if kind == ButtonKind::Small { 9.0 } else { 9.5 },
        FontFamily::Monospace,
    );
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_uppercase(), font.clone(), theme.text);
    let pad = match kind {
        ButtonKind::Small => 8.0,
        _ => 12.0,
    };
    let size = egui::vec2(galley.size().x + pad * 2.0, height);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = response.hovered();
    let (fill, stroke, color) = match kind {
        ButtonKind::Solid => {
            let fill = if hovered && enabled {
                theme.accent.linear_multiply(1.15)
            } else {
                theme.accent
            };
            (fill, Stroke::new(1.0, theme.accent), Color32::WHITE)
        }
        ButtonKind::Ghost => {
            let fill = if hovered && enabled {
                theme.hover
            } else {
                Color32::TRANSPARENT
            };
            let stroke = if hovered && enabled {
                Stroke::new(1.0, theme.stroke)
            } else {
                Stroke::NONE
            };
            (
                fill,
                stroke,
                if hovered && enabled {
                    theme.text
                } else {
                    theme.text_secondary
                },
            )
        }
        ButtonKind::Default | ButtonKind::Small => {
            let fill = if hovered && enabled {
                theme.hover
            } else {
                Color32::TRANSPARENT
            };
            let stroke = if hovered && enabled {
                Stroke::new(1.0, theme.text_faint)
            } else {
                Stroke::new(1.0, theme.stroke_strong)
            };
            (fill, stroke, theme.text)
        }
    };
    let fade = if enabled { 1.0 } else { 0.4 };
    ui.painter()
        .rect(rect, 0.0, fill, stroke, egui::StrokeKind::Inside);
    let mut job = LayoutJob::default();
    job.append(
        &label.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: color.gamma_multiply(fade),
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    if hovered && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Marquage d'une rangée cliquable (journal) : sélection en accent doux, survol en gris.
pub fn mark_row(ui: &Ui, rect: egui::Rect, selected: bool, hovered: bool) {
    if selected {
        ui.painter().rect_filled(rect, 0.0, DARK.selected);
    } else if hovered {
        ui.painter().rect_filled(rect, 0.0, DARK.hover);
    }
}
