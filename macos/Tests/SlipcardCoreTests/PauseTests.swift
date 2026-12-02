import Foundation
import Testing
@testable import SlipcardCore

/// The two pauses: for an hour and until resumed. The Linux tests
/// (scheduler.rs, tray_menu.rs) mirror these and read the same fixture,
/// testdata/pause/rules.json.
@Suite struct PauseTests {
    static let repoRoot = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()

    func t(_ seconds: Double) -> Date { Date(timeIntervalSince1970: 1_794_268_800 + seconds) }

    func tempDirectory() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("slipcard-pause-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    let plusTwo: @Sendable (Date) -> Int = { _ in 7200 }
    let ten = Date(timeIntervalSince1970: 1_794_304_800)

    // MARK: AC-1 menu

    @Test func ac1MenuOffersBothPausesWhenNotPaused() {
        let m = TrayMenu(TrayState(), utcOffset: plusTwo)
        let titles = m.items.map(\.title)
        #expect(m.items.first { $0.title == "Pause for an hour" }?.kind == .action(.pause))
        #expect(m.items.first { $0.title == "Pause until resumed" }?.kind == .action(.pauseUntilResumed))
        #expect(!titles.contains("Resume"))
    }

    @Test func ac1PausedForAnHourOffersResumeInsteadOfBoth() {
        let m = TrayMenu(TrayState(pausedUntil: ten), utcOffset: plusTwo)
        let titles = m.items.map(\.title)
        #expect(m.items.first { $0.title == "Resume" }?.kind == .action(.resume))
        #expect(!titles.contains("Pause for an hour") && !titles.contains("Pause until resumed"))
    }

    @Test func ac1PausedUntilResumedOffersResumeInsteadOfBoth() {
        var state = TrayState()
        state.pausedUntilResumed = true
        let titles = TrayMenu(state, utcOffset: plusTwo).items.map(\.title)
        #expect(titles.contains("Resume"))
        #expect(!titles.contains("Pause for an hour") && !titles.contains("Pause until resumed"))
    }

    // MARK: AC-2 restart

    @Test func ac2PauseSurvivesRestartThroughTheStateFile() throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = PauseStateStore.url(besideSettings: dir.appendingPathComponent("settings.json"))

        try PauseStateStore.save(.untilResumed, to: file)
        #expect(PauseStateStore.load(from: file) == .untilResumed)

        let end = t(3700)
        try PauseStateStore.save(.forAnHour(until: end), to: file)
        #expect(PauseStateStore.load(from: file) == .forAnHour(until: end))

        try PauseStateStore.save(nil, to: file)
        #expect(PauseStateStore.load(from: file) == nil)
    }

    @Test func ac2StateFileSitsBesideTheSettingsFileNotInIt() throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let settingsFile = dir.appendingPathComponent("settings.json")
        try SettingsStore.save(.defaults, to: settingsFile)
        let before = try Data(contentsOf: settingsFile)

        let file = PauseStateStore.url(besideSettings: settingsFile)
        #expect(file.deletingLastPathComponent().standardizedFileURL == dir.standardizedFileURL)
        #expect(file.lastPathComponent != settingsFile.lastPathComponent)
        try PauseStateStore.save(.untilResumed, to: file)
        #expect(try Data(contentsOf: settingsFile) == before)
        #expect(FileManager.default.fileExists(atPath: file.path))
    }

    @Test func ac2MissingOrBrokenStateFileMeansNoPause() throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("state.json")
        #expect(PauseStateStore.load(from: file) == nil)
        try Data("not json".utf8).write(to: file)
        #expect(PauseStateStore.load(from: file) == nil)
    }

    @Test func ac2SchedulerReportsThePauseForTheStateFile() {
        var s = Scheduler(settings: .defaults, now: t(0))
        #expect(s.pause(now: t(0)) == nil)
        s.pauseUntilResumed(now: t(10))
        #expect(s.pause(now: t(99999)) == .untilResumed)
        s.resume(now: t(20))
        #expect(s.pause(now: t(20)) == nil)
        s.pauseForAnHour(now: t(100))
        #expect(s.pause(now: t(200)) == .forAnHour(until: t(3700)))
        #expect(s.pause(now: t(3700)) == nil)
    }

    // MARK: AC-3 per machine

    @Test func ac3PauseOnOneMachineLeavesTheOtherUnpaused() throws {
        let machineA = try tempDirectory()
        let machineB = try tempDirectory()
        defer {
            try? FileManager.default.removeItem(at: machineA)
            try? FileManager.default.removeItem(at: machineB)
        }
        let fileA = PauseStateStore.url(besideSettings: machineA.appendingPathComponent("settings.json"))
        let fileB = PauseStateStore.url(besideSettings: machineB.appendingPathComponent("settings.json"))
        try PauseStateStore.save(.untilResumed, to: fileA)
        #expect(PauseStateStore.load(from: fileB) == nil)

        var a = Scheduler(settings: .defaults, now: t(0))
        var b = Scheduler(settings: .defaults, now: t(0))
        a.pauseUntilResumed(now: t(10))
        #expect(b.pause(now: t(20)) == nil)
        let r1 = b.tick(now: t(900))
        #expect(r1)
        let r2 = a.tick(now: t(900))
        #expect(!r2)
    }

    @Test func ac3PauseIsNotAPartOfTheSettings() throws {
        let example = try String(contentsOf: Self.repoRoot.appendingPathComponent("docs/settings.example.json"), encoding: .utf8)
        #expect(!example.lowercased().contains("pause"))
    }

    // MARK: AC-4 status

    @Test func ac4StatusLineNamesEachKindOfPause() {
        var forever = TrayState()
        forever.pausedUntilResumed = true
        #expect(TrayMenu(forever, utcOffset: plusTwo).stateLines.contains("Paused until resumed"))
        #expect(TrayMenu(TrayState(pausedUntil: ten), utcOffset: plusTwo).stateLines.contains("Paused until 12:00"))
    }

    @Test func ac4PauseDoesNotDimTheIcon() {
        var forever = TrayState()
        forever.pausedUntilResumed = true
        #expect(!TrayMenu(forever, utcOffset: plusTwo).iconDimmed)
        #expect(!TrayMenu(TrayState(pausedUntil: ten), utcOffset: plusTwo).iconDimmed)
        #expect(TrayMenu(TrayState(anki: .failed(.timedOut)), utcOffset: plusTwo).iconDimmed)
    }

    @Test func ac4StatusKindsComeInTheAgreedOrder() {
        let agreed: [StatusKind] = [.ankiFailure, .inactiveMachine, .pause, .outsideSchedule, .demoMode]
        #expect(StatusKind.allCases == agreed)
        #expect(StatusKind.ordered(agreed.reversed()) == agreed)
        #expect(StatusKind.ordered([.demoMode, .pause, .ankiFailure, .outsideSchedule, .inactiveMachine]) == agreed)
        #expect(StatusKind.ordered([.outsideSchedule, .pause]) == [.pause, .outsideSchedule])
        #expect(StatusKind.ordered([.pause, .inactiveMachine]) == [.inactiveMachine, .pause])
        #expect(StatusKind.ordered([.demoMode]) == [.demoMode])
    }

    @Test func ac4MenuLinesFollowTheOrder() {
        var state = TrayState(anki: .failed(.timedOut), quietUntil: ten)
        state.pausedUntilResumed = true
        let lines = TrayMenu(state, utcOffset: plusTwo).stateLines
        let anki = lines.firstIndex(of: AnkiState.failed(.timedOut).description)
        let pause = lines.firstIndex(of: "Paused until resumed")
        let quiet = lines.firstIndex { $0.hasPrefix("Quiet hours until") }
        #expect(anki != nil && pause != nil && quiet != nil)
        if let anki, let pause, let quiet { #expect(anki < pause && pause < quiet) }
    }

    // MARK: AC-5 next word now, no catch-up

    @Test func ac5NextWordNowDuringEitherPause() {
        var s = Scheduler(settings: .defaults, now: t(0))
        s.pauseUntilResumed(now: t(10))
        let r3 = s.nextWordNow(now: t(20))
        #expect(r3)
        s.popupClosed(now: t(50))
        s.pauseForAnHour(now: t(60))
        let r4 = s.nextWordNow(now: t(70))
        #expect(r4)
    }

    @Test func ac5ResumeAfterUntilResumedWaitsOneIntervalNoCatchUp() {
        var s = Scheduler(settings: .defaults, now: t(0))
        s.pauseUntilResumed(now: t(10))
        s.resume(now: t(200_000))
        #expect(s.nextFire == t(200_000 + 900))
        let r5 = s.tick(now: t(200_000 + 899))
        #expect(!r5)
        let r6 = s.tick(now: t(200_000 + 900))
        #expect(r6)
    }

    @Test func ac5RestoredPauseShowsNothingAtStart() {
        var s = Scheduler(settings: .defaults, now: t(0))
        s.restore(.untilResumed, now: t(0))
        #expect(s.nextFire == nil)
        let r7 = s.tick(now: t(900))
        #expect(!r7)
        s.restore(.forAnHour(until: t(3000)), now: t(0))
        #expect(s.nextFire == t(3900))
    }

    // MARK: AC-6 shared fixture and documents

    @Test func ac6SharedFixtureRules() throws {
        let data = try Data(contentsOf: Self.repoRoot.appendingPathComponent("testdata/pause/rules.json"))
        let root = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let interval = try #require(root["interval_seconds"] as? Double)
        let cases = try #require(root["cases"] as? [[String: Any]])
        #expect(cases.count >= 9)
        var settings = Settings.defaults
        settings.intervalMinutes = Int(interval / 60)

        for c in cases {
            let name = c["name"] as? String ?? "?"
            let start = (c["start"] as? Double) ?? 0
            var s = Scheduler(settings: settings, now: t(start), utcOffset: { _ in 0 })
            if let r = c["restored_pause"] as? [String: Any] {
                switch r["kind"] as? String {
                case "until_resumed": s.restore(.untilResumed, now: t(start))
                case "for_an_hour": s.restore(.forAnHour(until: t(r["until"] as? Double ?? 0)), now: t(start))
                default: Issue.record("\(name): unknown restored pause")
                }
            }
            for (i, step) in (c["steps"] as? [[String: Any]] ?? []).enumerated() {
                let at = t(step["at"] as? Double ?? 0)
                let label = "\(name) step \(i)"
                switch step["do"] as? String {
                case "pause_for_an_hour": s.pauseForAnHour(now: at)
                case "pause_until_resumed": s.pauseUntilResumed(now: at)
                case "resume": s.resume(now: at)
                case "popup_closed": s.popupClosed(now: at)
                case "next_word_now":
                    let shown = s.nextWordNow(now: at)
                    #expect(shown == (step["expect"] as? Bool), "\(label)")
                case "tick":
                    let shown = s.tick(now: at)
                    #expect(shown == (step["expect"] as? Bool), "\(label)")
                default: Issue.record("\(label): unknown step")
                }
                if step.keys.contains("next_fire") {
                    let want = (step["next_fire"] as? Double).map { t($0) }
                    #expect(s.nextFire == want, "\(label): next fire")
                }
            }
        }
    }

    @Test func ac6DocumentsDescribeBothPauses() throws {
        for name in ["README.md", "docs/architecture.md", "docs/development.md"] {
            let text = try String(contentsOf: Self.repoRoot.appendingPathComponent(name), encoding: .utf8).lowercased()
            #expect(text.contains("pause for an hour"), "\(name)")
            #expect(text.contains("pause until resumed"), "\(name)")
        }
    }
}
