//! Sharp zoom: while the picture is zoomed in, ask the host for just the part of the desktop that
//! is in view, so it arrives with more detail. A port of `worker/public/sharp-session.js` (the
//! conversation: which crop is wanted, requested and committed, and what a stalled transition
//! does) and `sharp-viewport.js` (the crop math). The request is `media-control` `viewport` and
//! the host answers `media-view`; both already exist on the host. Over WSS media and in Work
//! mode only; every failure ends at the full picture, enlarged on this side.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::SessionControls;
use crate::model::session_parts::SharpCrop;
use crate::model::StreamMode;
use crate::net::InputLink;

/// Zoom at which a crop starts, and the lower one at which a running crop ends.
const ENTER_ZOOM: f64 = 1.10;
const EXIT_ZOOM: f64 = 1.03;
/// A crop that saves less than this share of the desktop is not worth a request.
const MIN_REDUCTION: f64 = 0.05;
/// Crops are rounded out to this many pixels.
const QUANTUM: f64 = 16.0;
/// The view must stay this far inside a running crop.
const EDGE_MARGIN: f64 = 32.0;
/// A crop that ends this close to the desktop's edge counts as touching it: the host rounds the
/// crop to even pixels, so it can end a pixel or two short and the view could never be "inside".
const EDGE_SLACK: f64 = 4.0;
/// Extra picture around the view, a tenth of its size within these bounds.
const MIN_PADDING: f64 = 48.0;
const MAX_PADDING: f64 = 128.0;
/// A crop whose size changed by this much is requested again.
const SIZE_CHANGE: f64 = 0.08;
/// Requests are at least this far apart.
const MIN_INTERVAL: Duration = Duration::from_millis(100);
/// A request the host has not committed after this long first asks for a keyframe, then, after
/// the same wait again, gives up and asks for the full desktop.
const TRANSITION_TIMEOUT: Duration = Duration::from_millis(1_500);
/// Failed transitions in a row after which sharp zoom stays off for the session.
const TIMEOUTS_BEFORE_DISABLE: u8 = 2;
const FULL_REASON: &str = "viewport-timeout-full";
const Q16_MAX: f64 = 65_535.0;
/// How many announced crops are kept.
const HISTORY: usize = 4;

/// A rectangle in desktop pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// What is wanted or running: the whole desktop, or `area` of it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crop {
    enabled: bool,
    area: Area,
    /// The part of the desktop in view, for the edge check.
    visible: Option<Area>,
}

fn full(desktop: (f64, f64)) -> Crop {
    let area = Area { x: 0.0, y: 0.0, w: desktop.0, h: desktop.1 };
    Crop { enabled: false, area, visible: None }
}

fn padded_axis(start: f64, size: f64, extent: f64) -> (f64, f64) {
    let padding = (size * 0.10).clamp(MIN_PADDING, MAX_PADDING);
    let wanted = extent.min(((size + padding * 2.0) / QUANTUM).ceil() * QUANTUM);
    let from = ((start - (wanted - size) / 2.0) / QUANTUM).floor() * QUANTUM;
    let from = from.clamp(0.0, (extent - wanted).max(0.0));
    let from = (from / QUANTUM).floor() * QUANTUM;
    (from, wanted.min(extent - from))
}

/// The crop to ask for, given the zoom and the part of the desktop in view.
fn desired(zoom: f64, visible: Area, desktop: (f64, f64), was_enabled: bool) -> Crop {
    let threshold = if was_enabled { EXIT_ZOOM } else { ENTER_ZOOM };
    if zoom < threshold {
        return full(desktop);
    }
    let (x, w) = padded_axis(visible.x, visible.w, desktop.0);
    let (y, h) = padded_axis(visible.y, visible.h, desktop.1);
    let reduction = 1.0 - (w * h) / (desktop.0 * desktop.1);
    if reduction < MIN_REDUCTION {
        return full(desktop);
    }
    Crop { enabled: true, area: Area { x, y, w, h }, visible: Some(visible) }
}

/// Whether the crop that runs no longer serves what is wanted.
fn needs_update(active: &Crop, wanted: &Crop, desktop: (f64, f64)) -> bool {
    if active.enabled != wanted.enabled {
        return true;
    }
    if !wanted.enabled {
        return false;
    }
    let (a, d) = (active.area, wanted.area);
    let changed = |was: f64, now: f64| (was - now).abs() / was.max(1.0) >= SIZE_CHANGE;
    if changed(a.w, d.w) || changed(a.h, d.h) {
        return true;
    }
    let Some(v) = wanted.visible else {
        return a != d;
    };
    let left = if a.x == 0.0 { 0.0 } else { a.x + EDGE_MARGIN };
    let top = if a.y == 0.0 { 0.0 } else { a.y + EDGE_MARGIN };
    let right = if a.x + a.w >= desktop.0 - EDGE_SLACK { desktop.0 } else { a.x + a.w - EDGE_MARGIN };
    let bottom = if a.y + a.h >= desktop.1 - EDGE_SLACK { desktop.1 } else { a.y + a.h - EDGE_MARGIN };
    v.x < left || v.y < top || v.x + v.w > right || v.y + v.h > bottom
}

/// A `media-view` message: the crop the host runs or is about to run.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    area: Area,
    desktop: (f64, f64),
    enabled: bool,
    /// The media generation whose frames have this crop.
    generation: Option<u32>,
    /// The revision of the view request the host answers.
    revision: u32,
}

impl Source {
    fn of(value: &Value, fallback: (f64, f64)) -> Self {
        let number = |key: &str| value[key].as_f64().filter(|n| *n > 0.0);
        let desktop = (
            number("desktopWidth").unwrap_or(fallback.0),
            number("desktopHeight").unwrap_or(fallback.1),
        );
        let w = number("sourceWidth").unwrap_or(desktop.0);
        let h = number("sourceHeight").unwrap_or(desktop.1);
        let area = Area {
            x: value["sourceX"].as_f64().unwrap_or(0.0),
            y: value["sourceY"].as_f64().unwrap_or(0.0),
            w,
            h,
        };
        let enabled = value["state"] != "full" && (w < desktop.0 || h < desktop.1);
        let word = |key: &str| value[key].as_u64().and_then(|n| u32::try_from(n).ok());
        Self { area, desktop, enabled, generation: word("generation"), revision: word("revision").unwrap_or(0) }
    }

    fn crop(&self) -> Crop {
        Crop { enabled: self.enabled, area: self.area, visible: None }
    }
}

#[derive(Debug)]
struct Pending {
    revision: u32,
    requested: Crop,
    reason: String,
    sent_at: Instant,
    recovery_asked: bool,
}

/// The zoom and the part of the desktop in view, as the picture reports them: fractions of the
/// desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoomView {
    zoom: f64,
    visible: Area,
}

#[derive(Debug, Default)]
pub(super) struct SharpState {
    view: Option<ZoomView>,
    /// The view or the mode changed since a request was weighed.
    dirty: bool,
    revision: u32,
    last_sent: Option<Instant>,
    pending: Option<Pending>,
    committed: Option<(u32, Source)>,
    /// The crops the host announced, newest last, to place a frame by its generation.
    history: Vec<Source>,
    /// The generation of the picture on screen.
    frame_generation: Option<u32>,
    timeouts: u8,
    disabled: bool,
    work: bool,
}

/// What the net thread has to do for sharp zoom this turn.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct SharpStep {
    /// A `viewport` request to write.
    pub(crate) request: Option<ViewportRequest>,
    /// Ask the host for a keyframe: a transition stalled.
    pub(crate) keyframe: bool,
}

/// One `media-control` `viewport` message, before it gets its epoch.
#[derive(Debug, PartialEq)]
pub(crate) struct ViewportRequest {
    revision: u32,
    enabled: bool,
    q16: [u16; 4],
    reason: String,
}

impl ViewportRequest {
    pub(crate) fn message(&self, epoch: &str) -> String {
        let [x, y, w, h] = self.q16;
        json!({
            "type": "media-control",
            "action": "viewport",
            "protocol": crate::net::protocol::V4_VERSION,
            "epoch": epoch,
            "revision": self.revision,
            "enabled": self.enabled,
            "xQ16": x,
            "yQ16": y,
            "widthQ16": w,
            "heightQ16": h,
            "reason": self.reason,
        })
        .to_string()
    }
}

fn q16(value: f64, extent: f64) -> u16 {
    (value / extent.max(1.0) * Q16_MAX).round().clamp(0.0, Q16_MAX) as u16
}

impl SharpState {
    fn desktop(&self, monitor: Option<(f64, f64)>) -> Option<(f64, f64)> {
        self.committed.as_ref().map(|(_, source)| source.desktop).or(monitor)
    }

    fn active(&self, desktop: (f64, f64)) -> Crop {
        self.committed.as_ref().map_or_else(|| full(desktop), |(_, source)| source.crop())
    }

    fn request(&mut self, crop: Crop, reason: &str, now: Instant, desktop: (f64, f64)) -> ViewportRequest {
        self.revision = self.revision.wrapping_add(1);
        self.last_sent = Some(now);
        self.pending = Some(Pending {
            revision: self.revision,
            requested: crop,
            reason: reason.to_owned(),
            sent_at: now,
            recovery_asked: false,
        });
        let a = crop.area;
        ViewportRequest {
            revision: self.revision,
            enabled: crop.enabled,
            q16: [q16(a.x, desktop.0), q16(a.y, desktop.1), q16(a.w, desktop.0), q16(a.h, desktop.1)],
            reason: reason.to_owned(),
        }
    }

    /// One turn of the net thread: weigh a changed view and watch a request that stalls.
    fn step(&mut self, now: Instant, can_send: bool, work: bool, monitor: Option<(f64, f64)>) -> SharpStep {
        let mut out = SharpStep::default();
        if work != self.work {
            self.work = work;
            self.dirty = true;
        }
        let Some(desktop) = self.desktop(monitor) else {
            return out;
        };
        let mut give_up = false;
        if let Some(pending) = &mut self.pending {
            if now.saturating_duration_since(pending.sent_at) >= TRANSITION_TIMEOUT {
                if pending.recovery_asked {
                    give_up = true;
                } else {
                    pending.recovery_asked = true;
                    pending.sent_at = now;
                    out.keyframe = true;
                }
            }
        }
        if give_up {
            self.timeouts = self.timeouts.saturating_add(1);
            self.pending = None;
            self.disabled |= self.timeouts >= TIMEOUTS_BEFORE_DISABLE;
            if can_send {
                out.request = Some(self.request(full(desktop), FULL_REASON, now, desktop));
            }
            return out;
        }
        let waited = self.last_sent.is_none_or(|at| now.saturating_duration_since(at) >= MIN_INTERVAL);
        if !self.dirty || !can_send || self.pending.is_some() || !waited {
            return out;
        }
        self.dirty = false;
        let active = self.active(desktop);
        let wanted = match self.view {
            Some(view) if work && !self.disabled => {
                let v = view.visible;
                let visible = Area { x: v.x * desktop.0, y: v.y * desktop.1, w: v.w * desktop.0, h: v.h * desktop.1 };
                let was = active.enabled || self.pending.as_ref().is_some_and(|p| p.requested.enabled);
                desired(view.zoom, visible, desktop, was)
            }
            _ => full(desktop),
        };
        if needs_update(&active, &wanted, desktop) {
            out.request = Some(self.request(wanted, "zoom", now, desktop));
        }
        out
    }

    /// A `media-view` from the host: an acknowledgement of a pending request, or a committed crop.
    fn media_view(&mut self, value: &Value, monitor: Option<(f64, f64)>) {
        let Some(revision) = value["revision"].as_u64().map(|r| r as u32) else {
            return;
        };
        let newest = self
            .committed
            .as_ref()
            .map_or(0, |(r, _)| *r)
            .max(self.pending.as_ref().map_or(0, |p| p.revision));
        if revision < newest {
            return;
        }
        let fallback = self.desktop(monitor).unwrap_or((1.0, 1.0));
        let source = Source::of(value, fallback);
        self.history.retain(|known| known.generation.is_none() || known.generation != source.generation);
        self.history.push(source.clone());
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        if value["state"] == "pending" {
            return;
        }
        if let Some(done) = self.pending.take_if(|p| p.revision == revision) {
            if source.enabled || done.reason != FULL_REASON {
                self.timeouts = 0;
            }
        }
        self.committed = Some((revision, source));
        self.dirty = true;
    }

    /// A new media start: the host starts from the full desktop.
    fn reset(&mut self) {
        self.committed = None;
        self.history.clear();
        self.frame_generation = None;
        self.pending = None;
        self.last_sent = None;
        self.timeouts = 0;
        self.disabled = false;
        self.dirty = true;
    }

    /// The view revision a file drop on the frame of `generation` binds to. None while the host's
    /// view and the picture may disagree: a request is pending, or the crop in force is not the one
    /// the frame was made with.
    fn drop_revision(&self, generation: u32) -> Option<u32> {
        if self.pending.is_some() {
            return None;
        }
        if let Some(source) = self.history.iter().find(|s| s.generation == Some(generation)) {
            return Some(source.revision);
        }
        match &self.committed {
            Some((_, source)) if source.enabled => None,
            Some((revision, _)) => Some(*revision),
            None => Some(0),
        }
    }

    /// The crop of the frames of `generation`, as the web places a frame by its generation. Without
    /// generations from the host the committed crop stands.
    fn crop_of(&self, generation: Option<u32>) -> Option<Source> {
        let known = self.history.iter().find(|s| s.generation.is_some() && s.generation == generation);
        let source = match known {
            Some(source) => source,
            None if self.history.iter().any(|s| s.generation.is_some()) => return None,
            None => &self.committed.as_ref()?.1,
        };
        source.enabled.then(|| source.clone())
    }
}

fn selected_size(state: &super::State) -> Option<(f64, f64)> {
    let monitor = state.monitors.iter().find(|m| m.selected)?;
    (monitor.width > 0 && monitor.height > 0).then(|| (f64::from(monitor.width), f64::from(monitor.height)))
}

impl SessionControls {
    /// The picture's zoom and the part of the desktop in view (fractions, 0 to 1).
    pub fn set_view(&self, zoom: f32, x: f32, y: f32, w: f32, h: f32) {
        self.update(|state| {
            let numbers = [zoom, x, y, w, h];
            let visible = Area { x: f64::from(x), y: f64::from(y), w: f64::from(w), h: f64::from(h) };
            let sane = numbers.iter().all(|n| n.is_finite()) && zoom >= 1.0 && w > 0.0 && h > 0.0;
            let view = sane.then_some(ZoomView { zoom: f64::from(zoom), visible });
            let changed = state.sharp.view != view;
            state.sharp.view = view;
            state.sharp.dirty |= changed;
            ((), false)
        });
    }

    /// One net turn of sharp zoom. `can_send`: WSS media is up and the desktop is shown.
    pub(crate) fn sharp_step(&self, can_send: bool) -> SharpStep {
        self.update(|state| {
            let monitor = selected_size(state);
            let work = state.mode == StreamMode::Work;
            let step = state.sharp.step(Instant::now(), can_send, work, monitor);
            // The picture moves with a request that is on its way, so the screen follows it.
            let changed = step.request.is_some();
            (step, changed)
        })
    }

    /// The host's `media-view`.
    pub(crate) fn sharp_media_view(&self, value: &Value) {
        self.update(|state| {
            let monitor = selected_size(state);
            state.sharp.media_view(value, monitor);
            ((), true)
        });
    }

    /// The socket ended or the media restarted: the host starts from the full desktop.
    pub(crate) fn sharp_reset(&self) {
        self.update(|state| {
            state.sharp.reset();
            ((), false)
        });
    }

    /// The generation of the frame now on screen.
    pub(crate) fn sharp_frame(&self, generation: u32) {
        self.update(|state| {
            let changed = state.sharp.frame_generation != Some(generation);
            state.sharp.frame_generation = Some(generation);
            ((), changed && !state.sharp.history.is_empty())
        });
    }

    /// The crop the picture on screen has, for the session screen.
    pub fn sharp_view(&self) -> Option<SharpCrop> {
        self.update(|state| {
            let crop = state.sharp.crop_of(state.sharp.frame_generation).map(|s| SharpCrop {
                x: (s.area.x / s.desktop.0) as f32,
                y: (s.area.y / s.desktop.1) as f32,
                w: (s.area.w / s.desktop.0) as f32,
                h: (s.area.h / s.desktop.1) as f32,
                desktop_w: s.desktop.0 as u32,
                desktop_h: s.desktop.1 as u32,
            });
            (crop, false)
        })
    }

    /// What the picture and the view were when a drop was let go: the crop of the frame on screen
    /// (`generation`), the crop the host runs or was asked for, and the zoom view the screen asks
    /// for now (fractions of the desktop). For the drop log.
    pub fn view_report(&self, generation: u32) -> Value {
        self.update(|state| {
            let sharp = &state.sharp;
            let area = |a: Area| json!([a.x, a.y, a.w, a.h]);
            let report = json!({
                "shown": sharp.crop_of(Some(generation)).map(|s| area(s.area)),
                "frameGeneration": sharp.frame_generation,
                "committed": sharp.committed.as_ref().map(|(revision, s)| {
                    json!({ "revision": revision, "generation": s.generation, "area": area(s.area) })
                }),
                "pending": sharp.pending.as_ref().map(|p| {
                    json!({ "revision": p.revision, "area": area(p.requested.area) })
                }),
                "zoomView": sharp.view.map(|v| json!({ "zoom": v.zoom, "visible": area(v.visible) })),
            });
            (report, false)
        })
    }

    /// The view revision a file drop on the picture of `generation` carries; None when the drop
    /// must wait for the view to settle.
    pub fn drop_view(&self, generation: u32) -> Option<u32> {
        self.update(|state| (state.sharp.drop_revision(generation), false))
    }

    /// Whether the frame of `generation` is a zoomed crop. A drop there is not placed on the PC's
    /// screen (the picture and the logged rectangle part ways at zoom, cause still open): the files
    /// go to the received folder instead.
    pub fn drop_zoomed(&self, generation: u32) -> bool {
        self.update(|state| (state.sharp.crop_of(Some(generation)).is_some(), false))
    }

    /// Tells input the size the pointer maps over for a frame of `generation`: the whole desktop
    /// while the frame is a crop, since the picture is placed in the desktop and the pointer is the
    /// desktop's.
    pub(crate) fn dimensions(&self, input: &InputLink, generation: u32, width: u16, height: u16) {
        let (w, h) = self.update(|state| {
            let size = state.sharp.crop_of(Some(generation)).map(|s| (s.desktop.0 as u32, s.desktop.1 as u32));
            (size.unwrap_or((u32::from(width), u32::from(height))), false)
        });
        input.dimensions(w, h);
    }
}

#[cfg(test)]
#[path = "sharp_tests.rs"]
mod tests;
