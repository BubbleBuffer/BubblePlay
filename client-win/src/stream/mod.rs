//! The streaming session core shared by the egui client and the Flutter app: ordered decode,
//! the input capture adapter and the session statistics. Nothing here depends on a window
//! toolkit.

mod codec_pick;
pub mod control;
pub mod decode;
pub mod file_drop;
pub mod live_input;
pub mod order;
pub mod paste_image;
pub mod paste_text;
pub mod player;
mod presented;
mod session_view;
pub mod stats;
pub mod target;

pub use session_view::{approval_wait_secs, cursor_feed};
pub use stats::{SessionInputState, SessionStats};
