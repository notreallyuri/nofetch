{
  description = "nofetch — custom fastfetch wrapper with Lua art and layouts";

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
            version = "0.1.0";

            src = lib.cleanSourceWith {
              src = self;
              filter = path: type: (baseNameOf path != "target") && (lib.cleanSourceFilter path type);
            };

            cargoLock = {
              lockFile = ./Cargo.lock;
            };

            nativeBuildInputs = [
              pkgs.makeWrapper
            ];

            postInstall = ''
              wrapProgram $out/bin/nofetch \
                --suffix PATH : ${lib.makeBinPath [ pkgs.fastfetch ]}
            '';

            meta = {
              description = "Custom fastfetch wrapper with dynamic ASCII art and Lua logic";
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
              fastfetch
            ];
          };
        }
      );
    };
}
