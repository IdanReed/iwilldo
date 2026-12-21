import Foundation

/// Finds the App Group the app and its widget share.
///
/// Free-account signers rewrite the group ID we ask for, so the signed ID is
/// never hardcoded:
/// - SideStore / AltStore: `group.com.idanreed.iwilldo` becomes
///   `group.com.idanreed.iwilldo.<TEAMID>`. Releases up to 0.7.0-alpha also write
///   the rewritten IDs into each bundle's Info.plist as `ALTAppGroups`.
/// - xtool 2.x: `group.XTL-<id>.com.idanreed.iwilldo`. xtool 1.x drops App Groups
///   on free accounts entirely.
///
/// Lookup order: `ALTAppGroups`, then the entitlements in the bundle's
/// `embedded.mobileprovision`, then the unmodified ID (a paid team or Xcode build).
public enum AppGroup {
    public static let requested = "group.com.idanreed.iwilldo"
    static let marker = "com.idanreed.iwilldo"

    public static func resolve(infoDictionary: [String: Any]?, provisioningProfile: Data?) -> String {
        if let info = infoDictionary, let id = pick(groups(fromInfoDictionary: info)) {
            return id
        }
        if let profile = provisioningProfile, let id = pick(groups(fromProvisioningProfile: profile)) {
            return id
        }
        return requested
    }

    public static func groups(fromInfoDictionary info: [String: Any]) -> [String] {
        info["ALTAppGroups"] as? [String] ?? []
    }

    /// `embedded.mobileprovision` is a CMS envelope around an XML plist; the
    /// plist is stored in clear, so slice it out instead of verifying the CMS.
    public static func groups(fromProvisioningProfile data: Data) -> [String] {
        let bytes = [UInt8](data)
        guard let start = find(Array("<?xml".utf8), in: bytes, from: 0),
              let endTag = find(Array("</plist>".utf8), in: bytes, from: start)
        else { return [] }
        let xml = Data(bytes[start..<(endTag + "</plist>".utf8.count)])
        guard let plist = try? PropertyListSerialization.propertyList(from: xml, format: nil) as? [String: Any],
              let entitlements = plist["Entitlements"] as? [String: Any]
        else { return [] }
        return entitlements["com.apple.security.application-groups"] as? [String] ?? []
    }

    static func pick(_ groups: [String]) -> String? {
        groups.first { $0.contains(marker) } ?? groups.first
    }

    private static func find(_ needle: [UInt8], in haystack: [UInt8], from offset: Int) -> Int? {
        guard needle.count <= haystack.count else { return nil }
        var index = offset
        while index + needle.count <= haystack.count {
            if haystack[index..<(index + needle.count)].elementsEqual(needle) {
                return index
            }
            index += 1
        }
        return nil
    }
}

#if os(iOS)
extension AppGroup {
    /// The group for the running bundle (app or extension: each has its own
    /// Info.plist and provisioning profile).
    public static var current: String {
        let profile = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision")
            .flatMap { try? Data(contentsOf: $0) }
        return resolve(infoDictionary: Bundle.main.infoDictionary, provisioningProfile: profile)
    }

    public static var defaults: UserDefaults? {
        UserDefaults(suiteName: current)
    }
}
#endif
