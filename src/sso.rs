//! Optional sign-in hook for consoles mounted behind the operator's own gate.
//!
//! Disabled unless `ZAKO_SSO_SECRET` holds a shared secret of 32 to 256
//! characters. The gate signs `user`, `ts` and `nonce` with HMAC-SHA256; a
//! valid signature mints the same session cookie a password login would.
//! Signed values travel either as query parameters on `GET /api/sso-login`
//! (browser redirect) or as `X-Zako-SSO-*` headers on `POST /api/sso-login`
//! (server-to-server).

use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Mutex};

pub const MAX_SKEW_SECONDS: i64 = 300;
const MAX_NONCES: usize = 4096;

pub struct Sso {
    secret: Option<Vec<u8>>,
    nonces: Mutex<HashMap<String, i64>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SsoError {
    Disabled,
    Invalid,
    Stale,
    Replayed,
}

impl Sso {
    pub fn with_secret(secret: &str) -> Self {
        let trimmed = secret.trim();
        let valid = (32..=256).contains(&trimmed.len())
            && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace());
        Self {
            secret: valid.then(|| trimmed.as_bytes().to_vec()),
            nonces: Mutex::new(HashMap::new()),
        }
    }

    pub fn from_env(env_values: &HashMap<String, String>) -> Self {
        let raw = std::env::var("ZAKO_SSO_SECRET")
            .ok()
            .or_else(|| env_values.get("ZAKO_SSO_SECRET").cloned())
            .unwrap_or_default();
        let trimmed = raw.trim();
        let valid = (32..=256).contains(&trimmed.len())
            && !trimmed.chars().any(|c| c.is_control() || c.is_whitespace());
        if !trimmed.is_empty() && !valid {
            tracing::warn!(
                "ZAKO_SSO_SECRET must be 32 to 256 printable characters; SSO login stays disabled"
            );
        }
        Self {
            secret: valid.then(|| trimmed.as_bytes().to_vec()),
            nonces: Mutex::new(HashMap::new()),
        }
    }

    pub fn enabled(&self) -> bool {
        self.secret.is_some()
    }

    /// Expects `[user, ts, nonce, signature]` as sent by the gate.
    pub fn verify(&self, fields: [&str; 4], expected_user: &str, now: i64) -> Result<(), SsoError> {
        let Some(secret) = self.secret.as_deref() else {
            return Err(SsoError::Disabled);
        };
        let [user, ts, nonce, sig] = fields;
        let nonce_valid = (16..=64).contains(&nonce.len())
            && nonce
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if user != expected_user || !nonce_valid || sig.len() != 64 {
            return Err(SsoError::Invalid);
        }
        let timestamp = ts.parse::<i64>().map_err(|_| SsoError::Invalid)?;
        if timestamp < now.saturating_sub(MAX_SKEW_SECONDS)
            || timestamp > now.saturating_add(MAX_SKEW_SECONDS)
        {
            return Err(SsoError::Stale);
        }
        let Ok(provided) = hex::decode(sig) else {
            return Err(SsoError::Invalid);
        };
        let canonical = format!("{user}\n{ts}\n{nonce}");
        if !constant_time_eq(&provided, &hmac_sha256(secret, canonical.as_bytes())) {
            return Err(SsoError::Invalid);
        }
        let mut nonces = self.nonces.lock().unwrap_or_else(|e| e.into_inner());
        nonces.retain(|_, expires| *expires > now);
        if nonces.contains_key(nonce) {
            return Err(SsoError::Replayed);
        }
        if nonces.len() >= MAX_NONCES {
            return Err(SsoError::Invalid);
        }
        nonces.insert(nonce.to_owned(), timestamp.saturating_add(MAX_SKEW_SECONDS));
        Ok(())
    }
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        key_block[..digest.len()].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for (pad, key) in ipad.iter_mut().zip(key_block.iter()) {
        *pad ^= key;
    }
    for (pad, key) in opad.iter_mut().zip(key_block.iter()) {
        *pad ^= key;
    }
    inner.update(ipad);
    inner.update(message);
    let inner = inner.finalize();
    outer.update(opad);
    outer.update(inner);
    let mut result = [0u8; 32];
    result.copy_from_slice(&outer.finalize());
    result
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "test-secret-0123456789abcdefghijklmnopqrstuvwxyz";
    const USER: &str = "admin";
    const NONCE: &str = "nonce-0123456789abcdef";

    fn state(secret: &str) -> Sso {
        Sso {
            secret: Some(secret.as_bytes().to_vec()),
            nonces: Mutex::new(HashMap::new()),
        }
    }

    fn sign(secret: &str, user: &str, ts: i64, nonce: &str) -> String {
        let canonical = format!("{user}\n{ts}\n{nonce}");
        hex::encode(hmac_sha256(secret.as_bytes(), canonical.as_bytes()))
    }

    #[test]
    fn hmac_matches_rfc_4231_case_1() {
        let digest = hmac_sha256(&[0x0b; 20], b"Hi There");
        assert_eq!(
            hex::encode(digest),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn verification_accepts_once_and_rejects_other_inputs() {
        let sso = state(SECRET);
        let now = 1_700_000_000i64;
        let ts = now.to_string();
        let sig = sign(SECRET, USER, now, NONCE);

        assert_eq!(
            sso.verify([USER, &ts, NONCE, ""], USER, now),
            Err(SsoError::Invalid)
        );
        assert_eq!(
            sso.verify(
                [
                    USER,
                    &ts,
                    NONCE,
                    &sign("x".repeat(48).as_str(), USER, now, NONCE)
                ],
                USER,
                now
            ),
            Err(SsoError::Invalid)
        );
        assert_eq!(
            sso.verify([USER, &ts, NONCE, &sig], "other-admin", now),
            Err(SsoError::Invalid)
        );
        let old = (now - MAX_SKEW_SECONDS - 1).to_string();
        let old_sig = sign(SECRET, USER, now - MAX_SKEW_SECONDS - 1, NONCE);
        assert_eq!(
            sso.verify([USER, &old, NONCE, &old_sig], USER, now),
            Err(SsoError::Stale)
        );
        let future = (now + MAX_SKEW_SECONDS + 1).to_string();
        let future_sig = sign(SECRET, USER, now + MAX_SKEW_SECONDS + 1, NONCE);
        assert_eq!(
            sso.verify([USER, &future, NONCE, &future_sig], USER, now),
            Err(SsoError::Stale)
        );
        assert_eq!(sso.verify([USER, &ts, NONCE, &sig], USER, now), Ok(()));
        assert_eq!(
            sso.verify([USER, &ts, NONCE, &sig], USER, now),
            Err(SsoError::Replayed)
        );
        // A fresh nonce works after a replay was rejected.
        let other = "nonce-fedcba9876543210";
        let other_sig = sign(SECRET, USER, now, other);
        assert_eq!(
            sso.verify([USER, &ts, other, &other_sig], USER, now),
            Ok(())
        );
    }

    #[test]
    fn malformed_fields_and_disabled_hook_fail_closed() {
        let sso = state(SECRET);
        let now = 1_700_000_000i64;
        let ts = now.to_string();
        let good = sign(SECRET, USER, now, NONCE);
        assert_eq!(
            sso.verify([USER, &ts, "short", &good], USER, now),
            Err(SsoError::Invalid)
        );
        assert_eq!(
            sso.verify([USER, "not-a-number", NONCE, &good], USER, now),
            Err(SsoError::Invalid)
        );
        assert_eq!(
            sso.verify([USER, &ts, "bad nonce/with spaces!!", &good], USER, now),
            Err(SsoError::Invalid)
        );
        let disabled = Sso {
            secret: None,
            nonces: Mutex::new(HashMap::new()),
        };
        assert!(!disabled.enabled());
        assert_eq!(
            disabled.verify([USER, &ts, NONCE, &good], USER, now),
            Err(SsoError::Disabled)
        );
    }
}
