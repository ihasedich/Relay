use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use rand::rngs::OsRng;
use x25519_dalek::{PublicKey, StaticSecret};

/// A WireGuard X25519 keypair stored as standard base64 strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgKeyPair {
    pub private_key: String,
    pub public_key: String,
}

/// Generates a fresh cryptographically secure WireGuard X25519 keypair.
pub fn generate_wg_keypair() -> WgKeyPair {
    let secret = StaticSecret::random_from_rng(OsRng);
    let public = PublicKey::from(&secret);
    WgKeyPair {
        private_key: BASE64.encode(secret.to_bytes()),
        public_key: BASE64.encode(public.to_bytes()),
    }
}

/// Derives the WireGuard public key (base64) from a base64 private key.
pub fn derive_public_key(private_key_b64: &str) -> Result<String> {
    let bytes = decode_wg_key(private_key_b64)?;
    let secret = StaticSecret::from(bytes);
    let public = PublicKey::from(&secret);
    Ok(BASE64.encode(public.to_bytes()))
}

/// Decodes a standard base64 WireGuard 32-byte key into a fixed `[u8; 32]`.
pub fn decode_wg_key(key_b64: &str) -> Result<[u8; 32]> {
    let raw = BASE64
        .decode(key_b64.trim())
        .map_err(|e| anyhow!("Invalid base64 WireGuard key: {e}"))?;
    let arr: [u8; 32] = raw
        .try_into()
        .map_err(|_| anyhow!("WireGuard key must be exactly 32 bytes"))?;
    Ok(arr)
}

/// Returns a short display fingerprint for a base64 WireGuard public key.
pub fn short_key_fingerprint(pubkey_b64: &str) -> String {
    let trimmed = pubkey_b64.trim();
    if trimmed.len() <= 16 {
        trimmed.to_string()
    } else {
        format!("{}…{}", &trimmed[..8], &trimmed[trimmed.len() - 6..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypair_roundtrip_and_derivation() {
        let kp = generate_wg_keypair();
        assert_eq!(decode_wg_key(&kp.private_key).unwrap().len(), 32);
        assert_eq!(decode_wg_key(&kp.public_key).unwrap().len(), 32);
        let derived = derive_public_key(&kp.private_key).unwrap();
        assert_eq!(derived, kp.public_key);
    }
}
