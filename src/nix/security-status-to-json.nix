# Emits the evaluated security status rows for a NixOS target as a JSON array.
# Each row has the shape { key, label, status, state } where state is one of
# "ok", "warn", "neutral" or "unknown".
#
# Arguments:
#   flakePath : absolute path (string) to the flake root.
#   target    : "nixos:<host>" or "hm:<host>:<user>". For nested home-manager
#               targets the host's NixOS configuration is evaluated when it is
#               available. Other targets return a clear error.
{flakePath, target ? ""}: let
  root = builtins.getFlake flakePath;

  safe = default: e: let
    r = builtins.tryEval e;
  in
    if r.success then r.value else default;

  split = s: builtins.filter builtins.isString (builtins.split ":" s);
  parts = split target;
  at = i: builtins.elemAt (parts ++ ["" "" "" ""]) i;
  kind = at 0;
  host = at 1;

  supported = kind == "nixos" || kind == "hm";
  config =
    if !supported || host == ""
    then throw "security-status: unsupported target '${target}'; expected nixos:<host> or hm:<host>:<user>"
    else let
      resolved = safe null (root.nixosConfigurations.${host}.config or null);
    in
      if resolved == null || !builtins.isAttrs resolved
      then throw "security-status: no NixOS configuration for '${host}' in target '${target}'"
      else resolved;

  segments = path: builtins.filter builtins.isString (builtins.split "\\." path);
  readPath = value: name:
    if value != null && builtins.isAttrs value && value ? ${name}
    then value.${name}
    else null;
  lookup = path: safe null (builtins.foldl' readPath config (segments path));
  flag = path: let
    v = lookup path;
  in
    if builtins.isBool v then v else null;
  enabled = path: (flag path) == true;

  row = key: label: status: state: {
    inherit key label status state;
  };

  luksDevices = lookup "boot.initrd.luks.devices";
  luksEncrypted = safe false (
    luksDevices != null
    && builtins.isAttrs luksDevices
    && builtins.length (builtins.attrNames luksDevices) > 0
  );

  updateChecker = flag "services.simple-nix-update-gui.enable";

  rows = [
    (if luksEncrypted
      then row "disk-encryption" "Disk encryption" "encrypted (LUKS)" "ok"
      else row "disk-encryption" "Disk encryption" "not encrypted" "warn")
    (if enabled "boot.lanzaboote.enable"
      then row "secure-boot" "Secure Boot" "configured (Lanzaboote)" "ok"
      else row "secure-boot" "Secure Boot" "not configured" "neutral")
    (if enabled "networking.firewall.enable"
      then row "firewall" "Firewall" "enabled (default-deny)" "ok"
      else row "firewall" "Firewall" "disabled" "warn")
    (if enabled "services.openssh.enable"
      then row "ssh" "SSH" "enabled" "warn"
      else row "ssh" "SSH" "off" "ok")
    (if enabled "services.gnome.gnome-remote-desktop.enable"
      then row "remote-desktop" "Remote desktop listener" "enabled" "warn"
      else row "remote-desktop" "Remote desktop listener" "off" "ok")
    (if enabled "system.autoUpgrade.enable"
      then row "auto-upgrade" "Automatic upgrades" "enabled" "neutral"
      else row "auto-upgrade" "Automatic upgrades" "off" "neutral")
    (if updateChecker == true
      then row "update-checker" "Update checker" "enabled" "neutral"
      else if updateChecker == false
      then row "update-checker" "Update checker" "off" "neutral"
      else row "update-checker" "Update checker" "not available" "unknown")
    (if enabled "security.auditd.enable"
      then row "auditd" "Audit daemon" "enabled" "neutral"
      else row "auditd" "Audit daemon" "off" "neutral")
    (if enabled "security.apparmor.enable"
      then row "apparmor" "AppArmor" "enabled" "ok"
      else row "apparmor" "AppArmor" "disabled" "warn")
  ];
in rows
