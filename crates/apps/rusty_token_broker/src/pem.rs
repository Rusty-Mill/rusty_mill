//! PEM to DER for the App private key. GitHub issues PKCS#1 (the
//! `RSA PRIVATE KEY` label); `openssl genpkey` and most tooling write PKCS#8
//! (the `PRIVATE KEY` label). Both are accepted. The TLS identity (certificate
//! chain and key) is read here too.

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
    reject_encrypted(pem)?;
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

/// Encrypted keys (PKCS#8 `ENCRYPTED PRIVATE KEY`, or the legacy
/// `Proc-Type: 4,ENCRYPTED` header) are refused with a fixed message.
fn reject_encrypted(pem: &str) -> Result<(), String> {
    if pem.contains("BEGIN ENCRYPTED PRIVATE KEY") || pem.contains("Proc-Type: 4,ENCRYPTED") {
        return Err("encrypted private keys are not supported; decrypt the key first".to_string());
    }
    Ok(())
}

/// The DER of every `-----BEGIN {label}-----` block in `pem`, in order.
fn blocks(pem: &str, label: &str) -> Result<Vec<Vec<u8>>, String> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut out = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(&begin) {
        let body_start = start + begin.len();
        let Some(len) = rest[body_start..].find(&end) else {
            return Err(format!("PEM block {label:?} has no END line"));
        };
        let b64: String = rest[body_start..body_start + len]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        out.push(decode_standard(&b64).map_err(|_| "PEM body is not valid base64".to_string())?);
        rest = &rest[body_start + len + end.len()..];
    }
    Ok(out)
}

/// The certificate chain in `pem` as DER, leaf first as written.
///
/// # Errors
/// A message when there is no `CERTIFICATE` block or one is malformed.
pub fn certificate_chain_der(pem: &str) -> Result<Vec<Vec<u8>>, String> {
    let chain = blocks(pem, "CERTIFICATE")?;
    if chain.is_empty() {
        return Err("no CERTIFICATE PEM block found".to_string());
    }
    Ok(chain)
}

/// The first TLS private key in `pem` as DER: PKCS#8 (`PRIVATE KEY`),
/// PKCS#1 (`RSA PRIVATE KEY`) or SEC1 (`EC PRIVATE KEY`). `rusty_tls`
/// detects which from the DER.
///
/// # Errors
/// A message (never key material) when no such block is found or it is
/// malformed.
pub fn tls_private_key_der(pem: &str) -> Result<Vec<u8>, String> {
    reject_encrypted(pem)?;
    for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
        if let Some(der) = blocks(pem, label)?.into_iter().next() {
            return Ok(der);
        }
    }
    Err("no private key PEM block found".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(label: &str, inner: &str) -> String {
        format!("-----BEGIN {label}-----\n{inner}\n-----END {label}-----\n")
    }

    #[test]
    fn encrypted_keys_are_refused_with_a_fixed_message() {
        let pkcs8 = block("ENCRYPTED PRIVATE KEY", "example_body");
        let legacy = block(
            "RSA PRIVATE KEY",
            "Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,00\n\nexample_body",
        );
        for pem in [pkcs8, legacy] {
            for err in [
                private_key_der(&pem).unwrap_err(),
                tls_private_key_der(&pem).unwrap_err(),
            ] {
                assert!(
                    err.contains("encrypted private keys are not supported"),
                    "{err}"
                );
                assert!(!err.contains("example_body"), "{err}");
            }
        }
    }
}
