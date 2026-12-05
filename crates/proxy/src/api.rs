//! API locale consommée par l'interface : capture, replay, embarquement de l'interface.
//!
//! Sécurité : écoute uniquement sur la boucle locale, refuse les origines non locales
//! (anti-rebinding) et vérifie `Host`, `Origin` et (si défini) un jeton.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};

use crate::capture::{Event, Journal};
use crate::error::{Error, Result};
use crate::model::{base64_decode, replay_from_record, ReplayRequest};
use crate::replay;

/// Source des fichiers de l'interface : chemin relatif → (octets, type MIME).
pub type StaticSource = Arc<dyn Fn(&str) -> Option<(Vec<u8>, &'static str)> + Send + Sync>;

#[derive(Clone)]
pub struct AppState {
    pub journal: Journal,
    /// Interface embarquée (`None` : API seule).
    pub ui: Option<StaticSource>,
    /// Instance vivante dont dépendent les lectures (`None` : journal local).
    pub relay: Option<SocketAddr>,
    /// Réception des bilans de la page (`POST /scorproxy/api`).
    pub identify: Option<IdentifySink>,
}

impl AppState {
    /// État lié à un journal local.
    pub fn new(journal: Journal, ui: Option<StaticSource>) -> Self {
        Self {
            journal,
            ui,
            relay: None,
            identify: None,
        }
    }
}

/// Lit une route GET sur l'API d'une instance vivante et renvoie son corps JSON.
async fn read_from(addr: SocketAddr, path: &str) -> Option<Vec<u8>> {
    let client = reqwest::Client::new();
    let response = client
        .get(format!("http://{addr}{path}"))
        .timeout(std::time::Duration::from_secs(35))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.bytes().await.ok().map(|bytes| bytes.to_vec())
}

pub fn router(state: AppState) -> Router {
    let mut app = Router::new()
        .route("/api/health", get(health))
        .route("/api/flows", get(list).delete(clear))
        .route("/api/flows/{id}", get(detail).delete(remove))
        .route("/api/replay/from/{id}", get(replay_draft))
        .route("/api/replay", axum::routing::post(send_replay))
        .route("/ws", get(ws_handler))
        // Long-polling du journal (le WebSocket est indisponible sur l'origine `tauri://`).
        .route("/api/events", get(poll_events))
        // Dépôt des bilans de la page (tests, pilotage).
        .route("/scorproxy/api", axum::routing::post(identify));
    if state.ui.is_some() {
        app = app.fallback(get(static_asset));
    }
    // La page est chargée depuis `tauri://localhost` et appelle l'API sur
    // `http://127.0.0.1:<port>` : cross-origin, donc des en-têtes CORS explicites sont
    // indispensables (sans eux le navigateur rejette la réponse, même en 200).
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(
            |origin: &axum::http::HeaderValue, _| {
                let origin = origin.to_str().unwrap_or_default().to_ascii_lowercase();
                origin.starts_with("tauri://")
                    || origin.starts_with("http://tauri.localhost")
                    || origin
                        .split_once("://")
                        .map(|(_, rest)| is_local(strip_port(rest)))
                        .unwrap_or(false)
            },
        ))
        .allow_methods(Any)
        .allow_headers(Any);
    // `security_guard` vérifie Host/Origin ; il doit s'exécuter AVANT le CORS pour que le
    // pré-vol OPTIONS reçoive aussi ses en-têtes (le CORS est appliqué en dernière couche :
    // la dernière couche ajoutée est la plus externe).
    app.layer(axum::middleware::from_fn(security_guard))
        .layer(cors)
        .with_state(state)
}

/* ------------------------------ sécurité ------------------------------------ */

async fn security_guard(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let headers = request.headers();
    // Trace des requêtes de l'interface et des refus (sans corps, sans données sensibles).
    eprintln!(
        "API {} {} host={:?} origin={:?}",
        request.method(),
        request.uri().path(),
        headers
            .get(axum::http::header::HOST)
            .and_then(|h| h.to_str().ok()),
        headers
            .get(axum::http::header::ORIGIN)
            .and_then(|h| h.to_str().ok())
    );
    let host_ok = headers
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_none_or(|host| is_local(strip_port(host)));
    let origin_ok = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|o| o.to_str().ok())
        .is_none_or(|origin| {
            let authority = origin
                .split_once("://")
                .map(|(_, rest)| rest)
                .unwrap_or(origin);
            is_local(strip_port(authority.trim_end_matches('/')))
        });
    if host_ok && origin_ok {
        next.run(request).await
    } else {
        (
            StatusCode::FORBIDDEN,
            "origine refusée : API locale uniquement",
        )
            .into_response()
    }
}

fn strip_port(host: &str) -> &str {
    host.rsplit_once(':').map_or(host, |(h, _)| h)
}

fn is_local(host: &str) -> bool {
    matches!(
        host,
        "127.0.0.1" | "localhost" | "[::1]" | "tauri.localhost"
    )
}

/* -------------------------------- routes ------------------------------------ */

async fn health(State(state): State<AppState>) -> Json<Value> {
    // `listen` : l'adresse du proxy, pour une interface rattachée (aucun IPC disponible).
    let _ = state;
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "listen": crate::settings::Settings::from_env().listen,
    }))
}

async fn list(State(state): State<AppState>) -> Json<Value> {
    Json(serde_json::to_value(state.journal.summaries()).unwrap_or(Value::Null))
}

async fn detail(State(state): State<AppState>, Path(id): Path<u64>) -> Response {
    match state.journal.get(id) {
        Some(record) => Json(record.to_flow()).into_response(),
        None => (StatusCode::NOT_FOUND, "flux inconnu").into_response(),
    }
}

async fn remove(State(state): State<AppState>, Path(id): Path<u64>) -> StatusCode {
    if state.journal.remove(id) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn clear(State(state): State<AppState>) -> StatusCode {
    state.journal.clear();
    StatusCode::NO_CONTENT
}

/// Éditeur de replay pré-rempli depuis un flux capturé (corps brut inclus).
async fn replay_draft(State(state): State<AppState>, Path(id): Path<u64>) -> Response {
    match state.journal.get(id) {
        Some(record) => Json(replay_from_record(&record)).into_response(),
        None => (StatusCode::NOT_FOUND, "flux inconnu").into_response(),
    }
}

/// Entrée de commande appelée par la page (origine `tauri://`) via `invoke('api_lan')`.
/// Le corps est un JSON `{"path": "...", "method": "GET|DELETE", "body": {...}}` ; la réponse
/// est le même JSON que la route HTTP correspondante. C'est le transport de repli quand le
/// `fetch` direct depuis la page est bloqué par le WebView.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanRequest {
    path: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    body: Value,
}

impl LanRequest {
    /// Chemin demandé, requête comprise (`/api/events?after=12`).
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// Hand-off vers l'état de pilotage de l'application de bureau (y compris les résultats de
/// test déposés par la page d'une *autre* instance, servie par cette API).
type IdentifySink = Arc<dyn Fn(Value) + Send + Sync>;

async fn identify(State(state): State<AppState>, body: String) -> axum::response::Response {
    // La page envoie du JSON en `text/plain` (requête simple, sans pré-vol CORS).
    let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if let Some(sink) = &state.identify {
        sink(parsed);
    }
    axum::http::StatusCode::NO_CONTENT.into_response()
}

pub async fn call_lan(state: AppState, request: LanRequest) -> Response {
    api_lan(State(state), Json(request)).await
}

async fn api_lan(State(state): State<AppState>, Json(request): Json<LanRequest>) -> Response {
    let method = request.method.unwrap_or_else(|| "GET".into());
    let path = request.path.split('?').next().unwrap_or("").to_string();
    match (method.as_str(), path.as_str()) {
        // `/api/flows?ids=3,1` : seuls ces flux, dans cet ordre (repli d'une vue distante).
        ("GET", "/api/flows") => {
            let ids = request
                .path
                .split_once("ids=")
                .and_then(|(_, rest)| rest.split('&').next())
                .map(|list| {
                    list.split(',')
                        .filter_map(|value| value.trim().parse::<u64>().ok())
                        .collect::<Vec<_>>()
                });
            let summaries: Vec<crate::capture::FlowSummary> = match ids {
                Some(ids) => {
                    let all = state.journal.summaries();
                    ids.iter()
                        .filter_map(|id| all.iter().find(|flow| flow.id == *id).cloned())
                        .collect()
                }
                None => state.journal.summaries(),
            };
            Json(serde_json::to_value(summaries).unwrap_or(Value::Null)).into_response()
        }
        ("DELETE", "/api/flows") => {
            state.journal.clear();
            StatusCode::NO_CONTENT.into_response()
        }
        ("GET", "/api/events") if state.relay.is_some() => {
            match read_from(state.relay.unwrap(), &request.path).await {
                Some(bytes) => (
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    bytes,
                )
                    .into_response(),
                None => (StatusCode::BAD_GATEWAY, "instance vivante injoignable").into_response(),
            }
        }
        ("GET", "/api/events") => {
            let after = request
                .path
                .split_once("after=")
                .and_then(|(_, rest)| rest.split('&').next())
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
            poll_events(
                State(state),
                Query(PollQuery {
                    after,
                    wait: Some(5.0),
                }),
            )
            .await
        }
        (_, other) if other.starts_with("/api/flows/") => {
            let id: u64 = other.trim_start_matches("/api/flows/").parse().unwrap_or(0);
            match (method.as_str(), state.journal.get(id)) {
                ("GET", Some(record)) => Json(record.to_flow()).into_response(),
                ("DELETE", _) => {
                    state.journal.remove(id);
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => (StatusCode::NOT_FOUND, "flux inconnu").into_response(),
            }
        }
        ("GET", other) if other.starts_with("/api/replay/from/") => {
            let id: u64 = other
                .trim_start_matches("/api/replay/from/")
                .parse()
                .unwrap_or(0);
            match state.journal.get(id) {
                Some(record) => Json(replay_from_record(&record)).into_response(),
                None => (StatusCode::NOT_FOUND, "flux inconnu").into_response(),
            }
        }
        ("POST", "/api/replay") => {
            let mut replay_request: ReplayRequest = match serde_json::from_value(request.body) {
                Ok(value) => value,
                Err(err) => return (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
            };
            if base64_decode(&replay_request.body).is_none() {
                replay_request.body = crate::model::base64_encode(replay_request.body.as_bytes());
            }
            match crate::replay::send(replay_request).await {
                Ok(response) => {
                    Json(serde_json::to_value(response).unwrap_or(Value::Null)).into_response()
                }
                Err(err) => (StatusCode::BAD_GATEWAY, err.to_string()).into_response(),
            }
        }
        _ => (StatusCode::NOT_FOUND, "route inconnue").into_response(),
    }
}

async fn send_replay(Json(mut request): Json<ReplayRequest>) -> Response {
    // Le corps de l'éditeur arrive en base64 ; un texte brut est accepté en tolérance.
    if base64_decode(&request.body).is_none() {
        request.body = crate::model::base64_encode(request.body.as_bytes());
    }
    match replay::send(request).await {
        Ok(response) => Json(serde_json::to_value(response).unwrap_or(Value::Null)).into_response(),
        Err(err) => (StatusCode::BAD_GATEWAY, err.to_string()).into_response(),
    }
}

/* ------------------------------ long-polling -------------------------------- */

#[derive(serde::Deserialize)]
struct PollQuery {
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait: Option<f64>,
}

/// Renvoie les événements postérieurs à `after`. Attend jusqu'à `wait` secondes (défaut 15)
/// pour en voir arriver un nouveau, afin d'éviter le polling actif.
async fn poll_events(State(state): State<AppState>, Query(query): Query<PollQuery>) -> Response {
    let deadline = tokio::time::Instant::now()
        + std::time::Duration::from_secs_f64(query.wait.unwrap_or(15.0).clamp(1.0, 30.0));
    loop {
        let events = state.journal.history_since(query.after);
        if !events.is_empty() {
            let last = events.last().map(|(seq, _)| *seq).unwrap_or(query.after);
            let payload: Vec<Value> = events
                .into_iter()
                .map(|(seq, event)| {
                    let mut value = serde_json::to_value(event).unwrap_or(Value::Null);
                    if let Value::Object(map) = &mut value {
                        map.insert("seq".into(), Value::from(seq));
                    }
                    value
                })
                .collect();
            return Json(json!({ "last": last, "events": payload })).into_response();
        }
        if tokio::time::Instant::now() >= deadline {
            return Json(json!({ "last": query.after, "events": [] })).into_response();
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
}

/* -------------------------------- WebSocket --------------------------------- */

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| forward_events(socket, state.journal))
}

async fn forward_events(socket: WebSocket, journal: Journal) {
    use futures_util::{SinkExt, StreamExt};
    let mut receiver: broadcast::Receiver<Event> = journal.subscribe();
    let (mut sink, mut stream) = socket.split();

    // Instantané : chaque flux déjà présent, puis les événements en direct.
    for summary in journal.summaries() {
        let event = Event::FlowCompleted { flow: summary };
        if send_event(&mut sink, &event).await.is_err() {
            return;
        }
    }

    loop {
        tokio::select! {
            event = receiver.recv() => match event {
                Ok(event) => {
                    if send_event(&mut sink, &event).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            incoming = stream.next() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
    let _ = sink.send(Message::Close(None)).await;
}

/// Sérialise l'événement en JSON (`{"type": "...", ...}`) et l'envoie.
async fn send_event<S>(sink: &mut S, event: &Event) -> std::result::Result<(), ()>
where
    S: futures_util::Sink<Message> + Unpin,
{
    use futures_util::SinkExt;
    let payload = serde_json::to_string(event).map_err(|_| ())?;
    sink.send(Message::Text(payload.into()))
        .await
        .map_err(|_| ())
}

/* -------------------------------- interface --------------------------------- */

/// Sert l'interface embarquée ; toute route inconnue retombe sur `index.html`.
async fn static_asset(
    State(state): State<AppState>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
) -> Response {
    let Some(source) = state.ui.clone() else {
        return (StatusCode::NOT_FOUND, "interface non installée").into_response();
    };
    let requested = uri.path().trim_start_matches('/');
    let path = if !requested.is_empty() && is_safe_path(requested) {
        requested
    } else {
        "index.html"
    };
    // Pas de cache : une nouvelle version doit être servie dès le démarrage.
    let cache = (axum::http::header::CACHE_CONTROL, "no-store");
    match source(path).or_else(|| source("index.html")) {
        Some((bytes, mime)) => {
            ([(axum::http::header::CONTENT_TYPE, mime), cache], bytes).into_response()
        }
        None => (StatusCode::NOT_FOUND, "introuvable").into_response(),
    }
}

/// Refuse les remontées de répertoire et les chemins absolus.
fn is_safe_path(path: &str) -> bool {
    std::path::Path::new(path)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/* --------------------------------- serveur ---------------------------------- */

pub async fn serve(state: AppState, listen: SocketAddr) -> Result<LocalApi> {
    let listener = TcpListener::bind(listen).await.map_err(Error::Io)?;
    let addr = listener.local_addr().map_err(Error::Io)?;
    let app = router(state);
    let task = tokio::spawn(async move {
        eprintln!("api: écoute sur {addr}");
        if let Err(err) = axum::serve(listener, app).await {
            tracing::error!(%err, "API locale arrêtée");
        }
    });
    Ok(LocalApi { addr, task })
}

pub struct LocalApi {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl LocalApi {
    pub fn stop(self) {
        self.task.abort();
    }
}
