use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use ed25519_dalek::SigningKey;
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha512};
use std::sync::atomic::{compiler_fence, Ordering};
use x25519_dalek::{PublicKey, StaticSecret};

fn zeroize_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned, exclusively borrowed byte in `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// RFC 8410 Ed25519 SubjectPublicKeyInfo (SPKI) ASN.1 DER prefix (12 bytes).
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// A WireGuard X25519 keypair stored as standard base64 strings.
#[derive(Clone, PartialEq, Eq)]
pub struct WgKeyPair {
    pub private_key: String,
    pub public_key: String,
}

impl std::fmt::Debug for WgKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WgKeyPair")
            .field("private_key", &"[REDACTED]")
            .field("public_key", &self.public_key)
            .finish()
    }
}

/// Paired Ed25519 (certificate registration) and derived X25519 (WireGuard) keys for Proton VPN.
#[derive(Clone, PartialEq, Eq)]
pub struct ProtonKeyPair {
    pub ed25519_seed_b64: String,
    pub ed25519_pubkey_pem: String,
    pub x25519_private_key: String,
    pub x25519_public_key: String,
}

impl std::fmt::Debug for ProtonKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonKeyPair")
            .field("ed25519_seed_b64", &"[REDACTED]")
            .field("ed25519_pubkey_pem", &self.ed25519_pubkey_pem)
            .field("x25519_private_key", &"[REDACTED]")
            .field("x25519_public_key", &self.x25519_public_key)
            .finish()
    }
}

/// Generates a fresh cryptographically secure WireGuard X25519 keypair.
pub fn generate_wg_keypair() -> WgKeyPair {
    let secret = StaticSecret::random_from_rng(OsRng);
    let public = PublicKey::from(&secret);
    let mut raw_secret = secret.to_bytes();
    let private_key = BASE64.encode(raw_secret);
    zeroize_bytes(&mut raw_secret);
    WgKeyPair {
        private_key,
        public_key: BASE64.encode(public.to_bytes()),
    }
}

/// Generates a Proton VPN Ed25519 keypair and its corresponding RFC 8032-derived X25519 WireGuard keypair.
pub fn generate_proton_keypair() -> ProtonKeyPair {
    let mut seed = [0u8; 32];
    OsRng.fill_bytes(&mut seed);

    let signing = SigningKey::from_bytes(&seed);
    let verifying = signing.verifying_key();

    // RFC 8410 SPKI DER = 12-byte prefix + 32-byte Ed25519 public key
    let mut spki_der = [0u8; 44];
    spki_der[..12].copy_from_slice(&ED25519_SPKI_PREFIX);
    spki_der[12..].copy_from_slice(&verifying.to_bytes());
    let ed25519_pubkey_pem = format!(
        "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----",
        BASE64.encode(spki_der)
    );

    // RFC 8032 Ed25519 -> X25519 private key derivation: SHA-512(seed)[..32] with scalar clamping
    let mut digest = Sha512::digest(seed);
    let mut x25519_priv = [0u8; 32];
    x25519_priv.copy_from_slice(&digest[..32]);
    zeroize_bytes(&mut digest);
    x25519_priv[0] &= 248;
    x25519_priv[31] &= 127;
    x25519_priv[31] |= 64;

    let x25519_private_key = BASE64.encode(x25519_priv);
    let x25519_public = PublicKey::from(&StaticSecret::from(x25519_priv));
    let x25519_public_key = BASE64.encode(x25519_public.to_bytes());
    let ed25519_seed_b64 = BASE64.encode(seed);

    zeroize_bytes(&mut seed);
    zeroize_bytes(&mut x25519_priv);

    ProtonKeyPair {
        ed25519_seed_b64,
        ed25519_pubkey_pem,
        x25519_private_key,
        x25519_public_key,
    }
}

/// Derives the WireGuard public key (base64) from a base64 private key.
pub fn derive_public_key(private_key_b64: &str) -> Result<String> {
    let mut bytes = decode_wg_key(private_key_b64)?;
    let secret = StaticSecret::from(bytes);
    zeroize_bytes(&mut bytes);
    let public = PublicKey::from(&secret);
    Ok(BASE64.encode(public.to_bytes()))
}

/// Decodes a standard base64 WireGuard 32-byte key into a fixed `[u8; 32]`.
pub fn decode_wg_key(key_b64: &str) -> Result<[u8; 32]> {
    let mut raw = BASE64
        .decode(key_b64.trim())
        .map_err(|e| anyhow!("Invalid base64 WireGuard key: {e}"))?;
    if raw.len() != 32 {
        zeroize_bytes(&mut raw);
        return Err(anyhow!("WireGuard key must be exactly 32 bytes"));
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&raw);
    zeroize_bytes(&mut raw);
    Ok(arr)
}

/// Returns a short display fingerprint for a base64 WireGuard public key.
pub fn short_key_fingerprint(pubkey_b64: &str) -> String {
    let trimmed = pubkey_b64.trim();
    let char_count = trimmed.chars().count();
    if char_count <= 16 {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(8).collect();
        let tail: String = trimmed.chars().skip(char_count - 6).collect();
        format!("{head}…{tail}")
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

    #[test]
    fn proton_ed25519_to_x25519_matches_montgomery_pubkey() {
        let kp = generate_proton_keypair();
        let seed = decode_wg_key(&kp.ed25519_seed_b64).unwrap();
        let verifying = SigningKey::from_bytes(&seed).verifying_key();

        let expected_montgomery = verifying.to_montgomery().to_bytes();
        let actual_x25519_pub = decode_wg_key(&kp.x25519_public_key).unwrap();
        assert_eq!(actual_x25519_pub, expected_montgomery);

        // Verify X25519 private -> public derivation agrees as well
        let derived_pub = derive_public_key(&kp.x25519_private_key).unwrap();
        assert_eq!(derived_pub, kp.x25519_public_key);

        // Verify RFC 8410 SPKI PEM structure
        let b64_body = kp
            .ed25519_pubkey_pem
            .strip_prefix("-----BEGIN PUBLIC KEY-----\n")
            .and_then(|s| s.strip_suffix("\n-----END PUBLIC KEY-----"))
            .expect("valid SPKI PEM header/footer");
        let der = BASE64.decode(b64_body).expect("valid base64 SPKI DER");
        assert_eq!(der.len(), 44);
        assert_eq!(&der[..12], &ED25519_SPKI_PREFIX);
        assert_eq!(&der[12..], &verifying.to_bytes());
    }

    #[test]
    fn short_key_fingerprint_handles_ascii_and_unicode() {
        assert_eq!(short_key_fingerprint("shortkey"), "shortkey");
        assert_eq!(
            short_key_fingerprint("abcdefghijklmnopqrstuvwxyz"),
            "abcdefgh…uvwxyz"
        );
        // Must never panic on multi-byte UTF-8 input
        assert_eq!(
            short_key_fingerprint("🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑🔑"),
            "🔑🔑🔑🔑🔑🔑🔑🔑…🔑🔑🔑🔑🔑🔑"
        );
    }
}
