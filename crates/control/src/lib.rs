//! Canal de contrôle local : les commandes du moteur sur une socket TCP de la boucle locale.
//!
//! Repris du `--control` de Wordcraft : une ligne JSON par requête, une ligne JSON par
//! réponse, authentification par jeton une fois par connexion. C'est ce qui permet de tester
//! l'application en cours d'usage depuis un terminal, sans souris ni capture d'écran.
//!
//! ```text
//! {"id":1,"method":"app.state"}
//! {"id":2,"method":"execute","params":{"command":"flows.list","params":{}}}
//! ```
//!
//! Réponses : `{"id":1,"result":…}` ou `{"id":1,"error":"…"}`. Tant que la connexion n'est pas
//! authentifiée, seul `auth` est accepté : `{"id":0,"method":"auth","params":{"token":"…"}}`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use scorproxy_engine::{AppState, describe, execute};

/// Jeton d'authentification, écrit à côté des réglages (permissions restreintes).
pub struct Token(String);

impl Token {
    /// Réutilise le jeton existant, sinon en génère un (`/dev/urandom`, 32 octets en hexadécimal).
    pub fn load_or_create(path: &std::path::Path) -> Result<Self, String> {
        if let Ok(existing) = std::fs::read_to_string(path) {
            let trimmed = existing.trim().to_string();
            if trimmed.len() >= 32 {
                return Ok(Self(trimmed));
            }
        }
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
            .map_err(|e| format!("jeton aléatoire : {e}"))?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(path, &token).map_err(|e| format!("écriture du jeton : {e}"))?;
        // Lisible par le seul propriétaire.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Self(token))
    }

    /// Vérifie un jeton présenté, en temps constant.
    pub fn matches(&self, candidate: &str) -> bool {
        let a = self.0.as_bytes();
        let b = candidate.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (x, y) in a.iter().zip(b) {
            diff |= x ^ y;
        }
        diff == 0
    }
}

/// Canal en écoute ; l'arrêter ferme la socket.
pub struct ControlServer {
    pub addr: SocketAddr,
    shutdown: tokio::sync::oneshot::Sender<()>,
}

impl ControlServer {
    pub fn stop(self) {
        let _ = self.shutdown.send(());
    }
}

/// Démarre le canal sur `listen` (port 0 : libre choisi par le système).
pub async fn serve(
    listen: SocketAddr,
    state: Arc<AppState>,
    token: Token,
) -> Result<ControlServer, String> {
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|e| format!("canal de contrôle : {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let (shutdown, mut stop) = tokio::sync::oneshot::channel::<()>();
    let token = Arc::new(token);
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                _ = &mut stop => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((socket, peer)) = accepted else {
                continue;
            };
            if !peer.ip().is_loopback() {
                // La console locale uniquement : un pair hors boucle locale est refusé.
                continue;
            }
            let state = state.clone();
            let token = token.clone();
            tokio::spawn(async move {
                let _ = handle(socket, state, token).await;
            });
        }
    });
    Ok(ControlServer { addr, shutdown })
}

/// Une connexion : authentification, puis requêtes jusqu'à fermeture.
async fn handle(socket: TcpStream, state: Arc<AppState>, token: Arc<Token>) -> std::io::Result<()> {
    let (read, mut write) = socket.into_split();
    let mut lines = BufReader::new(read).lines();
    let mut authenticated = false;
    while let Some(line) = lines.next_line().await? {
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(e) => {
                write
                    .write_all(
                        format!(
                            "{}\n",
                            json!({ "id": null, "error": format!("JSON invalide : {e}") })
                        )
                        .as_bytes(),
                    )
                    .await?;
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let params = request.get("params").cloned().unwrap_or(Value::Null);

        let response = if method == "auth" {
            let candidate = params
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if token.matches(candidate) {
                authenticated = true;
                json!({ "id": id, "result": { "authenticated": true } })
            } else {
                json!({ "id": id, "error": "jeton refusé" })
            }
        } else if !authenticated {
            json!({ "id": id, "error": "authentification requise" })
        } else {
            match method {
                "commands" => json!({ "id": id, "result": describe() }),
                "state" => match execute(&state, "app.state", &Value::Null).await {
                    Ok(result) => json!({ "id": id, "result": result }),
                    Err(error) => json!({ "id": id, "error": error }),
                },
                "execute" => {
                    let command = params
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let inner = params.get("params").cloned().unwrap_or(Value::Null);
                    match execute(&state, command, &inner).await {
                        Ok(result) => json!({ "id": id, "result": result }),
                        Err(error) => json!({ "id": id, "error": error }),
                    }
                }
                other => json!({ "id": id, "error": format!("méthode inconnue : {other}") }),
            }
        };
        let mut text = response.to_string();
        text.push('\n');
        write.write_all(text.as_bytes()).await?;
    }
    Ok(())
}

/// Client de test : une requête, une réponse, fermeture.
pub async fn call(addr: SocketAddr, token: &str, request: Value) -> Result<Value, String> {
    let socket = TcpStream::connect(addr).await.map_err(|e| e.to_string())?;
    let (read, mut write) = socket.into_split();
    let mut lines = BufReader::new(read).lines();
    let auth = json!({ "id": 0, "method": "auth", "params": { "token": token } });
    write
        .write_all(format!("{auth}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let first = lines
        .next_line()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("connexion fermée avant l'authentification")?;
    let reply: Value = serde_json::from_str(&first).map_err(|e| e.to_string())?;
    if reply.get("error").is_some() {
        return Err(reply["error"].as_str().unwrap_or("refus").to_string());
    }
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let line = tokio::time::timeout(Duration::from_secs(30), lines.next_line())
        .await
        .map_err(|_| "délai dépassé".to_string())?
        .map_err(|e| e.to_string())?
        .ok_or("connexion fermée")?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use scorproxy_core::settings::Settings;

    #[tokio::test]
    async fn canal_authentifie_puis_execute() {
        let dir = std::env::temp_dir().join(format!("scorproxy-control-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let token = Token::load_or_create(&dir.join("control-key")).expect("jeton");
        let state = AppState::new(Settings::default());
        let server = serve("127.0.0.1:0".parse().unwrap(), state, token)
            .await
            .expect("canal");
        let token_text = std::fs::read_to_string(dir.join("control-key")).unwrap();

        let refused = call(
            server.addr,
            "mauvais",
            json!({ "id": 1, "method": "state" }),
        )
        .await;
        assert!(refused.is_err(), "jeton erroné refusé");

        let reply = call(
            server.addr,
            token_text.trim(),
            json!({ "id": 2, "method": "execute", "params": { "command": "app.state", "params": null } }),
        )
        .await
        .expect("réponse");
        assert_eq!(reply["id"], 2);
        assert_eq!(reply["result"]["panel"], "traffic");
        server.stop();
    }
}
