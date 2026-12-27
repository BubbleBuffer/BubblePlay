//! Development sessions of the `bubbleplay-client` tool: headless streaming, device probes, the
//! input qualification window and pairing from the command line. No app window.

mod audio_dev;
mod headless;
pub(crate) mod input_dev;
mod metrics;
mod options;
#[cfg(test)]
mod relay_e2e_tests;
#[cfg(test)]
#[path = "../../tests/support/relay_pc.rs"]
mod relay_pc;

use crate::stream::decode;
pub use options::DevOptions;

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::Instant,
};

use crate::net::{self, NetConfig, ViewerAuth};
use anyhow::{bail, Context, Result};

#[derive(Default)]
struct Diagnostics {
    errors: Vec<String>,
    resets: Vec<serde_json::Value>,
}

impl Diagnostics {
    fn error(&mut self, error: String) {
        if self.errors.len() < 16 {
            self.errors.push(error);
        }
    }
    fn reset(&mut self, epoch: u64, reason: &str, at: Instant, started: Instant) {
        if self.resets.len() < 64 {
            self.resets.push(serde_json::json!({"local_epoch":epoch,"reason":reason,"at_ms":at.duration_since(started).as_secs_f64()*1000.0}));
        }
    }
}

/// All threads are joined, including on startup errors.
struct Running {
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<Result<()>>>,
    diagnostics: Arc<Mutex<Diagnostics>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for handle in self.handles.drain(..) {
            let error = match handle.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("worker failed: {error:#}")),
                Err(_) => Some("session worker panicked".into()),
            };
            if let Some(error) = error {
                self.diagnostics.lock().unwrap().error(error);
            }
        }
    }
}

pub fn run_dev(options: DevOptions) -> Result<()> {
    if let Some(code) = &options.pair {
        return pair_dev(&options, code);
    }
    let result = if options.audio_only || options.audio_render_test || options.decoder_probe {
        audio_dev::run(&options)
    } else if options.headless {
        headless::run(options.clone())
    } else if options.input_only {
        input_dev::run(options.clone())
    } else {
        bail!("choose --dev-headless, --dev-audio-only or --dev-input-only; to watch a PC, use the BubblePlay app");
    };
    finish_dev(&options, result)
}

/// The viewer key is opened (and its passphrase asked) once, before any network
/// or device work. A key that cannot be unlocked means no connection.
fn viewer_auth(options: &DevOptions) -> Result<ViewerAuth> {
    let identity = crate::store::key::open_identity(options.key.as_deref())?;
    let store = crate::store::pcs::PcStore::default_location()?;
    viewer_auth_in(options, identity, &store)
}

/// The viewer auth for `identity`, trusting the PCs pinned in `store`.
pub(crate) fn viewer_auth_in(
    options: &DevOptions,
    identity: bp_device_key::DeviceIdentity,
    store: &crate::store::pcs::PcStore,
) -> Result<ViewerAuth> {
    Ok(ViewerAuth::new(identity, options.pc).with_paired(store.pinned()?))
}

/// `--pair <code> --pc <id> --dev-relay <origin>`: pair with the PC, print the number to
/// compare once both proofs verify, and pin the PC in pcs.json on `pair-done`. A denied or
/// failed pairing stores nothing and exits non-zero.
fn pair_dev(options: &DevOptions, code: &str) -> Result<()> {
    crate::store::console::attach();
    let store = crate::store::pcs::PcStore::default_location()?;
    let identity = crate::store::key::open_identity(options.key.as_deref())?;
    let entry = pair_into(options, code, identity, &store, &mut |line: &str| {
        println!("{line}")
    })?;
    println!("Paired with {} ({})", entry.id, store.path().display());
    Ok(())
}

/// The `--pair` flow after the key and store are open: pair over `options.url`, write
/// the number to compare and "Confirm on the PC" to `out`, and pin the PC in `store`.
pub(crate) fn pair_into(
    options: &DevOptions,
    code: &str,
    identity: bp_device_key::DeviceIdentity,
    store: &crate::store::pcs::PcStore,
    out: &mut dyn FnMut(&str),
) -> Result<crate::store::pcs::PcEntry> {
    let config = NetConfig::new(
        options.url.clone(),
        net::Codec::H264,
        ViewerAuth::new(identity, options.pc),
    );
    let code = net::phase2::parse_code(code).map_err(anyhow::Error::msg)?;
    let (id, public) = net::pair(&config, code, &mut |number: &str| {
        out(number);
        out("Confirm on the PC");
    })?;
    let relay = options.relay_origin.as_deref().unwrap_or_default();
    store.pin(&id, &public, relay)
}

fn finish_dev(options: &DevOptions, result: Result<()>) -> Result<()> {
    if let Err(error) = &result {
        // Headless sessions have already written their full report with error_kind.
        if let Some(capability) = error
            .downcast_ref::<crate::media::NoHardwareVideoDecoder>()
            .filter(|_| !options.headless)
        {
            let failure = serde_json::json!({
                "pass": false, "error_kind": "no_hardware_video_decoder",
                "errors": [capability.to_string()], "headless": options.decoder_probe,
                "audio": crate::audio::AudioStats::default(),
            });
            write_dev_report(options, &failure)?;
        }
    }
    result
}

fn write_dev_report(options: &DevOptions, document: &serde_json::Value) -> Result<()> {
    let text = serde_json::to_string_pretty(document)?;
    for path in [&options.stats_path, &options.stats_out_path]
        .into_iter()
        .flatten()
    {
        std::fs::write(path, format!("{text}\n"))
            .with_context(|| format!("write {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use crate::media::Codec;

    #[test]
    fn no_hardware_failure_remains_typed_and_writes_stats_without_a_window() {
        let path = std::env::temp_dir().join(format!(
            "bubbleplay-no-hardware-{}.json",
            std::process::id()
        ));
        let options = DevOptions::from_args([
            "--dev-decoder-probe".to_string(),
            "--stats-out".to_string(),
            path.to_string_lossy().into_owned(),
        ])
        .unwrap()
        .unwrap();
        let error = crate::media::NoHardwareVideoDecoder {
            codec: Codec::H264,
            reason: "test adapter has no ID3D11VideoDevice",
        };
        let result = finish_dev(
            &options,
            Err(anyhow::Error::new(error).context("capability probe")),
        );
        assert!(result
            .unwrap_err()
            .is::<crate::media::NoHardwareVideoDecoder>());
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(document["pass"], false);
        assert_eq!(document["headless"], true);
        assert_eq!(document["error_kind"], "no_hardware_video_decoder");
        let message = document["errors"][0].as_str().unwrap();
        assert!(message.starts_with("no hardware video decoder (H.264)"));
        assert!(!message.contains(['\n', '\r']));
    }
}
