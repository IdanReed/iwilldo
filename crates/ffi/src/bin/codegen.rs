//! Generates the shell-visible foreign types (Event, ViewModel, Effect,
//! Request(s)) with Crux's facet typegen.
//!
//!   cargo run -p iwilldo-ffi --features codegen --bin codegen -- kotlin <out-dir>
//!   cargo run -p iwilldo-ffi --features codegen --bin codegen -- swift  <out-dir>
//!   cargo run -p iwilldo-ffi --features codegen --bin codegen -- schema <out.json>
//!
//! `schema` writes the facet registry behind those types as JSON,
//! `[{"name": "<type>", "format": <facet_generate ContainerFormat>}, …]` sorted
//! by name: the generated Swift types only speak bincode, so fixture tests
//! read field and variant names from it (Idid docs/ios.md, "Codegen").
//!
//! It registers `iwilldo_ffi::Effect` (what crosses the FFI), not
//! `iwilldo_core::Effect`, so the Rust-handled `Store` gets no foreign type.
//!
//! facet_generate doesn't escape Swift keywords, so `swift` refuses to write
//! types whose case or field names would be one (`Event::Import` would become
//! `case import(…)`, which doesn't compile).

use std::{env, error::Error, path::PathBuf, process::ExitCode};

use crux_core::type_generation::facet::{CodeGenerator, Config, Export as _, TypeRegistry};
use facet_generate::reflection::format::{ContainerFormat, VariantFormat};

/// Kotlin package / Swift module of the generated types.
const KOTLIN_PACKAGE: &str = "com.idanreed.iwilldo.shared";
const SWIFT_MODULE: &str = "SharedTypes";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let [language, out_dir] = args.as_slice() else {
        eprintln!("usage: codegen <kotlin|swift> <out-dir> | codegen schema <out.json>");
        return ExitCode::from(2);
    };
    match generate(language, PathBuf::from(out_dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("codegen failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The shell-visible types.
fn types() -> Result<CodeGenerator, Box<dyn Error>> {
    let mut registry = TypeRegistry::new();
    iwilldo_ffi::Effect::register_types(&mut registry)?
        .register_type::<iwilldo_core::Event>()?
        .register_type::<iwilldo_core::ViewModel>()?;
    Ok(registry.build()?)
}

fn generate(language: &str, out_dir: PathBuf) -> Result<(), Box<dyn Error>> {
    match language {
        "kotlin" => types()?.kotlin(&Config::builder(KOTLIN_PACKAGE, out_dir).build())?,
        "swift" => {
            let clashes = swift_keyword_clashes(types()?.registry().iter());
            if !clashes.is_empty() {
                return Err(format!(
                    "these names are Swift keywords once generated; rename them in the core: {}",
                    clashes.join(", ")
                )
                .into());
            }
            types()?.swift(&Config::builder(SWIFT_MODULE, out_dir).build())?;
        }
        "schema" => schema(&out_dir)?,
        other => return Err(format!("unsupported language {other:?}").into()),
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct SchemaEntry<'a> {
    name: &'a str,
    format: &'a ContainerFormat,
}

/// The registry as JSON. Swift puts every type in one module, so type names
/// must be unique across namespaces.
fn schema(out: &std::path::Path) -> Result<(), Box<dyn Error>> {
    let registry = types()?.registry();
    let mut names = std::collections::BTreeSet::new();
    for qualified in registry.keys() {
        if !names.insert(qualified.name.as_str()) {
            return Err(format!("type name {} appears in two namespaces", qualified.name).into());
        }
    }
    let mut entries: Vec<SchemaEntry<'_>> = registry
        .iter()
        .map(|(qualified, format)| SchemaEntry {
            name: qualified.name.as_str(),
            format,
        })
        .collect();
    entries.sort_by_key(|e| e.name);
    let file = std::io::BufWriter::new(std::fs::File::create(out)?);
    serde_json::to_writer_pretty(file, &entries)?;
    eprintln!("wrote {} types to {}", entries.len(), out.display());
    Ok(())
}

/// Swift's reserved words (The Swift Programming Language, "Lexical
/// Structure": keywords used in declarations, statements, expressions and
/// types). `open` is left out: the book lists it with the declaration
/// keywords, but the compiler only reserves it as a modifier, so `case open`
/// and a field `open` compile (checked with Swift 6.4 on Linux;
/// `CommandId::Open` relies on it, and `swift-linux-test` compiles every
/// generated type).
const SWIFT_KEYWORDS: [&str; 45] = [
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "operator",
    "private",
    "precedencegroup",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "throw",
    "switch",
    "where",
    "while",
    "as",
    "is",
    "try",
];

/// More keywords that can't name a case or a stored property unescaped.
const SWIFT_KEYWORDS_EXPRESSIONS: [&str; 6] = ["false", "nil", "self", "super", "throws", "true"];

/// How facet_generate spells a Rust name in Swift: `ReplicaChanged` →
/// `replicaChanged`, `base_url` → `baseUrl`.
fn swift_name(rust: &str) -> String {
    let mut out = String::new();
    for (i, part) in rust.split('_').filter(|p| !p.is_empty()).enumerate() {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.extend(first.to_lowercase());
            } else {
                out.extend(first.to_uppercase());
            }
            out.push_str(chars.as_str());
        }
    }
    out
}

fn is_swift_keyword(name: &str) -> bool {
    SWIFT_KEYWORDS.contains(&name) || SWIFT_KEYWORDS_EXPRESSIONS.contains(&name)
}

/// `Type::Variant` / `Type.field` for every enum case and field whose Swift
/// name is a keyword.
fn swift_keyword_clashes<'a, K: std::fmt::Display + 'a>(
    registry: impl Iterator<Item = (&'a K, &'a ContainerFormat)>,
) -> Vec<String> {
    // (what to report, the Rust name)
    let mut names: Vec<(String, &str)> = Vec::new();
    for (qualified, format) in registry {
        match format {
            ContainerFormat::Struct(fields, _) => {
                for f in fields {
                    names.push((format!("{qualified}.{}", f.name), &f.name));
                }
            }
            ContainerFormat::Enum(variants, _, _) => {
                for variant in variants.values() {
                    let owner = format!("{qualified}::{}", variant.name);
                    if let VariantFormat::Struct(fields) = &variant.value {
                        for f in fields {
                            names.push((format!("{owner}.{}", f.name), &f.name));
                        }
                    }
                    names.push((owner, &variant.name));
                }
            }
            ContainerFormat::UnitStruct(_)
            | ContainerFormat::NewTypeStruct(..)
            | ContainerFormat::TupleStruct(..) => {}
        }
    }
    names
        .into_iter()
        .filter(|(_, name)| is_swift_keyword(&swift_name(name)))
        .map(|(what, _)| what)
        .collect()
}

// `cargo test -p iwilldo-ffi --features codegen --bin codegen`
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_names_follow_facet_generate() {
        assert_eq!(swift_name("ReplicaChanged"), "replicaChanged");
        assert_eq!(swift_name("base_url"), "baseUrl");
        assert_eq!(swift_name("from_index"), "fromIndex");
    }

    #[test]
    fn keywords_are_recognised() {
        assert!(is_swift_keyword(&swift_name("Import")));
        assert!(is_swift_keyword(&swift_name("Switch")));
        assert!(is_swift_keyword(&swift_name("default")));
        assert!(!is_swift_keyword(&swift_name("Toggle")));
        assert!(!is_swift_keyword(&swift_name("from")));
        // Contextual: `case open` compiles.
        assert!(!is_swift_keyword(&swift_name("Open")));
    }

    #[test]
    fn the_shell_types_have_no_swift_keywords() {
        let registry = types().expect("types register").registry();
        assert_eq!(swift_keyword_clashes(registry.iter()), Vec::<String>::new());
    }
}
