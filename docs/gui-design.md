# GUI design

nix-settings-gui is a GTK4 / libadwaita application, written in Rust, that
renders a Nix configuration as a settings UI. The comment DSL is defined in
`comment-syntax.md`; this document covers the window, its regions, its state
model, and the flows that act on files.

The stack reuses `nix-regedit`'s engine: the `rnix` scanner and record model,
the `nixd` JSON-RPC client, and the span-patch plus `nixfmt` write path.

The normal window exists once per user session. A second normal launch raises
it and applies its `--page` value. `--remote <path>` opens a remote window for
that canonical path: launching the same path again raises its window and
applies `--page` and `--view`, while a different path creates another window.
Each window has its own message pump, and remote windows do not write the
normal `flake_path` or recents.

## 1. Window layout

```
+----------------------------------------------------------------------+
| title            [ search .................. ] [system only] [adv] [x]|
+-------------------+--------------------------------------------------+
| Menu list         | Content                                          |
|  Category A       |   menu header (displayname, description)         |
|    Menu 1         |   group heading                                  |
|    Menu 2         |     [widget] label            value              |
|  Category B       |     ...                                          |
|    Menu 3         |   [ Advanced ]                                   |
|                   |   [ + Add option ]                               |
+-------------------+--------------------------------------------------+
| [Configure] [Add file]                        [Save] [Save & rebuild]|
+----------------------------------------------------------------------+
```

The default layout uses the paned region shown above. Section 1.5 describes the
alternate category view, which replaces that region with a tile grid and keeps
the header and bottom bars.

### 1.1 Top bar

- Title: the flake name or config path.
- Search entry: searches option paths and labels across every file, not just
  the current menu. Selecting a result switches the left selection to that
  menu and scrolls to and highlights the option.
- "Current system only" checkbox: filters menus and options to the detected
  system (see section 6).
- Advanced toggle: reveals `hidden` menus and `hidden`/`advanced` controls.
- Close button: closes the window, which triggers the unsaved-changes prompt.

### 1.2 Left pane: menu list

- One entry per `.nix` file that the scanner accepts.
- Entries are grouped under `@menu category` headings and sorted by
  `@menu order`, then by name.
- `@menu hidden = true` entries show only when the advanced toggle is on.
- Home-manager modules for a host are all included; which category and menu
  they appear under is decided by their own `@menu category` and
  `displayname` comments, so the DSL, not the GUI, controls placement.
- Selecting an entry drives the content pane. Selection is preserved across
  reloads when the file still exists.

### 1.3 Right pane: content

- Header from the selected file's `@menu` (`displayname`, `description`).
- Controls grouped by `@option group` and sorted by `order`; ungrouped
  controls come first.
- Group order: groups with an explicit `groupOrder` come first ordered by value,
  then the remaining groups in order of first source appearance. Within a group,
  controls with an explicit `order` come first ordered by value, and the rest
  keep declaration order. The same rule applies inside a submodule.
- Control layout is vertical by default: the label sits above the widget,
  left-aligned, and the widget fills the width underneath. A control
  stays inline (label left, widget right) only for `switch`, `spin`, and
  `dropdown` whose longest choice is under 24 characters. `slider` is vertical.
  Width-hungry widgets (`text`, `multiline`, `path`, `package`, `packages`,
  `list`, module lists, `submodule`, `horizontal-submodule`, tables, and `raw`)
  are full-width.
- Helper text is collapsed behind an information icon below the widget body.
  Activating the icon reveals the nixd or comment description and the
  "imported from <origin>" footer. The icon is hidden when both are absent. A
  submodule shows its own label above the group and its own collapsed details
  row below it, with each nested level indented 12px (capped at four levels).
- A `horizontal-submodule` lays its labelled children out in a homogeneous
  `FlowBox` that wraps to an equal grid, capped by `maxColumns`; each child's
  description uses the same collapsed details row.
- `expand_details_by_default` in the config file opens every details row
  initially. The "Expand setting details" preference toggles it at runtime. A
  collapsed details row is hidden entirely, so it takes no vertical space.
- Tables (`table-attrset`, `table-list`) render one row per set, one cell per
  `columns` entry, typed by value (switch/spin/text), with built-in add and
  remove. Cells stay vertically centered, so a switch keeps its normal height
  in a row made tall by an icon preview. An `icon` column shows a preview and an
  "Add icon" button that copies the image into `iconDir` and stages it with git.
  A `@table-item` comment above a row sets its `label`, `hidden`, and
  `visibleWhen`.
- `advanced` controls collapse into an "Advanced" section; `hidden` controls
  render only while the Advanced toggle is on, including inside submodules.
- A control with `visibleWhen` renders only while another option in the same
  menu satisfies the condition, re-evaluated live as values change. Hidden
  controls are not written on save.
- A `wallpaper` control shows a loading tile while its preset set is fetched
  and reports a failed or empty fetch on the control instead of leaving an
  unexplained placeholder tile.
- Each control shows its label, a collapsed details toggle for helper text, and
  an unsaved indicator when its staged value differs from the file.
- Controls that resolve to another module (a merged import) include an
  "imported from <origin>" line in their details, and edits are applied at the
  origin file.
- A per-option action resets the control to the nixd default.
- The "Add option" button sits below the controls.
- Each `@insert` marker renders an "Add <label>" button at the end of its group
  (or at the end of the menu when it has no group). Pressing it opens a dialog
  for the snippet's `%%placeholder%%` values, then inserts the fragment directly
  above the marker.

### 1.4 Flake Inputs page and nixpkgs card

The "Flake Inputs" sidebar entry opens a page listing the flake's top-level
inputs. Each row shows the input name, its `@input description` or URL, and
edit and delete buttons. A missing declared input produces a banner, an
"Add N missing input(s)" action, and a warning icon in the sidebar and the
categories grid chrome. The warning icon names the missing inputs in its
tooltip and opens this page when clicked.

The exact `nixpkgs` input is not part of that list. A `PreferencesGroup` card at
the top shows its source URL and the revision pinned in `flake.lock`, with a
Configure action, or an "Add nixpkgs" action when it is absent. The dialog's
first control is a "Flake location" dropdown listing NixOS channel, registry
(indirect), GitHub, GitLab, SourceHut, Git, Mercurial, Path, Tarball, and File.
Changing it rebuilds the field grid for that type and updates a live URL
preview. Owner, repository, ref, host, directory, and registry id are free-text
fields with an `EntryCompletion` dropdown; scannable fields also carry an
explicit scan button. Commit fields are an editable commit picker instead of a
free-text hash: the picker shows the current value, lists the commits returned
by `Scan commits` with each commit's SHA and date, and still accepts a typed
hash. Scans never start on focus or typing, and a scan with blank prerequisites
reports the missing field inline.
Channel selection uses a dropdown of discovered `nixos-*` branches; hosted types
expose owner, repository, ref, optional commit, host, directory, and git fetch
switches; path adds a folder chooser; tarball and file add a NAR hash field.

`Check for updates` reports progress for each input, offers a Cancel action, and
stops an input that exceeds its timeout. A failed or timed-out input shows its
error inline on that input's row instead of leaving the spinner running.
Progress for one input updates that row in place; the page is rebuilt when the
check finishes or an input is updated, and the rebuilt page keeps its scroll
position. The saved value is restored after the new adjustment has an upper
bound.

### 1.5 Category view

`view_mode` in the config file, or `--view categories` on the command line,
replaces the menu list and content pane with a tile grid. The default is
`list`. The flag overrides the config for that launch, including a second
launch that raises the open window.

- Home shows one tile per `@menu category`, with the category string verbatim,
  then Flake Inputs, then Nix Settings GUI.
- Opening a category shows its pages as tiles. All pages shows every visible
  page plus the two built-ins, without category tiles.
- A single click selects a tile. Arrow keys move the selection. Enter or a
  double click opens it.
- Back returns to the previous grid, Top returns Home, and All pages opens the
  flat grid. The title beside those buttons names the level.
- A category has no file and no `@menu icon`, so the home grid resolves one
  from a keyword catalog in `src/widgets/category_icon.rs`, then from the most
  common page icon in that category, then `emblem-system-symbolic`. Page
  tiles keep using `@menu icon`.
- The application wraps the selected icon theme in `ojuny-icon-fallback`, whose
  `index.theme` inherits the selected theme, then Adwaita and hicolor. The
  wrapper lives in `$XDG_CACHE_HOME/nix-settings-gui/icons` and is installed at
  startup by `src/icon_fallback.rs`. This keeps symbolic icons visible under
  themes that lack them, such as Tela. `emblem-system-symbolic` is the final
  fallback because Adwaita does not provide `preferences-system-symbolic`.
- The search box filters tiles at the home and page-grid levels and keeps the
  existing control filter inside a page. Advanced and System only filter the
  tiles the same way they filter the menu list.
- The Nix Settings GUI tile opens an inline page with the Configure form and
  the runtime preference switches.
- The Configure form's GUI style control selects List or Categories and writes
  `view_mode`. Changing it takes effect the next time the application starts.

## 2. Bottom bar

- Configure: opens the settings submenu (section 7).
- Add file: opens the new-file dialog (section 9).
- Save: writes all staged edits (section 5).
- Save & rebuild: saves, then spawns the rebuild (section 8). When declared
  inputs are missing, it shows a warning dialog and opens Flake Inputs instead
  of saving or rebuilding.
- Save & pre-build: the remote-mode version of the same action. It replaces
  Save & rebuild in a remote window and runs `nixos-rebuild build --flake`
  without activating the system.
- Git sync: pulls, offers a commit message when the tree is dirty, then commits
  and pushes (section 5).
- A spinner shows while a save or rebuild runs. A second spinner shows while an
  option's apply command runs, so the two never share one indicator.
- The status line names the option that is being applied and reports whether
  the command succeeded.

## 3. Global search

Search matches option paths (`services.pipewire.enable`), `@option` labels, and
descriptions. Results list the menu and option; activating one navigates to it.
Search respects the "current system only" filter.

## 4. Option metadata

Types, descriptions, defaults, and enum choices come from `nixd`, queried over
LSP for the active target. When nixd returns nothing for an option, the app
falls back to `nix eval --json` against `src/nix/options-to-json.nix`, which
enumerates the option set for NixOS, home-manager, flake-parts `debug.options`,
and home-manager nested in NixOS. nixd is always tried first.

The valid option keys used by add-autocomplete come from the same source.

## 5. State and saving

- Edits are staged in memory. Each control tracks original, current, and dirty
  state.
- Save is batched and all-or-nothing: serialize every dirty control, collect
  per-file span patches, parse-check each file with `rnix`, format with
  `nixfmt`, then write each file atomically. If any file fails to parse, no
  file is written and an error is shown.
- Unsaved-changes protection: closing with staged edits prompts to save,
  discard, or cancel; a manual reload re-reads files from disk; an explicit
  discard drops all staged edits.
- Options under `/nix/store` are never writable; edits are refused for them.
- Dynamic attribute paths and non-literal keys are not addressable and produce
  no control.
- An optional diff preview shows the pending changes before writing.
- An option that carries an `applyCommand` runs that command as soon as its
  value changes, without saving. Changes are collected for a moment first, so a
  slider drag sends one command with the value it ended on, and only one
  command runs at a time. The file is not written, so the change lasts until
  the next rebuild.
- With `auto_git_sync` enabled, Save also syncs git after the write. The app
  fetches and compares the current branch with its upstream. A branch that is
  behind, diverged, has no upstream, or cannot be fetched is reported and left
  uncommitted. Otherwise the commit message dialog opens and a normal push
  follows. The commit stays interactive; only the separate Git sync button is
  skipped.
- Opening a flake with `auto_git_sync` enabled pulls with `--ff-only` before
  the scan. A failed pull is reported and the scan still runs.

## 6. Current system detection

The "current system only" mode selects the flake's host whose name and
configuration match the running machine. Detection compares the live hostname
against the flake's `nixosConfigurations.<host>`, and matches the live
configuration where it can be read. When no host matches, the app falls back to
showing shared modules and asks the user to pick a host. In "all settings"
mode, every module and every host configuration is shown.

In "current system only" mode, menus are filtered by the host's module import
graph: a menu shows when a module its file defines is reachable from the host's
configuration by following `imports` transitively. `@menu systems` overrides
the graph, and the `hosts/<host>/` directory name is the fallback when no origin
can be resolved. The special name `"all"` in a `systems` list matches every host.

Bespoke controls (`keybinds`, `monitors`, `layout`, `bar-presets`, `theme`,
`wallpaper`, `font`, `icon-theme`, `cursor-theme`, `menu`, `plugins`, `bar`,
`dock`, `users`, `facter`, `docker`, `secureboot`, `security-status`, `mounts`)
render a configuration-specific UI for a single option, with their own add,
remove, and reorder actions. The `security-status` card is read-only. The generic
controls (`keybinds`, `wallpaper`, `facter`, `docker`, and
`grid-configuration`) take their schema from flat `@option` directives or from
data files. `bar`, `dock`, `menu`, `plugins`, and the Dux grid profiles stay
under the `ojuny-widgets` feature and keep hard-coded shapes. The style choosers share one inline search list and preview
pane, modelled on the palette control; each has an `Installed only` toggle.
Installed entries preview live, while catalog entries that are not installed
use embedded preview sheets. Selecting a
catalog entry stages the name and the package option named by `packageOption`. The
`plugins` control also reads a newly added plugin's settings QML from the DMS
registry and renders its declarative `ToggleSetting`, `StringSetting`,
`SliderSetting`, `SelectionSetting`, `ColorSetting`, and list controls.
Defaults are shown without being written until changed; plugins with custom QML
keep their existing configuration fields.

The monitors canvas shows each monitor's name inside its rectangle and has an
`Identify` action that opens a transparent, click-through layer-shell surface on
each physical monitor showing that monitor's name centered for 10 seconds, with
a fullscreen window fallback on compositors without layer-shell support. The
internal layout canvas is untouched. The generic `layout` control stays a
dropdown and adds an animated 16x9 monitor preview that keeps adding fake
windows to demonstrate the selected layout. The generic `bar-presets` control
stays a dropdown and adds a 16x9 line-art monitor preview for every bar preset,
with a question mark for `custom`.

The `users` control edits the whole `users.users` set as one expander per
account. It shows description, password hash, extra groups, UID, shell, SSH
authorized keys, and an extra-options editor. `wheel` is a
separate sudo switch. "Change password" prompts for a new password and fills
`hashedPassword` with a locally generated yescrypt hash. The remove button is
disabled whenever removing that account would leave no normal user with sudo
and a configured password; saving is rejected for the same reason. Account
names, group names, UIDs, and shell expressions are validated before saving.
With
`homeManager = true` on the option, each expander also shows
`home.stateVersion` and an extra home-manager options field, and the sibling
`home-manager.users` block follows account renames, additions, and removals.

The `secureboot` control shows a status card, an enable switch, a "Set up
Secure Boot" action, and a "Repair Secure Boot keys" action. The card reads
`bootctl status`, `sbctl status`, and `sbctl verify` on a worker thread and
caches the result until Refresh or the next setup action. Rows cover firmware
mode, Secure Boot, setup mode, the key bundle, enrollment, vendor keys, the boot
loader, ESP free space, Windows, and BitLocker. Warnings appear when Windows is
present without Microsoft keys, when BitLocker is detected, or when the
configured state and the live state disagree.

The `security-status` control is a read-only status card titled from the option
label (falling back to `Security status`). It evaluates the selected host's
NixOS configuration through the `security-status-to-json.nix` extractor on a
worker thread and shows one row per security topic: disk encryption, Secure
Boot, firewall, SSH, remote desktop listener, automatic upgrades, update
checker, audit daemon, and AppArmor. Each row shows its label, its evaluated
status string, and a state icon (`emblem-ok-symbolic`, `dialog-warning-symbolic`,
or `dialog-information-symbolic`). While evaluation runs the card shows
`Checking...`; an evaluation failure or unavailable hook shows an error label.
The editor never changes its placeholder assignment and emits no edits.

The setup dialog is stage-driven rather than a fixed sequence. It derives the
next step from live state: keys, configuration, rebuild, clearing the firmware
keys, enrollment, enabling Secure Boot, verification, and done. Enrollment is
never offered unless the firmware reports Setup Mode. If the firmware is in
user mode with a different key bundle, the only action is a Reboot into
firmware step with instructions for resetting to Setup Mode. After enrollment,
the flow records the enrolled bundle and changes to a Reboot into firmware step
for enabling Secure Boot, so it never tells the user to reset the keys it just
enrolled. The keys stage keeps an existing `/var/lib/sbctl` bundle, offers
migration from `/etc/secureboot`, and refuses to generate keys while a bundle
exists.

The Repair Secure Boot keys action follows the same rule. In Setup Mode it
re-enrolls the current bundle. Otherwise it shows the firmware reset
instructions and a Reboot to firmware button. Key creation and enrollment run
in the configured terminal; enrollment writes the success marker only after
`sbctl enroll-keys` succeeds. The rebuild also uses the configured terminal.

Writing the configuration is a direct edit, like Add file or Flake Inputs, not a
staged control edit. It adds the Lanzaboote input to `flake.nix`, merges into an
existing `imports` list and `environment.systemPackages` list, replaces existing
`boot.loader.*` and `boot.lanzaboote.*` assignments in place, and inserts the
rest after the attached option. The result is parse-checked and formatted by
`edit.rs` before anything is written. Privileged steps run through the
configured terminal command, so the app never sees the sudo password.

The `mounts` control edits a mountpoint-keyed `fileSystems` attribute set. The
table shows mount location, drive name, drive UUID and options, with Edit and
Remove, plus Migrate when the target is non-empty and user-owned. The add row
lists non-mounted partitions only, with a mount location field, Add mount and
Automount all. Add tmpfs and Add bind mount open the same modal. A modal is
required when the filesystem needs an owner mapping, a driver, a subvolume, a
size or a mode; Cancel prevents the row from being added, so a drive is never
written with incomplete settings. The owner mapping uses three readable
dropdowns for the owner, the group and everyone else. Unpartitioned drives
renders a selectable tree of internal disks and unformatted partitions with one
Modify button: a disk opens `cfdisk` through the configured terminal, a
partition opens the filesystem chooser. A partition that already has a
filesystem is refused before the formatter runs. A save rewrites the whole
literal, keeps fields the control does not model, and refuses a row whose
mountpoint is relative, a duplicate, or resolves under `/`, `/nix`, `/boot`,
`/efi`, `/bin`, `/lib`, `/var` or `/etc`.

Bar and dock editors load disabled entries and show an enable switch on each
row. Bar sections support moving a widget between left, center, and right by
drag or by the row's right-click menu; moving into or out of the string-list
center section rebuilds the row with the correct representation. Section
overflow fields (`leftOverflowMode`, `leftOverflowPosition`, and the equivalent
center/right fields) render under their section instead of in the generic
settings tail. Added widgets use `@widget-preset` metadata when present,
otherwise a generic entry is created.

Grid controls (`grid-configuration`) render a card canvas plus a side details
pane. Cards can be added through a searchable picker, dragged, resized, enabled,
and edited field by field. With the `ojuny-widgets` feature, weather, dashboard,
and control center paths use the DMS catalog, default sizes, and quick-tile
grouping. The control center profile also reads and writes the per-tile `page`
field and shows Prev, Next, Add page and Page N of M controls; each page packs
its own col/row space. Without the feature, the generic profile reads
`gridRegistry` for the picker, defaults every unknown id to 1x1, and leaves
unknown fields intact. `gridEnabled` adds an enable switch for generic grids.
"Reset sizes", "Reset card size", and "Clear all" are available in both modes.
The number of grid columns remains fixed by the `gridColumns` directive; column
and row counts are not stored inside the card collection.

## 7. Settings submenu

Stored in `~/.config/nix-settings-gui/config.json`:

| Key                | Meaning |
|--------------------|---------|
| `flake_path`       | Path to the flake or config directory to open. |
| `terminal_command` | Terminal prefix used to spawn the rebuild. |
| `rebuild_command`  | Command run inside the terminal to rebuild. The default is `ojuny rebuild`. |
| `environment_reload_command` | Command the rebuild wrapper runs after a successful activation, before any terminal hold. |
| `expand_details_by_default` | Open setting descriptions and import origins initially. |
| `live_apply`       | Run each option's `applyCommand` as soon as it changes. |
| `auto_git_sync`    | Pull on open; offer a commit and push after Save. |
| `view_mode`        | `list` or `categories` presentation. Defaults to `list`. A change applies on the next start. |

The runtime preferences `live_apply`, `expand_details_by_default`, and
`auto_git_sync` are toggled from the menu popover and saved here. The
environment reload command is edited in the Configure form.

The app runs `terminal_command` with `rebuild_command`. If `terminal_command`
contains a `{cmd}` placeholder it is replaced; otherwise the rebuild command is
appended. Privilege escalation is entirely the user's choice, expressed in
these two commands.

Example (the maintainer's own setup):

- `terminal_command = "ghostty -e zsh -c '{cmd}'"`
- `rebuild_command = "ojuny rebuild"`
- `environment_reload_command = "dms kill && mmsg dispatch spawn_shell,dms run"`

Recent flake paths are also persisted here for the open flow.

## 8. Rebuild flow

Save & rebuild first checks that every declared flake input exists in
`flake.nix`. If any are missing, it shows a warning dialog naming them and opens
the Flake Inputs page without saving or rebuilding. Otherwise it performs a full
batched save. On success it spawns the configured terminal running the rebuild
command, with the working directory set to the flake root. The app does not wait
for the terminal to exit and does not manage privileges. If the save fails, the
rebuild is not run.

In a remote window, Save & pre-build follows the same input check and save
order, then runs `nixos-rebuild build --flake <path>#<host>` in the configured
terminal. The selected host is used when one is chosen. It never activates,
runs the environment reload command, or shows the reload splash.

## 9. Add-file flow

The Add file dialog picks:

- Kind: raw function, NixOS module, or home-manager module.
- Filename and target directory.

The app writes a template with a generated `@menu` header and the correct
function signature for the kind. For a plain (non-flake-parts) flake it writes
the file and then shows a reminder that the module must be added to the flake's
imports list; it does not edit the imports automatically. Dendritic
`import-tree` flakes need no import edit.

## 10. Add-option flow

The Add option button opens a picker with autocomplete restricted to valid
option paths from section 4. After a path is chosen, the user picks a widget and
an initial value. The app writes the `@option` block and the assignment into the
chosen target file, then reformats. Under "all settings" mode the user chooses
which file or module the option is added to.

## 11. Discovery rules

- Skip `flake.nix`, files whose name starts with `_`, and hidden directories.
- A file without an `@menu` header is not listed as a menu.
- Files that fail to parse are listed with an error and skipped.

## 12. Keyboard shortcuts

| Shortcut | Action |
|----------|--------|
| Ctrl+S   | Save |
| Ctrl+Shift+S | Save & rebuild, or Save & pre-build in a remote window |
| Ctrl+F   | Focus search |
| Ctrl+R   | Reload from disk |
| Esc      | Close (with unsaved prompt) |
| Ctrl+Q   | Quit |

## 13. Error handling

- Parse, eval, nixd, and write failures appear in a status area at the bottom
  of the content pane.
- A failed rebuild does not affect saved files; its output is in the spawned
  terminal.
- nixd is optional: without it, controls fall back to eval-provided types and
  descriptions, and options without type data render as `raw`.
