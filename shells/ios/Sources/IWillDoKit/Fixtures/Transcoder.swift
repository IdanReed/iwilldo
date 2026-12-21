import Foundation

/// serde-JSON ⇄ bincode for the generated types, driven by `TypeSchema`
/// (Idid's, adapted). With it the core's JSON fixtures
/// (`fixtures/viewmodels/*.json`) decode into the generated Swift types
/// through their own bincode decoders, and a decoded value can be written
/// back as JSON to compare with the fixture.
///
/// The schema names enum variants as Rust spells them (`ChecklistItem`); the
/// core's view-model enums are `#[serde(rename_all = "snake_case")]`, so the
/// fixtures say `checklist_item`. Decoding accepts either spelling; encoding
/// writes `variantName(rustName)` (snake_case by default).
public struct Transcoder {
    public typealias Format = TypeSchema.Format

    public let schema: TypeSchema
    /// How a variant is spelled in JSON.
    public let variantName: (String) -> String

    public init(schema: TypeSchema, variantName: @escaping (String) -> String = Transcoder.snakeCase) {
        self.schema = schema
        self.variantName = variantName
    }

    /// serde's `rename_all = "snake_case"` for a PascalCase name:
    /// `ChecklistItem` → `checklist_item`.
    public static func snakeCase(_ name: String) -> String {
        var out = ""
        for (i, c) in name.enumerated() {
            if c.isUppercase {
                if i > 0 { out.append("_") }
                out.append(contentsOf: c.lowercased())
            } else {
                out.append(c)
            }
        }
        return out
    }

    public enum TranscodeError: Error, CustomStringConvertible {
        case mismatch(path: String, expected: String, found: String)
        case unknownType(String)
        case unknownVariant(path: String, type: String, variant: String)

        public var description: String {
            switch self {
            case .mismatch(let path, let expected, let found):
                return "\(path): expected \(expected), found \(found)"
            case .unknownType(let name):
                return "unknown type \(name)"
            case .unknownVariant(let path, let type, let variant):
                return "\(path): \(type) has no variant \(variant)"
            }
        }
    }

    // MARK: generated types

    /// Decodes serde JSON of `T` (or of the schema type `typeName`).
    public func decode<T: WireType>(_ type: T.Type, from json: JSON, typeName: String? = nil) throws -> T {
        try T.fromBincode(bincode(json, as: .typeName(typeName ?? "\(T.self)")))
    }

    /// Decodes serde JSON of `Option<T>`.
    public func decodeOptional<T: WireType>(_ type: T.Type, from json: JSON) throws -> T? {
        if case .null = json { return nil }
        return try decode(type, from: json)
    }

    /// The serde JSON of a generated value.
    public func json<T: WireType>(_ value: T, typeName: String? = nil) throws -> JSON {
        try json(value.bincode(), as: .typeName(typeName ?? "\(T.self)"))
    }

    // MARK: JSON → bincode

    public func bincode(_ value: JSON, as format: Format) throws -> [UInt8] {
        let serializer = BincodeSerializer()
        try write(value, format, serializer, "$")
        return serializer.get_bytes()
    }

    private func write(_ value: JSON, _ format: Format, _ s: BincodeSerializer, _ path: String) throws {
        func mismatch(_ expected: String) -> TranscodeError {
            .mismatch(path: path, expected: expected, found: String(value.text.prefix(60)))
        }
        func number<N>(_ parse: (String) -> N?) throws -> N {
            guard case .number(let text) = value, let n = parse(text) else { throw mismatch("\(format)") }
            return n
        }
        switch format {
        case .unit:
            guard case .null = value else { throw mismatch("null") }
        case .bool:
            guard case .bool(let b) = value else { throw mismatch("a bool") }
            try s.serialize_bool(value: b)
        case .i8: try s.serialize_i8(value: number { Int8($0) })
        case .i16: try s.serialize_i16(value: number { Int16($0) })
        case .i32: try s.serialize_i32(value: number { Int32($0) })
        case .i64: try s.serialize_i64(value: number { Int64($0) })
        case .u8: try s.serialize_u8(value: number { UInt8($0) })
        case .u16: try s.serialize_u16(value: number { UInt16($0) })
        case .u32: try s.serialize_u32(value: number { UInt32($0) })
        case .u64: try s.serialize_u64(value: number { UInt64($0) })
        case .f32: try s.serialize_f32(value: number { Float($0) })
        case .f64: try s.serialize_f64(value: number { Double($0) })
        case .char:
            guard case .string(let text) = value, let c = text.first, text.count == 1 else { throw mismatch("a char") }
            try s.serialize_char(value: c)
        case .str:
            guard case .string(let text) = value else { throw mismatch("a string") }
            try s.serialize_str(value: text)
        case .bytes:
            guard case .array(let items) = value else { throw mismatch("bytes") }
            try s.serialize_bytes(
                value: try items.map { item in
                    guard case .number(let text) = item, let b = UInt8(text) else { throw mismatch("a byte") }
                    return b
                })
        case .option(let inner):
            if case .null = value {
                try s.serialize_option_tag(value: false)
            } else {
                try s.serialize_option_tag(value: true)
                try write(value, inner, s, path)
            }
        case .seq(let inner):
            guard case .array(let items) = value else { throw mismatch("an array") }
            try s.serialize_len(value: items.count)
            for (i, item) in items.enumerated() { try write(item, inner, s, "\(path)[\(i)]") }
        case .tuple(let formats):
            guard case .array(let items) = value, items.count == formats.count else { throw mismatch("a tuple") }
            for (i, (item, f)) in zip(items, formats).enumerated() { try write(item, f, s, "\(path).\(i)") }
        case .tupleArray(let inner, let size):
            guard case .array(let items) = value, items.count == size else { throw mismatch("\(size) items") }
            for (i, item) in items.enumerated() { try write(item, inner, s, "\(path)[\(i)]") }
        case .map(let keyFormat, let valueFormat):
            guard case .object(let members) = value else { throw mismatch("an object") }
            try s.serialize_len(value: members.count)
            for member in members {
                // serde_json writes every map key as a string.
                let key: JSON = keyFormat == .str ? .string(member.key) : .number(member.key)
                try write(key, keyFormat, s, "\(path).\(member.key)")
                try write(member.value, valueFormat, s, "\(path).\(member.key)")
            }
        case .typeName(let name):
            try writeContainer(value, name, s, path)
        }
    }

    private func writeContainer(_ value: JSON, _ name: String, _ s: BincodeSerializer, _ path: String) throws {
        guard let container = schema.types[name] else { throw TranscodeError.unknownType(name) }
        switch container {
        case .unitStruct:
            guard case .null = value else {
                throw TranscodeError.mismatch(path: path, expected: "null (\(name))", found: value.text)
            }
        case .newTypeStruct(let inner):
            try write(value, inner, s, path)
        case .tupleStruct(let formats):
            try write(value, .tuple(formats), s, path)
        case .structure(let fields):
            try writeFields(value, fields, name, s, path)
        case .enumeration(let variants):
            let jsonName: String
            let payload: JSON
            switch value {
            case .string(let n):
                jsonName = n
                payload = .null
            case .object(let members) where members.count == 1:
                jsonName = members[0].key
                payload = members[0].value
            default:
                throw TranscodeError.mismatch(path: path, expected: "a variant of \(name)", found: value.text)
            }
            guard
                let variant = variants.first(where: { $0.name == jsonName })
                    ?? variants.first(where: { variantName($0.name) == jsonName })
            else {
                throw TranscodeError.unknownVariant(path: path, type: name, variant: jsonName)
            }
            try s.serialize_variant_index(value: variant.index)
            let at = "\(path).\(jsonName)"
            switch variant.payload {
            case .unit:
                guard case .null = payload else {
                    throw TranscodeError.mismatch(path: at, expected: "a unit variant", found: payload.text)
                }
            case .newType(let inner):
                try write(payload, inner, s, at)
            case .tuple(let formats):
                try write(payload, .tuple(formats), s, at)
            case .fields(let fields):
                try writeFields(payload, fields, name, s, at)
            }
        }
    }

    private func writeFields(
        _ value: JSON, _ fields: [TypeSchema.Field], _ name: String, _ s: BincodeSerializer, _ path: String
    ) throws {
        guard case .object = value else {
            throw TranscodeError.mismatch(path: path, expected: "an object (\(name))", found: value.text)
        }
        for field in fields {
            let at = "\(path).\(field.name)"
            if let member = value[field.name] {
                try write(member, field.format, s, at)
            } else if case .option = field.format {
                try write(.null, field.format, s, at)
            } else {
                throw TranscodeError.mismatch(path: at, expected: "a value", found: "nothing")
            }
        }
    }

    // MARK: bincode → JSON

    public func json(_ bytes: [UInt8], as format: Format) throws -> JSON {
        let d = BincodeDeserializer(input: bytes)
        let value = try read(format, d)
        guard d.get_buffer_offset() == bytes.count else {
            throw TranscodeError.mismatch(
                path: "$", expected: "end of input", found: "\(bytes.count - d.get_buffer_offset()) bytes")
        }
        return value
    }

    private func read(_ format: Format, _ d: BincodeDeserializer) throws -> JSON {
        switch format {
        case .unit: return .null
        case .bool: return .bool(try d.deserialize_bool())
        case .i8: return .number(String(try d.deserialize_i8()))
        case .i16: return .number(String(try d.deserialize_i16()))
        case .i32: return .number(String(try d.deserialize_i32()))
        case .i64: return .number(String(try d.deserialize_i64()))
        case .u8: return .number(String(try d.deserialize_u8()))
        case .u16: return .number(String(try d.deserialize_u16()))
        case .u32: return .number(String(try d.deserialize_u32()))
        case .u64: return .number(String(try d.deserialize_u64()))
        case .f32: return .number("\(try d.deserialize_f32())")
        case .f64: return .number("\(try d.deserialize_f64())")
        case .char: return .string(String(try d.deserialize_char()))
        case .str: return .string(try d.deserialize_str())
        case .bytes: return .array(try d.deserialize_bytes().map { .number(String($0)) })
        case .option(let inner):
            return try d.deserialize_option_tag() ? try read(inner, d) : .null
        case .seq(let inner):
            let count = try d.deserialize_len()
            return .array(try (0..<count).map { _ in try read(inner, d) })
        case .tuple(let formats):
            return .array(try formats.map { try read($0, d) })
        case .tupleArray(let inner, let size):
            return .array(try (0..<size).map { _ in try read(inner, d) })
        case .map(let keyFormat, let valueFormat):
            let count = try d.deserialize_len()
            return .object(
                try (0..<count).map { _ in
                    let key = try read(keyFormat, d)
                    let keyText: String
                    switch key {
                    case .string(let k): keyText = k
                    case .number(let k): keyText = k
                    default: keyText = key.text
                    }
                    return JSON.Member(keyText, try read(valueFormat, d))
                })
        case .typeName(let name):
            return try readContainer(name, d)
        }
    }

    private func readContainer(_ name: String, _ d: BincodeDeserializer) throws -> JSON {
        guard let container = schema.types[name] else { throw TranscodeError.unknownType(name) }
        switch container {
        case .unitStruct:
            return .null
        case .newTypeStruct(let inner):
            return try read(inner, d)
        case .tupleStruct(let formats):
            return try read(.tuple(formats), d)
        case .structure(let fields):
            return .object(try fields.map { JSON.Member($0.name, try read($0.format, d)) })
        case .enumeration(let variants):
            let index = try d.deserialize_variant_index()
            guard let variant = variants.first(where: { $0.index == index }) else {
                throw TranscodeError.unknownVariant(path: "$", type: name, variant: "#\(index)")
            }
            let key = variantName(variant.name)
            switch variant.payload {
            case .unit:
                return .string(key)
            case .newType(let inner):
                return .object([JSON.Member(key, try read(inner, d))])
            case .tuple(let formats):
                return .object([JSON.Member(key, try read(.tuple(formats), d))])
            case .fields(let fields):
                return .object([
                    JSON.Member(key, .object(try fields.map { JSON.Member($0.name, try read($0.format, d)) }))
                ])
            }
        }
    }
}
