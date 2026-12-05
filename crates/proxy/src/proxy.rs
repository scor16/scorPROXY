//! Proxy d'interception (MITM) basé sur hudsucker.
//!
//! Déroulé d'un échange :
//! 1. `handle_request` : lecture du corps brut, ouverture du flux dans le journal.
//! 2. `handle_response` : décodage gzip/br/… pour l'inspection, clôture du flux, puis
//!    ré-encodage si le client a annoncé accepter le codage d'origine.
//! 3. `handle_error` : réponse 502 synthétique et flux marqué en échec.
//!
//! hudsucker clone le handler pour chaque connexion : l'état partagé vit dans `Journal`,
//! et le libellé du client est passé à chaque appel par `LabeledHandler`.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use http_body_util::BodyExt;
use hudsucker::{
    certificate_authority::RcgenAuthority, hyper, hyper_util, Body, HttpContext, HttpHandler,
    RequestOrResponse,
};
use rustls::crypto::CryptoProvider;

use crate::capture::{now_millis, status_text, FlowRecord, Journal, StoredMessage, StoredResponse};
use crate::codec::Encoding;
use crate::error::{Error, Result};
use crate::model::HeaderList;

/// Plafond du corps inspecté et relayé (au-delà, le corps est coupé).
const MAX_BODY: usize = 32 * 1024 * 1024;

pub struct ProxyConfig {
    pub listen: SocketAddr,
    pub client_label: Arc<dyn Fn(SocketAddr) -> String + Send + Sync>,
    /// Valorise `SCORPROXY_TRUST_PEM` : certificats supplémentaires acceptés en amont
    /// (ex. la CA scorPROXY, pour intercepter une cible qui présente une feuille signée
    /// par elle). Les racines publiques (webpki) restent acceptées.
    pub extra_trust_pem: Option<std::path::PathBuf>,
    /// Suffixes d'hôtes dont les tunnels HTTPS ne sont pas interceptés (télémétrie, images
    /// sans intérêt…). La connexion est alors relayée octet à octet, sans MITM.
    pub bypass: Vec<String>,
}

pub struct RunningProxy {
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
    /// Identifiant, pour le diagnostic (le runtime vit dans la tâche du proxy).
    runtime: Option<u64>,
}

impl RunningProxy {
    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        let _ = self.task.await;
    }
}

/// Provider `ring`, seul compatible avec hudsucker dans cette version.
#[allow(deprecated)]
pub fn ring_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Démarre le proxy ; le handle renvoyé permet l'arrêt propre.
pub async fn run(
    listen: SocketAddr,
    ca: RcgenAuthority,
    journal: Journal,
    config: ProxyConfig,
) -> Result<RunningProxy> {
    // Le proxy tourne dans son propre fil et son propre runtime : un appelant qui construit
    // un runtime temporaire (CLI, interface) ne l'emporte pas en s'arrêtant. Le runtime et
    // son garde d'entrée restent dans ce fil, donc `run` n'est plus concernée.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(err) => {
                let _ = tx.send(Err(Error::Proxy(err.to_string())));
                return;
            }
        };
        let result = runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind(listen)
                .await
                .map_err(Error::Io)?;
            run_with_listener(listener, ca, journal, config).await
        });
        let _ = tx.send(result);
        // Le runtime vit tant que le fil tourne : il porte la tâche du proxy.
        runtime.block_on(std::future::pending::<()>());
    });
    rx.recv()
        .map_err(|_| Error::Proxy("démarrage du proxy interrompu".into()))?
}

/// Variante utilisant un `TcpListener` déjà ouvert (utile aux tests et au port 0).
pub async fn run_with_listener(
    listener: tokio::net::TcpListener,
    ca: RcgenAuthority,
    journal: Journal,
    config: ProxyConfig,
) -> Result<RunningProxy> {
    run_with_listener_on(listener, ca, journal, config, None).await
}

/// Cœur commun : le runtime fourni est conservé une fois que le proxy accepte.
async fn run_with_listener_on(
    listener: tokio::net::TcpListener,
    ca: RcgenAuthority,
    journal: Journal,
    config: ProxyConfig,
    _runtime: Option<tokio::runtime::Runtime>,
) -> Result<RunningProxy> {
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    // Origine amont : racines publiques (webpki), plus les certificats supplémentaires
    // éventuels (cible interceptée présentant une feuille de la CA scorPROXY, par exemple).
    let mut upstream_roots =
        rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(extra) = &config.extra_trust_pem {
        if let Ok(file) = std::fs::File::open(extra) {
            for cert in rustls_pemfile::certs(&mut std::io::BufReader::new(file)).flatten() {
                let _ = upstream_roots.add(cert);
            }
        }
    }
    let upstream_tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        CryptoProvider::get_default()
            .map(|p| (**p).clone())
            .unwrap_or_else(ring_provider),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|err| Error::Tls(err.to_string()))?
    .with_root_certificates(upstream_roots)
    .with_no_client_auth();
    // HTTP/2 en amont : Google et une partie du web ne servent plus que `h2` en TLS ; un
    // client limité à HTTP/1.1 se fait fermer la connexion (« connection closed before
    // message completed »). HTTP/1.1 reste accepté (ALPN négocié par le connecteur).
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(upstream_tls)
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    let proxy = hudsucker::Proxy::builder()
        .with_listener(listener)
        .with_ca(ca)
        .with_http_connector(connector)
        .with_http_handler(LabeledHandler {
            journal,
            label: config.client_label,
            bypass: Arc::new(config.bypass),
            state: Arc::new(Mutex::new(FlowState::default())),
        })
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .build()
        .map_err(|e| Error::Proxy(e.to_string()))?;

    let task = tokio::spawn(async move {
        if let Err(err) = proxy.start().await {
            tracing::error!(%err, "le proxy s'est arrêté sur erreur");
        }
    });
    Ok(RunningProxy {
        shutdown: Some(shutdown_tx),
        task,
        runtime: None,
    })
}

/// Injecte le libellé du client (adresse source) avant de déléguer au handler.
/// Un handler par connexion : hudsucker clone cette valeur pour chaque connexion acceptée,
/// donc `FlowState` y est propre à la connexion (une même connexion ne traite qu'un échange
/// à la fois en HTTP/1.1 — les clones éventuels partagent l'`Arc`).
#[derive(Clone)]
struct LabeledHandler {
    journal: Journal,
    label: Arc<dyn Fn(SocketAddr) -> String + Send + Sync>,
    bypass: Arc<Vec<String>>,
    /// État de l'échange en cours, partagé entre les clones d'une même connexion.
    state: Arc<Mutex<FlowState>>,
}

#[derive(Default)]
struct FlowState {
    accept: String,
    current: Option<FlowRecord>,
}

/// `true` si l'hôte (ou l'un de ses parents) figure dans la liste de contournement.
fn is_bypassed(host: &str, rules: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    rules.iter().any(|rule| {
        let rule = rule.trim().trim_start_matches('.').to_ascii_lowercase();
        !rule.is_empty() && (host == rule || host.ends_with(&format!(".{rule}")))
    })
}

impl HttpHandler for LabeledHandler {
    /// Les hôtes de la liste de contournement ne sont pas déchiffrés : le tunnel est relayé
    /// tel quel vers l'origine (aucun MITM, aucun flux journalisé, aucune CA nécessaire).
    async fn should_intercept_connect(
        &mut self,
        _ctx: &HttpContext,
        req: &hyper::Request<Body>,
    ) -> bool {
        let host = req.uri().host().unwrap_or_default();
        !is_bypassed(host, &self.bypass)
    }

    async fn handle_request(
        &mut self,
        ctx: &HttpContext,
        req: hyper::Request<Body>,
    ) -> RequestOrResponse {
        let client = (self.label)(ctx.client_addr);
        let mut handler = CaptureHandler {
            journal: self.journal.clone(),
            state: self.state.clone(),
        };
        handler.handle_request(req, &client).await
    }

    async fn handle_response(
        &mut self,
        _ctx: &HttpContext,
        res: hyper::Response<Body>,
    ) -> hyper::Response<Body> {
        let mut handler = CaptureHandler {
            journal: self.journal.clone(),
            state: self.state.clone(),
        };
        handler.handle_response(res).await
    }

    async fn handle_error(
        &mut self,
        _ctx: &HttpContext,
        err: hyper_util::client::legacy::Error,
    ) -> hyper::Response<Body> {
        let mut handler = CaptureHandler {
            journal: self.journal.clone(),
            state: self.state.clone(),
        };
        handler.handle_error(err).await
    }
}

#[derive(Clone)]
struct CaptureHandler {
    journal: Journal,
    /// `Accept-Encoding` et flux ouvert de la requête en cours (la réponse suit).
    state: Arc<Mutex<FlowState>>,
}

fn header_list(map: &http::HeaderMap) -> HeaderList {
    map.iter()
        .map(|(k, v)| {
            (
                k.as_str().to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect()
}

fn header_map(list: &HeaderList) -> http::HeaderMap {
    let mut map = http::HeaderMap::new();
    for (name, value) in list {
        if let (Ok(name), Ok(value)) = (
            http::HeaderName::from_bytes(name.as_bytes()),
            http::HeaderValue::from_str(value),
        ) {
            map.append(name, value);
        }
    }
    map
}

fn remove_field(headers: &mut HeaderList, name: &str) {
    headers.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
}

fn format_version(version: http::Version) -> String {
    match version {
        http::Version::HTTP_10 => "HTTP/1.0",
        http::Version::HTTP_2 => "HTTP/2",
        http::Version::HTTP_3 => "HTTP/3",
        _ => "HTTP/1.1",
    }
    .into()
}

fn encoding_token(encoding: Encoding) -> &'static str {
    match encoding {
        Encoding::Gzip => "gzip",
        Encoding::Deflate => "deflate",
        Encoding::Brotli => "br",
        Encoding::Zstd => "zstd",
        Encoding::Identity => "identity",
    }
}

impl CaptureHandler {
    async fn handle_request(
        &mut self,
        req: hyper::Request<Body>,
        client: &str,
    ) -> RequestOrResponse {
        // Une requête CONNECT ouvre le tunnel TLS : elle n'est pas un échange HTTP à
        // journaliser (le journal suit les messages décodés dans le tunnel).
        if req.method() == http::Method::CONNECT {
            return RequestOrResponse::Request(req);
        }
        let (parts, body) = req.into_parts();
        let mut bytes = body
            .collect()
            .await
            .map(|b| b.to_bytes().to_vec())
            .unwrap_or_default();
        let mut issues = Vec::new();
        if bytes.len() > MAX_BODY {
            issues.push(format!("corps tronqué à {MAX_BODY} octets"));
            bytes.truncate(MAX_BODY);
        }

        // Requête dans le tunnel TLS (forme d'origine) ou HTTP en clair (forme absolue) :
        // le schéma est porté par l'URI en clair, et déduit du tunnel sinon.
        let (scheme, host, port) = match parts.uri.scheme_str() {
            Some(scheme) => (
                scheme.to_string(),
                parts.uri.host().unwrap_or_default().to_string(),
                parts
                    .uri
                    .port_u16()
                    .unwrap_or(if scheme == "https" { 443 } else { 80 }),
            ),
            // Après CONNECT, l'URI est relative : l'hôte vient de `Host` et le tunnel est
            // toujours chiffré côté client (hudsucker n'appelle ce chemin qu'après MITM).
            None => {
                let (host, port) = split_authority(&host_field(&parts.headers));
                ("https".to_string(), host, port)
            }
        };
        let target = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into());
        let headers = header_list(&parts.headers);

        let accept = headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("accept-encoding"))
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join(",");
        let record = FlowRecord {
            id: self.journal.next_id(),
            seq: self.journal.next_seq(false),
            timestamp: now_millis(),
            method: parts.method.as_str().to_string(),
            scheme: scheme.clone(),
            host,
            port,
            target: target.clone(),
            client: client.to_string(),
            request_start: format!(
                "{} {} {}",
                parts.method,
                target,
                format_version(parts.version)
            ),
            request: StoredMessage::new(headers, &bytes),
            response_start: String::new(),
            response: None,
            issues,
            started_at: Some(Instant::now()),
        };
        let started = record.summary();
        if let Ok(mut state) = self.state.lock() {
            state.accept = accept;
            state.current = Some(record);
        }
        self.journal.emit_started(&started);

        let rebuilt = http::Request::from_parts(parts, Body::from(bytes));
        RequestOrResponse::Request(rebuilt)
    }

    async fn handle_response(&mut self, res: hyper::Response<Body>) -> hyper::Response<Body> {
        let (parts, body) = res.into_parts();
        let raw = body
            .collect()
            .await
            .map(|b| b.to_bytes().to_vec())
            .unwrap_or_default();
        let mut headers = header_list(&parts.headers);
        let (accept, mut record) = self
            .state
            .lock()
            .map(|mut state| (std::mem::take(&mut state.accept), state.current.take()))
            .unwrap_or_default();
        let (encoding, payload, mut issues) = inspect(&headers, raw);

        // Corps transmis : ré-encodé si le client a annoncé accepter ce même codage ; sinon
        // transmis décodé, avec `Content-Encoding` retiré.
        let mut wire = payload.clone();
        let restore = encoding.filter(|encoding| {
            !matches!(encoding, Encoding::Identity)
                && crate::codec::accepts(&accept, encoding_token(*encoding))
        });
        if let Some(encoding) = restore {
            match crate::codec::encode(encoding, payload.clone()) {
                Ok(encoded) => wire = encoded,
                Err(err) => issues.push(format!("ré-encodage impossible ({err})")),
            }
        }
        if restore.is_none() {
            remove_field(&mut headers, "content-encoding");
        }
        remove_field(&mut headers, "content-length");
        remove_field(&mut headers, "transfer-encoding");
        headers.push(("content-length".into(), wire.len().to_string()));

        let mut visible = headers.clone();
        if let (Some(encoding), true) = (restore, wire.len() != payload.len()) {
            visible.push(("content-encoding".into(), encoding_token(encoding).into()));
        }

        let status = parts.status;
        let reason = parts
            .status
            .canonical_reason()
            .unwrap_or_default()
            .to_string();
        let version = parts.version;
        let failed = status.as_u16() >= 500;

        if let Some(mut record) = record.take() {
            let elapsed = record
                .started_at
                .map(|t| t.elapsed().as_secs_f64() * 1000.0);
            let mut message = StoredMessage::new(visible.clone(), &payload);
            message.duration_ms = elapsed.map(round_ms);
            record.response = Some(StoredResponse {
                status: status.as_u16(),
                reason: reason.clone(),
                http_version: format_version(version),
                message,
            });
            record.response_start =
                format!("{} {} {}", format_version(version), status.as_u16(), reason);
            record.issues.extend(issues);
            self.journal.completed(record, failed);
        }

        let mut builder = http::Response::builder().status(status).version(version);
        if let Some(map) = builder.headers_mut() {
            *map = header_map(&headers);
        }
        builder.body(Body::from(wire)).expect("réponse valide")
    }

    async fn handle_error(
        &mut self,
        err: hyper_util::client::legacy::Error,
    ) -> hyper::Response<Body> {
        let message = format!("échec de connexion à l'origine : {err}");
        let record = self
            .state
            .lock()
            .ok()
            .and_then(|mut state| state.current.take());
        if let Some(mut record) = record {
            record.response = Some(synthetic_response(502, &message));
            record.issues.push(message.clone());
            self.journal.completed(record, true);
        }
        error_response(502, message, http::Version::HTTP_11)
    }
}

fn round_ms(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Hôte et port d'une autorité `hôte[:port]` (port par défaut : 80).
fn split_authority(authority: &str) -> (String, u16) {
    match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) && !host.contains(']') => {
            (host.to_string(), port.parse().unwrap_or(80))
        }
        Some((host, port)) if host.starts_with('[') => {
            (host.to_string(), port.parse().unwrap_or(80))
        }
        _ => (authority.to_string(), 80),
    }
}

/// Hôte de la requête : `Host` (RFC 9110 §7.2), sans port.
fn host_field(headers: &http::HeaderMap) -> String {
    headers
        .get(http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(|value| match value.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => host.to_string(),
            _ => value.to_string(),
        })
        .unwrap_or_default()
}

/// Décode selon `Content-Encoding` pour l'inspection ; en cas d'échec, corps brut conservé.
fn inspect(headers: &HeaderList, raw: Vec<u8>) -> (Option<Encoding>, Vec<u8>, Vec<String>) {
    match crate::codec::response_encoding(headers) {
        Some(Encoding::Identity) => (None, raw, Vec::new()),
        Some(encoding) => match crate::codec::decode(encoding, raw.clone()) {
            Ok(decoded) => (Some(encoding), decoded, Vec::new()),
            Err(err) => (
                None,
                raw,
                vec![format!(
                    "décompression impossible ({err}) : corps relayé brut"
                )],
            ),
        },
        None => (
            None,
            raw,
            vec!["Content-Encoding non supporté : corps relayé brut".into()],
        ),
    }
}

fn synthetic_response(status: u16, message: &str) -> StoredResponse {
    StoredResponse {
        status,
        reason: status_text(status).into(),
        http_version: "HTTP/1.1".into(),
        message: StoredMessage::new(
            vec![("content-type".into(), "text/plain; charset=utf-8".into())],
            message.as_bytes(),
        ),
    }
}

fn error_response(code: u16, message: String, version: http::Version) -> hyper::Response<Body> {
    let status = http::StatusCode::from_u16(code).unwrap_or(http::StatusCode::BAD_GATEWAY);
    let mut builder = http::Response::builder().status(status).version(version);
    if let Some(map) = builder.headers_mut() {
        map.insert(
            "content-type",
            http::HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        if let Ok(length) = http::HeaderValue::from_str(&message.len().to_string()) {
            map.insert("content-length", length);
        }
    }
    builder.body(Body::from(message)).expect("réponse valide")
}

#[cfg(test)]
mod tests {
    use super::is_bypassed;

    #[test]
    fn bypass_matches_exact_and_subdomains() {
        let rules = vec![
            "mozgcp.net".to_string(),
            "Merino.services.mozilla.com".to_string(),
        ];
        assert!(is_bypassed("mozgcp.net", &rules));
        assert!(is_bypassed(
            "prod-images.merino.prod.webservices.mozgcp.net",
            &rules
        ));
        assert!(is_bypassed("merino.services.mozilla.com", &rules));
        assert!(
            !is_bypassed("mozilla.org", &rules),
            "un parent plus large n'est pas contourné"
        );
        assert!(!is_bypassed("google.com", &rules));
        assert!(is_bypassed("mozgcp.net.", &rules), "point final ignoré");
        assert!(
            !is_bypassed("mozgcp.net", &[]),
            "liste vide : tout est intercepté"
        );
    }
}
