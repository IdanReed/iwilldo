import Foundation

/// The facet registry behind the generated Swift types
/// (`Generated/schema.json`, written by `nix run .#ios-codegen` from
/// `codegen schema`). It knows field and variant *names*, which
/// the generated bincode code doesn't, so serde-JSON can be transcoded to
/// bincode and read with the generated decoders.
public struct TypeSchema {
    public indirect enum Format: Equatable {
        case unit, bool, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64, char, str, bytes
        case option(Format)
        case seq(Format)
        case tuple([Format])
        case tupleArray(Format, Int)
        case map(key: Format, value: Format)
        case typeName(String)
    }

    public struct Field: Equatable {
        public var name: String
        public var format: Format
    }

    public enum VariantPayload: Equatable {
        case unit
        case newType(Format)
        case tuple([Format])
        case fields([Field])
    }

    public struct Variant: Equatable {
        public var index: UInt32
        public var name: String
        public var payload: VariantPayload
    }

    public enum Container: Equatable {
        case unitStruct
        case newTypeStruct(Format)
        case tupleStruct([Format])
        case structure([Field])
        case enumeration([Variant])
    }

    public enum SchemaError: Error, Equatable {
        case malformed(String)
    }

    public private(set) var types: [String: Container] = [:]

    public init(json: JSON) throws {
        guard case .array(let entries) = json else { throw SchemaError.malformed("top level") }
        for entry in entries {
            guard case .string(let name)? = entry["name"], let format = entry["format"] else {
                throw SchemaError.malformed("entry")
            }
            types[name] = try Self.container(format, name)
        }
    }

    public static func load(_ url: URL) throws -> TypeSchema {
        try TypeSchema(json: JSON.parse([UInt8](Data(contentsOf: url))))
    }

    // MARK: facet_generate's serde shapes

    /// `{"KIND": payload}`
    private static func tagged(_ json: JSON, _ context: String) throws -> (String, JSON) {
        guard case .object(let members) = json, members.count == 1 else {
            throw SchemaError.malformed(context)
        }
        return (members[0].key, members[0].value)
    }

    /// `[value, docs]` → value
    private static func first(_ json: JSON, _ context: String) throws -> JSON {
        guard case .array(let items) = json, let value = items.first else { throw SchemaError.malformed(context) }
        return value
    }

    private static func container(_ json: JSON, _ name: String) throws -> Container {
        let (kind, payload) = try tagged(json, name)
        switch kind {
        case "UNITSTRUCT":
            return .unitStruct
        case "NEWTYPESTRUCT":
            return .newTypeStruct(try format(first(payload, name)))
        case "TUPLESTRUCT":
            guard case .array(let formats) = try first(payload, name) else { throw SchemaError.malformed(name) }
            return .tupleStruct(try formats.map(format))
        case "STRUCT":
            return .structure(try fields(first(payload, name), name))
        case "ENUM":
            guard case .object(let variants) = try first(payload, name) else { throw SchemaError.malformed(name) }
            return .enumeration(
                try variants.map { member in
                    guard let index = UInt32(member.key) else { throw SchemaError.malformed("\(name) index") }
                    let (variantName, body) = try tagged(member.value, name)
                    return Variant(index: index, name: variantName, payload: try variantPayload(first(body, name), name))
                }.sorted { $0.index < $1.index })
        default:
            throw SchemaError.malformed("\(name): container \(kind)")
        }
    }

    /// `[{"name": [format, docs]}, …]`
    private static func fields(_ json: JSON, _ context: String) throws -> [Field] {
        guard case .array(let items) = json else { throw SchemaError.malformed(context) }
        return try items.map { item in
            let (name, body) = try tagged(item, context)
            return Field(name: name, format: try format(first(body, context)))
        }
    }

    private static func variantPayload(_ json: JSON, _ context: String) throws -> VariantPayload {
        if case .string("UNIT") = json { return .unit }
        let (kind, body) = try tagged(json, context)
        switch kind {
        case "NEWTYPE": return .newType(try format(body))
        case "TUPLE":
            guard case .array(let formats) = body else { throw SchemaError.malformed(context) }
            return .tuple(try formats.map(format))
        case "STRUCT": return .fields(try fields(body, context))
        default: throw SchemaError.malformed("\(context): variant \(kind)")
        }
    }

    private static func format(_ json: JSON) throws -> Format {
        if case .string(let primitive) = json {
            switch primitive {
            case "UNIT": return .unit
            case "BOOL": return .bool
            case "I8": return .i8
            case "I16": return .i16
            case "I32": return .i32
            case "I64": return .i64
            case "U8": return .u8
            case "U16": return .u16
            case "U32": return .u32
            case "U64": return .u64
            case "F32": return .f32
            case "F64": return .f64
            case "CHAR": return .char
            case "STR": return .str
            case "BYTES": return .bytes
            default: throw SchemaError.malformed("format \(primitive)")
            }
        }
        let (kind, body) = try tagged(json, "format")
        switch kind {
        case "TYPENAME":
            guard case .string(let name)? = body["name"] else { throw SchemaError.malformed("TYPENAME") }
            return .typeName(name)
        case "OPTION": return .option(try format(body))
        case "SEQ", "SET": return .seq(try format(body))
        case "TUPLE":
            guard case .array(let formats) = body else { throw SchemaError.malformed("TUPLE") }
            return .tuple(try formats.map(format))
        case "TUPLEARRAY":
            guard let content = body["CONTENT"], case .number(let size)? = body["SIZE"], let n = Int(size) else {
                throw SchemaError.malformed("TUPLEARRAY")
            }
            return .tupleArray(try format(content), n)
        case "MAP":
            guard let key = body["KEY"], let value = body["VALUE"] else { throw SchemaError.malformed("MAP") }
            return .map(key: try format(key), value: try format(value))
        default:
            throw SchemaError.malformed("format \(kind)")
        }
    }
}
