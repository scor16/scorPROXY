use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("adresse d'écoute invalide : {0}")]
    Addr(String),
    #[error("échec de lecture des fichiers PKI `{path}` : {source}")]
    PkiRead {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("clé privée illisible dans `{0}` (attendu : PKCS#8 PEM)")]
    PrivateKey(String),
    #[error("certificat PEM introuvable dans `{0}`")]
    Certificate(String),
    #[error("échec du générateur de certificats : {0}")]
    CertificateGeneration(#[from] rcgen::Error),
    #[error("échec de configuration TLS : {0}")]
    Tls(String),
    #[error("échec de configuration du client HTTP : {0}")]
    HttpClient(String),
    #[error("échec de configuration du proxy : {0}")]
    Proxy(String),
    #[error("échec de lecture des règles upstream")]
    Rules(#[from] serde_json::Error),
    #[error("échec d'I/O : {0}")]
    Io(#[from] io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
