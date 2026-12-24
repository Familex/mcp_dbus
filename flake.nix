{
  description = "A MCP server enabling the use of D-Bus methods";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/a349d4b3ce421fa2a68b233bf13609665ebf0884";

  outputs = {
    self,
    nixpkgs,
  }: let
    systems = [
      "x86_64-linux"
      "aarch64-linux"
    ];

    forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system nixpkgs.legacyPackages.${system});
  in {
    packages = forAllSystems (
      _: pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "mcp_dbus";
          version = "0.1.0";
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;

          meta = {
            description = "A MCP server enabling the use of D-Bus methods";
            license = pkgs.lib.licenses.mit;
            mainProgram = "mcp_dbus";
            platforms = pkgs.lib.platforms.linux;
          };
        };
      }
    );

    devShells = forAllSystems (
      _: pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            clippy
            dbus
            d-spy
            pkg-config
            rustc
            rustfmt
          ];
        };
      }
    );

    checks = forAllSystems (
      system: _: {
        default = self.packages.${system}.default;
      }
    );
  };
}
