//! Makes the update signing key pair and signs release zips with it.
//!
//! ```text
//! cargo run --example sign_release -- keygen
//! UPDATE_SIGNING_KEY=<private hex> cargo run --example sign_release -- sign dist/purr-0.2.0-macos-universal.zip
//! ```
//!
//! `sign` writes `<zip>.sig`: the 64-byte ed25519 signature of the whole zip, as 128 hex characters.

use ed25519_dalek::{Signer, SigningKey};
use std::env;
use std::fs;
use std::io::Read;
use std::process::ExitCode;

const USAGE: &str = "usage:
  sign_release keygen
  UPDATE_SIGNING_KEY=<hex> sign_release sign <zip>";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen"] => keygen(),
        ["sign", zip] => sign(zip),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn keygen() -> Result<(), String> {
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom")
        .and_then(|mut urandom| urandom.read_exact(&mut seed))
        .map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    println!("private: {}", hex_encode(&seed));
    println!("public: {}", hex_encode(key.verifying_key().as_bytes()));
    println!();
    println!("Put the private key in the UPDATE_SIGNING_KEY secret of the repository.");
    println!("Put the public key in src/update/mod.rs as PUBLIC_KEY_HEX.");
    Ok(())
}

fn sign(zip: &str) -> Result<(), String> {
    let seed_hex = env::var("UPDATE_SIGNING_KEY").map_err(|_| "UPDATE_SIGNING_KEY is not set".to_string())?;
    let seed: [u8; 32] = hex_decode(seed_hex.trim())
        .and_then(|bytes| bytes.try_into().map_err(|_| "expected 32 bytes".to_string()))
        .map_err(|e| format!("bad UPDATE_SIGNING_KEY: {e}"))?;
    let data = fs::read(zip).map_err(|e| format!("cannot read {zip}: {e}"))?;
    let signature = SigningKey::from_bytes(&seed).sign(&data);
    let sig_path = format!("{zip}.sig");
    fs::write(&sig_path, format!("{}\n", hex_encode(&signature.to_bytes()))).map_err(|e| format!("cannot write {sig_path}: {e}"))?;
    println!("wrote {sig_path}");
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return Err("odd number of hex digits".to_string());
    }
    digits
        .chunks(2)
        .map(|pair| {
            let pair = std::str::from_utf8(pair).map_err(|_| "not hex".to_string())?;
            u8::from_str_radix(pair, 16).map_err(|_| format!("not hex: {pair}"))
        })
        .collect()
}
