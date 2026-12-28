//! The weekly schedule: for each weekday a day off or one active range.
//! Popups come only inside the active ranges while the schedule is on. A
//! range that ends before it starts crosses midnight and belongs to the day
//! it starts; a day off cuts it at 00:00.

use serde_json::{Map, Value, json};

use crate::settings::ClockTime;

/// The weekdays as the file names them; the order is that of `Schedule::days`.
pub const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

const DAY: i64 = 86400;

/// The start is inside, the end is not; they are never equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: ClockTime,
    pub to: ClockTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub enabled: bool,
    /// Monday first; None is a day off.
    pub days: [Option<Range>; 7],
}

impl Default for Schedule {
    fn default() -> Self {
        let range = Range { from: ClockTime { hour: 8, minute: 0 }, to: ClockTime { hour: 22, minute: 0 } };
        Schedule { enabled: false, days: [Some(range); 7] }
    }
}

fn minutes(t: ClockTime) -> i64 {
    i64::from(t.hour) * 60 + i64::from(t.minute)
}

/// 0 is Monday; `day` counts from 1970-01-01, a Thursday.
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

impl Schedule {
    /// The schedule that behaves like quiet hours did: every day active
    /// outside them. An equal start and end meant "never quiet".
    pub fn from_quiet_hours(enabled: bool, start: ClockTime, end: ClockTime) -> Self {
        if start == end {
            return Schedule::default();
        }
        Schedule { enabled, days: [Some(Range { from: end, to: start }); 7] }
    }

    /// Reads the file's form; Err names every field that is wrong.
    pub fn from_json(value: &Value) -> Result<Self, Vec<String>> {
        let mut problems = Vec::new();
        let mut schedule = Schedule::default();
        match value.get("enabled").and_then(Value::as_bool) {
            Some(b) => schedule.enabled = b,
            None => problems.push("schedule.enabled: expected true or false".to_string()),
        }
        let empty = Map::new();
        let days = value.get("days").and_then(Value::as_object).filter(|d| !d.is_empty()).unwrap_or_else(|| {
            problems.push("schedule.days: expected the seven weekdays".to_string());
            &empty
        });
        for name in days.keys().filter(|k| !WEEKDAYS.contains(&k.as_str())) {
            problems.push(format!("schedule.days.{name}: not a weekday (monday to sunday)"));
        }
        for (i, name) in WEEKDAYS.iter().enumerate() {
            match days.get(*name).map(day_from_json) {
                Some(Ok(day)) => schedule.days[i] = day,
                Some(Err(why)) => problems.push(format!("schedule.days.{name}: {why}")),
                None if days.is_empty() => {}
                None => problems.push(format!("schedule.days.{name}: missing")),
            }
        }
        if problems.is_empty() { Ok(schedule) } else { Err(problems) }
    }

    pub fn to_json(self) -> Value {
        let days: Map<String, Value> = WEEKDAYS
            .iter()
            .zip(self.days)
            .map(|(name, day)| {
                let value = day.map_or(json!("off"), |r| json!({"from": r.from.to_string(), "to": r.to.to_string()}));
                (name.to_string(), value)
            })
            .collect();
        json!({"enabled": self.enabled, "days": days})
    }

    /// Whether a popup may come at the Unix time `at`.
    pub fn is_active(&self, at: i64, utc_offset: impl Fn(i64) -> i64) -> bool {
        if !self.enabled {
            return true;
        }
        let local = at + utc_offset(at);
        let (day, minute) = (local.div_euclid(DAY), local.rem_euclid(DAY) / 60);
        let Some(today) = self.days[weekday(day)] else { return false };
        let (from, to) = (minutes(today.from), minutes(today.to));
        if minute >= from && (minute < to || to < from) {
            return true;
        }
        // The rest of a range that began yesterday.
        self.days[weekday(day - 1)].is_some_and(|r| minutes(r.to) < minutes(r.from) && minute < minutes(r.to))
    }

    /// The first time from `at` on when a popup may come; None when every day
    /// is off.
    pub fn next_active(&self, at: i64, utc_offset: impl Fn(i64) -> i64) -> Option<i64> {
        if self.is_active(at, &utc_offset) {
            return Some(at);
        }
        // Two weeks: the only range of the week may fall into the hour that a
        // clock change skips.
        let today = (at + utc_offset(at)).div_euclid(DAY);
        (today..=today + 14).find_map(|day| {
            let midnight = day * DAY;
            let (a, b) = (utc_offset(midnight - DAY), utc_offset(midnight + 2 * DAY));
            if a == b {
                // An active stretch begins where the day's range does.
                let t = midnight + minutes(self.days[weekday(day)]?.from) * 60 - a;
                return (t > at).then_some(t);
            }
            // The clock changes about then: a start may be skipped or come
            // twice, and the change itself may lead into a range.
            (midnight - a.max(b)..midnight + DAY - a.min(b))
                .step_by(60)
                .find(|&t| t > at && self.is_active(t, &utc_offset))
        })
    }

    pub fn is_never_active(&self) -> bool {
        self.enabled && self.days.iter().all(Option::is_none)
    }
}

fn day_from_json(value: &Value) -> Result<Option<Range>, String> {
    if value == "off" {
        return Ok(None);
    }
    let time = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .and_then(ClockTime::parse)
            .ok_or_else(|| format!("expected \"off\" or {{\"from\": \"HH:MM\", \"to\": \"HH:MM\"}}, {key} is not a time"))
    };
    let range = Range { from: time("from")?, to: time("to")? };
    if range.from == range.to {
        return Err(format!("from and to are both {}; for no popups that day use \"off\"", range.from));
    }
    Ok(Some(range))
}

#[cfg(test)]
mod tests;
