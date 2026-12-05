//! Réglages du proxy, lus depuis l'environnement avec des valeurs par défaut sûres.

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// `127.0.0.1:8080` par défaut.
    pub listen: String,
    /// Répertoire des PEM.
    pub ca_dir: PathBuf,
    /// `None` : pas de génération automatique.
    pub ca_organization: Option<String>,
    /// Renseigné si la CA installée n'est pas la racine (chaîne root → CA).
    pub install_root_only: bool,
    /// Nombre de flux conservés en mémoire.
    pub max_flows: usize,
    /// Hôtes dont le HTTPS n'est pas intercepté (relais transparent).
    pub bypass: Vec<String>,
}

/// Hôtes de télémétrie / images auxiliaires de Firefox : bruit sans intérêt pour la chasse.
pub const DEFAULT_BYPASS: &[&str] = &[
    "merino.services.mozilla.com",
    "mozgcp.net",
    "telemetry.mozilla.org",
    "incoming.telemetry.mozilla.org",
];

impl Default for Settings {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:8080".into(),
            ca_dir: default_ca_dir(),
            ca_organization: None,
            install_root_only: false,
            max_flows: 10_000,
            bypass: DEFAULT_BYPASS
                .iter()
                .map(|host| host.to_string())
                .collect(),
        }
    }
}

impl Settings {
    /// `SCORPROXY_LISTEN`, `SCORPROXY_CA_DIR`, `SCORPROXY_CA_ORG`, `SCORPROXY_MAX_FLOWS`.
    pub fn from_env() -> Self {
        let mut settings = Self::default();
        if let Ok(listen) = std::env::var("SCORPROXY_LISTEN") {
            settings.listen = listen;
        }
        if let Ok(dir) = std::env::var("SCORPROXY_CA_DIR") {
            settings.ca_dir = PathBuf::from(dir);
        }
        if let Ok(org) = std::env::var("SCORPROXY_CA_ORG") {
            settings.ca_organization = Some(org);
        }
        if let Ok(bypass) = std::env::var("SCORPROXY_BYPASS") {
            settings.bypass = bypass
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(str::to_string)
                .collect();
        }
        if let Ok(max) = std::env::var("SCORPROXY_MAX_FLOWS") {
            if let Ok(max) = max.parse() {
                settings.max_flows = max;
            }
        }
        settings
    }

    pub fn listen_addr(&self) -> Result<SocketAddr> {
        self.listen
            .parse()
            .map_err(|_| Error::Addr(self.listen.clone()))
    }

    pub fn ca_config(&self) -> crate::certs::CaConfig {
        crate::certs::CaConfig {
            dir: self.ca_dir.clone(),
            install_root_only: self.install_root_only,
            organization: self.ca_organization.clone(),
            cache_size: 1_000,
        }
    }
}

pub fn default_ca_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    #[cfg(target_os = "macos")]
    {
        home.join("Library/Application Support/scorPROXY/ca")
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("scorPROXY/ca")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming"))
            .join("scorPROXY/ca")
    }
}
