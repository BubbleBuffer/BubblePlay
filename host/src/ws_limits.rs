//! Read limits for the host's relay WebSockets.

use std::net::TcpStream;

use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::client::Response;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::WebSocket;

/// Bound relay reads before protocol decoding or reassembly can allocate an oversized message.
/// Leaves room for the 8 MiB media payload and wire headers; the smaller per-protocol limits
/// still apply after the socket read.
pub fn config() -> WebSocketConfig {
    const MAX_BYTES: usize = 9 * 1024 * 1024;
    WebSocketConfig::default()
        .max_message_size(Some(MAX_BYTES))
        .max_frame_size(Some(MAX_BYTES))
}

/// `tungstenite::connect` with the read limits of [`config`].
pub fn connect(
    request: impl IntoClientRequest,
) -> tungstenite::Result<(WebSocket<MaybeTlsStream<TcpStream>>, Response)> {
    tungstenite::client::connect_with_config(request, Some(config()), 3)
}
