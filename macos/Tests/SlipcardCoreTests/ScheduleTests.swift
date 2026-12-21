import Foundation
import Testing
import SlipcardCore

/// Weekly schedule (replaces quiet hours). Each test names its AC. The names
/// mirror the Linux tests (linux/src/schedule/tests.rs).
@Suite struct ScheduleTests {
    /// Monday 2026-11-09 00:00 UTC.
    static let monday = Date(timeIntervalSince1970: 1_794_182_400)
    static let days = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]

    static let repo = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent()

    /// `HH:MM` UTC, `day` days after Monday.
    func at(_ day: Int, _ hour: Int, _ minute: Int) -> Date {
        Self.monday.addingTimeInterval(TimeInterval(day * 86400 + hour * 3600 + minute * 60))
    }

    func range(_ from: String, _ to: String) -> Any { ["from": from, "to": to] }

    /// Every day `from`-`to`, except the listed ones.
    func week(_ from: String, _ to: String, _ other: [String: Any] = [:]) -> [String: Any] {
        var all: [String: Any] = [:]
        for day in Self.days { all[day] = range(from, to) }
        return all.merging(other) { _, new in new }
    }

    func schedule(_ enabled: Bool, _ days: [String: Any]) -> [String: Any] {
        ["enabled": enabled, "days": days]
    }

    var defaultSchedule: [String: Any] { schedule(false, week("08:00", "22:00")) }

    func same(_ a: Any?, _ b: Any) -> Bool {
        guard let a else { return false }
        return NSDictionary(dictionary: ["v": a]).isEqual(to: ["v": b])
    }

    func load(_ file: [String: Any]) throws -> SettingsLoad {
        SettingsStore.parse(try JSONSerialization.data(withJSONObject: file))
    }

    func withSchedule(_ s: [String: Any]) throws -> Settings { try load(["schedule": s]).settings }

    func scheduler(_ s: Settings, _ now: Date) -> Scheduler {
        Scheduler(settings: s, now: now, utcOffset: { _ in 0 })
    }

    /// Drives the scheduler the way the app does: a timer at `nextFire`, then
    /// `tick`. The time of the first popup, or nil within eight days.
    func firstPopup(_ s: inout Scheduler, from: Date) -> Date? {
        for _ in 0..<1000 {
            guard let t = s.nextFire, t <= from.addingTimeInterval(8 * 86400) else { return nil }
            if s.tick(now: t) { return t }
        }
        return nil
    }

    func temp() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("slipcard-schedule-\(UUID())")
            .appendingPathComponent("settings.json")
    }

    func object(at url: URL) throws -> [String: Any] {
        try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    /// What a save of these settings writes into a new file.
    func saved(_ s: Settings) throws -> [String: Any] {
        let url = temp()
        defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        try SettingsStore.save(s, to: url)
        return try object(at: url)
    }

    func write(_ file: [String: Any], to url: URL) throws {
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONSerialization.data(withJSONObject: file).write(to: url)
    }

    // AC-1
    @Test func ac1DefaultScheduleIsOffEveryDay08To22() throws {
        let out = try saved(.defaults)
        #expect(same(out["schedule"], defaultSchedule))
    }

    // AC-1
    @Test func ac1AScheduleWithDaysOffAndCrossingRangesIsReadAndWritten() throws {
        let mine = schedule(true, week("09:30", "18:00", ["friday": range("18:00", "02:00"), "sunday": "off"]))
        let l = try load(["schedule": mine])
        #expect(l.problems.isEmpty)
        let out = try saved(l.settings)
        #expect(same(out["schedule"], mine))
    }

    // AC-2 AC-7
    @Test func ac2Ac7SharedFixtureOfNextPopupTimes() throws {
        let fixture = try object(at: Self.repo.appendingPathComponent("testdata/schedule/cases.json"))
        let cases = try #require(fixture["cases"] as? [[String: Any]])
        #expect(!cases.isEmpty)
        for c in cases {
            let name = try #require(c["name"] as? String)
            let interval = try #require(c["intervalMinutes"] as? Int)
            let week = try #require(c["schedule"] as? [String: Any])
            let l = try load(["intervalMinutes": interval, "schedule": week])
            #expect(l.problems.isEmpty, "\(name)")
            let start = Date(timeIntervalSince1970: try #require(c["start"] as? Double))
            let before = try #require(c["utcOffset"] as? Int)
            let change = c["offsetChange"] as? [String: Int]
            let changeAt = change?["at"]
            let after = change?["utcOffset"] ?? before
            var s = Scheduler(settings: l.settings, now: start) { date in
                if let changeAt, date.timeIntervalSince1970 >= TimeInterval(changeAt) { return after }
                return before
            }
            let expected = (c["expected"] as? Double).map { Date(timeIntervalSince1970: $0) }
            let got = firstPopup(&s, from: start)
            #expect(got == expected, "\(name)")
        }
    }

    // AC-2: no catch-up after an inactive stretch, one popup and then the interval.
    @Test func ac2AfterAnInactiveStretchOnePopupAtTheStartThenTheInterval() throws {
        var s = scheduler(try withSchedule(schedule(true, week("08:00", "22:00"))), at(0, 21, 50))
        let first = firstPopup(&s, from: at(0, 21, 50))
        #expect(first == at(1, 8, 0))
        s.popupClosed(now: at(1, 8, 1))
        let next = s.nextFire
        #expect(next == at(1, 8, 16))
    }

    // AC-3
    @Test func ac3NextWordNowShowsOnADayOffAndTheDayOffStillHolds() throws {
        let settings = try withSchedule(schedule(true, week("08:00", "22:00", ["monday": "off"])))
        var s = scheduler(settings, at(0, 10, 0))
        let shown = s.nextWordNow(now: at(0, 12, 0))
        #expect(shown)
        s.popupClosed(now: at(0, 12, 1))
        let next = firstPopup(&s, from: at(0, 12, 1))
        #expect(next == at(1, 8, 0))
    }

    func quiet(_ enabled: Bool, _ start: String, _ end: String) -> [String: Any] {
        [
            "quietHoursEnabled": enabled, "quietHoursStart": start, "quietHoursEnd": end,
            "cardQuery": "deck:English is:due", "mine": [1],
        ]
    }

    // AC-4
    @Test func ac4QuietHoursBecomeTheirComplementEveryDay() throws {
        for (start, end, from, to) in [("22:00", "08:00", "08:00", "22:00"), ("12:00", "13:00", "13:00", "12:00")] {
            for enabled in [true, false] {
                let out = try saved(try load(quiet(enabled, start, end)).settings)
                #expect(
                    same(out["schedule"], schedule(enabled, week(from, to))),
                    "quiet \(start)-\(end) enabled \(enabled)")
            }
        }
    }

    // AC-4: start == end meant "never quiet".
    @Test func ac4EqualQuietStartAndEndBecomeTheScheduleSwitchedOff() throws {
        let out = try saved(try load(quiet(true, "08:00", "08:00")).settings)
        let s = try #require(out["schedule"] as? [String: Any])
        #expect(s["enabled"] as? Bool == false)
        let days = try #require(s["days"] as? [String: Any])
        for day in Self.days {
            if let r = days[day] as? [String: String] {
                #expect(r["from"] != r["to"], "\(day): zero-length range")
            } else {
                #expect(days[day] as? String == "off", "\(day)")
            }
        }
    }

    // AC-4
    @Test func ac4SavingAMigratedFileAddsTheScheduleAndKeepsTheOldAndUnknownKeys() throws {
        let url = temp()
        defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        let old = quiet(true, "23:00", "07:00")
        try write(old, to: url)
        try SettingsStore.save(SettingsStore.load(from: url).settings, to: url)
        let out = try object(at: url)
        #expect(same(out["schedule"], schedule(true, week("07:00", "23:00"))))
        for key in ["quietHoursEnabled", "quietHoursStart", "quietHoursEnd", "mine"] {
            let kept = same(out[key], old[key] as Any)
            #expect(kept, "\(key)")
        }
    }

    // AC-4: the schedule wins once it exists.
    @Test func ac4AnExistingScheduleWinsOverTheOldQuietHours() throws {
        var file = quiet(true, "09:00", "20:00")
        file["schedule"] = defaultSchedule
        // Quiet hours would hold the 10:15 popup until 20:00; the schedule is off.
        let next = scheduler(try load(file).settings, at(0, 10, 0)).nextFire
        #expect(next == at(0, 10, 15))
    }

    // AC-5
    @Test func ac5AnInvalidScheduleIsRefusedNamingTheField() throws {
        let bad: [(String, Any)] = [
            ("tuesday", range("25:00", "22:00")),
            ("wednesday", range("08:00", "7:00")),
            ("thursday", range("09:00", "09:00")),
            ("funday", range("08:00", "22:00")),
        ]
        for (field, value) in bad {
            let days = week("08:00", "22:00", ["monday": "off", field: value])
            let l = try load(["intervalMinutes": 5, "schedule": schedule(true, days)])
            let named = l.problems.contains { $0.contains("schedule") && $0.contains(field) }
            #expect(named, "\(field): \(l.problems)")
            // The rest of the file is read, and the schedule in effect stays
            // the last valid one (at start: the default), not half of the bad one.
            #expect(l.settings.intervalMinutes == 5)
            let out = try saved(l.settings)
            #expect(same(out["schedule"], defaultSchedule), "\(field)")
        }
    }

    func menu(_ s: Settings, _ now: Date) -> TrayMenu {
        let flow = PopupFlow(scheduler: scheduler(s, now))
        let state = flow.trayState(now: now, dueCount: nil, settings: s, settingsWarning: nil, saveProblem: nil)
        return TrayMenu(state, utcOffset: { _ in 0 })
    }

    // AC-6
    @Test func ac6TheTraySwitchTurnsTheScheduleOnAndOff() throws {
        let url = temp()
        defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        let days = week("09:00", "17:00", ["sunday": "off"])
        try write(["schedule": schedule(false, days)], to: url)
        var s = SettingsStore.load(from: url).settings
        for enabled in [true, false] {
            let m = menu(s, at(0, 10, 0))
            let found = m.items.compactMap { item -> (TrayAction, Bool)? in
                guard case .toggle(let action, let checked) = item.kind,
                    item.title.lowercased().contains("schedule")
                else { return nil }
                return (action, checked)
            }.first
            let (action, checked) = try #require(found, "no schedule switch in \(m.items.map(\.title))")
            #expect(checked == !enabled)
            #expect(!m.items.contains { $0.title.hasPrefix("Quiet hours") })
            s = try #require(TraySettingsChange.perform(action, on: s, file: url)).settings
            let out = try object(at: url)
            #expect(same(out["schedule"], schedule(enabled, days)))
        }
    }

    // AC-6
    @Test func ac6TheStatusLineSaysWhenTheNextPopupIsDue() throws {
        let days = week("08:00", "22:00", ["tuesday": range("11:30", "20:00")])
        func says(_ s: Settings, _ now: Date, _ time: String) -> Bool {
            menu(s, now).stateLines.contains { $0.lowercased().contains("next") && $0.contains(time) }
        }
        let on = try withSchedule(schedule(true, days))
        let morning = says(on, at(0, 3, 0), "08:00")
        #expect(morning, "\(menu(on, at(0, 3, 0)).stateLines)")
        let night = says(on, at(0, 23, 0), "11:30")
        #expect(night, "\(menu(on, at(0, 23, 0)).stateLines)")
        let off = try withSchedule(schedule(false, days))
        let whenOff = says(off, at(0, 3, 0), "08:00")
        #expect(!whenOff)
    }

    // AC-8
    @Test func ac8TheExampleFileAndTheDocumentsDescribeTheSchedule() throws {
        let example = try object(at: Self.repo.appendingPathComponent("docs/settings.example.json"))
        #expect(same(example["schedule"], defaultSchedule))
        let docs = try String(contentsOf: Self.repo.appendingPathComponent("docs/development.md"), encoding: .utf8)
        #expect(docs.contains("`schedule`"), "docs/development.md does not describe `schedule`")
        #expect(docs.contains("quietHours"), "docs/development.md does not describe the migration")
    }
}
