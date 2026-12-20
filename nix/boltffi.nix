# BoltFFI CLI (`boltffi pack android`, `boltffi generate swift`), not in
# nixpkgs. Copied from Idid with the same hashes.
# The version MUST equal the `boltffi` runtime crate pinned in
# crates/ffi/Cargo.toml (docs/adr/0001-toolchain-and-pins.md); the generated JNI
# glue and the macros' binding metadata are only compatible within one release.
# Shared by the android and ios tracks: `import ./boltffi.nix ctx`.
{ pkgs, ... }:
pkgs.rustPlatform.buildRustPackage rec {
  pname = "boltffi_cli";
  version = "0.29.3";

  src = pkgs.fetchCrate {
    inherit pname version;
    hash = "sha256-vNY/NFcFwfvPYmEPzOjveFWXgja9cGEDSWWW3CKm69k=";
  };

  # The published crate ships its own Cargo.lock.
  cargoHash = "sha256-wgHvZfAZIa/cu7LejQfZgE+KCM26ouNr5EY3kJNrmlg=";

  # `zip` pulls zstd-sys, which probes pkg-config for a system libzstd.
  nativeBuildInputs = [ pkgs.pkg-config ];
  buildInputs = [ pkgs.zstd ];

  # Upstream's test-suite drives cargo/rustup/NDK/Xcode on fixture crates;
  # it is not runnable in the sandbox. Our coverage is the S2 pipeline itself.
  doCheck = false;

  meta = {
    description = "BoltFFI CLI: generate Swift/Kotlin/WASM bindings and pack native libraries";
    homepage = "https://boltffi.dev";
    license = pkgs.lib.licenses.mit;
    mainProgram = "boltffi";
  };
}
