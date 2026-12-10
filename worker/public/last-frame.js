// The last picture of the stream, kept on screen while the media path is rebuilt.
// Tearing a media path down removes or replaces the surface that shows the picture (the native
// <video>, a canvas handed to a worker), which would leave black until the next frame. Before that
// happens `keep` copies the surface into a plain canvas layer over the stage; the first frame of
// the new path (`notePresented`) or a deliberate end of the session (`drop`) removes it.
// `live` says whether the surface being torn down holds a real frame: a second teardown before
// the new path presented anything must not replace the kept picture with a blank one.

const LAYER_CLASS = "frozen-frame";

// env: createCanvas() -> a canvas, mount(layer) puts it over the stage, unmount(layer) removes it.
export function createLastFrame(env) {
  let layer = null;
  let live = false;
  const removeLayer = () => { if (layer) env.unmount(layer); layer = null; };
  return {
    keep(source) {
      if (!live || !source) return false;
      const width = source.videoWidth || source.width, height = source.videoHeight || source.height;
      if (!width || !height) return false;
      live = false;
      const copy = env.createCanvas();
      copy.width = width; copy.height = height;
      try { copy.getContext("2d").drawImage(source, 0, 0, width, height); } catch { return false; }
      removeLayer();
      copy.className = LAYER_CLASS;
      layer = copy;
      env.mount(copy);
      return true;
    },
    notePresented() { live = true; removeLayer(); },
    drop() { live = false; removeLayer(); },
    get showing() { return layer !== null; },
  };
}
