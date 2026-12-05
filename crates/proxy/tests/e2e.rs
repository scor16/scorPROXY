//! Test de bout en bout : proxy MITM + capture + replay.
//!
//! - origines locales : HTTP en clair et HTTPS (feuille signée par la CA générée) ;
//! - client « navigateur » : CONNECT au proxy, puis TLS vérifiant la CA, comme un
//!   navigateur configuré avec le certificat scorPROXY ;
//! - vérifications : les octets traversent intacts, les deux flux sont journalisés avec
//!   statut et corps, et le replay direct renvoie la réponse de l'origine.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use http::Request;
use http_body_util::{BodyExt, Full};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use scorproxy_core::{
    capture::Journal,
    certs::{self, CaConfig},
    model::{base64_decode, ReplayRequest},
    proxy, replay,
};

const ECHO_BODY: &[u8] = b"{\"ok\":true,\"echo\":\"bonjour\"}";
#[allow(dead_code)]
const _ECHO: &[u8] = ECHO_BODY;

fn origin_router() -> Router {
    Router::new()
        .route(
            "/api/echo",
            axum::routing::any(|req: Request<axum::body::Body>| async move {
                let (parts, body) = req.into_parts();
                let bytes = body
                    .collect()
                    .await
                    .map(|b| b.to_bytes())
                    .unwrap_or_default();
                let mut response = axum::response::Response::new(axum::body::Body::from(bytes));
                *response.status_mut() = if parts.method == http::Method::GET {
                    http::StatusCode::OK
                } else {
                    http::StatusCode::CREATED
                };
                response
                    .headers_mut()
                    .insert("content-type", "application/json".parse().unwrap());
                response
                    .headers_mut()
                    .insert("x-method", parts.method.as_str().parse().unwrap());
                response
            }),
        )
        .fallback(|| async { (http::StatusCode::OK, "body-ok") })
}

async fn http_origin() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, origin_router()).await {
            eprintln!("origine HTTP arrêtée : {err}");
        }
    });
    addr
}

async fn https_origin(pki: &PathBuf) -> SocketAddr {
    // Feuille « localhost » signée par la CA générée (même chaîne que le MITM).
    let key_path = std::fs::read_dir(pki)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "key"))
        .unwrap();
    let pem_text = std::fs::read_to_string(key_path.with_extension("pem")).unwrap();
    let key_pem = std::fs::read_to_string(&key_path).unwrap();
    let issuer =
        rcgen::Issuer::from_ca_cert_pem(&pem_text, rcgen::KeyPair::from_pem(&key_pem).unwrap())
            .unwrap();
    let leaf_key = rcgen::KeyPair::generate().unwrap();
    let leaf = certs::leaf_params("localhost")
        .unwrap()
        .signed_by(&leaf_key, &issuer)
        .unwrap();

    let mut tls = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(leaf.der().to_vec())],
            PrivateKeyDer::try_from(leaf_key.serialize_der()).unwrap(),
        )
        .unwrap();
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(stream).await else {
                    return;
                };
                let io = hyper_util::rt::TokioIo::new(tls);
                let service =
                    hyper::service::service_fn(|req: Request<hyper::body::Incoming>| async move {
                        let (parts, body) = req.into_parts();
                        let bytes = body
                            .collect()
                            .await
                            .map(|b| b.to_bytes())
                            .unwrap_or_default();
                        // Écho du corps reçu : prouve que la requête traverse le MITM intact.
                        let mut response = hyper::Response::new(Full::new(bytes));
                        *response.status_mut() = hyper::StatusCode::CREATED;
                        response
                            .headers_mut()
                            .insert("content-type", "application/json".parse().unwrap());
                        response
                            .headers_mut()
                            .insert("x-method", parts.method.as_str().parse().unwrap());
                        Ok::<_, std::convert::Infallible>(response)
                    });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    addr
}

/// Client « navigateur » : CONNECT au proxy puis TLS vérifiant `issuer_der`.
async fn browser_exchange(
    proxy: SocketAddr,
    origin: SocketAddr,
    request_text: &str,
    issuer_der: &[u8],
) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut socket = tokio::net::TcpStream::connect(proxy).await.unwrap();
    let connect = format!(
        "CONNECT localhost:{} HTTP/1.1\r\nHost: localhost:{}\r\n\r\n",
        origin.port(),
        origin.port()
    );
    socket.write_all(connect.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8; 1];
        socket.read_exact(&mut byte).await.unwrap();
        head.push(byte[0]);
    }
    assert!(
        String::from_utf8_lossy(&head).starts_with("HTTP/1.1 200"),
        "CONNECT refusé : {}",
        String::from_utf8_lossy(&head)
    );

    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(issuer_der.to_vec()))
        .unwrap();
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(
            rustls::pki_types::ServerName::try_from("localhost").unwrap(),
            socket,
        )
        .await
        .expect("handshake TLS à travers le MITM");

    tls.write_all(request_text.as_bytes()).await.unwrap();
    // Lecture de la réponse selon `Content-Length` : `keep-alive` explicite côté origine
    // évite une course avec la fermeture par `Connection: close` (relayé par le proxy).
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let read = tokio::time::timeout_at(deadline, tls.read(&mut chunk)).await;
        match read {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => {
                buffer.extend_from_slice(&chunk[..n]);
                if body_complete(&buffer) {
                    break;
                }
            }
            Ok(Err(_)) => break,
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

/// `true` quand les entêtes et le corps annoncé par `Content-Length` sont arrivés.
fn body_complete(buffer: &[u8]) -> bool {
    let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|value| value.trim().parse::<usize>().ok());
    length.is_some_and(|length| buffer.len() >= end + 4 + length)
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("scorproxy-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread")]
async fn captures_http_and_https_and_replays() {
    scorproxy_core::init_crypto();
    let dir = temp_dir("main");
    let (authority, files) = certs::load(&CaConfig {
        dir: dir.clone(),
        install_root_only: false,
        organization: Some("scorPROXY Test".into()),
        cache_size: 50,
    })
    .unwrap();
    let issuer_der = std::fs::read(&files.issuer_pem).unwrap();
    let issuer_der = pem_der(&issuer_der);
    assert_eq!(
        files.root_pem, files.issuer_pem,
        "la CA qui signe est celle à installer"
    );

    let journal = Journal::new(1_000, 1_000);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    let running = proxy::run_with_listener(
        listener,
        authority,
        journal.clone(),
        proxy::ProxyConfig {
            listen: proxy_addr,
            client_label: Arc::new(|addr: SocketAddr| addr.ip().to_string()),
            // L'origine de test présente une feuille signée par la CA scorPROXY.
            extra_trust_pem: Some(files.issuer_pem.clone()),
            bypass: Vec::new(),
        },
    )
    .await
    .unwrap();

    let http_addr = http_origin().await;
    let https_addr = https_origin(&dir).await;

    // 1) HTTP en clair via le proxy : requête en forme absolue dans le tunnel.
    let plain =
        format!("GET http://{http_addr}/plain?x=1 HTTP/1.1\r\nHost: {http_addr}\r\nConnection: close\r\n\r\n");
    let mut plain_socket = tokio::net::TcpStream::connect(proxy_addr).await.unwrap();
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        plain_socket.write_all(plain.as_bytes()).await.unwrap();
        let mut buffer = Vec::new();
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            plain_socket.read_to_end(&mut buffer),
        )
        .await;
        let text = String::from_utf8_lossy(&buffer);
        assert!(
            text.starts_with("HTTP/1.1 200"),
            "réponse HTTP inattendue : {text}"
        );
        assert!(text.ends_with("body-ok"), "corps HTTP inattendu : {text}");
    }

    // 2) HTTPS via CONNECT + MITM : le corps et le statut passent intacts.
    let https_text = browser_exchange(
        proxy_addr,
        https_addr,
        &format!(
            "POST /api/echo HTTP/1.1\r\nHost: localhost:{}\r\nContent-Type: text/plain\r\nContent-Length: 11\r\nConnection: close\r\n\r\npayload-123",
            https_addr.port()
        ),
        &issuer_der,
    )
    .await;
    assert!(
        https_text.starts_with("HTTP/1.1 201"),
        "réponse HTTPS inattendue : {https_text}"
    );
    assert!(
        https_text.ends_with("payload-123"),
        "corps HTTPS non traversé : {https_text}"
    );
    assert!(
        https_text.contains("X-Method: POST"),
        "méthode non traversée : {https_text}"
    );

    // 3) Journal : deux flux, statuts et corps conformes.
    for _ in 0..100 {
        if journal.summaries().len() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let flows = journal.summaries();
    assert_eq!(flows.len(), 2, "flux journalisés : {flows:?}");
    let https_flow = flows
        .iter()
        .find(|flow| flow.scheme == "https")
        .unwrap_or_else(|| panic!("flux HTTPS absent : {flows:?}"));
    assert_eq!(https_flow.method, "POST");
    assert_eq!(https_flow.status, Some(201));
    assert_eq!(https_flow.port, https_addr.port());
    assert_eq!(https_flow.target, "/api/echo");

    let record = journal.get(https_flow.id).unwrap();
    assert_eq!(
        String::from_utf8(record.request.raw()).unwrap(),
        "payload-123"
    );
    let response = record.response.clone().expect("réponse journalisée");
    assert_eq!(
        String::from_utf8(response.message.raw()).unwrap(),
        "payload-123"
    );
    let http_flow = flows
        .iter()
        .find(|flow| flow.scheme == "http")
        .expect("flux HTTP");
    assert_eq!(http_flow.status, Some(200));

    // 4) Replay : même requête rejouée directement vers l'origine (TLS libre : certificat local).
    let draft = scorproxy_core::model::replay_from_record(&record);
    assert_eq!(draft.method, "POST");
    assert!(draft.url.ends_with("/api/echo"));
    let replayed = replay::send(ReplayRequest {
        insecure_tls: true,
        ..draft.clone()
    })
    .await
    .unwrap();
    assert_eq!(replayed.status, 201);
    assert_eq!(
        String::from_utf8(base64_decode(&replayed.body).unwrap()).unwrap(),
        "payload-123"
    );

    // 5) Sans TLS libre, le certificat local est refusé (preuve que la validation est active).
    assert!(replay::send(ReplayRequest {
        insecure_tls: false,
        ..draft
    })
    .await
    .is_err());

    running.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn captures_gzip_origin_bodies_decoded() {
    scorproxy_core::init_crypto();
    // Origine qui répond en gzip : le corps journalisé doit être lisible (décompression
    // à l'inspection), et le client reçoit toujours un corps valide.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let body = std::sync::Arc::new({
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            use std::io::Write;
            encoder.write_all(b"contenu decompresse").unwrap();
            encoder.finish().unwrap()
        });
        let router = Router::new().fallback(move || {
            let body = body.clone();
            async move {
                let mut response =
                    axum::response::Response::new(axum::body::Body::from((*body).clone()));
                response
                    .headers_mut()
                    .insert("content-encoding", "gzip".parse().unwrap());
                response
                    .headers_mut()
                    .insert("content-type", "text/plain".parse().unwrap());
                response
            }
        });
        axum::serve(listener, router).await.unwrap();
    });

    let dir = temp_dir("gzip");
    let (authority, _files) = certs::load(&CaConfig {
        dir: dir.clone(),
        install_root_only: false,
        organization: Some("gzip".into()),
        cache_size: 10,
    })
    .unwrap();
    let journal = Journal::new(100, 100);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = listener.local_addr().unwrap();
    let running = proxy::run_with_listener(
        listener,
        authority,
        journal.clone(),
        proxy::ProxyConfig {
            listen: proxy_addr,
            client_label: Arc::new(|_| "test".into()),
            extra_trust_pem: None,
            bypass: Vec::new(),
        },
    )
    .await
    .unwrap();

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut socket = tokio::net::TcpStream::connect(proxy_addr).await.unwrap();
    let request = format!(
        "GET http://{addr}/g HTTP/1.1\r\nHost: {addr}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut buffer = Vec::new();
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        socket.read_to_end(&mut buffer),
    )
    .await;
    let text = String::from_utf8_lossy(&buffer);
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(
        text.contains("contenu decompresse"),
        "corps décodé attendu côté client : {text}"
    );

    for _ in 0..100 {
        if journal.summaries().len() == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let flow = journal
        .summaries()
        .into_iter()
        .next()
        .expect("flux journalisé");
    let record = journal.get(flow.id).unwrap();
    assert_eq!(
        String::from_utf8(record.response.clone().unwrap().message.raw()).unwrap(),
        "contenu decompresse"
    );

    running.stop().await;
    let _ = std::fs::remove_dir_all(&dir);
}

fn pem_der(pem_bytes: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(pem_bytes);
    let encoded: String = text
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64_decode(&encoded).expect("PEM valide")
}
