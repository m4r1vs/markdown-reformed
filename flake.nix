{
  description = "Editorial Markdown parser, syntax highlighter, color table, math layout, GTK4 widget, and build-time CLI";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
  };

  outputs = {
    self,
    nixpkgs,
  }: let
    supportedSystems = [
      "x86_64-linux"
      "i686-linux"
      "aarch64-linux"
      "riscv64-linux"
      "aarch64-darwin"
    ];
    forAllSystems = f:
      nixpkgs.lib.genAttrs supportedSystems (system: f nixpkgs.legacyPackages.${system});

    mkCli = pkgs:
      pkgs.rustPlatform.buildRustPackage {
        pname = "markdown-reformed";
        version = "0.1.0";
        src = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./src
            ./assets
            ./tests
            ./crates/markdown-reformed-cli
            ./crates/markdown-reformed-gtk4
          ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        cargoBuildFlags = ["--package" "markdown-reformed-cli"];
        cargoTestFlags = ["--package" "markdown-reformed-cli"];
        meta = {
          description = "Build-time editorial Markdown CLI with Flexoki highlighting, MathML, and Typst SVG math";
          homepage = "https://github.com/m4r1vs/markdown-reformed";
          license = pkgs.lib.licenses.mit;
          mainProgram = "markdown-reformed";
        };
      };
  in {
    packages = forAllSystems (pkgs: let
      markdown-reformed = mkCli pkgs;
    in {
      inherit markdown-reformed;
      default = markdown-reformed;
    });

    overlays.default = final: _prev: {
      markdown-reformed = self.packages.${final.stdenv.hostPlatform.system}.default;
    };

    checks = forAllSystems (pkgs: {
      package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
    });

    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [
          pkg-config
        ];
        buildInputs = with pkgs;
          lib.optionals stdenv.hostPlatform.isLinux [
            gtk4
            glib
            pango
            cairo
            graphene
            gdk-pixbuf
          ];
        packages = with pkgs; [
          cargo
          clippy
          rustc
          rustfmt
          alejandra
        ];
      };
    });

    formatter = forAllSystems (pkgs: pkgs.alejandra);
  };
}
