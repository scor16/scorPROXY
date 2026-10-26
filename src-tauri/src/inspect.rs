//! Sonde de diagnostic : la page appelle `__TAURI_INTERNALS__.invoke('plugin:inspect|store')`
//! et le rapport JSON arrive dans le corps de la requête IPC ; il est recopié dans
//! `SCORPROXY_INSPECT_OUT` pour analyse sans interface graphique.

use tauri::http::Request;

/// Enregistrée via `register_uri_scheme_protocol("inspect", ...)` : URL
/// `ipc://localhost/store`.
pub fn store(request: Request<Vec<u8>>) {
    if let Ok(path) = std::env::var("SCORPROXY_INSPECT_OUT") {
        let body = String::from_utf8_lossy(request.body()).to_string();
        // Le corps est `{"cmd":"plugin:inspect|store","payload":{"value":"..."}}`.
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
            let report = value
                .get("payload")
                .and_then(|p| p.get("value"))
                .and_then(|v| v.as_str())
                .unwrap_or(&body)
                .to_string();
            let _ = std::fs::write(path, report);
        }
    }
}
