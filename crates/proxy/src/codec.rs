//! Ré-encodage symétrique des réponses.
//!
//! Le proxy présente au client un corps **décodé** (comme Chrome le stocke) pour que
//! l'inspection et le replay portent sur du contenu lisible. Si le client a annoncé
//! accepter le même codage, `encode_response` ré-applique exactement le `Content-Encoding`
//! d'origine : le client reçoit alors les octets qu'il attend, et le flux reste inspectable.
//!
//! Les codages non supportés (`compress`, `zstd` ancien, enchaînements multiples…) sont
//! contournés : le corps est relayé brut et l'utilisateur est prévenu par un avertissement.

use std::io::{Read, Write};

use crate::model::{header, HeaderList};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Identity,
    Gzip,
    Deflate,
    Brotli,
    Zstd,
}

fn single(value: &str) -> Option<Encoding> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "identity" => Some(Encoding::Identity),
        "gzip" | "x-gzip" => Some(Encoding::Gzip),
        "deflate" => Some(Encoding::Deflate),
        "br" => Some(Encoding::Brotli),
        "zstd" => Some(Encoding::Zstd),
        _ => None,
    }
}

/// Codage déclaré par une réponse ; `None` s'il n'est pas supporté ou enchaîné.
pub fn response_encoding(headers: &HeaderList) -> Option<Encoding> {
    let value = header(headers, "content-encoding").unwrap_or("");
    if value.contains(',') {
        return None;
    }
    if value.trim().is_empty() {
        // `identity` est une valeur valide mais obsolète ; on la retire du message transmis.
        return Some(Encoding::Identity);
    }
    single(value)
}

/// `true` si l'en-tête `Accept-Encoding` du client contient `token`.
pub fn accepts(accept_encoding: &str, token: &str) -> bool {
    accept_encoding
        .split(',')
        .map(|part| part.trim())
        .any(|part| {
            let name = part.split(';').next().unwrap_or("").trim();
            name.eq_ignore_ascii_case(token)
                || (token == "gzip" && name.eq_ignore_ascii_case("x-gzip"))
        })
}

pub fn decode(encoding: Encoding, body: Vec<u8>) -> Result<Vec<u8>, String> {
    match encoding {
        Encoding::Identity => Ok(body),
        Encoding::Gzip => {
            let mut out = Vec::with_capacity(body.len() * 3);
            flate2::read::GzDecoder::new(body.as_slice())
                .read_to_end(&mut out)
                .map_err(|e| format!("gzip : {e}"))?;
            Ok(out)
        }
        Encoding::Deflate => {
            let mut out = Vec::with_capacity(body.len() * 3);
            flate2::read::ZlibDecoder::new(body.as_slice())
                .read_to_end(&mut out)
                .map_err(|e| format!("deflate : {e}"))?;
            Ok(out)
        }
        Encoding::Brotli => {
            let mut out = Vec::with_capacity(body.len() * 3);
            brotli::BrotliDecompress(&mut body.as_slice(), &mut out)
                .map_err(|e| format!("brotli : {e}"))?;
            Ok(out)
        }
        Encoding::Zstd => {
            zstd::stream::decode_all(body.as_slice()).map_err(|e| format!("zstd : {e}"))
        }
    }
}

pub fn encode(encoding: Encoding, body: Vec<u8>) -> Result<Vec<u8>, String> {
    if encoding == Encoding::Identity || body.is_empty() {
        return Ok(body);
    }
    let mut out = Vec::with_capacity(body.len() / 3 + 32);
    match encoding {
        Encoding::Gzip => {
            use flate2::Compression;
            let mut writer = flate2::write::GzEncoder::new(&mut out, Compression::fast());
            writer.write_all(&body).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
        }
        Encoding::Deflate => {
            use flate2::Compression;
            let mut writer = flate2::write::ZlibEncoder::new(&mut out, Compression::fast());
            writer.write_all(&body).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
        }
        Encoding::Brotli => {
            let params = brotli::enc::BrotliEncoderParams {
                quality: 3,
                ..Default::default()
            };
            brotli::BrotliCompress(&mut body.as_slice(), &mut out, &params)
                .map_err(|e| format!("brotli : {e}"))?;
        }
        Encoding::Zstd => {
            out = zstd::stream::encode_all(body.as_slice(), 1).map_err(|e| e.to_string())?
        }
        Encoding::Identity => unreachable!(),
    }
    Ok(out)
}
