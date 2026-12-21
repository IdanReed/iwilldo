import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The bundle metadata the code relies on: what xtool merges into the app's
/// and the extensions' Info.plists, their entitlements, and the names the
/// SwiftUI code (compiled only with the SDK) must agree with.
final class PackagingTests: XCTestCase {
    private func plist(_ name: String) throws -> [String: Any] {
        try plist(path: "Support/\(name)")
    }

    private func plist(path: String) throws -> [String: Any] {
        let data = try Data(contentsOf: Repo.shell.appendingPathComponent(path))
        return try XCTUnwrap(PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any])
    }

    private func source(_ path: String) throws -> String {
        try String(contentsOf: Repo.shell.appendingPathComponent(path), encoding: .utf8)
    }

    /// A plist value with dictionaries in key order, for comparing.
    private func canonical(_ value: Any) -> String {
        switch value {
        case let dictionary as [String: Any]:
            return "{" + dictionary.keys.sorted().map { "\($0)=\(canonical(dictionary[$0]!))" }.joined(separator: ";") + "}"
        case let array as [Any]:
            return "[" + array.map(canonical).joined(separator: ",") + "]"
        default:
            return "\(value)"
        }
    }

    func testTheAppsInfoPlistMatchesTheCode() throws {
        let info = try plist("IWillDo-Info.plist")
        let schemes = (info["CFBundleURLTypes"] as? [[String: Any]])?.flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] }
        XCTAssertEqual(schemes, [DeepLink.scheme], "the OIDC redirect and the widget's links share the app's scheme")
        XCTAssertTrue("com.idanreed.iwilldo:/oauth2redirect".hasPrefix(DeepLink.scheme + ":"))
        XCTAssertEqual(info["CFBundleDisplayName"] as? String, "IWillDo")
        XCTAssertEqual(info["BGTaskSchedulerPermittedIdentifiers"] as? [String], ["com.idanreed.iwilldo.sync"])
        XCTAssertTrue(try source("Sources/IWillDoApp/Platform.swift").contains(#"static let identifier = "com.idanreed.iwilldo.sync""#))
        XCTAssertEqual(info["UIBackgroundModes"] as? [String], ["fetch"])
        XCTAssertNil(info["NSAppTransportSecurity"], "every configuration's keys: no ATS exception")
    }

    /// `ios-codegen` writes the app's Info.plist per configuration and
    /// `ios-build` hands xtool the one it builds: the release app carries no
    /// App Transport Security exception, the debug app only
    /// `NSAllowsLocalNetworking`.
    func testOnlyTheDebugAppMayUsePlainHTTP() throws {
        let shared = try plist("IWillDo-Info.plist")
        let release = try plist(path: "Generated/Info/IWillDo-Info.release.plist")
        let debug = try plist(path: "Generated/Info/IWillDo-Info.debug.plist")

        XCTAssertNil(release["NSAppTransportSecurity"], "a release build is https only")
        XCTAssertEqual(canonical(release), canonical(shared), "release: the shared keys, nothing else")

        let ats = try XCTUnwrap(debug["NSAppTransportSecurity"] as? [String: Any])
        XCTAssertEqual(ats.keys.sorted(), ["NSAllowsLocalNetworking"], "no blanket HTTP")
        XCTAssertEqual(ats["NSAllowsLocalNetworking"] as? Bool, true)
        var rest = debug
        rest["NSAppTransportSecurity"] = nil
        XCTAssertEqual(canonical(rest), canonical(shared), "debug: the shared keys plus the ATS exception")
    }

    func testTheExtensionsAndTheAppGroup() throws {
        let widget = try plist("IWillDoWidget-Info.plist")
        XCTAssertEqual(
            (widget["NSExtension"] as? [String: Any])?["NSExtensionPointIdentifier"] as? String,
            "com.apple.widgetkit-extension")
        let share = try XCTUnwrap(try plist("IWillDoShare-Info.plist")["NSExtension"] as? [String: Any])
        XCTAssertEqual(share["NSExtensionPointIdentifier"] as? String, "com.apple.share-services")
        let principal = try XCTUnwrap(share["NSExtensionPrincipalClass"] as? String)
        XCTAssertTrue(
            try source("Sources/IWillDoShare/ShareViewController.swift").contains("@objc(\(principal))"),
            "the principal class is ShareViewController's Objective-C name")
        let rule = (share["NSExtensionAttributes"] as? [String: Any])?["NSExtensionActivationRule"] as? [String: Any]
        XCTAssertEqual(rule?["NSExtensionActivationSupportsText"] as? Bool, true)
        for name in ["IWillDo.entitlements", "IWillDoWidget.entitlements", "IWillDoShare.entitlements"] {
            XCTAssertEqual(try plist(name)["com.apple.security.application-groups"] as? [String], [AppGroup.requested], name)
        }
    }

    func testXtoolBuildsTheGeneratedPlistAndBothExtensions() throws {
        let xtool = try source("xtool.yml")
        XCTAssertTrue(xtool.contains("\ninfoPath: Generated/Info/IWillDo-Info.plist\n"), "xtool builds the generated plist")
        XCTAssertTrue(xtool.contains("\nentitlementsPath: Support/IWillDo.entitlements\n"))
        let package = try source("Package.swift")
        for (product, bundle) in [("IWillDoWidget", "com.idanreed.iwilldo.widget"), ("IWillDoShare", "com.idanreed.iwilldo.share")] {
            XCTAssertTrue(xtool.contains("  - product: \(product)\n    bundleID: \(bundle)\n"), product)
            XCTAssertTrue(xtool.contains("infoPath: Support/\(product)-Info.plist"), product)
            XCTAssertTrue(xtool.contains("entitlementsPath: Support/\(product).entitlements"), product)
            XCTAssertTrue(package.contains(#".library(name: "\#(product)", targets: ["\#(product)"])"#), product)
        }
    }

    func testTheExtensionsNeverLinkTheCore() throws {
        // They read the App Group; only the app links libiwilldo_ffi.a.
        let package = try source("Package.swift")
        XCTAssertTrue(package.contains(#".target(name: "IWillDoWidget", dependencies: ["IWillDoUI"]"#))
        XCTAssertTrue(package.contains(#".target(name: "IWillDoShare", dependencies: ["IWillDoUI"]"#))
        XCTAssertTrue(package.contains(#".target(name: "IWillDoUI", dependencies: ["IWillDoKit"]"#))
        for file in ["Sources/IWillDoWidget/TodayWidget.swift", "Sources/IWillDoShare/ShareViewController.swift"] {
            XCTAssertFalse(try source(file).contains("import IWillDoCore"), file)
        }
    }
}
