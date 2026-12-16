//! Preparing an upload: the name and time sent to the PC, and hashing the picked files.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use super::dest::Dest;
use super::hash::Sha256;
use super::upload::UpJob;
use super::{wire, Seed};

/// What the hashing thread found out about a pick.
pub(crate) struct Prepared {
    pub(super) batch: String,
    pub(super) dest: Dest,
    pub(super) jobs: Vec<UpJob>,
    pub(super) failed: Vec<(u64, &'static str)>,
}

/// The name sent to the PC: the file's own name, no control characters, within the wire limit.
pub(super) fn upload_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let mut name: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|ch| !ch.is_control())
        .collect();
    while name.len() > 1024 {
        name.pop();
    }
    if name.trim().is_empty() {
        "file".to_owned()
    } else {
        name
    }
}

pub(super) fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

fn hash_file(path: &Path, size: u64) -> Result<[u8; 32], &'static str> {
    let mut file = File::open(path).map_err(|_| "unreadable")?;
    let mut hasher = Sha256::new().map_err(|_| "unreadable")?;
    let mut buffer = vec![0u8; wire::MAX_CHUNK];
    let mut total = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(|_| "unreadable")?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if !hasher.update(&buffer[..read]) {
            return Err("unreadable");
        }
    }
    if total != size {
        return Err("size-mismatch");
    }
    hasher.finish().ok_or("unreadable")
}

pub(super) fn prepare(seeds: Vec<Seed>, dest: Dest) -> Prepared {
    let batch = wire::hex(&rand::random::<[u8; 16]>());
    let mut jobs = Vec::new();
    let mut failed = Vec::new();
    for seed in seeds {
        match hash_file(&seed.path, seed.size) {
            Ok(sha256) => jobs.push(UpJob {
                row: seed.row,
                path: seed.path,
                name: seed.name,
                size: seed.size,
                mime: String::new(),
                mtime_ms: seed.mtime_ms,
                sha256,
                batch: batch.clone(),
                index: 0,
            }),
            Err(code) => failed.push((seed.row, code)),
        }
    }
    Prepared {
        batch,
        dest,
        jobs,
        failed,
    }
}

/// Read until the buffer is full or the file ends; the number of bytes read.
pub(super) fn read_full(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}
