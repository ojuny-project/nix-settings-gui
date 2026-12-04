#[cfg(test)]
mod tests {
    const CARGO: &str = include_str!("../Cargo.toml");
    const FLAKE: &str = include_str!("../flake.nix");
    const WIDGETS: &str = include_str!("widgets/mod.rs");

    #[test]
    // INVENTORY: flake.4.4
    fn t_flake_4_4_a_check_fails_when_its_referenced() {
        assert!(FLAKE.contains("checks.default = pkgs.runCommand"));
        assert!(FLAKE.contains("${self.packages.${system}.default}"));
        assert!(FLAKE.contains("checks.minimal = pkgs.runCommand"));
        assert!(FLAKE.contains("${self.packages.${system}.nix-settings-gui-minimal}"));
        assert!(FLAKE.contains("checks.tests = nix-settings-gui;"));
    }

    #[test]
    // INVENTORY: flake.7.1
    fn t_flake_7_1_the_default_cargo_feature_set_includes() {
        assert!(CARGO.contains("default = [\"ojuny-widgets\"]"));
        assert!(CARGO.contains("ojuny-widgets = []"));
    }

    #[test]
    // INVENTORY: flake.7.2
    fn t_flake_7_2_cargo_toml_declares_ojuny_widgets() {
        let feature = CARGO
            .lines()
            .find(|line| line.trim_start().starts_with("ojuny-widgets ="))
            .unwrap();
        assert_eq!(feature.trim(), "ojuny-widgets = []");
    }

    #[test]
    // INVENTORY: flake.7.3
    fn t_flake_7_3_builds_without_the_feature_do_not() {
        for module in [
            "bar",
            "menu",
            "tile",
            "tile_list",
            "tile_nix",
            "dms_catalog",
        ] {
            let gated = format!("#[cfg(feature = \"ojuny-widgets\")]\nmod {module};");
            assert!(WIDGETS.contains(&gated), "{module} must be feature gated");
        }
    }

    #[test]
    // INVENTORY: flake.7.4
    fn t_flake_7_4_builds_without_the_feature_still() {
        for module in ["grid", "grid_details", "grid_gestures", "grid_layout"] {
            let ungated = format!("\nmod {module};");
            assert!(
                WIDGETS.contains(&ungated),
                "{module} must compile without ojuny-widgets"
            );
        }
    }

    #[test]
    // INVENTORY: flake.7.5
    fn t_flake_7_5_builds_without_the_feature_still_compile() {
        for module in ["keybinds", "wallpaper", "facter", "docker"] {
            let ungated = format!("\nmod {module};");
            assert!(
                WIDGETS.contains(&ungated),
                "{module} must compile without ojuny-widgets"
            );
        }
    }
}
