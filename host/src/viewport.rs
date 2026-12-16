//! The viewport (sharp zoom) conversation of the host: which crop a viewer asked for and which
//! crop the frames can carry.
use super::VideoMode;

/// The `media-view` reason of an answer that means "this host cannot crop now": the mode is
/// native, so frames are the whole desktop. Viewers stop asking for crops until the stream
/// restarts. Every other full answer (a view that covers the desktop, a timeout) has another reason.
pub(super) const CROP_UNAVAILABLE: &str = "crop-unavailable";

/// The reason of the full-desktop `media-view` that drops a crop before a fallback. Only a failed
/// scaler means the host cannot crop; an encoder fallback can crop again afterwards, so the
/// viewers may ask again.
pub(super) fn fallback_view_reason(scaler_failed: bool) -> &'static str {
    if scaler_failed {
        CROP_UNAVAILABLE
    } else {
        "viewport-encoder-fallback"
    }
}

/// The reason a `media-view` answer carries.
pub(super) fn answer_reason(crops_possible: bool, otherwise: &str) -> &str {
    if crops_possible {
        otherwise
    } else {
        CROP_UNAVAILABLE
    }
}

/// Whether the mode a request will meet (staged, else active) can crop.
pub(super) fn profiles_can_crop(profiles: &super::ProfileTransition) -> bool {
    mode_can_crop(
        &profiles
            .staged
            .map(|(mode, _)| mode)
            .unwrap_or(profiles.active),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ViewportCrop {
    pub(super) revision: u32,
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// A crop reaches the wire only through a scaled mode: native mode encodes the desktop as it is.
/// Every place that decides whether a crop applies asks this, so `media-view` and the encoded
/// frame cannot disagree.
pub(super) fn mode_can_crop(mode: &VideoMode) -> bool {
    mode.label != "native"
}

pub(super) fn crop_is_full(crop: ViewportCrop, desktop_width: u32, desktop_height: u32) -> bool {
    crop.x == 0 && crop.y == 0 && crop.width == desktop_width && crop.height == desktop_height
}

/// The crop in force that the frames about to be made cannot carry, if any: a crop that is not
/// the full desktop while the mode (or a scaler that just failed) cannot crop.
pub(super) fn crop_to_drop(
    crop: Option<ViewportCrop>,
    crops_possible: bool,
    desktop_width: u32,
    desktop_height: u32,
) -> Option<ViewportCrop> {
    crop.filter(|crop| !crops_possible && !crop_is_full(*crop, desktop_width, desktop_height))
}

pub(super) fn same_viewport_geometry(left: ViewportCrop, right: ViewportCrop) -> bool {
    left.x == right.x
        && left.y == right.y
        && left.width == right.width
        && left.height == right.height
}

#[allow(clippy::too_many_arguments)]
pub(super) fn viewport_from_q16(
    revision: u32,
    enabled: bool,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
    desktop_width: u32,
    desktop_height: u32,
) -> Option<ViewportCrop> {
    if !enabled {
        return Some(ViewportCrop {
            revision,
            x: 0,
            y: 0,
            width: desktop_width,
            height: desktop_height,
        });
    }
    if desktop_width < 320 || desktop_height < 180 || width == 0 || height == 0 {
        return None;
    }
    let to_px =
        |value: u16, extent: u32| -> u32 { ((value as u64 * extent as u64) / 65535) as u32 };
    let mut crop = ViewportCrop {
        revision,
        x: to_px(x, desktop_width),
        y: to_px(y, desktop_height),
        width: to_px(width, desktop_width),
        height: to_px(height, desktop_height),
    };
    crop.width = crop.width.max(320).min(desktop_width);
    crop.height = crop.height.max(180).min(desktop_height);
    crop.x = crop.x.min(desktop_width.saturating_sub(crop.width));
    crop.y = crop.y.min(desktop_height.saturating_sub(crop.height));
    crop.x &= !1;
    crop.y &= !1;
    crop.width &= !1;
    crop.height &= !1;
    (crop.width >= 320 && crop.height >= 180).then_some(crop)
}

/// A viewer's `media-control viewport` request, as decoded from the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ViewportRequest {
    pub(super) revision: Option<u32>,
    pub(super) enabled: bool,
    pub(super) x_q16: u16,
    pub(super) y_q16: u16,
    pub(super) width_q16: u16,
    pub(super) height_q16: u16,
}

/// What the producer loop does with a viewport request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewportPlan {
    /// Stale, malformed or unsupported: no state change.
    Ignore,
    /// Same geometry as the current crop: acknowledge without an IDR.
    Unchanged(ViewportCrop),
    /// New geometry: switch to `generation` and force a keyframe.
    Apply { crop: ViewportCrop, generation: u32 },
}

/// Decide a WSS v4 viewport request. The crop is out of band (the frame
/// header has no crop fields), so a change moves to a new media generation
/// and the caller forces an IDR; the receiver drops deltas of a new generation
/// until that keyframe arrives.
#[allow(clippy::too_many_arguments)]
pub(super) fn plan_viewport_request(
    protocol_v4: bool,
    has_epoch: bool,
    request: ViewportRequest,
    viewport_revision: u32,
    viewport_crop: Option<ViewportCrop>,
    idr_pending: bool,
    media_generation: u32,
    desktop_width: u32,
    desktop_height: u32,
    crops_possible: bool,
) -> ViewportPlan {
    if !protocol_v4 || !has_epoch {
        return ViewportPlan::Ignore;
    }
    // Without a scaled mode the frames are the whole desktop: the request is acknowledged with
    // the full desktop, not enabled.
    let request = if crops_possible {
        request
    } else {
        ViewportRequest {
            enabled: false,
            ..request
        }
    };
    let Some(revision) = request.revision else {
        return ViewportPlan::Ignore;
    };
    if revision <= viewport_revision {
        return ViewportPlan::Ignore;
    }
    let Some(crop) = viewport_from_q16(
        revision,
        request.enabled,
        request.x_q16,
        request.y_q16,
        request.width_q16,
        request.height_q16,
        desktop_width,
        desktop_height,
    ) else {
        return ViewportPlan::Ignore;
    };
    let current = viewport_crop.unwrap_or(ViewportCrop {
        revision,
        x: 0,
        y: 0,
        width: desktop_width,
        height: desktop_height,
    });
    if !idr_pending && same_viewport_geometry(current, crop) {
        return ViewportPlan::Unchanged(crop);
    }
    ViewportPlan::Apply {
        crop,
        generation: media_generation.wrapping_add(1).max(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fallback_with_a_crop_in_force_drops_the_crop_first_and_only_a_scaler_failure_bars_crops() {
        let crop = ViewportCrop {
            revision: 4,
            x: 320,
            y: 200,
            width: 640,
            height: 400,
        };
        // Every fallback pass asks with `crops_possible` false: a crop in force goes first.
        assert_eq!(crop_to_drop(Some(crop), false, 1280, 800), Some(crop));
        assert_eq!(fallback_view_reason(true), CROP_UNAVAILABLE);
        assert_ne!(fallback_view_reason(false), CROP_UNAVAILABLE);
    }

    #[test]
    fn viewport_geometry_is_idempotent_across_revisions() {
        let first = ViewportCrop {
            revision: 1,
            x: 320,
            y: 180,
            width: 960,
            height: 540,
        };
        let retry = ViewportCrop {
            revision: 9,
            ..first
        };
        let moved = ViewportCrop {
            revision: 10,
            x: 336,
            ..first
        };
        assert!(same_viewport_geometry(first, retry));
        assert!(!same_viewport_geometry(first, moved));
    }

    #[test]
    fn disabled_viewport_is_exact_full_frame_and_enabled_crop_is_even_and_bounded() {
        assert_eq!(
            viewport_from_q16(2, false, 1, 1, 1, 1, 1920, 1080),
            Some(ViewportCrop {
                revision: 2,
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            })
        );
        let crop = viewport_from_q16(3, true, 60_000, 60_000, 40_000, 40_000, 1920, 1080).unwrap();
        assert_eq!(crop.x % 2, 0);
        assert_eq!(crop.y % 2, 0);
        assert_eq!(crop.width % 2, 0);
        assert_eq!(crop.height % 2, 0);
        assert!(crop.x + crop.width <= 1920);
        assert!(crop.y + crop.height <= 1080);
    }

    #[test]
    fn v4_viewport_request_bumps_generation_and_forces_a_keyframe() {
        let req = |revision, enabled| ViewportRequest {
            revision: Some(revision),
            enabled,
            x_q16: 16_384,
            y_q16: 16_384,
            width_q16: 32_768,
            height_q16: 32_768,
        };
        let plan = plan_viewport_request(
            true,
            true,
            req(1, true),
            0,
            None,
            false,
            5,
            1920,
            1080,
            true,
        );
        let ViewportPlan::Apply { crop, generation } = plan else {
            panic!("v4 viewport request must be applied: {plan:?}");
        };
        assert_eq!(generation, 6);
        assert_eq!((crop.width, crop.height), (960, 540));
        // Same geometry, later revision: acknowledged without a new generation.
        let again = plan_viewport_request(
            true,
            true,
            req(2, true),
            1,
            Some(crop),
            false,
            6,
            1920,
            1080,
            true,
        );
        assert!(matches!(again, ViewportPlan::Unchanged(c) if c.revision == 2));
        // Same geometry while its IDR is still pending: re-applied.
        let pending = plan_viewport_request(
            true,
            true,
            req(2, true),
            1,
            Some(crop),
            true,
            6,
            1920,
            1080,
            true,
        );
        assert!(matches!(pending, ViewportPlan::Apply { generation: 7, .. }));
        // Reset to the full desktop is a new generation too.
        let full = plan_viewport_request(
            true,
            true,
            req(3, false),
            2,
            Some(crop),
            false,
            6,
            1920,
            1080,
            true,
        );
        match full {
            ViewportPlan::Apply { crop, generation } => {
                assert_eq!(generation, 7);
                assert_eq!(
                    (crop.x, crop.y, crop.width, crop.height),
                    (0, 0, 1920, 1080)
                );
            }
            other => panic!("reset must apply: {other:?}"),
        }
        // Resetting while already full is a no-op acknowledgement.
        let noop = plan_viewport_request(
            true,
            true,
            req(1, false),
            0,
            None,
            false,
            5,
            1920,
            1080,
            true,
        );
        assert!(matches!(noop, ViewportPlan::Unchanged(_)));
        // The generation counter never lands on zero.
        let wrap = plan_viewport_request(
            true,
            true,
            req(1, true),
            0,
            None,
            false,
            u32::MAX,
            1920,
            1080,
            true,
        );
        assert!(matches!(wrap, ViewportPlan::Apply { generation: 1, .. }));
    }

    #[test]
    fn native_mode_answers_a_crop_request_with_the_full_desktop() {
        let request = ViewportRequest {
            revision: Some(1),
            enabled: true,
            x_q16: 16_384,
            y_q16: 16_384,
            width_q16: 32_768,
            height_q16: 32_768,
        };
        assert!(!mode_can_crop(&VideoMode::native(1280, 800, 30)));
        // Scaled mode: the crop is applied.
        let ViewportPlan::Apply { crop, .. } =
            plan_viewport_request(true, true, request, 0, None, false, 5, 1280, 800, true)
        else {
            panic!("a scaled mode applies the crop");
        };
        assert!(crop.width < 1280);
        // Native mode: the revision is acknowledged with the whole desktop, not a crop.
        let ViewportPlan::Unchanged(crop) =
            plan_viewport_request(true, true, request, 0, None, false, 5, 1280, 800, false)
        else {
            panic!("native mode acknowledges without a new generation");
        };
        assert_eq!(crop.revision, 1);
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (0, 0, 1280, 800));
    }

    #[test]
    fn a_crop_in_force_is_dropped_when_the_mode_cannot_crop() {
        let crop = ViewportCrop {
            revision: 4,
            x: 320,
            y: 200,
            width: 640,
            height: 400,
        };
        let full = ViewportCrop {
            revision: 4,
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
        };
        // Fallback to native (or a scaler that failed after the crop was accepted).
        assert_eq!(crop_to_drop(Some(crop), false, 1280, 800), Some(crop));
        // A scaled mode keeps its crop; the full desktop and no crop need no correction.
        assert_eq!(crop_to_drop(Some(crop), true, 1280, 800), None);
        assert_eq!(crop_to_drop(Some(full), false, 1280, 800), None);
        assert_eq!(crop_to_drop(None, false, 1280, 800), None);
        // The next request in native mode while that crop runs becomes a new generation, full.
        let request = ViewportRequest {
            revision: Some(5),
            enabled: true,
            x_q16: 16_384,
            y_q16: 16_384,
            width_q16: 32_768,
            height_q16: 32_768,
        };
        assert!(matches!(
            plan_viewport_request(true, true, request, 4, Some(crop), false, 6, 1280, 800, false),
            ViewportPlan::Apply { crop: c, generation: 7 } if c.width == 1280 && c.height == 800
        ));
    }

    #[test]
    fn invalid_or_unsupported_viewport_requests_are_ignored() {
        let good = ViewportRequest {
            revision: Some(4),
            enabled: true,
            x_q16: 0,
            y_q16: 0,
            width_q16: 32_768,
            height_q16: 32_768,
        };
        let plan = |v4, epoch, request, current| {
            plan_viewport_request(
                v4, epoch, request, current, None, false, 1, 1920, 1080, true,
            )
        };
        assert!(matches!(
            plan(true, true, good, 3),
            ViewportPlan::Apply { .. }
        ));
        assert_eq!(plan(false, true, good, 3), ViewportPlan::Ignore); // v2/v3/none
        assert_eq!(plan(true, false, good, 3), ViewportPlan::Ignore); // no epoch
        assert_eq!(plan(true, true, good, 4), ViewportPlan::Ignore); // stale revision
        let no_rev = ViewportRequest {
            revision: None,
            ..good
        };
        assert_eq!(plan(true, true, no_rev, 3), ViewportPlan::Ignore);
        let zero = ViewportRequest {
            width_q16: 0,
            ..good
        };
        assert_eq!(plan(true, true, zero, 3), ViewportPlan::Ignore);
        // A desktop too small to crop never accepts one.
        assert_eq!(
            plan_viewport_request(true, true, good, 3, None, false, 1, 300, 170, true),
            ViewportPlan::Ignore
        );
    }
}
