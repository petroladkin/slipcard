import Foundation

/// A pause that runs: for an hour, or until the person resumes.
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
