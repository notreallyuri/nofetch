{
  description = "nofetch — a system fetch with Lua-configured modules";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          inherit (pkgs) lib;
        in
        {
          nofetch = pkgs.rustPlatform.buildRustPackage {
            pname = "nofetch";
            version = (lib.importTOML ./Cargo.toml).package.version;

            src = lib.cleanSourceWith {
              src = self;
              filter = path: type: (baseNameOf path != "target") && (lib.cleanSourceFilter path type);
            };

            cargoLock = {
              lockFile = ./Cargo.lock;
            };

            # Compiled in, to turn PCI ids into GPU names.
            env.NOFETCH_PCI_IDS = "${pkgs.hwdata}/share/hwdata/pci.ids";

            meta = {
              description = "System fetch: Lua-configured modules drawn beside a terminal logo";
              mainProgram = "nofetch";
              platforms = lib.platforms.linux;
            };
          };

          default = self.packages.${system}.nofetch;
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              rustc
              cargo
              clippy
              rustfmt
              rust-analyzer
            ];
            env.NOFETCH_PCI_IDS = "${pkgs.hwdata}/share/hwdata/pci.ids";
          };
        }
      );
    };
}
