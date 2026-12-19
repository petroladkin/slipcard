//! The state file of the pause, beside the settings file (stub).

use crate::scheduler::Pause;
use std::path::{Path, PathBuf};

pub fn path_beside(settings: &Path) -> PathBuf {
    settings.to_path_buf()
}

pub fn save(_pause: Option<Pause>, _file: &Path) -> std::io::Result<()> {
    Ok(())
}

pub fn load(_file: &Path) -> Option<Pause> {
    Some(Pause::UntilResumed)
}

/// The file the app uses (stub).
pub fn app_path(_env: impl Fn(&str) -> Option<String>) -> PathBuf {
    PathBuf::from("/")
}
