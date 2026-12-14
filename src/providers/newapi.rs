//! New API dashboard password negotiation (separate from model API keys).
use super::{Provider, RemoteError, decrypt, request};
use crate::Shared;
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use axum::http::HeaderMap;
use base64::{Engine, engine::general_purpose::STANDARD};
use rand::{RngCore, rngs::OsRng};
use rsa::{Oaep, RsaPublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use sha2::Sha256;

const KEY_PATH: &str = "/api/user/login/encryption-key";

pub(super) fn required_scope(path: &str) -> Option<&'static str> {
    match path.split('?').next()? {
        "/api/user/self" => Some("profile:read"),
        "/api/log/self/stat" => Some("usage:read"),
        path if path.ends_with("/key") || path.ends_with("/batch/keys") => Some("api_key:reveal"),
        "/api/token/" if !path.contains('?') => Some("api_key:write"),
        path if path.starts_with("/api/token/") => Some("api_key:read"),
        _ => None,
    }
}

pub(super) async fn login_body(s: &Shared, p: &Provider) -> Result<Value, RemoteError> {
    let password = decrypt(s, &p.password)?;
    let discovery = request(s, p, KEY_PATH, &HeaderMap::new(), None).await;
    if let Ok(settings) = discovery
        && settings.data["enabled"] == true
    {
        let kid = settings.data["kid"].as_str().unwrap_or_default();
        let pem = settings.data["public_key"].as_str().unwrap_or_default();
        let encrypted =
            encrypt(&password, pem, kid).ok_or_else(|| RemoteError::invalid(KEY_PATH))?;
        return Ok(
            json!({"username":p.username,"password_encrypted":encrypted,"encryption_key_id":kid}),
        );
    }
    Ok(json!({"username":p.username,"password":password}))
}

fn encrypt(password: &str, pem: &str, kid: &str) -> Option<String> {
    if kid.is_empty() || kid.len() > 256 || pem.len() > 8192 {
        return None;
    }
    let key = RsaPublicKey::from_public_key_pem(pem).ok()?;
    // OAEP-SHA256 reserves two SHA-256 digests and two bytes of padding.
    if password.len() <= key.size().checked_sub(66)? {
        return Some(
            STANDARD.encode(
                key.encrypt(&mut OsRng, Oaep::new::<Sha256>(), password.as_bytes())
                    .ok()?,
            ),
        );
    }
    let mut secret = [0; 32];
    let mut iv = [0; 12];
    OsRng.fill_bytes(&mut secret);
    OsRng.fill_bytes(&mut iv);
    let wrapped = key
        .encrypt(
            &mut OsRng,
            Oaep::new_with_label::<Sha256, _>("password-v2"),
            &secret,
        )
        .ok()?;
    let sealed = Aes256Gcm::new_from_slice(&secret)
        .ok()?
        .encrypt(
            Nonce::from_slice(&iv),
            Payload {
                msg: password.as_bytes(),
                aad: format!("password-v2:{kid}").as_bytes(),
            },
        )
        .ok()?;
    Some(format!(
        "v2.{}.{}.{}",
        STANDARD.encode(wrapped),
        STANDARD.encode(iv),
        STANDARD.encode(sealed)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{
        RsaPrivateKey,
        pkcs8::{EncodePublicKey, LineEnding},
    };

    #[test]
    fn negotiated_password_round_trips_both_console_formats() {
        let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let pem = key
            .to_public_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        let short = encrypt("面板密码", &pem, "test").unwrap();
        let plain = key
            .decrypt(Oaep::new::<Sha256>(), &STANDARD.decode(short).unwrap())
            .unwrap();
        assert_eq!(plain, "面板密码".as_bytes());
        let long = "长密码".repeat(24);
        let encoded = encrypt(&long, &pem, "test").unwrap();
        let parts: Vec<_> = encoded.split('.').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "v2");
        let secret = key
            .decrypt(
                Oaep::new_with_label::<Sha256, _>("password-v2"),
                &STANDARD.decode(parts[1]).unwrap(),
            )
            .unwrap();
        let iv = STANDARD.decode(parts[2]).unwrap();
        let sealed = STANDARD.decode(parts[3]).unwrap();
        let plain = Aes256Gcm::new_from_slice(&secret)
            .unwrap()
            .decrypt(
                Nonce::from_slice(&iv),
                Payload {
                    msg: &sealed,
                    aad: b"password-v2:test",
                },
            )
            .unwrap();
        assert_eq!(plain, long.as_bytes());
        assert!(encrypt("pw", "invalid", "test").is_none());
        assert!(encrypt("pw", &pem, "").is_none());
    }
}
