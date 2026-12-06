//! Rendu coloré des messages HTTP : ligne de départ, entêtes (forme canonique, couleur de clé)
//! et corps selon le type (JSON, formulaire, texte). Le corps est rendu fidèlement : les
//! octets du journal restent la source, la couleur n'est qu'un `LayoutJob`.

use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, FontFamily, FontId, TextFormat};
use scorproxy_core::capture::{StoredMessage, StoredResponse};
use scorproxy_core::model::BodyKind;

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
            ..Default::default()
        },
    );
}

/// Termine la ligne courante.
pub fn newline(job: &mut LayoutJob) {
    job.append("\n", 0.0, TextFormat::default());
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

/// Corps : JSON coloré, formulaire `clé=valeur`, texte simple ; corps vide ignoré.
pub fn body(job: &mut LayoutJob, text: &str, kind: BodyKind, theme: &Theme) {
    match kind {
        BodyKind::Json => json(job, text, theme),
        BodyKind::Form => form(job, text, theme),
        _ => push(job, text, theme.text),
    }
}

/// Un fragment JSON, coloré par type (clé, chaîne, nombre, littéral).
fn paint_json_line(job: &mut LayoutJob, line: &str, theme: &Theme) {
    let bytes: Vec<char> = line.chars().collect();
    let mut index = 0;
    while index < bytes.len() {
        let ch = bytes[index];
        if ch == '"' {
            let start = index;
            index += 1;
            while index < bytes.len() {
                if bytes[index] == '\\' {
                    index += 2;
                    continue;
                }
                if bytes[index] == '"' {
                    break;
                }
                index += 1;
            }
            let end = (index + 1).min(bytes.len());
            let text: String = bytes[start..end].iter().collect();
            // Une clé est suivie de « : » (espaces tolérés).
            let rest: String = bytes[end..].iter().collect();
            let is_key = rest.trim_start().starts_with(':');
            push(
                job,
                &text,
                if is_key {
                    theme.syn_key
                } else {
                    theme.syn_string
                },
            );
            index = end;
            continue;
        }
        if (ch == '-' || ch.is_ascii_digit()) && (index == 0 || !bytes[index - 1].is_alphanumeric())
        {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_digit()
                    || matches!(bytes[index], '.' | 'e' | 'E' | '+' | '-'))
            {
                index += 1;
            }
            let text: String = bytes[start..index].iter().collect();
            push(job, &text, theme.syn_number);
            continue;
        }
        let rest = &line[index..];
        let literal = [("true", 4), ("false", 5), ("null", 4)]
            .into_iter()
            .find(|(word, _)| {
                rest.starts_with(word)
                    && !rest
                        .chars()
                        .nth(word.len())
                        .is_some_and(|c| c.is_alphanumeric())
            });
        if let Some((word, length)) = literal {
            push(job, word, theme.syn_keyword);
            index += length;
            continue;
        }
        let text: String = ch.to_string();
        push(job, &text, theme.text_secondary);
        index += 1;
    }
}

fn json(job: &mut LayoutJob, text: &str, theme: &Theme) {
    let lines: Vec<&str> = text.split('\n').collect();
    for (at, line) in lines.iter().enumerate() {
        paint_json_line(job, line, theme);
        if at + 1 < lines.len() {
            newline(job);
        }
    }
}

fn form(job: &mut LayoutJob, text: &str, theme: &Theme) {
    for pair in text.split('&') {
        match pair.split_once('=') {
            Some((key, value)) => {
                push(job, key, theme.syn_key);
                push(job, "=", theme.text_secondary);
                push(job, value, theme.syn_string);
            }
            None => push(job, pair, theme.text),
        }
        if pair.len() < text.len() {
            job.append("&", 0.0, TextFormat::default());
        }
    }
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
        Some(text) => body(&mut job, text.trim_end_matches('\n'), message.kind, theme),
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

/// Une ligne prête à afficher : son texte (pour la recherche et la copie) et son rendu.
pub struct Line {
    pub number: usize,
    pub text: String,
    pub job: LayoutJob,
}

/// Message en lignes numérotées, dans l'ordre d'un message HTTP : ligne de départ (1),
/// entêtes, ligne vide, corps. Rien ne reste vide en tête.
pub fn message_lines(
    start: &str,
    headers: &[(String, String)],
    content: Option<&str>,
    kind: BodyKind,
    theme: &Theme,
) -> Vec<Line> {
    let mut rows: Vec<(String, LayoutJob)> = Vec::new();
    let mut job = LayoutJob::default();
    start_line(&mut job, start, theme);
    rows.push((start.to_string(), job));
    for (name, value) in headers {
        let mut job = LayoutJob::default();
        header_line(&mut job, name, value, theme);
        rows.push((format!("{}: {value}", header_case(name)), job));
    }
    let mut empty = LayoutJob::default();
    empty.append("\n", 0.0, TextFormat::default());
    rows.push((String::new(), empty));
    if let Some(text) = content.filter(|text| !text.is_empty()) {
        for line in pretty_body(text, kind).split('\n') {
            let mut job = LayoutJob::default();
            body(&mut job, line, kind, theme);
            job.append("\n", 0.0, TextFormat::default());
            rows.push((line.to_string(), job));
        }
    }
    rows.into_iter()
        .enumerate()
        .map(|(index, (text, job))| Line {
            number: index + 1,
            text,
            job,
        })
        .collect()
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
