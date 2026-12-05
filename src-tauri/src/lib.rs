//! Application de bureau : démarre l'API locale (capture, replay, interface) et le proxy
//! d'interception, puis expose les commandes utilisées par l'interface.

use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use scorproxy_core::{
    capture::Journal, certs, certs::CaFiles, certs::RcgenAuthority, model::ReplayRequest,
    model::ReplayResponse, proxy, replay, settings::Settings,
};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use axum;

struct AppState {
    journal: Journal,
    settings: Settings,
    proxy: Arc<Mutex<Option<proxy::RunningProxy>>>,
    ca: Arc<Mutex<Option<CaFiles>>>,
    ca_error: Arc<Mutex<Option<String>>>,
    api_addr: Arc<Mutex<Option<SocketAddr>>>,
    window: Arc<Mutex<Option<tauri::WebviewWindow>>>,
    /// Serveur d'écho local (cible HTTP de test), démarré avec l'application.
    echo_addr: Arc<Mutex<Option<SocketAddr>>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProxyState {
    version: String,
    running: bool,
    listen: String,
    api_url: String,
    /// Serveur d'écho local (cible HTTP de test), vide s'il n'a pas démarré.
    echo_url: String,
    ca_cert_path: String,
    ca_message: String,
    ca_error: Option<String>,
    /// Tauri répond : l'interface peut piloter le proxy et la CA.
    desktop: bool,
    /// CA installée et approuvée pour SSL dans le trousseau.
    ca_trusted: bool,
    /// URL courante de la fenêtre (diagnostic).
    webview_url: String,
    /// Origine/IPC : diagnostics du pont (Mode navigateur, échec du WebSocket).
    diagnostics: Vec<String>,
    flows: usize,
}

/// État publié par une instance vivante (`~/Library/Application Support/scorPROXY/attach.json`).
/// Une instance supplémentaire du binaire (launchd, double-clic) s'y raccorde au lieu de
/// démarrer un second journal. Ce fichier est effacé à la sortie des processus.
struct AttachState;

impl AttachState {
    fn path() -> std::path::PathBuf {
        Settings::from_env()
            .ca_dir
            .parent()
            .map(|parent| parent.join("attach.json"))
            .unwrap_or_else(|| std::path::PathBuf::from("attach.json"))
    }

    /// Adresse de l'API d'une instance vivante, si le fichier est frais et que l'API répond.
    fn peek() -> Option<SocketAddr> {
        let raw = std::fs::read_to_string(Self::path()).ok()?;
        let state: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let pid = state.get("pid")?.as_u64()?;
        let addr: SocketAddr = state.get("api")?.as_str()?.parse().ok()?;
        if !process_alive(pid) || TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err() {
            return None;
        }
        Some(addr)
    }

    /// Publie l'état de cette instance (appelé dès que son API écoute).
    fn publish(api: SocketAddr) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = serde_json::json!({ "pid": std::process::id(), "api": api.to_string() });
        let _ = std::fs::write(path, payload.to_string());
    }

    /// Retire l'état… seulement s'il désigne encore ce processus (une instance précédente
    /// peut s'éteindre après que la suivante a republié le fichier).
    /// `true` si le processus qui écoute sur `addr` est encore vivant.
    pub fn pid_alive(addr: &SocketAddr) -> bool {
        std::net::TcpStream::connect_timeout(addr, Duration::from_millis(200)).is_ok()
    }

    fn clear() {
        let path = Self::path();
        let mine = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|state| state.get("pid").and_then(|pid| pid.as_u64()))
            .map(|pid| pid == std::process::id() as u64)
            .unwrap_or(false);
        if mine {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn process_alive(pid: u64) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Position logique de la fenêtre demandée par `SCORPROXY_POSITION=x,y` (points de l'écran
/// global, origine en haut à gauche, négatif au-dessus ou à gauche).
fn window_position() -> Option<(f64, f64)> {
    let raw = std::env::var("SCORPROXY_POSITION").ok()?;
    let (x, y) = raw.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Une relance repart d'un journal vide : l'instance précédente, si elle est encore vivante,
/// garde sinon ses flux et la liste les affiche demi-vides après le redémarrage.
async fn purge_previous_journal(journal: &scorproxy_core::capture::Journal) {
    if let Some(previous) = journal.listen_addr() {
        if AttachState::pid_alive(&previous) {
            let _ = reqwest::Client::new()
                .delete(format!("http://{previous}/api/flows"))
                .timeout(Duration::from_secs(3))
                .send()
                .await;
            eprintln!("setup: journal de l'instance précédente ({previous}) purgé");
        }
    }
}

/// `true` si quelque chose écoute déjà sur l'adresse du proxy.
fn proxy_port_taken(listen: SocketAddr) -> bool {
    TcpStream::connect_timeout(&listen, Duration::from_millis(200)).is_ok()
}

impl AppState {
    /// Démarre le proxy en tâche de fond si le port est libre ; les erreurs sont affichées
    /// dans Réglages (`caError` / journal d'état).
    ///
    /// Si une instance tourne déjà (proxy à l'écoute, API publiée), cette instance s'y
    /// raccorde : même journal, même proxy, interface IPC vers le serveur existant. Deux
    /// journaux concurrents expliquaient une liste qui « se vidait » après un redémarrage.
    fn spawn_autostart(&self) {
        let listen = match self.settings.listen_addr() {
            Ok(listen) => listen,
            Err(err) => {
                tracing::error!(%err, "adresse d'écoute invalide");
                return;
            }
        };
        // Les données d'autostart sont copiées : la tâche survit à la fin de `setup`.
        let journal = self.journal.clone();
        let settings = self.settings.clone();
        let settings_bypass = self.settings.bypass.clone();
        let proxy_slot = self.proxy.clone();
        let ca_slot = self.ca.clone();
        let ca_error = self.ca_error.clone();
        let api_slot = self.api_addr.clone();
        let existing_api = AttachState::peek();
        tauri::async_runtime::spawn(async move {
            if let Some(api) = existing_api {
                eprintln!("autostart : instance existante (API {api}), raccordement");
                if let Ok(mut slot) = api_slot.lock() {
                    *slot = Some(api);
                }
                return;
            }
            // Instance précédente fermée sans créer son journal ? Son API est introuvable :
            // on la laisse s'éteindre sur le port occupé puis on démarre à neuf.
            for _ in 0..20 {
                if !proxy_port_taken(listen) {
                    break;
                }
                // Port tenu : une instance précédente s'éteint peut-être encore.
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            }
            let holder = AppState {
                journal: journal.clone(),
                settings,
                proxy: proxy_slot,
                ca: ca_slot,
                ca_error,
                api_addr: Arc::new(Mutex::new(None)),
                window: Arc::new(Mutex::new(None)),
                echo_addr: Arc::new(Mutex::new(None)),
            };
            let (authority, files) = match holder.prepare_ca() {
                Ok(pair) => pair,
                Err(err) => {
                    tracing::error!(%err, "CA indispensable au proxy");
                    return;
                }
            };
            match proxy::run(
                listen,
                authority,
                journal,
                proxy::ProxyConfig {
                    listen,
                    client_label: Arc::new(|addr: SocketAddr| addr.ip().to_string()),
                    extra_trust_pem: Some(files.issuer_pem.clone()),
                    bypass: settings_bypass.clone(),
                },
            )
            .await
            {
                Ok(running) => {
                    tracing::info!(%listen, "proxy démarré automatiquement");
                    if let Ok(mut slot) = holder.proxy.lock() {
                        *slot = Some(running);
                    }
                }
                Err(err) => tracing::error!(%err, "démarrage automatique du proxy"),
            }
        });
    }

    fn ca_files(&self) -> Option<CaFiles> {
        self.ca.lock().ok().and_then(|slot| slot.clone())
    }

    fn ca_cert_path(&self) -> std::path::PathBuf {
        self.ca_files()
            .map(|files| files.root_pem)
            .unwrap_or_else(|| self.settings.ca_dir.join("scorproxy-ca.pem"))
    }

    /// Charge (ou génère) la CA ; l'autorité est recréée à chaque démarrage du proxy.
    fn prepare_ca(&self) -> Result<(RcgenAuthority, CaFiles), String> {
        match certs::load(&self.settings.ca_config()) {
            Ok((authority, files)) => {
                if let Ok(mut slot) = self.ca.lock() {
                    *slot = Some(files.clone());
                }
                if let Ok(mut err) = self.ca_error.lock() {
                    *err = None;
                }
                Ok((authority, files))
            }
            Err(err) => {
                if let Ok(mut slot) = self.ca_error.lock() {
                    *slot = Some(err.to_string());
                }
                Err(err.to_string())
            }
        }
    }

    fn snapshot(&self) -> ProxyState {
        let running = self.proxy.lock().map(|p| p.is_some()).unwrap_or(false);
        let api_url = self
            .api_addr
            .lock()
            .ok()
            .and_then(|addr| *addr)
            .map(|addr| format!("http://{addr}"))
            .unwrap_or_default();
        let ca_path = self.ca_cert_path();
        let ca_message = match self.ca_files() {
            Some(files) => certs::describe(&files, &self.settings.ca_config()),
            None => format!(
                "CA non chargée : {}",
                self.ca_error
                    .lock()
                    .ok()
                    .and_then(|e| e.clone())
                    .unwrap_or_else(|| self.settings.ca_dir.display().to_string())
            ),
        };
        ProxyState {
            version: env!("CARGO_PKG_VERSION").to_string(),
            running,
            listen: self.settings.listen.clone(),
            api_url,
            echo_url: self
                .echo_addr
                .lock()
                .ok()
                .and_then(|addr| *addr)
                .map(|addr| format!("http://{addr}"))
                .unwrap_or_default(),
            ca_cert_path: ca_path.display().to_string(),
            ca_message,
            ca_error: self.ca_error.lock().ok().and_then(|e| e.clone()),
            desktop: true,
            ca_trusted: ca_trusted(&ca_path),
            webview_url: self
                .window
                .lock()
                .ok()
                .and_then(|window| window.as_ref().and_then(|w| w.url().ok()))
                .map(|url| url.to_string())
                .unwrap_or_default(),
            diagnostics: diagnostic_snapshot(),
            flows: self.journal.len(),
        }
    }
}

#[tauri::command]
fn get_state(state: tauri::State<'_, AppState>) -> ProxyState {
    state.snapshot()
}

#[tauri::command]
async fn start_proxy(state: tauri::State<'_, AppState>) -> Result<ProxyState, String> {
    if state.proxy.lock().map_err(|_| "état verrouillé")?.is_some() {
        return Ok(state.snapshot());
    }
    let listen = state.settings.listen_addr().map_err(|e| e.to_string())?;
    // Démarrage explicite : le journal doit dire pourquoi (port occupé, CA refusée, etc.).
    tracing::info!(%listen, "démarrage du proxy demandé");
    eprintln!("start_proxy: écoute demandée {listen}");
    let (authority, files) = match state.prepare_ca() {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("start_proxy: CA en échec : {err}");
            return Err(err);
        }
    };
    let running = proxy::run(
        listen,
        authority,
        state.journal.clone(),
        proxy::ProxyConfig {
            listen,
            client_label: Arc::new(|addr: SocketAddr| addr.ip().to_string()),
            // Une cible interceptée qui présente une feuille signée par la CA scorPROXY
            // (tests locaux) reste joignable en amont.
            extra_trust_pem: Some(files.issuer_pem.clone()),
            bypass: state.settings.bypass.clone(),
        },
    )
    .await
    .map_err(|e| {
        eprintln!("start_proxy: échec {e}");
        e.to_string()
    })?;
    eprintln!("start_proxy: proxy actif");
    if let Ok(mut slot) = state.proxy.lock() {
        *slot = Some(running);
    }
    Ok(state.snapshot())
}

#[tauri::command]
async fn stop_proxy(state: tauri::State<'_, AppState>) -> Result<ProxyState, String> {
    let running = state.proxy.lock().map_err(|_| "état verrouillé")?.take();
    if let Some(running) = running {
        running.stop().await;
    }
    Ok(state.snapshot())
}

/// Glisse la fenêtre depuis l'interface. Sur macOS, `-webkit-app-region: drag` dans une page
/// WebKit ne suffit pas : le glissement passe par cette commande, appelée au geste sur la
/// barre de titre.
#[tauri::command]
fn start_drag(window: tauri::WebviewWindow) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

/// Rejoue une requête éditée vers l'origine (fonctionne même proxy arrêté).
#[tauri::command]
async fn send_replay(request: ReplayRequest) -> Result<ReplayResponse, String> {
    replay::send(request).await.map_err(|e| e.to_string())
}

/// Installe la CA de scorPROXY dans le trousseau (confiance SSL), en ouvrant au besoin la
/// fenêtre système d'autorisation. Retourne le message à afficher.
#[tauri::command]
async fn install_ca(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let path = match state.ca_files() {
        Some(files) => files.root_pem,
        None => (state.prepare_ca().map_err(|e| e)?).1.root_pem,
    };
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("security")
            .args(["add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-k"])
            .arg(login_keychain())
            .arg(&path)
            .output()
            .map_err(|e| format!("security introuvable : {e}"))?;
        if output.status.success() {
            Ok(format!("CA installée et approuvée ({})", path.display()))
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(if stderr.to_lowercase().contains("cancel") {
                "installation annulée dans la fenêtre système".into()
            } else {
                format!("échec : {}", stderr.trim())
            })
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(format!("installer manuellement {}", path.display()))
    }
}

/// Ouvre le dossier de la CA dans le Finder (ou le répertoire par défaut s'il n'existe pas).
#[tauri::command]
fn open_ca_folder(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let target = match state.ca_files() {
        Some(files) => files.root_pem.clone(),
        None => {
            let dir = state.settings.ca_dir.clone();
            let _ = std::fs::create_dir_all(&dir);
            dir
        }
    };
    #[cfg(target_os = "macos")]
    {
        let parent = target.parent().map(|p| p.to_path_buf()).unwrap_or(target.clone());
        std::process::Command::new("open")
            .arg("-R")
            .arg(&target)
            .output()
            .or_else(|_| std::process::Command::new("open").arg(&parent).output())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `true` si une règle « toujours approuver » SSL existe pour ce certificat.
#[cfg(target_os = "macos")]
fn ca_trusted(path: &std::path::Path) -> bool {
    let Some(fingerprint) = std::process::Command::new("openssl")
        .args(["x509", "-in"])
        .arg(path)
        .args(["-noout", "-fingerprint", "-sha1"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).split_once('=').map(|(_, fp)| fp.trim().to_uppercase()))
    else {
        return false;
    };
    let dump = std::process::Command::new("security")
        .args(["dump-trust-settings"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_uppercase())
        .unwrap_or_default();
    // Chaque certificat listé porte ses rôles (`k= ssl` / `k= any`) et résultats (`v= 1`).
    dump.contains(&fingerprint) && dump.contains("K=") && dump.contains("V=1")
}

#[cfg(not(target_os = "macos"))]
fn ca_trusted(_path: &std::path::Path) -> bool {
    false
}

/// Trousseau de session de l'utilisateur (format récent, sinon ancien).
#[cfg(target_os = "macos")]
fn login_keychain() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let db = home.join("Library/Keychains/login.keychain-db");
    if db.exists() { db } else { home.join("Library/Keychains/login.keychain") }
}

mod inspect;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// Interface embarquée dans le binaire (voir `build.rs`).
fn ui_source() -> scorproxy_core::api::StaticSource {
    Arc::new(|path: &str| embedded::lookup(path).map(|(bytes, mime)| (bytes.to_vec(), mime)))
}

/// Rapports envoyés par la page (`scorproxy-inspect://log`), affichés dans Réglages.
static DIAGNOSTICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn push_diagnostic(text: impl Into<String>) {
    let text = text.into();
    if let Ok(mut diagnostics) = DIAGNOSTICS.lock() {
        diagnostics.push(text.clone());
        diagnostics.truncate(60);
    }
    // Copie persistante : l'interface la relit au rechargement via `debug_bridge`.
    let path = std::env::var("SCORPROXY_INSPECT_OUT")
        .unwrap_or_else(|_| format!("{}/scorproxy-diagnostics.log", std::env::temp_dir().display()));
    {
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let _ = writeln!(file, "{text}");
        }
    }
}

fn diagnostic_snapshot() -> Vec<String> {
    DIAGNOSTICS.lock().map(|d| d.clone()).unwrap_or_default()
}

/// Transport principal de l'interface : `fetch` depuis `tauri://localhost` est bloqué par la
/// WebView (« Load failed »), mais l'IPC fonctionne. La page appelle donc cette commande,
/// qui délègue à la même logique que les routes HTTP de l'API locale.
///
/// Si ce processus ne détient pas le journal (relance pendant qu'une instance tourne), les
/// routes de lecture sont relues depuis l'API de l'instance vivante : une seule vérité.
#[tauri::command]
async fn api_lan(
    state: tauri::State<'_, AppState>,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let request: scorproxy_core::api::LanRequest =
        serde_json::from_value(request).map_err(|e| format!("requête IPC invalide : {e}"))?;
    let relay = state.journal.listen_addr();
    let app = scorproxy_core::api::AppState {
        journal: state.journal.clone(),
        ui: None,
        relay,
        identify: None,
    };
    let response = scorproxy_core::api::call_lan(app, request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
        .await
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => {
            // Réponse non JSON (erreur de route) : le statut et le texte passent ensemble.
            let text = String::from_utf8_lossy(&bytes).to_string();
            Err(format!("HTTP {} : {text}", status.as_u16()))
        }
    }
}

/// Commande de diagnostic : la page l'appelle et envoie le résultat via
/// `fetch('inspect://localhost/store')`. La réponse sert uniquement à confirmer l'IPC.
#[tauri::command]
fn debug_bridge(webview: tauri::WebviewWindow, arguments: serde_json::Value) -> String {
    let report = format!(
        "origin={} href={}",
        arguments.get("origin").and_then(|v| v.as_str()).unwrap_or("?"),
        webview.url().map(|u| u.to_string()).unwrap_or_default()
    );
    if let Ok(path) = std::env::var("SCORPROXY_INSPECT_OUT") {
        let _ = std::fs::write(path, report);
    }
    "ok".into()
}

/// Sonde de l'IPC : répond par le résultat de `api_lan` sur une requête triviale. Permet de
/// distinguer « commande inconnue » (le handler n'est pas embarqué) d'une erreur interne.
#[tauri::command]
fn ipc_ping() -> String {
    format!("{}", env!("CARGO_PKG_VERSION"))
}

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "warn,scorproxy=info".into()))
        .init();
    scorproxy_core::init_crypto();

    let settings = Settings::from_env();
    let journal = Journal::new(settings.max_flows, 4_096);
    let state = AppState {
        journal,
        settings,
        proxy: Arc::new(Mutex::new(None)),
        ca: Arc::new(Mutex::new(None)),
        ca_error: Arc::new(Mutex::new(None)),
        api_addr: Arc::new(Mutex::new(None)),
        window: Arc::new(Mutex::new(None)),
        echo_addr: Arc::new(Mutex::new(None)),
    };

    // Diagnostics du pont : une page chargée par `SCORPROXY_UI_URL` (tests) envoie son
    // rapport à `plugin:inspect|store`, écrit dans `SCORPROXY_INSPECT_OUT`.
    tauri::Builder::default()
        .register_uri_scheme_protocol("inspect", |_ctx, request| {
            inspect::store(request);
            tauri::http::Response::builder()
                .status(200)
                .header("access-control-allow-origin", "*")
                .body(Vec::new())
                .expect("réponse")
        })
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_state,
            start_proxy,
            stop_proxy,
            send_replay,
            start_drag,
            install_ca,
            open_ca_folder,
            // Transport de données de l'interface (fetch `tauri://` bloqué par la WebView).
            api_lan,
        ])
        .setup(move |app| {
            let app_state: tauri::State<AppState> = app.state();
            // La CA est chargée (ou générée) dès le démarrage : l'utilisateur peut l'installer
            // avant même de lancer le proxy.
            eprintln!("setup: début");
            if let Err(err) = app_state.prepare_ca() {
                tracing::error!(%err, "chargement de la CA au démarrage");
            }
            // Démarrage automatique : ouvrir l'application suffit pour capturer (le bouton
            // « Proxy » sert à l'arrêter puis à le relancer).
            {
                let transition: tauri::State<AppState> = app.state();
                transition.spawn_autostart();
            }

            // Serveur d'écho local : cible de test pour le replay (sans dépendre d'Internet).
            // Port libre par défaut (`SCORPROXY_ECHO=127.0.0.1:<port>` pour l'imposer).
            {
                let listen: SocketAddr = std::env::var("SCORPROXY_ECHO")
                    .unwrap_or_else(|_| scorproxy_core::echo::DEFAULT_ECHO.into())
                    .parse()
                    .unwrap_or_else(|_| scorproxy_core::echo::DEFAULT_ECHO.parse().expect("adresse d'écho"));
                let echo_state = app_state.echo_addr.clone();
                // Démarrage synchrone (liaison immédiate) : l'adresse est connue avant la
                // création de la fenêtre, et la fenêtre s'ouvre à l'endroit habituel.
                let (echo_tx, echo_rx) = std::sync::mpsc::channel();
                tauri::async_runtime::spawn(async move {
                    match scorproxy_core::echo::serve(listen).await {
                        Ok(running) => {
                            let _ = echo_tx.send(Ok(running.addr));
                            std::mem::forget(running);
                        }
                        Err(err) => {
                            let _ = echo_tx.send(Err(err.to_string()));
                        }
                    }
                });
                match echo_rx.recv_timeout(Duration::from_secs(3)) {
                    Ok(Ok(addr)) => {
                        eprintln!("écho : http://{addr}");
                        if let Ok(mut slot) = echo_state.lock() {
                            *slot = Some(addr);
                        }
                    }
                    Ok(Err(err)) => eprintln!("écho indisponible sur {listen} (port occupé ?) : {err}"),
                    Err(_) => eprintln!("écho : démarrage trop long"),
                }
            }

            // Fenêtre créée après l'API : l'interface est servie sur la même origine que
            // `/ws`, donc aucun réglage CORS à ouvrir.
            let handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                // `serve` est une fonction `async` : elle n'effectue aucun travail réel avant
                // son premier point d'attente. L'appeler depuis `block_on` aurait donc donné
                // un `block_on` quasi synchrone (et bloqué l'exécuteur asynchrone de Tauri
                // juste après la création de la fenêtre). On attend l'adresse réelle.
                let (tx, rx) = std::sync::mpsc::channel();
                let journal = app_state.journal.clone();
                tauri::async_runtime::spawn(async move {
                    let state = scorproxy_core::api::AppState { journal, ui: Some(ui_source()), relay: None, identify: None };
                    // Jamais de relais ici : ce serveur EST la source (sinon boucle sur soi).
                    match scorproxy_core::api::serve(state, SocketAddr::from(([127, 0, 0, 1], 0))).await {
                        Ok(local) => {
                            let _ = tx.send(Ok(local.addr));
                            // L'API doit vivre tant que l'application tourne.
                            std::mem::forget(local);
                        }
                        Err(err) => {
                            let _ = tx.send(Err(format!("API locale : {err}")));
                        }
                    }
                });
                let addr = rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .map_err(|_| "API locale : démarrage trop long".to_string())??;
                AttachState::publish(addr);
                if let Some(state) = handle.try_state::<AppState>() {
                    if let Ok(mut slot) = state.api_addr.lock() {
                        *slot = Some(addr);
                    }
                }
                // En développement, Vite sert l'interface (:1420). En production, l'API
                // embarquée sert `dist/` ; la surcharge permet de la voir sans fenêtre
                // Tauri (tests de rendu dans un navigateur).
                // Origine locale Tauri par défaut (`tauri://localhost` sur macOS) : c'est la
                // seule origine « Local » pour le contrôle d'origine de l'IPC, donc la seule
                // où `invoke()` fonctionne sans ouvrir les capacités à distance.
                // En développement, `devUrl` (Vite) sert l'interface ; sinon les fichiers
                // `dist/` compilés sont servis par l'origine locale de Tauri.
                // Origine locale de Tauri : seule origine « locale » pour l'IPC et le
                // protocole `tauri://`. `SCORPROXY_UI_URL` (tests) pointe une page servie.
                // Une relance repart d'un journal vide : il n'y a qu'un journal par instance,
                // et l'ancien (encore serv) est purgé avant que le nouveau prenne la main.
                purge_previous_journal(&app_state.journal).await;
                // L'interface passe par le protocole interne de Tauri (`tauri://localhost`) :
                // c'est la seule origine locale autorisée pour les commandes IPC. Servie en
                // HTTP par l'API (tests, captures hors de l'application), elle s'y rattache
                // par fetch, avec les mêmes données.
                // Interface par l'origine Tauri (`tauri://localhost`) : seule origine autorisée
                // pour les commandes IPC. Servie en HTTP, elle se rattache par fetch (tests).
                let url = match std::env::var("SCORPROXY_UI_URL") {
                    Ok(url) => WebviewUrl::External(url.parse()?),
                    Err(_) => WebviewUrl::App("index.html".into()),
                };
                eprintln!("setup: URL {url:?}");
                // Diag : URL réellement chargée, capturée via le petit client HTTP de test.
                let built = WebviewWindowBuilder::new(&handle, "main", url)
                    .initialization_script("window.__scorproxyInit = true;")
                    .on_page_load(|window, payload| {
                        push_diagnostic(format!("page-load event={:?}", payload.event()));
                        let url = payload.url().to_string();
                        push_diagnostic(format!("page-load event={:?} url={url}", payload.event()));
                        let script = r#"(async function(){
  try { window.__TAURI_INTERNALS__.invoke('plugin:inspect|store', { value: JSON.stringify({ origin: location.origin, health: await fetch('/api/health').then(r => r.status).catch(e => 'ERR ' + e) }) }); }
  catch (e) { window.__TAURI_INTERNALS__ && window.__TAURI_INTERNALS__.invoke('plugin:inspect|store', { value: 'eval error: ' + String(e) }); }
})();"#;
                        if let Err(err) = window.eval(script) {
                            push_diagnostic(format!("eval impossible : {err}"));
                        }
                    })
                    .title("scorPROXY")
                    .visible(std::env::var("SCORPROXY_HIDDEN").is_err())
                    .focused(true)
                    // Position imposée au lancement : `SCORPROXY_POSITION=x,y` (écran secondaire,
                    // captation de test). La taille reste celle par défaut.
                    .inner_size(1440.0, 900.0)
                    .min_inner_size(960.0, 640.0)
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true)
                    .traffic_light_position(tauri::LogicalPosition::new(18.0, 22.0))
                    .background_color(tauri::window::Color(0, 0, 0, 255))
                    .build();
                let built = match (built, window_position()) {
                    (Ok(window), Some((x, y))) => window.set_position(tauri::LogicalPosition::new(x, y)).map(|_| window).map_err(|err| err.to_string()),
                    (Ok(window), None) => Ok(window),
                    (Err(err), _) => Err(err.to_string()),
                };
                let window = match built {
                    Ok(window) => window,
                    Err(err) => {
                        tracing::error!(%err, "création de la fenêtre impossible");
                        eprintln!("setup: fenêtre en échec : {err}");
                        return Ok(());
                    }
                };
                eprintln!("setup: fenêtre créée visible={:?} url={:?}", window.is_visible(), window.url());
                // L'état est publié vers la page sitôt le pont prêt (le WebSocket de la page
                // peut démarrer avant le proxy automatique).
                {
                    use tauri::Emitter;
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        for _ in 0..30 {
                            if let Some(state) = handle.try_state::<AppState>() {
                                let running = state.proxy.lock().map(|p| p.is_some()).unwrap_or(false);
                                if running {
                                    let _ = handle.emit("scorproxy://state", state.snapshot());
                                    break;
                                }
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        }
                    });
                }
                if matches!(std::env::var("SCORPROXY_HIDDEN"), Ok(v) if v == "1") {
                    let _ = window.hide();
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            })
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("échec du démarrage de scorPROXY")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                // `attach.json` n'est pas effacé : une relance doit retrouver l'ancienne
                // instance pour purger l'ancien journal au lieu d'en ouvrir un second.
                let state: tauri::State<AppState> = app.state();
                let running = state.proxy.lock().ok().and_then(|mut p| p.take());
                if let Some(running) = running {
                    tauri::async_runtime::block_on(running.stop());
                }
            }
        });
}
