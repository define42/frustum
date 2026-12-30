//! Opaque OAuth credentials signed with HMAC-SHA256. There is only one admin,
//! one issuer, one resource, and one registered redirect per deployment.
//! Bind all three URLs and the credential purpose to every signature. Never
//! deserialize client-supplied claims before authenticating the exact bytes.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::Sha256;

pub(super) struct Signer(Hmac<Sha256>);

impl Signer {
    pub fn new(key: &str, issuer: &str, resource: &str, redirect: &str) -> Self {
        let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).expect("HMAC key");
        for field in ["frustum-oauth-v1", issuer, resource, redirect] {
            mac.update(field.as_bytes());
            mac.update(&[0]);
        }
        Self(mac)
    }

    fn mac(&self, purpose: &str, payload: &str) -> Hmac<Sha256> {
        let mut mac = self.0.clone();
        mac.update(purpose.as_bytes());
        mac.update(&[0]);
        mac.update(payload.as_bytes());
        mac
    }

    pub fn client_secret(&self, id: &str) -> String {
        B64.encode(self.mac("client-secret", id).finalize().into_bytes())
    }

    pub fn sign(&self, purpose: &str, data: &impl Serialize) -> String {
        let payload = B64.encode(serde_json::to_vec(data).expect("serializable OAuth fields"));
        let tag = self.mac(purpose, &payload).finalize().into_bytes();
        format!("{}.{}", payload, B64.encode(tag))
    }

    pub fn verify<T: DeserializeOwned>(&self, purpose: &str, value: &str) -> Option<T> {
        if value.len() > 8192 {
            return None;
        }
        let (payload, tag) = value.split_once('.')?;
        let tag = B64.decode(tag).ok()?;
        self.mac(purpose, payload).verify_slice(&tag).ok()?;
        serde_json::from_slice(&B64.decode(payload).ok()?).ok()
    }

    pub fn token(&self, purpose: &str, value: &str, now: u64) -> Option<Token> {
        let token: Token = self.verify(purpose, value)?;
        (now < token.exp).then_some(token)
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Token {
    pub client_id: String,
    pub scope: String,
    pub exp: u64,
    pub nonce: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_bound_to_purpose_audience_and_expiry() {
        let key = "a".repeat(64);
        let signer = Signer::new(
            &key,
            "https://example.org",
            "https://example.org/mcp",
            "redirect",
        );
        let access = signer.sign(
            "access",
            &Token {
                client_id: "id".into(),
                scope: "mcp".into(),
                exp: 101,
                nonce: "unique".into(),
            },
        );
        assert!(signer.token("access", &access, 100).is_some());
        assert!(signer.token("access", &access, 101).is_none());
        assert!(signer.token("refresh", &access, 100).is_none());
        let other = Signer::new(
            &key,
            "https://example.org",
            "https://example.org/other",
            "redirect",
        );
        assert!(other.token("access", &access, 100).is_none());
        let other = Signer::new(
            &key,
            "https://other.example",
            "https://example.org/mcp",
            "redirect",
        );
        assert!(other.token("access", &access, 100).is_none());
    }
}
