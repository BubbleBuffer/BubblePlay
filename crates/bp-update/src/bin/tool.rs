//! Release tooling for update manifests: `keygen`, `sign` and `verify`. Used by scripts/new-update-key.ps1 and the
//! release workflow. The signing key is read from the BP_UPDATE_SIGNING_KEY environment variable (base64 of the
//! 32-byte seed), never from the command line, and signing fails when it is missing.

use std::io::Write;
use std::process::ExitCode;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use bp_update::{open_envelope, sign_envelope, verify_installer, TrustedKey};
use ed25519_dalek::SigningKey;
use sha2::{Digest, Sha256};

const KEY_ENV: &str = "BP_UPDATE_SIGNING_KEY";

fn option(args: &[String], name: &str) -> Result<String, String> {
    let at = args
        .iter()
        .position(|a| a == name)
        .ok_or_else(|| format!("missing {name}"))?;
    args.get(at + 1)
        .cloned()
        .ok_or_else(|| format!("{name} needs a value"))
}

fn key32(text: &str, what: &str) -> Result<[u8; 32], String> {
    let bytes = STANDARD
        .decode(text.trim())
        .map_err(|_| format!("{what} is not base64"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{what} must be 32 bytes"))
}

fn keygen(args: &[String]) -> Result<(), String> {
    let path = option(args, "--out")?;
    let mut seed = [0u8; 32];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut seed);
    let signing = SigningKey::from_bytes(&seed);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("cannot create {path}: {e}"))?;
    file.write_all(STANDARD.encode(seed).as_bytes())
        .map_err(|e| e.to_string())?;
    println!(
        "public-key-base64={}",
        STANDARD.encode(signing.verifying_key().to_bytes())
    );
    Ok(())
}

fn sign(args: &[String]) -> Result<(), String> {
    let seed = key32(
        &std::env::var(KEY_ENV).map_err(|_| format!("{KEY_ENV} is not set: refusing to sign"))?,
        "signing key",
    )?;
    let installer = option(args, "--installer")?;
    let bytes = std::fs::read(&installer).map_err(|e| format!("cannot read {installer}: {e}"))?;
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let signing = SigningKey::from_bytes(&seed);
    let envelope = sign_envelope(
        &option(args, "--key-id")?,
        &signing,
        &option(args, "--version")?,
        bytes.len() as u64,
        &hash,
        &option(args, "--published")?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(option(args, "--out")?, envelope).map_err(|e| e.to_string())
}

fn verify(args: &[String]) -> Result<(), String> {
    let public = key32(&option(args, "--public-key")?, "public key")?;
    let id: &'static str = Box::leak(option(args, "--key-id")?.into_boxed_str());
    let bytes = std::fs::read(option(args, "--manifest")?).map_err(|e| e.to_string())?;
    let manifest =
        open_envelope(&bytes, &[TrustedKey { id, public }]).map_err(|e| e.to_string())?;
    if let Ok(path) = option(args, "--installer") {
        verify_installer(
            std::fs::File::open(&path).map_err(|e| e.to_string())?,
            &manifest,
        )
        .map_err(|e| e.to_string())?;
    }
    println!("manifest ok: version {}", manifest.version.as_str());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(&args),
        Some("sign") => sign(&args),
        Some("verify") => verify(&args),
        _ => Err("usage: bp-update-tool keygen|sign|verify ...".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}
