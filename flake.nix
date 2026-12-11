{
  description = "Miners multiplayer Minesweeper development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f {
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
      });
    in {
      devShells = forAllSystems ({ pkgs }: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            (rust-bin.stable."1.100.0".default.override {
              extensions = [ "clippy" "rustfmt" ];
            })
            pkg-config
          ];
          buildInputs = with pkgs; [
            fontconfig libGL libxkbcommon vulkan-loader wayland
            libx11 libxcursor libxi libxrandr libxcb
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            fontconfig libGL libxkbcommon vulkan-loader wayland
            libx11 libxcursor libxi libxrandr libxcb
          ]);
          CARGO_HOME = ".cache/cargo";
        };
      });
    };
}
