//! What the sharp zoom knows when a drop is let go: the drop log's view report and the view
//! revision a drop binds to.

use serde_json::{json, Value};

use super::{Area, SessionControls};

impl SessionControls {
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
}
