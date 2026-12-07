//! Rendu coloré des messages HTTP : ligne de départ, entêtes (forme canonique, couleur de clé)
//! et corps selon le type (JSON, formulaire, texte). Le corps est rendu fidèlement : les
//! octets du journal restent la source, la couleur n'est qu'un `LayoutJob`.

use eframe::egui::epaint::text::TextWrapping;
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Color32, FontFamily, FontId, TextFormat, Ui};
use scorproxy_core::capture::{StoredMessage, StoredResponse};
use scorproxy_core::model::BodyKind;

use crate::panels::ViewMode;
use crate::theme::Theme;

/// Casse canonique d'un nom d'entête (`host` → `Host`, `sec-ch-ua` → `Sec-CH-UA`).
pub fn header_case(name: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("accept", "Accept"),
        ("accept-encoding", "Accept-Encoding"),
        ("accept-language", "Accept-Language"),
        ("cache-control", "Cache-Control"),
        ("connection", "Connection"),
        ("content-encoding", "Content-Encoding"),
        ("content-length", "Content-Length"),
        ("content-type", "Content-Type"),
        ("cookie", "Cookie"),
        ("date", "Date"),
        ("etag", "ETag"),
        ("host", "Host"),
        ("last-modified", "Last-Modified"),
        ("location", "Location"),
        ("origin", "Origin"),
        ("referer", "Referer"),
        ("sec-ch-ua", "Sec-CH-UA"),
        ("sec-ch-ua-mobile", "Sec-CH-UA-Mobile"),
        ("sec-ch-ua-platform", "Sec-CH-UA-Platform"),
        ("sec-fetch-dest", "Sec-Fetch-Dest"),
        ("sec-fetch-mode", "Sec-Fetch-Mode"),
        ("sec-fetch-site", "Sec-Fetch-Site"),
        ("sec-fetch-user", "Sec-Fetch-User"),
        ("server", "Server"),
        ("set-cookie", "Set-Cookie"),
        ("transfer-encoding", "Transfer-Encoding"),
        ("upgrade-insecure-requests", "Upgrade-Insecure-Requests"),
        ("user-agent", "User-Agent"),
        ("vary", "Vary"),
        ("x-frame-options", "X-Frame-Options"),
        ("x-content-type-options", "X-Content-Type-Options"),
    ];
    let lower = name.trim().to_ascii_lowercase();
    if let Some((_, canonical)) = KNOWN.iter().find(|(key, _)| *key == lower) {
        return (*canonical).to_string();
    }
    name.split('-')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Ajoute un morceau coloré, sans retour à la ligne.
pub fn plain_line(job: &mut LayoutJob, text: &str, color: Color32) {
    push(job, text, color);
}

/// Ajoute un morceau coloré.
pub fn push(job: &mut LayoutJob, text: &str, color: Color32) {
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: mono(12.0),
            color,
            line_height: Some(LINE_HEIGHT),
            ..Default::default()
        },
    );
}

/// Hauteur d'une ligne de message : le texte seul, pas l'interligne d'élément egui.
pub const LINE_HEIGHT: f32 = 17.0;

/// Termine la ligne courante.
pub fn newline(job: &mut LayoutJob) {
    job.append(
        "\n",
        0.0,
        TextFormat {
            line_height: Some(LINE_HEIGHT),
            ..Default::default()
        },
    );
}

/// Une ligne d'entête (`Nom: valeur`), nom en couleur de clé.
pub fn header_line(job: &mut LayoutJob, name: &str, value: &str, theme: &Theme) {
    push(job, &header_case(name), theme.syn_key);
    push(job, ": ", theme.text_secondary);
    push(job, value, theme.text);
    newline(job);
}

/// Ligne de départ : méthode ou statut en bleu clair, version en bleu foncé.
pub fn start_line(job: &mut LayoutJob, line: &str, theme: &Theme) {
    let words: Vec<&str> = line.split_whitespace().collect();
    let version_at = words.iter().position(|word| word.starts_with("HTTP/"));
    for (at, word) in words.iter().enumerate() {
        let color = if Some(at) == version_at {
            theme.syn_keyword
        } else if at == 0 || (version_at == Some(0) && at == 2) {
            theme.syn_key
        } else {
            theme.text
        };
        if at > 0 {
            push(job, " ", theme.text);
        }
        push(job, word, color);
    }
    newline(job);
}

/// Décorations d'une ligne, prêtes pour `LayoutJob::sections` : texte, position de début
/// en octets et couleur.
pub type Decor = Vec<(usize, Color32)>;

/// Grammaires chargées une fois (JSON, Diff, XML, HTML, CSS, JavaScript).
fn syntaxes() -> &'static syntect::parsing::SyntaxSet {
    static SET: std::sync::OnceLock<syntect::parsing::SyntaxSet> = std::sync::OnceLock::new();
    SET.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines)
}

/// Thème construit sur la palette de l'interface : la coloration garde les teintes de la
/// coque (clés bleu ciel, chaînes mandarine, nombres vert, mots-clés bleu foncé). Le thème
/// est monté en structures syntect plutôt qu'en YAML : pas de dépendance de parsing.
fn textmate_theme() -> &'static syntect::highlighting::Theme {
    static THEME: std::sync::OnceLock<syntect::highlighting::Theme> = std::sync::OnceLock::new();
    THEME.get_or_init(|| {
        use syntect::highlighting::{
            Color, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
        };
        let theme = &crate::theme::DARK;
        let color = |color: Color32| Color {
            r: color.r(),
            g: color.g(),
            b: color.b(),
            a: 0xff,
        };
        let rule = |scope: &str, tone: Color32| ThemeItem {
            scope: scope.parse::<ScopeSelectors>().expect("sélecteur de scope"),
            style: StyleModifier {
                foreground: Some(color(tone)),
                ..Default::default()
            },
        };
        Theme {
            name: Some("scorPROXY".into()),
            author: None,
            settings: ThemeSettings {
                foreground: Some(color(theme.text)),
                background: Some(color(theme.sunken)),
                selection: Some(color(theme.selected)),
                caret: Some(color(theme.text)),
                ..Default::default()
            },
            scopes: vec![
                rule("string", theme.syn_string),
                rule("constant", theme.syn_number),
                rule(
                    "entity, support.type.property-name, meta.structure.dictionary.key",
                    theme.syn_key,
                ),
                rule("keyword, storage", theme.syn_keyword),
                rule("comment", theme.text_muted),
                rule("punctuation", theme.text_secondary),
                rule("markup.inserted", theme.ok),
                rule("markup.deleted", theme.danger),
            ],
        }
    })
}

/// Décore un corps avec le moteur TextMate : la grammaire suit le type du corps. La
/// coloration suit l'indentation et les échappements, une chaîne JSON `"a\nb"` reste une
/// chaîne sur une seule ligne. Le texte est passé au moteur en un bloc, puis découpé par
/// `\n` : surligner ligne par ligne rejouerait l'analyse de l'indentation à chaque ligne.
pub fn decorate_body(text: &str, kind: BodyKind, theme: &Theme) -> Vec<Decor> {
    let extension = match kind {
        BodyKind::Json => "json",
        BodyKind::Form => return decorate_form(text, theme),
        _ => return decorate_plain(text, theme),
    };
    let Some(syntax) = syntaxes().find_syntax_by_extension(extension) else {
        return decorate_plain(text, theme);
    };
    let mut highlighter = syntect::easy::HighlightLines::new(syntax, textmate_theme());
    let input = format!("{text}\n");
    let Ok(ranges) = highlighter.highlight_line(&input, syntaxes()) else {
        return decorate_plain(text, theme);
    };
    // Un segment par ligne ; `column` est la position dans la ligne courante.
    let mut out = vec![Decor::new()];
    let mut column = 0;
    for (style, piece) in ranges {
        for (index, part) in piece.split('\n').enumerate() {
            if index > 0 {
                out.push(Decor::new());
                column = 0;
            }
            if !part.is_empty() {
                out.last_mut()
                    .expect("ligne courante")
                    .push((column, color_of(style.foreground, theme)));
                column += part.len();
            }
        }
    }
    out
}

/// Couleur d'un style syntect, `text` quand le style n'en donne aucune.
fn color_of(color: syntect::highlighting::Color, theme: &Theme) -> Color32 {
    match color.a {
        0 => theme.text,
        _ => Color32::from_rgb(color.r, color.g, color.b),
    }
}

/// Formulaire `clé=valeur&…` : clés en bleu ciel, valeurs en mandarine, séparateurs en gris.
fn decorate_form(text: &str, theme: &Theme) -> Vec<Decor> {
    text.split('\n')
        .map(|line| {
            let mut decor = Decor::new();
            let mut at = 0;
            for (index, pair) in line.split('&').enumerate() {
                if index > 0 {
                    decor.push((at, theme.text_secondary));
                    at += 1;
                }
                match pair.split_once('=') {
                    Some((key, value)) => {
                        decor.push((at, theme.syn_key));
                        at += key.len();
                        decor.push((at, theme.text_secondary));
                        at += 1;
                        decor.push((at, theme.syn_string));
                        at += value.len();
                    }
                    None => {
                        decor.push((at, theme.text));
                        at += pair.len();
                    }
                }
            }
            decor
        })
        .collect()
}

fn decorate_plain(text: &str, theme: &Theme) -> Vec<Decor> {
    text.split('\n').map(|_| vec![(0, theme.text)]).collect()
}

/// Texte lisible d'un corps stocké (base64 → UTF-8 quand c'est du texte).
pub fn body_text(message: &StoredMessage) -> Option<String> {
    let bytes = scorproxy_core::model::base64_decode(&message.body)?;
    match message.kind {
        BodyKind::Binary | BodyKind::Image => None,
        _ => Some(String::from_utf8_lossy(&bytes).to_string()),
    }
}

/// Un message complet : ligne de départ, entêtes, ligne vide, corps.
pub fn message_job(start: &str, message: &StoredMessage, theme: &Theme) -> LayoutJob {
    let mut job = LayoutJob::default();
    start_line(&mut job, start, theme);
    for (name, value) in &message.headers {
        header_line(&mut job, name, value, theme);
    }
    job.append("\n", 0.0, TextFormat::default());
    match body_text(message) {
        Some(text) => {
            let text = pretty_body(text.trim_end_matches('\n'), message.kind);
            for (at, line) in text.split('\n').enumerate() {
                let decor = decorate_body(&text, message.kind, theme);
                let line_decor = decor.get(at).cloned().unwrap_or_default();
                let mut cursor = 0;
                for (offset, color) in line_decor.iter().copied() {
                    let offset = offset.min(line.len());
                    if offset > cursor {
                        job.append(&line[cursor..offset], 0.0, format(color));
                    }
                    cursor = offset.max(cursor);
                }
                if cursor < line.len() {
                    job.append(&line[cursor..], 0.0, format(theme.text));
                }
                newline(&mut job);
            }
            job.sections.pop();
            job.text.pop();
        }
        None => push(
            &mut job,
            &format!("[{} octets binaires]", message.size),
            theme.text_muted,
        ),
    }
    job
}

/// Démarrage de la réponse (`HTTP/1.1 200 OK`).
pub fn response_job(response: &StoredResponse, theme: &Theme) -> LayoutJob {
    message_job(
        &format!(
            "{} {} {}",
            response.http_version, response.status, response.reason
        ),
        &response.message,
        theme,
    )
}

/// Largeur au-delà de laquelle un corps JSON est indenté (même règle que la v0).
const JSON_WIDTH: usize = 88;

/// Largeur du plus large conteneur d'une valeur JSON (sans indentation).
fn widest_container(value: &serde_json::Value) -> usize {
    let own = value.to_string().len();
    let inner = match value {
        serde_json::Value::Array(items) => items
            .iter()
            .map(widest_container)
            .max()
            .map(|inner| if inner > 0 { inner + 2 } else { 0 })
            .unwrap_or(0),
        serde_json::Value::Object(entries) => entries
            .iter()
            .map(|(key, item)| key.len() + 2 + widest_container(item) + 3)
            .max()
            .unwrap_or(0),
        _ => 0,
    };
    own.max(inner)
}

/// Corps Pretty : JSON reformaté sur deux espaces s'il dépasse la largeur de lecture,
/// compact s'il tient sur une ligne. Les autres corps restent tels quels.
pub fn pretty_body(text: &str, kind: BodyKind) -> String {
    if kind != BodyKind::Json {
        return text.to_string();
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => {
            let compact = value.to_string();
            if widest_container(&value) > JSON_WIDTH {
                serde_json::to_string_pretty(&value).unwrap_or(compact)
            } else {
                compact
            }
        }
        Err(_) => text.to_string(),
    }
}

/// Une ligne prête à afficher : son texte (pour la recherche et la copie), sa mise en
/// forme colorée et une éventuelle anomalie de lint.
#[derive(Clone)]
pub struct Line {
    pub number: usize,
    pub text: String,
    pub job: LayoutJob,
    pub lint: Option<String>,
}

/// Message en lignes numérotées (mode Pretty par défaut) : voir `message_lines_with`.
pub fn message_lines(
    start: &str,
    headers: &[(String, String)],
    content: Option<&str>,
    kind: BodyKind,
    theme: &Theme,
) -> Vec<Line> {
    message_lines_with(start, headers, content, kind, ViewMode::Pretty, theme)
}

/// Message en lignes numérotées, dans l'ordre d'un message HTTP : ligne de départ (1),
/// entêtes, ligne vide, corps. Rien ne reste vide en tête. Le corps est coloré par le
/// moteur TextMate.
///
/// - Pretty : entêtes `Nom: valeur`, corps replié s'il dépasse la largeur de lecture ;
/// - Fancy : entêtes alignés en colonnes, corps toujours replié ;
/// - Raw : texte tel qu'au fil, sans couleur.
pub fn message_lines_with(
    start: &str,
    headers: &[(String, String)],
    content: Option<&str>,
    kind: BodyKind,
    mode: ViewMode,
    theme: &Theme,
) -> Vec<Line> {
    // Une valeur multi-lignes (entité HTTP repliée) est coupée en entêtes successives : une
    // ligne affichée, un numéro, comme le ferait un client.
    let mut flat: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let mut parts = value.split('\n');
        flat.push((name.clone(), parts.next().unwrap_or_default().to_string()));
        for part in parts {
            flat.push((String::new(), part.to_string()));
        }
    }
    let body_text = content.map(|text| match mode {
        ViewMode::Pretty => pretty_body(text, kind),
        ViewMode::Fancy => fancy_body(text, kind),
        ViewMode::Raw => text.to_string(),
    });
    let body_text = body_text.as_deref().filter(|text| !text.is_empty());
    let decor = match (body_text, mode) {
        (Some(text), ViewMode::Raw) => {
            let _ = text;
            None
        }
        (Some(text), _) => Some(decorate_body(text, kind, theme)),
        (None, _) => None,
    };
    let lint = match (body_text, kind, mode) {
        (Some(text), BodyKind::Json, mode) if mode != ViewMode::Raw => json_lint(text),
        _ => Vec::new(),
    };
    let mut rows: Vec<(String, LayoutJob, Option<String>)> = Vec::new();
    let mut job = LayoutJob::default();
    start_line(&mut job, start, theme);
    rows.push((start.to_string(), job, None));
    let name_width = flat.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    for (name, value) in &flat {
        let mut job = LayoutJob::default();
        let display = if name.is_empty() {
            value.clone()
        } else if mode == ViewMode::Fancy {
            let name = header_case(name);
            let pad = " ".repeat(name_width.saturating_sub(name.len()) + 2);
            let text = format!("{name}{pad}{value}");
            push(&mut job, &name, theme.syn_key);
            push(&mut job, &pad, theme.text);
            push(&mut job, value, theme.text);
            text
        } else {
            header_line(&mut job, name, value, theme);
            format!("{}: {value}", header_case(name))
        };
        rows.push((display, job, None));
    }
    let mut empty = LayoutJob::default();
    empty.append(" ", 0.0, format(theme.text));
    rows.push((String::new(), empty, None));
    if let Some(text) = body_text {
        for (at, line) in text.split('\n').enumerate() {
            let mut job = LayoutJob {
                wrap: TextWrapping::no_max_width(),
                ..Default::default()
            };
            if mode == ViewMode::Raw {
                push(&mut job, line, theme.text);
            } else {
                let mut decor = decor
                    .as_ref()
                    .and_then(|lines| lines.get(at))
                    .cloned()
                    .unwrap_or_else(|| vec![(0, theme.text)]);
                if decor.is_empty() {
                    decor.push((0, theme.text));
                }
                let mut cursor = 0;
                for (offset, color) in decor {
                    let offset = offset.min(line.len());
                    if offset > cursor {
                        job.append(&line[cursor..offset], 0.0, format(color));
                    }
                    cursor = offset.max(cursor);
                }
                if cursor < line.len() {
                    let color = job
                        .sections
                        .last()
                        .map(|section| section.format.color)
                        .unwrap_or(theme.text);
                    job.append(&line[cursor..], 0.0, format(color));
                }
            }
            let row_lint = lint.get(at).and_then(|lint| lint.clone());
            rows.push((line.to_string(), job, row_lint));
        }
    }
    rows.into_iter()
        .enumerate()
        .map(|(index, (text, job, lint))| Line {
            number: index + 1,
            text,
            job,
            lint,
        })
        .collect()
}

/// Peint des lignes numérotées : gouttière, texte, fond de ligne fautive.
///
/// Chaque ligne est posée à la main à `y = i × LINE_HEIGHT` : une ligne dont le texte contient
/// encore un saut (entité HTTP multi-lignes, corps non découpé) ne décale pas les suivantes,
/// et le rendu coïncide exactement avec le champ de saisie superposé.
pub fn paint_lines(ui: &Ui, at: egui::Pos2, gutter: f32, lines: &[Line], theme: &Theme) {
    for (row, line) in lines.iter().enumerate() {
        let y = at.y + row as f32 * LINE_HEIGHT;
        let galley = ui.painter().layout_job(line.job.clone());
        let number = ui.painter().layout_no_wrap(
            line.number.to_string(),
            FontId::new(9.5, FontFamily::Monospace),
            theme.text_faint,
        );
        ui.painter().galley(
            egui::pos2(
                at.x + gutter - 8.0 - number.size().x,
                y + (LINE_HEIGHT - number.size().y) / 2.0,
            ),
            number,
            theme.text_faint,
        );
        if line.lint.is_some() {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(at.x, y),
                    egui::vec2(galley.size().x + gutter, LINE_HEIGHT),
                ),
                0.0,
                theme.danger.gamma_multiply(0.12),
            );
            let marker = ui.painter().layout_no_wrap(
                "●".to_string(),
                FontId::new(9.0, FontFamily::Proportional),
                theme.danger,
            );
            ui.painter().galley(
                egui::pos2(at.x + 2.0, y + (LINE_HEIGHT - marker.size().y) / 2.0),
                marker,
                theme.danger,
            );
        }
        ui.painter()
            .galley(egui::pos2(at.x + gutter + 8.0, y), galley, theme.text);
    }
}

/// Lint de la ligne sous le pointeur (explication de l'erreur JSON).
pub fn lint_at(lines: &[Line], at: egui::Pos2, top: f32) -> Option<&str> {
    let row = ((at.y - top) / LINE_HEIGHT).floor();
    if row < 0.0 {
        return None;
    }
    lines
        .get(row as usize)
        .and_then(|line| line.lint.as_deref())
}

/// Corps Fancy : JSON toujours replié sur deux espaces, un élément par ligne.
pub fn fancy_body(text: &str, kind: BodyKind) -> String {
    if kind != BodyKind::Json {
        return text.to_string();
    }
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| text.to_string())
}

/// Lignes d'un brouillon de replay (texte éditable) en Pretty.
pub fn draft_lines(text: &str, theme: &Theme) -> Vec<Line> {
    draft_lines_in(text, ViewMode::Pretty, theme)
}

/// Lignes d'un brouillon de replay, entêtes alignés.
pub fn draft_lines_fancy(text: &str, theme: &Theme) -> Vec<Line> {
    draft_lines_in(text, ViewMode::Fancy, theme)
}

/// Lignes d'un brouillon de replay, sans couleur.
pub fn draft_lines_raw(text: &str, theme: &Theme) -> Vec<Line> {
    draft_lines_in(text, ViewMode::Raw, theme)
}

fn draft_lines_in(text: &str, mode: ViewMode, theme: &Theme) -> Vec<Line> {
    let mut lines = text
        .replace("\r\n", "\n")
        .lines()
        .map(str::to_string)
        .collect::<Vec<_>>();
    let start_at = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(0);
    let start = lines.get(start_at).cloned().unwrap_or_default();
    let headers_end = lines
        .iter()
        .enumerate()
        .skip(start_at + 1)
        .find(|(_, line)| line.trim().is_empty())
        .map(|(at, _)| at)
        .unwrap_or(lines.len());
    let headers: Vec<(String, String)> = lines[start_at + 1..headers_end]
        .iter()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    let body = lines.drain(headers_end..).collect::<Vec<_>>().join("\n");
    let kind = if body.trim_start().starts_with('{') || body.trim_start().starts_with('[') {
        BodyKind::Json
    } else {
        BodyKind::Text
    };
    message_lines_with(&start, &headers, Some(&body), kind, mode, theme)
}

fn format(color: Color32) -> TextFormat {
    TextFormat {
        font_id: mono(12.0),
        color,
        line_height: Some(LINE_HEIGHT),
        ..Default::default()
    }
}

/// Lignes d'un message stocké (texte lisible, sinon mention des octets binaires).
pub fn stored_lines(start: &str, message: &StoredMessage, theme: &Theme) -> Vec<Line> {
    let text = body_text(message);
    message_lines(
        start,
        &message.headers,
        text.as_deref().map(|text| text.trim_end_matches('\n')),
        message.kind,
        theme,
    )
}

/// Lint d'un corps JSON : une entrée par ligne du corps, l'erreur sur la ligne fautive.
///
/// Le corps affiché est déjà relu par `serde_json` quand il est du JSON valide. En cas
/// d'erreur, la ligne est pointée et la ligne fautive surlignée : c'est la ligne en trop,
/// la virgule oubliée ou la valeur non échappée, avant de rejouer la requête.
pub fn json_lint(text: &str) -> Vec<Option<String>> {
    let mut lint: Vec<Option<String>> = vec![None; text.split('\n').count()];
    if let Err(error) = serde_json::from_str::<serde_json::Value>(text) {
        // serde_json compte les lignes à partir de zéro (`line == 1` : première ligne).
        let line = error
            .line()
            .saturating_sub(1)
            .min(lint.len().saturating_sub(1));
        if let Some(slot) = lint.get_mut(line) {
            *slot = Some(format!("JSON invalide : {}", error));
        }
    }
    lint
}
