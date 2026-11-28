self: {
  config,
  lib,
  pkgs,
  ...
}:
with lib; let
  cfg = config.services.nix-settings-gui;
in {
  imports = [ ./monitors.nix ];

  options.services.nix-settings-gui = {
    enable = mkEnableOption "nix-settings-gui, a comment-driven settings GUI for Nix";

    withOjunyWidgets = mkOption {
      type = types.bool;
      default = true;
      description = "Build with the ojuny-specific bar, dock, menu, plugins, and Dux grid profiles. Generic keybinds, wallpaper, facter, docker, and grid widgets are always included.";
    };

    package = mkOption {
      type = types.package;
      default =
        if cfg.withOjunyWidgets
        then self.packages.${pkgs.stdenv.hostPlatform.system}.default
        else self.packages.${pkgs.stdenv.hostPlatform.system}.nix-settings-gui-minimal;
      description = "The nix-settings-gui package to use.";
    };

    integration = {
      showSplashOnReload = mkOption {
        type = types.bool;
        default = false;
        description = "Default for starting the login splash around the NSG rebuild reload. The user config can override it.";
      };

      splashStartCmd = mkOption {
        type = types.str;
        default = "ojuny-login-splash-start";
        description = "Default command that starts the login splash before the reload.";
      };

      splashEndCmd = mkOption {
        type = types.str;
        default = "ojuny-login-splash-stop";
        description = "Default command that stops the login splash after the reload.";
      };

      rebuildCommand = mkOption {
        type = types.str;
        default = "ojuny rebuild";
        description = "Default command the GUI runs in the rebuild terminal.";
      };

      reloadCommand = mkOption {
        type = types.str;
        default = "";
        description = "Default command the rebuild wrapper runs after a successful build.";
      };

      terminalCommand = mkOption {
        type = types.str;
        default = "";
        description = "Default terminal command for the rebuild window, for example ghostty -e zsh -c.";
      };
    };
  };

  config = mkIf cfg.enable {
    environment.systemPackages = [cfg.package];

    environment.etc."nix-settings-gui/integration.json".text = builtins.toJSON {
      show_splash_on_reload = cfg.integration.showSplashOnReload;
      splash_start_command = cfg.integration.splashStartCmd;
      splash_end_command = cfg.integration.splashEndCmd;
      rebuild_command = cfg.integration.rebuildCommand;
      environment_reload_command = cfg.integration.reloadCommand;
      terminal_command = cfg.integration.terminalCommand;
    };
  };
}
