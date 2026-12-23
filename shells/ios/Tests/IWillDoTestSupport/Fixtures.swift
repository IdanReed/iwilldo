import Foundation
import IWillDoKit

/// The repository's files the tests read.
public enum Repo {
    /// shells/ios/Tests/IWillDoTestSupport/Fixtures.swift → the repository root.
    public static let root: URL = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()

    public static let shell = root.appendingPathComponent("shells/ios")
    public static let fixtures = root.appendingPathComponent("fixtures/viewmodels")
    public static let schema = shell.appendingPathComponent("Generated/schema.json")

    public static func fixture(_ name: String) throws -> JSON {
        try JSON.parse([UInt8](Data(contentsOf: fixtures.appendingPathComponent(name + ".json"))))
    }

    /// Every fixture's name (without `.json`), sorted.
    public static func fixtureNames() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: fixtures.path)
            .filter { $0.hasSuffix(".json") }
            .map { String($0.dropLast(5)) }
            .sorted()
    }

    public static func transcoder() throws -> Transcoder {
        Transcoder(schema: try TypeSchema.load(schema))
    }

    private static let cache = NSLock()
    nonisolated(unsafe) private static var views: [String: ViewModel] = [:]

    /// The eight themes, from Settings' choices, in the core's order.
    public static func themes() throws -> [Theme] {
        guard case .settings(let settings)? = try view("overlay__settings").overlay else { return [] }
        return settings.palettes.map(Theme.init)
    }

    /// The theme the fixtures wear, and a dark one.
    public static func light() throws -> Theme { Theme(try view("app__loaded").theme) }
    public static func dark() throws -> Theme { try themes().first { $0.dark }! }

    /// The fixture as the generated `ViewModel` (every fixture is a whole one).
    public static func view(_ name: String) throws -> ViewModel {
        cache.lock()
        defer { cache.unlock() }
        if let view = views[name] { return view }
        let view = try transcoder().decode(ViewModel.self, from: fixture(name))
        views[name] = view
        return view
    }
}
