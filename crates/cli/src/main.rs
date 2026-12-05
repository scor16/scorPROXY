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
    }
    Ok(())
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
