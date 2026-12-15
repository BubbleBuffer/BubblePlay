use super::*;

/// Main-loop authorization: map `point` against the active captured desktop,
/// check the interactive session, then start. Never run COM on the main loop.
pub struct NativeDropRequest {
    pub point: DropPoint,
    pub epoch: String,
    /// When the first offer of the drop arrived, not when its files were staged.
    pub arrived: Instant,
    pub(super) batch: DropBatch,
}
impl NativeDropRequest {
    pub(crate) fn new(batch: DropBatch, point: DropPoint, epoch: String) -> Self {
        Self {
            point,
            epoch,
            arrived: Instant::now(),
            batch,
        }
    }
    pub(crate) fn arrived_at(mut self, arrived: Instant) -> Self {
        self.arrived = arrived;
        self
    }
    pub fn reject(self, reason: &str) {
        self.batch.cancel(reason);
    }
    pub fn total_bytes(&self) -> u64 {
        self.batch.0.metas.iter().map(|meta| meta.size).sum()
    }
    pub fn preparation_required(&self) -> bool {
        self.total_bytes() >= PREPARE_NATIVE_DROP_BYTES
    }
    /// Nonblocking readiness: errors/idle limits are preserved, and every large
    /// batch slot must pass size/hash/flush verification before native startup.
    pub fn preparation_status(&self) -> std::result::Result<bool, String> {
        let state = self
            .batch
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(error) = &state.error {
            return Err(error.clone());
        }
        if self.batch.remaining(&state).is_zero() {
            return Err("drop-timeout".into());
        }
        Ok(!self.preparation_required() || state.verified.iter().all(|verified| *verified))
    }
    pub fn start(self, point: POINT) -> Result<()> {
        self.start_with_target(point, None)
    }
    pub fn start_prepared(self, target: NativeDropTarget) -> Result<()> {
        if self.preparation_status() != Ok(true) {
            self.batch.cancel("drop-not-ready");
            bail!("native contents not prepared");
        }
        self.start_with_target(target.point(), Some(target))
    }
    fn start_with_target(self, point: POINT, target: Option<NativeDropTarget>) -> Result<()> {
        {
            let mut state = self
                .batch
                .0
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.started || state.error.is_some() {
                bail!("drop already started or cancelled");
            }
            state.started = true;
        }
        let batch = self.batch.clone();
        match std::thread::Builder::new()
            .name("bubbleplay-native-drop".into())
            .spawn(move || {
                if let Err(error) = run_drop(&batch, point, target) {
                    tracing::warn!(error = %error, "native file drop failed");
                    batch.cancel("drop-failed");
                }
            }) {
            Ok(_) => Ok(()),
            Err(error) => {
                self.batch.cancel("drop-unavailable");
                Err(error.into())
            }
        }
    }
}
