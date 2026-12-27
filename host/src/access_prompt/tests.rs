//! The popup rules, without a window.

use std::time::{Duration, SystemTime};

use super::text::{fit, one_line};
use super::*;

fn request(id: &str, name: &str, secs: u64) -> DevicesEvent {
    DevicesEvent::AccessRequest {
        id: id.into(),
        name: name.into(),
        expires_at: SystemTime::now() + Duration::from_secs(secs),
    }
}

fn ended(id: &str) -> DevicesEvent {
    DevicesEvent::AccessEnded { id: id.into() }
}

#[test]
fn a_request_opens_one_popup_per_device_and_a_repeat_refreshes_it() {
    let mut prompts = Prompts::default();
    assert_eq!(
        prompts.apply(request("A", "Pixel 8", 30)),
        Some(Change::Opened("A".into()))
    );
    assert_eq!(
        prompts.apply(request("B", "Work laptop", 30)),
        Some(Change::Opened("B".into()))
    );
    // The same device again: the popup stays, with the new name and a new time.
    assert_eq!(
        prompts.apply(request("A", "Pixel 8a", 30)),
        Some(Change::Refreshed("A".into()))
    );
    assert_eq!(prompts.name_text("A"), "Pixel 8a");
    assert_eq!(prompts.get("A").map(|p| p.slot), Some(0));
    assert_eq!(prompts.get("B").map(|p| p.slot), Some(1));
    // Events that are not about access change nothing.
    assert_eq!(prompts.apply(DevicesEvent::PairDenied), None);
}

#[test]
fn ended_closes_its_device_only_and_frees_the_slot() {
    let mut prompts = Prompts::default();
    prompts.apply(request("A", "", 30));
    prompts.apply(request("B", "Work laptop", 30));
    assert_eq!(prompts.name_text("A"), "Unnamed device");
    assert_eq!(prompts.apply(ended("A")), Some(Change::Closed("A".into())));
    assert_eq!(prompts.apply(ended("A")), None);
    assert!(prompts.get("B").is_some());
    // The freed place is reused, so popups do not drift across the screen.
    prompts.apply(request("C", "Pixel 8", 30));
    assert_eq!(prompts.get("C").map(|p| p.slot), Some(0));
}

#[test]
fn deny_is_the_default_and_each_answer_is_sent_once() {
    assert_eq!(DEFAULT_ANSWER, Answer::Deny);
    let mut prompts = Prompts::default();
    prompts.apply(request("A", "Pixel 8", 30));
    prompts.apply(request("B", "Work laptop", 30));
    assert_eq!(
        prompts.answer("A", Answer::Allow),
        Some(DevicesCommand::AccessAllow("A".into()))
    );
    assert_eq!(prompts.answer("A", Answer::Deny), None);
    assert_eq!(
        prompts.answer("B", DEFAULT_ANSWER),
        Some(DevicesCommand::AccessDeny("B".into()))
    );
    assert!(prompts.is_empty());
}

#[test]
fn the_countdown_closes_a_popup_without_answering() {
    let mut prompts = Prompts::default();
    prompts.apply(request("A", "Pixel 8", 30));
    prompts.apply(request("B", "Work laptop", 60));
    let now = SystemTime::now();
    assert_eq!(prompts.countdown_text("A", now), "Closes in 0:30");
    assert!(prompts.tick(now).is_empty());
    let later = now + Duration::from_secs(31);
    assert_eq!(prompts.tick(later), vec!["A".to_owned()]);
    assert!(prompts.get("A").is_none() && prompts.get("B").is_some());
    assert_eq!(prompts.answer("A", Answer::Allow), None);
}

#[test]
fn popups_never_overlap_up_to_what_the_screen_holds() {
    let (width, height, margin, gap) = (380, 160, 16, 8);
    for work in [[0, 0, 1920, 1040], [0, 0, 800, 400]] {
        let size = (width, height);
        let capacity = popup_capacity(work, size, margin, gap);
        assert!(capacity >= 4, "{work:?} holds {capacity}");
        let boxes: Vec<(i32, i32)> = (0..capacity)
            .map(|slot| popup_origin(work, size, slot, margin, gap))
            .collect();
        for (a, &(ax, ay)) in boxes.iter().enumerate() {
            assert!(ax >= work[0] && ay >= work[1], "{work:?} slot {a}");
            for &(bx, by) in &boxes[a + 1..] {
                let apart =
                    ax + width <= bx || bx + width <= ax || ay + height <= by || by + height <= ay;
                assert!(apart, "{work:?}: ({ax},{ay}) and ({bx},{by}) overlap");
            }
        }
        // One more than fits starts a new round, offset from the first.
        assert_ne!(
            popup_origin(work, size, capacity, margin, gap),
            popup_origin(work, size, 0, margin, gap)
        );
    }
}

/// A device name is one clean line: line breaks, control and bidi characters never reach the
/// popup, and what does not fit ends in an ellipsis that fits too.
#[test]
fn a_device_name_is_one_clean_line_cut_to_fit() {
    assert_eq!(one_line("Evil\r\nAllow\tDeny\u{0}"), "Evil Allow Deny");
    // Direction overrides, isolates and marks would reorder what follows the name.
    assert_eq!(one_line("a\u{202E}b\u{2066}c\u{200F}d\u{200B}e"), "abcde");
    assert_eq!(one_line("\u{202E}\n"), "");
    // Ten units per character: 64 characters cut to 20 units leave one character and the ellipsis.
    let width = |text: &str| text.chars().count() as i32 * 10;
    let long = "x".repeat(64);
    assert_eq!(fit(&long, 20, &width), "x\u{2026}");
    assert_eq!(fit("Pixel 8", 70, &width), "Pixel 8");
    assert_eq!(fit("Pixel 88", 70, &width), "Pixel\u{2026}");
    assert_eq!(fit("anything", 5, &width), "\u{2026}");
    // A trailing space never sits in front of the ellipsis; emoji and RTL text count as characters.
    assert_eq!(fit("ab cd", 40, &width), "ab\u{2026}");
    assert_eq!(
        fit("\u{1F600}\u{1F600}\u{5D0}\u{5D1}", 30, &width),
        "\u{1F600}\u{1F600}\u{2026}"
    );
    let mut prompts = Prompts::default();
    prompts.apply(request("A", "\u{202E}\n", 30));
    assert_eq!(prompts.name_text("A"), "Unnamed device");
}

#[test]
fn countdown_reads_minutes_and_rounds_up() {
    let read = |millis| super::model::format_countdown(Duration::from_millis(millis));
    assert_eq!(read(272_000), "4:32");
    assert_eq!(read(61_000), "1:01");
    assert_eq!(read(900), "0:01");
    assert_eq!(read(0), "0:00");
}
