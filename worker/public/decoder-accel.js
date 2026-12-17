// Hardware-first decoder configuration with one software retry, shared by the live video paths
// (wss-pipeline.js, receiver.js, latency-worker.js). A browser without a usable hardware decoder
// reports it through isConfigSupported or an error before the first decoded frame; the viewer then
// configures once with "no-preference" and asks for a keyframe. HEVC is never retried in software:
// its fallback is the H.264 switch.

const HARDWARE = "prefer-hardware";
const SOFTWARE = "no-preference";
const HEVC_CODEC = /^(hev1|hvc1)\./;

export function createDecoderAccel() {
  return { mode: HARDWARE, decoded: false, probed: false };
}

/** The decoder config for the current mode. */
export function decoderConfig(accel, config) {
  return { ...config, hardwareAcceleration: accel.mode };
}

/** A frame came out: the hardware decoder works, so later errors are real errors. */
export function noteDecoded(accel) {
  accel.decoded = true;
}

/** True once per session when a failure of `codec` should be retried in software; the caller resets the decoder and requests a keyframe. */
export function fallBackToSoftware(accel, codec) {
  if (accel.mode === SOFTWARE || accel.decoded || HEVC_CODEC.test(codec ?? "")) return false;
  accel.mode = SOFTWARE;
  return true;
}

/** Ask once whether the hardware config is supported; "no" calls onFallback (the same reset as an early decoder error). */
export function probeHardware(accel, config, isConfigSupported, onFallback) {
  if (accel.probed || typeof isConfigSupported !== "function") return;
  accel.probed = true;
  Promise.resolve()
    .then(() => isConfigSupported(decoderConfig(accel, config)))
    .then(result => { if (result?.supported === false && fallBackToSoftware(accel, config.codec)) onFallback(); }, () => {});
}

export const hardwareConfigSupported = () => (typeof VideoDecoder === "function" && typeof VideoDecoder.isConfigSupported === "function"
  ? config => VideoDecoder.isConfigSupported(config) : null);
