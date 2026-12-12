{
  description = "nix-settings-gui build CI target";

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
          packages = lib.filterAttrs (_: lib.isDerivation) target.packages.${system};
          systemToplevels = lib.mapAttrs (
            _: config: config.config.system.build.toplevel
          ) (
            lib.filterAttrs (
              _: config:
              let
                toplevel = config.config.system.build.toplevel or null;
              in
              toplevel != null && toplevel.system == system
            ) (target.nixosConfigurations or { })
          );
          outputs = lib.mapAttrsToList (name: path: { inherit name path; }) (
            packages // systemToplevels
          );
        in
        pkgs.linkFarm "nix-settings-gui-build-full-${system}" outputs;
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
