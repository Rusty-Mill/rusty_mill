//! RS256 JWTs for authenticating as the GitHub App. Signing is `ring`'s;
//! nothing here implements RSA.

use crate::pem::{private_key_der, KeyFormat};
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use rusty_base64::encode_url_safe_no_pad;

/// Seconds the `iat` claim is set in the past, to absorb clock skew.
pub const IAT_SKEW_SECS: i64 = 60;
/// Seconds after `now` the JWT expires (GitHub's maximum is 10 minutes).
pub const EXP_SECS: i64 = 9 * 60;

/// The App's private key, parsed and ready to sign.
pub struct SigningKey(RsaKeyPair);

impl SigningKey {
    /// Parse a PEM private key (PKCS#8 or PKCS#1).
    ///
    /// # Errors
    /// A message that never contains key material.
    pub fn from_pem(pem: &str) -> Result<Self, String> {
        let (format, der) = private_key_der(pem)?;
        let pair = match format {
            KeyFormat::Pkcs8 => RsaKeyPair::from_pkcs8(&der),
            KeyFormat::Pkcs1 => RsaKeyPair::from_der(&der),
        };
        pair.map(Self)
            .map_err(|e| format!("not a usable RSA private key: {e}"))
    }

    /// Sign the App JWT: `iat` = `now - 60`, `exp` = `now + 540`, `iss` =
    /// `app_id`.
    ///
    /// # Errors
    /// A message when ring fails to sign.
    pub fn sign_app_jwt(&self, app_id: u64, now: i64) -> Result<String, String> {
        let header = encode_url_safe_no_pad(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "iat": now - IAT_SKEW_SECS,
            "exp": now + EXP_SECS,
            "iss": app_id,
        });
        let payload = encode_url_safe_no_pad(claims.to_string().as_bytes());
        let signing_input = format!("{header}.{payload}");
        let mut signature = vec![0u8; self.0.public().modulus_len()];
        self.0
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signing_input.as_bytes(),
                &mut signature,
            )
            .map_err(|_| "RS256 signing failed".to_string())?;
        Ok(format!(
            "{signing_input}.{}",
            encode_url_safe_no_pad(&signature)
        ))
    }
}
