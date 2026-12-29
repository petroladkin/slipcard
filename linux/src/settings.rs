//! Slipcard's settings, read from `settings.json`. The file may hold any
//! subset of the keys; a missing or invalid value falls back to its default.
//! The keys, defaults and ranges are the same on every platform (see
//! docs/development.md and docs/settings.example.json).

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::schedule::Schedule;

/// A time of day, "HH:MM" in the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    pub hour: u8,
    pub minute: u8,
}

impl ClockTime {
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(ClockTime { hour, minute })
    }

    /// Parses "HH:MM" (24-hour clock, two digits each).
    pub fn parse(text: &str) -> Option<Self> {
        let (h, m) = text.split_once(':')?;
        let two_digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
        if !two_digits(h) || !two_digits(m) {
            return None;
        }
        ClockTime::new(h.parse().ok()?, m.parse().ok()?)
    }
}

impl fmt::Display for ClockTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub anki_connect_url: String,
    pub anki_connect_key: Option<String>,
    pub card_query: String,
    pub interval_minutes: u32,
    pub countdown_seconds: u32,
    pub schedule: Schedule,
}

pub const INTERVAL_RANGE: std::ops::RangeInclusive<u32> = 1..=1440;
pub const COUNTDOWN_RANGE: std::ops::RangeInclusive<u32> = 5..=600;

/// The keys as they appear in the file.
pub const KEYS: [&str; 6] = [
    "ankiConnectUrl",
    "ankiConnectKey",
    "cardQuery",
    "intervalMinutes",
    "countdownSeconds",
    "schedule",
];

/// What the schedule replaced; read only while the file has no `schedule`,
/// and never written.
const QUIET_KEYS: [&str; 3] = ["quietHoursEnabled", "quietHoursStart", "quietHoursEnd"];

impl Default for Settings {
    fn default() -> Self {
        Settings {
            anki_connect_url: "http://127.0.0.1:8765".into(),
            anki_connect_key: None,
            card_query: "is:due -is:suspended".into(),
            interval_minutes: 15,
            countdown_seconds: 30,
            schedule: Schedule::default(),
        }
    }
}

/// The state of the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum File {
    /// No file yet: the defaults apply, and the first save creates it.
    Missing,
    Valid,
    /// Not a JSON object: the defaults apply, and saving is refused so the
    /// file is never overwritten.
    Invalid(String),
}

/// What reading the settings file gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    pub settings: Settings,
    pub file: File,
    /// One line per key whose value was ignored, for the log.
    pub problems: Vec<String>,
}

impl Load {
    /// The first field of the schedule that is wrong, when it was refused.
    pub fn schedule_problem(&self) -> Option<&str> {
        self.problems.iter().filter_map(|p| p.split(": ").next()).find(|key| {
            *key == "schedule" || key.starts_with("schedule.")
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    ScheduleIsRefused,
    FileIsInvalid(String),
    CannotWrite(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::FileIsInvalid(reason) => write!(f, "the settings file is {reason}; not overwriting it"),
            SaveError::ScheduleIsRefused => write!(f, "the schedule in the settings file has a mistake; not overwriting it"),
            SaveError::CannotWrite(e) => write!(f, "cannot write the settings file: {e}"),
        }
    }
}

/// `SLIPCARD_SETTINGS` if set, otherwise `$XDG_CONFIG_HOME/slipcard/settings.json`,
/// falling back to `~/.config/slipcard/settings.json`.
pub fn default_path(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(p) = env("SLIPCARD_SETTINGS").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let config = env("XDG_CONFIG_HOME")
        .filter(|p| Path::new(p).is_absolute())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env("HOME").unwrap_or_default()).join(".config"));
    config.join("slipcard").join("settings.json")
}

pub fn load(path: &Path) -> Load {
    match fs::read(path) {
        Ok(data) => {
            let schedule = last_schedule(path).unwrap_or_default();
            parse_keeping(&data, &Settings { schedule, ..Settings::default() })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Load { settings: Settings::default(), file: File::Missing, problems: vec![] }
        }
        Err(_) => Load {
            settings: Settings { schedule: last_schedule(path).unwrap_or_default(), ..Settings::default() },
            file: File::Invalid("cannot be read".into()),
            problems: vec![],
        },
    }
}

pub fn parse(data: &[u8]) -> Load {
    parse_keeping(data, &Settings::default())
}

/// `parse` with the schedule to keep when the file or its schedule has a
/// mistake.
pub fn parse_keeping(data: &[u8], previous: &Settings) -> Load {
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(data) else {
        return Load {
            settings: Settings { schedule: previous.schedule, ..Settings::default() },
            file: File::Invalid("not a JSON object".into()),
            problems: vec![],
        };
    };
    let mut s = Settings::default();
    let mut problems = Vec::new();
    let mut ignore = |key: &str, expected: &str, default: &dyn fmt::Display| {
        problems.push(format!("{key}: expected {expected}; using {default}"));
    };
    let whole = |v: &Value, range: &std::ops::RangeInclusive<u32>| {
        v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| range.contains(n))
    };
    for key in KEYS {
        let Some(v) = obj.get(key) else { continue };
        match key {
            "ankiConnectUrl" => match v.as_str() {
                Some(u) if u.starts_with("http://") || u.starts_with("https://") => s.anki_connect_url = u.into(),
                _ => ignore(key, "an http:// or https:// address", &s.anki_connect_url.clone()),
            },
            "ankiConnectKey" => match v {
                Value::Null => s.anki_connect_key = None,
                Value::String(k) => s.anki_connect_key = (!k.is_empty()).then(|| k.clone()),
                _ => ignore(key, "a string or null", &"no key"),
            },
            "cardQuery" => match v.as_str() {
                Some(q) if !q.trim().is_empty() => s.card_query = q.into(),
                _ => ignore(key, "a non-empty Anki search", &s.card_query.clone()),
            },
            "intervalMinutes" => match whole(v, &INTERVAL_RANGE) {
                Some(n) => s.interval_minutes = n,
                None => ignore(key, "a whole number from 1 to 1440", &s.interval_minutes),
            },
            "countdownSeconds" => match whole(v, &COUNTDOWN_RANGE) {
                Some(n) => s.countdown_seconds = n,
                None => ignore(key, "a whole number from 5 to 600", &s.countdown_seconds),
            },
            "schedule" => {} // below
            _ => unreachable!("every key in KEYS has a branch"),
        }
    }
    if let Some(v) = obj.get("schedule") {
        match Schedule::from_json(v) {
            Ok(schedule) => s.schedule = schedule,
            Err(why) => {
                s.schedule = previous.schedule;
                problems.extend(why.into_iter().map(|w| format!("{w}; keeping the last valid schedule")));
            }
        }
    } else if has_quiet_hours(&obj) {
        s.schedule = schedule_from_quiet_hours(&obj, &mut ignore);
    }
    Load { settings: s, file: File::Valid, problems }
}

fn has_quiet_hours(obj: &Map<String, Value>) -> bool {
    QUIET_KEYS.iter().any(|k| obj.contains_key(*k))
}

/// Adds the schedule to a file that has quiet hours and no schedule, and
/// changes nothing else in it. False when there was nothing to do; quiet
/// hours with a mistake are left for the person to mend.
pub fn migrate_quiet_hours(path: &Path) -> Result<bool, SaveError> {
    let Some(Value::Object(mut obj)) = fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()) else {
        return Ok(false);
    };
    if !has_quiet_hours(&obj) || obj.contains_key("schedule") {
        return Ok(false);
    }
    let mut mistake = false;
    let schedule = schedule_from_quiet_hours(&obj, &mut |_, _, _| mistake = true);
    if mistake {
        return Ok(false);
    }
    obj.insert("schedule".into(), schedule.to_json());
    write_object(obj, path).map(|()| true)
}

/// The last valid schedule, beside the settings file: what applies at a start
/// with a schedule that has a mistake.
fn last_schedule_path(settings: &Path) -> PathBuf {
    settings.with_file_name("last-schedule.json")
}

fn last_schedule(settings: &Path) -> Option<Schedule> {
    let value: Value = serde_json::from_slice(&fs::read(last_schedule_path(settings)).ok()?).ok()?;
    Schedule::from_json(&value).ok()
}

pub fn save_last_schedule(schedule: &Schedule, settings: &Path) -> Result<(), SaveError> {
    if last_schedule(settings).as_ref() == Some(schedule) {
        return Ok(());
    }
    let Value::Object(obj) = schedule.to_json() else { unreachable!("a schedule is an object") };
    write_object(obj, &last_schedule_path(settings))
}

/// Quiet hours as they were read: off, 22:00 to 08:00, unless the file says
/// otherwise.
fn schedule_from_quiet_hours(
    obj: &Map<String, Value>,
    ignore: &mut impl FnMut(&str, &str, &dyn fmt::Display),
) -> Schedule {
    let [enabled_key, start_key, end_key] = QUIET_KEYS;
    let enabled = obj.get(enabled_key).is_some_and(|v| {
        v.as_bool().unwrap_or_else(|| {
            ignore(enabled_key, "true or false", &false);
            false
        })
    });
    let mut time = |key: &str, default: ClockTime| match obj.get(key) {
        None => default,
        Some(v) => v.as_str().and_then(ClockTime::parse).unwrap_or_else(|| {
            ignore(key, "a time \"HH:MM\"", &default);
            default
        }),
    };
    let start = time(start_key, ClockTime { hour: 22, minute: 0 });
    let end = time(end_key, ClockTime { hour: 8, minute: 0 });
    Schedule::from_quiet_hours(enabled, start, end)
}

fn file_values(s: &Settings) -> [(&'static str, Value); 6] {
    [
        ("ankiConnectUrl", Value::from(s.anki_connect_url.clone())),
        ("ankiConnectKey", s.anki_connect_key.clone().map_or(Value::Null, Value::from)),
        ("cardQuery", Value::from(s.card_query.clone())),
        ("intervalMinutes", Value::from(s.interval_minutes)),
        ("countdownSeconds", Value::from(s.countdown_seconds)),
        ("schedule", s.schedule.to_json()),
    ]
}

/// Writes `settings` to `path` atomically (a temporary file in the same
/// folder, then a rename), keeping every key the file has that Slipcard
/// does not know. Refuses to touch a file that is not a JSON object, so a
/// hand edit with a typo is never lost; for the same reason a schedule
/// with a mistake stays in the file as it is.
pub fn save(settings: &Settings, path: &Path) -> Result<(), SaveError> {
    let mut obj = Map::new();
    if path.exists() {
        match fs::read(path).ok().and_then(|d| serde_json::from_slice::<Value>(&d).ok()) {
            Some(Value::Object(existing)) => obj = existing,
            _ => return Err(SaveError::FileIsInvalid("not a readable JSON object".into())),
        }
    }
    let refused = obj.get("schedule").is_some_and(|v| Schedule::from_json(v).is_err());
    for (key, value) in file_values(settings) {
        if key == "schedule" && refused {
            continue;
        }
        obj.insert(key.into(), value);
    }
    write_object(obj, path)
}

/// Writes only what differs between `before` and `after`, so that a hand edit
/// made since the start stays: the rest of the file wins over what the app
/// has in memory. A schedule switched on or off keeps the file's days; one
/// with a mistake is not touched, which is an error after the rest is written.
pub fn save_change(before: &Settings, after: &Settings, path: &Path) -> Result<(), SaveError> {
    if !path.exists() {
        return save(after, path);
    }
    let Some(Value::Object(mut obj)) = fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()) else {
        return Err(SaveError::FileIsInvalid("not a readable JSON object".into()));
    };
    let (mut refused, mut written) = (false, false);
    for ((key, old), (_, new)) in file_values(before).into_iter().zip(file_values(after)) {
        if old == new {
            continue;
        }
        let value = match obj.get(key) {
            Some(in_file) if key == "schedule" => {
                let Ok(schedule) = Schedule::from_json(in_file) else {
                    refused = true;
                    continue;
                };
                let days = if before.schedule.days == after.schedule.days { schedule.days } else { after.schedule.days };
                Schedule { days, ..after.schedule }.to_json()
            }
            _ => new,
        };
        obj.insert(key.into(), value);
        written = true;
    }
    if written {
        write_object(obj, path)?;
    }
    if refused { Err(SaveError::ScheduleIsRefused) } else { Ok(()) }
}

fn write_object(obj: Map<String, Value>, path: &Path) -> Result<(), SaveError> {
    let write = || -> std::io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(
            ".{}.tmp",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("settings.json")
        ));
        let mut f = fs::File::create(&tmp)?;
        f.write_all(serde_json::to_string_pretty(&Value::Object(obj)).expect("a JSON map").as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().map_err(|e| SaveError::CannotWrite(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("slipcard-settings-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn settings(&self) -> PathBuf {
            self.0.join("sub").join("settings.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn object(path: &Path) -> Map<String, Value> {
        match serde_json::from_slice(&fs::read(path).unwrap()).unwrap() {
            Value::Object(o) => o,
            other => panic!("not an object: {other}"),
        }
    }

    fn defaults_load(file: File) -> Load {
        Load { settings: Settings::default(), file, problems: vec![] }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = TempDir::new("missing");
        assert_eq!(load(&dir.settings()), defaults_load(File::Missing));
    }

    #[test]
    fn empty_object_gives_defaults() {
        assert_eq!(parse(b"{}"), defaults_load(File::Valid));
    }

    /// docs/settings.example.json lists every key, all but the week at their
    /// defaults, and is read
    /// by the macOS tests too, so the platforms cannot drift apart.
    #[test]
    fn shared_example_has_every_key_at_its_default() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/settings.example.json");
        let mut l = load(&example);
        // The schedule shows a day off and a range across midnight, switched off.
        assert!(!l.settings.schedule.enabled);
        l.settings.schedule = Schedule::default();
        assert_eq!(l, defaults_load(File::Valid));
        // The macOS app still reads the quiet hours.
        let mut keys: Vec<String> =
            object(&example).keys().filter(|k| !QUIET_KEYS.contains(&k.as_str())).cloned().collect();
        let mut expected: Vec<String> = KEYS.iter().map(|k| k.to_string()).collect();
        keys.sort();
        expected.sort();
        assert_eq!(keys, expected);
    }

    #[test]
    fn reads_every_key() {
        let l = parse(
            br#"{"ankiConnectUrl": "https://anki.example:443", "ankiConnectKey": "k",
                 "cardQuery": "deck:English is:due", "intervalMinutes": 10, "countdownSeconds": 45,
                 "quietHoursEnabled": true, "quietHoursStart": "23:30", "quietHoursEnd": "07:05"}"#,
        );
        assert_eq!(l.file, File::Valid);
        assert!(l.problems.is_empty());
        assert_eq!(
            l.settings,
            Settings {
                anki_connect_url: "https://anki.example:443".into(),
                anki_connect_key: Some("k".into()),
                card_query: "deck:English is:due".into(),
                interval_minutes: 10,
                countdown_seconds: 45,
                schedule: Schedule::from_quiet_hours(
                    true,
                    ClockTime::new(23, 30).unwrap(),
                    ClockTime::new(7, 5).unwrap()
                ),
            }
        );
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let l = parse(br#"{"intervalMinutes": 5}"#);
        assert_eq!(l.settings, Settings { interval_minutes: 5, ..Settings::default() });
        assert!(l.problems.is_empty());
    }

    #[test]
    fn invalid_values_fall_back_one_by_one() {
        let l = parse(
            br#"{"ankiConnectUrl": "ftp://x", "ankiConnectKey": 5, "cardQuery": "  ",
                 "intervalMinutes": 0, "countdownSeconds": 2.5, "quietHoursEnabled": "yes",
                 "quietHoursStart": "24:00", "quietHoursEnd": "7:00"}"#,
        );
        assert_eq!(l.file, File::Valid);
        assert_eq!(l.settings, Settings::default());
        assert_eq!(l.problems.len(), 8);
        assert!(l.problems.contains(&"intervalMinutes: expected a whole number from 1 to 1440; using 15".to_string()));
    }

    #[test]
    fn booleans_are_not_numbers_and_numbers_are_not_booleans() {
        let l = parse(br#"{"intervalMinutes": true, "quietHoursEnabled": 1}"#);
        assert_eq!(l.settings, Settings::default());
        assert_eq!(l.problems.len(), 2);
    }

    #[test]
    fn empty_or_null_key_means_no_key() {
        assert_eq!(parse(br#"{"ankiConnectKey": ""}"#).settings.anki_connect_key, None);
        let l = parse(br#"{"ankiConnectKey": null}"#);
        assert_eq!(l.settings.anki_connect_key, None);
        assert!(l.problems.is_empty());
    }

    #[test]
    fn not_an_object_is_an_invalid_file() {
        for json in ["not json", "[1, 2]", "\"text\"", ""] {
            assert_eq!(parse(json.as_bytes()), defaults_load(File::Invalid("not a JSON object".into())), "{json}");
        }
    }

    #[test]
    fn clock_time_needs_two_digits_each() {
        assert_eq!(ClockTime::parse("00:00"), ClockTime::new(0, 0));
        assert_eq!(ClockTime::parse("23:59").unwrap().to_string(), "23:59");
        for bad in ["24:00", "12:60", "7:00", "07:5", "+1:00", "ab:cd", "0700", "07:00:00"] {
            assert_eq!(ClockTime::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = TempDir::new("roundtrip");
        let s = Settings {
            interval_minutes: 30,
            anki_connect_key: Some("secret".into()),
            schedule: Schedule { enabled: true, ..Schedule::default() },
            ..Settings::default()
        };
        save(&s, &dir.settings()).unwrap();
        assert_eq!(load(&dir.settings()), Load { settings: s, file: File::Valid, problems: vec![] });
    }

    #[test]
    fn save_keeps_keys_it_does_not_know() {
        let dir = TempDir::new("unknown");
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        fs::write(dir.settings(), br#"{"intervalMinutes": 5, "futureOption": {"a": [1, 2]}, "note": "mine"}"#).unwrap();
        let mut s = load(&dir.settings()).settings;
        s.schedule.enabled = true;
        save(&s, &dir.settings()).unwrap();
        let saved = object(&dir.settings());
        assert_eq!(saved["note"], "mine");
        assert_eq!(saved["futureOption"]["a"], serde_json::json!([1, 2]));
        assert_eq!(saved["intervalMinutes"], 5);
        assert_eq!(saved["schedule"]["enabled"], true);
    }

    /// Choosing another interval must not throw a mistyped week away.
    #[test]
    fn save_never_writes_over_a_schedule_with_a_mistake() {
        let dir = TempDir::new("refused");
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        fs::write(dir.settings(), br#"{"schedule": {"enabled": true, "days": {"monday": "of"}}}"#).unwrap();
        let mut s = load(&dir.settings()).settings;
        s.interval_minutes = 30;
        s.schedule.enabled = true;
        save(&s, &dir.settings()).unwrap();
        let saved = object(&dir.settings());
        assert_eq!(saved["schedule"], serde_json::json!({"enabled": true, "days": {"monday": "of"}}));
        assert_eq!(saved["intervalMinutes"], 30);
    }

    #[test]
    fn a_change_from_the_tray_keeps_what_was_edited_by_hand_since_the_start() {
        let dir = TempDir::new("by-hand");
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        let before = Settings::default();
        let mut week = Schedule::default().to_json();
        week["days"]["sunday"] = "off".into();
        let edited = serde_json::json!({"cardQuery": "deck:Mine", "ankiConnectKey": "k", "schedule": week});
        fs::write(dir.settings(), edited.to_string()).unwrap();
        save_change(&before, &Settings { interval_minutes: 30, ..before.clone() }, &dir.settings()).unwrap();
        let mut expected = edited;
        expected["intervalMinutes"] = 30.into();
        assert_eq!(Value::Object(object(&dir.settings())), expected);
        // The switch keeps the days of the file.
        let on = Settings { schedule: Schedule { enabled: true, ..before.schedule }, ..before.clone() };
        save_change(&before, &on, &dir.settings()).unwrap();
        expected["schedule"]["enabled"] = true.into();
        assert_eq!(Value::Object(object(&dir.settings())), expected);
    }

    #[test]
    fn a_start_with_a_mistyped_schedule_keeps_the_last_valid_one() {
        let dir = TempDir::new("last");
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        fs::write(dir.settings(), br#"{"schedule": {"enabled": true, "days": {}}}"#).unwrap();
        // Nothing to keep yet.
        assert_eq!(load(&dir.settings()).settings.schedule, Schedule::default());
        let mut mine = Schedule { enabled: true, ..Schedule::default() };
        mine.days[6] = None;
        save_last_schedule(&mine, &dir.settings()).unwrap();
        let l = load(&dir.settings());
        assert_eq!(l.settings.schedule, mine);
        assert_eq!(l.schedule_problem(), Some("schedule.days"));
        // A comma too many must not bring popups in the night either.
        fs::write(dir.settings(), b"{,}").unwrap();
        assert_eq!(load(&dir.settings()).settings, Settings { schedule: mine, ..Settings::default() });
        // Only for a schedule with a mistake: without one the default applies.
        fs::write(dir.settings(), b"{}").unwrap();
        let l = load(&dir.settings());
        assert_eq!((l.settings.schedule, l.schedule_problem()), (Schedule::default(), None));
    }

    #[test]
    fn the_migration_adds_the_schedule_and_changes_nothing_else() {
        let dir = TempDir::new("migrate-only");
        assert_eq!(migrate_quiet_hours(&dir.settings()), Ok(false));
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        for text in [
            "{}",
            "not json",
            r#"{"quietHoursEnabled": true, "schedule": 1}"#,
            r#"{"quietHoursEnabled": true, "quietHoursStart": "9pm"}"#,
        ] {
            fs::write(dir.settings(), text).unwrap();
            assert_eq!(migrate_quiet_hours(&dir.settings()), Ok(false), "{text}");
            assert_eq!(fs::read_to_string(dir.settings()).unwrap(), text);
        }
        // A mistake elsewhere does not stop it, and stays as it is.
        fs::write(dir.settings(), r#"{"intervalMinutes": 0, "quietHoursEnabled": true, "mine": [1]}"#).unwrap();
        assert_eq!(migrate_quiet_hours(&dir.settings()), Ok(true));
        let mut out = object(&dir.settings());
        let schedule = Schedule::from_json(&out.remove("schedule").unwrap()).unwrap();
        assert_eq!(schedule, Schedule { enabled: true, ..Schedule::default() });
        let rest = serde_json::json!({"intervalMinutes": 0, "quietHoursEnabled": true, "mine": [1]});
        assert_eq!(Value::Object(out), rest);
        assert_eq!(migrate_quiet_hours(&dir.settings()), Ok(false));
    }

    #[test]
    fn save_refuses_an_invalid_file_and_leaves_it_alone() {
        let dir = TempDir::new("invalid");
        fs::create_dir_all(dir.settings().parent().unwrap()).unwrap();
        let original = br#"{"intervalMinutes": 5,, oops"#;
        fs::write(dir.settings(), original).unwrap();
        assert_eq!(
            save(&Settings::default(), &dir.settings()),
            Err(SaveError::FileIsInvalid("not a readable JSON object".into()))
        );
        assert_eq!(fs::read(dir.settings()).unwrap(), original);
    }

    #[test]
    fn save_creates_the_folder_and_writes_every_key() {
        let dir = TempDir::new("create");
        save(&Settings::default(), &dir.settings()).unwrap();
        let saved = object(&dir.settings());
        let mut keys: Vec<&str> = saved.keys().map(String::as_str).collect();
        let mut expected = KEYS.to_vec();
        keys.sort();
        expected.sort();
        assert_eq!(keys, expected);
        assert_eq!(saved["ankiConnectKey"], Value::Null);
        assert_eq!(saved["schedule"]["days"]["sunday"]["from"], "08:00");
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(dir.settings().parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn path_follows_the_environment() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        assert_eq!(default_path(env(&[("SLIPCARD_SETTINGS", "/tmp/x/s.json")])), PathBuf::from("/tmp/x/s.json"));
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", "/cfg"), ("HOME", "/home/u")])),
            PathBuf::from("/cfg/slipcard/settings.json")
        );
        assert_eq!(
            default_path(env(&[("XDG_CONFIG_HOME", "relative"), ("HOME", "/home/u")])),
            PathBuf::from("/home/u/.config/slipcard/settings.json")
        );
        assert_eq!(default_path(env(&[("HOME", "/home/u")])), PathBuf::from("/home/u/.config/slipcard/settings.json"));
    }
}
