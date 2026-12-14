//! The process-level rustls crypto provider for every `wss://` connect.
//!
//! rustls 0.23 panics when it builds a client config and no provider is installed or
//! selectable. The provider is declared here (`ring`, in `Cargo.toml`) rather than left to
//! whatever another dependency enables, because the Flutter app's core builds this crate with
//! `default-features = false` and then has no other source of one.

use std::sync::Once;

use tokio::net::TcpStream;
use tokio_tungstenite::{connect_async_with_config, MaybeTlsStream, WebSocketStream};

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

/// `connect_async_with_config` with the provider installed first and TCP_NODELAY on (media
/// access units and small control messages must not wait for Nagle).
pub(crate) async fn connect(
    request: tokio_tungstenite::tungstenite::handshake::client::Request,
) -> Result<
    (
        WebSocketStream<MaybeTlsStream<TcpStream>>,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    ),
    tokio_tungstenite::tungstenite::Error,
> {
    ensure_provider();
    connect_async_with_config(request, None, true).await
}
