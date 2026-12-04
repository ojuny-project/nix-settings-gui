{
  self,
  pkgs,
  lib,
  nixpkgs,
  flake-utils,
  tinted-theming,
  system,
}:
let
  hostSystem = system;

  repo = self.outPath;
  flakeText = builtins.readFile (repo + "/flake.nix");
  binaryInfo = builtins.fromJSON (builtins.readFile (repo + "/binary-url.json"));

  defaultPackage = self.packages.${hostSystem}.default;
  minimalPackage = self.packages.${hostSystem}.nix-settings-gui-minimal;

  mkCheckWith =
    id: actual: expected: extra:
    pkgs.runCommand "light-nix-${id}" { nativeBuildInputs = [ pkgs.diffutils ]; } ''
      printf '%s' ${lib.escapeShellArg (builtins.toJSON actual)} > actual.json
      printf '%s' ${lib.escapeShellArg (builtins.toJSON expected)} > expected.json
      if ! cmp -s expected.json actual.json; then
        echo "INVENTORY ${id} failed" >&2
        diff -u expected.json actual.json >&2 || true
        exit 1
      fi
      ${extra}
      touch $out
    '';
  mkCheck =
    id: actual: expected:
    mkCheckWith id actual expected "";

  tryDeep = value: (builtins.tryEval (builtins.deepSeq value value)).success;

  nixos =
    extra:
    nixpkgs.lib.nixosSystem {
      system = hostSystem;
      modules = [ self.nixosModules.default ] ++ extra;
    };
  home =
    extra:
    nixpkgs.lib.evalModules {
      modules = [ self.homeManagerModules.default ] ++ extra;
    };
  serviceConfig = evaluated: evaluated.config.services."nix-settings-gui";
  serviceOptions = evaluated: evaluated.options.services."nix-settings-gui";
  monitorOptions =
    evaluated: (serviceOptions evaluated).monitors.type.nestedTypes.elemType.getSubOptions [ ];
  guiPnames =
    evaluated:
    map (p: p.pname) (
      builtins.filter (
        p: p ? pname && (p.pname == "nix-settings-gui" || p.pname == "nix-settings-gui-minimal")
      ) evaluated.config.environment.systemPackages
    );

  evaluateFlake =
    source:
    let
      variant = (import "${source}/flake.nix").outputs {
        self = variant;
        inherit nixpkgs flake-utils tinted-theming;
      };
    in
    variant;

  sourceWithoutBinary = builtins.path {
    path = repo;
    name = "nsg-source-without-binary-url";
    filter =
      path: type:
      !(builtins.elem (baseNameOf path) [
        ".git"
        "target"
        "result"
        "result-1"
        "binary-url.json"
      ]);
  };

  sourceWithBinary =
    name: info:
    pkgs.runCommandLocal name { } ''
      cp -a ${repo}/. $out
      chmod -R u+w $out
      printf '%s' ${lib.escapeShellArg (builtins.toJSON info)} > $out/binary-url.json
    '';

  variantWithoutBinary = evaluateFlake sourceWithoutBinary;
  variantWithBinary = name: info: evaluateFlake (sourceWithBinary name info);

  sysPlain = nixos [ ];
  sysEnabled = nixos [ { services."nix-settings-gui".enable = true; } ];
  sysMinimalWidgets = nixos [
    {
      services."nix-settings-gui".enable = true;
      services."nix-settings-gui".withOjunyWidgets = false;
    }
  ];

  monitorNames = [
    "width"
    "height"
    "refresh"
    "xPos"
    "yPos"
    "scale"
    "transform"
    "enabled"
    "primary"
    "mirror"
    "priority"
    "customMode"
    "modeline"
    "power"
    "reflection"
    "focusAtStartup"
    "brightness"
    "autoRotation"
    "autoHdr"
    "match"
    "color"
    "hdr"
    "sync"
    "render"
    "signal"
    "reserved"
    "hotCorners"
    "background"
  ];

  monitorDefaults = {
    width = 0;
    height = 0;
    refresh = 60.0;
    xPos = 0;
    yPos = 0;
    scale = 1.0;
    transform = "normal";
    enabled = true;
    primary = false;
    mirror = "";
    priority = 0;
    customMode = false;
    modeline = "";
    power = true;
    reflection = "none";
    focusAtStartup = false;
    brightness = 1.0;
    autoRotation = false;
    autoHdr = false;
    match = { };
    color = { };
    hdr = { };
    sync = { };
    render = { };
    signal = { };
    reserved = { };
    hotCorners = { };
    background = { };
  };

  monitorTypes = {
    width = "int";
    height = "int";
    refresh = "numberNonnegative";
    xPos = "int";
    yPos = "int";
    scale = "numberPositive";
    transform = "enum";
    enabled = "bool";
    primary = "bool";
    mirror = "str";
    priority = "unsignedInt";
    customMode = "bool";
    modeline = "str";
    power = "bool";
    reflection = "enum";
    focusAtStartup = "bool";
    brightness = "numberNonnegative";
    autoRotation = "bool";
    autoHdr = "bool";
    match = "submodule";
    color = "submodule";
    hdr = "submodule";
    sync = "submodule";
    render = "submodule";
    signal = "submodule";
    reserved = "submodule";
    hotCorners = "submodule";
    background = "submodule";
  };

  monitorGroupOptions = group: ((monitorOptions sysPlain).${group}.type.getSubOptions [ ]);

  emptyMonitorConfig = serviceConfig (nixos [
    { services."nix-settings-gui".monitors."eDP-1" = { }; }
  ]);

  flake6Home = home [ ];
  flake6HomeOptions = serviceOptions flake6Home;
in
{
  # INVENTORY: flake.1.1
  "flake-1-1" =
    mkCheckWith "flake.1.1"
      {
        pname = defaultPackage.pname;
        cargoBuildFlags = defaultPackage.cargoBuildFlags;
      }
      {
        pname = "nix-settings-gui";
        cargoBuildFlags = [ ];
      }
      ''
        test -x ${defaultPackage}/bin/nix-settings-gui
      '';

  # INVENTORY: flake.1.2
  "flake-1-2" =
    mkCheckWith "flake.1.2"
      {
        pname = minimalPackage.pname;
        cargoBuildFlags = minimalPackage.cargoBuildFlags;
        distinct = "${minimalPackage}" != "${defaultPackage}";
      }
      {
        pname = "nix-settings-gui-minimal";
        cargoBuildFlags = [ "--no-default-features" ];
        distinct = true;
      }
      ''
        test -x ${minimalPackage}/bin/nix-settings-gui
      '';

  # INVENTORY: flake.1.3
  "flake-1-3" =
    mkCheck "flake.1.3"
      {
        version = defaultPackage.version;
      }
      {
        version = "0.1.0";
      };

  # INVENTORY: flake.1.4
  "flake-1-4" =
    let
      src = defaultPackage.src;
    in
    mkCheck "flake.1.4"
      {
        entries = map (name: builtins.pathExists (src + "/${name}")) [
          "src"
          "tests"
          "modules"
          "assets"
          "Cargo.toml"
          "Cargo.lock"
          "org.nix_settings_gui.NixSettingsGui.desktop"
        ];
        rustFiles = map (name: builtins.pathExists (src + "/${name}")) [
          "build.rs"
          "build_support.rs"
          "src/main.rs"
          "tests/module-tree.rs"
        ];
      }
      {
        entries = [
          true
          true
          true
          true
          true
          true
          true
        ];
        rustFiles = [
          true
          true
          true
          true
        ];
      };

  # INVENTORY: flake.1.5
  "flake-1-5" =
    mkCheck "flake.1.5"
      {
        doCheck = defaultPackage.doCheck;
      }
      {
        doCheck = true;
      };

  # INVENTORY: flake.1.6
  "flake-1-6" =
    let
      names = map (p: p.name or "") defaultPackage.buildInputs;
    in
    mkCheck "flake.1.6"
      {
        RUSTFLAGS = defaultPackage.RUSTFLAGS;
        gtk4 = lib.any (name: lib.hasPrefix "gtk4" name) names;
        libadwaita = lib.any (name: lib.hasPrefix "libadwaita" name) names;
        glib = lib.any (name: lib.hasPrefix "glib" name) names;
      }
      {
        RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
        gtk4 = true;
        libadwaita = true;
        glib = true;
      };

  # INVENTORY: flake.1.7
  "flake-1-7" =
    mkCheck "flake.1.7"
      {
        mainProgram = defaultPackage.meta.mainProgram;
        license = defaultPackage.meta.license.spdxId;
        hasX86 = builtins.elem "x86_64-linux" defaultPackage.meta.platforms;
        hasAarch64 = builtins.elem "aarch64-linux" defaultPackage.meta.platforms;
      }
      {
        mainProgram = "nix-settings-gui";
        license = "GPL-3.0-or-later";
        hasX86 = true;
        hasAarch64 = true;
      };

  # INVENTORY: flake.1.8
  "flake-1-8" = mkCheckWith "flake.1.8" { } { } ''
    test -x ${defaultPackage}/bin/nix-settings-gui
  '';

  # INVENTORY: flake.1.9
  "flake-1-9" =
    let
      modLines = lib.splitString "\n" (builtins.readFile (minimalPackage.src + "/src/widgets/mod.rs"));
      widgetNames = [
        "keybinds"
        "wallpaper"
        "facter"
        "docker"
        "grid"
      ];
    in
    mkCheckWith "flake.1.9"
      {
        cargoBuildFlags = minimalPackage.cargoBuildFlags;
        ungatedModules = map (name: builtins.elem "mod ${name};" modLines) widgetNames;
        sources = map (
          name: builtins.pathExists (minimalPackage.src + "/src/widgets/${name}.rs")
        ) widgetNames;
      }
      {
        cargoBuildFlags = [ "--no-default-features" ];
        ungatedModules = [
          true
          true
          true
          true
          true
        ];
        sources = [
          true
          true
          true
          true
          true
        ];
      }
      ''
        test -x ${minimalPackage}/bin/nix-settings-gui
      '';

  # INVENTORY: flake.2.1
  "flake-2-1" =
    mkCheck "flake.2.1"
      {
        binaryOmitted = !(variantWithoutBinary.packages.${hostSystem} ? nix-settings-gui-binary);
        fileAbsent = !(builtins.pathExists (sourceWithoutBinary + "/binary-url.json"));
        messageDefined = lib.hasInfix "nix-settings-gui: binary-url.json is missing" flakeText;
        nullDereference =
          lib.hasInfix "if binaryInfo == null then" flakeText
          && lib.hasInfix "inherit (binaryInfo) repo system" flakeText;
      }
      {
        binaryOmitted = true;
        fileAbsent = true;
        messageDefined = true;
        nullDereference = true;
      };

  # INVENTORY: flake.2.2
  "flake-2-2" =
    mkCheck "flake.2.2"
      {
        failed =
          !(tryDeep (
            self.lib.mkBinary {
              system = hostSystem;
              tag = "v9.9.9";
            }
          ));
        namesFile = lib.hasInfix "is not recorded in binary-url.json" flakeText;
      }
      {
        failed = true;
        namesFile = true;
      };

  # INVENTORY: flake.2.3
  "flake-2-3" =
    mkCheck "flake.2.3"
      {
        failed =
          !(tryDeep (
            self.lib.mkBinary {
              system = hostSystem;
              package = "nope";
            }
          ));
        namesRelease = lib.hasInfix "is not recorded in release" flakeText;
      }
      {
        failed = true;
        namesRelease = true;
      };

  # INVENTORY: flake.2.4
  "flake-2-4" =
    let
      variant = variantWithBinary "nsg-binary-foreign-system" (
        binaryInfo // { system = "aarch64-linux"; }
      );
    in
    mkCheck "flake.2.4" (builtins.attrNames variant.packages.${hostSystem}) [
      "default"
      "nix-settings-gui"
      "nix-settings-gui-minimal"
    ];

  # INVENTORY: flake.2.5
  "flake-2-5" =
    let
      variant = variantWithBinary "nsg-binary-empty-latest" (binaryInfo // { latest = ""; });
    in
    mkCheck "flake.2.5" (builtins.attrNames variant.packages.${hostSystem}) [
      "default"
      "nix-settings-gui"
      "nix-settings-gui-minimal"
    ];

  # INVENTORY: flake.2.6
  "flake-2-6" =
    let
      variant = variantWithBinary "nsg-binary-gui-only-release" (
        binaryInfo // { latest = "v0.1.0-hotfix-1"; }
      );
    in
    mkCheck "flake.2.6" (builtins.attrNames variant.packages.${hostSystem}) [
      "default"
      "nix-settings-gui"
      "nix-settings-gui-binary"
      "nix-settings-gui-minimal"
    ];

  # INVENTORY: flake.2.7
  "flake-2-7" = mkCheck "flake.2.7" (builtins.attrNames self.packages.${hostSystem}) [
    "default"
    "nix-settings-gui"
    "nix-settings-gui-binary"
    "nix-settings-gui-minimal"
    "nix-settings-gui-minimal-binary"
  ];

  # INVENTORY: flake.2.8
  "flake-2-8" =
    let
      binaryPackage = self.packages.${hostSystem}.nix-settings-gui-binary;
      record = binaryInfo.releases.${binaryInfo.latest}.packages."nix-settings-gui";
    in
    mkCheck "flake.2.8"
      {
        mainProgram = binaryPackage.meta.mainProgram;
        recordOmitsProgram = !(record ? program);
      }
      {
        mainProgram = "nix-settings-gui";
        recordOmitsProgram = true;
      };

  # INVENTORY: flake.2.9
  "flake-2-9" =
    mkCheck "flake.2.9"
      {
        hasMkBinary = builtins.elem "mkBinary" (builtins.attrNames self.lib);
      }
      {
        hasMkBinary = true;
      };

  # INVENTORY: flake.3.1
  "flake-3-1" =
    mkCheck "flake.3.1"
      {
        program = builtins.unsafeDiscardStringContext self.apps.${hostSystem}.default.program;
      }
      {
        program = builtins.unsafeDiscardStringContext "${defaultPackage}/bin/nix-settings-gui";
      };

  # INVENTORY: flake.3.2
  "flake-3-2" =
    mkCheck "flake.3.2"
      {
        program = builtins.unsafeDiscardStringContext self.apps.${hostSystem}.backend.program;
      }
      {
        program = builtins.unsafeDiscardStringContext "${defaultPackage}/bin/nix-settings-backend";
      };

  # INVENTORY: flake.3.3
  "flake-3-3" =
    let
      app = self.apps.${hostSystem}.ci;
      text = builtins.readFile app.program;
    in
    mkCheckWith "flake.3.3"
      {
        storePath = lib.hasPrefix "/nix/store/" app.program;
        ciBinary = lib.hasSuffix "/bin/ci" app.program;
        forwardsArguments = lib.hasInfix "exec nix flake check" text && lib.hasInfix "\"$@\"" text;
      }
      {
        storePath = true;
        ciBinary = true;
        forwardsArguments = true;
      }
      ''
        ${app.program} --help > ci-help.txt
        grep -q "flake check" ci-help.txt
      '';

  # INVENTORY: flake.4.3
  "flake-4-3" =
    mkCheck "flake.4.3"
      {
        hydraNames = builtins.attrNames self.hydraJobs.${hostSystem};
        sameNames =
          builtins.attrNames self.hydraJobs.${hostSystem} == builtins.attrNames self.checks.${hostSystem};
        nestedMatches =
          builtins.attrNames self.hydraJobs.${hostSystem}.checks
          == builtins.attrNames self.checks.${hostSystem};
      }
      {
        hydraNames = [
          "checks"
          "full"
        ];
        sameNames = false;
        nestedMatches = true;
      };

  # INVENTORY: flake.5.1
  "flake-5-1" =
    let
      names = map (p: p.name or "") (self.devShells.${hostSystem}.default.nativeBuildInputs or [ ]);
    in
    mkCheck "flake.5.1"
      {
        cargo = lib.any (name: lib.hasPrefix "cargo" name) names;
        rustc = lib.any (name: lib.hasPrefix "rustc" name) names;
        rustfmt = lib.any (name: lib.hasPrefix "rustfmt" name) names;
        clippy = lib.any (name: lib.hasPrefix "clippy" name) names;
        rustAnalyzer = lib.any (name: lib.hasPrefix "rust-analyzer" name) names;
      }
      {
        cargo = true;
        rustc = true;
        rustfmt = true;
        clippy = true;
        rustAnalyzer = true;
      };

  # INVENTORY: flake.5.2
  "flake-5-2" =
    let
      names = map (p: p.name or "") (self.devShells.${hostSystem}.default.buildInputs or [ ]);
    in
    mkCheck "flake.5.2"
      {
        nix = lib.any (name: lib.hasPrefix "nix-" name) names;
        nixd = lib.any (name: lib.hasPrefix "nixd" name) names;
        nixfmt = lib.any (name: lib.hasPrefix "nixfmt" name) names;
        sbctl = lib.any (name: lib.hasPrefix "sbctl" name) names;
        systemd = lib.any (name: lib.hasPrefix "systemd" name) names;
        polkit = lib.any (name: lib.hasPrefix "polkit" name) names;
      }
      {
        nix = true;
        nixd = true;
        nixfmt = true;
        sbctl = true;
        systemd = true;
        polkit = true;
      };

  # INVENTORY: flake.5.3
  "flake-5-3" =
    mkCheck "flake.5.3"
      {
        tintedSchemesDir = self.devShells.${hostSystem}.default.TINTED_SCHEMES_DIR or "";
      }
      {
        tintedSchemesDir = "${tinted-theming}";
      };

  # INVENTORY: flake.5.4
  "flake-5-4" =
    mkCheck "flake.5.4"
      {
        rustSrcPath = "${self.devShells.${hostSystem}.default.RUST_SRC_PATH or ""}";
        expectedPath = "${pkgs.rustPlatform.rustLibSrc}";
      }
      {
        rustSrcPath = "${pkgs.rustPlatform.rustLibSrc}";
        expectedPath = "${pkgs.rustPlatform.rustLibSrc}";
      };

  # INVENTORY: flake.5.5
  "flake-5-5" =
    let
      names = map (p: p.name or "") (self.devShells.${hostSystem}.default.nativeBuildInputs or [ ]);
    in
    mkCheck "flake.5.5"
      {
        pkgConfig = lib.any (name: lib.hasPrefix "pkg-config" name) names;
        mold = lib.any (name: lib.hasPrefix "mold" name) names;
        wrapGAppsHook = lib.any (name: lib.hasInfix "gapps" (lib.toLower name)) names;
      }
      {
        pkgConfig = true;
        mold = true;
        wrapGAppsHook = true;
      };

  # INVENTORY: flake.6.3
  "flake-6-3" =
    mkCheck "flake.6.3"
      {
        hasMonitors = flake6HomeOptions ? monitors;
        hasDescription = lib.hasPrefix "Generic monitor outputs keyed by connector name." flake6HomeOptions.monitors.description;
      }
      {
        hasMonitors = true;
        hasDescription = true;
      };

  # INVENTORY: flake.6.4
  "flake-6-4" =
    let
      names = builtins.attrNames (serviceOptions (nixos [ ]));
    in
    mkCheck "flake.6.4"
      (map (name: builtins.elem name names) [
        "enable"
        "withOjunyWidgets"
        "package"
      ])
      [
        true
        true
        true
      ];

  # INVENTORY: flake.7.6
  "flake-7-6" =
    mkCheck "flake.7.6"
      {
        hasMinimal = builtins.elem "nix-settings-gui-minimal" (
          builtins.attrNames self.packages.${hostSystem}
        );
        readmeNamesMinimal = lib.hasInfix "nix-settings-gui-minimal" (
          builtins.readFile (repo + "/README.md")
        );
        readmeNamesNoDefault = lib.hasInfix "--no-default-features" (
          builtins.readFile (repo + "/README.md")
        );
      }
      {
        hasMinimal = true;
        readmeNamesMinimal = true;
        readmeNamesNoDefault = true;
      };

  # INVENTORY: flake.16.1
  "flake-16-1" =
    let
      variant = variantWithBinary "nsg-binary-foreign-system-binary" (
        binaryInfo // { system = "aarch64-linux"; }
      );
    in
    mkCheck "flake.16.1"
      {
        failed = !(tryDeep (variant.lib.mkBinary { system = hostSystem; }));
        namesSystem = lib.hasInfix "binary-url.json records a" (
          builtins.readFile (repo + "/nix/binary.nix")
        );
      }
      {
        failed = true;
        namesSystem = true;
      };

  # INVENTORY: flake.16.4
  "flake-16-4" =
    let
      fakeBundle = builtins.toFile "nsg-fake-bundle.bin" ''
        #!/bin/sh
        mkdir -p dat/nix/store
        printf 'no application here\n' > dat/nix/store/fake-startup
      '';
      binaryPackage = pkgs.callPackage (repo + "/nix/binary.nix") {
        name = "nix-settings-gui";
        program = "nix-settings-gui";
        file = "nsg-fake-bundle.bin";
        info = {
          repo = binaryInfo.repo;
          system = hostSystem;
          tag = "fake-release";
          version = "fake";
          url = "https://example.invalid/nsg-fake-bundle.bin";
          hash = lib.fakeHash;
        };
        postInstall = "";
      };
      tester = pkgs.testers.testBuildFailure (
        binaryPackage.overrideAttrs (old: {
          src = fakeBundle;
        })
      );
    in
    mkCheckWith "flake.16.4"
      {
        namesApplicationPath = lib.hasInfix "could not find the bundled application path" (
          builtins.readFile (repo + "/nix/binary.nix")
        );
      }
      {
        namesApplicationPath = true;
      }
      ''
        test -e ${tester}
      '';

  # INVENTORY: flake.16.7
  "flake-16-7" =
    let
      binaryPackage = self.packages.${hostSystem}.nix-settings-gui-binary;
      provenance = map (
        entry: if builtins.isString entry then entry else entry.shortName or entry
      ) binaryPackage.meta.sourceProvenance;
    in
    mkCheck "flake.16.7"
      {
        provenance = provenance;
        description = binaryPackage.meta.description;
      }
      {
        provenance = [ "binaryNativeCode" ];
        description = "${binaryInfo.repo} pre-built Linux binary (${
          binaryInfo.releases.${binaryInfo.latest}.tag
        })";
      };

  # INVENTORY: module.1.1
  "module-1-1" =
    mkCheck "module.1.1"
      {
        enable = (serviceConfig sysPlain).enable;
      }
      {
        enable = false;
      };

  # INVENTORY: module.1.2
  "module-1-2" =
    mkCheck "module.1.2"
      {
        packages = guiPnames sysEnabled;
      }
      {
        packages = [ "nix-settings-gui" ];
      };

  # INVENTORY: module.1.3
  "module-1-3" =
    mkCheck "module.1.3"
      {
        enable = (serviceConfig sysPlain).enable;
        packages = guiPnames sysPlain;
      }
      {
        enable = false;
        packages = [ ];
      };

  # INVENTORY: module.1.5
  "module-1-5" =
    let
      evaluated = nixos [ { services."nix-settings-gui".enable = "yes"; } ];
    in
    mkCheck "module.1.5"
      {
        typeName = (serviceOptions evaluated).enable.type.name;
        rejected = !(tryDeep (serviceConfig evaluated).enable);
      }
      {
        typeName = "bool";
        rejected = true;
      };

  # INVENTORY: module.2.1
  "module-2-1" =
    mkCheck "module.2.1"
      {
        withOjunyWidgets = (serviceConfig sysEnabled).withOjunyWidgets;
      }
      {
        withOjunyWidgets = true;
      };

  # INVENTORY: module.2.2
  "module-2-2" =
    mkCheck "module.2.2"
      {
        pname = (serviceConfig sysMinimalWidgets).package.pname;
      }
      {
        pname = "nix-settings-gui-minimal";
      };

  # INVENTORY: module.2.3
  "module-2-3" =
    mkCheck "module.2.3"
      {
        widgets = guiPnames sysEnabled;
        minimal = guiPnames sysMinimalWidgets;
      }
      {
        widgets = [ "nix-settings-gui" ];
        minimal = [ "nix-settings-gui-minimal" ];
      };

  # INVENTORY: module.2.4
  "module-2-4" =
    mkCheck "module.2.4"
      {
        namesGenericWidgets = lib.hasInfix "Generic keybinds, wallpaper, facter, docker, and grid widgets are always included." (serviceOptions sysPlain)
        .withOjunyWidgets.description;
      }
      {
        namesGenericWidgets = true;
      };

  # INVENTORY: module.3.1
  "module-3-1" =
    mkCheck "module.3.1"
      {
        packages = guiPnames sysMinimalWidgets;
      }
      {
        packages = [ "nix-settings-gui-minimal" ];
      };

  # INVENTORY: module.3.2
  "module-3-2" =
    let
      evaluated = nixos [ { services."nix-settings-gui".package = pkgs.hello; } ];
    in
    mkCheck "module.3.2"
      {
        pname = (serviceConfig evaluated).package.pname;
      }
      {
        pname = "hello";
      };

  # INVENTORY: module.3.3
  "module-3-3" =
    let
      evaluated = nixos [ { services."nix-settings-gui".package = 42; } ];
    in
    mkCheck "module.3.3"
      {
        typeName = (serviceOptions evaluated).package.type.name;
        rejected = !(tryDeep (serviceConfig evaluated).package);
      }
      {
        typeName = "package";
        rejected = true;
      };

  # INVENTORY: module.3.4
  "module-3-4" =
    mkCheck "module.3.4"
      {
        pname = (serviceConfig sysEnabled).package.pname;
      }
      {
        pname = "nix-settings-gui";
      };

  # INVENTORY: module.4.1
  "module-4-1" =
    let
      options = monitorOptions sysPlain;
    in
    mkCheck "module.4.1"
      {
        defaults = builtins.listToAttrs (
          map (name: {
            name = name;
            value = options.${name}.default;
          }) monitorNames
        );
        types = builtins.listToAttrs (
          map (name: {
            name = name;
            value = options.${name}.type.name;
          }) monitorNames
        );
      }
      {
        defaults = monitorDefaults;
        types = monitorTypes;
      };

  # INVENTORY: module.4.2
  "module-4-2" =
    let
      transform = (monitorOptions sysPlain).transform;
      allowed = [
        "normal"
        "90"
        "180"
        "270"
        "flipped"
        "flipped-90"
        "flipped-180"
        "flipped-270"
      ];
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".transform = "flipped-90"; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".transform = "flipped-45"; }
      ];
    in
    mkCheck "module.4.2"
      {
        accepted = map transform.type.check allowed;
        rejected = transform.type.check "flipped-45";
        value = (serviceConfig validSystem).monitors."eDP-1".transform;
        invalidRejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".transform);
      }
      {
        accepted = [
          true
          true
          true
          true
          true
          true
          true
          true
        ];
        rejected = false;
        value = "flipped-90";
        invalidRejected = true;
      };

  # INVENTORY: module.4.3
  "module-4-3" =
    let
      scale = (monitorOptions sysPlain).scale;
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".scale = 2.0; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".scale = 0; }
      ];
    in
    mkCheck "module.4.3"
      {
        typeName = scale.type.name;
        acceptsTwo = scale.type.check 2.0;
        acceptsZero = scale.type.check 0;
        acceptsNegative = scale.type.check (-1.0);
        value = (serviceConfig validSystem).monitors."eDP-1".scale;
        rejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".scale);
      }
      {
        typeName = "numberPositive";
        acceptsTwo = true;
        acceptsZero = false;
        acceptsNegative = false;
        value = 2.0;
        rejected = true;
      };

  # INVENTORY: module.4.4
  "module-4-4" =
    let
      refresh = (monitorOptions sysPlain).refresh;
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".refresh = -1.0; }
      ];
    in
    mkCheck "module.4.4"
      {
        typeName = refresh.type.name;
        acceptsZero = refresh.type.check 0.0;
        acceptsNegative = refresh.type.check (-1.0);
        rejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".refresh);
      }
      {
        typeName = "numberNonnegative";
        acceptsZero = true;
        acceptsNegative = false;
        rejected = true;
      };

  # INVENTORY: module.4.5
  "module-4-5" =
    let
      evaluated = nixos [
        {
          services."nix-settings-gui".monitors."eDP-1" = {
            width = 0;
            height = 0;
          };
        }
      ];
      monitor = (serviceConfig evaluated).monitors."eDP-1";
    in
    mkCheck "module.4.5"
      {
        width = monitor.width;
        height = monitor.height;
      }
      {
        width = 0;
        height = 0;
      };

  # INVENTORY: module.4.6
  "module-4-6" =
    let
      priority = (monitorOptions sysPlain).priority;
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".priority = -1; }
      ];
    in
    mkCheck "module.4.6"
      {
        typeName = priority.type.name;
        acceptsZero = priority.type.check 0;
        acceptsNegative = priority.type.check (-1);
        rejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".priority);
      }
      {
        typeName = "unsignedInt";
        acceptsZero = true;
        acceptsNegative = false;
        rejected = true;
      };

  # INVENTORY: module.4.7
  "module-4-7" =
    let
      options = monitorOptions sysPlain;
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".bogus = 1; }
      ];
    in
    mkCheck "module.4.7"
      {
        optionExists = options ? bogus;
        rejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1");
      }
      {
        optionExists = false;
        rejected = true;
      };

  # INVENTORY: module.5.1
  "module-5-1" =
    let
      options = monitorOptions sysPlain;
      groups = [
        "match"
        "color"
        "hdr"
        "sync"
        "render"
        "signal"
        "reserved"
        "hotCorners"
        "background"
      ];
    in
    mkCheck "module.5.1"
      {
        noMonitors = (serviceConfig sysPlain).monitors == { };
        groupDefaults = builtins.listToAttrs (
          map (group: {
            name = group;
            value = options.${group}.default;
          }) groups
        );
      }
      {
        noMonitors = true;
        groupDefaults = builtins.listToAttrs (
          map (group: {
            name = group;
            value = { };
          }) groups
        );
      };

  # INVENTORY: module.5.2
  "module-5-2" =
    let
      monitor = emptyMonitorConfig.monitors."eDP-1";
    in
    mkCheck "module.5.2"
      {
        hdrEnabled = monitor.hdr.enabled;
        syncVrr = monitor.sync.vrr;
        renderSubpixel = monitor.render.subpixel;
        signalRgbRange = monitor.signal.rgbRange;
        reservedTop = monitor.reserved.top;
        hotCornerTopLeft = monitor.hotCorners.topLeft;
        backgroundMode = monitor.background.mode;
      }
      {
        hdrEnabled = false;
        syncVrr = "off";
        renderSubpixel = "none";
        signalRgbRange = "automatic";
        reservedTop = 0;
        hotCornerTopLeft = false;
        backgroundMode = "fill";
      };

  # INVENTORY: module.5.3
  "module-5-3" =
    let
      bitDepth = (monitorGroupOptions "color").bitDepth;
      allowed = [
        6
        8
        10
        12
        14
        16
      ];
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".color.bitDepth = 10; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".color.bitDepth = 7; }
      ];
    in
    mkCheck "module.5.3"
      {
        accepted = map bitDepth.type.check allowed;
        rejected = bitDepth.type.check 7;
        value = (serviceConfig validSystem).monitors."eDP-1".color.bitDepth;
        invalidRejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".color.bitDepth);
      }
      {
        accepted = [
          true
          true
          true
          true
          true
          true
        ];
        rejected = false;
        value = 10;
        invalidRejected = true;
      };

  # INVENTORY: module.5.4
  "module-5-4" =
    let
      profile = (monitorGroupOptions "color").profile;
      allowed = [
        "default"
        "srgb"
        "gamma22"
        "wide"
        "hdr"
        "automatic"
        "edid"
        "icc"
      ];
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".color.profile = "srgb"; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".color.profile = "dci-p3"; }
      ];
    in
    mkCheck "module.5.4"
      {
        accepted = map profile.type.check allowed;
        rejected = profile.type.check "dci-p3";
        value = (serviceConfig validSystem).monitors."eDP-1".color.profile;
        invalidRejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".color.profile);
      }
      {
        accepted = [
          true
          true
          true
          true
          true
          true
          true
          true
        ];
        rejected = false;
        value = "srgb";
        invalidRejected = true;
      };

  # INVENTORY: module.5.5
  "module-5-5" =
    let
      mode = (monitorGroupOptions "background").mode;
      allowed = [
        "stretch"
        "fill"
        "fit"
        "center"
        "tile"
      ];
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".background.mode = "tile"; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".background.mode = "zoom"; }
      ];
    in
    mkCheck "module.5.5"
      {
        accepted = map mode.type.check allowed;
        rejected = mode.type.check "zoom";
        value = (serviceConfig validSystem).monitors."eDP-1".background.mode;
        invalidRejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".background.mode);
      }
      {
        accepted = [
          true
          true
          true
          true
          true
        ];
        rejected = false;
        value = "tile";
        invalidRejected = true;
      };

  # INVENTORY: module.5.6
  "module-5-6" =
    let
      options = monitorOptions sysPlain;
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".colour.profile = "srgb"; }
      ];
    in
    mkCheck "module.5.6"
      {
        groupExists = options ? colour;
        rejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1");
      }
      {
        groupExists = false;
        rejected = true;
      };

  # INVENTORY: module.5.7
  "module-5-7" =
    let
      vrr = (monitorGroupOptions "sync").vrr;
      allowed = [
        "off"
        "on"
        "on-demand"
        "automatic"
        "always"
        "never"
      ];
      validSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".sync.vrr = "on-demand"; }
      ];
      invalidSystem = nixos [
        { services."nix-settings-gui".monitors."eDP-1".sync.vrr = "sometimes"; }
      ];
    in
    mkCheck "module.5.7"
      {
        accepted = map vrr.type.check allowed;
        rejected = vrr.type.check "sometimes";
        value = (serviceConfig validSystem).monitors."eDP-1".sync.vrr;
        invalidRejected = !(tryDeep (serviceConfig invalidSystem).monitors."eDP-1".sync.vrr);
      }
      {
        accepted = [
          true
          true
          true
          true
          true
          true
        ];
        rejected = false;
        value = "on-demand";
        invalidRejected = true;
      };

  # INVENTORY: module.6.1
  "module-6-1" =
    mkCheck "module.6.1"
      {
        hasMonitors = flake6HomeOptions ? monitors;
      }
      {
        hasMonitors = true;
      };

  # INVENTORY: module.6.2
  "module-6-2" =
    mkCheck "module.6.2"
      {
        optionNames = builtins.attrNames flake6HomeOptions;
      }
      {
        optionNames = [ "monitors" ];
      };

  # INVENTORY: module.6.3
  "module-6-3" =
    mkCheck "module.6.3"
      {
        sameKeys =
          builtins.attrNames (monitorOptions (nixos [ ])) == builtins.attrNames (monitorOptions (home [ ]));
      }
      {
        sameKeys = true;
      };

  # INVENTORY: module.6.4
  "module-6-4" =
    let
      evaluated = home [ { } ];
    in
    mkCheck "module.6.4"
      {
        hasMonitors = (serviceOptions evaluated) ? monitors;
      }
      {
        hasMonitors = true;
      };
}
