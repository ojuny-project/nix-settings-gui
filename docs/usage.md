# Usage

nix-settings-gui turns a Nix configuration into a settings window. It reads the
`@menu` and `@option` comments described in `comment-syntax.md`, renders one
control per option, and writes your changes back into the same files. The window
itself is described in `gui-design.md`.

## 1. Opening a configuration

Start the app from a terminal or a desktop launcher. The default configuration
lives in `~/.config/nix-settings-gui/config.json` (see `gui-design.md`, section
7). On first start, pick a flake or a config directory with the flake selector
at the top of the window. The app scans the directory tree, skipping
`flake.nix`, files whose name starts with `_`, and hidden directories.

Recent paths are remembered, so the selector offers them again next time.

The normal window is single-instance. A second normal launch raises it and
applies its `--page` value. `--page` matches visible menus and the built-in
`Flake Inputs` page; a pattern that matches neither keeps the open page, or
opens `Flake Inputs` when no menu is open.

`--remote <path>` opens `<path>` in a remote window. Each remote path has one
window, so a second launch for the same path raises it and applies `--page` and
`--view`, while another path opens another window. Remote windows open the given
path directly and do not change the persisted normal `flake_path` or recents.

With `auto_git_sync` enabled, opening a flake pulls its branch with `--ff-only`
first. A failed pull is shown as an error and the scan still runs on the local
files.

## 2. Reading the window

- The left pane lists every menu the scanner found, grouped by `@menu category`
  and sorted by `order`.
- The right pane shows the selected menu: its header, the grouped controls, and
  an Advanced section for controls marked `advanced`. A control marked `hidden`
  appears only while the Advanced toggle is on.
- A control shows its label, its helper text, and an indicator when its staged
  value differs from the file.
- The search box filters the menu list and the visible controls. The "system
  only" checkbox narrows everything to the selected host.

With `view_mode = "categories"` in the config file, or `--view categories` on
the command line, the left list and content pane are replaced by a category
grid. The home grid lists one tile per category, then Flake Inputs and Nix
Settings GUI. A single click selects a tile, arrow keys move the selection, and
Enter or a double click opens it. Back, Top, and All pages sit above the grid.
The All pages view lists every page and both built-ins without categories.

## 3. Flake inputs and nixpkgs

The "Flake Inputs" entry in the left pane edits the flake's `inputs` set. It
supports both `inputs = { ... };` and dotted declarations such as
`inputs.nixpkgs.url = ...;`.

The nixpkgs input appears in a separate card above the other inputs and is not
listed again below. Configure selects a NixOS channel (`nixos-unstable`, the
release branches, and their `-small` variants), a registry entry, or any flake
location type: GitHub, GitLab, SourceHut, Git, Mercurial, Path, Tarball, or
File. The fields for the selected type are generated automatically, and the URL
preview updates as you edit. Saving preserves the input's description and
follows.

Fields that can be discovered from a remote forge have a scan button. Scans do
not run automatically; press the button and it fails inline when the fields it
needs are empty. Scanning users needs a search term, repositories need an
owner, refs need an owner and repository, and commits need a ref. Channel
discovery uses `git ls-remote` against `NixOS/nixpkgs`; forge scans use the
GitHub or GitLab API through `curl`, optionally with `GITHUB_TOKEN` or
`GITLAB_TOKEN`. Results fill the field's dropdown. The nixpkgs card also shows
the revision pinned in `flake.lock`; changing the URL does not rewrite the lock
file.

**Check for updates** reports progress for each input and can be cancelled. An
input that stops responding is stopped at its timeout, and a failed or
timed-out input shows the error inline on its row.

## 4. Changing a value

Each control type maps to one widget:

| Widget      | Nix value written |
|-------------|-------------------|
| `switch`    | `true` / `false` |
| `dropdown`  | one of the `choices` |
| `spin`      | an integer |
| `slider`    | a number |
| `text`      | a quoted string |
| `multiline` | an indented string |
| `path`      | a path literal |
| `package`   | a package expression |
| `list`      | a list |
| `color`     | a `#rrggbb` string |
| `font`      | a font family string plus its package |
| `icon-theme` | an icon theme string plus its package |
| `cursor-theme` | a cursor theme string plus its package |
| `submodule` | a nested attribute set |
| `facter` | the hardware profile string |
| `docker` | a container-name-keyed attribute set |
| `raw`       | verbatim text |

Edits are staged in memory and are not written until you save.

## 5. Saving

- **Save** serializes every dirty control, patches the affected files, checks
  each result with `rnix`, formats with `nixfmt`, and writes atomically. If any
  file fails to parse, nothing is written and an error is shown.
- **Save & rebuild** checks declared flake inputs first. If an input is missing,
  it shows a warning and opens Flake Inputs instead of saving or rebuilding.
  Otherwise it saves first, then runs the configured rebuild command in a
  terminal. If the save fails, the rebuild does not run.
- In a remote window the same action is **Save & pre-build**. It performs the
  same input check and save, then runs
  `nixos-rebuild build --flake <path>#<host>` in a terminal. The selected host
  is used when one is chosen. Pre-build does not activate, reload the
  environment, or show the reload splash.
- With `auto_git_sync` enabled, a successful **Save** or **Save & rebuild**
  also syncs git. The app fetches and checks the current branch against its
  upstream. If the branch is behind, diverged, has no upstream, or the fetch
  fails, the save stays on disk, the commit is skipped, and the reason is
  shown. Otherwise the commit message dialog opens and the commit is pushed
  normally.
- The **Git sync** button runs the same pull, commit, and push flow on demand,
  regardless of `auto_git_sync`.
- Files under `/nix/store` are never writable, and their controls refuse edits.

## 6. Adding a file

**Add file** writes a new module with a generated `@menu` header. Choose a
template kind (raw function, NixOS module, or home-manager module), a filename,
and a target directory. For a plain flake the app reminds you to add the module
to the flake's imports; dendritic `import-tree` flakes need no import edit.

The Kind dropdown also lists the templates found in the flake's `templates/`
directory. These are `_`-prefixed files with a `@template` header (see
`comment-syntax.md`, section 11). Selecting one prefills the filename and
directory and adds a form field for each placeholder. On create, the
placeholders are substituted and the result is written to the chosen path.

## 7. Adding an option

**Add option** on a menu opens a picker of known option paths, with autocomplete.
After choosing a path, pick a widget and an initial value. The app writes the
`@option` block and the assignment into the target file and reformats it.

## 8. Settings

**Configure** edits the config file: the flake path, the terminal command, the
rebuild command, and the environment reload command. When no flake path is
configured, the GUI reads `/etc/ojuny/flake-path`, the projection of Ojuny's
`ojuny.repoPath` option. The rebuild runs `terminal_command` with
`rebuild_command`; a `{cmd}` placeholder is replaced, otherwise the rebuild
command is appended. The default rebuild command is `ojuny rebuild`, which
runs the environment reload command after a successful activation, before any
terminal hold. Privilege escalation is expressed entirely in those commands.

The menu popover also holds the runtime preferences: apply changes immediately,
expand setting details, and sync git on open and save.

## 9. When nixd is missing

`nixd` provides option types, descriptions, defaults, and enum choices. Without
it, the app falls back to `nix eval --json` via `src/nix/options-to-json.nix`,
and options with no type data render as `raw`.

## 10. Options that do not appear

Options are discovered from the module system's option tree, not from `@option`
comments alone. An option declared inside `lib.mkMerge`, a list of attribute
sets, or another config-level expression may not be enumerated, so its control
can be missing or untyped. The `@option` annotation has the same restriction: the
scanner does not descend into a list of attribute sets, so an annotation inside
`lib.mkMerge`, a list literal, `map`, `forEach` or `lib.optionalAttrs` is
dropped. `lib.mkIf` bodies are not descended into either, so keep annotated
assignments in a plain set. Change the module shape instead. The recommended module structure
is described in `architecture.md`, section 4, "Option discovery and module
shape", with examples in `comment-syntax.md`, section 2, "Options must exist in
the option tree", and section "Annotated assignments must not be nested inside
lists".
