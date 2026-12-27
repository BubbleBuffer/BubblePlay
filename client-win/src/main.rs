//! BubblePlay developer tool: the key and PC stores, and development sessions
//! (`docs/architecture/windows-client.md`). The Windows app itself is in `app/`.

#![windows_subsystem = "windows"]

use bubbleplay_client::{media, session, store};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if store::cli::is_subcommand(&args) {
        // `key ...` / `pcs ...`: print to the console the command was started from.
        store::console::attach();
        if let Err(error) = store::cli::run(&args) {
            eprintln!("BubblePlay: {error:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(dev) = session::DevOptions::from_args(std::env::args().skip(1))? {
        if let Err(error) = session::run_dev(dev) {
            if let Some(capability) = error.downcast_ref::<media::NoHardwareVideoDecoder>() {
                eprintln!("BubblePlay: {capability}");
            } else {
                eprintln!(
                    "BubblePlay: {}",
                    error.to_string().replace(['\r', '\n'], " ")
                );
            }
            std::process::exit(1);
        }
        return Ok(());
    }
    anyhow::bail!(
        "expected `key`, `pcs` or a development flag (docs/architecture/windows-client.md)"
    )
}
