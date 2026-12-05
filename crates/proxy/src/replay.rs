//! Moteur de replay : rejoue une requête éditée vers l'origine, et exécute les attaques
//! (intruser) avec un parallélisme borné.
//!
//! Le client HTTP est construit une fois. Les connexions TLS valident le certificat via le
//! trust store du système (rustls-platform-verifier), sauf pour `insecure_tls` où une pile
//! dédiée accepte tout (cibles de test). Les redirections ne sont jamais suivies : Burp et
//! Caido affichent la réponse telle que reçue.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use http::{HeaderName, HeaderValue, Method, Uri, Version};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use rustls::crypto::CryptoProvider;

use crate::capture::now_millis;
use crate::error::{Error, Result};
use crate::model::{
    base64_decode, base64_encode, header, kind_of, HeaderList, ReplayRequest, ReplayResponse,
};

const USER_AGENT: &str = "scorPROXY/0.1";
const DEFAULT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

type Connector = hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>;
type ReplayClient = Client<Connector, Full<Bytes>>;

static SYSTEM_CLIENT: OnceLock<ReplayClient> = OnceLock::new();
static INSECURE_CLIENT: OnceLock<ReplayClient> = OnceLock::new();

fn provider() -> CryptoProvider {
    CryptoProvider::get_default()
        .map(|p| (**p).clone())
        .unwrap_or_else(crate::proxy::ring_provider)
}

fn system_client() -> &'static ReplayClient {
    SYSTEM_CLIENT.get_or_init(|| {
        // Racines Mozilla (webpki) : le replay vise des cibles publiques. Pour une cible de
        // test à certificat auto-signé, « TLS libre » accepte tout certificat.
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(
                rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
                    .with_safe_default_protocol_versions()
                    .expect("versions TLS par défaut")
                    .with_root_certificates(rustls::RootCertStore::from_iter(
                        webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                    ))
                    .with_no_client_auth(),
            )
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .build();
        Client::builder(TokioExecutor::new()).build(connector)
    })
}

fn insecure_client() -> &'static ReplayClient {
    INSECURE_CLIENT.get_or_init(|| {
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()
            .expect("versions TLS par défaut")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyCertificate::new()))
            .with_no_client_auth();
        let connector = HttpsConnectorBuilder::new()
            .with_tls_config(config)
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .build();
        Client::builder(TokioExecutor::new()).build(connector)
    })
}

/// Vérificateur qui accepte tout — réservé au mode « TLS libre ».
#[derive(Debug)]
struct AcceptAnyCertificate {
    provider: Arc<CryptoProvider>,
}

impl AcceptAnyCertificate {
    fn new() -> Self {
        Self {
            provider: Arc::new(provider()),
        }
    }
}

impl rustls::client::danger::ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Requête prête à émettre, dérivée de l'éditeur.
pub struct Prepared {
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderList,
    pub body: Vec<u8>,
    pub insecure_tls: bool,
    pub url: String,
}

/// Résultat brut d'un échange (réponse ou erreur).
pub struct Outcome {
    pub status: Option<u16>,
    pub reason: String,
    pub version: String,
    pub headers: HeaderList,
    pub body: Vec<u8>,
    pub duration_ms: f64,
    pub error: Option<String>,
}

fn normalize_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

/// Prépare la requête : URL absolue, méthode, entêtes assainis, corps brut.
pub fn prepare(request: &ReplayRequest) -> Result<Prepared> {
    let url = normalize_url(&request.url);
    let uri: Uri = url
        .parse()
        .map_err(|e| Error::HttpClient(format!("URL invalide `{url}` : {e}")))?;
    if uri.scheme().is_none() || uri.authority().is_none() {
        return Err(Error::HttpClient(format!(
            "URL absolue attendue (http:// ou https://) : `{url}`"
        )));
    }
    let method = Method::from_bytes(request.method.trim().to_ascii_uppercase().as_bytes())
        .map_err(|e| Error::HttpClient(format!("méthode invalide `{}` : {e}", request.method)))?;
    let body = base64_decode(&request.body).unwrap_or_default();

    let mut headers: HeaderList = request
        .headers
        .iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .filter(|(name, _)| {
            // Cadre recalculé à l'émission (RFC 9110 §7.6, §8.6).
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "content-length" | "transfer-encoding" | "connection" | "proxy-connection"
            )
        })
        .map(|(name, value)| {
            let clean: String = value
                .chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect();
            (name.trim().to_string(), clean)
        })
        .collect();
    if header(&headers, "host").is_none() {
        if let Some(authority) = uri.authority() {
            headers.push(("Host".into(), authority.as_str().into()));
        }
    }
    if header(&headers, "user-agent").is_none() {
        headers.push(("User-Agent".into(), USER_AGENT.into()));
    }
    if !body.is_empty() && header(&headers, "content-type").is_none() {
        headers.push((
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        ));
    }

    // L'URL annoncée est celle réellement visée (schéma complété, espaces retirés).
    let url = uri.to_string();
    Ok(Prepared {
        method,
        uri,
        headers,
        body,
        insecure_tls: request.insecure_tls,
        url,
    })
}

async fn send_prepared(client: &ReplayClient, prepared: Prepared) -> Outcome {
    let started = Instant::now();
    let mut builder = http::Request::builder()
        .method(prepared.method)
        .uri(prepared.uri.clone())
        .version(Version::HTTP_11);
    if let Some(map) = builder.headers_mut() {
        for (name, value) in &prepared.headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(value),
            ) {
                map.append(name, value);
            }
        }
        if !prepared.body.is_empty() {
            if let Ok(length) = HeaderValue::from_str(&prepared.body.len().to_string()) {
                map.insert(http::header::CONTENT_LENGTH, length);
            }
        }
    }
    let request = match builder.body(Full::new(Bytes::from(prepared.body))) {
        Ok(request) => request,
        Err(err) => {
            return Outcome {
                status: None,
                reason: String::new(),
                version: "HTTP/1.1".into(),
                headers: Vec::new(),
                body: Vec::new(),
                duration_ms: 0.0,
                error: Some(format!("requête malformée : {err}")),
            }
        }
    };
    match tokio::time::timeout(DEFAULT_TIMEOUT, client.request(request)).await {
        Ok(Ok(response)) => {
            let status = response.status();
            let version = response.version();
            let headers: HeaderList = response
                .headers()
                .iter()
                .map(|(k, v)| {
                    (
                        k.as_str().to_string(),
                        String::from_utf8_lossy(v.as_bytes()).into_owned(),
                    )
                })
                .collect();
            let body = response
                .into_body()
                .collect()
                .await
                .map(|b| b.to_bytes().to_vec())
                .unwrap_or_default();
            // Latence totale : envoi + entêtes + corps (ce que montre le journal).
            Outcome {
                status: Some(status.as_u16()),
                reason: status.canonical_reason().unwrap_or_default().to_string(),
                version: match version {
                    Version::HTTP_10 => "HTTP/1.0",
                    Version::HTTP_2 => "HTTP/2",
                    Version::HTTP_3 => "HTTP/3",
                    _ => "HTTP/1.1",
                }
                .into(),
                headers,
                body,
                duration_ms: round_ms(started.elapsed().as_secs_f64() * 1000.0),
                error: None,
            }
        }
        Ok(Err(err)) => Outcome {
            status: None,
            reason: String::new(),
            version: String::new(),
            headers: Vec::new(),
            body: Vec::new(),
            duration_ms: round_ms(started.elapsed().as_secs_f64() * 1000.0),
            error: Some(format!("échec de l'envoi : {err}")),
        },
        Err(_) => Outcome {
            status: None,
            reason: String::new(),
            version: String::new(),
            headers: Vec::new(),
            body: Vec::new(),
            duration_ms: round_ms(started.elapsed().as_secs_f64() * 1000.0),
            error: Some(format!("délai dépassé ({} s)", DEFAULT_TIMEOUT.as_secs())),
        },
    }
}

fn round_ms(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Envoie une requête de l'éditeur (une seule tentative).
pub async fn send(request: ReplayRequest) -> Result<ReplayResponse> {
    let prepared = prepare(&request)?;
    let url = prepared.url.clone();
    let outcome = send_one(prepared).await;
    if let Some(error) = outcome.error {
        return Err(Error::HttpClient(error));
    }
    let content_type = header(&outcome.headers, "content-type")
        .unwrap_or_default()
        .to_string();
    let status_line = format!(
        "{} {} {}",
        outcome.version,
        outcome.status.unwrap_or(0),
        outcome.reason
    );
    Ok(ReplayResponse {
        status: outcome.status.unwrap_or(0),
        reason: outcome.reason,
        http_version: outcome.version,
        headers: outcome.headers,
        kind: kind_of(&content_type, &outcome.body),
        size: outcome.body.len() as u64,
        body: base64_encode(&outcome.body),
        duration_ms: outcome.duration_ms,
        url,
        status_line,
        issues: Vec::new(),
    })
}

async fn send_one(prepared: Prepared) -> Outcome {
    let insecure = prepared.insecure_tls;
    let client = if insecure {
        insecure_client()
    } else {
        system_client()
    };
    send_prepared(client, prepared).await
}

/// Rejoue une requête capturée ; renvoie aussi le résultat au journal (comme Burp : le
/// replay apparaît dans le trafic avec la mention « rejeu »).
pub async fn replay_and_record(
    request: ReplayRequest,
    journal: &crate::capture::Journal,
    client: &str,
) -> Result<ReplayResponse> {
    let prepared = prepare(&request)?;
    let url = prepared.url.clone();
    let id = journal.next_id();
    let mut record = crate::capture::FlowRecord {
        id,
        seq: journal.next_seq(true),
        timestamp: now_millis(),
        method: prepared.method.as_str().to_string(),
        scheme: prepared.uri.scheme_str().unwrap_or("http").to_string(),
        host: prepared.uri.host().unwrap_or_default().to_string(),
        port: prepared
            .uri
            .port_u16()
            .unwrap_or(if prepared.uri.scheme_str() == Some("https") {
                443
            } else {
                80
            }),
        target: prepared
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into()),
        client: format!("{client} (rejeu)"),
        request_start: format!(
            "{} {} HTTP/1.1",
            prepared.method,
            prepared
                .uri
                .path_and_query()
                .map(|p| p.as_str())
                .unwrap_or("/")
        ),
        request: crate::capture::StoredMessage::new(prepared.headers.clone(), &prepared.body),
        response_start: String::new(),
        response: None,
        issues: Vec::new(),
        started_at: Some(Instant::now()),
    };
    journal.emit_started(&record.summary());
    let outcome = send_one(prepared).await;
    let failed = outcome.error.is_some() || outcome.status.unwrap_or(500) >= 500;
    fill_record(&mut record, &outcome);
    journal.completed(record, failed);

    if let Some(error) = outcome.error {
        return Err(Error::HttpClient(error));
    }
    let content_type = header(&outcome.headers, "content-type")
        .unwrap_or_default()
        .to_string();
    let status_line = format!(
        "{} {} {}",
        outcome.version,
        outcome.status.unwrap_or(0),
        outcome.reason
    );
    Ok(ReplayResponse {
        status: outcome.status.unwrap_or(0),
        reason: outcome.reason,
        http_version: outcome.version,
        headers: outcome.headers,
        kind: kind_of(&content_type, &outcome.body),
        size: outcome.body.len() as u64,
        body: base64_encode(&outcome.body),
        duration_ms: outcome.duration_ms,
        url: url.clone(),
        status_line,
        issues: Vec::new(),
    })
}

fn fill_record(record: &mut crate::capture::FlowRecord, outcome: &Outcome) {
    let content_type = header(&outcome.headers, "content-type").unwrap_or_default();
    // Le corps est stocké tel qu'il circule (encodé) : on retire `Content-Encoding` pour que
    // l'interface l'affiche directement, comme pour un flux capturé.
    let mut headers = outcome.headers.clone();
    headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-encoding"));
    let mut message = crate::capture::StoredMessage::new(headers.clone(), &outcome.body);
    message.duration_ms = Some(outcome.duration_ms);
    record.response = Some(crate::capture::StoredResponse {
        status: outcome.status.unwrap_or(502),
        reason: outcome.reason.clone(),
        http_version: outcome.version.clone(),
        message,
    });
    record.response_start = format!(
        "{} {} {}",
        outcome.version,
        outcome.status.unwrap_or(502),
        outcome.reason
    );
    let _ = content_type;
    if let Some(error) = &outcome.error {
        record.issues.push(error.clone());
    }
}

/// Résultat d'une occurrence d'attaque.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttackResult {
    pub index: usize,
    pub label: String,
    pub status: Option<u16>,
    pub length: u64,
    pub duration_ms: f64,
    pub error: Option<String>,
}

/// Exécute une attaque : pour chaque payload, remplace les marqueurs `§…§` (ou les positions
/// textuelles fournies) puis envoie la requête. Le parallélisme est borné.
pub async fn attack(
    request: ReplayRequest,
    payloads: Vec<String>,
    concurrency: usize,
) -> Result<Vec<AttackResult>> {
    let semaphore = Arc::new(tokio::sync::Semaphore::new(concurrency.clamp(1, 64)));
    let mut tasks = Vec::with_capacity(payloads.len());
    for (index, payload) in payloads.into_iter().enumerate() {
        let request = request.clone();
        let permit = semaphore.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = permit.acquire_owned().await.expect("sémaphore");
            let substituted = substitute(&request, &payload);
            match prepare(&substituted) {
                Ok(prepared) => {
                    let outcome = send_one(prepared).await;
                    match outcome.error {
                        Some(error) => AttackResult {
                            index,
                            label: payload,
                            status: outcome.status,
                            length: outcome.body.len() as u64,
                            duration_ms: outcome.duration_ms,
                            error: Some(error),
                        },
                        None => AttackResult {
                            index,
                            label: payload,
                            status: outcome.status,
                            length: outcome.body.len() as u64,
                            duration_ms: outcome.duration_ms,
                            error: None,
                        },
                    }
                }
                Err(err) => AttackResult {
                    index,
                    label: payload,
                    status: None,
                    length: 0,
                    duration_ms: 0.0,
                    error: Some(err.to_string()),
                },
            }
        }));
    }
    let mut results = Vec::with_capacity(tasks.len());
    for task in tasks {
        if let Ok(result) = task.await {
            results.push(result);
        }
    }
    results.sort_by_key(|result| result.index);
    Ok(results)
}

/// Remplace chaque marqueur `§…§` par le payload, et laisse les autres marqueurs vides.
fn substitute(request: &ReplayRequest, payload: &str) -> ReplayRequest {
    let body = base64_decode(&request.body).unwrap_or_default();
    let body_text = String::from_utf8_lossy(&body).into_owned();
    let (new_body, _) = replace_markers(&body_text, payload);
    let mut headers = request.headers.clone();
    for (_, value) in headers.iter_mut() {
        let (replaced, _) = replace_markers(value, payload);
        *value = replaced;
    }
    let (url, _) = replace_markers(&request.url, payload);
    ReplayRequest {
        method: request.method.clone(),
        url,
        headers,
        body: base64_encode(new_body.as_bytes()),
        insecure_tls: request.insecure_tls,
        line: None,
    }
}

fn replace_markers(text: &str, payload: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut count = 0;
    while let Some(start) = rest.find('§') {
        out.push_str(&rest[..start]);
        let after = &rest[start + '§'.len_utf8()..];
        match after.find('§') {
            Some(end) => {
                out.push_str(payload);
                rest = &after[end + '§'.len_utf8()..];
                count += 1;
            }
            None => {
                out.push('§');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_all_markers() {
        let request = ReplayRequest {
            method: "GET".into(),
            url: "http://x/§a§?p=§b§".into(),
            headers: vec![("X-Test".into(), "§val§".into())],
            body: base64_encode("id=§a§&n=§b§".as_bytes()),
            insecure_tls: false,
            line: None,
        };
        let out = substitute(&request, "PAY");
        assert_eq!(out.url, "http://x/PAY?p=PAY");
        assert_eq!(out.headers[0].1, "PAY");
        assert_eq!(
            String::from_utf8(base64_decode(&out.body).unwrap()).unwrap(),
            "id=PAY&n=PAY"
        );
    }
}
