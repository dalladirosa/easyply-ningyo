//! At-rest encryption for sensitive blobs (source documents, OAuth tokens).
//! AES-256-GCM with a per-record random nonce; key comes from `ENCRYPTION_KEY`
//! (base64-encoded 32 bytes).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use anyhow::{anyhow, Context};
use base64::Engine;
use rand::TryRngCore;
use sha2::{Digest, Sha256};

pub struct Crypto {
    cipher: Aes256Gcm,
}

fn random_nonce() -> [u8; 12] {
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.try_fill_bytes(&mut nonce).expect("os rng");
    nonce
}

fn random_token_bytes() -> [u8; 32] {
    let mut b = [0u8; 32];
    rand::rngs::OsRng.try_fill_bytes(&mut b).expect("os rng");
    b
}

impl Crypto {
    pub fn from_env() -> anyhow::Result<Self> {
        let b64 = std::env::var("ENCRYPTION_KEY").context("ENCRYPTION_KEY unset")?;
        Self::from_base64(&b64)
    }

    pub fn from_base64(b64: &str) -> anyhow::Result<Self> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .context("ENCRYPTION_KEY is not base64")?;
        if raw.len() != 32 {
            return Err(anyhow!("ENCRYPTION_KEY must decode to 32 bytes"));
        }
        Ok(Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&raw)),
        })
    }

    /// Dev convenience: derive a key from a passphrase (NOT for production).
    pub fn dev_from_passphrase(pass: &str) -> Self {
        let digest = Sha256::digest(pass.as_bytes());
        Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&digest)),
        }
    }

    /// Encrypts `plaintext`; returns `nonce || ciphertext` (nonce is 12 bytes).
    pub fn seal(&self, plaintext: &[u8]) -> Vec<u8> {
        let nonce_bytes = random_nonce();
        let ct = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), plaintext)
            .expect("encrypt");
        let mut out = nonce_bytes.to_vec();
        out.extend_from_slice(&ct);
        out
    }

    /// Decrypts `nonce || ciphertext`.
    pub fn open(&self, blob: &[u8]) -> anyhow::Result<Vec<u8>> {
        if blob.len() < 13 {
            return Err(anyhow!("ciphertext too short"));
        }
        let (nonce, ct) = blob.split_at(12);
        self.cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| anyhow!("decryption failed"))
    }

    /// sha256 hex for token hashing (tokens are stored as hashes only).
    pub fn token_hash(token: &str) -> String {
        format!("{:x}", Sha256::digest(token.as_bytes()))
    }

    /// 32 random bytes, base64-url — for API tokens.
    pub fn random_token() -> String {
        base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            random_token_bytes(),
        )
    }
}
