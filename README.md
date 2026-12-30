# nix-settings-gui

## Purpose

nix-settings-gui renders an annotated Nix configuration as a graphical settings window. A `@menu` comment defines a menu and an `@option` comment defines one control, so annotated files stay valid Nix. Saves are
written back as span patches, checked with `nixd`, and formatted with `nixfmt`.

The generic widgets (`keybinds`, `wallpaper`, `facter`, `docker`,
`grid-configuration`, and the shared controls) are available on any
configuration. The ojuny-specific bar, dock, menu, plugins, and Dux grid
profiles are optional.


## Requirements

- Nix with flakes enabled, on Linux.

## Install

Add the flake input to `flake.nix`:

```nix
inputs.nix-settings-gui.url = "github:ojuny-project/nix-settings-gui";
```

Enable the NixOS module in `configuration.nix`:

```nix
services.nix-settings-gui.enable = true;
```

The ojuny-specific bar, dock, menu, plugins, and Dux grid profiles are built by
default. Set `services.nix-settings-gui.withOjunyWidgets = false` to build
without them. The generic keybinds, wallpaper, facter, docker, and
`grid-configuration` widgets remain in that build. The flake also exports
`packages.<system>.nix-settings-gui-minimal` for the same build.

Rebuild with `nixos-rebuild switch`. The package installs `nix-settings-gui` in
`environment.systemPackages` and adds a desktop entry. The flake exports
`nixosModules.default`; it does not provide a Home Manager module.

Run it without installing:

```sh
nix run github:ojuny-project/nix-settings-gui
```

The settings window opens. Launch arguments are `--page <regex>`,
`--view <list|categories>`, `--descriptors <file>`, and `--remote <path>`.
`--page` matches visible menus and the built-in `Flake Inputs` page. `--view`
selects the menu list or the category grid and overrides the `view_mode` config
setting. `--remote` opens `<path>` in remote mode, replaces the bottom
`Save & rebuild` action with `Save & pre-build`, and runs
`nixos-rebuild build --flake` without activating the system. Remote windows do
not change the normal `flake_path` or recents. Each remote path has one window,
so several systems can stay open at once. A second launch raises the matching
window and applies its `--page` and `--view` values. A pattern that matches
neither keeps the open page, or opens `Flake Inputs` when no menu is open.

The flake also builds `nix-settings-backend`, a local JSON-RPC endpoint for
frontends that cannot link the Rust engine. Run it with `--stdio` for an
embedding client or `--http 127.0.0.1:0` for a loopback listener. The HTTP mode
reads or creates a token under `$XDG_STATE_HOME/nix-settings-backend/token`.

## Quickstart

Open a flake or configuration directory in the selector, pick a menu, change a
control, and press Save. Staged values are held in memory until then. Read
[docs/usage.md](docs/usage.md) for the window and save flow, and
[docs/comment-syntax.md](docs/comment-syntax.md) for the markers.

## Configure

Annotate a module so it produces one menu and one control:

```nix
/* @menu displayname = "System"; */
{
  /* @option widget = "text"; label = "Hostname"; */
  networking.hostName = "nixos";
}
```

The marker reference covers widgets, choices, tables, and templates in
[docs/comment-syntax.md](docs/comment-syntax.md). Application settings live in
`~/.config/nix-settings-gui/config.json`.

## Limits

- The ojuny-specific bar, dock, menu, plugins, and Dux grid profiles are
  optional. Build with `--no-default-features` or use the
  `nix-settings-gui-minimal` package to leave them out. The generic keybinds,
  wallpaper, facter, docker, and grid widgets stay available.
- Options come from the module system, so annotations inside `lib.mkMerge`, a
  list of attribute sets, `map`, `forEach`, `lib.optionalAttrs` or a `lib.mkIf`
  body are dropped. The scanner does not descend into lists or apply nodes, so
  keep annotated assignments in a plain attribute set and let those expressions
  gate unannotated logic.
- Freeform settings need a descriptor sidecar.
- Changes are staged until Save, and a parse failure aborts the whole save.

## Releases

A `v*` tag, a manual workflow run, or a commit on `main` whose title starts with
a version such as `v0.1.0` builds `nix-settings-gui.bin`, the minimal
`nix-settings-gui-minimal.bin`, and `nix-settings-gui-flake.tar.gz`.

The release flake installs the prebuilt bundle without compiling:

```nix
inputs.nix-settings-gui.url =
  "tarball+https://github.com/ojuny-project/nix-settings-gui/releases/download/vX.Y.Z/nix-settings-gui-flake.tar.gz";
```

Then add `inputs.nix-settings-gui.packages.${pkgs.system}.nix-settings-gui` to `environment.systemPackages`.
The release flake also exposes `nix-settings-gui-minimal` for the build without
the ojuny-specific widgets.

The generated flake exposes packages only. Use the source flake when you need
the NixOS module.


## Documentation
- [OPTIONS.md](OPTIONS.md) is the generated options reference.

- [docs/usage.md](docs/usage.md): how to open a configuration and change values.
- [docs/comment-syntax.md](docs/comment-syntax.md): which comments exist and what they accept.
- [docs/gui-design.md](docs/gui-design.md): the window, its regions, and its flows.
- [docs/architecture.md](docs/architecture.md): the scanning, widget, and edit layers.
- [docs/descriptor-schema.md](docs/descriptor-schema.md): JSON descriptors for freeform settings.

## Contributing

Report issues at <https://github.com/ojuny-project/nix-settings-gui/issues>. A patch
must keep the existing test suite passing and include a test for scanner,
parser, or edit changes.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). The stack reuses `nix-regedit`'s
scanner, `nixd` client, and write path.
