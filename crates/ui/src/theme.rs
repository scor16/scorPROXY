//! Thème de l'interface : reprise de la palette « VS Code Dark+ » de l'application Tauri,
//! en tokens d'egui. Aucune couleur en dur dans les panels.

use eframe::egui::Color32;

/// Couleurs de l'interface.
pub struct Theme {
    pub bg: Color32,
    pub raised: Color32,
    pub sunken: Color32,
    pub titlebar: Color32,
    pub stroke: Color32,
    pub stroke_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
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
    stroke: Color32::from_rgb(0x2b, 0x2b, 0x2b),
    stroke_strong: Color32::from_rgb(0x3c, 0x3c, 0x3c),
    text: Color32::from_rgb(0xd4, 0xd4, 0xd4),
    text_secondary: Color32::from_rgb(0xa8, 0xa8, 0xa8),
    text_muted: Color32::from_rgb(0x8a, 0x8a, 0x8a),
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

/// Applique le thème aux styles d'egui : fonds, traits, textek, sélection.
pub fn apply(ctx: &eframe::egui::Context, theme: &Theme) {
    use eframe::egui::{FontFamily, FontId, TextStyle, Visuals};
    let mut visuals = Visuals::dark();
    visuals.panel_fill = theme.bg;
    visuals.window_fill = theme.bg;
    visuals.extreme_bg_color = theme.sunken;
    visuals.faint_bg_color = theme.raised;
    visuals.override_text_color = Some(theme.text);
    visuals.selection.bg_fill = theme.selected;
    visuals.selection.stroke.color = theme.text;
    visuals.widgets.noninteractive.bg_fill = theme.bg;
    visuals.widgets.noninteractive.bg_stroke.color = theme.stroke;
    visuals.widgets.inactive.bg_fill = theme.raised;
    visuals.widgets.inactive.bg_stroke.color = theme.stroke_strong;
    visuals.widgets.hovered.bg_fill = theme.hover;
    visuals.widgets.hovered.bg_stroke.color = theme.stroke_strong;
    visuals.widgets.active.bg_fill = theme.selected;
    visuals.widgets.active.bg_stroke.color = theme.accent;
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    let mono = FontId::new(12.0, FontFamily::Monospace);
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(TextStyle::Monospace, mono.clone());
    style
        .text_styles
        .insert(TextStyle::Small, FontId::new(10.0, FontFamily::Monospace));
    style.spacing.item_spacing = eframe::egui::vec2(8.0, 4.0);
    ctx.set_style(style);
}
