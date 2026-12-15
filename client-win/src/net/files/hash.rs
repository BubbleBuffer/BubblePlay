//! Streaming SHA-256 through Windows CNG, as `host/src/file_hash.rs` (no extra crate). Other
//! platforms have no CNG: there `new` fails and no transfer starts.

#[cfg(windows)]
mod cng {
    use windows::Win32::Security::Cryptography::{
        BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCRYPT_HASH_HANDLE,
        BCRYPT_SHA256_ALG_HANDLE,
    };

    pub(crate) struct Sha256 {
        handle: BCRYPT_HASH_HANDLE,
    }

    // The CNG hash object is only used from one thread at a time.
    unsafe impl Send for Sha256 {}

    impl Sha256 {
        pub(crate) fn new() -> Result<Self, String> {
            let mut handle = BCRYPT_HASH_HANDLE::default();
            let status =
                unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) };
            if status.is_err() {
                return Err(format!("BCryptCreateHash failed: {:#x}", status.0));
            }
            Ok(Self { handle })
        }

        /// False when CNG refused the data (the hash can no longer be trusted).
        pub(crate) fn update(&mut self, data: &[u8]) -> bool {
            unsafe { BCryptHashData(self.handle, data, 0) }.is_ok()
        }

        pub(crate) fn finish(self) -> Option<[u8; 32]> {
            let mut out = [0u8; 32];
            unsafe { BCryptFinishHash(self.handle, &mut out, 0) }
                .is_ok()
                .then_some(out)
        }
    }

    impl Drop for Sha256 {
        fn drop(&mut self) {
            // Nothing to do when destroying fails: the handle is gone with the process anyway.
            let status = unsafe { BCryptDestroyHash(self.handle) };
            drop(status);
        }
    }
}

#[cfg(windows)]
pub(crate) use cng::Sha256;

#[cfg(not(windows))]
pub(crate) struct Sha256;

#[cfg(not(windows))]
impl Sha256 {
    pub(crate) fn new() -> Result<Self, String> {
        Err("SHA-256 needs Windows CNG".into())
    }

    pub(crate) fn update(&mut self, _: &[u8]) -> bool {
        false
    }

    pub(crate) fn finish(self) -> Option<[u8; 32]> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn known_vectors() {
        let hex =
            |bytes: [u8; 32]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
        let empty = Sha256::new().unwrap().finish().unwrap();
        assert_eq!(
            hex(empty),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut hasher = Sha256::new().unwrap();
        assert!(hasher.update(b"hel") && hasher.update(b"lo"));
        assert_eq!(
            hex(hasher.finish().unwrap()),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }
}
