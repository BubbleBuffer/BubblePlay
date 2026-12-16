//! Cost of sealing WSS media end to end with the crate's AES-256-GCM (host seals, Windows client
//! opens): microseconds per video frame, audio packet and file chunk, plus one HKDF-SHA-256
//! stream-key derivation. Measures only; nothing here is protocol code.
//!
//! `cargo run --release --features phase2 --example media_seal_bench`

use std::time::Instant;

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;

const KIB: usize = 1024;
const SIZES: &[(&str, usize)] = &[
    ("audio opus 20 ms", 240),
    ("file chunk", 64 * KIB),
    ("delta 1080p60 (24 Mbps avg)", 50 * KIB),
    ("delta 1080p30 (24 Mbps avg)", 100 * KIB),
    ("keyframe 1080p", 400 * KIB),
    ("keyframe large", 1024 * KIB),
];

fn nonce(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&counter.to_be_bytes());
    n
}

fn stats(mut us: Vec<f64>) -> (f64, f64, f64) {
    us.sort_by(|a, b| a.total_cmp(b));
    let mean = us.iter().sum::<f64>() / us.len() as f64;
    let p95 = us[(us.len() * 95 / 100).min(us.len() - 1)];
    (mean, p95, us[us.len() - 1])
}

fn main() {
    let cipher = Aes256Gcm::new(&[7u8; 32].into());
    let aad = [0u8; 28];
    println!(
        "aes ni: {}, pclmulqdq: {}",
        cfg!(target_arch = "x86_64") && std::arch::is_x86_feature_detected!("aes"),
        cfg!(target_arch = "x86_64") && std::arch::is_x86_feature_detected!("pclmulqdq")
    );
    println!("case | bytes | seal mean us | seal p95 us | open mean us | open p95 us | open max us | MB/s");
    for &(name, bytes) in SIZES {
        let iterations = if bytes > 200 * KIB { 300 } else { 2000 };
        let plain: Vec<u8> = (0..bytes).map(|i| (i * 31 + 7) as u8).collect();
        let mut seal = Vec::with_capacity(iterations);
        let mut open = Vec::with_capacity(iterations);
        for i in 0..iterations + 50 {
            let n = nonce(i as u64);
            let mut buf = Vec::with_capacity(bytes + 16);
            buf.extend_from_slice(&plain);
            let t = Instant::now();
            let done = cipher.encrypt_in_place(Nonce::from_slice(&n), &aad, &mut buf);
            assert!(done.is_ok());
            let s = t.elapsed().as_secs_f64() * 1e6;
            let t = Instant::now();
            let done = cipher.decrypt_in_place(Nonce::from_slice(&n), &aad, &mut buf);
            assert!(done.is_ok());
            let o = t.elapsed().as_secs_f64() * 1e6;
            assert_eq!(buf, plain);
            if i >= 50 {
                seal.push(s);
                open.push(o);
            }
        }
        let (sm, sp, _) = stats(seal);
        let (om, op, ox) = stats(open);
        println!(
            "{name} | {bytes} | {sm:.1} | {sp:.1} | {om:.1} | {op:.1} | {ox:.1} | {:.0}",
            bytes as f64 / om
        );
    }
    let mut us = Vec::new();
    for i in 0..2000u32 {
        let t = Instant::now();
        let hk = Hkdf::<Sha256>::new(Some(&i.to_be_bytes()), &[9u8; 32]);
        let mut key = [0u8; 32];
        let done = hk.expand(b"bubbleplay-media-v1 video pc-to-viewer", &mut key);
        assert!(done.is_ok());
        let c = Aes256Gcm::new(&key.into());
        std::hint::black_box(&c);
        us.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let (m, p, _) = stats(us);
    println!("stream key (HKDF + AES key schedule) | 32 | {m:.1} | {p:.1} | - | - | - | -");
}
