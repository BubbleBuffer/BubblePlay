//! The steps a connect or a key rotation shows while it runs.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnStep {
    pub label: String,
    /// Evidence text on the right, e.g. relay host or "1.4 s".
    pub detail: String,
    pub status: StepStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepStatus {
    Done,
    Now,
    Failed,
    Waiting,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RotatePc {
    pub name: String,
    pub status: StepStatus,
    pub detail: String,
}
