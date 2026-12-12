{
  description = "nix-settings-gui checks CI target";

  inputs.target.url = "path:../..";
  inputs.nixpkgs.follows = "target/nixpkgs";

  outputs =
    { self, target, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];

      mkFull =
        system:
        let
          pkgs = import nixpkgs { inherit system; };
          lib = pkgs.lib;
          checks =
            target.checks.${system}
            // import ../../tests/light-nix {
              self = target;
              inherit nixpkgs system;
              flake-utils = target.inputs.flake-utils;
              tinted-theming = target.inputs.tinted-theming;
              inherit pkgs lib;
            };
        in
        pkgs.linkFarm "nix-settings-gui-checks-full-${system}" (
          lib.mapAttrsToList (name: check: { inherit name; path = check; }) checks
        );
    in
    {
      hydraJobs = builtins.listToAttrs (
        map (system: {
          name = system;
          value = { full = mkFull system; };
        }) systems
      );
    };
}
