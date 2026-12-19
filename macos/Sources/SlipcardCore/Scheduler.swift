import Foundation

/// Decides when a popup comes. Plain logic: it never reads the clock, the
/// caller passes the time to every call, and a function gives the UTC
/// offset at an instant so quiet hours work in local time. The app arms one
/// timer at `nextFire` and calls `tick` when it fires.
///
/// Rules:
/// - the first popup comes one interval after `start`;
/// - the next interval starts when the popup closes, so popups never stack;
/// - pause for an hour: no popup until the hour is over, then the first one
///   one interval after the pause ends; `resume` ends the pause at once;
/// - quiet hours: no popup inside the range (it may cross midnight); a popup
///   due inside it moves to the end of the range;
/// - next word now shows a popup at once, also during a pause or quiet
///   hours, and the interval restarts when that popup closes;
/// - after sleep or a long absence at most one popup comes, one interval
///   after wake: a tick more than `lateness` after the due time restarts the
///   wait instead of showing the missed popup.
public enum Pause: Equatable, Sendable {
    case forAnHour(until: Date)
    case untilResumed
}

/// The state file of the pause, beside the settings file. It belongs to one
/// machine: nothing the app shares (Anki media, groups, settings import)
/// carries it.
public enum PauseStateStore {
    public static let fileName = "pause-state.json"

    public static func url(besideSettings settings: URL) -> URL {
        settings.deletingLastPathComponent().appendingPathComponent(fileName)
    }

    /// Writes the pause; nil removes the file.
    public static func save(_ pause: Pause?, to url: URL) throws {
        guard let pause else {
            if FileManager.default.fileExists(atPath: url.path) { try FileManager.default.removeItem(at: url) }
            return
        }
        let object: [String: Any]
        switch pause {
        case .untilResumed: object = ["kind": "until_resumed"]
        case .forAnHour(let until): object = ["kind": "for_an_hour", "until": until.timeIntervalSince1970]
        }
        let data = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url, options: .atomic)
    }

    /// A missing or unreadable file means no pause.
    public static func load(from url: URL) -> Pause? {
        guard let data = try? Data(contentsOf: url),
            let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else { return nil }
        switch object["kind"] as? String {
        case "until_resumed": return .untilResumed
        case "for_an_hour":
            guard let until = object["until"] as? Double, until.isFinite else { return nil }
            return .forAnHour(until: Date(timeIntervalSince1970: until))
        default: return nil
        }
    }

    /// The file the app uses: beside the local settings file.
    public static func appURL(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        url(besideSettings: SettingsStore.defaultURL(environment: environment))
    }
}

public struct Scheduler: Sendable {
    public enum Phase: Equatable, Sendable {
        case waiting(due: Date)
        case showing
    }

    public typealias UTCOffset = @Sendable (Date) -> Int

    /// How late a tick may be and still show the popup it was armed for.
    public static let lateness: TimeInterval = 60
    public static let pauseLength: TimeInterval = 3600

    public private(set) var phase: Phase
    public private(set) var pausedUntil: Date?
    public private(set) var pausedUntilResumed = false
    public private(set) var interval: TimeInterval
    public private(set) var quietHours: (start: ClockTime, end: ClockTime)?
    private let utcOffset: UTCOffset

    /// Starts waiting: the first popup is one interval after `now`.
    public init(
        settings: Settings, now: Date,
        utcOffset: @escaping UTCOffset = { TimeZone.current.secondsFromGMT(for: $0) }
    ) {
        interval = TimeInterval(settings.intervalMinutes * 60)
        quietHours = settings.quietHoursEnabled ? (settings.quietHoursStart, settings.quietHoursEnd) : nil
        self.utcOffset = utcOffset
        phase = .waiting(due: now.addingTimeInterval(interval))
    }

    /// New interval or quiet hours (from the tray or the settings file);
    /// the wait restarts from `now`.
    public mutating func apply(_ settings: Settings, now: Date) {
        interval = TimeInterval(settings.intervalMinutes * 60)
        quietHours = settings.quietHoursEnabled ? (settings.quietHoursStart, settings.quietHoursEnd) : nil
        if case .waiting = phase { phase = .waiting(due: now.addingTimeInterval(interval)) }
    }

    /// When the app should arm its timer next; nil while a popup is shown.
    public var nextFire: Date? {
        guard case .waiting(let due) = phase else { return nil }
        if pausedUntilResumed { return nil }
        if let p = pausedUntil, due < p { return p }
        return isQuiet(due) ? quietEnd(after: due) : due
    }

    /// Called when the timer fires (or at any time). True: show a popup now.
    public mutating func tick(now: Date) -> Bool {
        guard case .waiting(let due) = phase else { return false }
        if pausedUntilResumed { return false }
        if let p = pausedUntil {
            if now < p { return false }
            pausedUntil = nil
        }
        guard now >= due else { return false }
        if now.timeIntervalSince(due) > Self.lateness {
            // Asleep or suspended through the due time: start over, no burst.
            phase = .waiting(due: now.addingTimeInterval(interval))
            return false
        }
        if isQuiet(now) {
            phase = .waiting(due: quietEnd(after: now))
            return false
        }
        phase = .showing
        return true
    }

    /// The popup closed (answered, closed or timed out).
    public mutating func popupClosed(now: Date) {
        phase = .waiting(due: now.addingTimeInterval(interval))
    }

    public mutating func pauseForAnHour(now: Date) {
        pausedUntilResumed = false
        let end = now.addingTimeInterval(Self.pauseLength)
        pausedUntil = end
        if case .waiting = phase { phase = .waiting(due: end.addingTimeInterval(interval)) }
    }

    public mutating func resume(now: Date) {
        guard pausedUntil != nil || pausedUntilResumed else { return }
        pausedUntil = nil
        pausedUntilResumed = false
        if case .waiting = phase { phase = .waiting(due: now.addingTimeInterval(interval)) }
    }

    /// No popup until `resume`; "next word now" still works.
    public mutating func pauseUntilResumed(now: Date) {
        pausedUntil = nil
        pausedUntilResumed = true
    }

    /// The pause to keep in the state file; nil when none runs at `now`.
    public func pause(now: Date) -> Pause? {
        if pausedUntilResumed { return .untilResumed }
        if let p = pausedUntil, now < p { return .forAnHour(until: p) }
        return nil
    }

    /// A pause found at start (from the state file). An hour pause already
    /// over is dropped; nothing is shown or caught up either way.
    public mutating func restore(_ pause: Pause?, now: Date) {
        switch pause {
        case nil: break
        case .untilResumed: pauseUntilResumed(now: now)
        case .forAnHour(let until):
            guard until > now else { return }
            pausedUntilResumed = false
            pausedUntil = until
            if case .waiting = phase { phase = .waiting(due: until.addingTimeInterval(interval)) }
        }
    }

    public func isPaused(now: Date) -> Bool {
        pausedUntilResumed || (pausedUntil.map { now < $0 } ?? false)
    }

    /// "Next word now": true unless a popup is already on screen.
    public mutating func nextWordNow(now: Date) -> Bool {
        if case .showing = phase { return false }
        phase = .showing
        return true
    }

    /// The machine woke up: one interval from now before the next popup.
    public mutating func didWake(now: Date) {
        if case .waiting = phase { phase = .waiting(due: now.addingTimeInterval(interval)) }
    }

    // MARK: quiet hours

    /// Whether `date` falls inside quiet hours (start included, end not; a
    /// range with start equal to end is empty).
    public func isQuiet(_ date: Date) -> Bool {
        guard let (start, end) = quietHours else { return false }
        let s = start.hour * 60 + start.minute
        let e = end.hour * 60 + end.minute
        let m = minuteOfDay(date)
        if s == e { return false }
        return s < e ? (m >= s && m < e) : (m >= s || m < e)
    }

    /// The first instant after `date` at which quiet hours end.
    public func quietEnd(after date: Date) -> Date {
        guard let (_, end) = quietHours else { return date }
        let local = date.timeIntervalSince1970 + TimeInterval(utcOffset(date))
        let dayStart = (local / 86400).rounded(.down) * 86400
        var endLocal = dayStart + TimeInterval((end.hour * 60 + end.minute) * 60)
        if endLocal <= local { endLocal += 86400 }
        // The offset at the end itself, in case a DST change lies between.
        let guess = Date(timeIntervalSince1970: endLocal - TimeInterval(utcOffset(date)))
        return Date(timeIntervalSince1970: endLocal - TimeInterval(utcOffset(guess)))
    }

    private func minuteOfDay(_ date: Date) -> Int {
        let local = Int((date.timeIntervalSince1970 + TimeInterval(utcOffset(date))).rounded(.down))
        return ((local % 86400) + 86400) % 86400 / 60
    }
}
