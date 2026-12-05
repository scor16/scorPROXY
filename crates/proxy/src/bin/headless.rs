//! Mode « sans interface » : proxy + API locale sur des ports fixes, pour tester
//! l'interface dans un navigateur (`npm run dev`) ou en CI.
//!
//! Usage : `cargo run --bin headless -- [proxy_addr] [api_addr]`
//!   défauts : 127.0.0.1:8080 et 127.0.0.1:1421.

use std::net::SocketAddr;
use std::sync::Arc;

use scorproxy_core::{
    api::{self, AppState},
    capture::Journal,
    certs::{self, CaConfig},
    echo, proxy,
    settings::Settings,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info,scorproxy=debug".into()),
        )
        .init();
    scorproxy_core::init_crypto();

    let mut args = std::env::args().skip(1);
    let proxy_addr: SocketAddr = args
        .next()
        .unwrap_or_else(|| "127.0.0.1:8080".into())
        .parse()?;
    let api_addr: SocketAddr = args
        .next()
        .unwrap_or_else(|| "127.0.0.1:1421".into())
        .parse()?;
    let settings = Settings::from_env();

    std::fs::create_dir_all(&settings.ca_dir)?;
    let (authority, files) = certs::load(&CaConfig {
        dir: settings.ca_dir.clone(),
        install_root_only: false,
        organization: settings
            .ca_organization
            .clone()
            .or(Some("scorPROXY".into())),
        cache_size: 1_000,
    })?;
    println!("CA scorPROXY : {}", files.root_pem.display());
    println!("{}", certs::describe(&files, &settings.ca_config()));

    let journal = Journal::new(settings.max_flows, 4_096);
    // Dev avec rechargement à chaud de l'interface : les événements survivent au rechargement
    // de la page (elle repart de `/api/events?after=0` sur un serveur qui n'a pas bougé).
    if let Ok(path) = std::env::var("SCORPROXY_EVENTS_FILE") {
        journal.keep_history_on_disk(std::path::PathBuf::from(path));
    }
    let running = proxy::run(
        proxy_addr,
        authority,
        journal.clone(),
        proxy::ProxyConfig {
            listen: proxy_addr,
            client_label: Arc::new(|addr: SocketAddr| addr.ip().to_string()),
            extra_trust_pem: Some(files.issuer_pem),
            bypass: settings.bypass.clone(),
        },
    )
    .await?;
    let local = api::serve(AppState::new(journal, None), api_addr).await?;
    // Cible de test locale, comme dans l'application : l'écho répond en HTTP clair.
    let echo_listen: SocketAddr = std::env::var("SCORPROXY_ECHO")
        .unwrap_or_else(|_| echo::DEFAULT_ECHO.into())
        .parse()
        .unwrap_or_else(|_| echo::DEFAULT_ECHO.parse().expect("adresse d'écho"));
    let echo_running = echo::serve(echo_listen).await.ok();
    println!("proxy   : http://{proxy_addr}");
    println!("API     : http://{}", local.addr);
    println!("écho    : http://{echo_listen}");

    tokio::signal::ctrl_c().await?;
    running.stop().await;
    local.stop();
    if let Some(echo) = echo_running {
        echo.stop();
    }
    Ok(())
}
