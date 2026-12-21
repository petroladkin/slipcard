//! Weekly schedule (replaces quiet hours). Each test names its AC. The
//! names mirror ScheduleTests.swift.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::flow::PopupFlow;
use crate::scheduler::Scheduler;
use crate::settings::{self, Load, Settings};
use crate::tray_menu::{self, Item, Kind, TrayMenu};

/// Monday 2026-11-09 00:00 UTC.
const MONDAY: i64 = 1_794_182_400;
const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

/// `HH:MM` UTC, `day` days after Monday.
fn at(day: i64, hour: i64, minute: i64) -> i64 {
    MONDAY + day * 86400 + hour * 3600 + minute * 60
}

fn range(from: &str, to: &str) -> Value {
    json!({"from": from, "to": to})
}

/// Every day `from`-`to`, except the listed ones.
fn days(from: &str, to: &str, other: &[(&str, Value)]) -> Value {
    let mut all: Map<String, Value> = DAYS.iter().map(|d| (d.to_string(), range(from, to))).collect();
    for (day, value) in other {
        all.insert(day.to_string(), value.clone());
    }
    Value::Object(all)
}

fn schedule(enabled: bool, days: Value) -> Value {
    json!({"enabled": enabled, "days": days})
}

fn default_schedule() -> Value {
    schedule(false, days("08:00", "22:00", &[]))
}

fn load(file: &Value) -> Load {
    settings::parse(file.to_string().as_bytes())
}

fn with_schedule(s: Value) -> Settings {
    load(&json!({"schedule": s})).settings
}

fn scheduler(s: &Settings, now: i64) -> Scheduler {
    Scheduler::new(s, now, Box::new(|_| 0))
}

/// Drives the scheduler the way the app does: a timer at `next_fire`, then
/// `tick`. The time of the first popup, or None within eight days.
fn first_popup(s: &mut Scheduler, from: i64) -> Option<i64> {
    for _ in 0..1000 {
        let t = s.next_fire()?;
        if t > from + 8 * 86400 {
            return None;
        }
        if s.tick(t) {
            return Some(t);
        }
    }
    None
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("slipcard-schedule-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn file(&self) -> PathBuf {
        self.0.join("settings.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// What a save of these settings writes into a new file.
fn saved(s: &Settings, name: &str) -> Value {
    let dir = TempDir::new(name);
    settings::save(s, &dir.file()).unwrap();
    read(&dir.file())
}

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}

// AC-1
#[test]
fn ac1_default_schedule_is_off_every_day_08_to_22() {
    assert_eq!(saved(&Settings::default(), "default")["schedule"], default_schedule());
}

// AC-1
#[test]
fn ac1_a_schedule_with_days_off_and_crossing_ranges_is_read_and_written() {
    let mine = schedule(
        true,
        days("09:30", "18:00", &[("friday", range("18:00", "02:00")), ("sunday", json!("off"))]),
    );
    let l = load(&json!({"schedule": mine}));
    assert!(l.problems.is_empty(), "{:?}", l.problems);
    assert_eq!(saved(&l.settings, "custom")["schedule"], mine);
}

// AC-2 AC-7
#[test]
fn ac2_ac7_shared_fixture_of_next_popup_times() {
    let fixture = read(&repo("testdata/schedule/cases.json"));
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut wrong = Vec::new();
    for case in cases {
        let l = load(&json!({"intervalMinutes": case["intervalMinutes"], "schedule": case["schedule"]}));
        assert!(l.problems.is_empty(), "{}: {:?}", case["name"], l.problems);
        let start = case["start"].as_i64().unwrap();
        let before = case["utcOffset"].as_i64().unwrap();
        let change = case["offsetChange"]["at"].as_i64().zip(case["offsetChange"]["utcOffset"].as_i64());
        let offset = move |t: i64| match change {
            Some((at, after)) if t >= at => after,
            _ => before,
        };
        let mut s = Scheduler::new(&l.settings, start, Box::new(offset));
        let got = first_popup(&mut s, start);
        if got != case["expected"].as_i64() {
            wrong.push(format!("{}: expected {}, got {got:?}", case["name"], case["expected"]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// AC-2: no catch-up after an inactive stretch, one popup and then the interval.
#[test]
fn ac2_after_an_inactive_stretch_one_popup_at_the_start_then_the_interval() {
    let s = with_schedule(schedule(true, days("08:00", "22:00", &[])));
    let mut s = scheduler(&s, at(0, 21, 50));
    assert_eq!(first_popup(&mut s, at(0, 21, 50)), Some(at(1, 8, 0)));
    s.popup_closed(at(1, 8, 1));
    assert_eq!(s.next_fire(), Some(at(1, 8, 16)));
}

// AC-3
#[test]
fn ac3_next_word_now_shows_on_a_day_off_and_the_day_off_still_holds() {
    let s = with_schedule(schedule(true, days("08:00", "22:00", &[("monday", json!("off"))])));
    let mut s = scheduler(&s, at(0, 10, 0));
    assert!(s.next_word_now(at(0, 12, 0)));
    s.popup_closed(at(0, 12, 1));
    assert_eq!(first_popup(&mut s, at(0, 12, 1)), Some(at(1, 8, 0)));
}

fn quiet(enabled: bool, start: &str, end: &str) -> Value {
    json!({"quietHoursEnabled": enabled, "quietHoursStart": start, "quietHoursEnd": end,
           "cardQuery": "deck:English is:due", "mine": [1]})
}

// AC-4
#[test]
fn ac4_quiet_hours_become_their_complement_every_day() {
    for (start, end, from, to) in [("22:00", "08:00", "08:00", "22:00"), ("12:00", "13:00", "13:00", "12:00")] {
        for enabled in [true, false] {
            let l = load(&quiet(enabled, start, end));
            assert_eq!(
                saved(&l.settings, "complement")["schedule"],
                schedule(enabled, days(from, to, &[])),
                "quiet {start}-{end} enabled {enabled}"
            );
        }
    }
}

// AC-4: start == end meant "never quiet".
#[test]
fn ac4_equal_quiet_start_and_end_become_the_schedule_switched_off() {
    let l = load(&quiet(true, "08:00", "08:00"));
    let out = saved(&l.settings, "equal");
    assert_eq!(out["schedule"]["enabled"], json!(false));
    for day in DAYS {
        let d = &out["schedule"]["days"][day];
        assert!(d == "off" || d["from"] != d["to"], "{day}: zero-length range {d}");
    }
}

// AC-4
#[test]
fn ac4_saving_a_migrated_file_adds_the_schedule_and_keeps_the_old_and_unknown_keys() {
    let dir = TempDir::new("migrate");
    let old = quiet(true, "23:00", "07:00");
    fs::write(dir.file(), old.to_string()).unwrap();
    settings::save(&settings::load(&dir.file()).settings, &dir.file()).unwrap();
    let out = read(&dir.file());
    assert_eq!(out["schedule"], schedule(true, days("07:00", "23:00", &[])));
    for key in ["quietHoursEnabled", "quietHoursStart", "quietHoursEnd", "mine"] {
        assert_eq!(out[key], old[key], "{key}");
    }
}

// AC-4: the schedule wins once it exists.
#[test]
fn ac4_an_existing_schedule_wins_over_the_old_quiet_hours() {
    let mut file = quiet(true, "09:00", "20:00");
    file["schedule"] = default_schedule();
    let l = load(&file);
    // Quiet hours would hold the 10:15 popup until 20:00; the schedule is off.
    assert_eq!(scheduler(&l.settings, at(0, 10, 0)).next_fire(), Some(at(0, 10, 15)));
}

// AC-5
#[test]
fn ac5_an_invalid_schedule_is_refused_naming_the_field() {
    let bad = [
        ("tuesday", range("25:00", "22:00")),
        ("wednesday", range("08:00", "7:00")),
        ("thursday", range("09:00", "09:00")),
        ("funday", range("08:00", "22:00")),
    ];
    for (field, value) in bad {
        let d = days("08:00", "22:00", &[("monday", json!("off")), (field, value)]);
        let l = load(&json!({"intervalMinutes": 5, "schedule": schedule(true, d)}));
        assert!(
            l.problems.iter().any(|p| p.contains("schedule") && p.contains(field)),
            "{field}: {:?}",
            l.problems
        );
        // The rest of the file is read, and the schedule in effect stays the
        // last valid one (at start: the default), not half of the bad one.
        assert_eq!(l.settings.interval_minutes, 5);
        assert_eq!(saved(&l.settings, field)["schedule"], default_schedule(), "{field}");
    }
}

fn menu(s: &Settings, now: i64) -> TrayMenu {
    let flow = PopupFlow::new(scheduler(s, now));
    TrayMenu::new(&flow.tray_state(now, None, s, None, None), |_| 0)
}

fn schedule_switch(m: &TrayMenu) -> &Item {
    m.items
        .iter()
        .find(|i| matches!(i.kind, Kind::Toggle(..)) && i.title.to_lowercase().contains("schedule"))
        .unwrap_or_else(|| panic!("no schedule switch in {:?}", m.items.iter().map(|i| &i.title).collect::<Vec<_>>()))
}

// AC-6
#[test]
fn ac6_the_tray_switch_turns_the_schedule_on_and_off() {
    let dir = TempDir::new("switch");
    let week = days("09:00", "17:00", &[("sunday", json!("off"))]);
    fs::write(dir.file(), json!({"schedule": schedule(false, week.clone())}).to_string()).unwrap();
    let mut s = settings::load(&dir.file()).settings;
    for enabled in [true, false] {
        let m = menu(&s, at(0, 10, 0));
        let Kind::Toggle(action, checked) = schedule_switch(&m).kind else { unreachable!() };
        assert_eq!(checked, !enabled);
        assert!(!m.items.iter().any(|i| i.title.starts_with("Quiet hours")));
        s = tray_menu::perform(action, &s, &dir.file()).expect("a change").settings;
        assert_eq!(read(&dir.file())["schedule"], schedule(enabled, week.clone()));
    }
}

// AC-6
#[test]
fn ac6_the_status_line_says_when_the_next_popup_is_due() {
    let week = days("08:00", "22:00", &[("tuesday", range("11:30", "20:00"))]);
    let says = |s: &Settings, now: i64, time: &str| {
        menu(s, now).state_lines.iter().any(|l| l.to_lowercase().contains("next") && l.contains(time))
    };
    let on = with_schedule(schedule(true, week.clone()));
    assert!(says(&on, at(0, 3, 0), "08:00"), "{:?}", menu(&on, at(0, 3, 0)).state_lines);
    assert!(says(&on, at(0, 23, 0), "11:30"), "{:?}", menu(&on, at(0, 23, 0)).state_lines);
    let off = with_schedule(schedule(false, week));
    assert!(!says(&off, at(0, 3, 0), "08:00"));
}

// AC-8
#[test]
fn ac8_the_example_file_and_the_documents_describe_the_schedule() {
    let example = read(&repo("docs/settings.example.json"));
    assert_eq!(example["schedule"], default_schedule());
    let docs = fs::read_to_string(repo("docs/development.md")).unwrap();
    assert!(docs.contains("`schedule`"), "docs/development.md does not describe `schedule`");
    assert!(docs.contains("quietHours"), "docs/development.md does not describe the migration");
}
