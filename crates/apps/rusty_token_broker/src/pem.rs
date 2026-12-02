//! PEM to DER for the App private key. GitHub issues PKCS#1 (the
//! `RSA PRIVATE KEY` label); `openssl genpkey` and most tooling write PKCS#8
//! (the `PRIVATE KEY` label). Both are accepted.

use rusty_base64::decode_standard;

/// Which DER structure a PEM block holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFormat {
    /// Label `PRIVATE KEY`, PKCS#8.
    Pkcs8,
    /// Label `RSA PRIVATE KEY`, PKCS#1.
    Pkcs1,
}

/// Decode the first private-key PEM block in `pem`.
///
/// # Errors
/// A message (never the key material) when no supported block is found or
/// its base64 is malformed.
pub fn private_key_der(pem: &str) -> Result<(KeyFormat, Vec<u8>), String> {
    for (label, format) in [
        ("PRIVATE KEY", KeyFormat::Pkcs8),
        ("RSA PRIVATE KEY", KeyFormat::Pkcs1),
    ] {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        let Some(start) = pem.find(&begin) else {
            continue;
        };
        let body_start = start + begin.len();
        let Some(len) = pem[body_start..].find(&end) else {
            return Err(format!("PEM block {label:?} has no END line"));
        };
        let b64: String = pem[body_start..body_start + len]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let der = decode_standard(&b64).map_err(|_| "PEM body is not valid base64".to_string())?;
        return Ok((format, der));
    }
    Err("no private key PEM block found".to_string())
}
