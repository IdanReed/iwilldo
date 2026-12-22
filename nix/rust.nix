# Rust workspace: hermetic build + tests (tier T1). Owned by the orchestrator;
# tracks add crate-specific needs (fixtures, templates) via the fileset below.
{
  pkgs,
  lib,
  toolchain,
  craneLib,
  root,
  ...
}:
let
  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (craneLib.fileset.commonCargoSources root)
      (lib.fileset.maybeMissing (root + "/fixtures"))
      (lib.fileset.fileFilter (f: f.hasExt "sql") (root + "/crates"))
      (lib.fileset.fileFilter (f: f.hasExt "snap") (root + "/crates"))
      (lib.fileset.fileFilter (f: f.hasExt "json") (root + "/crates"))
      (lib.fileset.fileFilter (f: f.hasExt "toml") (root + "/crates"))
      (lib.fileset.fileFilter (f: f.hasExt "md") (root + "/crates"))
      (lib.fileset.fileFilter (f: f.hasExt "ttf") (root + "/crates"))
    ];
  };
  # Native deps of the desktop shells (gpui: wayland/xkb/vulkan/fontconfig).
  # Every crate builds in one workspace derivation, so they are listed here.
  desktopLibs = with pkgs; [
    wayland
    libxkbcommon
    vulkan-loader
    fontconfig
    freetype
    libx11
    libxcb
    openssl
    alsa-lib
    libgbm
    libdrm
    zstd
  ];
  commonArgs = {
    inherit src;
    strictDeps = true;
    pname = "iwilldo-workspace";
    version = "0.1.0";
    nativeBuildInputs = [
      pkgs.pkg-config
      pkgs.perl
      pkgs.cmake
      pkgs.protobuf
    ];
    buildInputs = desktopLibs;
    LD_LIBRARY_PATH = lib.makeLibraryPath desktopLibs;
  };
  cargoArtifacts = craneLib.buildDepsOnly commonArgs;
in
{
  inherit commonArgs cargoArtifacts;

  checks = {
    rust-clippy = craneLib.cargoClippy (
      commonArgs
      // {
        inherit cargoArtifacts;
        cargoClippyExtraArgs = "--workspace --all-targets -- -D warnings";
      }
    );
    rust-fmt = craneLib.cargoFmt { inherit src; };
    rust-tests = craneLib.cargoNextest (
      commonArgs
      // {
        inherit cargoArtifacts;
        cargoNextestExtraArgs = "--workspace --no-tests=pass";
        INSTA_UPDATE = "no";
      }
    );
  };

  shellPackages = [
    toolchain
    pkgs.cargo-nextest
    pkgs.cargo-insta
    pkgs.cargo-edit
    pkgs.pkg-config
    pkgs.sqlite
    pkgs.just
  ]
  ++ desktopLibs;
}
