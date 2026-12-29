//! The tray menu as plain data: the StatusNotifierItem tray is built from
//! it, and the tests read it. Same rules as TrayMenu.swift.

use std::path::Path;

use crate::anki::State;
use crate::schedule::Schedule;
use crate::settings::{self, SaveError, Settings, INTERVAL_RANGE};

/// What the tray menu can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NextWordNow,
    /// Leaves time to switch to another app and start typing.
    NextWordSoon,
    Pause,
    PauseUntilResumed,
    Resume,
    ToggleSchedule,
    SetInterval(u32),
    OpenSettings,
    /// Starts Slipcard when the user logs in, or stops doing so.
    ToggleStartAtLogin,
    Quit,
}

impl Action {
    /// The actions by a name for the command line (`--tray-action
    /// interval:30`, `schedule`, `start-at-login`).
    pub fn from_command_line(text: &str) -> Option<Action> {
        if text == "schedule" {
            return Some(Action::ToggleSchedule);
        }
        if text == "start-at-login" {
            return Some(Action::ToggleStartAtLogin);
        }
        text.strip_prefix("interval:").and_then(|n| n.parse().ok()).map(Action::SetInterval)
    }

    /// The settings after this action, or None when it does not change them
    /// (or would make them invalid).
    pub fn applied(self, settings: &Settings) -> Option<Settings> {
        let mut s = settings.clone();
        match self {
            Action::ToggleSchedule => s.schedule.enabled = !s.schedule.enabled,
            Action::SetInterval(m) if INTERVAL_RANGE.contains(&m) && m != s.interval_minutes => {
                s.interval_minutes = m
            }
            _ => return None,
        }
        Some(s)
    }
}

/// A settings change from the tray: applied, then written to the file. The
/// tray and `slipcard --tray-action` both go through here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The settings now in effect (in memory even if not written).
    pub settings: Settings,
    /// What of them the file has: a change that could not be written is
    /// written with the next one.
    pub saved: Settings,
    /// Why the file was not written, for the tray; None when it was.
    pub save_problem: Option<String>,
}

/// None when `action` does not change the settings.
pub fn perform(action: Action, on: &Settings, file: &Path) -> Option<Change> {
    perform_since(on, action, on, file)
}

/// `perform` when the file last had `saved`, which may lag behind `on`.
pub fn perform_since(saved: &Settings, action: Action, on: &Settings, file: &Path) -> Option<Change> {
    let changed = action.applied(on)?;
    let result = settings::save_change(saved, &changed, file);
    let saved = match result {
        Ok(()) => changed.clone(),
        Err(SaveError::ScheduleIsRefused) => Settings { schedule: saved.schedule, ..changed.clone() },
        Err(_) => saved.clone(),
    };
    let save_problem = match result {
        Ok(()) => None,
        Err(SaveError::FileIsInvalid(_)) => Some("Not saved: the settings file is invalid".to_string()),
        Err(SaveError::ScheduleIsRefused) => {
            Some("Not saved: the schedule in the settings file has a mistake".to_string())
        }
        Err(SaveError::CannotWrite(_)) => Some("Not saved: the settings file cannot be written".to_string()),
    };
    Some(Change { settings: changed, saved, save_problem })
}

/// Whether Slipcard starts at login, as the system reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginItem {
    /// Not possible from this copy.
    Unavailable,
    Off,
    On,
    /// Registered, but the user has to allow it (macOS); kept for the same
    /// model as TrayMenu.swift, never set on Linux.
    #[allow(dead_code)]
    NeedsApproval,
}

/// What the tray shows; the app fills it from the scheduler, the last fetch
/// and the settings. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub anki: State,
    /// Cards matching the search, as of the last check; None when unknown.
    pub due_count: Option<usize>,
    /// Set while a pause runs.
    pub paused_until: Option<i64>,
    /// Set while a pause until resumed runs.
    pub paused_until_resumed: bool,
    /// The settings file cannot be used (its menu warning).
    pub settings_warning: Option<String>,
    /// The last change from the tray could not be written.
    pub save_problem: Option<String>,
    /// The last change of the pause could not be written to its state file.
    pub pause_problem: Option<String>,
    pub settings: Settings,
    pub start_at_login: LoginItem,
    /// The last Start at login change failed.
    pub login_problem: Option<String>,
    /// The settings file could not be opened from the menu.
    pub open_problem: Option<String>,
    /// The line for "this machine is not the active one", when it holds.
    pub inactive_machine: Option<String>,
    /// When the next popup comes, while the schedule is on.
    pub schedule_line: Option<String>,
    /// The line for demo mode, when it holds.
    pub demo_mode: Option<String>,
}

impl Default for TrayState {
    fn default() -> Self {
        TrayState {
            anki: State::Unknown,
            due_count: None,
            paused_until: None,
            paused_until_resumed: false,
            settings_warning: None,
            save_problem: None,
            pause_problem: None,
            settings: Settings::default(),
            start_at_login: LoginItem::Unavailable,
            login_problem: None,
            open_problem: None,
            inactive_machine: None,
            schedule_line: None,
            demo_mode: None,
        }
    }
}

/// Status kinds, in the order their lines come .
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    DemoMode,
    OutsideSchedule,
    Pause,
    InactiveMachine,
    AnkiFailure,
}

#[allow(dead_code)]
impl StatusKind {
    pub const ALL: [StatusKind; 5] = [
        StatusKind::AnkiFailure,
        StatusKind::InactiveMachine,
        StatusKind::Pause,
        StatusKind::OutsideSchedule,
        StatusKind::DemoMode,
    ];

    pub fn ordered(mut kinds: Vec<StatusKind>) -> Vec<StatusKind> {
        kinds.sort_by_key(|k| Self::ALL.iter().position(|a| a == k));
        kinds
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A line of state, not clickable.
    Info,
    Action(Action),
    /// A switch; `checked` shows its state.
    Toggle(Action, bool),
    Submenu(Vec<Item>),
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub kind: Kind,
    /// False for an item that is shown greyed out and cannot be chosen.
    pub enabled: bool,
}

impl Item {
    fn new(title: impl Into<String>, kind: Kind) -> Item {
        Item { title: title.into(), kind, enabled: true }
    }

    fn separator() -> Item {
        Item::new("", Kind::Separator)
    }
}

pub const INTERVAL_CHOICES: [u32; 5] = [5, 10, 15, 30, 60];

/// The menu's warning about the settings file: it cannot be used at all, or
/// its schedule has a mistake.
pub fn settings_warning(load: &settings::Load) -> Option<String> {
    if let settings::File::Invalid(_) = load.file {
        let kept = load.settings.schedule != Schedule::default();
        let schedule = if kept { " and the last valid schedule" } else { "" };
        return Some(format!("Settings file is invalid: using the defaults{schedule}"));
    }
    load.schedule_problem().map(|field| format!("Mistake in {field}: keeping the last valid schedule"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenu {
    pub items: Vec<Item>,
    /// The icon changes when Anki is not reachable.
    pub icon_dimmed: bool,
    /// The state lines alone, also used as the tooltip.
    pub state_lines: Vec<String>,
}

impl TrayMenu {
    pub fn new(state: &TrayState, utc_offset: impl Fn(i64) -> i64) -> TrayMenu {
        let clock = |t: i64| {
            let minute = (t + utc_offset(t)).rem_euclid(86400) / 60;
            format!("{:02}:{:02}", minute / 60, minute % 60)
        };
        let mut lines = Vec::new();
        lines.extend(state.settings_warning.clone());
        lines.extend(state.save_problem.clone());
        lines.extend(state.pause_problem.clone());
        lines.extend(state.login_problem.clone());
        lines.extend(state.open_problem.clone());
        // Agreed order (StatusKind): Anki failure, inactive machine, pause,
        // outside the schedule, demo mode.
        lines.push(state.anki.to_string());
        if let (State::Connected, Some(n)) = (&state.anki, state.due_count) {
            lines.push(match n {
                0 => "No cards due".to_string(),
                1 => "1 card due".to_string(),
                n => format!("{n} cards due"),
            });
        }
        lines.extend(state.inactive_machine.clone());
        // An hour pause is never called "until resumed", even if both are set.
        if let Some(t) = state.paused_until {
            lines.push(format!("Paused until {}", clock(t)));
        } else if state.paused_until_resumed {
            lines.push("Paused until resumed".to_string());
        }
        lines.extend(state.schedule_line.clone());
        lines.extend(state.demo_mode.clone());

        let s = &state.settings;
        let mut minutes = INTERVAL_CHOICES.to_vec();
        if !minutes.contains(&s.interval_minutes) {
            minutes.push(s.interval_minutes);
            minutes.sort_unstable();
        }
        let interval = minutes
            .iter()
            .map(|&m| Item::new(format!("{m} min"), Kind::Toggle(Action::SetInterval(m), m == s.interval_minutes)))
            .collect();
        let mut items: Vec<Item> = lines.iter().map(|l| Item::new(l.clone(), Kind::Info)).collect();
        items.extend([
            Item::separator(),
            Item::new("Next word now", Kind::Action(Action::NextWordNow)),
            Item::new("Next word in 5 s", Kind::Action(Action::NextWordSoon)),
        ]);
        if state.paused_until.is_some() || state.paused_until_resumed {
            items.push(Item::new("Resume", Kind::Action(Action::Resume)));
        } else {
            items.push(Item::new("Pause for an hour", Kind::Action(Action::Pause)));
            items.push(Item::new("Pause until resumed", Kind::Action(Action::PauseUntilResumed)));
        }
        items.extend([
            Item::new("Weekly schedule", Kind::Toggle(Action::ToggleSchedule, s.schedule.enabled)),
            Item::new("Interval", Kind::Submenu(interval)),
            Item::separator(),
            Item::new("Open settings file", Kind::Action(Action::OpenSettings)),
            start_at_login_item(state.start_at_login),
            Item::new("Quit Slipcard", Kind::Action(Action::Quit)),
        ]);
        TrayMenu { items, icon_dimmed: matches!(state.anki, State::Failed(_)), state_lines: lines }
    }
}

fn start_at_login_item(state: LoginItem) -> Item {
    match state {
        LoginItem::Unavailable => Item::new("Start at login: only from the installed app", Kind::Info),
        LoginItem::Off => Item::new("Start at login", Kind::Toggle(Action::ToggleStartAtLogin, false)),
        LoginItem::On => Item::new("Start at login", Kind::Toggle(Action::ToggleStartAtLogin, true)),
        LoginItem::NeedsApproval => {
            Item::new("Start at login: allow it in System Settings", Kind::Toggle(Action::ToggleStartAtLogin, true))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anki::Error;

    /// 2026-11-10 10:00 UTC (12:00 at UTC+2).
    const TEN: i64 = 1_794_304_800;

    fn menu(state: &TrayState) -> TrayMenu {
        TrayMenu::new(state, |_| 7200)
    }

    fn item<'a>(m: &'a TrayMenu, title: &str) -> Option<&'a Item> {
        m.items.iter().find(|i| i.title == title)
    }

    fn interval(m: &TrayMenu) -> Vec<Item> {
        match item(m, "Interval").map(|i| &i.kind) {
            Some(Kind::Submenu(items)) => items.clone(),
            _ => vec![],
        }
    }

    fn connected(due: Option<usize>) -> TrayState {
        TrayState { anki: State::Connected, due_count: due, ..TrayState::default() }
    }

    // controls (AC-1)

    #[test]
    fn menu_offers_every_control() {
        let m = menu(&connected(Some(3)));
        for title in [
            "Next word now",
            "Next word in 5 s",
            "Pause for an hour",
            "Weekly schedule",
            "Interval",
            "Open settings file",
            "Quit Slipcard",
        ] {
            assert!(item(&m, title).is_some(), "{title}");
        }
        assert_eq!(item(&m, "Next word now").unwrap().kind, Kind::Action(Action::NextWordNow));
        assert_eq!(item(&m, "Open settings file").unwrap().kind, Kind::Action(Action::OpenSettings));
        assert_eq!(item(&m, "Quit Slipcard").unwrap().kind, Kind::Action(Action::Quit));
    }

    // start at login

    #[test]
    fn start_at_login_is_a_switch_showing_its_state() {
        let off = menu(&TrayState { start_at_login: LoginItem::Off, ..TrayState::default() });
        let on = menu(&TrayState { start_at_login: LoginItem::On, ..TrayState::default() });
        assert_eq!(item(&off, "Start at login").unwrap().kind, Kind::Toggle(Action::ToggleStartAtLogin, false));
        assert_eq!(item(&on, "Start at login").unwrap().kind, Kind::Toggle(Action::ToggleStartAtLogin, true));
        // It sits between Open settings file and Quit.
        let titles: Vec<&str> = on.items.iter().map(|i| i.title.as_str()).collect();
        let i = titles.iter().position(|t| *t == "Start at login").unwrap();
        assert_eq!((titles[i - 1], titles[i + 1]), ("Open settings file", "Quit Slipcard"));
    }

    #[test]
    fn start_at_login_needing_approval_says_so() {
        let m = menu(&TrayState { start_at_login: LoginItem::NeedsApproval, ..TrayState::default() });
        assert_eq!(
            item(&m, "Start at login: allow it in System Settings").unwrap().kind,
            Kind::Toggle(Action::ToggleStartAtLogin, true)
        );
    }

    #[test]
    fn start_at_login_outside_the_installed_app_is_only_a_line() {
        let m = menu(&TrayState::default());
        assert_eq!(item(&m, "Start at login: only from the installed app").unwrap().kind, Kind::Info);
        assert!(item(&m, "Start at login").is_none());
    }

    #[test]
    fn a_login_problem_is_a_state_line() {
        let m = menu(&TrayState { anki: State::Connected, login_problem: Some("Start at login: no".into()), ..TrayState::default() });
        assert_eq!(m.state_lines.first().map(String::as_str), Some("Start at login: no"));
        assert_eq!(item(&m, "Start at login: no").unwrap().kind, Kind::Info);
    }

    #[test]
    fn a_change_that_was_not_saved_is_saved_with_the_next_one() {
        let file = std::env::temp_dir().join(format!("slipcard-retry-{}.json", std::process::id()));
        let on = Settings::default();
        std::fs::write(&file, "{,}").unwrap();
        let first = perform_since(&on, Action::SetInterval(30), &on, &file).unwrap();
        assert!(first.save_problem.is_some());
        // Mended by hand, then a week with a mistake: only the interval fits.
        let week = r#"{"schedule": {"enabled": false, "days": {"monday": "of"}}}"#;
        std::fs::write(&file, week).unwrap();
        let second = perform_since(&first.saved, Action::ToggleSchedule, &first.settings, &file).unwrap();
        assert_eq!(second.save_problem.unwrap(), "Not saved: the schedule in the settings file has a mistake");
        assert_eq!(settings::load(&file).settings.interval_minutes, 30);
        // The warning stays while the switch is not in the file.
        let third = perform_since(&second.saved, Action::SetInterval(5), &second.settings, &file).unwrap();
        assert!(third.save_problem.is_some());
        std::fs::write(&file, "{}").unwrap();
        let fourth = perform_since(&third.saved, Action::SetInterval(10), &third.settings, &file).unwrap();
        assert_eq!((fourth.save_problem, &fourth.saved), (None, &fourth.settings));
        let loaded = settings::load(&file).settings;
        assert!(loaded.schedule.enabled && loaded.interval_minutes == 10);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_file_that_does_not_open_is_a_state_line() {
        let m = menu(&TrayState { anki: State::Connected, open_problem: Some("Cannot open".into()), ..TrayState::default() });
        assert_eq!(m.state_lines, ["Cannot open", "Connected to Anki"]);
    }

    #[test]
    fn a_pause_problem_is_a_state_line() {
        let m = menu(&TrayState { anki: State::Connected, pause_problem: Some("Pause not saved".into()), ..TrayState::default() });
        assert_eq!(m.state_lines, ["Pause not saved", "Connected to Anki"]);
    }

    #[test]
    fn start_at_login_is_not_a_settings_change() {
        assert_eq!(Action::from_command_line("start-at-login"), Some(Action::ToggleStartAtLogin));
        assert_eq!(Action::ToggleStartAtLogin.applied(&Settings::default()), None);
    }

    #[test]
    fn pause_becomes_resume_while_paused() {
        let paused = menu(&TrayState { paused_until: Some(TEN), ..TrayState::default() });
        assert_eq!(item(&paused, "Resume").unwrap().kind, Kind::Action(Action::Resume));
        assert!(item(&paused, "Pause for an hour").is_none());
        assert_eq!(item(&menu(&TrayState::default()), "Pause for an hour").unwrap().kind, Kind::Action(Action::Pause));
    }

    #[test]
    fn interval_choices_are_the_agreed_ones_with_the_current_checked() {
        let items = interval(&menu(&TrayState::default()));
        let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["5 min", "10 min", "15 min", "30 min", "60 min"]);
        let checked: Vec<&str> =
            items.iter().filter(|i| matches!(i.kind, Kind::Toggle(_, true))).map(|i| i.title.as_str()).collect();
        assert_eq!(checked, ["15 min"]);
        assert_eq!(items[3].kind, Kind::Toggle(Action::SetInterval(30), false));
    }

    #[test]
    fn a_custom_interval_from_the_file_is_listed_and_checked() {
        let state =
            TrayState { settings: Settings { interval_minutes: 20, ..Settings::default() }, ..TrayState::default() };
        let items = interval(&menu(&state));
        let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["5 min", "10 min", "15 min", "20 min", "30 min", "60 min"]);
        assert_eq!(items[3].kind, Kind::Toggle(Action::SetInterval(20), true));
    }

    #[test]
    fn a_schedule_with_a_mistake_is_named_in_the_menu_and_not_overwritten() {
        let file = std::env::temp_dir().join(format!("slipcard-refused-{}.json", std::process::id()));
        let text = r#"{"schedule": {"enabled": true, "days": {"monday": "of"}}}"#;
        std::fs::write(&file, text).unwrap();
        let load = settings::load(&file);
        assert_eq!(
            settings_warning(&load).unwrap(),
            "Mistake in schedule.days.monday: keeping the last valid schedule"
        );
        let change = perform(Action::ToggleSchedule, &load.settings, &file).unwrap();
        assert!(change.settings.schedule.enabled, "the switch works until the next start");
        assert_eq!(change.save_problem.unwrap(), "Not saved: the schedule in the settings file has a mistake");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn schedule_switch_shows_its_state() {
        for enabled in [false, true] {
            let settings = Settings { schedule: Schedule { enabled, ..Schedule::default() }, ..Settings::default() };
            let m = menu(&TrayState { settings, ..TrayState::default() });
            assert_eq!(item(&m, "Weekly schedule").unwrap().kind, Kind::Toggle(Action::ToggleSchedule, enabled));
        }
    }

    // state

    #[test]
    fn connected_shows_the_due_count() {
        assert_eq!(menu(&connected(Some(0))).state_lines, ["Connected to Anki", "No cards due"]);
        assert_eq!(menu(&connected(Some(1))).state_lines, ["Connected to Anki", "1 card due"]);
        assert_eq!(menu(&connected(Some(12))).state_lines, ["Connected to Anki", "12 cards due"]);
    }

    #[test]
    fn an_unknown_count_shows_no_count_line() {
        assert_eq!(menu(&connected(None)).state_lines, ["Connected to Anki"]);
        assert_eq!(menu(&TrayState::default()).state_lines, ["Not connected yet"]);
    }

    #[test]
    fn anki_not_reachable_shows_the_state_and_dims_the_icon() {
        let m = menu(&TrayState {
            anki: State::Failed(Error::NotReachable("x".into())),
            due_count: Some(5),
            ..TrayState::default()
        });
        assert_eq!(m.state_lines, ["Anki is not running or not reachable"]);
        assert!(m.icon_dimmed);
        assert!(menu(&TrayState { anki: State::Failed(Error::WrongKey), ..TrayState::default() }).icon_dimmed);
        assert!(menu(&TrayState { anki: State::Failed(Error::TimedOut), ..TrayState::default() }).icon_dimmed);
    }

    #[test]
    fn connected_or_not_yet_checked_keeps_the_icon() {
        assert!(!menu(&connected(Some(0))).icon_dimmed);
        assert!(!menu(&TrayState::default()).icon_dimmed);
    }

    #[test]
    fn a_pause_shows_until_when_in_local_time() {
        let m = menu(&TrayState { paused_until: Some(TEN), ..connected(Some(2)) });
        assert_eq!(m.state_lines, ["Connected to Anki", "2 cards due", "Paused until 12:00"]);
    }

    #[test]
    fn the_schedule_line_comes_after_the_connection() {
        let m = menu(&TrayState { schedule_line: Some("Next popup at 08:00".into()), ..connected(None) });
        assert_eq!(m.state_lines, ["Connected to Anki", "Next popup at 08:00"]);
    }

    #[test]
    fn an_invalid_settings_file_is_the_first_line() {
        let warning = settings_warning(&settings::parse(b"oops"));
        let m = menu(&TrayState { settings_warning: warning, ..connected(Some(1)) });
        assert_eq!(m.state_lines[0], "Settings file is invalid: using the defaults");
        assert_eq!(m.items[0].kind, Kind::Info);
        assert_eq!(settings_warning(&settings::parse(b"{}")), None);
        assert_eq!(settings_warning(&settings::load(Path::new("/nonexistent/settings.json"))), None);
    }

    #[test]
    fn a_change_that_could_not_be_saved_is_shown() {
        let m = menu(&TrayState {
            save_problem: Some("Not saved: the settings file is invalid".into()),
            ..TrayState::default()
        });
        assert_eq!(m.state_lines[0], "Not saved: the settings file is invalid");
    }

    #[test]
    fn state_lines_come_first_as_info_items() {
        let m = menu(&TrayState { paused_until: Some(TEN), ..connected(Some(4)) });
        let infos: Vec<String> = m.items.iter().take_while(|i| i.kind == Kind::Info).map(|i| i.title.clone()).collect();
        assert_eq!(infos, m.state_lines);
        assert_eq!(m.items[infos.len()].kind, Kind::Separator);
    }

    // actions and settings (AC-3)

    #[test]
    fn tray_settings_actions_change_only_their_setting() {
        let s = Settings::default();
        assert!(Action::ToggleSchedule.applied(&s).unwrap().schedule.enabled);
        assert_eq!(Action::SetInterval(30).applied(&s), Some(Settings { interval_minutes: 30, ..Settings::default() }));
        assert_eq!(Action::SetInterval(15).applied(&s), None); // already 15
        assert_eq!(Action::SetInterval(0).applied(&s), None);
        for a in [Action::NextWordNow, Action::NextWordSoon, Action::Pause, Action::Resume, Action::OpenSettings, Action::Quit] {
            assert_eq!(a.applied(&s), None, "{a:?}");
        }
    }

    #[test]
    fn command_line_names_the_settings_actions() {
        assert_eq!(Action::from_command_line("interval:30"), Some(Action::SetInterval(30)));
        assert_eq!(Action::from_command_line("schedule"), Some(Action::ToggleSchedule));
        assert_eq!(Action::from_command_line("pause"), None);
        assert_eq!(Action::from_command_line("interval:soon"), None);
    }

    fn temp_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("slipcard-tray-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn a_saved_change_survives_a_restart_and_keeps_unknown_keys() {
        let file = temp_file("restart");
        std::fs::write(&file, br#"{"cardQuery": "deck:English is:due", "mine": [1]}"#).unwrap();
        let mut s = settings::load(&file).settings;
        for a in [Action::SetInterval(30), Action::ToggleSchedule] {
            let change = perform(a, &s, &file).unwrap();
            assert_eq!(change.save_problem, None);
            s = change.settings;
        }
        let restarted = settings::load(&file);
        assert_eq!(restarted.settings.interval_minutes, 30);
        assert!(restarted.settings.schedule.enabled);
        assert_eq!(restarted.settings.card_query, "deck:English is:due");
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(raw["mine"], serde_json::json!([1]));
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_change_to_an_invalid_file_applies_but_is_not_saved() {
        let file = temp_file("invalid");
        let broken = br#"{"intervalMinutes": 10,, oops"#;
        std::fs::write(&file, broken).unwrap();
        let change = perform(Action::SetInterval(30), &Settings::default(), &file).unwrap();
        assert_eq!(change.settings.interval_minutes, 30);
        assert_eq!(change.save_problem.as_deref(), Some("Not saved: the settings file is invalid"));
        assert_eq!(std::fs::read(&file).unwrap(), broken);
        assert_eq!(perform(Action::Pause, &Settings::default(), &file), None);
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }
}

/// The two pauses in the menu and the status lines; the names mirror the
/// macOS PauseTests.
#[cfg(test)]
mod pause_tests {
    use super::*;
    use crate::anki::Error;

    /// 2026-11-10 10:00 UTC (12:00 at UTC+2).
    const TEN: i64 = 1_794_304_800;

    fn menu(state: &TrayState) -> TrayMenu {
        TrayMenu::new(state, |_| 7200)
    }

    fn item<'a>(m: &'a TrayMenu, title: &str) -> Option<&'a Item> {
        m.items.iter().find(|i| i.title == title)
    }

    fn until_resumed(state: TrayState) -> TrayState {
        TrayState { paused_until_resumed: true, ..state }
    }

    // AC-1 menu

    #[test]
    fn ac1_menu_offers_both_pauses_when_not_paused() {
        let m = menu(&TrayState::default());
        assert_eq!(item(&m, "Pause for an hour").map(|i| &i.kind), Some(&Kind::Action(Action::Pause)));
        assert_eq!(
            item(&m, "Pause until resumed").map(|i| &i.kind),
            Some(&Kind::Action(Action::PauseUntilResumed))
        );
        assert!(item(&m, "Resume").is_none());
    }

    #[test]
    fn ac1_paused_for_an_hour_offers_resume_instead_of_both() {
        let m = menu(&TrayState { paused_until: Some(TEN), ..TrayState::default() });
        assert_eq!(item(&m, "Resume").map(|i| &i.kind), Some(&Kind::Action(Action::Resume)));
        assert!(item(&m, "Pause for an hour").is_none() && item(&m, "Pause until resumed").is_none());
    }

    #[test]
    fn ac1_paused_until_resumed_offers_resume_instead_of_both() {
        let m = menu(&until_resumed(TrayState::default()));
        assert!(item(&m, "Resume").is_some());
        assert!(item(&m, "Pause for an hour").is_none() && item(&m, "Pause until resumed").is_none());
    }

    #[test]
    fn ac1_resume_is_enabled_and_maps_to_resume_for_both_pauses() {
        let hour = menu(&TrayState { paused_until: Some(TEN), ..TrayState::default() });
        let forever = menu(&until_resumed(TrayState::default()));
        for m in [&hour, &forever] {
            let r = item(m, "Resume").expect("Resume item");
            assert!(r.enabled);
            assert_eq!(r.kind, Kind::Action(Action::Resume));
        }
        let free = menu(&TrayState::default());
        for t in ["Pause for an hour", "Pause until resumed"] {
            assert!(item(&free, t).expect(t).enabled, "{t}");
        }
    }

    /// Every combination of the other states.
    fn combinations() -> Vec<TrayState> {
        (0..32)
            .map(|mask: u32| TrayState {
                anki: if mask & 1 != 0 {
                    State::Failed(Error::TimedOut)
                } else if mask & 16 != 0 {
                    State::Connected
                } else {
                    State::Unknown
                },
                inactive_machine: (mask & 2 != 0).then(|| "Inactive machine marker".to_string()),
                schedule_line: (mask & 4 != 0).then(|| "Outside schedule marker".to_string()),
                demo_mode: (mask & 8 != 0).then(|| "Demo mode marker".to_string()),
                ..TrayState::default()
            })
            .collect()
    }

    fn pause_variants(base: &TrayState) -> Vec<(&'static str, TrayState)> {
        vec![
            ("free", base.clone()),
            ("until resumed", until_resumed(base.clone())),
            ("hour", TrayState { paused_until: Some(TEN), ..base.clone() }),
            ("both", TrayState { paused_until: Some(TEN), paused_until_resumed: true, ..base.clone() }),
        ]
    }

    #[test]
    fn ac1_actions_are_right_in_every_combination_of_states() {
        for base in combinations() {
            for (name, state) in pause_variants(&base) {
                let m = menu(&state);
                let actions: Vec<Action> = m
                    .items
                    .iter()
                    .filter_map(|i| if let Kind::Action(a) = &i.kind { Some(*a) } else { None })
                    .collect();
                let paused = name != "free";
                assert_eq!(actions.contains(&Action::Resume), paused, "{name} {base:?}");
                assert_eq!(actions.contains(&Action::Pause), !paused, "{name} {base:?}");
                assert_eq!(actions.contains(&Action::PauseUntilResumed), !paused, "{name} {base:?}");
                assert!(actions.iter().filter(|a| **a == Action::Resume).count() <= 1);
                assert!(actions.contains(&Action::NextWordNow) && actions.contains(&Action::Quit), "{name}");
            }
        }
    }

    // AC-4 status

    #[test]
    fn ac4_icon_is_dimmed_only_on_an_anki_failure_in_every_combination() {
        for base in combinations() {
            for (name, state) in pause_variants(&base) {
                let m = menu(&state);
                assert_eq!(m.icon_dimmed, matches!(state.anki, State::Failed(_)), "{name} {base:?}");
                let has = |s: &str| m.state_lines.iter().any(|l| l == s);
                assert_eq!(has("Inactive machine marker"), state.inactive_machine.is_some(), "{name}");
                assert_eq!(has("Outside schedule marker"), state.schedule_line.is_some(), "{name}");
                assert_eq!(has("Demo mode marker"), state.demo_mode.is_some(), "{name}");
                assert_eq!(m.state_lines.iter().any(|l| l.starts_with("Paused until")), name != "free", "{name}");
            }
        }
    }

    #[test]
    fn ac4_status_line_names_each_kind_of_pause() {
        assert!(menu(&until_resumed(TrayState::default())).state_lines.contains(&"Paused until resumed".to_string()));
        let hour = menu(&TrayState { paused_until: Some(TEN), ..TrayState::default() });
        assert!(hour.state_lines.contains(&"Paused until 12:00".to_string()));
    }

    #[test]
    fn ac4_pause_does_not_dim_the_icon() {
        assert!(!menu(&until_resumed(TrayState::default())).icon_dimmed);
        assert!(!menu(&TrayState { paused_until: Some(TEN), ..TrayState::default() }).icon_dimmed);
        assert!(menu(&TrayState { anki: State::Failed(Error::TimedOut), ..TrayState::default() }).icon_dimmed);
    }

    #[test]
    fn ac4_status_kinds_come_in_the_agreed_order() {
        use StatusKind::*;
        let agreed = vec![AnkiFailure, InactiveMachine, Pause, OutsideSchedule, DemoMode];
        assert_eq!(StatusKind::ALL.to_vec(), agreed);
        assert_eq!(StatusKind::ordered(agreed.iter().rev().copied().collect()), agreed);
        assert_eq!(StatusKind::ordered(vec![DemoMode, Pause, AnkiFailure, OutsideSchedule, InactiveMachine]), agreed);
        assert_eq!(StatusKind::ordered(vec![OutsideSchedule, Pause]), vec![Pause, OutsideSchedule]);
        assert_eq!(StatusKind::ordered(vec![Pause, InactiveMachine]), vec![InactiveMachine, Pause]);
        assert_eq!(StatusKind::ordered(vec![DemoMode]), vec![DemoMode]);
    }

    #[test]
    fn ac4_menu_lines_follow_the_order() {
        let state = until_resumed(TrayState {
            anki: State::Failed(Error::TimedOut),
            schedule_line: Some("Next popup at 08:00".into()),
            ..TrayState::default()
        });
        let lines = menu(&state).state_lines;
        let anki = lines.iter().position(|l| l == "Anki did not answer in time");
        let pause = lines.iter().position(|l| l == "Paused until resumed");
        let schedule = lines.iter().position(|l| l == "Next popup at 08:00");
        assert!(anki.is_some() && pause.is_some() && schedule.is_some(), "{lines:?}");
        assert!(anki < pause && pause < schedule, "{lines:?}");
    }

    fn all_states(pause: TrayState) -> TrayState {
        TrayState {
            anki: State::Failed(Error::TimedOut),
            inactive_machine: Some("Inactive machine marker".into()),
            schedule_line: Some("Outside schedule marker".into()),
            demo_mode: Some("Demo mode marker".into()),
            ..pause
        }
    }

    #[test]
    fn ac4_menu_with_all_states_lists_them_in_the_agreed_order() {
        for pause in [until_resumed(TrayState::default()), TrayState { paused_until: Some(TEN), ..TrayState::default() }] {
            let m = menu(&all_states(pause));
            let pos = |f: &dyn Fn(&String) -> bool| m.state_lines.iter().position(|l| f(l));
            let order = [
                pos(&|l| l == "Anki did not answer in time"),
                pos(&|l| l == "Inactive machine marker"),
                pos(&|l| l.starts_with("Paused until")),
                pos(&|l| l == "Outside schedule marker"),
                pos(&|l| l == "Demo mode marker"),
            ];
            assert!(order.iter().all(Option::is_some), "{:?}", m.state_lines);
            let order: Vec<usize> = order.iter().map(|o| o.unwrap()).collect();
            assert!(order.windows(2).all(|w| w[0] < w[1]), "{:?}", m.state_lines);
            // Outside the installed app the Start at login item is an info
            // item too, but it is not a state line.
            let infos: Vec<&String> = m
                .items
                .iter()
                .filter(|i| i.kind == Kind::Info && i.title != "Start at login: only from the installed app")
                .map(|i| &i.title)
                .collect();
            let want: Vec<&String> = m.state_lines.iter().collect();
            assert_eq!(infos, want);
        }
    }
}
