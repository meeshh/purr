//! Checks a release's ed25519 signature.

use ed25519_dalek::{Signature, VerifyingKey};

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("bad hex".into());
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "bad hex".to_string())).collect()
}

/// Ok when `sig_text` (hex) is a valid signature of `data` by the key `key_hex`.
pub fn verify(data: &[u8], sig_text: &str, key_hex: &str) -> Result<(), String> {
    if key_hex.trim().is_empty() {
        return Err("no update key".into());
    }
    let key: [u8; 32] = unhex(key_hex)?.try_into().map_err(|_| "update key has the wrong length".to_string())?;
    let sig: [u8; 64] = unhex(sig_text)?.try_into().map_err(|_| "signature has the wrong length".to_string())?;
    let key = VerifyingKey::from_bytes(&key).map_err(|e| format!("bad update key: {e}"))?;
    key.verify_strict(data, &Signature::from_bytes(&sig)).map_err(|_| "signature does not match".to_string())
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn keys(seed: u8) -> (SigningKey, String) {
        let sk = SigningKey::from_bytes(&[seed; 32]);
        let public = hex(sk.verifying_key().as_bytes());
        (sk, public)
    }

    #[test]
    fn good_signature() {
        let (sk, public) = keys(1);
        let sig = hex(&sk.sign(b"zip").to_bytes());
        assert_eq!(verify(b"zip", &format!("{sig}\n"), &public), Ok(()));
    }

    #[test]
    fn tampered_data() {
        let (sk, public) = keys(1);
        let sig = hex(&sk.sign(b"zip").to_bytes());
        assert!(verify(b"zap", &sig, &public).is_err());
    }

    #[test]
    fn wrong_key() {
        let (sk, _) = keys(1);
        let (_, other) = keys(2);
        assert!(verify(b"zip", &hex(&sk.sign(b"zip").to_bytes()), &other).is_err());
    }

    #[test]
    fn missing_or_garbled_signature() {
        let (_, public) = keys(1);
        assert!(verify(b"zip", "", &public).is_err());
        assert!(verify(b"zip", "zz", &public).is_err());
        assert!(verify(b"zip", &"ab".repeat(64), &public).is_err());
    }

    #[test]
    fn empty_key() {
        let (sk, _) = keys(1);
        assert!(verify(b"zip", &hex(&sk.sign(b"zip").to_bytes()), "").is_err());
    }
}
