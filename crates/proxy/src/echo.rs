//! Serveur d'écho local : cible HTTP pour tester le replay sans dépendre d'Internet.
//!
//! Démarré avec l'application (`SCORPROXY_ECHO=127.0.0.1:8888`) ou seul (`bin/echo`). Toutes
//! les méthodes sont acceptées sur toutes les routes et renvoient un JSON décrivant ce qui a
//! été reçu : méthode, chemin et requête, entêtes, corps tel quel, forme interprétée quand
//! c'est du JSON ou un formulaire. `GET /` en HTML renvoie une page lisible.

use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::any;
use axum::Router;
use serde_json::{json, Value};

/// Port par défaut du serveur d'écho.
pub const DEFAULT_ECHO: &str = "127.0.0.1:8888";

#[derive(Clone)]
struct EchoState {
    started: std::time::Instant,
}

pub struct RunningEcho {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl RunningEcho {
    pub fn stop(self) {
        self.task.abort();
    }
}

pub fn router() -> Router {
    Router::new().fallback(any(reflect)).with_state(EchoState {
        started: std::time::Instant::now(),
    })
}

/// Écoute sur `listen` (port 0 : le système en choisit un libre) et renvoie l'adresse réelle.
pub async fn serve(listen: SocketAddr) -> Result<RunningEcho, std::io::Error> {
    let listener = tokio::net::TcpListener::bind(listen).await?;
    let addr = listener.local_addr()?;
    let app = router();
    let task = tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("écho arrêté : {err}");
        }
    });
    Ok(RunningEcho { addr, task })
}

/// Réponse d'écho : le message reçu, tel que le serveur l'a vu.
async fn reflect(
    State(state): State<EchoState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let text = String::from_utf8_lossy(&body).to_string();
    let parsed = if text.trim().is_empty() {
        Value::Null
    } else if let Ok(value) = serde_json::from_str::<Value>(&text) {
        value
    } else {
        serde_query(&text)
    };
    let is_browser = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|ua| ua.contains("Mozilla"));
    let headers: serde_json::Map<String, Value> = headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned()),
            )
        })
        .collect();
    let payload = json!({
        "method": method.as_str(),
        "path": uri.path(),
        "query": uri.query().unwrap_or_default(),
        "headers": headers,
        "body": text,
        "json": parsed,
        "bytes": body.len(),
        "uptimeMs": state.started.elapsed().as_millis() as u64,
    });

    // `GET /` dans un navigateur : page lisible qui rappelle l'usage.
    if method == Method::GET && (uri.path() == "/" || uri.path().is_empty()) && is_browser {
        return Html(page()).into_response();
    }
    // Statut demandé : `/status/404` répond 404 avec le même corps (tests de codes).
    let status = uri
        .path()
        .strip_prefix("/status/")
        .and_then(|code| code.parse::<u16>().ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .unwrap_or(StatusCode::OK);
    (status, axum::Json(payload)).into_response()
}

/// `a=1&b=2` : formulaire ou corps non JSON, rendu en objet clé → valeur.
fn serde_query(text: &str) -> Value {
    if !text.contains('=') {
        return Value::Null;
    }
    let mut map = serde_json::Map::new();
    for pair in text.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(key.to_string(), Value::String(value.replace('+', " ")));
    }
    Value::Object(map)
}

fn page() -> String {
    r#"<!doctype html><html lang="fr"><head><meta charset="utf-8"><title>scorPROXY · écho</title>
<style>body{font:15px/1.6 ui-monospace,monospace;background:#1e1e1e;color:#d4d4d4;padding:40px}code{color:#9cdcfe}a{color:#4daafc}</style>
</head><body>
<h1>Serveur d'écho scorPROXY</h1>
<p>Toute méthode, toute route : la réponse décrit la requête reçue.</p>
<ul>
<li><a href="/hello">GET /hello</a></li>
<li><a href="/status/404">GET /status/404</a> (renvoie ce statut)</li>
<li><code>curl -X POST http://127.0.0.1:8888/api -H 'content-type: application/json' -d '{"a":1}'</code></li>
</ul>
<p>Pour intercepter ce trafic, configurez le proxy scorPROXY comme proxy système ou du client :
l'écho répond en HTTP clair.</p>
</body></html>"#
        .to_string()
}
