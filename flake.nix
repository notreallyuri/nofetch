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

      # Compiled in, to turn PCI ids into GPU names. amdgpu.ids is copied out
      # so that one small file doesn't keep all of libdrm in the closure.
      gpuNames = pkgs: {
        NOFETCH_PCI_IDS = "${pkgs.hwdata}/share/hwdata/pci.ids";
        NOFETCH_AMDGPU_IDS = "${pkgs.runCommand "amdgpu.ids" { } ''
          cp ${pkgs.libdrm.out}/share/libdrm/amdgpu.ids $out
        ''}";
      };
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

            env = gpuNames pkgs;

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
            env = gpuNames pkgs;
          };
        }
      );
    };
}
