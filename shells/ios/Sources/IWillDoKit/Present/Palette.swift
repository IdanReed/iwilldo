import Foundation

/// An sRGB colour.
public struct RGB: Hashable, CustomStringConvertible {
    public let red: UInt8
    public let green: UInt8
    public let blue: UInt8

    public init(_ red: UInt8, _ green: UInt8, _ blue: UInt8) {
        self.red = red
        self.green = green
        self.blue = blue
    }

    /// `#rrggbb` (case-insensitive), as the core and the server validate it.
    public init?(hex: String) {
        let digits = Array(hex.utf8)
        guard digits.count == 7, digits[0] == UInt8(ascii: "#") else { return nil }
        var value: UInt32 = 0
        for d in digits.dropFirst() {
            guard let nibble = RGB.nibble(d) else { return nil }
            value = value << 4 | UInt32(nibble)
        }
        self.init(UInt8((value >> 16) & 0xFF), UInt8((value >> 8) & 0xFF), UInt8(value & 0xFF))
    }

    private static func nibble(_ d: UInt8) -> UInt8? {
        switch d {
        case UInt8(ascii: "0")...UInt8(ascii: "9"): return d - UInt8(ascii: "0")
        case UInt8(ascii: "a")...UInt8(ascii: "f"): return d - UInt8(ascii: "a") + 10
        case UInt8(ascii: "A")...UInt8(ascii: "F"): return d - UInt8(ascii: "A") + 10
        default: return nil
        }
    }

    public var hex: String { String(format: "#%02x%02x%02x", red, green, blue) }
    public var description: String { hex }

    /// WCAG relative luminance.
    public var luminance: Double {
        func linear(_ c: UInt8) -> Double {
            let v = Double(c) / 255
            return v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    /// WCAG contrast ratio.
    public func contrast(with other: RGB) -> Double {
        let (a, b) = (luminance, other.luminance)
        return (max(a, b) + 0.05) / (min(a, b) + 0.05)
    }

    public static let white = RGB(255, 255, 255)
    public static let black = RGB(0, 0, 0)
}

/// The colours the view models name. The core sends a preset key (`red
/// orange yellow green teal blue purple pink`) or `#rrggbb` for project and
/// member colours, and `NatureVm` for a task's nature; this is how iOS draws
/// them: the presets are Apple's system colours (their light and dark
/// variants, written out because xtool has no asset catalogs), and a nature
/// is a small marker in the must (red) or nice (green) colour.
public enum Palette {
    public static let presets = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "pink"]

    /// UIKit's `systemRed` … `systemPink`, light and dark.
    static let system: [String: (light: RGB, dark: RGB)] = [
        "red": (RGB(255, 59, 48), RGB(255, 69, 58)),
        "orange": (RGB(255, 149, 0), RGB(255, 159, 10)),
        "yellow": (RGB(255, 204, 0), RGB(255, 214, 10)),
        "green": (RGB(52, 199, 89), RGB(48, 209, 88)),
        "teal": (RGB(48, 176, 199), RGB(64, 200, 224)),
        "blue": (RGB(0, 122, 255), RGB(10, 132, 255)),
        "purple": (RGB(175, 82, 222), RGB(191, 90, 242)),
        "pink": (RGB(255, 45, 85), RGB(255, 55, 95)),
    ]

    /// A preset key or `#rrggbb` in the given theme; nil for none (`nil`,
    /// empty) or a value the core would never send.
    public static func color(_ key: String?, dark: Bool) -> RGB? {
        guard let key, !key.isEmpty else { return nil }
        if let preset = system[key] { return dark ? preset.dark : preset.light }
        return RGB(hex: key)
    }

    /// The nature marker: must (red), nice (green), none for unknown.
    public static func nature(_ nature: NatureVm, dark: Bool) -> RGB? {
        switch nature {
        case .red: return color("red", dark: dark)
        case .green: return color("green", dark: dark)
        case .unknown: return nil
        }
    }

    /// Text on a filled chip: white where it reaches WCAG's 3:1 for large
    /// or bold text (blue, purple, pink, red), else black (yellow, green,
    /// teal, light hex colours).
    public static func text(on background: RGB) -> RGB {
        background.contrast(with: .white) >= 3 ? .white : .black
    }
}
