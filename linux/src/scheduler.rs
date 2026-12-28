//! Decides when a popup comes. Plain logic: it never reads the clock, the
//! caller passes the time (Unix seconds) to every call, and a function gives
//! the UTC offset at an instant so quiet hours work in local time. The app
//! arms one timer at `next_fire` and calls `tick` when it fires.
//!
//! Rules (the same as the macOS app's):
//! - the first popup comes one interval after the start;
//! - the next interval starts when the popup closes, so popups never stack;
//! - pause for an hour: no popup until the hour is over, then the first one
//!   one interval after the pause ends; `resume` ends the pause at once;
//! - quiet hours: no popup inside the range (it may cross midnight); a popup
//!   due inside it moves to the end of the range;
//! - next word now shows a popup at once, also during a pause or quiet
//!   hours, and the interval restarts when that popup closes;
//! - after sleep or a long absence at most one popup comes, one interval
//!   after wake: a tick more than `LATENESS` after the due time restarts the
//!   wait instead of showing the missed popup.

use crate::settings::{ClockTime, Settings};

/// How late a tick may be (seconds) and still show the popup it was armed for.
pub const LATENESS: i64 = 60;
pub const PAUSE_LENGTH: i64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Waiting { due: i64 },
    Showing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    ForAnHour { until: i64 },
    UntilResumed,
}

pub type UtcOffset = Box<dyn Fn(i64) -> i64>;

pub struct Scheduler {
    phase: Phase,
    paused_until: Option<i64>,
    paused_until_resumed: bool,
    interval: i64,
    quiet_hours: Option<(ClockTime, ClockTime)>,
    utc_offset: UtcOffset,
}

fn interval_of(s: &Settings) -> i64 {
    i64::from(s.interval_minutes) * 60
}

fn quiet_of(s: &Settings) -> Option<(ClockTime, ClockTime)> {
    s.quiet_hours_enabled.then_some((s.quiet_hours_start, s.quiet_hours_end))
}

impl Scheduler {
    /// Starts waiting: the first popup is one interval after `now`.
    pub fn new(settings: &Settings, now: i64, utc_offset: UtcOffset) -> Self {
        let interval = interval_of(settings);
        Scheduler {
            phase: Phase::Waiting { due: now + interval },
            paused_until: None,
            paused_until_resumed: false,
            interval,
            quiet_hours: quiet_of(settings),
            utc_offset,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn interval(&self) -> i64 {
        self.interval
    }

    /// New interval or quiet hours (from the tray or the settings file);
    /// the wait restarts from `now`.
    pub fn apply(&mut self, settings: &Settings, now: i64) {
        self.interval = interval_of(settings);
        self.quiet_hours = quiet_of(settings);
        self.restart_wait(now);
    }

    /// The wait before the next popup: one interval from `now`, or from the
    /// end of the hour pause running at `now`.
    fn wait_from(&self, now: i64) -> Phase {
        Phase::Waiting { due: self.paused_until(now).unwrap_or(now) + self.interval }
    }

    fn restart_wait(&mut self, now: i64) {
        if let Phase::Waiting { .. } = self.phase {
            self.phase = self.wait_from(now);
        }
    }

    /// When the app should arm its timer next; None while a popup is shown.
    pub fn next_fire(&self) -> Option<i64> {
        let Phase::Waiting { due } = self.phase else { return None };
        if self.paused_until_resumed {
            return None;
        }
        if let Some(p) = self.paused_until {
            if due < p {
                return Some(p);
            }
        }
        Some(if self.is_quiet(due) { self.quiet_end_after(due) } else { due })
    }

    /// Called when the timer fires (or at any time). True: show a popup now.
    pub fn tick(&mut self, now: i64) -> bool {
        let Phase::Waiting { due } = self.phase else { return false };
        if self.paused_until_resumed {
            return false;
        }
        if let Some(p) = self.paused_until {
            if now < p {
                return false;
            }
            self.paused_until = None;
        }
        if now < due {
            return false;
        }
        if now - due > LATENESS {
            // Asleep or suspended through the due time: start over, no burst.
            self.phase = Phase::Waiting { due: now + self.interval };
            return false;
        }
        if self.is_quiet(now) {
            self.phase = Phase::Waiting { due: self.quiet_end_after(now) };
            return false;
        }
        self.phase = Phase::Showing;
        true
    }

    /// The popup closed (answered, closed or timed out).
    pub fn popup_closed(&mut self, now: i64) {
        self.phase = self.wait_from(now);
    }

    pub fn pause_for_an_hour(&mut self, now: i64) {
        self.paused_until_resumed = false;
        self.paused_until = Some(now + PAUSE_LENGTH);
        self.restart_wait(now);
    }

    pub fn resume(&mut self, now: i64) {
        // An hour that is already over changed the wait when it was chosen.
        let was_paused = self.is_paused(now);
        self.paused_until = None;
        self.paused_until_resumed = false;
        if was_paused {
            self.restart_wait(now);
        }
    }

    /// No popup until `resume`; "next word now" still works.
    pub fn pause_until_resumed(&mut self, _now: i64) {
        self.paused_until = None;
        self.paused_until_resumed = true;
    }

    /// The pause to keep in the state file; None when none runs at `now`.
    pub fn pause(&self, now: i64) -> Option<Pause> {
        if self.paused_until_resumed {
            return Some(Pause::UntilResumed);
        }
        self.paused_until.filter(|&p| now < p).map(|until| Pause::ForAnHour { until })
    }

    /// A pause found at start (from the state file). An hour pause already
    /// over is dropped; nothing is shown or caught up either way.
    pub fn restore(&mut self, pause: Option<Pause>, now: i64) {
        match pause {
            None => {}
            Some(Pause::UntilResumed) => self.pause_until_resumed(now),
            Some(Pause::ForAnHour { until }) => {
                if until <= now {
                    return;
                }
                self.paused_until_resumed = false;
                self.paused_until = Some(until);
                self.restart_wait(now);
            }
        }
    }

    pub fn is_paused(&self, now: i64) -> bool {
        self.paused_until_resumed || self.paused_until.is_some_and(|p| now < p)
    }

    pub fn is_paused_until_resumed(&self) -> bool {
        self.paused_until_resumed
    }

    /// When the pause running at `now` ends; None when none runs.
    pub fn paused_until(&self, now: i64) -> Option<i64> {
        self.paused_until.filter(|&p| now < p)
    }

    /// "Next word now": true unless a popup is already on screen.
    pub fn next_word_now(&mut self, _now: i64) -> bool {
        if self.phase == Phase::Showing {
            return false;
        }
        self.phase = Phase::Showing;
        true
    }

    /// The machine woke up: one interval from now before the next popup.
    pub fn did_wake(&mut self, now: i64) {
        self.restart_wait(now);
    }

    /// Whether `at` falls inside quiet hours (start included, end not; a
    /// range with start equal to end is empty).
    pub fn is_quiet(&self, at: i64) -> bool {
        let Some((start, end)) = self.quiet_hours else { return false };
        let s = i64::from(start.hour) * 60 + i64::from(start.minute);
        let e = i64::from(end.hour) * 60 + i64::from(end.minute);
        let m = (at + (self.utc_offset)(at)).rem_euclid(86400) / 60;
        if s == e {
            return false;
        }
        if s < e { m >= s && m < e } else { m >= s || m < e }
    }

    /// The first instant after `at` at which quiet hours end.
    pub fn quiet_end_after(&self, at: i64) -> i64 {
        let Some((_, end)) = self.quiet_hours else { return at };
        let local = at + (self.utc_offset)(at);
        let mut end_local = local - local.rem_euclid(86400) + (i64::from(end.hour) * 60 + i64::from(end.minute)) * 60;
        if end_local <= local {
            end_local += 86400;
        }
        // The offset at the end itself, in case a DST change lies between.
        let guess = end_local - (self.utc_offset)(at);
        end_local - (self.utc_offset)(guess)
    }
}

#[cfg(test)]
mod tests {
    //! Every test drives the scheduler with explicit times: midnight UTC of
    //! a fixed day plus minutes, and a fixed UTC offset (0 unless a test
    //! says otherwise). The names mirror the macOS tests.
    use super::*;

    const MIDNIGHT: i64 = 1_794_268_800; // 00:00 UTC

    fn at_day(hhmm: &str, day: i64) -> i64 {
        let t = ClockTime::parse(hhmm).unwrap();
        MIDNIGHT + day * 86400 + (i64::from(t.hour) * 60 + i64::from(t.minute)) * 60
    }

    fn at(hhmm: &str) -> i64 {
        at_day(hhmm, 0)
    }

    fn settings(interval: u32, quiet: Option<(&str, &str)>) -> Settings {
        let mut s = Settings { interval_minutes: interval, ..Settings::default() };
        if let Some((start, end)) = quiet {
            s.quiet_hours_enabled = true;
            s.quiet_hours_start = ClockTime::parse(start).unwrap();
            s.quiet_hours_end = ClockTime::parse(end).unwrap();
        }
        s
    }

    fn scheduler(s: &Settings, start: &str, offset: i64) -> Scheduler {
        Scheduler::new(s, at(start), Box::new(move |_| offset))
    }

    fn plain(start: &str) -> Scheduler {
        scheduler(&settings(15, None), start, 0)
    }

    // AC-1 interval, no stacking

    #[test]
    fn first_popup_comes_one_interval_after_start() {
        let mut s = plain("10:00");
        assert_eq!(s.next_fire(), Some(at("10:15")));
        assert!(!s.tick(at("10:15") - 1));
        assert!(s.tick(at("10:15")));
        assert_eq!(s.phase(), Phase::Showing);
    }

    #[test]
    fn next_interval_starts_when_the_popup_closes() {
        let mut s = plain("10:00");
        assert!(s.tick(at("10:15")));
        s.popup_closed(at("10:17"));
        assert_eq!(s.next_fire(), Some(at("10:32")));
        assert!(!s.tick(at("10:31")));
        assert!(s.tick(at("10:32")));
    }

    #[test]
    fn popups_never_stack() {
        let mut s = plain("10:00");
        assert!(s.tick(at("10:15")));
        assert_eq!(s.next_fire(), None);
        assert!(!s.tick(at("10:30")));
        assert!(!s.tick(at("10:55")));
        assert!(!s.next_word_now(at("10:56")));
    }

    #[test]
    fn settings_change_restarts_the_wait() {
        let mut s = plain("10:00");
        s.apply(&settings(5, None), at("10:10"));
        assert_eq!(s.next_fire(), Some(at("10:15")));
        assert_eq!(s.interval(), 300);
    }

    // AC-2 pause

    #[test]
    fn pause_for_an_hour_holds_popups_until_the_hour_is_over() {
        let mut s = plain("10:00");
        s.pause_for_an_hour(at("10:05"));
        assert!(s.is_paused(at("11:04")));
        for minute in ["10:15", "10:30", "10:45", "11:00", "11:04"] {
            assert!(!s.tick(at(minute)), "{minute}");
        }
        assert!(!s.is_paused(at("11:05")));
    }

    #[test]
    fn after_the_pause_the_normal_interval_resumes() {
        let mut s = plain("10:00");
        s.pause_for_an_hour(at("10:05"));
        // The pause ends at 11:05; the first popup one interval later.
        assert_eq!(s.next_fire(), Some(at("11:20")));
        assert!(!s.tick(at("11:19")));
        assert!(s.tick(at("11:20")));
    }

    #[test]
    fn resume_ends_the_pause_at_once() {
        let mut s = plain("10:00");
        s.pause_for_an_hour(at("10:05"));
        s.resume(at("10:20"));
        assert!(!s.is_paused(at("10:20")));
        assert_eq!(s.next_fire(), Some(at("10:35")));
        assert!(s.tick(at("10:35")));
    }

    #[test]
    fn pause_during_a_popup_keeps_it_and_holds_the_next_one() {
        let mut s = plain("10:00");
        assert!(s.tick(at("10:15")));
        s.pause_for_an_hour(at("10:16"));
        s.popup_closed(at("10:17"));
        assert!(!s.tick(at("10:32")));
        assert!(!s.tick(at("11:15")));
        // One interval after the pause ends, as when it is chosen between popups.
        assert_eq!(s.next_fire(), Some(at("11:31")));
        assert!(!s.tick(at("11:16")));
        assert!(s.tick(at("11:31")));
    }

    // AC-3 quiet hours

    #[test]
    fn no_popup_inside_quiet_hours() {
        let mut s = scheduler(&settings(15, Some(("12:00", "13:00"))), "11:50", 0);
        assert!(s.is_quiet(at("12:00")));
        assert!(s.is_quiet(at("12:59")));
        assert!(!s.is_quiet(at("13:00")));
        assert!(!s.tick(at("12:05")));
    }

    #[test]
    fn range_across_midnight_is_quiet_on_both_sides() {
        let s = scheduler(&settings(15, Some(("22:00", "08:00"))), "21:00", 0);
        assert!(s.is_quiet(at("22:00")));
        assert!(s.is_quiet(at("23:30")));
        assert!(s.is_quiet(at_day("03:00", 1)));
        assert!(s.is_quiet(at_day("07:59", 1)));
        assert!(!s.is_quiet(at_day("08:00", 1)));
        assert!(!s.is_quiet(at("12:00")));
        assert!(!s.is_quiet(at("21:59")));
    }

    #[test]
    fn popup_due_inside_quiet_hours_moves_to_their_end() {
        let mut s = scheduler(&settings(15, Some(("22:00", "08:00"))), "21:50", 0);
        // Due at 22:05, inside the range: moved to 08:00 the next day.
        assert_eq!(s.next_fire(), Some(at_day("08:00", 1)));
        assert!(!s.tick(at("22:05")));
        assert_eq!(s.next_fire(), Some(at_day("08:00", 1)));
        assert!(s.tick(at_day("08:00", 1)));
    }

    #[test]
    fn due_after_midnight_inside_the_range_moves_to_that_morning() {
        let s = scheduler(&settings(30, Some(("22:00", "08:00"))), "02:00", 0);
        assert_eq!(s.next_fire(), Some(at("08:00")));
    }

    #[test]
    fn quiet_hours_off_means_never_quiet() {
        let mut s = plain("21:50");
        assert!(!s.is_quiet(at("23:00")));
        assert!(s.tick(at("22:05")));
    }

    #[test]
    fn equal_start_and_end_is_never_quiet() {
        let s = scheduler(&settings(15, Some(("08:00", "08:00"))), "07:00", 0);
        assert!(!s.is_quiet(at("08:00")));
        assert!(!s.is_quiet(at("20:00")));
    }

    #[test]
    fn quiet_hours_use_local_time() {
        // UTC+2: 20:30 UTC is 22:30 local, inside 22:00-08:00; the range
        // ends at 08:00 local = 06:00 UTC.
        let s = scheduler(&settings(15, Some(("22:00", "08:00"))), "20:15", 7200);
        assert!(s.is_quiet(at("20:30")));
        assert!(!s.is_quiet(at("19:30")));
        assert_eq!(s.next_fire(), Some(at_day("06:00", 1)));
    }

    // AC-4 next word now

    #[test]
    fn next_word_now_shows_at_once() {
        let mut s = plain("10:00");
        assert!(s.next_word_now(at("10:01")));
        assert_eq!(s.phase(), Phase::Showing);
    }

    #[test]
    fn next_word_now_works_during_a_pause() {
        let mut s = plain("10:00");
        s.pause_for_an_hour(at("10:01"));
        assert!(s.next_word_now(at("10:02")));
        s.popup_closed(at("10:03"));
        // The pause still holds the regular popups.
        assert!(s.is_paused(at("10:20")));
        assert!(!s.tick(at("10:18")));
    }

    #[test]
    fn next_word_now_works_during_quiet_hours() {
        let mut s = scheduler(&settings(15, Some(("22:00", "08:00"))), "22:30", 0);
        assert!(s.next_word_now(at("23:00")));
    }

    #[test]
    fn next_word_now_restarts_the_interval() {
        let mut s = plain("10:00");
        assert!(s.next_word_now(at("10:10")));
        s.popup_closed(at("10:11"));
        assert_eq!(s.next_fire(), Some(at("10:26")));
        assert!(!s.tick(at("10:15")));
    }

    // AC-5 sleep and absence

    #[test]
    fn after_sleep_at_most_one_popup_one_interval_after_wake() {
        let mut s = plain("10:00");
        // Asleep 10:05-13:00: five popups were missed; none is shown at wake.
        assert!(!s.tick(at("13:00")));
        assert_eq!(s.next_fire(), Some(at("13:15")));
        assert!(!s.tick(at("13:10")));
        assert!(s.tick(at("13:15")));
        assert!(!s.tick(at("13:16")));
    }

    #[test]
    fn did_wake_restarts_the_wait() {
        let mut s = plain("10:00");
        s.did_wake(at("10:12"));
        assert_eq!(s.next_fire(), Some(at("10:27")));
    }

    #[test]
    fn slightly_late_timer_still_shows() {
        let mut s = plain("10:00");
        assert!(s.tick(at("10:15") + 59));
    }

    #[test]
    fn late_timer_after_quiet_hours_waits_one_interval() {
        let mut s = scheduler(&settings(15, Some(("22:00", "08:00"))), "21:50", 0);
        // The machine slept through the night and wakes at 09:30.
        assert!(!s.tick(at_day("09:30", 1)));
        assert_eq!(s.next_fire(), Some(at_day("09:45", 1)));
    }
}

/// The two pauses (for an hour, until resumed). The names mirror the macOS
/// PauseTests, which read the same fixture, testdata/pause/rules.json.
#[cfg(test)]
mod pause_tests {
    use super::*;
    use crate::pause_state;
    use serde_json::Value;
    use std::path::{Path, PathBuf};

    const T0: i64 = 1_794_268_800;

    #[test]
    fn ac6_doc_check_ignores_comments_and_code() {
        let hidden = "<!-- Pause for an hour: nothing comes until Resume ends it, a long enough sentence -->\n```\nPause for an hour and then a long enough line in a code fence, resume popup\n```\n";
        assert!(!describes(hidden, "pause for an hour", &["hour", "popup", "resume"]));
        let bare = "Pause for an hour\n";
        assert!(!describes(bare, "pause for an hour", &["hour", "popup", "resume"]));
        let ok = "- Pause for an hour: no popup comes until the hour is over, or Resume.\n";
        assert!(describes(ok, "pause for an hour", &["hour", "popup", "resume"]));
    }

    fn plain() -> Scheduler {
        Scheduler::new(&Settings::default(), T0, Box::new(|_| 0))
    }

    fn repo_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("slipcard-pause-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // AC-2 restart

    #[test]
    fn ac2_pause_survives_restart_through_the_state_file() {
        let dir = temp_dir("roundtrip");
        let file = pause_state::path_beside(&dir.join("settings.json"));
        pause_state::save(Some(Pause::UntilResumed), &file).unwrap();
        assert_eq!(pause_state::load(&file), Some(Pause::UntilResumed));
        pause_state::save(Some(Pause::ForAnHour { until: T0 + 3700 }), &file).unwrap();
        assert_eq!(pause_state::load(&file), Some(Pause::ForAnHour { until: T0 + 3700 }));
        pause_state::save(None, &file).unwrap();
        assert_eq!(pause_state::load(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ac2_state_file_sits_beside_the_settings_file_not_in_it() {
        let dir = temp_dir("beside");
        let settings_file = dir.join("settings.json");
        crate::settings::save(&Settings::default(), &settings_file).unwrap();
        let before = std::fs::read(&settings_file).unwrap();
        let file = pause_state::path_beside(&settings_file);
        assert_eq!(file.parent(), settings_file.parent());
        assert_ne!(file.file_name(), settings_file.file_name());
        pause_state::save(Some(Pause::UntilResumed), &file).unwrap();
        assert_eq!(std::fs::read(&settings_file).unwrap(), before);
        assert!(file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ac2_missing_or_broken_state_file_means_no_pause() {
        let dir = temp_dir("broken");
        let file = dir.join("state.json");
        assert_eq!(pause_state::load(&file), None);
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(pause_state::load(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ac2_scheduler_reports_the_pause_for_the_state_file() {
        let mut s = plain();
        assert_eq!(s.pause(T0), None);
        s.pause_until_resumed(T0 + 10);
        assert_eq!(s.pause(T0 + 99_999), Some(Pause::UntilResumed));
        s.resume(T0 + 20);
        assert_eq!(s.pause(T0 + 20), None);
        s.pause_for_an_hour(T0 + 100);
        assert_eq!(s.pause(T0 + 200), Some(Pause::ForAnHour { until: T0 + 3700 }));
        assert_eq!(s.pause(T0 + 3700), None);
    }

    #[test]
    fn ac3_app_pause_state_is_the_per_machine_file_beside_the_local_settings() {
        let dir = temp_dir("app-path");
        let settings_file = dir.join("settings.json");
        let sp = settings_file.to_string_lossy().to_string();
        let env = |pairs: Vec<(&'static str, String)>| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone())
        };
        let path = pause_state::app_path(env(vec![("SLIPCARD_SETTINGS", sp.clone())]));
        assert_eq!(path, pause_state::path_beside(&crate::settings::default_path(env(vec![("SLIPCARD_SETTINGS", sp)]))));
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert_ne!(path.file_name(), settings_file.file_name());
        // Another machine's settings location gives another pause file.
        let other = temp_dir("app-path-other");
        let other_path =
            pause_state::app_path(env(vec![("SLIPCARD_SETTINGS", other.join("settings.json").to_string_lossy().to_string())]));
        assert_ne!(other_path, path);
        // Without the override: beside the default local settings file.
        let home_env = || env(vec![("HOME", "/home/u".to_string())]);
        let home = pause_state::app_path(home_env());
        assert_eq!(home.parent(), crate::settings::default_path(home_env()).parent());
        assert_ne!(home.file_name(), settings_file.file_name());
        // Not a file the app syncs through Anki (media folder, groups file).
        for p in [&path, &home] {
            let low = p.to_string_lossy().to_lowercase();
            assert!(!low.contains("media") && !low.contains("groups"), "{low}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn ac3_nothing_imported_from_elsewhere_changes_the_local_pause() {
        let dir = temp_dir("imported");
        let settings_file = dir.join("settings.json");
        let sp = settings_file.to_string_lossy().to_string();
        let file = pause_state::app_path(move |k: &str| (k == "SLIPCARD_SETTINGS").then(|| sp.clone()));
        pause_state::save(Some(Pause::ForAnHour { until: T0 + 3700 }), &file).unwrap();
        // Settings arriving from another machine leave the local pause alone,
        // on disk and in memory.
        let imported = Settings { interval_minutes: 30, ..Settings::default() };
        crate::settings::save(&imported, &settings_file).unwrap();
        assert_eq!(pause_state::load(&file), Some(Pause::ForAnHour { until: T0 + 3700 }));
        let mut s = plain();
        s.pause_for_an_hour(T0 + 100);
        s.apply(&imported, T0 + 200);
        assert_eq!(s.pause(T0 + 300), Some(Pause::ForAnHour { until: T0 + 3700 }));
        let mut forever = plain();
        forever.pause_until_resumed(T0 + 10);
        forever.apply(&imported, T0 + 20);
        assert_eq!(forever.pause(T0 + 99_999), Some(Pause::UntilResumed));
        // A remote machine's paused state file does not pause this one.
        let remote = temp_dir("imported-remote");
        pause_state::save(Some(Pause::UntilResumed), &pause_state::path_beside(&remote.join("settings.json"))).unwrap();
        assert_eq!(pause_state::load(&file), Some(Pause::ForAnHour { until: T0 + 3700 }));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&remote);
    }

    // AC-3 per machine

    #[test]
    fn ac3_pause_on_one_machine_leaves_the_other_unpaused() {
        let a_dir = temp_dir("machine-a");
        let b_dir = temp_dir("machine-b");
        let a_file = pause_state::path_beside(&a_dir.join("settings.json"));
        let b_file = pause_state::path_beside(&b_dir.join("settings.json"));
        pause_state::save(Some(Pause::UntilResumed), &a_file).unwrap();
        assert_eq!(pause_state::load(&b_file), None);

        let mut a = plain();
        let mut b = plain();
        a.pause_until_resumed(T0 + 10);
        assert_eq!(b.pause(T0 + 20), None);
        assert!(b.tick(T0 + 900));
        assert!(!a.tick(T0 + 900));
        let _ = std::fs::remove_dir_all(&a_dir);
        let _ = std::fs::remove_dir_all(&b_dir);
    }

    #[test]
    fn ac3_hour_pause_on_one_machine_leaves_the_other_unpaused() {
        let a_dir = temp_dir("hour-machine-a");
        let b_dir = temp_dir("hour-machine-b");
        let a_file = pause_state::path_beside(&a_dir.join("settings.json"));
        let b_file = pause_state::path_beside(&b_dir.join("settings.json"));
        pause_state::save(Some(Pause::ForAnHour { until: T0 + 3700 }), &a_file).unwrap();
        assert_eq!(pause_state::load(&a_file), Some(Pause::ForAnHour { until: T0 + 3700 }));
        assert_eq!(pause_state::load(&b_file), None);

        let mut a = plain();
        let mut b = plain();
        a.pause_for_an_hour(T0 + 100);
        assert_eq!(b.pause(T0 + 200), None);
        assert!(b.tick(T0 + 900));
        assert!(!a.tick(T0 + 900));
        let _ = std::fs::remove_dir_all(&a_dir);
        let _ = std::fs::remove_dir_all(&b_dir);
    }

    #[test]
    fn ac3_pause_is_not_a_part_of_the_settings() {
        let example = std::fs::read_to_string(repo_file("docs/settings.example.json")).unwrap();
        assert!(!example.to_lowercase().contains("pause"));
    }

    // AC-5 next word now, no catch-up

    #[test]
    fn ac5_next_word_now_during_either_pause() {
        let mut s = plain();
        s.pause_until_resumed(T0 + 10);
        assert!(s.next_word_now(T0 + 20));
        s.popup_closed(T0 + 50);
        s.pause_for_an_hour(T0 + 60);
        assert!(s.next_word_now(T0 + 70));
    }

    #[test]
    fn ac5_resume_after_until_resumed_waits_one_interval_no_catch_up() {
        let mut s = plain();
        s.pause_until_resumed(T0 + 10);
        s.resume(T0 + 200_000);
        assert_eq!(s.next_fire(), Some(T0 + 200_900));
        assert!(!s.tick(T0 + 200_899));
        assert!(s.tick(T0 + 200_900));
    }

    #[test]
    fn ac5_restored_pause_shows_nothing_at_start() {
        let mut s = plain();
        s.restore(Some(Pause::UntilResumed), T0);
        assert_eq!(s.next_fire(), None);
        assert!(!s.tick(T0 + 900));
        s.restore(Some(Pause::ForAnHour { until: T0 + 3000 }), T0);
        assert_eq!(s.next_fire(), Some(T0 + 3900));
    }

    // AC-6 shared fixture and documents

    #[test]
    fn ac6_shared_fixture_rules() {
        let text = std::fs::read_to_string(repo_file("testdata/pause/rules.json")).unwrap();
        let root: Value = serde_json::from_str(&text).unwrap();
        let default_interval = root["interval_seconds"].as_i64().unwrap();
        let cases = root["cases"].as_array().unwrap();
        assert!(cases.len() >= 14);
        let mut intervals = std::collections::BTreeSet::new();
        // transition kind -> intervals it ran at, classified from the steps
        let mut transitions: std::collections::BTreeMap<&str, std::collections::BTreeSet<i64>> = Default::default();

        for c in cases {
            let name = c["name"].as_str().unwrap();
            let interval = c["interval_seconds"].as_i64().unwrap_or(default_interval);
            intervals.insert(interval);
            let settings = Settings { interval_minutes: (interval / 60) as u32, ..Settings::default() };
            let start = T0 + c["start"].as_i64().unwrap_or(0);
            let mut s = Scheduler::new(&settings, start, Box::new(|_| 0));
            if let Some(r) = c.get("restored_pause") {
                let pause = match r["kind"].as_str().unwrap() {
                    "until_resumed" => Pause::UntilResumed,
                    "for_an_hour" => Pause::ForAnHour { until: T0 + r["until"].as_i64().unwrap() },
                    other => panic!("{name}: unknown restored pause {other}"),
                };
                s.restore(Some(pause), start);
            }
            // what the case believes is running: None, forever, or the hour's end
            let mut running: Option<(bool, i64)> = c.get("restored_pause").map(|r| match r["kind"].as_str().unwrap() {
                "until_resumed" => (true, 0),
                _ => (false, r["until"].as_i64().unwrap()),
            });
            for (i, step) in c["steps"].as_array().unwrap().iter().enumerate() {
                let at_s = step["at"].as_i64().unwrap();
                match step["do"].as_str().unwrap() {
                    "pause_for_an_hour" => running = Some((false, at_s + 3600)),
                    "pause_until_resumed" => running = Some((true, 0)),
                    "resume" => {
                        if let Some((forever, until)) = running {
                            let kind = if forever {
                                "resume from until resumed"
                            } else if at_s < until {
                                "resume from an hour pause"
                            } else {
                                "resume after the hour"
                            };
                            transitions.entry(kind).or_default().insert(interval);
                        }
                        running = None;
                    }
                    "tick" if step["expect"].as_bool() == Some(true) => {
                        if let Some((false, until)) = running {
                            if at_s >= until {
                                transitions.entry("hour pause expiry").or_default().insert(interval);
                            }
                        }
                        running = None;
                    }
                    _ => {}
                }
                let at = T0 + at_s;
                let label = format!("{name} step {i}");
                let expect = step["expect"].as_bool();
                match step["do"].as_str().unwrap() {
                    "pause_for_an_hour" => s.pause_for_an_hour(at),
                    "pause_until_resumed" => s.pause_until_resumed(at),
                    "resume" => s.resume(at),
                    "popup_closed" => s.popup_closed(at),
                    "did_wake" => s.did_wake(at),
                    "set_interval" => {
                        let minutes = (step["seconds"].as_i64().unwrap() / 60) as u32;
                        s.apply(&Settings { interval_minutes: minutes, ..Settings::default() }, at);
                    }
                    "next_word_now" => assert_eq!(Some(s.next_word_now(at)), expect, "{label}"),
                    "tick" => assert_eq!(Some(s.tick(at)), expect, "{label}"),
                    other => panic!("{label}: unknown step {other}"),
                }
                if let Some(want) = step.get("next_fire") {
                    assert_eq!(s.next_fire(), want.as_i64().map(|n| T0 + n), "{label}: next fire");
                }
            }
        }
        // AC-5: more than one interval is exercised, so 900 s cannot be hard-coded.
        assert!(intervals.contains(&300) && intervals.contains(&900) && intervals.contains(&2700), "{intervals:?}");
        // AC-5, AC-6: every transition runs at each of the three intervals.
        for kind in ["resume from until resumed", "resume from an hour pause", "hour pause expiry"] {
            let got = transitions.get(kind).cloned().unwrap_or_default();
            assert!([300, 900, 2700].iter().all(|i| got.contains(i)), "{kind}: {got:?}");
        }
    }

    /// Visible prose only: no HTML comments, no fenced code.
    fn visible_blocks(text: &str) -> Vec<String> {
        let mut text = text.to_string();
        while let Some(a) = text.find("<!--") {
            let end = text[a..].find("-->").map(|e| a + e + 3).unwrap_or(text.len());
            text.replace_range(a..end, "");
        }
        let mut blocks = vec![String::new()];
        let mut fenced = false;
        for line in text.lines() {
            let t = line.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
            let item = t.starts_with("- ") || t.starts_with("* ") || (digits > 0 && t[digits..].starts_with(". "));
            if fenced || t.is_empty() || item {
                if !blocks.last().unwrap().is_empty() {
                    blocks.push(String::new());
                }
                if fenced || t.is_empty() {
                    continue;
                }
            }
            let last = blocks.last_mut().unwrap();
            last.push(' ');
            last.push_str(t);
        }
        blocks.into_iter().map(|b| b.to_lowercase()).collect()
    }

    /// A visible block names `phrase` and says more than the name: what it does.
    fn describes(text: &str, phrase: &str, any_of: &[&str]) -> bool {
        visible_blocks(text).iter().any(|b| {
            b.contains(phrase) && {
                let rest = b.replace(phrase, "");
                rest.trim().len() >= 40 && any_of.iter().any(|w| rest.contains(w))
            }
        })
    }

    #[test]
    fn ac6_documents_describe_both_pauses() {
        for name in ["README.md", "docs/architecture.md", "docs/development.md"] {
            let text = std::fs::read_to_string(repo_file(name)).unwrap();
            assert!(describes(&text, "pause for an hour", &["hour", "popup", "resume"]), "{name}: pause for an hour");
            assert!(describes(&text, "pause until resumed", &["resume", "popup"]), "{name}: pause until resumed");
        }
    }
}
