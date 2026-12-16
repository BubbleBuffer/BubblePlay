//! Every way an update can be refused, and the accepted baseline each refusal is measured against.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use bp_update::*;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

type Check = Result<(), Box<dyn std::error::Error>>;

const INSTALLER: &[u8] = b"synthetic installer bytes";

fn signing(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn trusted(id: &'static str, seed: u8) -> TrustedKey {
    TrustedKey {
        id,
        public: signing(seed).verifying_key().to_bytes(),
    }
}

fn keys() -> [TrustedKey; 2] {
    [trusted("k1", 1), trusted("k2", 2)]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn good_sha() -> String {
    hex(&Sha256::digest(INSTALLER))
}

fn good_manifest(version: &str) -> Result<Vec<u8>, Refusal> {
    sign_envelope(
        "k1",
        &signing(1),
        version,
        INSTALLER.len() as u64,
        &good_sha(),
        "2026-12-15",
    )
}

fn open_good(version: &str) -> Result<Manifest, Box<dyn std::error::Error>> {
    Ok(open_envelope(&good_manifest(version)?, &keys())?)
}

/// What the manifest was refused for, or `None` when it opened.
fn refusal(bytes: &[u8], trusted: &[TrustedKey]) -> Option<Refusal> {
    open_envelope(bytes, trusted).err()
}

/// A signed envelope around an arbitrary payload, to reach the checks behind the signature.
fn craft(key_id: &str, key: &SigningKey, payload: &str) -> Result<Vec<u8>, serde_json::Error> {
    let sig = key.sign(&signing_input(payload.as_bytes()));
    serde_json::to_vec(&serde_json::json!({
        "payload": STANDARD.encode(payload), "keyId": key_id, "sig": STANDARD.encode(sig.to_bytes())
    }))
}

fn payload(version: &str, file: &str, size: u64, sha: &str) -> String {
    serde_json::json!({
        "schema": "bubbleplay.update.v1", "version": version, "file": file,
        "size": size, "sha256": sha, "published": "2026-12-15"
    })
    .to_string()
}

#[test]
fn a_correctly_signed_manifest_opens_with_either_key_and_no_other() -> Check {
    let manifest = open_good("0.2.0")?;
    assert_eq!(manifest.version.as_str(), "0.2.0");
    assert_eq!(manifest.file, "BubblePlay-Setup-0.2.0.exe");
    // Rotation: a build that carries both keys accepts a manifest signed with the second.
    let size = INSTALLER.len() as u64;
    let second = sign_envelope("k2", &signing(2), "0.2.0", size, &good_sha(), "x")?;
    assert_eq!(refusal(&second, &keys()), None);
    // A build that still only has the first key refuses it.
    let first_only = [trusted("k1", 1)];
    assert!(matches!(
        refusal(&second, &first_only),
        Some(Refusal::UnknownKey(_))
    ));
    Ok(())
}

#[test]
fn signature_and_key_refusals() -> Check {
    let good = good_manifest("0.2.0")?;
    let mut tampered: serde_json::Value = serde_json::from_slice(&good)?;
    let swapped = payload("9.9.9", "BubblePlay-Setup-9.9.9.exe", 25, &good_sha());
    tampered["payload"] = STANDARD.encode(swapped).into();
    let body = payload("0.2.0", "BubblePlay-Setup-0.2.0.exe", 25, &good_sha());
    // A signature over the payload without the domain prefix is a signature for another purpose.
    let bare = signing(1).sign(body.as_bytes());
    let undomained = serde_json::to_vec(
        &serde_json::json!({ "payload": STANDARD.encode(&body), "keyId": "k1", "sig": STANDARD.encode(bare.to_bytes()) }),
    )?;
    let cases = [
        (
            "payload changed after signing",
            serde_json::to_vec(&tampered)?,
            Refusal::BadSignature,
        ),
        (
            "untrusted key under a trusted id",
            craft("k1", &signing(9), &body)?,
            Refusal::BadSignature,
        ),
        (
            "unknown key id",
            craft("evil", &signing(1), &body)?,
            Refusal::UnknownKey("evil".into()),
        ),
        ("no domain prefix", undomained, Refusal::BadSignature),
    ];
    for (name, bytes, expected) in cases {
        assert_eq!(refusal(&bytes, &keys()), Some(expected), "{name}");
    }
    // No keys compiled in: nothing verifies.
    assert!(matches!(refusal(&good, &[]), Some(Refusal::UnknownKey(_))));
    Ok(())
}

#[test]
fn malformed_envelopes_are_refused() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("not json", b"hello".to_vec()),
        (
            "missing signature",
            br#"{"payload":"e30=","keyId":"k1"}"#.to_vec(),
        ),
        (
            "signature not base64",
            br#"{"payload":"e30=","keyId":"k1","sig":"!!"}"#.to_vec(),
        ),
        (
            "signature wrong length",
            br#"{"payload":"e30=","keyId":"k1","sig":"AAAA"}"#.to_vec(),
        ),
        ("oversized", vec![b' '; MAX_ENVELOPE_BYTES + 1]),
    ];
    for (name, bytes) in cases {
        assert!(
            matches!(
                refusal(&bytes, &keys()),
                Some(Refusal::MalformedManifest(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn signed_but_unacceptable_payloads_are_refused() -> Check {
    let sha = good_sha();
    let ok_file = "BubblePlay-Setup-0.2.0.exe";
    let mut cases: Vec<(String, String)> = vec![
        (
            "other file name".into(),
            payload("0.2.0", "BubblePlay-Setup-0.2.1.exe", 25, &sha),
        ),
        (
            "path in file name".into(),
            payload("0.2.0", "..\\BubblePlay-Setup-0.2.0.exe", 25, &sha),
        ),
        ("zero size".into(), payload("0.2.0", ok_file, 0, &sha)),
        (
            "size over the cap".into(),
            payload("0.2.0", ok_file, MAX_INSTALLER_BYTES + 1, &sha),
        ),
        (
            "uppercase hash".into(),
            payload("0.2.0", ok_file, 25, &sha.to_uppercase()),
        ),
        (
            "short hash".into(),
            payload("0.2.0", ok_file, 25, &sha[..60]),
        ),
        (
            "non-hex hash".into(),
            payload("0.2.0", ok_file, 25, &"z".repeat(64)),
        ),
        (
            "other schema".into(),
            payload("0.2.0", ok_file, 25, &sha).replace("update.v1", "update.v2"),
        ),
    ];
    let long = "9".repeat(80);
    let versions = [
        "1.0",
        "01.0.0",
        "1.0.0+build",
        "v1.0.0",
        " 1.0.0",
        "1.0.0-",
        "1.0.0-01",
        "1.0.0-a..b",
        "-1.0.0",
        "1.0.0.0",
        "1.0.x",
        "",
        "1.0.0-\u{e9}",
        long.as_str(),
    ];
    for bad in versions {
        let file = format!("BubblePlay-Setup-{bad}.exe");
        cases.push((format!("version {bad:?}"), payload(bad, &file, 25, &sha)));
    }
    for (name, body) in cases {
        let signed = craft("k1", &signing(1), &body)?;
        assert!(
            refusal(&signed, &keys()).is_some(),
            "{name} must be refused"
        );
    }
    Ok(())
}

#[test]
fn only_strictly_newer_versions_are_updates() -> Check {
    let running = Version::parse("0.1.0-alpha.2")?;
    for offered in [
        "0.1.0-alpha.10",
        "0.1.0-beta.1",
        "0.1.0",
        "0.1.1",
        "1.0.0",
        "0.1.0-ci.1",
    ] {
        assert_eq!(
            check_newer(&running, &open_good(offered)?),
            Ok(()),
            "{offered} is newer"
        );
    }
    for offered in ["0.1.0-alpha.2", "0.1.0-alpha.1", "0.1.0-alpha", "0.0.9"] {
        let verdict = check_newer(&running, &open_good(offered)?);
        assert!(
            matches!(verdict, Err(Refusal::NotNewer { .. })),
            "{offered} must be refused"
        );
    }
    // The same version only passes the check Admin mode uses; an older one never does.
    let same = open_good("0.1.0-alpha.2")?;
    assert_eq!(check_not_older(&running, &same), Ok(()));
    assert_eq!(
        check_not_older(&running, &open_good("0.1.0-alpha.3")?),
        Ok(())
    );
    assert!(check_not_older(&running, &open_good("0.1.0-alpha.1")?).is_err());
    // Release ordering: pre-release before release, numeric parts numerically, numbers before text.
    let order = [
        "0.1.0-1",
        "0.1.0-alpha",
        "0.1.0-alpha.1",
        "0.1.0-alpha.2",
        "0.1.0-alpha.10",
        "0.1.0-beta",
        "0.1.0",
        "0.1.1",
        "0.2.0",
        "1.0.0",
    ];
    for pair in order.windows(2) {
        assert!(
            Version::parse(pair[0])? < Version::parse(pair[1])?,
            "{} < {}",
            pair[0],
            pair[1]
        );
    }
    Ok(())
}

#[test]
fn download_addresses_stay_on_github_over_https() -> Check {
    let allowed = [
        "https://github.com/BubbleBuffer/BubblePlay/releases/download/v0.2.0/BubblePlay-Setup-0.2.0.exe",
        "https://objects.githubusercontent.com/github-production-release-asset/abc?x=1",
        "https://release-assets.githubusercontent.com/x/y",
        "https://github-releases.githubusercontent.com/x",
        "https://GitHub.com/x",
        MANIFEST_URL,
    ];
    for ok in allowed {
        assert_eq!(check_url(ok), Ok(()), "{ok}");
    }
    let refused = [
        "http://github.com/x",
        "ftp://github.com/x",
        "https://evil.com/x",
        "https://github.com.evil.com/x",
        "https://evilgithub.com/x",
        "https://raw.githubusercontent.com/x",
        "https://github.com@evil.com/x",
        "https://evil.com@github.com/x",
        "https://github.com:8443/x",
        "https://github.com\\@evil.com/x",
        "https://github.com/x#frag",
        "https://github.com/a b",
        "https://github.com/\u{e9}",
        "https://",
        "//github.com/x",
        "",
    ];
    for bad in refused {
        assert!(
            matches!(check_url(bad), Err(Refusal::BadUrl(_))),
            "{bad:?} must be refused"
        );
    }
    let url = installer_url(&open_good("0.2.0")?);
    assert_eq!(
        url,
        "https://github.com/BubbleBuffer/BubblePlay/releases/download/v0.2.0/BubblePlay-Setup-0.2.0.exe"
    );
    assert_eq!(check_url(&url), Ok(()));
    Ok(())
}

#[test]
fn the_file_about_to_run_must_match_size_and_hash() -> Check {
    let manifest = open_good("0.2.0")?;
    assert_eq!(verify_installer(INSTALLER, &manifest), Ok(()));
    let mut flipped = INSTALLER.to_vec();
    flipped[3] ^= 1;
    assert_eq!(
        verify_installer(&flipped[..], &manifest),
        Err(Refusal::HashMismatch)
    );
    let short = verify_installer(&INSTALLER[..24], &manifest);
    assert!(matches!(
        short,
        Err(Refusal::SizeMismatch { actual: 24, .. })
    ));
    let mut longer = INSTALLER.to_vec();
    longer.push(0);
    let long = verify_installer(&longer[..], &manifest);
    assert!(matches!(
        long,
        Err(Refusal::SizeMismatch { actual: 26, .. })
    ));
    // An endless stream is cut off one byte past the size.
    let endless = verify_installer(std::io::repeat(7), &manifest);
    assert!(matches!(
        endless,
        Err(Refusal::SizeMismatch { actual: 26, .. })
    ));
    Ok(())
}

#[test]
fn redirects_are_followed_only_to_checked_addresses() -> Check {
    let from =
        "https://github.com/BubbleBuffer/BubblePlay/releases/latest/download/update-manifest.json";
    let head = |status: &str, location: Option<&str>| {
        let mut text = format!("HTTP/2 {status}\r\ncontent-type: text/html\r\n");
        if let Some(location) = location {
            text.push_str(&format!("Location: {location}\r\n"));
        }
        text.push_str("\r\n");
        text
    };
    assert_eq!(next_hop(from, &head("200", None)), Ok(Hop::Done));
    let to = "https://objects.githubusercontent.com/x?y=1";
    for status in ["301", "302", "303", "307", "308"] {
        assert_eq!(
            next_hop(from, &head(status, Some(to))),
            Ok(Hop::Redirect(to.to_string())),
            "{status}"
        );
    }
    // A path-only Location stays on the same host; a proxy's earlier head is ignored.
    let relative = format!(
        "HTTP/1.1 200 Connection established\r\n\r\n{}",
        head("302", Some("/x/y"))
    );
    assert_eq!(
        next_hop(from, &relative),
        Ok(Hop::Redirect("https://github.com/x/y".to_string()))
    );
    for bad in [
        "http://github.com/x",
        "https://evil.com/x",
        "https://github.com.evil.com/x",
        "//evil.com/x",
        "ftp://github.com/x",
    ] {
        assert!(
            matches!(
                next_hop(from, &head("302", Some(bad))),
                Err(Refusal::BadUrl(_))
            ),
            "{bad}"
        );
    }
    assert_eq!(
        next_hop(from, &head("302", None)),
        Err(Refusal::HttpStatus(302))
    );
    assert_eq!(
        next_hop(from, &head("404", None)),
        Err(Refusal::HttpStatus(404))
    );
    assert_eq!(
        next_hop(from, &head("500", None)),
        Err(Refusal::HttpStatus(500))
    );
    assert_eq!(next_hop(from, ""), Err(Refusal::HttpStatus(0)));
    assert_eq!(next_hop(from, "garbage"), Err(Refusal::HttpStatus(0)));
    Ok(())
}
