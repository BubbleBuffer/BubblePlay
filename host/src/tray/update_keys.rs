//! The public keys this build trusts for update manifests, as (key id, base64 of the 32-byte ed25519 public
//! key). At most two: the current one and, while a rotation is under way, the next one. release.yml checks that
//! the release environment's key id and public key appear here before it signs anything.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use bp_update::TrustedKey;

const KEYS: &[(&str, &str)] = &[(
    "release-2026-12",
    "0DMrNiO41OwNUax1BQ6u+EWPv+CPGERRFTE0KZvK1+c=",
)];

/// The keys that decode; an entry that does not is dropped, so a typo here cannot trust a wrong key.
pub fn trusted_keys() -> Vec<TrustedKey> {
    KEYS.iter()
        .filter_map(|(id, text)| {
            let public: [u8; 32] = STANDARD.decode(text).ok()?.try_into().ok()?;
            Some(TrustedKey { id, public })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_key_decodes_and_there_are_at_most_two() {
        assert!(!KEYS.is_empty() && KEYS.len() <= 2);
        assert_eq!(trusted_keys().len(), KEYS.len());
    }
}
