//! Shared host runtime. Binaries use these modules instead of recompiling them.
pub mod access_prompt;
pub mod activity;
pub mod admin_agent;
pub mod admin_mode;
pub mod audio;
pub mod benchmark;
pub mod capture;
pub mod capture_wait;
pub mod client_logs;
pub mod clipboard;
mod clipboard_assembly;
mod clipboard_backend;
pub mod clipboard_image;
pub mod clipboard_recency;
mod clipboard_worker;
pub mod content_class;
pub(crate) mod deadline_pipe;
pub mod desktop_session;
pub mod device_key;
pub mod devices_pipe;
pub mod devices_ui_api;
pub mod devices_window;
pub mod dialog_monitor;
pub mod dk_host;
pub mod dk_session;
pub mod dpapi;
pub mod drop_binding;
pub mod edge_drop;
pub mod encode;
pub(crate) mod encoder_reconfigure;
pub mod feedback_roi;
pub mod feedback_store;
pub mod file_auth;
pub mod file_control;
pub mod file_hash;
pub mod file_service;
pub mod file_transfer;
pub mod follow_window;
pub mod frame_damage;
pub mod gpu_gate;
pub mod hevc_tiles;
pub mod hybrid;
mod idle_grab;
pub mod input;
pub mod input_diagnostics;
pub mod input_stall;
pub mod install_guard;
pub mod instance_lock;
pub mod link_capacity;
pub mod log_upload;
pub mod logging;
pub mod mf_color;
pub mod mf_encode;
pub mod monitor_preview_capture;
pub mod monitor_previews;
pub mod native_file_drop;
pub mod quality;
pub mod reconstruction_feedback;
pub mod relay_url;
pub mod rtc;
pub mod scale;
pub mod scroll_detect;
pub mod secure_helper;
pub mod signaling;
pub mod stats_window;
pub mod stun;
pub mod temporal_diff;
pub(crate) mod test_hooks;
pub(crate) mod test_input_sink;
pub mod tile_hash;
pub mod tile_quality;
pub mod tile_schedule;
pub mod transport;
pub mod trusted_devices;
pub mod vdd;
pub mod video_encoder;
pub mod window_list;
pub mod window_list_capture;
pub mod window_list_service;
pub mod ws_limits;
pub mod wss_media;
pub mod wss_v4;

/// Tests that install a scoped tracing subscriber and assert on what it saw take this lock:
/// the callsite interest cache is process-wide, so two of them running at once can leave a
/// callsite cached as disabled for the other.
#[cfg(test)]
pub(crate) mod test_tracing {
    use std::sync::{Mutex, MutexGuard};

    static SERIAL: Mutex<()> = Mutex::new(());

    pub fn serial() -> MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod input_contract_tests;
