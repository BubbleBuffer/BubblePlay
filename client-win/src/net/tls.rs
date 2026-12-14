//! The process-level rustls crypto provider for every `wss://` connect.
//!
//! rustls 0.23 panics when it builds a client config and no provider is installed or
//! selectable. The provider is declared here (`ring`, in `Cargo.toml`) rather than left to
//! whatever another dependency enables, because the Flutter app's core builds this crate with
//! `default-features = false` and then has no other source of one.

use std::sync::Once;

static INSTALL: Once = Once::new();

/// Installs the `ring` provider as the process default, once. A provider that is already
/// installed (by the host application) stays in place.
pub(crate) fn ensure_provider() {
    INSTALL.call_once(|| {
        drop(rustls::crypto::ring::default_provider().install_default());
    });
}

/// Installs the provider, for callers outside this crate that connect without going through
/// [`crate::net::run`] or [`crate::net::pair`] (and for tests of the app's feature set).
pub fn init_tls() {
    ensure_provider();
}
