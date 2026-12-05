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

/// Largeur (en caractères, hors indentation) au-delà de laquelle un conteneur JSON est écrit
/// sur plusieurs lignes : un corps court reste sur une ligne, un corps structuré devient
/// lisible. Mesure progressive : chaque conteneur est évalué au fil de l'écriture, sans
/// construire de copie intermédiaire du corps. Même valeur côté interface (`message.ts`).
const PRETTY_WIDTH: usize = 88;

#[derive(Default)]
struct Measure {
    /// Largeur courante (caractères hors indentation).
    width: usize,
    /// Largeurs au moment de l'ouverture de chaque conteneur parenté.
    starts: Vec<usize>,
    /// Au moins un conteneur fermé dépasse la largeur utile : le corps sera indenté.
    overflow: bool,
}

/// Passe 1 : mesure les conteneurs sans rien écrire.
struct MeasureFormatter(Measure);

impl MeasureFormatter {
    fn open(&mut self) {
        self.0.starts.push(self.0.width);
    }
    fn close(&mut self) {
        let start = self.0.starts.pop().unwrap_or(0);
        let width = self.0.width - start;
        self.0.overflow |= width > PRETTY_WIDTH;
        self.0.width = start + width;
    }
    fn add(&mut self, n: usize) {
        self.0.width += n;
    }
}

/// Réindente un corps JSON quand un de ses conteneurs dépasse la largeur utile ; sinon il
/// reste compact. Un corps qui n'est pas du JSON est renvoyé tel quel.
pub fn prettify_json(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    // Formateur partagé : la mesure est relevée à la fin de l'écriture.
    let measure = std::rc::Rc::new(std::cell::RefCell::new(
        MeasureFormatter(Measure::default()),
    ));
    let mut sink = Vec::new();
    let shared = Shared {
        measure: measure.clone(),
        inner: serde_json::ser::PrettyFormatter::default(),
    };
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut sink, shared,
        ))
        .ok()?;
    if !measure.borrow().0.overflow {
        return serde_json::to_string(&value).ok();
    }
    // Conteneur trop large : deuxième écriture, indentée de deux espaces.
    let measure = std::rc::Rc::new(std::cell::RefCell::new(
        MeasureFormatter(Measure::default()),
    ));
    let mut sink = Vec::new();
    let shared = Shared {
        measure,
        inner: serde_json::ser::PrettyFormatter::with_indent(b"  "),
    };
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut sink, shared,
        ))
        .ok()?;
    String::from_utf8(sink).ok()
}

/// Formateur délégué : écrit avec l'indentation demandée et mesure le conteneur courant.
struct Shared {
    measure: std::rc::Rc<std::cell::RefCell<MeasureFormatter>>,
    inner: serde_json::ser::PrettyFormatter<'static>,
}

impl serde_json::ser::Formatter for Shared {
    fn begin_array<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.measure.borrow_mut().open();
        self.inner.begin_array(writer)
    }
    fn end_array<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.measure.borrow_mut().add(1); // crochet fermant
        self.measure.borrow_mut().close();
        self.inner.end_array(writer)
    }
    fn begin_object<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.measure.borrow_mut().open();
        self.inner.begin_object(writer)
    }
    fn end_object<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.measure.borrow_mut().add(1); // accolade fermante
        self.measure.borrow_mut().close();
        self.inner.end_object(writer)
    }
    fn begin_array_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if !first {
            self.measure.borrow_mut().add(1); // virgule
        }
        self.inner.begin_array_value(writer, first)
    }
    fn begin_object_key<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if !first {
            self.measure.borrow_mut().add(1);
        }
        self.inner.begin_object_key(writer, first)
    }
    fn begin_object_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
    ) -> std::io::Result<()> {
        self.measure.borrow_mut().add(2); // « : »
        self.inner.begin_object_value(writer)
    }
    fn write_string_fragment<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        self.measure.borrow_mut().add(fragment.chars().count());
        self.inner.write_string_fragment(writer, fragment)
    }
    fn write_char_escape<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        c: serde_json::ser::CharEscape,
    ) -> std::io::Result<()> {
        self.measure.borrow_mut().add(2);
        self.inner.write_char_escape(writer, c)
    }
    fn write_number_str<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        value: &str,
    ) -> std::io::Result<()> {
        self.measure.borrow_mut().add(value.len());
        self.inner.write_number_str(writer, value)
    }
    fn write_raw_fragment<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        fragment: &str,
    ) -> std::io::Result<()> {
        self.measure.borrow_mut().add(fragment.len());
        self.inner.write_raw_fragment(writer, fragment)
    }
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
    if ct.starts_with("image/")
        || ct.starts_with("audio/")
        || ct.starts_with("video/")
        || ct.contains("font")
    {
        return BodyKind::Image;
    }
    match std::str::from_utf8(body) {
        Ok(text) if !is_binaryish(body) => {
            let head = text.trim_start().as_bytes().first().copied();
            match head {
                Some(b'{') | Some(b'[') => BodyKind::Json,
                Some(b'<')
                    if text.trim_start().starts_with("<!")
                        || text.to_ascii_lowercase().contains("<html") =>
                {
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
    body.iter()
        .take(4096)
        .any(|&b| b < 0x09 || (b > 0x0d && b < 0x20 && b != 0x1b))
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

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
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
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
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
                "host"
                    | "content-length"
                    | "connection"
                    | "transfer-encoding"
                    | "proxy-connection"
                    | "proxy-authorization"
            )
        })
        .cloned()
        .collect();
    headers.push((
        "Host".into(),
        host_header(&record.host, record.port, &record.scheme),
    ));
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

#[cfg(test)]
mod tests {
    use super::prettify_json;

    #[test]
    fn json_court_reste_sur_une_ligne() {
        assert_eq!(
            prettify_json(r#"{"a":1,"b":[true,null]}"#).as_deref(),
            Some(r#"{"a":1,"b":[true,null]}"#)
        );
    }

    #[test]
    fn json_large_est_indente() {
        let long = format!(r#"{{"a":1,"long":"{}"}}"#, "x".repeat(120));
        let out = prettify_json(&long).expect("json");
        assert!(out.contains("\n  \"a\": 1"), "{out}");
    }

    #[test]
    fn texte_non_json_inchange() {
        assert_eq!(prettify_json("bonjour"), None);
    }
}
