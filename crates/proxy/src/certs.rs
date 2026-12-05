//! PKI du MITM.
//!
//! hudsucker ne sert au client que la **feuille** (pas d'intermédiaire embarqué). Pour que
//! le certificat soit vérifiable par un trust store standard, la CA qui signe les feuilles
//! est donc celle qu'on installe dans le système.
//!
//! Fichiers du répertoire PKI :
//!   - `*-ca.pem` + `*-ca.key` : CA émettrice, à installer (`.pem` → Keychain « toujours
//!     approuver ») et clé PKCS#8 ;
//!   - `*-root.pem` : racine alternative si la CA fournie est un intermédiaire signé par elle
//!     (`ca_organization` vide). Dans ce cas seule la CA est utilisable : elle est installée
//!     à la place de la racine.
//!
//! Sans fichiers et avec `ca_organization`, une CA auto-signée ECDSA P-256 est générée.

use std::path::{Path, PathBuf};

pub use hudsucker::certificate_authority::RcgenAuthority;
use rcgen::{
    string::Ia5String, BasicConstraints, CertificateParams, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use rustls::crypto::CryptoProvider;
use time::{Duration, OffsetDateTime};

use crate::error::{Error, Result};

pub struct CaConfig {
    pub dir: PathBuf,
    /// Conservé pour compatibilité d'API : la CA qui signe doit toujours être installée.
    pub install_root_only: bool,
    /// O des certificats générés automatiquement (CA vide).
    pub organization: Option<String>,
    /// Nombre de feuilles mises en cache (clé = host:port).
    pub cache_size: u64,
}

#[derive(Clone)]
pub struct CaFiles {
    /// Certificat à installer dans le trust store (la CA émettrice).
    pub root_pem: PathBuf,
    /// Même fichier que `root_pem` quand on signe avec la CA.
    pub issuer_pem: PathBuf,
    /// Renseigné si un intermédiaire distinct a été fourni (non utilisé pour signer).
    pub intermediate_pem: Option<PathBuf>,
}

pub fn load(config: &CaConfig) -> Result<(RcgenAuthority, CaFiles)> {
    let files = prepare_pki(config)?;
    let key_pem = read_key_pem(&files.key_path)?;
    let key_pair = KeyPair::from_pem(&key_pem)
        .map_err(|e| Error::Tls(format!("clé de CA illisible ({:?}) : {e}", files.key_path)))?;

    let issuer_pem =
        std::fs::read_to_string(&files.issuer_pem).map_err(|source| Error::PkiRead {
            path: files.issuer_pem.display().to_string(),
            source,
        })?;
    let issuer = Issuer::from_ca_cert_pem(&issuer_pem, key_pair)
        .map_err(|e| Error::Tls(format!("certificat de CA illisible : {e}")))?;

    let provider = CryptoProvider::get_default()
        .map(|p| (**p).clone())
        .unwrap_or_else(ring_provider);
    let authority = RcgenAuthority::new(issuer, config.cache_size, provider);

    Ok((
        authority,
        CaFiles {
            root_pem: files.root_pem,
            issuer_pem: files.issuer_pem,
            intermediate_pem: files.intermediate_pem,
        },
    ))
}

fn ring_provider() -> CryptoProvider {
    crate::proxy::ring_provider()
}

struct Prepared {
    issuer_pem: PathBuf,
    key_path: PathBuf,
    intermediate_pem: Option<PathBuf>,
    root_pem: PathBuf,
}

fn prepare_pki(config: &CaConfig) -> Result<Prepared> {
    let dir = &config.dir;
    // Le répertoire est créé au premier démarrage (le plugin du proxy le fait rarement).
    std::fs::create_dir_all(dir)?;

    let pems = list_files(dir, "pem")?;
    // Répertoire vide et aucune organisation : on génère une CA scorPROXY par défaut, pour
    // qu'un premier lancement produise toujours un certificat installable.
    if pems.is_empty() && config.organization.is_none() {
        return generate(dir, "scorPROXY");
    }
    let keys = list_keys(&pems)?;

    let ca = pems
        .iter()
        .find(|p| stem_contains(p, "ca") && !stem_contains(p, "root"))
        .filter(|ca| key_for(&keys, ca).is_some())
        .cloned();
    let root = pick(&pems, "root");

    match (ca, root) {
        (Some(ca), root) => Ok(Prepared {
            key_path: key_for(&keys, &ca).expect("filtré ci-dessus"),
            intermediate_pem: root.clone(),
            root_pem: ca.clone(),
            issuer_pem: ca,
        }),
        (None, Some(root)) => match key_for(&keys, &root) {
            Some(key) => Ok(Prepared {
                issuer_pem: root.clone(),
                key_path: key,
                intermediate_pem: None,
                root_pem: root,
            }),
            None => pki_missing(config, "certificat trouvé sans clé privée"),
        },
        (None, None) => pki_missing(config, "aucun certificat trouvé dans le répertoire PKI"),
    }
}

fn pki_missing(config: &CaConfig, reason: &str) -> Result<Prepared> {
    match &config.organization {
        Some(org) => generate(&config.dir, org),
        None => Err(Error::PrivateKey(format!(
            "{reason} : placez `<nom>-ca.pem` + `<nom>-ca.key` (clé PKCS#8), ou renseignez \
             `ca_organization` pour générer une CA au premier démarrage"
        ))),
    }
}

/// Génère une CA auto-signée `<slug>-ca.pem` / `<slug>-ca.key` (ECDSA P-256).
fn generate(dir: &Path, organization: &str) -> Result<Prepared> {
    let slug = slugify(organization);
    let ca_pem = dir.join(format!("{slug}-ca.pem"));
    let ca_key = dir.join(format!("{slug}-ca.key"));

    let alg = &rcgen::PKCS_ECDSA_P256_SHA256;
    let now = OffsetDateTime::now_utc();

    let key = KeyPair::generate_for(alg)?;
    let mut params = ca_params(organization, "scorPROXY CA");
    params.not_before = now - Duration::days(1);
    params.not_after = now + Duration::days(3650);
    let cert = params.self_signed(&key)?;

    write_private(&ca_key, &key.serialize_pem())?;
    std::fs::write(&ca_pem, cert.pem())?;

    Ok(Prepared {
        issuer_pem: ca_pem.clone(),
        key_path: ca_key,
        intermediate_pem: None,
        root_pem: ca_pem,
    })
}

fn ca_params(organization: &str, common_name: &str) -> CertificateParams {
    let mut params = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::OrganizationName, organization);
    dn.push(DnType::CommonName, common_name);
    params.distinguished_name = dn;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params
}

fn write_private(path: &Path, pem: &str) -> Result<()> {
    std::fs::write(path, pem)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn read_key_pem(path: &Path) -> Result<String> {
    let pem = std::fs::read_to_string(path).map_err(|source| Error::PkiRead {
        path: path.display().to_string(),
        source,
    })?;
    if pem.contains("BEGIN PRIVATE KEY") {
        return Ok(pem);
    }
    Err(Error::PrivateKey(format!(
        "`{}` n'est pas une clé PKCS#8 (`BEGIN PRIVATE KEY`) : convertissez-la avec \
         `openssl pkcs8 -topk8 -nocrypt -in <clé> -out <clé.pkcs8>`",
        path.display()
    )))
}

fn list_files(dir: &Path, ext: &str) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let matches = path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext));
        if matches {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Clés privées : `*.key`, plus les conventions `ca.key.pem` / `ca_key.pem`.
fn list_keys(pems: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut keys: Vec<PathBuf> = pems.iter().filter_map(|p| stem_key_candidate(p)).collect();
    keys.sort();
    keys.dedup();
    if keys.is_empty() {
        if let Some(dir) = pems.first().and_then(|p| p.parent()) {
            keys = list_files(dir, "key")?;
        }
    }
    Ok(keys)
}

fn pick(files: &[PathBuf], needle: &str) -> Option<PathBuf> {
    files.iter().find(|p| stem_contains(p, needle)).cloned()
}

fn stem_key_candidate(pem: &Path) -> Option<PathBuf> {
    let candidate = pem.with_extension("key");
    candidate.is_file().then_some(candidate)
}

fn key_for(keys: &[PathBuf], cert: &Path) -> Option<PathBuf> {
    if let Some(stem) = cert.file_stem().and_then(|s| s.to_str()) {
        if let Some(key) = keys.iter().find(|k| {
            k.file_stem().and_then(|s| s.to_str()).is_some_and(|ks| {
                ks == stem || ks.starts_with(&format!("{stem}.")) || ks == format!("{stem}_key")
            })
        }) {
            return Some(key.clone());
        }
    }
    (keys.len() == 1).then(|| keys[0].clone())
}

fn stem_contains(path: &Path, needle: &str) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.to_ascii_lowercase().contains(needle))
}

fn slugify(input: &str) -> String {
    let slug: String = input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "scorproxy".into()
    } else {
        slug
    }
}

/// Paramètres d'un certificat feuille pour `host` (DnsName, ou IpAddress si c'est une IP).
pub fn leaf_params(host: &str) -> Result<CertificateParams> {
    let mut params = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, host);
    params.distinguished_name = dn;
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => params.subject_alt_names.push(SanType::IpAddress(ip)),
        Err(_) => params
            .subject_alt_names
            .push(SanType::DnsName(Ia5String::try_from(host)?)),
    }
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;
    Ok(params)
}

/// Message lisible par l'utilisateur sur l'état de la CA.
pub fn describe(files: &CaFiles, _config: &CaConfig) -> String {
    format!(
        "Certificat à installer dans le trust store du système : {}",
        files.root_pem.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("scorproxy-certs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn generates_single_ca_and_reloads_it() {
        let dir = temp_dir("generate");
        let config = CaConfig {
            dir: dir.clone(),
            install_root_only: false,
            organization: Some("Acme Test".into()),
            cache_size: 8,
        };
        let (_, files) = load(&config).unwrap();
        assert_eq!(files.root_pem, files.issuer_pem);
        assert!(files.intermediate_pem.is_none());
        assert!(files.root_pem.is_file());
        assert!(dir.join("acme-test-ca.key").is_file());
        let (_, again) = load(&config).unwrap();
        assert_eq!(files.root_pem, again.root_pem);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
