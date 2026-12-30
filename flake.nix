{
  description = "Editorial Markdown parser, syntax highlighter, color table, and math layout";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
  };

  outputs = {
    self,
    nixpkgs,
  }: let
    forAllSystems = f: nixpkgs.lib.genAttrs ["x86_64-linux" "aarch64-linux" "aarch64-darwin"] (system: f nixpkgs.legacyPackages.${system});
  in {
    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        nativeBuildInputs = with pkgs; [
          pkg-config
        ];
        buildInputs =
          with pkgs;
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
