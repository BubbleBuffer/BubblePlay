use super::*;

fn bare_state(id: u64) -> PreviewState {
    PreviewState {
        update: Mutex::new(PreviewUpdate {
            point: POINT::default(),
            heartbeat: Instant::now(),
            error: None,
        }),
        cancelled: AtomicBool::new(false),
        cancelled_at: Mutex::new(None),
        finished: AtomicBool::new(false),
        abandoned: AtomicBool::new(false),
        created: Instant::now(),
        id,
    }
}

#[test]
fn a_cancelled_preview_whose_thread_is_stuck_is_abandoned_and_frees_its_gate() {
    let gate = AtomicU64::new(7);
    let state = bare_state(7);
    let now = Instant::now();
    // Running: not over, and the gate stays taken.
    assert!(!state.is_over(&gate, now));
    assert_eq!(gate.load(Ordering::Acquire), 7);
    // Cancelled but the thread is still inside DoDragDrop: not abandoned at once...
    state.mark_cancelled();
    assert!(!state.is_over(&gate, now));
    // ...but the next drop must not wait for it for ever.
    let later = Instant::now() + ABANDON_AFTER;
    assert!(state.is_over(&gate, later));
    assert_eq!(gate.load(Ordering::Acquire), 0);
    // A newer preview that took the gate meanwhile keeps it when the old thread ends late.
    gate.store(8, Ordering::Release);
    state.release_gate(&gate);
    assert_eq!(gate.load(Ordering::Acquire), 8);
}

#[test]
fn a_preview_past_its_time_limit_ends_without_anyone_cancelling_it() {
    let gate = AtomicU64::new(3);
    let mut state = bare_state(3);
    state.created = Instant::now() - PREVIEW_LIMIT;
    assert!(state.expired());
    let now = Instant::now();
    assert!(!state.is_over(&gate, now));
    assert!(state.cancelled.load(Ordering::Acquire));
    assert!(state.is_over(&gate, Instant::now() + ABANDON_AFTER));
}
#[test]
fn preview_descriptor_leaves_unknown_file_size_unspecified() {
    let names = preview_names(1, &["image/png".into()]).unwrap();
    let bytes = preview_descriptors(&names);
    let descriptor =
        unsafe { std::ptr::read_unaligned(bytes[4..].as_ptr().cast::<FILEDESCRIPTORW>()) };
    assert_eq!(descriptor.dwFlags & FD_FILESIZE.0 as u32, 0);
    assert_ne!(descriptor.dwFlags & FD_UNICODE.0 as u32, 0);
}
#[test]
fn preview_source_never_commits_and_contents_never_render() {
    let state = Arc::new(PreviewState {
        update: Mutex::new(PreviewUpdate {
            point: POINT::default(),
            heartbeat: Instant::now(),
            error: None,
        }),
        cancelled: AtomicBool::new(false),
        finished: AtomicBool::new(false),
        created: Instant::now(),
    });
    let source: IDropSource = PreviewSource {
        state: state.clone(),
        feedback: AtomicUsize::new(usize::MAX),
        queries: AtomicUsize::new(0),
    }
    .into();
    assert_eq!(
        unsafe { source.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)) },
        S_OK
    );
    assert_eq!(unsafe { source.QueryContinueDrag(false, MK_LBUTTON) }, S_OK);
    let data: IDataObject = PreviewFiles {
        formats: Formats {
            descriptors: 1,
            contents: 2,
            preferred: 3,
        },
        names: vec!["incoming-file-1.png".into()],
    }
    .into();
    assert_eq!(
        unsafe { data.GetData(&fmt(2, 0, TYMED_ISTREAM)) }
            .err()
            .unwrap()
            .code(),
        E_ABORT
    );
    state.cancelled.store(true, Ordering::Release);
    assert_eq!(
        unsafe { source.QueryContinueDrag(false, MK_LBUTTON) },
        DRAGDROP_S_CANCEL
    );
}
#[test]
fn preview_names_use_only_bounded_known_mime_extensions() {
    assert_eq!(
        preview_names(3, &["image/png".into(), "../../secret.exe".into()]).unwrap(),
        vec![
            "incoming-file-1.png",
            "incoming-file-2.bin",
            "incoming-file-3.bin"
        ]
    );
    assert!(preview_names(0, &[]).is_err());
    assert!(preview_names(65, &[]).is_err());
    assert!(preview_names(1, &["x".repeat(97)]).is_err());
}
#[test]
fn heartbeat_cannot_extend_overall_preview_bound() {
    let start = Instant::now();
    assert!(!preview_expired(
        start,
        start,
        start + Duration::from_secs(1)
    ));
    assert!(preview_expired(start, start, start + PREVIEW_LEASE));
    assert!(preview_expired(
        start,
        start + PREVIEW_LIMIT,
        start + PREVIEW_LIMIT
    ));
}
