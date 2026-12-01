{
  description = "Miners multiplayer Minesweeper development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f {
        pkgs = import nixpkgs { inherit system; };
      });
    in {
      devShells = forAllSystems ({ pkgs }: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo clippy rustc rustfmt pkg-config
          ];
          buildInputs = with pkgs; [
            libGL libxkbcommon wayland
            xorg.libX11 xorg.libXcursor xorg.libXi xorg.libXrandr xorg.libxcb
          ];
          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath (with pkgs; [
            libGL libxkbcommon wayland
            xorg.libX11 xorg.libXcursor xorg.libXi xorg.libXrandr xorg.libxcb
          ]);
          CARGO_HOME = ".cache/cargo";
        };
      });
    };
}
