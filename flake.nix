{
  description = "IWillDo: Ido rewrite (Rust/Crux core; ratatui, gpui, Compose and SwiftUI shells; axum sync + MCP server)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Each track owns one file under nix/ and returns
  #   { packages, checks, apps, devShells, shellPackages, verify }
  # (all optional). flake.nix and nix/verify.nix are orchestrator-owned:
  # a track adds its module to `trackModules` below in its own commit.
  outputs =
    inputs@{
      self,
      nixpkgs,
      crane,
      rust-overlay,
      ...
    }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
        config = {
          allowUnfree = true;
          android_sdk.accept_license = true;
        };
      };
      inherit (pkgs) lib;
      toolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
      craneLib = (crane.mkLib pkgs).overrideToolchain (_: toolchain);
      ctx = {
        inherit
          pkgs
          lib
          toolchain
          craneLib
          inputs
          ;
        root = ./.;
      };

      # Optional track modules: listed here, imported only once the file exists,
      # so parallel tracks can each add theirs without touching this file again.
      trackModules = [
        ./nix/android.nix
        ./nix/ios.nix
        ./nix/desktop.nix
        ./nix/tui.nix
        ./nix/server.nix
        ./nix/wbd.nix
        ./nix/e2e.nix
        ./nix/bench.nix
      ];
      modules = map (f: import f ctx) (
        [
          ./nix/rust.nix
          ./nix/lint.nix
        ]
        ++ builtins.filter builtins.pathExists trackModules
      );
      merge = attr: lib.foldl' (acc: m: acc // (m.${attr} or { })) { } modules;
      verify = import ./nix/verify.nix (ctx // { inherit modules; });
    in
    {
      packages.${system} = merge "packages";
      checks.${system} = merge "checks";
      apps.${system} = merge "apps" // verify.apps;
      devShells.${system} = {
        default = pkgs.mkShell {
          packages = lib.concatMap (m: m.shellPackages or [ ]) modules;
        };
      }
      // merge "devShells";
      formatter.${system} = pkgs.nixfmt;

      # programs.iwilldo (hm-module.nix), with the TUI from this flake as the
      # default package; set desktopPackage to use the GUI's quick-add popup.
      homeManagerModules.default =
        { lib, ... }:
        {
          imports = [ ./hm-module.nix ];
          programs.iwilldo.package = lib.mkDefault self.packages.${system}.iwilldo;
        };
    };
}
