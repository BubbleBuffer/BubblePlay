//! BubblePlay Windows client core.
//!
//! The network, media, audio, input and key/PC-store code, and the `model` boundary
//! (`Backend`, `AppState`, `Action`). The Flutter app links it through `app/rust`. `session`
//! holds the development sessions of the `bubbleplay-client` tool (`main.rs`).

pub mod audio;
pub mod input;
pub mod media;
pub mod model;
pub mod net;
pub mod session;
pub mod store;
pub mod stream;
pub mod surface;
