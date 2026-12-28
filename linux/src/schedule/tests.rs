//! Weekly schedule (replaces quiet hours). Each test names its AC. The
//! names mirror ScheduleTests.swift.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{Range, Schedule};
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
        days("09:30", "18:00", &[("friday", range("18:59", "02:59")), ("saturday", range("08:59", "17:59")), ("sunday", json!("off"))]),
    );
    let l = load(&json!({"schedule": mine}));
    assert!(l.problems.is_empty(), "{:?}", l.problems);
    assert_eq!(saved(&l.settings, "custom")["schedule"], mine);
}

// AC-1: every weekday survives a save, as a day off and as its own range.
#[test]
fn ac1_every_weekday_round_trips_as_a_day_off_and_as_a_range() {
    for off_parity in [0, 1] {
        let week: Map<String, Value> = DAYS
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let value = if i % 2 == off_parity {
                    json!("off")
                } else {
                    range(&format!("0{i}:1{i}"), &format!("1{i}:2{i}"))
                };
                (d.to_string(), value)
            })
            .collect();
        let mine = schedule(true, Value::Object(week));
        let l = load(&json!({"schedule": mine}));
        assert!(l.problems.is_empty(), "{:?}", l.problems);
        assert_eq!(saved(&l.settings, "weekdays")["schedule"], mine);
    }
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
            continue;
        }
        if let Some(closed) = case["closedAt"].as_i64() {
            s.popup_closed(closed);
            let next = first_popup(&mut s, closed);
            if next != case["expectedAfterClose"].as_i64() {
                wrong.push(format!("{}: after close expected {}, got {next:?}", case["name"], case["expectedAfterClose"]));
            }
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

// AC-2: the popup after one closed near the end of the range waits for the
// next range.
#[test]
fn ac2_a_popup_closed_near_the_end_of_the_range_waits_for_the_next_one() {
    let s = with_schedule(schedule(true, days("08:00", "22:00", &[])));
    let mut s = scheduler(&s, at(0, 21, 0));
    assert_eq!(first_popup(&mut s, at(0, 21, 0)), Some(at(0, 21, 15)));
    s.popup_closed(at(0, 21, 50));
    assert!(!s.tick(at(0, 22, 5)), "a popup outside the range");
    assert_eq!(first_popup(&mut s, at(0, 22, 5)), Some(at(1, 8, 0)));
}

// AC-3: before and after the range of a working day.
#[test]
fn ac3_next_word_now_shows_outside_the_hours_of_a_working_day() {
    let s = with_schedule(schedule(true, days("08:00", "22:00", &[])));
    for (now, next) in [(at(0, 6, 0), at(0, 8, 0)), (at(0, 23, 0), at(1, 8, 0))] {
        let mut s = scheduler(&s, now);
        assert!(s.next_word_now(now), "{now}");
        s.popup_closed(now + 60);
        assert_eq!(first_popup(&mut s, now + 60), Some(next));
    }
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

// AC-3: with every day off no popup is ever due, the manual one still comes.
#[test]
fn ac3_next_word_now_shows_when_every_day_is_off() {
    let off: Vec<(&str, Value)> = DAYS.iter().map(|d| (*d, json!("off"))).collect();
    let s = with_schedule(schedule(true, days("08:00", "22:00", &off)));
    let mut s = scheduler(&s, at(0, 10, 0));
    for now in [at(0, 12, 0), at(2, 12, 0)] {
        assert!(s.next_word_now(now), "{now}");
        s.popup_closed(now + 60);
        assert_eq!(first_popup(&mut s, now + 60), None);
    }
}

fn quiet(enabled: bool, start: &str, end: &str) -> Value {
    json!({"quietHoursEnabled": enabled, "quietHoursStart": start, "quietHoursEnd": end,
           "cardQuery": "deck:English is:due", "mine": [1]})
}

// AC-4
#[test]
fn ac4_quiet_hours_become_their_complement_every_day() {
    for (start, end, from, to) in [
        ("22:00", "08:00", "08:00", "22:00"),
        ("12:00", "13:00", "13:00", "12:00"),
        ("22:30", "07:45", "07:45", "22:30"),
        ("12:15", "13:59", "13:59", "12:15"),
    ] {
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

// AC-4: unknown keys of every JSON type survive the migration save.
#[test]
fn ac4_the_migration_save_keeps_unknown_keys_of_every_type() {
    let dir = TempDir::new("types");
    let mut old = quiet(true, "23:00", "07:00");
    let unknown = json!({"aString": "x", "aNumber": 7, "aFraction": 2.5, "aBool": true,
                         "anObject": {"a": {"b": 1}}, "anArray": [1, "two"], "aNull": null});
    for (key, value) in unknown.as_object().unwrap() {
        old[key] = value.clone();
    }
    fs::write(dir.file(), old.to_string()).unwrap();
    settings::save(&settings::load(&dir.file()).settings, &dir.file()).unwrap();
    let out = read(&dir.file());
    assert_eq!(out["schedule"], schedule(true, days("07:00", "23:00", &[])));
    for (key, value) in unknown.as_object().unwrap() {
        assert_eq!(out.as_object().unwrap().get(key), Some(value), "{key}");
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
        ("friday", range("08:75", "22:00")),
        ("saturday", range("08:00", "21:60")),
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

// AC-5: reading the file again keeps the last valid schedule, not the default.
#[test]
fn ac5_an_invalid_schedule_on_reload_keeps_the_custom_one() {
    let custom = schedule(true, days("09:00", "17:00", &[("saturday", json!("off"))]));
    let previous = with_schedule(custom.clone());
    let d = days("08:00", "22:00", &[("tuesday", range("25:00", "22:00"))]);
    let file = json!({"intervalMinutes": 5, "schedule": schedule(true, d)});
    let l = settings::parse_keeping(file.to_string().as_bytes(), &previous);
    assert!(l.problems.iter().any(|p| p.contains("schedule") && p.contains("tuesday")), "{:?}", l.problems);
    assert_eq!(l.settings.interval_minutes, 5);
    assert_eq!(saved(&l.settings, "reload")["schedule"], custom);

    for bad in [range("08:75", "22:00"), range("08:00", "08:60")] {
        let d = days("08:00", "22:00", &[("friday", bad)]);
        let file = json!({"schedule": schedule(true, d)});
        let l = settings::parse_keeping(file.to_string().as_bytes(), &previous);
        assert!(l.problems.iter().any(|p| p.contains("schedule") && p.contains("friday")), "{:?}", l.problems);
        assert_eq!(saved(&l.settings, "reload-minute")["schedule"], custom);
    }

    // A valid one replaces it.
    let newer = schedule(false, days("10:00", "11:00", &[]));
    let l = settings::parse_keeping(json!({"schedule": newer}).to_string().as_bytes(), &previous);
    assert!(l.problems.is_empty(), "{:?}", l.problems);
    assert_eq!(saved(&l.settings, "reload-valid")["schedule"], newer);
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

// AC-6: inside a range the line gives the due popup, not the next opening.
#[test]
fn ac6_the_status_line_inside_a_range_says_the_next_due_popup() {
    let on = with_schedule(schedule(true, days("08:00", "22:00", &[])));
    let lines = menu(&on, at(0, 10, 0)).state_lines;
    assert!(lines.iter().any(|l| l.to_lowercase().contains("next") && l.contains("10:15")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("08:00")), "{lines:?}");
}

// AC-6: the due time is found across several days off.
#[test]
fn ac6_the_status_line_looks_past_several_days_off() {
    let off = json!("off");
    let week = days(
        "08:00",
        "22:00",
        &[("saturday", off.clone()), ("sunday", off.clone()), ("monday", off), ("tuesday", range("11:45", "20:00"))],
    );
    let lines = menu(&with_schedule(schedule(true, week)), at(4, 23, 0)).state_lines;
    assert!(lines.iter().any(|l| l.to_lowercase().contains("next") && l.contains("11:45")), "{lines:?}");
}

// AC-6: with every day off the line says that no popup is coming.
#[test]
fn ac6_the_status_line_says_no_next_popup_when_every_day_is_off() {
    let off: Vec<(&str, Value)> = DAYS.iter().map(|d| (*d, json!("off"))).collect();
    let week = days("08:00", "22:00", &off);
    let says = |enabled: bool| {
        let s = with_schedule(schedule(enabled, week.clone()));
        menu(&s, at(0, 10, 0)).state_lines.iter().any(|l| l.to_lowercase().contains("no next popup"))
    };
    assert!(says(true));
    assert!(!says(false));
}

// AC-8
#[test]
fn ac8_the_example_file_and_the_documents_describe_the_schedule() {
    let path = repo("docs/settings.example.json");
    let example = read(&path);
    assert_eq!(example["schedule"]["enabled"], json!(false), "the default is off");
    let week = example["schedule"]["days"].as_object().expect("schedule.days in the example");
    assert_eq!(week.len(), 7);
    assert!(week.values().any(|d| d == "off"), "the example shows no day off");
    assert!(
        week.values().any(|d| d["from"].as_str().zip(d["to"].as_str()).is_some_and(|(f, t)| t < f)),
        "the example shows no range across midnight"
    );
    let l = settings::load(&path);
    assert!(l.problems.is_empty(), "{:?}", l.problems);

    let docs = fs::read_to_string(repo("docs/development.md")).unwrap().to_lowercase();
    assert!(docs.contains("`schedule`"), "docs/development.md does not describe `schedule`");
    assert!(docs.contains("day off"), "no word on a day off");
    let migration: String = docs
        .split("\n\n")
        .filter(|p| p.contains("quiethours") || p.contains("quiet hours"))
        // One line each, without code marks, so a sentence reads as written.
        .map(|p| p.replace('`', "").split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(migration.contains("quiethours") && migration.contains("schedule"), "no migration text");
    assert!(migration.contains("schedule wins"), "the migration text does not say \"the schedule wins\"");
    assert!(
        migration.contains("complement") || migration.contains("outside the quiet hours"),
        "the migration text does not say that the active range is the complement of the quiet one"
    );
    assert!(
        migration.contains("equal") && migration.contains("off"),
        "the migration text does not say that equal start and end means off"
    );
}

// AC-2 AC-7: against a scan of every minute, around clock changes in both
// directions, at 00:00, 02:00 and 03:00 local and by one hour or a half.
#[test]
fn next_active_agrees_with_a_scan_of_every_minute() {
    let mut seed = 7u64;
    let mut random = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    let clock = |m: u64| crate::settings::ClockTime::new((m / 60) as u8, (m % 60) as u8).unwrap();
    for case in 0..400 {
        let mut week = Schedule { enabled: true, days: [None; 7] };
        for day in &mut week.days {
            if random(3) == 0 {
                // Mostly short and near the change.
                let from = random(300);
                let to = if random(2) == 0 { from + 1 + random(90) } else { random(1440) };
                *day = (from != to).then(|| Range { from: clock(from), to: clock(to) });
            }
        }
        let before = [0, 3600, 7200, 34200][random(4) as usize];
        let step = [3600, -3600, 1800, -1800][random(4) as usize];
        let change = MONDAY + 7 * 86400 + [0, 2, 3][random(3) as usize] * 3600 - before;
        let offset = |t: i64| if t < change { before } else { before + step };
        let at = change - 86400 * 8 + (random(10 * 1440) as i64) * 60;
        let expected = (0..=15 * 1440).map(|m| at + m * 60).find(|&t| week.is_active(t, offset));
        assert_eq!(week.next_active(at, offset), expected, "case {case}: {week:?} change {change} at {at}");
    }
}

// The only range of the week is in the hour that the clock change skips.
#[test]
fn next_active_looks_past_a_week_whose_only_range_is_skipped() {
    let mut week = Schedule { enabled: true, days: [None; 7] };
    week.days[0] = Schedule::from_quiet_hours(true, clock(3, 10), clock(3, 0)).days[0];
    let change = at(7, 3, 0);
    let offset = |t: i64| if t < change { 0 } else { 3600 };
    assert_eq!(week.next_active(at(0, 4, 0), offset), Some(at(14, 2, 0)));
}

fn clock(hour: u8, minute: u8) -> crate::settings::ClockTime {
    crate::settings::ClockTime::new(hour, minute).unwrap()
}

// A suspend through the night: ticks go on after the wake, and the popup
// comes at the start of the range.
#[test]
fn early_ticks_in_the_night_do_not_move_the_popup() {
    let s = with_schedule(schedule(true, days("08:00", "22:00", &[])));
    let mut s = scheduler(&s, at(0, 21, 59));
    for now in (at(0, 22, 0)..at(0, 23, 0)).chain(at(1, 7, 30)..at(1, 8, 0)).step_by(60) {
        assert!(!s.tick(now), "{now}");
        assert_eq!(s.next_fire(), Some(at(1, 8, 0)));
    }
    assert!(s.tick(at(1, 8, 0) + 1));
}
