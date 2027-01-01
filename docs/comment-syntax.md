# Comment syntax

nix-settings-gui renders a Nix configuration directory as a settings UI. Each
`.nix` file with an `@menu` header becomes one menu. The GUI is configured
entirely by ordinary Nix block comments, so every annotated file stays valid Nix
and keeps working in any other Nix tooling.

There are six markers:

- `/* @menu ... */` once in a file, describing the menu.
- `/* @option ... */` directly above an assignment, describing how that option
  is rendered.
- `/* @table-item ... */` directly above a row assignment inside a table.
- `/* @template ... */` at the top of a file under `templates/`, describing a
  scaffold offered by the "Add file" dialog.
- `/* @snippet ... */` at the top of a file, defining a reusable fragment.
- `/* @insert ... */` inside a module body, marking where a snippet's button
  appears.

Each marker body is a sequence of Nix assignments. The parser wraps the body in
`{ ... }` and parses it with the same lossless Nix parser used for the rest of
the file, so bodies use real Nix literals (`"strings"`, `[ lists ]`, numbers,
`true`/`false`).

## 1. Menu header (`@menu`)

A file becomes a menu only when it contains a `@menu` comment. The first
`@menu` comment is the header, wherever it sits in the file. A file without a
header is not listed. When the header omits `displayname`, the menu title is the
file stem.

```nix
/* @menu
   displayname = "Audio";
   icon = "audio-card-symbolic";
   order = 40;
   description = "Sound server and controls";
   category = "Hardware";
   systems = [ "x570" "webhost" ];
   hidden = false;
*/
```

| Key           | Type            | Default            | Meaning |
|---------------|-----------------|--------------------|---------|
| `displayname` | string          | file name          | Title shown in the left menu list. |
| `icon`        | string          | generic icon       | Icon name from the current theme. |
| `order`       | integer         | 1000               | Sort key in the left list; lower comes first. |
| `description` | string          | nixd description   | Subtitle under the title. |
| `category`    | string          | none               | Groups menus under a heading in the left list. |
| `systems`     | list of strings | shared (all)       | Restricts the menu to these hosts. Empty or absent means shared. |
| `hidden`      | boolean         | false              | Hides the menu until "advanced" is enabled. |

## 2. Option directive (`@option`)

An `@option` comment binds to the attribute path of the next assignment below
it. This works at any depth, so placing it above a leaf configures that leaf,
and placing it above an attribute set configures the whole subtree.

```nix
/* @option
   label = "Enable PipeWire";
   widget = "switch";
   group = "Sound Server";
*/
services.pipewire.enable = true;
```

| Key           | Type            | Meaning |
|---------------|-----------------|---------|
| `widget`      | string          | Forces a control instead of the type default. |
| `homeManager` | boolean         | `users`: also maintain the sibling `home-manager.users` block. Shows a per-user `home.stateVersion`; identity fields use home-manager's defaults. Default `false`. |
| `label`       | string          | Display label; defaults to the option's short name or nixd description. |
| `description` | string          | Helper text; defaults to the nixd description. |
| `choices`     | list of strings | Values for `dropdown` and `radio`. |
| `min`, `max`  | number          | Bounds for `spin` and `slider`; setting both turns `spin` into `slider`. |
| `step`        | number          | Increment for `spin` and `slider`. |
| `digits`      | integer         | Decimal places for a float `spin`. |
| `unit`        | string          | Suffix shown after a number (for example `"MB"`). |
| `rows`        | integer         | Visible height of a `multiline` or `raw` editor. |
| `placeholder` | string          | Hint text for `text` and `multiline`. |
| `group`       | string          | Sub-heading within the menu. |
| `groupOrder`  | integer         | Rank of the control's group. Groups with `groupOrder` sort before groups without, ordered by the value; ties and unset groups fall back to first source appearance. |
| `order`       | integer         | Sort key within the menu or group. Controls with an explicit `order` come first, ordered by value; the rest keep declaration order. |
| `maxColumns`  | integer         | Maximum children per line for `horizontal-submodule` (default 4). |
| `columns`     | list of strings | Field names (columns) for `table-attrset` and `table-list`. |
| `columnTypes` | list of strings | Per-column editor hints for tables: `bool`, `int`, `float`, `str`, `icon`, or `dropdown`. |
| `disabledFeatures` | list of strings | Feature paths the attached widget must hide and omit on save. Entries are relative to the attached option, for example `width`, `hdr`, or `hdr.sdrEotf`. |
| `keyEditable` | boolean         | Table: whether cell keys are editable (default `false`). |
| `firstValueEditable` | boolean   | Table: whether the first cell's value is editable (default `false`). |
| `advanced`    | boolean         | Collapses the control under "Advanced". |
| `hidden`      | boolean         | Renders the control only while the Advanced toggle is on. |
| `readonly`    | boolean         | Shows the control disabled. |
| `nullable`    | boolean         | Adds an "unset" toggle for a `nullOr` option. |
| `pattern`     | string          | Regular expression a `text` value must match. |
| `itemLabel`   | string          | Label for one row of a `list`. |
| `addLabel`    | string          | Label of the list "add" button. |
| `visibleWhen.path` | string     | Another option in the same menu; the control shows only when its value satisfies the conditions below. |
| `visibleWhen.equals` | literal or list | Value the governing option must equal. A list matches any listed value. |
| `visibleWhen.notEquals` | literal | Value the governing option must not equal. |
| `applyCommand` | string     | Shell command that applies the option immediately, without saving. |
| `wallpaperDir` | string     | Directory holding wallpaper images, relative to the file containing the option. Defaults to `./wallpapers`. |
| `itemType` | `expression` or `string` | How a `list` row is serialized. `expression` keeps the literal behavior; `string` quotes every row as text. Defaults to `expression`. |
| `presetSource` | string | Flake input that declares wallpaper presets. When set, the wallpaper picker lists that input's presets before the images in `wallpaperDir`. |
| `presetOption` | string | Dotted option path inside the target configuration that holds the generated wallpaper set, e.g. `desktop.ojuny.wallpaper`. |
| `bindFields` | list of strings | Ordered fields shown by `keybinds`. Defaults to `modifier`, `keys`, `dispatcher`, `args`, `description`, `group`, `subcat`. |
| `bindFieldTypes` | list of strings | Per-field editor hints for `bindFields`: `bool`, `int`, `float`, `str`, or `list`. Omitted entries are inferred. |
| `bindPreview` | list of strings | Fields shown in the row preview, in order. Defaults to `modifier` and `keys`. |
| `bindSort` | list of strings | Fields used to sort bind rows. An empty list keeps source order. Defaults to `group` and `subcat`. |
| `bindKeyField` | string | Field used as the display name for list-shaped bind sets. |
| `imageField`, `portsField`, `volumesField`, `environmentField`, `autoStartField` | string | Container field names used by `docker`. Defaults are `image`, `ports`, `volumes`, `environment`, and `autoStart`. An empty value hides that field. |
| `autoStartDefault` | boolean | Value used for a newly added container's `autoStart` field. Default `true`. |
| `reportPath` | string | Hardware report JSON path for `facter`, relative to the configuration root. Defaults to the standard `facter.json` search. |
| `profileCatalog` | string | Profile catalog JSON path for `facter`, relative to the configuration root. Defaults to the builtin catalog. |
| `gridRegistry` | list of strings | Card ids offered by the generic `grid-configuration` picker. |
| `gridEnabled` | boolean | Whether a generic `grid-configuration` writes an `enabled` field for each card. Default `false`. |
| `iconDir`     | string          | Directory holding icons added by `icon` table columns, relative to the file containing the option. Defaults to `./icons`. |
| `fileDir`     | string          | Directory holding files added by the `file` widget, relative to the file containing the option. Defaults to `./files`. |
| `fileExtensions` | list of strings | Extensions the `file` widget offers. Defaults to common image and text extensions. |
| `packageOption` | string        | Full option path of the package that installs the selected `font`, `icon-theme`, or `cursor-theme` value. Selecting a catalog entry stages both values. |
| `manifestPath` | string | Manifest path read by `server-modules`. Defaults to `/etc/ojuny/server-modules/inputs.json`. |
| `command`     | string          | CLI command run by `server-modules`. Defaults to `server-modules`. |
| `monospace`   | boolean         | Restricts a `font` control to monospace catalog entries. |
| `variant`     | string          | Restricts an `icon-theme` control to `dark` or `light` catalog entries. |

### Options must exist in the option tree

An `@option` comment does not create an option. It only supplies rendering
metadata for an assignment whose option already exists in the module's option
tree. If the option is declared inside `lib.mkMerge`, a list of attribute sets,
or another config-level expression, nixd or `nix eval` may not enumerate it, so
the control can be missing or lack type metadata.

Declare options at the top level of a module's `options` attribute. For an
optional feature, use a thin wrapper exposed as
`flake.modules.nixos.patch-<id>` and a permanent backend:

```nix
# modules/nixos/patch-example.nix
{ lib, ... }: {
  imports = [ ./example-backend.nix ];

  options.ojuny.example.enable = lib.mkEnableOption "example feature";

  config = {
    /* @option widget = "switch"; label = "Enable example"; */
    ojuny.example.enable = false;
  };
}
```

```nix
# modules/nixos/example-backend.nix
{ config, lib, pkgs, ... }: {
  options.ojuny.example.package = lib.mkOption {
    type = lib.types.package;
    default = pkgs.hello;
  };

  config = lib.mkIf config.ojuny.example.enable {
    environment.systemPackages = [ config.ojuny.example.package ];
  };
}
```

The wrapper declares the toggle and imports the backend. The backend keeps its
options at the top level and gates its `config`, so the options stay visible even
while the feature is disabled. Home-manager backends should be added
conditionally through `home-manager.sharedModules` and should read the enable
flag from `osConfig`.

### Annotated assignments must not be nested inside lists or apply nodes

`@option` binds to the assignment directly below it in the same attribute set.
The scanner supports assignments in a plain attribute set. An annotation inside
`lib.mkMerge [...]`, a list literal, `map`, `forEach`, `lib.optionalAttrs` or a
`lib.mkIf` body is dropped, so the control is missing or renders without its
label, group, order or gate. Change the module shape instead. The supported fix
is to move the assignment into a plain attribute set.

This fails:

```nix
config = lib.mkMerge [
  {
    /* @option widget = "switch"; label = "Enable example"; */
    ojuny.example.enable = true;
  }
];
```

This also fails, for the same reason:

```nix
config = map (name: {
  /* @option widget = "switch"; label = name; */
  ojuny.example.${name}.enable = true;
}) names;
```

This works:

```nix
/* @option widget = "switch"; label = "Enable example"; */
ojuny.example.enable = true;

config = lib.mkIf active {
  services.example.enable = true;
};
```

An annotation cannot bind inside a `lib.mkIf`-wrapped attribute set. Keep the
annotated assignment in the plain set, as above. The `lib.mkIf` value can still
gate other, unannotated assignments in that set.

The rule applies to the annotated default as well as the option declaration.
Keep both out of lists and apply nodes: declare options at the top level and put
annotated defaults in a plain `config = { ... }` set.

### Visibility dependencies

`visibleWhen.path` names another option in the same menu. The control renders
only while that option's current value satisfies the conditions. This makes an
enable toggle reveal its dependent settings:

```nix
/* @option widget = "switch"; label = "Enable JACK"; */
services.pipewire.jack.enable = true;

/* @option widget = "text"; label = "JACK server name";
   visibleWhen.path = "services.pipewire.jack.enable"; */
services.pipewire.jack.serverName = "default";
```

`visibleWhen.equals` and `visibleWhen.notEquals` take any literal (`true`,
`"auto"`, `3`). `visibleWhen.equals` also accepts a list, in which case the
governing value may equal any listed item:

```nix
/* @option widget = "text"; label = "NVIDIA bus ID";
   visibleWhen.path = "ojuny.gpu";
   visibleWhen.equals = [ "hybrid-intel-nvidia" "hybrid-amd-nvidia" ]; */
```

With neither set, the control shows while the governing value is truthy (not
`false`, `null`, or zero). When both are set, both must hold.

The dependency is evaluated live as you edit, and is scoped to the menu. If the
named option is not found in the menu, the control stays visible, so a stale
path never hides a setting unexpectedly. A control hidden by its dependency is
not written on save, so a disabled parent cannot commit its children.

### Applying a change immediately

`applyCommand` names a shell command that runs as soon as the option changes,
so a setting takes effect without waiting for "Save & rebuild":

```nix
/* @option widget = "switch"; label = "Dark mode";
   applyCommand = "dms ipc call theme set %%val%%"; */
services.dms.theme.dark = false;
```

`%%val%%` stands for the option's new value. The value is the plain text of
the setting: a string loses its quotes (`"dark"` becomes `dark`), a number
stays a number, and it reaches the command as a single argument. A command
without `%%val%%` runs as it is.

The command runs in the flake's root directory. Changes are collected for a
moment before the command runs, so dragging a slider sends one command with
the value it ended on. Only one command runs at a time: a change made while a
command is still running waits for it and then runs with the newest value. The
bottom bar shows a spinner and the status line names the option while the
command runs.

What the command does is up to the command. Applying a setting this way only
changes the running session: the file is untouched until it is saved, and the
change is gone after a reboot. Use it for settings that a service exposes over
its own interface, such as a Dux Modular Shell or mango IPC call.

## 3. Widgets

| Widget      | Renders | Serialized Nix |
|-------------|---------|----------------|
| `switch`    | Toggle  | `true` / `false` |
| `dropdown`  | Selection menu | one of the `choices` literals |
| `radio`     | Inline radio group | one of the `choices` literals |
| `spin`      | Numeric field | integer or float literal |
| `slider`    | Continuous slider | integer or float literal |
| `text`      | Single-line entry | `"..."` |
| `multiline` | Multi-line entry | `"..."` or `''...''` when the value contains newlines |
| `path`      | Entry plus file chooser | `"..."` path string or `./relative` |
| `package`   | Searchable picker | `pkgs.name` or a quoted attrpath |
| `packages`  | List of package pickers | `[ pkgs.a pkgs.b ]` |
| `list`      | Add, remove, reorder rows | `[ ... ]` |
| `nixosModules` | List of NixOS flake modules | `[ flake.modules.nixos.a ... ]` or bare names under `with flake.modules.nixos;` |
| `hmModules` | List of home-manager flake modules | `[ flake.modules.homeManager.a ... ]` or bare names under `with flake.modules.homeManager;` |
| `color`     | Color button | `"#rrggbb"` |
| `submodule` | Nested group of controls | recursive attribute set |
| `horizontal-submodule` | Row of labelled controls, wrapping to an equal grid | recursive attribute set |
| `table-attrset` | Editable table over an attribute set of sets | `{ key = { ... }; ... }` |
| `table-list` | Editable table over a list of sets | `[ { ... } ... ]` |
| `keybinds` | Bind list with a modifier+keys preview and edit popout | mode -> name -> bind set |
| `monitors` | Draggable output layout canvas over the generic output contract | attribute set keyed by output name |
| `layout` | Dropdown with an animated 16x9 layout preview | layout name string |
| `bar-presets` | Dropdown with a 16x9 line-art bar preset preview | preset name string |
| `theme` | Scheme picker with colour swatches | short scheme name string |
| `font` | Searchable font chooser with live or baked previews | font family string |
| `icon-theme` | Searchable icon theme chooser with icon previews | theme directory name string |
| `cursor-theme` | Searchable cursor theme chooser with cursor previews | theme directory name string |
| `wallpaper` | Horizontally scrolling wallpaper previews | a preset name or a path string; `null` is only a valid tile when `nullable = true` |
| `file` | File picker with image/text preview, multi-file upload and delete | a path string or `null` |
| `menu` | Nestable tree of menu entries | dotted-id keyed attribute set |
| `plugins` | Plugin list with a settings form | name-keyed attribute set |
| `bar` | Bar widget configuration | bar-name-keyed attribute set |
| `dock` | Dock configuration | dock-name-keyed attribute set |
| `users` | User account list with passwords, groups, SSH keys, and extras | name-keyed attribute set of user options |
| `facter` | Detected hardware state plus a profile dropdown | profile string |
| `docker` | Declarative container list with add, edit, and remove | container-name-keyed attribute set |
| `mounts` | Mount table with an add row, a disk overview tree, and add/edit modals | mountpoint-keyed attribute set |
| `secureboot` | Live firmware state, a Lanzaboote toggle, and a guided setup flow | `true` / `false` |
| `security-status` | Read-only card of the evaluated security configuration | original value, unchanged |
| `server-modules` | Repository configuration, module catalogue, preview tabs and installed pages | `ojuny.servermodules` attribute set |
| `raw`       | Monospace Nix editor | verbatim value |

The `mounts` widget attaches to a mountpoint-keyed `fileSystems` attribute set.
The table shows mount location, drive name, drive UUID and options, with Edit
and Remove, plus Migrate when the target is non-empty and user-owned. The add
row lists non-mounted partitions only, with a mount location field, Add mount
and Automount all. Add tmpfs and Add bind mount open the same modal. A modal is
required when the filesystem needs an owner mapping, a driver, a subvolume, a
size or a mode; Cancel prevents the row from being added. Below the table,
Unpartitioned drives renders a tree of internal disks and unformatted
partitions with one Modify button: a disk opens `cfdisk`, a partition opens the
filesystem chooser. Unknown fields are preserved.

### Submodules

A `submodule` renders an attribute set as a nested group of controls. Each level
shows its own heading above the group and its own "imported from" footer below
it, and indents 12px per level (up to four levels). Submodules nest: a child that
is itself an attribute set annotated with `@option` renders as another
`submodule`. Nested controls obey `hidden` and `advanced` the same way top-level
controls do, re-evaluated live when the Advanced toggle changes.

### Horizontal submodule

`horizontal-submodule` lays its children side by side, each with just its name
above the control. When a row does not fit, the children wrap to the next line
and the grid keeps equal-width cells. It is not nestable and does not sort its
children: declaration order is preserved. `maxColumns` caps how many children
sit on one line (default 4). It is the intended control for grid-style blocks
such as a desktop card's `col`/`row`/`width`/`height`.

### Tables

`table-attrset` and `table-list` edit a set of rows. Each row is an attribute set
of fields. `columns` lists the field names; a field absent from `columns` is not
shown. Column order follows `columns`, and rows keep source order.

```nix
/* @option
   widget = "table-attrset";
   label = "Monitors";
   columns = [ "name" "width" "height" "primary" ];
*/
monitors = {
  /* @table-item label = "Main"; */
  "DP-1" = { name = "DP-1"; width = 2560; height = 1440; primary = true; };
};
```

- `table-attrset`: the row's identity is the parent attribute name. Each row is
  serialized as `key = { ... };`.
- `table-list`: the row's identity is the first column's value. Each row is
  serialized as a `{ ... }` entry in a list.

Cells are typed automatically: a boolean becomes a switch, a number a spin
button, anything else a text field, so a cell is never plain text.
`columnTypes` overrides that per column with `bool`, `int`, `float`, `str`,
`icon`, or `dropdown`. An `icon` column shows a preview with an "Add icon"
button; the chosen image is copied into `iconDir` and staged with `git add`,
and the cell stores its path. A `dropdown` column renders the table's
`choices` list as a select box and stores the selected value.

`keyEditable` (default `false`) makes each cell's key editable and shows it
inline as `key = value`. `firstValueEditable` (default `false`) makes the first
cell's value editable; with it off, the first cell renders as a `label:` with its
key hidden and is assumed to be the row's name. With both off, the keys collapse
into one header line above the table and each row shows only its values.

An optional `@table-item` comment directly above a row assignment carries
per-row settings and nothing else:

| Key (`@table-item`) | Type | Default | Meaning |
|---------------------|------|---------|---------|
| `label` | string | the row identity | Row heading. |
| `hidden` | boolean | false | Hides the row until the Advanced toggle is on. |
| `visibleWhen.path` | string | none | Another option in the same menu; the row shows only while it satisfies the conditions. |
| `visibleWhen.equals` | literal or list | none | Value the governing option must equal. A list matches any listed value. |
| `visibleWhen.notEquals` | literal | none | Value the governing option must not equal. |

Rows are added and removed with built-in buttons, not `@snippet`: "add" appends a
row scaffolded from `columns`, "remove" deletes the selected row.

### Bespoke widgets

These widgets attach to the relevant option with `widget = "..."`. They render
at the top level of a menu and provide their own editing UI, including add,
remove, and reorder actions where the shape needs them. `keybinds`, `wallpaper`,
`facter`, `docker`, and `grid-configuration` take their schema from directives
or data files. `menu`, `plugins`, `bar`, and `dock` keep a fixed application
shape.

| Widget | Attach to | Shape |
|--------|-----------|-------|
| `keybinds` | a bind mode or list of bind sets | Defaults to `name -> { modifier; keys; dispatcher; args; description; group; subcat; }`. `bindFields`, `bindFieldTypes`, `bindPreview`, `bindSort`, and `bindKeyField` replace that schema. Unknown fields are preserved verbatim. |
| `monitors` | `services.nix-settings-gui.monitors` | An attribute set keyed by output name. Each value carries the generic output keys, grouped under `match`, `color`, `hdr`, `sync`, `render`, `signal`, `reserved`, `hotCorners`, and `background`. The key is the identity and cannot be renamed. See `outputs-contract.md`. The `Identify` button shows each output name centered on its physical monitor for 10 seconds in a transparent, click-through layer-shell surface where available, with a fullscreen window fallback on other compositors. The layout canvas is unchanged. |
| `layout` | any layout string option, e.g. `ojuny.workspaces.defaultLayout` | A dropdown whose value stays a layout name string. Below it, an animated 16x9 monitor preview adds fake windows over time to show how the selected layout tiles them. It covers `tile`, `dwindle`, `scroller`, `monocle`, `deck`, `grid`, `fair`, the vertical variants, `right_tile`, and `center_tile`. |
| `bar-presets` | any bar preset string option, e.g. `ojuny.dux.barPreset` | A dropdown whose value stays a preset name string. Below it, a 16x9 monitor line-art preview shows the selected bar preset: `default`, `taskbar`, `status`, `sidebar-left`, `sidebar-right`, `caelestia`, `goth`, `simple-island`, `simple-bar`, `none`, or `custom` (question mark). |
| `theme` | the scheme option | a scheme name string. Shows a swatch per bundled scheme and writes the short name (`base16-ocean` becomes `ocean`). `polarity` and `wallpaper` stay separate options. |
| `font` | a font family option, e.g. `stylix.fonts.monospace.name` | An inline search list with previews. The shipped catalog contains Nixpkgs font families, including Nerd Fonts; an `Installed only` toggle hides entries that are not installed. Selecting an entry writes the family and the package named by `packageOption`. `monospace = true` filters the list. |
| `icon-theme` | an icon theme option, e.g. `stylix.icons.dark` | An inline search list with live sample icons for installed themes and baked preview sheets for uninstalled themes. An `Installed only` toggle hides entries that are not installed. Selecting an entry writes the theme and the package named by `packageOption`; `variant` filters dark or light entries. |
| `cursor-theme` | `stylix.cursor.name` | An inline search list with decoded cursor previews for installed themes and baked preview sheets for uninstalled themes. An `Installed only` toggle hides entries that are not installed. Selecting an entry writes the theme and the package named by `packageOption`. |
| `wallpaper` | the wallpaper option | a preset name or a path to an image. With `presetSource`, the strip starts with that input's presets; with `presetOption`, it also reads the generated themed set at that path. Images in `wallpaperDir` follow. Added files are copied into `wallpaperDir` and staged with `git add`; preset tiles are not removable. Preset previews show a loading tile until the set resolves, and a failed or empty fetch is reported on the control. An Auto tile appears only when `nullable = true`. |
| `menu` | `dankMenu.menu` | an attribute set keyed by dotted id. Splits the id on `.` and renders a nestable tree; leaves are editable rows. |
| `plugins` | `desktop.ojuny.dux.plugins` | a name-keyed attribute set of `{ enable; src; settings; dir; config; }`. `settings` renders as `raw` unless annotated as a typed submodule. |
| `bar` | `barConfigs` | a name-keyed attribute set with id-keyed `left`/`center`/`right` widget lists plus layout and appearance. |
| `dock` | `dockConfigs` | the same shape as `bar`, in its own control. |
| `users` | `users.users` | a name-keyed attribute set of accounts. Edits `description`, `hashedPassword`, `extraGroups`, `uid`, `shell`, `openssh.authorizedKeys.keys`, and an extra-options field. `wheel` is a separate sudo toggle. The add and remove actions keep at least one normal account with sudo and a password. |
| `facter` | a profile string option, e.g. `ojuny.hardware.profile` | Finds the first `facter.json` in the flake, falling back to `modules/facter.json`, or `reportPath`. Shows the detected model, profile, coverage state, effective GPU layout, GPU source, and whether the profile manages the GPU. `profileCatalog` replaces the builtin profile table. The dropdown writes the normal string assignment. A missing report leaves the dropdown usable with empty detection details. |
| `docker` | a name-keyed container attribute set, e.g. `ojuny.patch.docker.containers` or `virtualisation.oci-containers.containers` | Defaults to `{ image; ports; volumes; environment; autoStart; }`. `imageField`, `portsField`, `volumesField`, `environmentField`, and `autoStartField` replace those names. Add, edit, and remove one container at a time; `environment` is edited as key/value text rows; absent fields stay absent and unknown fields are preserved. |
| `mounts` | a mountpoint-keyed `fileSystems` attribute set, e.g. `fileSystems` or a user-owned subset | The table shows mount location, drive name, drive UUID and options with Edit, Remove and, where applicable, Migrate. The add row lists non-mounted partitions only, with a mount location field, Add mount, Automount all, Add tmpfs and Add bind mount. A modal collects the required owner, driver, subvolume, size or mode choices; Cancel prevents the add. Unpartitioned drives is a selectable tree of internal disks and unformatted partitions with one Modify button. A mountpoint must be absolute, must not be a duplicate, and must not resolve under `/`, `/nix`, `/boot`, `/efi`, `/bin`, `/lib`, `/var`, or `/etc`. |
| `secureboot` | `boot.lanzaboote.enable` | Shows live UEFI state from `bootctl` and `sbctl`, edits the Lanzaboote toggle, and opens a guided setup flow. The flow adds the `lanzaboote` flake input, writes the remaining Lanzaboote options, and runs key setup. Existing keys are kept unless the user explicitly removes them. |
| `security-status` | any placeholder string option, e.g. `ojuny.security.status` | Read-only. Evaluates the current flake target's NixOS configuration and renders a status card with rows for disk encryption, Secure Boot, firewall, SSH, remote desktop listener, automatic upgrades, update checker, audit daemon, and AppArmor. Each row shows a label, a status string, and a state icon. It never changes its assignment literal or emits edits. |
| `server-modules` | `ojuny.servermodules` | Owns repository enable and priority, the duplicate policy, the available module catalogue, the preview tabs and the installed page actions. Reads the manifest at `manifestPath` and calls the `command` as the signed-in user with an argument vector. A missing command shows a warning banner and disables install, ensure, reinstall and remove. |

The `security-status` widget attaches to a harmless placeholder assignment and
is read-only:

```nix
/* @option widget = "security-status"; label = "Security status"; */
ojuny.security.status = "";
```

The assignment's value is only a placeholder: the card evaluates the current
flake target's NixOS configuration instead of parsing the literal. Disk
encryption reports `encrypted (LUKS)` when `boot.initrd.luks.devices` is
non-empty; Secure Boot reports `configured (Lanzaboote)` when
`boot.lanzaboote.enable` is set; firewall, SSH, remote desktop listener,
automatic upgrades, audit daemon, and AppArmor read their matching NixOS
options; and the update checker reports `not available` when
`services.simple-nix-update-gui.enable` is missing. While the evaluation runs
the card shows `Checking...`; a failed evaluation or an unavailable hook shows
an error label. Saving never writes this assignment because the editor always
keeps the original value and yields no edits.

The `server-modules` widget attaches to the complete `ojuny.servermodules`
attribute set:

```nix
/* @option widget = "server-modules"; label = "Server modules"; group = "Modules";
   manifestPath = "/etc/ojuny/server-modules/inputs.json";
   command = "server-modules"; */
ojuny.servermodules = {
  enable = true;
  repositories.ojuny-server-modules.enable = true;
};
```

It stages `enable`, `duplicatePolicy`, `repositories.<name>.enable` and
`repositories.<name>.prio` through the normal save path. Every other leaf in the
attrset is preserved. The configuration region also shows each manifest
repository's input name, declared URL, locked URL, revision and a warning when
the declared and locked URLs differ.

The catalogue region reads `list --json` and filters by name, ID and kind. The
preview region shows the module metadata, dependencies, required repositories,
source repository, revision and page path, followed by page source and rendered
page tabs. A meta-module gets one source tab and one rendered tab per member; a
reusable module requires an instance name.

Install, ensure, reinstall and remove run the CLI immediately. The arguments are
always passed as a vector. The widget shows a CLI error unchanged and reloads
the session after a successful action. Remove is refused while the installed
page has a single enable assignment set to `true`; a page with no single
readable enable assignment uses the confirmed `--force` path. When the command
is missing, the warning banner names the command and the `ojuny-server-modules`
package, and all file actions stay disabled.

A `profileCatalog` file is a JSON object with `profiles`, `gpu_profiles`, and
`vendor_aliases`.Each profile has `vendor`, `pattern`, `profile`, and `state`.
Each GPU profile has `profile`, `owns`, and `variants`, where a variant has
`layout` and an optional `profile`. Each alias has `vendor` and `pattern`. The
builtin catalog is used when the directive is absent or the file cannot be
loaded.

The `users` widget expects the whole `users.users` attribute set, not a single
account. Place the marker above that assignment:

```nix
/* @option widget = "users"; label = "Accounts"; homeManager = true; */
users.users = {
  alice = {
    isNormalUser = true;
    description = "Alice";
    hashedPassword = "$y$...";
    extraGroups = [ "wheel" "video" ];
    shell = pkgs.zsh;
    openssh.authorizedKeys.keys = [ "ssh-ed25519 ..." ];
  };
};

home-manager.users = {
  alice = {
    home.stateVersion = "25.05";
  };
};
```

The widget validates account names, group names, UIDs, shell expressions, and
the administrator invariant. With `homeManager = true` it keeps the
`home-manager.users` keys in sync with the account rows, writes
`home.stateVersion` and any extra home-manager options, and lets home-manager
derive `home.username` and `home.homeDirectory` from the account.

The `secureboot` widget attaches to the generic NixOS option
`boot.lanzaboote.enable`. The assignment is enough on its own:

```nix
/* @option widget = "secureboot"; label = "Secure Boot"; */
boot.lanzaboote.enable = false;
```

No custom namespace and no module declaration are needed. The scanner reads the
assignment as text, so the control appears even before the Lanzaboote flake
input is added. That avoids the chicken-and-egg problem of an option that only
exists after its module is imported.

When setup runs, the flow adds `github:nix-community/lanzaboote` to `flake.nix`,
appends the module import to an existing `imports` list, disables systemd-boot
and GRUB, adds `pkgs.sbctl` to `environment.systemPackages`, and writes
`boot.lanzaboote.pkiBundle`. Existing assignments in the same module body are
edited in place; the write is rejected if the result would not parse. The
generated import assumes `inputs` is in scope, as it is in the dendritic flake
layout this project targets. The attached `boot.lanzaboote.enable` assignment is
written by the normal control edit, so the switch stays the source of truth.

Both bootloaders are disabled only while Lanzaboote is enabled:

```nix
boot.loader.systemd-boot.enable =
  lib.mkIf config.boot.lanzaboote.enable (lib.mkForce false);
boot.loader.grub.enable =
  lib.mkIf config.boot.lanzaboote.enable (lib.mkForce false);
```

The condition reads `boot.lanzaboote.enable` and nothing else. Do not add
`!config.boot.loader.grub.enable` to the systemd-boot condition. Enabling
systemd-boot contributes `boot.loader.grub.enable = lib.mkDefault false;` inside
`lib.mkIf config.boot.loader.systemd-boot.enable`, so a condition that reads
GRUB while defining systemd-boot waits on itself and Nix reports infinite
recursion. With the `mkIf` form above, disabling Lanzaboote restores the
systemd-boot settings from the hardware module; enabling it forces both
bootloaders off.

The steps are derived from live state, so the dialog can be reopened after a
reboot: keys, configuration, rebuild, firmware key reset, enrollment, Secure
Boot enablement, and verification. The flow refuses to offer enrollment unless
`sbctl status` reports `Setup Mode: Enabled`. When the firmware holds a
different key bundle, the first step is a Reboot into firmware action with
instructions for clearing the old keys; enrollment is not available from that
step.

Enrollment defaults to `--microsoft` so Windows and option ROM signatures keep
working. The card warns about BitLocker and Windows detection. Key creation and
enrollment run in the configured terminal; enrollment writes a success marker
only after `sbctl enroll-keys` succeeds, so a failed command does not advance
the flow. The rebuild also runs through the configured terminal command.

The card also has a `Repair Secure Boot keys` action. If the firmware is in
Setup Mode it re-runs enrollment for the current `/var/lib/sbctl` bundle. If it
is not, it shows the firmware instructions and a Reboot to firmware button.

Firmware Secure Boot is read-only from the operating system. The flow offers a
Reboot into firmware action for clearing keys and for enabling Secure Boot; the
user still performs those steps in firmware.

The `menu` provider `apps` is only valid on a top-level entry. A top-level
entry with `provider = "apps"` cannot receive child options because the
provider generates its own dynamic submenu. The applications provider is not
offered on non-top-level entries, and existing invalid combinations are kept
and flagged until they are fixed.

Bar and dock widget lists keep disabled entries (`enabled = false`) instead of
dropping them. They can be re-enabled or removed from the editor. Each widget id
appears once because the convenience options are id-keyed attrsets.

Grid controls use the same editor. With the ojuny widget feature, control
center, dashboard, and weather paths use the Dux Modular Shell catalog and quick
tile grouping. Other configurations use the generic grid: `gridColumns` fixes
the column count, `gridRegistry` lists the ids offered by the picker, and
`gridEnabled` adds an enable switch. Unknown ids and fields are preserved. The
editor supports add, remove, move, resize, and clear all; card sizes and
positions are stored in the card collection.

## 4. Default type mapping

When `@option` has no `widget`, the control is chosen from the option type that
nixd reports:

| Nix option type                | Widget |
|--------------------------------|--------|
| `bool`                         | `switch` |
| integer types                  | `spin` |
| floating point types           | `spin` with `digits` |
| string types                   | `text` |
| enum (`one of "..."`)          | `dropdown` |
| path types                     | `path` |
| package types                  | `package` |
| list of package                | `packages` |
| other list types               | `list` |
| submodule, attrsOf submodule   | `submodule` |
| `nullOr X`                     | X's widget plus an unset toggle |
| freeform attributes, functions | `raw` |

## 5. Choice resolution

`dropdown` and `radio` fill their items in this order:

1. An explicit `choices = [ ... ];` in the `@option` comment.
2. The `one of "a", "b", "c"` clause parsed from the nixd type.
3. The sub-option names, when the option is an `attrsOf` over a set of keys.

If none applies, the control falls back to `text` with `pattern` validation.

## 6. `let` and `with` handling

The scanner unwraps a module body through lambdas, `let ... in`, `with ...;`,
and parentheses before collecting assignments. Comments attach to the next
assignment wherever it sits, including inside a `let` block:

```nix
{ pkgs, ... }:
let
  /* @option label = "Extra packages"; widget = "packages"; */
  extraPackages = [ pkgs.git pkgs.vim ];
in
with pkgs; {
  environment.systemPackages = extraPackages;
}
```

A `with` scope does not change attachment. The comment still binds to the
following assignment:

```nix
with pkgs; {
  /* @option widget = "dropdown"; choices = [ "auto" "manual" ]; */
  programs.example.mode = "auto";
}
```

When a value itself is wrapped in `let ... in` or `with ...;`, the wrapper is
peeled for type detection and preserved on write. Only the inner expression span
is replaced:

```nix
/* @option widget = "list"; */
environment.systemPackages = with pkgs; [ git vim ];
```

Here the editor rewrites `[ git vim ]` and leaves `with pkgs;` intact.

Dynamic attributes (`${...}`) and non-literal paths cannot be addressed, so no
control is generated for them and they are left untouched.

## 7. Multi-system flakes

With flake-parts and the dendritic pattern, shared modules live under
`flake.modules.*` and hosts under `flake.nixosConfigurations.*`. A checkbox
switches between:

- "All settings in the flake": every module and every host configuration.
- "Current system only": one selected host plus the modules it imports.

Menus are filtered by the host's module import graph: a menu shows when one of
the modules its file defines is reachable from the selected host's
configuration, following `imports` transitively. `@menu systems` overrides the
graph when present, and the `hosts/<host>/` directory name is the fallback for
files with no recoverable origin. A menu with no restriction is shared and
shows in both modes. The special system name `"all"` in a `systems` list matches
every host, so `systems = [ "all" ]` keeps a menu available to all systems as if
it were system-specific.

A top-level `imports` list in a `flake.modules.nixos.*` body is detected as a
`nixosModules` control; one in a `flake.modules.homeManager.*` body becomes
`hmModules`. Each lists the flake's available modules of that kind.

## 8. Adding settings

Adding a setting writes both the `@option` block and the assignment at the
chosen path, then reformats the file. For example, choosing
`services.pipewire.jack.enable` with a switch produces:

```nix
/* @option
   widget = "switch";
*/
services.pipewire.jack.enable = true;
```

## 9. Safety guarantee

The GUI never writes free-form text as the primary input. Every value is
serialized from a typed control, then parsed with the lossless Nix parser and
formatted with `nixfmt` before an atomic write. If the result would not parse,
the write is rejected and the file is left unchanged. An unparseable
configuration cannot be produced.

## 10. Worked examples

Single-file configuration:

```nix
/* @menu
   displayname = "System";
   icon = "preferences-system-symbolic";
   order = 10;
*/

{ config, pkgs, ... }:

{
  /* @option widget = "text"; label = "Hostname"; */
  networking.hostName = "myhost";

  /* @option widget = "dropdown"; choices = [ "Europe/Amsterdam" "UTC" ]; */
  time.timeZone = "Europe/Amsterdam";

  /* @option widget = "switch"; */
  nixpkgs.config.allowUnfree = true;
}
```

Dendritic module:

```nix
{ self, inputs, ... }: {

  /* @menu
     displayname = "Audio";
     icon = "audio-card-symbolic";
     order = 40;
     systems = [ "x570" ];
  */

  flake.modules.nixos.audio = { config, pkgs, ... }: {

    /* @option widget = "switch"; label = "Disable PulseAudio"; */
    services.pulseaudio.enable = false;

    /* @option widget = "switch"; group = "PipeWire"; */
    services.pipewire.enable = true;
  };
}
```

## 11. File templates (`@template`)

Files under a `templates/` directory at the flake root become scaffolds in the
"Add file" dialog. A template file is `_`-prefixed so the flake's `import-tree`
filter and the scanner both ignore it, and it starts with a `@template`
comment. The comment is stripped when the file is created; the rest of the file
may begin with a normal `@menu` header.

Placeholders are written `%%name%%` and are replaced by the values typed into
the dialog. Unknown tokens are left untouched. The token name is an identifier
(`[A-Za-z_][A-Za-z0-9_]*`).

```nix
/* @template
   label = "Audio module";
   kind = "nixos";
   filename = "audio.nix";
   output = "modules/nixos";
   placeholders.name.label = "Module name";
   placeholders.name.default = "audio";
   placeholders.title.label = "Menu title";
   placeholders.title.default = "Audio";
*/

/* @menu
   displayname = "%%title%%";
   order = 40;
*/

{ self, inputs, ... }:

{

flake.modules.nixos."%%name%%" = { pkgs, ... }: {

};

}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `label` | string | file name | Entry shown in the Kind dropdown. |
| `kind` | string | `nixos` | `nixos`, `home`, or `raw`. |
| `filename` | string | `<stem>.nix` | Default new-file name. |
| `output` | string | `modules/<kind>` | Default directory, relative to the flake root. |
| `placeholders.<name>.label` | string | the name | Field label in the dialog. |
| `placeholders.<name>.default` | string | empty | Prefilled field value. |
| `placeholders.<name>.hint` | string | empty | Placeholder text shown when the field is empty. |

Placeholder order follows the order the fields first appear in the comment.

## 12. Insert snippets (`@snippet` and `@insert`)

A snippet is a reusable fragment offered as an "Add" button in a menu. A
`@snippet` comment at the top of a file defines the fragment; an `@insert`
comment inside the module body marks where its button appears.

```nix
/* @menu displayname = "Keybinds"; */

/* @snippet
   name = "keybind";
   label = "Add keybind";
   snippet = ''
     # @option widget = "text"; label = "Action";
     keybinds."%%keys%%" = "%%action%%";
   '';
   placeholders.keys.label = "Keys";
   placeholders.action.label = "Action";
   placeholders.action.default = "spawn";
*/

{ config, ... }:

{
  /* @insert
     name = "keybind";
     group = "Keybinds";
     order = 10;
  */
}
```

| Key (`@snippet`) | Type | Default | Meaning |
|------------------|------|---------|---------|
| `name` | string | required | Identifier an `@insert` refers to. |
| `label` | string | the name | Text of the "Add" button. |
| `snippet` | string | required | The fragment to insert. `body` is accepted as a fallback. |
| `placeholders.<name>.label` | string | the name | Field label in the fill-in dialog. |
| `placeholders.<name>.default` | string | empty | Prefilled field value. |
| `placeholders.<name>.hint` | string | empty | Placeholder text shown when the field is empty. |

| Key (`@insert`) | Type | Default | Meaning |
|-----------------|------|---------|---------|
| `name` | string | required | The `@snippet` this button inserts. |
| `label` | string | the snippet's label | Overrides the button text. |
| `group` | string | inferred | Places the button at the end of this group. |
| `order` | integer | 1000 | Sort key among the buttons in the same group. |

Placeholders are written `%%name%%` in the snippet body, the same notation as
`@template`, and are replaced with the values typed into the dialog. Adding
always opens the dialog, even when the snippet has no placeholders.

The fragment is inserted at the marker's line start, so the marker shifts one
line down each time and the snippet always lands directly above it. The inserted
text keeps its own `@option` comments, so the new control appears immediately.
Because comment bodies are lexed as ordinary comments, a multi-line `@snippet`
body annotates its lines with `#` line comments rather than a `/* */` block,
which would close the enclosing comment early. `@insert` belongs directly above
the assignments it introduces, and `nixfmt` rewrites both markers to `#` lines
on write; the scanner reads either form.



## 13. Descriptor sidecar

An `@option` comment only works when a literal assignment sits below it. Values
inside a freeform attribute set, such as `dux.settings` or `dux.barConfigs`,
have no assignment the scanner can annotate. A descriptor sidecar describes
those settings instead:

```
nix-settings-gui --descriptors ./dux-descriptors.json
```

or set `NSG_DESCRIPTORS` to the same path. Each entry carries a full option
path, a widget, and any of the usual label, description, group, order, choices,
bounds, tier, and `applyCommand` directives. See
`docs/descriptor-schema.md` for the JSON shape, validation rules, and merge
precedence.

Prefer a descriptor when the consuming file is generated, when the value is
freeform rather than a declared Nix option, or when one file should describe
settings spread across several files. Prefer `@option` when you own the file
and the assignment is a real option path: an annotation always wins over a
descriptor.
