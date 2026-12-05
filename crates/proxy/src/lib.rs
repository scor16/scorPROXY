//! Cœur de scorPROXY : proxy d'interception (MITM) et moteur de replay.
//!
//! Point d'entrée côté application : [`settings::Settings`] → [`certs::load`] →
//! [`proxy::run`] + [`api::serve`].

pub mod api;
pub mod capture;
pub mod certs;
pub mod codec;
pub mod echo;
pub mod error;
pub mod model;
pub mod proxy;
pub mod replay;
pub mod settings;

pub use error::{Error, Result};

/// hudsucker est ré-exporté pour les types d'autorité de certificat utilisés par les apps.
pub use hudsucker;

/// Installe le provider cryptographique par défaut (une seule fois par process).
///
/// hudsucker, rustls et hyper-rustls doivent partager le même provider : on force `ring`.
pub fn init_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}
