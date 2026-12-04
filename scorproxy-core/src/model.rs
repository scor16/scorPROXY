//! Types HTTP partagés par le proxy, l'API et le replay.

use serde::{Deserialize, Serialize};

/// Entêtes transportés en JSON (format « header list » : ordre et doublons préservés).
pub type HeaderList = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    None,
    Text,
    Json,
    Form,
    Xml,
    Html,
    Javascript,
    Image,
    Binary,
}

/// Décide du rendu côté interface à partir du Content-Type et des octets.
pub fn kind_of(content_type: &str, body: &[u8]) -> BodyKind {
    if body.is_empty() {
        return BodyKind::None;
    }
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("json") {
        return BodyKind::Json;
    }
    if ct.contains("x-www-form-urlencoded") {
        return BodyKind::Form;
    }
    if ct.contains("html") {
        return BodyKind::Html;
    }
    if ct.contains("xml") || ct.contains("+xml") {
        return BodyKind::Xml;
    }
    if ct.contains("javascript") || ct.contains("ecmascript") {
        return BodyKind::Javascript;
    }
    if ct.starts_with("image/") || ct.starts_with("audio/") || ct.starts_with("video/") || ct.contains("font") {
        return BodyKind::Image;
    }
    match std::str::from_utf8(body) {
        Ok(text) if !is_binaryish(body) => {
            let head = text.trim_start().as_bytes().first().copied();
            match head {
                Some(b'{') | Some(b'[') => BodyKind::Json,
                Some(b'<') if text.trim_start().starts_with("<!") || text.to_ascii_lowercase().contains("<html") => {
                    BodyKind::Html
                }
                Some(b'<') => BodyKind::Xml,
                _ => BodyKind::Text,
            }
        }
        _ => BodyKind::Binary,
    }
}

fn is_binaryish(body: &[u8]) -> bool {
    body.iter().take(4096).any(|&b| b < 0x09 || (b > 0x0d && b < 0x20 && b != 0x1b))
}

pub fn header<'a>(headers: &'a HeaderList, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// `Content-Encoding` compréhensible par `encode_response`.
pub fn is_supported_encoding(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "" | "identity" | "gzip" | "x-gzip" | "deflate" | "br" | "zstd"
    )
}

/// Requête construite par l'éditeur (repeater / intruder). Corps en base64.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayRequest {
    pub method: String,
    /// URL absolue ; si `line` est fourni, elle prime (édition complète de la ligne de départ).
    pub url: String,
    #[serde(default)]
    pub headers: HeaderList,
    /// Corps brut, base64.
    #[serde(default)]
    pub body: String,
    /// Ne pas valider le certificat de l'origine (cibles de test).
    #[serde(default)]
    pub insecure_tls: bool,
    /// Ligne de départ éditée (méthode + cible + version) : permet de tester des cibles
    /// relatives à l'origine du flux.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayResponse {
    pub status: u16,
    pub reason: String,
    pub http_version: String,
    pub headers: HeaderList,
    pub body: String,
    pub size: u64,
    pub kind: BodyKind,
    pub duration_ms: f64,
    pub url: String,
    /// Ligne de départ telle que reçue (`HTTP/1.1 200 OK`).
    pub status_line: String,
    pub issues: Vec<String>,
}

pub fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()
}

/// Construit la requête d'un replay depuis un flux capturé (obs-fold replié, conformes RFC).
pub fn replay_from_record(record: &crate::capture::FlowRecord) -> ReplayRequest {
    let request = &record.request;
    let mut headers: HeaderList = request
        .headers
        .iter()
        .filter(|(name, _)| {
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "host" | "content-length" | "connection" | "transfer-encoding" | "proxy-connection" | "proxy-authorization"
            )
        })
        .cloned()
        .collect();
    headers.push(("Host".into(), host_header(&record.host, record.port, &record.scheme)));
    ReplayRequest {
        method: record.method.clone(),
        url: record.absolute_url(),
        headers,
        body: request.body.clone(),
        insecure_tls: false,
        line: None,
    }
}

pub fn host_header(host: &str, port: u16, scheme: &str) -> String {
    let default = if scheme == "https" { 443 } else { 80 };
    if port == default {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}
