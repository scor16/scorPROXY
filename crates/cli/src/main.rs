//! `scorproxy-cli` : les mêmes commandes que l'interface, sans interface.
//!
//! Chaque commande du registre du moteur est appelable ici, ce qui permet de tester le proxy,
//! le journal et le replay depuis un terminal, et de vérifier un changement sans capture
//! d'écran. Repris du workflow de Wordcraft (`wordcraft-cli`).
//!
//! ```text
//! scorproxy-cli commands                     # catalogue des commandes
//! scorproxy-cli run proxy.start              # démarre le proxy (bloque)
//! scorproxy-cli run flows.list               # journal en JSON
//! scorproxy-cli run flows.get '{"id":1}'     # un flux complet
//! scorproxy-cli run replay.send '{"request":{"method":"GET","url":"…","headers":[],"body":"","insecureTls":false}}'
//! scorproxy-cli serve                             # canal de contrôle sur 127.0.0.1:7981
//! scorproxy-cli ctl app.state                     # état d'une instance qui sert le canal
//! ```

use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand};
use scorproxy_core::settings::Settings;
use scorproxy_engine::{AppState, describe, execute};
use serde_json::Value;

#[derive(Parser)]
#[command(name = "scorproxy-cli", about = "Commandes scorPROXY sans interface")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Liste les commandes disponibles et leurs paramètres.
    Commands,
    /// Exécute une commande du registre et affiche son résultat JSON.
    Run {
        /// Identifiant de commande (`proxy.start`, `flows.list`, …).
        id: String,
        /// Paramètres JSON (objet).
        #[arg(default_value = "{}")]
        params: String,
        /// Garde le processus vivant après la commande (proxy en écoute, test manuel).
        #[arg(long)]
        wait: bool,
    },
    /// Sert le canal de contrôle JSON (et le proxy) pour une interface ou des tests.
    Serve {
        /// Adresse du canal de contrôle.
        #[arg(long, default_value = "127.0.0.1:7981")]
        control: std::net::SocketAddr,
        /// Jeton d'authentification (écrit s'il n'existe pas).
        #[arg(long, default_value = "control-key")]
        key: std::path::PathBuf,
    },
    /// Envoie une commande au canal de contrôle et affiche la réponse JSON.
    Ctl {
        /// Identifiant de commande (`app.state`, `flows.list`, …).
        id: String,
        /// Paramètres JSON (objet).
        #[arg(default_value = "{}")]
        params: String,
        /// Adresse du canal de contrôle.
        #[arg(long, default_value = "127.0.0.1:7981")]
        control: std::net::SocketAddr,
        /// Fichier du jeton (par défaut dans le répertoire de données de l'application).
        #[arg(long)]
        key: Option<std::path::PathBuf>,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let settings = Settings::from_env();
    let state = AppState::new(settings);

    match cli.command {
        Command::Commands => {
            println!("{}", serde_json::to_string_pretty(&describe())?);
        }
        Command::Run { id, params, wait } => {
            let value: Value = serde_json::from_str(&params)?;
            match execute(&state, &id, &value).await {
                Ok(result) => println!("{}", serde_json::to_string_pretty(&result)?),
                Err(message) => {
                    eprintln!("erreur : {message}");
                    std::process::exit(1);
                }
            }
            if wait {
                keep_alive(Arc::clone(&state)).await?;
            }
        }
        Command::Serve { control, key } => {
            let key = data_path(key);
            let token = scorproxy_control::Token::load_or_create(&key)?;
            let server = scorproxy_control::serve(control, state, token).await?;
            eprintln!(
                "canal de contrôle : http://{} (jeton : {})",
                server.addr,
                key.display()
            );
            tokio::signal::ctrl_c().await?;
            server.stop();
        }
        Command::Ctl {
            id,
            params,
            control,
            key,
        } => {
            let key = data_path(key.unwrap_or_else(|| std::path::PathBuf::from("control-key")));
            let token = std::fs::read_to_string(&key)
                .map_err(|e| format!("jeton {} : {e}", key.display()))?;
            let value: Value = serde_json::from_str(&params)?;
            let reply = scorproxy_control::call(
                control,
                token.trim(),
                serde_json::json!({ "id": 1, "method": "execute", "params": { "command": id, "params": value } }),
            )
            .await?;
            if let Some(error) = reply.get("error") {
                eprintln!("erreur : {error}");
                std::process::exit(1);
            }
            println!("{}", serde_json::to_string_pretty(&reply["result"])?);
        }
    }
    Ok(())
}

/// Chemin dans le répertoire de données de l'application (créé au besoin).
fn data_path(name: std::path::PathBuf) -> std::path::PathBuf {
    if name.is_absolute() {
        return name;
    }
    let dir = Settings::from_env()
        .ca_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

/// Reste en vie tant que le proxy écoute (Ctrl+C pour quitter).
async fn keep_alive(state: Arc<AppState>) -> Result<(), Box<dyn std::error::Error>> {
    let mut last = 0usize;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                let flows = state.journal.len();
                if flows != last {
                    eprintln!("journal : {flows} flux");
                    last = flows;
                }
            }
        }
    }
    Ok(())
}
