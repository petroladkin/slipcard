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

    @Test func ac1ResumeIsEnabledAndMapsToResumeForBothPauses() {
        var forever = TrayState()
        forever.pausedUntilResumed = true
        for state in [forever, TrayState(pausedUntil: ten)] {
            let resume = TrayMenu(state, utcOffset: plusTwo).items.first { $0.title == "Resume" }
            #expect(resume?.enabled == true)
            #expect(resume?.kind == .action(.resume))
        }
        for item in TrayMenu(TrayState(), utcOffset: plusTwo).items where item.title.hasPrefix("Pause ") {
            #expect(item.enabled, "\(item.title)")
        }
    }

    /// Every combination of the other states, with each kind of pause.
    func combinations() -> [TrayState] {
        var out: [TrayState] = []
        for mask in 0..<32 {
            var state = TrayState(anki: mask & 1 != 0 ? .failed(.timedOut) : (mask & 16 != 0 ? .connected : .unknown))
            if mask & 2 != 0 { state.inactiveMachine = "Inactive machine marker" }
            if mask & 4 != 0 { state.outsideSchedule = "Outside schedule marker" }
            if mask & 8 != 0 { state.demoMode = "Demo mode marker" }
            if mask & 16 != 0, mask & 1 != 0 { state.quietUntil = ten }
            out.append(state)
        }
        return out
    }

    func pauseVariants(_ base: TrayState) -> [(String, TrayState)] {
        var forever = base
        forever.pausedUntilResumed = true
        var hour = base
        hour.pausedUntil = ten
        var both = hour
        both.pausedUntilResumed = true
        return [("free", base), ("until resumed", forever), ("hour", hour), ("both", both)]
    }

    @Test func ac1ActionsAreRightInEveryCombinationOfStates() {
        for base in combinations() {
            for (name, state) in pauseVariants(base) {
                let actions = TrayMenu(state, utcOffset: plusTwo).items.compactMap { item -> TrayAction? in
                    if case .action(let a) = item.kind { return a }
                    return nil
                }
                let paused = name != "free"
                #expect(actions.contains(.resume) == paused, "\(name) \(base)")
                #expect(actions.contains(.pause) == !paused, "\(name) \(base)")
                #expect(actions.contains(.pauseUntilResumed) == !paused, "\(name) \(base)")
                #expect(actions.filter { $0 == .resume }.count <= 1)
                #expect(actions.contains(.nextWordNow) && actions.contains(.quit), "\(name)")
            }
        }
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

    @Test func ac3HourPauseOnOneMachineLeavesTheOtherUnpaused() throws {
        let machineA = try tempDirectory()
        let machineB = try tempDirectory()
        defer {
            try? FileManager.default.removeItem(at: machineA)
            try? FileManager.default.removeItem(at: machineB)
        }
        let fileA = PauseStateStore.url(besideSettings: machineA.appendingPathComponent("settings.json"))
        let fileB = PauseStateStore.url(besideSettings: machineB.appendingPathComponent("settings.json"))
        try PauseStateStore.save(.forAnHour(until: t(3700)), to: fileA)
        #expect(PauseStateStore.load(from: fileA) == .forAnHour(until: t(3700)))
        #expect(PauseStateStore.load(from: fileB) == nil)

        var a = Scheduler(settings: .defaults, now: t(0))
        var b = Scheduler(settings: .defaults, now: t(0))
        a.pauseForAnHour(now: t(100))
        #expect(b.pause(now: t(200)) == nil)
        let r1 = b.tick(now: t(900))
        #expect(r1)
        let r2 = a.tick(now: t(900))
        #expect(!r2)
    }

    @Test func ac3AppPauseStateIsThePerMachineFileBesideTheLocalSettings() throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let settingsFile = dir.appendingPathComponent("settings.json")
        let env = ["SLIPCARD_SETTINGS": settingsFile.path]
        let url = PauseStateStore.appURL(environment: env)
        #expect(url == PauseStateStore.url(besideSettings: SettingsStore.defaultURL(environment: env)))
        #expect(url.deletingLastPathComponent().standardizedFileURL == dir.standardizedFileURL)
        #expect(url.lastPathComponent != "settings.json")
        // Another machine's settings location gives another pause file.
        let other = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: other) }
        let otherURL = PauseStateStore.appURL(environment: ["SLIPCARD_SETTINGS": other.appendingPathComponent("settings.json").path])
        #expect(otherURL != url)
        // Without the override: still beside the default local settings file.
        let home = PauseStateStore.appURL(environment: [:])
        #expect(home.deletingLastPathComponent() == SettingsStore.defaultURL(environment: [:]).deletingLastPathComponent())
        #expect(home.lastPathComponent != "settings.json")
        // Not a file the app syncs through Anki (media folder, groups file).
        for path in [url.path, home.path] {
            #expect(!path.lowercased().contains("media") && !path.lowercased().contains("groups"), "\(path)")
        }
    }

    @Test func ac3NothingImportedFromElsewhereChangesTheLocalPause() throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let settingsFile = dir.appendingPathComponent("settings.json")
        let file = PauseStateStore.appURL(environment: ["SLIPCARD_SETTINGS": settingsFile.path])
        try PauseStateStore.save(.forAnHour(until: t(3700)), to: file)
        // Settings arriving from another machine (rewritten settings file, a
        // new interval) leave the local pause alone, on disk and in memory.
        var imported = Settings.defaults
        imported.intervalMinutes = 30
        try SettingsStore.save(imported, to: settingsFile)
        #expect(PauseStateStore.load(from: file) == .forAnHour(until: t(3700)))
        var s = Scheduler(settings: .defaults, now: t(0))
        s.pauseForAnHour(now: t(100))
        s.apply(imported, now: t(200))
        #expect(s.pause(now: t(300)) == .forAnHour(until: t(3700)))
        var forever = Scheduler(settings: .defaults, now: t(0))
        forever.pauseUntilResumed(now: t(10))
        forever.apply(imported, now: t(20))
        #expect(forever.pause(now: t(99999)) == .untilResumed)
        // A remote machine's paused state file does not pause this one.
        let remote = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: remote) }
        try PauseStateStore.save(.untilResumed, to: PauseStateStore.url(besideSettings: remote.appendingPathComponent("settings.json")))
        #expect(PauseStateStore.load(from: file) == .forAnHour(until: t(3700)))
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

    @Test func ac4IconIsDimmedOnlyOnAnAnkiFailureInEveryCombination() {
        for base in combinations() {
            for (name, state) in pauseVariants(base) {
                let menu = TrayMenu(state, utcOffset: plusTwo)
                var failed = false
                if case .failed = state.anki { failed = true }
                #expect(menu.iconDimmed == failed, "\(name) \(base)")
                // each held state shows its own line
                #expect(menu.stateLines.contains("Inactive machine marker") == (state.inactiveMachine != nil), "\(name)")
                #expect(menu.stateLines.contains("Outside schedule marker") == (state.outsideSchedule != nil), "\(name)")
                #expect(menu.stateLines.contains("Demo mode marker") == (state.demoMode != nil), "\(name)")
                #expect(menu.stateLines.contains { $0.hasPrefix("Paused until") } == (name != "free"), "\(name)")
            }
        }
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

    @Test func ac4MenuWithAllStatesListsThemInTheAgreedOrder() {
        var forever = TrayState()
        forever.pausedUntilResumed = true
        for pause in [forever, TrayState(pausedUntil: ten)] {
            var state = pause
            state.anki = .failed(.timedOut)
            state.inactiveMachine = "Inactive machine marker"
            state.outsideSchedule = "Outside schedule marker"
            state.demoMode = "Demo mode marker"
            let menu = TrayMenu(state, utcOffset: plusTwo)
            let lines = menu.stateLines
            let order = [
                lines.firstIndex(of: AnkiState.failed(.timedOut).description),
                lines.firstIndex(of: "Inactive machine marker"),
                lines.firstIndex { $0.hasPrefix("Paused until") },
                lines.firstIndex(of: "Outside schedule marker"),
                lines.firstIndex(of: "Demo mode marker"),
            ]
            #expect(order.allSatisfy { $0 != nil }, "\(lines)")
            let idx = order.compactMap { $0 }
            #expect(idx == idx.sorted() && Set(idx).count == 5, "\(lines)")
            // Outside the installed app the Start at login item is an info
            // item too, but it is not a state line.
            let infos = menu.items.filter { $0.kind == .info }.map(\.title)
            #expect(infos.filter { $0 != "Start at login: only from the installed app" } == lines)
        }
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
        let defaultInterval = try #require(root["interval_seconds"] as? Double)
        let cases = try #require(root["cases"] as? [[String: Any]])
        #expect(cases.count >= 14)
        var intervals = Set<Int>()
        // transition kind -> intervals it ran at, classified from the steps
        var transitions: [String: Set<Int>] = [:]

        for c in cases {
            let name = c["name"] as? String ?? "?"
            let interval = (c["interval_seconds"] as? Double) ?? defaultInterval
            intervals.insert(Int(interval))
            var settings = Settings.defaults
            settings.intervalMinutes = Int(interval / 60)
            let start = (c["start"] as? Double) ?? 0
            var s = Scheduler(settings: settings, now: t(start), utcOffset: { _ in 0 })
            if let r = c["restored_pause"] as? [String: Any] {
                switch r["kind"] as? String {
                case "until_resumed": s.restore(.untilResumed, now: t(start))
                case "for_an_hour": s.restore(.forAnHour(until: t(r["until"] as? Double ?? 0)), now: t(start))
                default: Issue.record("\(name): unknown restored pause")
                }
            }
            // what the case believes is running: nil, "forever", or the hour's end
            var running: (kind: String, until: Double)?
            if let r = c["restored_pause"] as? [String: Any] {
                running = r["kind"] as? String == "until_resumed" ? ("forever", 0) : ("hour", r["until"] as? Double ?? 0)
            }
            for (i, step) in (c["steps"] as? [[String: Any]] ?? []).enumerated() {
                let atSeconds = step["at"] as? Double ?? 0
                switch step["do"] as? String {
                case "pause_for_an_hour": running = ("hour", atSeconds + 3600)
                case "pause_until_resumed": running = ("forever", 0)
                case "resume":
                    if let r = running {
                        transitions[r.kind == "forever" ? "resume from until resumed" : atSeconds < r.until ? "resume from an hour pause" : "resume after the hour", default: []].insert(Int(interval))
                    }
                    running = nil
                case "tick" where step["expect"] as? Bool == true:
                    if let r = running, r.kind == "hour", atSeconds >= r.until { transitions["hour pause expiry", default: []].insert(Int(interval)) }
                    running = nil
                default: break
                }
                let at = t(atSeconds)
                let label = "\(name) step \(i)"
                switch step["do"] as? String {
                case "pause_for_an_hour": s.pauseForAnHour(now: at)
                case "pause_until_resumed": s.pauseUntilResumed(now: at)
                case "resume": s.resume(now: at)
                case "popup_closed": s.popupClosed(now: at)
                case "did_wake": s.didWake(now: at)
                case "set_interval":
                    settings.intervalMinutes = Int((step["seconds"] as? Double ?? 0) / 60)
                    s.apply(settings, now: at)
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
        // AC-5: more than one interval is exercised, so 900 s cannot be hard-coded.
        #expect(intervals.isSuperset(of: [300, 900, 2700]), "\(intervals)")
        // AC-5, AC-6: every transition runs at each of the three intervals.
        for kind in ["resume from until resumed", "resume from an hour pause", "hour pause expiry"] {
            #expect(transitions[kind, default: []].isSuperset(of: [300, 900, 2700]), "\(kind): \(transitions[kind, default: []].sorted())")
        }
    }

    /// Visible prose only: no HTML comments, no fenced code. Blocks are
    /// paragraphs and list items, lowercased.
    static func visibleBlocks(_ source: String) -> [String] {
        var text = source
        while let open = text.range(of: "<!--") {
            let end = text.range(of: "-->", range: open.lowerBound..<text.endIndex)?.upperBound ?? text.endIndex
            text.removeSubrange(open.lowerBound..<end)
        }
        var blocks = [""]
        var fenced = false
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let t = line.drop { $0 == " " || $0 == "\t" }
            if t.hasPrefix("```") || t.hasPrefix("~~~") { fenced.toggle(); continue }
            let digits = t.prefix { $0.isASCII && $0.isNumber }
            let item = t.hasPrefix("- ") || t.hasPrefix("* ") || (!digits.isEmpty && t.dropFirst(digits.count).hasPrefix(". "))
            if fenced || t.isEmpty || item {
                if !blocks[blocks.count - 1].isEmpty { blocks.append("") }
                if fenced || t.isEmpty { continue }
            }
            blocks[blocks.count - 1] += " " + t
        }
        return blocks.map { $0.lowercased() }
    }

    /// A visible block names `phrase` and says more than the name.
    static func describes(_ text: String, _ phrase: String, anyOf words: [String]) -> Bool {
        visibleBlocks(text).contains { block in
            guard block.contains(phrase) else { return false }
            let rest = block.replacingOccurrences(of: phrase, with: "")
            return rest.trimmingCharacters(in: .whitespaces).count >= 40 && words.contains { rest.contains($0) }
        }
    }

    @Test func ac6DocCheckIgnoresCommentsAndCode() {
        let words = ["hour", "popup", "resume"]
        let hidden = "<!-- Pause for an hour: nothing comes until Resume ends it, a long enough sentence -->\n```\nPause for an hour and then a long enough line in a code fence, resume popup\n```\n"
        #expect(!Self.describes(hidden, "pause for an hour", anyOf: words))
        #expect(!Self.describes("Pause for an hour\n", "pause for an hour", anyOf: words))
        #expect(Self.describes("- Pause for an hour: no popup comes until the hour is over, or Resume.\n", "pause for an hour", anyOf: words))
    }

    @Test func ac6DocumentsDescribeBothPauses() throws {
        for name in ["README.md", "docs/architecture.md", "docs/development.md"] {
            let text = try String(contentsOf: Self.repoRoot.appendingPathComponent(name), encoding: .utf8)
            #expect(Self.describes(text, "pause for an hour", anyOf: ["hour", "popup", "resume"]), "\(name): pause for an hour")
            #expect(Self.describes(text, "pause until resumed", anyOf: ["resume", "popup"]), "\(name): pause until resumed")
        }
    }
}
