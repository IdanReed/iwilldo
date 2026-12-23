@_exported import Serde
@_exported import SharedTypes

/// A generated type that crosses the FFI as bincode. Every facet-generated
/// struct and enum already has these two methods; the conformances below
/// only name them, so generic code (the core bridge, tests) can encode and
/// decode any of them.
public protocol WireType: Hashable {
    func serialize<S: Serializer>(serializer: S) throws
    static func deserialize<D: Deserializer>(deserializer: D) throws -> Self
}

public enum WireError: Error, Equatable {
    case trailingBytes(type: String, read: Int, total: Int)
}

extension WireType {
    /// The value as bincode. Serializing a generated value only fails for
    /// lengths over 2³¹, which a view model or event never reaches.
    public func bincode() -> [UInt8] {
        let serializer = BincodeSerializer()
        do {
            try serialize(serializer: serializer)
        } catch {
            preconditionFailure("\(Self.self) failed to serialize: \(error)")
        }
        return serializer.get_bytes()
    }

    /// Decodes a whole bincode buffer (trailing bytes are an error).
    public static func fromBincode(_ bytes: [UInt8]) throws -> Self {
        let deserializer = BincodeDeserializer(input: bytes)
        let value = try deserialize(deserializer: deserializer)
        guard deserializer.get_buffer_offset() == bytes.count else {
            throw WireError.trailingBytes(
                type: "\(Self.self)", read: deserializer.get_buffer_offset(), total: bytes.count)
        }
        return value
    }
}

// Messages.
extension Event: WireType {}
extension Requests: WireType {}
extension Request: WireType {}
extension Effect: WireType {}
extension ViewModel: WireType {}

// Effect operations and their outputs.
extension HttpRequest: WireType {}
extension HttpResult: WireType {}
extension TimeOperation: WireType {}
extension TimeResult: WireType {}
extension AuthOperation: WireType {}
extension AuthResult: WireType {}
extension AuthSession: WireType {}
extension PlatformOperation: WireType {}
extension WidgetsOperation: WireType {}

// View-model parts (fixtures, the widget's App Group payload).
extension TodayWidgetVm: WireType {}
extension ThemeVm: WireType {}
extension RowVm: WireType {}
extension ListVm: WireType {}
extension DayVm: WireType {}
extension PlanVm: WireType {}
extension SourcesVm: WireType {}
extension DetailVm: WireType {}
extension EditingVm: WireType {}
extension DialogVm: WireType {}
extension OverlayVm: WireType {}
extension SettingsVm: WireType {}
extension SyncVm: WireType {}
extension ToastVm: WireType {}
extension SelectionVm: WireType {}
extension RuleSpec: WireType {}
extension ProjectForm: WireType {}
