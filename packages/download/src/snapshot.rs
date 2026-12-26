use super::{Control, Error, Job, JobData, State, effective_state};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct JobSnapshot {
    pub url: String,
    pub directory: PathBuf,
    pub rate: u32,
    pub data: JobData,
    pub resolution: Option<(u32, u32)>,
    pub status: SavedState,
    pub percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_order: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum SavedState {
    Waiting,
    Interrupted,
    Paused,
    Done,
    Failed(Error),
}

impl Job {
    pub fn last_percent(&self) -> Option<u8> {
        self.state.borrow().percent
    }

    pub fn snapshot(&self, url: &str) -> Option<JobSnapshot> {
        let control = *self.control.borrow();
        let current = effective_state(&self.state, control);
        let status = match (current.state, control) {
            (State::Cancelled, _) | (_, Control::Cancel) => return None,
            (State::Done, _) => SavedState::Done,
            (State::Failed(error), _) => SavedState::Failed(error),
            (State::Paused, _) | (_, Control::Pause) => SavedState::Paused,
            (State::Waiting, _) => SavedState::Waiting,
            (State::Running(_), _) => SavedState::Interrupted,
        };
        Some(JobSnapshot {
            url: url.to_owned(),
            directory: self.directory.clone(),
            rate: self.rate,
            data: self.data(),
            resolution: self.actual_resolution(),
            status,
            percent: current.percent,
            queue_order: current.queue_order,
        })
    }
}
