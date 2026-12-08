//! Éditeur de code des messages HTTP, appuyé sur `egui_code_editor` : un champ egui réel, qui
//! gère lui-même le curseur, la sélection et le défilement, avec la coloration pendant la
//! frappe, les numéros de ligne et l'auto-complétion.
//!
//! Les couleurs viennent du thème de la coque, et la grammaire suit le type du message : HTTP
//! pour la requête, JSON pour les autres modes.

use eframe::egui;

use egui_code_editor::Color32Theme;
use egui_code_editor::Syntax;

use crate::panels::ViewMode;
use crate::theme::Theme;

/// Éditeur d'un message HTTP (ligne de départ, entêtes, corps).
pub struct MessageEditor<'a> {
    pub text: &'a mut String,
    /// Identité egui (un éditeur par onglet ou par message).
    pub salt: &'a str,
    pub mode: ViewMode,
}

/// Thème de l'éditeur, construit une fois sur la palette de la coque : fond creux, curseur
/// clair, sélection bleue, entêtes en bleu ciel, valeurs en mandarine.
fn editor_theme() -> &'static Color32Theme {
    static THEME: std::sync::OnceLock<Color32Theme> = std::sync::OnceLock::new();
    THEME.get_or_init(|| {
        let theme = &crate::theme::DARK;
        Color32Theme {
            name: "scorPROXY".into(),
            dark: true,
            bg: theme.sunken,
            cursor: theme.text,
            selection: theme.accent.gamma_multiply(0.45),
            comments: theme.text_muted,
            functions: theme.syn_key,
            keywords: theme.syn_keyword,
            literals: theme.syn_number,
            numerics: theme.syn_number,
            punctuation: theme.text_secondary,
            strs: theme.syn_string,
            types: theme.syn_key,
            special: theme.warn,
        }
    })
}

/// Grammaire d'un message HTTP : méthodes, versions et noms d'entête en couleur.
fn http_syntax() -> &'static Syntax {
    static SYNTAX: std::sync::OnceLock<Syntax> = std::sync::OnceLock::new();
    SYNTAX.get_or_init(|| {
        Syntax::new("HTTP")
            .with_case_sensitive(false)
            .with_comment("#")
            .with_comment_multiline(["\\u{0}", "\\u{0}"])
            .with_quotes(['"'])
            .with_keywords([
                "GET",
                "POST",
                "PUT",
                "PATCH",
                "DELETE",
                "HEAD",
                "OPTIONS",
                "TRACE",
                "CONNECT",
                "HTTP/1.0",
                "HTTP/1.1",
                "HTTP/2",
                "Host",
                "User-Agent",
                "Accept",
                "Accept-Encoding",
                "Accept-Language",
                "Content-Type",
                "Content-Length",
                "Content-Encoding",
                "Connection",
                "Cookie",
                "Set-Cookie",
                "Authorization",
                "Cache-Control",
                "Origin",
                "Referer",
                "Server",
                "Date",
                "ETag",
                "Location",
                "Vary",
                "Transfer-Encoding",
                "Upgrade-Insecure-Requests",
                "Sec-Fetch-Dest",
                "Sec-Fetch-Mode",
                "Sec-Fetch-Site",
                "Sec-Fetch-User",
            ])
            .with_types([
                "Host",
                "User-Agent",
                "Accept",
                "Content-Type",
                "Content-Length",
                "Cookie",
                "Authorization",
                "Server",
                "Date",
            ])
    })
}

/// Grammaire d'un corps JSON : littéraux en couleur, chaînes entre guillemets.
fn json_syntax() -> &'static Syntax {
    static SYNTAX: std::sync::OnceLock<Syntax> = std::sync::OnceLock::new();
    SYNTAX.get_or_init(|| {
        Syntax::new("JSON")
            .with_case_sensitive(true)
            .with_comment("//")
            .with_quotes(['"'])
            .with_keywords(["true", "false", "null"])
            .with_types(["true", "false", "null"])
    })
}

/// Grammaire selon le mode d'affichage.
pub fn syntax_for(mode: ViewMode) -> &'static Syntax {
    match mode {
        ViewMode::Pretty => http_syntax(),
        ViewMode::Fancy | ViewMode::Raw => json_syntax(),
    }
}

impl MessageEditor<'_> {
    /// Affiche l'éditeur dans un cadre de 1 px, avec ses numéros de ligne.
    pub fn show(self, ui: &mut egui::Ui, theme: &Theme) {
        let syntax = syntax_for(self.mode);
        egui::Frame::new()
            .fill(theme.sunken)
            .stroke(egui::Stroke::new(1.0, theme.stroke))
            .inner_margin(egui::Margin::symmetric(4, 4))
            .show(ui, |ui| {
                let mut editor = egui_code_editor::CodeEditor::default()
                    .id_source(self.salt)
                    .with_theme(editor_theme())
                    .with_fontsize(12.0)
                    .with_rows(40)
                    .with_numlines(true);
                editor.show(ui, self.text, syntax);
            });
    }
}
