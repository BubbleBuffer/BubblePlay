// Puts the E2E test tone (host/src/audio/mod.rs: BUBBLEPLAY_TEST_AUDIO_TONE, feature test-hooks) into an older host source that does not
// have it, for the compatibility build of the alpha.4 host (the runner has no sound device). It does nothing when the tone is there.
// Usage: node add-test-tone.mjs <path to host/src/audio/mod.rs>
import fs from 'node:fs';
const file = process.argv[2];
let src = fs.readFileSync(file, 'utf8');
if (src.includes('BUBBLEPLAY_TEST_AUDIO_TONE')) { console.log('the test tone is already there'); process.exit(0); }
const eol = src.includes('\r\n') ? '\r\n' : '\n';
const anchor = /^( {4}let mut device: Option<Device> = None;)\r?\n( {4}let mut device_warn = WarnOnce::default\(\);)/m;
if (!anchor.test(src)) { console.error('anchor not found in ' + file); process.exit(1); }
const block = `    // E2E only (feature \`test-hooks\`): a 440 Hz tone replaces the loopback device, so a runner with no
    // sound device still sends audio through the real assembler, silence gate, Opus encoder, sink and sealing.
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("BUBBLEPLAY_TEST_AUDIO_TONE").is_some_and(|value| value == "1") {
        info!("test tone replaces the loopback capture");
        let mut phase = 0.0f32;
        let mut tone: Vec<[f32; 2]> = Vec::new();
        let mut next = Instant::now();
        while !stop.load(Ordering::Acquire) {
            tone.clear();
            for _ in 0..480 {
                let sample = 0.25 * (phase * std::f32::consts::TAU).sin();
                phase = (phase + 440.0 / 48_000.0).fract();
                tone.push([sample, sample]);
            }
            pipe.push_stereo(&tone, Instant::now());
            next += Duration::from_millis(10);
            thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        return;
    }
`.replace(/\n/g, eol);
src = src.replace(anchor, (m) => block + m);
fs.writeFileSync(file, src);
console.log('test tone added to ' + file);
