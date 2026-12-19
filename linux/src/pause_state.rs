//! The state file of the pause, beside the settings file. It belongs to one
//! machine: nothing the app shares (Anki media, groups, settings import)
//! carries it. JSON with a `kind` of `until_resumed` or `for_an_hour` (plus
//! `until`, Unix seconds).

use crate::scheduler::Pause;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "pause-state.json";

pub fn path_beside(settings: &Path) -> PathBuf {
    settings.parent().map(Path::to_path_buf).unwrap_or_default().join(FILE_NAME)
}

/// Writes the pause; None removes the file.
pub fn save(pause: Option<Pause>, file: &Path) -> std::io::Result<()> {
    let Some(pause) = pause else {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let text = match pause {
        Pause::UntilResumed => "{\"kind\": \"until_resumed\"}\n".to_string(),
        Pause::ForAnHour { until } => format!("{{\"kind\": \"for_an_hour\", \"until\": {until}}}\n"),
    };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, file)
}

/// A missing or unreadable file means no pause.
pub fn load(file: &Path) -> Option<Pause> {
    let text = std::fs::read_to_string(file).ok()?;
    let kind = field(&text, "kind")?;
    match kind.trim_matches('"') {
        "until_resumed" => Some(Pause::UntilResumed),
        "for_an_hour" => field(&text, "until")?.parse().ok().map(|until| Pause::ForAnHour { until }),
        _ => None,
    }
}

/// The raw value of a key in a flat JSON object (no nesting, no escapes).
fn field(text: &str, key: &str) -> Option<String> {
    let body = text.trim().strip_prefix('{')?.strip_suffix('}')?;
    body.split(',').find_map(|pair| {
        let (k, v) = pair.split_once(':')?;
        (k.trim().trim_matches('"') == key).then(|| v.trim().to_string())
    })
}

/// The file the app uses: beside the local settings file.
pub fn app_path(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    path_beside(&crate::settings::default_path(env))
}
