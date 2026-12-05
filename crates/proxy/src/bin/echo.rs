//! Serveur d'écho seul, sans proxy : cible HTTP de test pour les clients HTTP.
//!
//! Usage : `cargo run --bin echo -- [adresse]`  (défaut : 127.0.0.1:8888)

use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr: SocketAddr = std::env::args()
        .nth(1)
        .unwrap_or_else(|| scorproxy_core::echo::DEFAULT_ECHO.into())
        .parse()?;
    let running = scorproxy_core::echo::serve(addr).await?;
    println!("écho : http://{}", running.addr);
    tokio::signal::ctrl_c().await?;
    running.stop();
    Ok(())
}
