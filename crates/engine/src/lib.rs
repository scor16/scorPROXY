//! Moteur de scorPROXY : état de l'application et registre de commandes.
//!
//! Règle reprise du workflow de Wordcraft : l'interface ne change l'état que par une commande
//! enregistrée ici. La CLI, le canal de contrôle et les tests appellent les mêmes commandes,
//! donc tout ce que fait un bouton est scriptable et vérifiable sans capture d'écran.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use scorproxy_core::capture::Journal;
use scorproxy_core::proxy::{self, RunningProxy};
use scorproxy_core::settings::Settings;
use serde_json::{Value, json};

pub mod catalog;
mod demo;

pub use catalog::{CommandSpec, REGISTRY, spec};

/// État partagé entre les commandes : journal, proxy en cours, réglages, écho.
pub struct AppState {
    pub journal: Journal,
    pub settings: Settings,
    /// Adresse d'écoute choisie à l'exécution (`proxy.listen`) : partie du réglage, elle
    /// est écrite par la commande et lue au démarrage du proxy.
    pub listen: Mutex<String>,
    pub proxy: Mutex<Option<RunningProxy>>,
    pub echo: Mutex<Option<SocketAddr>>,
    pub panel: Mutex<String>,
    /// Dernier onglet de rejeu demandé par `replay.draft` : l'interface l'ouvre au réveil.
    pub active_replay: Mutex<Option<u64>>,
    /// Démarrage à neuf : l'interface ne restaure pas les onglets de replay d'une session
    /// passée (démonstration, essais).
    pub fresh_tabs: AtomicBool,
    /// Flux sélectionné (`ui.select`) : la sélection appartient au moteur, le clic dans la
    /// fenêtre et le canal écrivent le même champ.
    pub selection: Mutex<Option<u64>>,
    /// Dernière vue texte publiée par l'interface (`ui.inspect`).
    pub view: Mutex<Value>,
    /// Dernières publications de vue (diagnostic).
    pub view_log: Mutex<Vec<Value>>,
    /// Rappel de réveil de l'interface : une commande venue de l'extérieur (canal, CLI)
    /// change l'état que la fenêtre affiche, et rien ne garantit un événement de saisie
    /// pour la redessiner.
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl AppState {
    pub fn new(settings: Settings) -> Arc<Self> {
        let journal = Journal::new(settings.max_flows, 4_096);
        let listen = settings.listen.clone();
        Arc::new(Self {
            journal,
            settings,
            listen: Mutex::new(listen),
            proxy: Mutex::new(None),
            echo: Mutex::new(None),
            panel: Mutex::new("traffic".into()),
            active_replay: Mutex::new(None),
            fresh_tabs: AtomicBool::new(false),
            selection: Mutex::new(None),
            view: Mutex::new(Value::Null),
            view_log: Mutex::new(Vec::new()),
            wake: Mutex::new(None),
        })
    }

    /// Marque la session comme neuve avant la construction de l'interface.
    pub fn start_fresh(self: &Arc<Self>) {
        self.fresh_tabs
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Abonne l'interface au réveil de rendu (une interface à la fois).
    pub fn on_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(Arc::new(wake));
        }
    }

    /// Change le panneau actif et réveille l'interface : une commande venue du canal doit
    /// s'afficher sans attendre un mouvement de souris.
    pub fn wake_panel(&self, panel: &str) {
        if let Ok(mut slot) = self.panel.lock() {
            *slot = panel.to_string();
        }
        self.wake();
    }

    /// Réveille l'interface abonnée, s'il y en a une.
    fn wake(&self) {
        let wake = self.wake.lock().ok().and_then(|slot| slot.clone());
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Adresse d'écoute courante, validée : `127.0.0.1:8080` par défaut.
    pub fn listen_now(&self) -> String {
        self.listen
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_else(|_| self.settings.listen.clone())
    }

    /// Proxy à l'écoute ou non, avec l'adresse configurée.
    pub fn proxy_running(&self) -> bool {
        self.proxy
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }
}

/// Résultat d'une commande : un objet JSON, ou un message d'erreur lisible.
pub type CommandResult = Result<Value, String>;

/// Exécute une commande du registre par son identifiant et ses paramètres JSON.
pub async fn execute(state: &Arc<AppState>, id: &str, params: &Value) -> CommandResult {
    match id {
        "proxy.start" => start_proxy(state).await,
        "proxy.stop" => stop_proxy(state),
        "flows.list" => Ok(serde_json::to_value(state.journal.summaries()).unwrap_or(Value::Null)),
        "flows.get" => {
            let flow = param_id(params)?;
            match state.journal.get(flow) {
                Some(record) => Ok(serde_json::to_value(record.to_flow()).unwrap_or(Value::Null)),
                None => Err(format!("flux {flow} inconnu")),
            }
        }
        "flows.clear" => {
            state.journal.clear();
            Ok(json!({ "cleared": true }))
        }
        "flows.delete" => {
            let flow = param_id(params)?;
            Ok(json!({ "deleted": state.journal.remove(flow) }))
        }
        "replay.send" => {
            let request: scorproxy_core::model::ReplayRequest = serde_json::from_value(
                params
                    .get("request")
                    .cloned()
                    .ok_or("paramètre `request` attendu")?,
            )
            .map_err(|e| format!("requête de replay invalide : {e}"))?;
            // Le rejeu est journalisé via la commande et la notification d'état du journal :
            // le moteur envoie lui-même un signal aux abonnés (interface, canal).
            let response =
                scorproxy_core::replay::replay_and_record(request, &state.journal, "app")
                    .await
                    .map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(response).unwrap_or(Value::Null))
        }
        "replay.draft" => {
            let flow = param_id(params)?;
            // Demander le brouillon d'un flux, c'est être en train de le rejouer : l'onglet
            // s'active et le panneau Replay s'ouvre, que la demande vienne du clic ou du
            // canal.
            if let Ok(mut slot) = state.active_replay.lock() {
                *slot = Some(flow);
            }
            state.wake_panel("replay");
            match state.journal.get(flow) {
                Some(record) => Ok(serde_json::to_value(
                    scorproxy_core::model::replay_from_record(&record),
                )
                .unwrap_or(Value::Null)),
                None => Err(format!("flux {flow} inconnu")),
            }
        }
        "demo.seed" => {
            // Rejouer l'injection sur un journal déjà rempli recréerait les mêmes flux à des
            // identifiants neufs : un scénario qui vise le flux 1 pourrait tomber sur un
            // autre. C'est donc une seule fois par session.
            if state.journal.summaries().is_empty() {
                demo::seed(&state.journal);
            }
            Ok(json!({ "flows": state.journal.len() }))
        }
        "ui.publish" => {
            let view = params
                .get("view")
                .cloned()
                .ok_or("paramètre `view` attendu")?;
            if let Ok(mut slot) = state.view.lock() {
                *slot = view;
            }
            Ok(json!({ "published": true }))
        }
        "ui.inspect" => Ok(state
            .view
            .lock()
            .map(|view| view.clone())
            .unwrap_or(Value::Null)),
        "ui.panel" => {
            let panel = params
                .get("panel")
                .and_then(Value::as_str)
                .ok_or("paramètre `panel` attendu")?
                .to_string();
            if let Ok(mut slot) = state.panel.lock() {
                *slot = panel.clone();
            }
            state.wake_panel(&panel);
            Ok(json!({ "panel": panel }))
        }
        "ui.select" => {
            // `id` absent ou nul vide l'inspecteur. Un identifiant inconnu est refusé pour
            // que le canal ne puisse pas afficher une sélection fantôme.
            let id = match params.get("id") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let id = value
                        .as_u64()
                        .ok_or("paramètre `id` attendu (entier ou null)")?;
                    if state.journal.get(id).is_none() {
                        return Err(format!("flux {id} inconnu"));
                    }
                    Some(id)
                }
            };
            if let Ok(mut slot) = state.selection.lock() {
                *slot = id;
            }
            state.wake();
            Ok(json!({ "id": id }))
        }
        "proxy.listen" => {
            // Nouvelle adresse d'écoute. Acceptée proxy arrêté seulement : changer de port
            // en cours d'écoute demanderait de relancer le proxy sous la main de la
            // commande, et cacher ce redémarrage donnerait un état faux si le nouveau port
            // est pris.
            let listen = params
                .get("listen")
                .and_then(Value::as_str)
                .ok_or("paramètre `listen` attendu (`127.0.0.1:8080`)")?
                .trim()
                .to_string();
            let addr: SocketAddr = listen
                .parse()
                .map_err(|_| format!("adresse invalide : {listen}"))?;
            if state.proxy_running() {
                return Err("arrêtez le proxy avant de changer son port".into());
            }
            if let Ok(mut slot) = state.listen.lock() {
                *slot = addr.to_string();
            }
            state.wake();
            Ok(json!({ "listen": addr.to_string() }))
        }
        "app.state" => Ok(json!({
            "proxy": { "running": state.proxy_running(), "listen": state.listen_now() },
            "panel": state.panel.lock().map(|p| p.clone()).unwrap_or_default(),
            "flows": state.journal.len(),
            "echo": state.echo.lock().ok().and_then(|e| *e).map(|a| a.to_string()),
            "ca_dir": state.settings.ca_dir.display().to_string(),
        })),
        other => Err(format!("commande inconnue : {other}")),
    }
}

/// Commandes déclarées avec leurs paramètres (documentation et canal de contrôle).
pub fn describe() -> Value {
    let commands: Vec<Value> = REGISTRY
        .iter()
        .map(|spec| json!({ "id": spec.id, "summary": spec.summary, "params": spec.params }))
        .collect();
    Value::Array(commands)
}

/// Lit `{ "id": <entier> }` d'un paramètre.
fn param_id(params: &Value) -> Result<u64, String> {
    params
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| "paramètre `id` attendu (entier)".to_string())
}

async fn start_proxy(state: &Arc<AppState>) -> CommandResult {
    let configured = state.listen_now();
    if state.proxy_running() {
        return Ok(json!({ "running": true, "listen": configured }));
    }
    let listen: SocketAddr = configured
        .parse()
        .map_err(|_| format!("adresse invalide : {configured}"))?;
    let (authority, files) =
        scorproxy_core::certs::load(&state.settings.ca_config()).map_err(|e| e.to_string())?;
    let running = proxy::run(
        listen,
        authority,
        state.journal.clone(),
        proxy::ProxyConfig {
            listen,
            client_label: Arc::new(|addr: SocketAddr| addr.ip().to_string()),
            extra_trust_pem: Some(files.issuer_pem),
            bypass: state.settings.bypass.clone(),
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    if let Ok(mut slot) = state.proxy.lock() {
        *slot = Some(running);
    }
    Ok(json!({ "running": true, "listen": listen.to_string() }))
}

fn stop_proxy(state: &Arc<AppState>) -> CommandResult {
    let running = state
        .proxy
        .lock()
        .map_err(|_| "état verrouillé".to_string())?
        .take();
    if let Some(running) = running {
        // Arrêt asynchrone confié au runtime appelant ; la place est déjà libérée.
        tokio::spawn(async move { running.stop().await });
    }
    Ok(json!({ "running": false }))
}

/// Identifiant de commande : `domaine.action`.
pub type CommandId = &'static str;

/// Paramètres documentés d'une commande, pour l'aide et le canal de contrôle.
pub type Params = &'static [(&'static str, &'static str)];

/// Map ordonnée des paramètres, pour les commandes qui en prennent.
pub type NamedParams = BTreeMap<String, String>;
