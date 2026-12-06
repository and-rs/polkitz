{
  description = "An Iced-based polkit authentication agent.";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    dev-nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    flake-compat.url = "github:edolstra/flake-compat";
  };

  outputs = {
    self,
    nixpkgs,
    dev-nixpkgs,
    crane,
    ...
  }: let
    inherit (nixpkgs) lib;
    systems = ["x86_64-linux" "aarch64-linux"];
    forEachSystem = lib.genAttrs systems;
  in {
    packages = forEachSystem (system: let
      pkgs = nixpkgs.legacyPackages.${system};
      craneLib = crane.mkLib pkgs;
    in {
      polkitz = pkgs.callPackage ./package.nix {inherit craneLib;};
      default = self.packages.${system}.polkitz;
    });

    devShells = forEachSystem (system: let
      pkgs = nixpkgs.legacyPackages.${system};
      craneLib = crane.mkLib pkgs;
      polkitz = self.packages.${system}.default;
      devPkgs = dev-nixpkgs.legacyPackages.${system};
      buildDeps = polkitz.nativeBuildInputs ++ polkitz.buildInputs;
    in {
      default = craneLib.devShell {
        packages = with pkgs; [
          cargo
          cargo-edit
          clippy
          rustc
          rustfmt
          rust-analyzer
          just
          libxkbcommon
          wayland
        ] ++ [ devPkgs.prek ] ++ buildDeps;
        shellHook = ''
          export PREK_COLOR=never
          export PREK_QUIET=1
          export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath [pkgs.libxkbcommon pkgs.wayland pkgs.vulkan-loader]}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
        '';
      };
    });
  };
}
