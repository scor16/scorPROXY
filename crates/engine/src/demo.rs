//! Flux de démonstration : injecte trois échanges typiques dans le journal, pour vérifier
//! l'inspecteur et les captures sans dépendre d'une navigation réelle.

use scorproxy_core::capture::{FlowRecord, Journal, StoredMessage, StoredResponse, now_millis};

/// Trois flux : une réponse JSON (GET /json), un formulaire (POST /form), une erreur 404.
pub fn seed(journal: &Journal) {
    let json_body = r#"{
  "utilisateur": {"id": 12, "nom": "Tom", "roles": ["admin", "testeur"], "actif": true},
  "projets": [
    {"id": 1, "nom": "scorPROXY", "etoiles": 0},
    {"id": 2, "nom": "fixtures", "etoiles": null}
  ],
  "latenceMs": 4,
  "ratio": 0.1574
}"#;
    let form = "id=1&page=2&recherche=scor%20proxy";

    insert(
        journal,
        "GET",
        "/json",
        200,
        "OK",
        "application/json; charset=utf-8",
        json_body,
        Vec::new(),
    );
    insert(
        journal,
        "POST",
        "/form",
        200,
        "OK",
        "application/x-www-form-urlencoded",
        form,
        vec![
            (
                "content-type",
                "application/x-www-form-urlencoded".to_string(),
            ),
            ("content-length", form.len().to_string()),
        ],
    );
    insert(
        journal,
        "GET",
        "/status/404",
        404,
        "Not Found",
        "application/json",
        "{\n  \"code\": 404,\n  \"raison\": \"Not Found\"\n}",
        Vec::new(),
    );
}

#[allow(clippy::too_many_arguments)]
fn insert(
    journal: &Journal,
    method: &str,
    target: &str,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &str,
    request_headers: Vec<(&str, String)>,
) {
    let id = journal.next_id();
    let seq = journal.next_seq(true);
    let mut headers: Vec<(String, String)> = vec![
        ("Host".into(), "127.0.0.1:8888".into()),
        ("User-Agent".into(), "scorPROXY-demo/1.0".into()),
        ("Accept".into(), "*/*".into()),
    ];
    headers.extend(
        request_headers
            .into_iter()
            .map(|(name, value)| (name.to_string(), value)),
    );
    let request = StoredMessage::new(headers, body.as_bytes());
    let response_headers = vec![
        ("Content-Type".to_string(), content_type.to_string()),
        ("Content-Length".to_string(), body.len().to_string()),
        (
            "Date".to_string(),
            "Fri, 05 Dec 2026 12:00:00 GMT".to_string(),
        ),
    ];
    let mut message = StoredMessage::new(response_headers, body.as_bytes());
    message.duration_ms = Some(3.2);
    let record = FlowRecord {
        id,
        seq,
        timestamp: now_millis(),
        method: method.into(),
        scheme: "http".into(),
        host: "127.0.0.1".into(),
        port: 8888,
        target: target.into(),
        client: "127.0.0.1".into(),
        request_start: format!("{method} {target} HTTP/1.1"),
        request,
        response_start: format!("HTTP/1.1 {status} {reason}"),
        response: Some(StoredResponse {
            status,
            reason: reason.into(),
            http_version: "HTTP/1.1".into(),
            message,
        }),
        issues: Vec::new(),
        started_at: Some(std::time::Instant::now()),
    };
    journal.completed(record, status >= 500);
}
