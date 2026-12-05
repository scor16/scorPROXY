//! Journal de trafic partagé entre le proxy et l'API.
//!
//! Les flux sont indexés par `id` ; l'ordre du journal suit `seq`. Les corps sont stockés
//! bruts (octets) et transportés en base64 par l'API : un replay doit pouvoir renvoyer
//! exactement ce qui a été observé, sans conversion texte destructive.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::model::{kind_of, BodyKind, HeaderList};

pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

pub fn status_text(code: u16) -> &'static str {
    match code {
        100 => "Continue",
        101 => "Switching Protocols",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        _ => "Unknown",
    }
}

/// Message HTTP stocké : entêtes ordonnés + corps brut (base64) + télémétrie.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredMessage {
    pub headers: HeaderList,
    pub body: String,
    pub size: u64,
    pub kind: BodyKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl StoredMessage {
    pub fn new(headers: HeaderList, body: &[u8]) -> Self {
        let content_type = crate::model::header(&headers, "content-type")
            .unwrap_or_default()
            .to_string();
        let kind = kind_of(&content_type, body);
        // JSON structuré : le corps stocké avec sa forme lisible (indentée au-delà de la
        // largeur utile), le message du fil reste disponible pour le replay par sa taille.
        let readable = match (kind, std::str::from_utf8(body)) {
            (crate::model::BodyKind::Json, Ok(text)) => {
                crate::model::prettify_json(text).map(String::into_bytes)
            }
            _ => None,
        };
        let stored = readable.unwrap_or_else(|| body.to_vec());
        Self {
            headers,
            body: crate::model::base64_encode(&stored),
            size: body.len() as u64,
            kind,
            duration_ms: None,
            error: None,
        }
    }

    pub fn raw(&self) -> Vec<u8> {
        crate::model::base64_decode(&self.body).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredResponse {
    pub status: u16,
    pub reason: String,
    pub http_version: String,
    #[serde(flatten)]
    pub message: StoredMessage,
}

/// Ligne compacte du journal (sans les corps).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSummary {
    pub id: u64,
    pub seq: u64,
    pub timestamp: i64,
    pub method: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub target: String,
    pub status: Option<u16>,
    pub status_text: String,
    pub duration_ms: Option<f64>,
    pub request_size: u64,
    pub response_size: u64,
    pub client: String,
}

impl FlowSummary {
    pub fn url(&self) -> String {
        let default = if self.scheme == "https" { 443 } else { 80 };
        let authority = if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        format!("{}://{}{}", self.scheme, authority, self.target)
    }
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    #[serde(flatten)]
    pub summary: FlowSummary,
    pub request_start: String,
    pub response_start: String,
    pub request: StoredMessage,
    pub response: Option<StoredResponse>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FlowRecord {
    pub id: u64,
    pub seq: u64,
    pub timestamp: i64,
    pub method: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub target: String,
    pub client: String,
    pub request_start: String,
    pub request: StoredMessage,
    pub response_start: String,
    pub response: Option<StoredResponse>,
    pub issues: Vec<String>,
    pub started_at: Option<Instant>,
}

impl FlowRecord {
    pub fn summary(&self) -> FlowSummary {
        FlowSummary {
            id: self.id,
            seq: self.seq,
            timestamp: self.timestamp,
            method: self.method.clone(),
            scheme: self.scheme.clone(),
            host: self.host.clone(),
            port: self.port,
            target: self.target.clone(),
            status: self.response.as_ref().map(|r| r.status),
            status_text: self
                .response
                .as_ref()
                .map(|r| r.reason.clone())
                .unwrap_or_else(|| "En cours".into()),
            duration_ms: self.response.as_ref().and_then(|r| r.message.duration_ms),
            request_size: self.request.size,
            response_size: self.response.as_ref().map(|r| r.message.size).unwrap_or(0),
            client: self.client.clone(),
        }
    }

    pub fn to_flow(&self) -> Flow {
        Flow {
            summary: self.summary(),
            request_start: self.request_start.clone(),
            response_start: self.response_start.clone(),
            request: self.request.clone(),
            response: self.response.clone(),
            issues: self.issues.clone(),
        }
    }

    pub fn absolute_url(&self) -> String {
        self.summary().url()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Event {
    FlowStarted { flow: FlowSummary },
    FlowCompleted { flow: FlowSummary },
    FlowFailed { flow: FlowSummary },
    FlowDeleted { id: u64 },
    FlowsCleared,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    order: VecDeque<u64>,
    flows: HashMap<u64, FlowRecord>,
}

/// Journal en mémoire borné (les `capacity` flux les plus récents).
///
/// Le journal détient le port de l'API locale : une relance de l'application réutilise le
/// proxy et le journal déjà en place au lieu de repartir avec un journal vide.

#[derive(Clone)]
pub struct Journal {
    inner: Arc<Mutex<Inner>>,
    events: broadcast::Sender<Event>,
    history: Arc<Mutex<VecDeque<(u64, Event)>>>,
    history_seq: Arc<AtomicU64>,
    capacity: usize,
    seq_builtin: Arc<AtomicU64>,
    seq_external: Arc<AtomicU64>,
    listen: Arc<Mutex<Option<SocketAddr>>>,
    /// Copie disque de l'historique d'événements (interface en rechargement à chaud).
    history_path: Arc<Mutex<Option<std::path::PathBuf>>>,
}

impl Journal {
    pub fn new(capacity: usize, broadcast_capacity: usize) -> Self {
        let (events, _) = broadcast::channel(broadcast_capacity.max(64));
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            events,
            history: Arc::new(Mutex::new(VecDeque::new())),
            history_seq: Arc::new(AtomicU64::new(0)),
            capacity,
            seq_builtin: Arc::new(AtomicU64::new(0)),
            seq_external: Arc::new(AtomicU64::new(0)),
            listen: Arc::new(Mutex::new(None)),
            history_path: Arc::new(Mutex::new(None)),
        }
    }

    /// Copie de l'historique sur disque : l'interface dev (Vite, rechargement à chaud) relit
    /// les événements perdus entre deux rechargements, sans redémarrer le proxy.
    pub fn keep_history_on_disk(&self, path: std::path::PathBuf) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, "");
        if let Ok(mut slot) = self.history_path.lock() {
            *slot = Some(path);
        }
    }

    /// Adresse de l'API locale publiée par une instance de l'application.
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        self.listen.lock().ok().and_then(|slot| *slot)
    }

    /// Publie l'adresse de l'API locale (au démarrage de l'application).
    pub fn set_listen_addr(&self, addr: SocketAddr) {
        if let Ok(mut slot) = self.listen.lock() {
            *slot = Some(addr);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Événements conservés pour le long-polling : chaque flux reçoit un numéro croissant,
    /// le client envoie le dernier numéro qu'il a vu (`after`).
    pub fn history_since(&self, after: u64) -> Vec<(u64, Event)> {
        let history = self.history.lock().expect("historique");
        history
            .iter()
            .filter(|(seq, _)| *seq > after)
            .cloned()
            .collect()
    }

    /// Notifie les abonnés et alimente l'historique (borne glissante de 2 000 événements).
    fn publish(&self, event: Event) {
        let seq = self.history_seq.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(slot) = self.history_path.lock() {
            if let Some(path) = slot.as_ref() {
                use std::io::Write;
                let mut line = serde_json::to_value(&event).unwrap_or_default();
                if let serde_json::Value::Object(map) = &mut line {
                    map.insert("seq".into(), serde_json::Value::from(seq));
                }
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(file, "{line}");
                }
            }
        }
        {
            let mut history = self.history.lock().expect("historique");
            history.push_back((seq, event.clone()));
            while history.len() > 2_000 {
                history.pop_front();
            }
        }
        let _ = self.events.send(event);
    }

    fn emit(&self, event: Event) {
        self.publish(event);
    }

    pub fn next_id(&self) -> u64 {
        let mut inner = self.inner.lock().expect("journal");
        inner.next_id += 1;
        inner.next_id
    }

    /// Numérotation continue par source (proxy intégré vs rejeu/attaque).
    pub fn next_seq(&self, external: bool) -> u64 {
        if external {
            self.seq_external.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            self.seq_builtin.fetch_add(1, Ordering::Relaxed) + 1
        }
    }

    /// Notifie l'interface qu'une requête part vers l'origine (ligne « en cours »).
    pub fn emit_started(&self, flow: &FlowSummary) {
        self.emit(Event::FlowStarted { flow: flow.clone() });
    }

    /// Insère un flux terminé et émet `Completed`/`Failed`.
    pub fn completed(&self, flow: FlowRecord, failed: bool) -> FlowSummary {
        let summary = flow.summary();
        {
            let mut inner = self.inner.lock().expect("journal");
            let id = flow.id;
            if !inner.flows.contains_key(&id) {
                inner.order.push_back(id);
            }
            inner.flows.insert(id, flow);
            while inner.order.len() > self.capacity.max(1) {
                if let Some(oldest) = inner.order.pop_front() {
                    inner.flows.remove(&oldest);
                }
            }
        }
        self.emit(if failed {
            Event::FlowFailed {
                flow: summary.clone(),
            }
        } else {
            Event::FlowCompleted {
                flow: summary.clone(),
            }
        });
        summary
    }

    pub fn get(&self, id: u64) -> Option<FlowRecord> {
        self.inner.lock().expect("journal").flows.get(&id).cloned()
    }

    pub fn remove(&self, id: u64) -> bool {
        let mut inner = self.inner.lock().expect("journal");
        inner.order.retain(|other| *other != id);
        let removed = inner.flows.remove(&id).is_some();
        drop(inner);
        if removed {
            self.emit(Event::FlowDeleted { id });
        }
        removed
    }

    pub fn clear(&self) {
        {
            let mut inner = self.inner.lock().expect("journal");
            inner.order.clear();
            inner.flows.clear();
        }
        self.emit(Event::FlowsCleared);
    }

    pub fn summaries(&self) -> Vec<FlowSummary> {
        let inner = self.inner.lock().expect("journal");
        inner
            .order
            .iter()
            .filter_map(|id| inner.flows.get(id))
            .map(FlowRecord::summary)
            .collect()
    }

    /// Corps bruts d'un flux (pour le replay), base64 comme dans l'API.
    pub fn raw_bodies(&self, id: u64) -> Option<(Vec<u8>, Vec<u8>)> {
        let inner = self.inner.lock().expect("journal");
        let record = inner.flows.get(&id)?;
        Some((
            record.request.raw(),
            record
                .response
                .as_ref()
                .map(|r| r.message.raw())
                .unwrap_or_default(),
        ))
    }

    pub fn records(&self) -> Vec<FlowRecord> {
        let inner = self.inner.lock().expect("journal");
        inner
            .order
            .iter()
            .filter_map(|id| inner.flows.get(id))
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("journal").order.len()
    }

    /// Le journal est vide (aucun flux conservé).
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
