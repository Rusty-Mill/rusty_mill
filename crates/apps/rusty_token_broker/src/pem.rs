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
/// its base64 is malformed. An encrypted key (`ENCRYPTED PRIVATE KEY`, or a
/// `Proc-Type: 4,ENCRYPTED` header in the selected block) is refused as not
/// supported; an encrypted block beside a usable one is ignored.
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
        let raw = &pem[body_start..body_start + len];
        if is_legacy_encrypted(raw) {
            return Err(ENCRYPTED.to_string());
        }
        let b64: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        let der = decode_standard(&b64).map_err(|_| "PEM body is not valid base64".to_string())?;
        return Ok((format, der));
    }
    Err(no_key_error(pem))
}

const ENCRYPTED: &str = "encrypted private keys are not supported; decrypt the key first";

/// Whether a block body carries the legacy `Proc-Type: 4,ENCRYPTED` header
/// (whitespace-tolerant).
fn is_legacy_encrypted(body: &str) -> bool {
    let squashed: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    squashed.contains("Proc-Type:4,ENCRYPTED")
}

/// The refusal for a PEM with an encrypted PKCS#8 block and no usable one.
fn no_key_error(pem: &str) -> String {
    if pem.contains("BEGIN ENCRYPTED PRIVATE KEY") {
        ENCRYPTED.to_string()
    } else {
        "no private key PEM block found".to_string()
    }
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
/// malformed. An encrypted key (`ENCRYPTED PRIVATE KEY`, or a
/// `Proc-Type: 4,ENCRYPTED` header in the selected block) is refused as not
/// supported; an encrypted block beside a usable one is ignored.
pub fn tls_private_key_der(pem: &str) -> Result<Vec<u8>, String> {
    for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        let Some(start) = pem.find(&begin) else {
            continue;
        };
        let body_start = start + begin.len();
        let Some(len) = pem[body_start..].find(&end) else {
            return Err(format!("PEM block {label:?} has no END line"));
        };
        if is_legacy_encrypted(&pem[body_start..body_start + len]) {
            return Err(ENCRYPTED.to_string());
        }
        if let Some(der) = blocks(pem, label)?.into_iter().next() {
            return Ok(der);
        }
    }
    Err(no_key_error(pem))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(label: &str, inner: &str) -> String {
        format!("-----BEGIN {label}-----\n{inner}\n-----END {label}-----\n")
    }

    const GOOD: &str = "AQID"; // base64 of 01 02 03

    fn refused(pem: &str) {
        for err in [
            private_key_der(pem).unwrap_err(),
            tls_private_key_der(pem).unwrap_err(),
        ] {
            assert_eq!(err, ENCRYPTED);
        }
    }

    #[test]
    fn encrypted_keys_are_refused_with_a_fixed_message() {
        refused(&block("ENCRYPTED PRIVATE KEY", "example_body"));
        for header in ["Proc-Type: 4,ENCRYPTED", "Proc-Type:  4, ENCRYPTED"] {
            let inner = format!("{header}\nDEK-Info: AES-128-CBC,00\n\nexample_body");
            refused(&block("RSA PRIVATE KEY", &inner));
        }
    }

    #[test]
    fn an_unused_encrypted_block_or_a_comment_does_not_reject_a_valid_key() {
        let encrypted = block("ENCRYPTED PRIVATE KEY", "example_body");
        let good = block("PRIVATE KEY", GOOD);
        let comment = "# Proc-Type: 4,ENCRYPTED is how old keys looked\n";
        for pem in [
            format!("{encrypted}{good}"),
            format!("{good}{encrypted}"),
            format!("{comment}{good}"),
        ] {
            assert_eq!(private_key_der(&pem).unwrap().1, vec![1, 2, 3]);
            assert_eq!(tls_private_key_der(&pem).unwrap(), vec![1, 2, 3]);
        }
    }
}
