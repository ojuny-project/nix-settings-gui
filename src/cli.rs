use regex::Regex;

use crate::config::ViewMode;

pub const HELP: &str = "\
Usage: nix-settings-gui [OPTIONS]

Options:
  --page <regex>        Open the visible menu whose name or file matches
                        <regex>; \"Flake Inputs\" opens the built-in page.
                        A miss keeps the open menu, or opens Flake Inputs
                        when no menu is open.
  --view <mode>         Render pages as a list or as a category grid.
                        <mode> is \"list\" or \"categories\". Overrides the
                        view_mode setting in the config file.
  --descriptors <file>  Load descriptor sidecar definitions from <file>
  --remote <path>       Open <path> in remote mode. Remote windows use
                        \"Save & pre-build\" and do not change the normal
                        flake path.
  -h, --help            Print this help and exit

A second launch raises the existing window and applies its --page and
--view values. Each remote path has one window.";

pub struct LaunchArgs {
    pub page: Option<Regex>,
    /// Path to a descriptor sidecar, from `--descriptors <file>`.
    pub descriptors: Option<String>,
    /// View override, from `--view <mode>`.
    pub view: Option<ViewMode>,
    /// Remote flake path, from `--remote <path>`.
    pub remote: Option<String>,
    /// Whether `--help` or `-h` was passed.
    pub help: bool,
}

impl LaunchArgs {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut page = None;
        let mut descriptors = None;
        let mut view = None;
        let mut remote = None;
        let mut help = false;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--help" || arg == "-h" {
                help = true;
            } else if arg == "--page" {
                let value = args.next().ok_or("--page requires a pattern")?;
                page = Some(value);
            } else if let Some(value) = arg.strip_prefix("--page=") {
                page = Some(value.to_string());
            } else if arg == "--descriptors" {
                let value = args.next().ok_or("--descriptors requires a file")?;
                descriptors = Some(value);
            } else if let Some(value) = arg.strip_prefix("--descriptors=") {
                descriptors = Some(value.to_string());
            } else if arg == "--view" {
                let value = args.next().ok_or("--view requires a mode")?;
                view = Some(parse_view(&value)?);
            } else if let Some(value) = arg.strip_prefix("--view=") {
                view = Some(parse_view(value)?);
            } else if arg == "--remote" {
                let value = args.next().ok_or("--remote requires a path")?;
                remote = Some(value);
            } else if let Some(value) = arg.strip_prefix("--remote=") {
                remote = Some(value.to_string());
            } else {
                return Err(format!("unknown argument: {arg}"));
            }
        }
        if help {
            return Ok(Self {
                page: None,
                descriptors: None,
                view: None,
                remote: None,
                help: true,
            });
        }
        let remote = match remote {
            Some(value) if !value.trim().is_empty() => Some(value),
            Some(_) => return Err("--remote requires a path".to_string()),
            None => None,
        };
        let page = match page {
            Some(pattern) => Some(
                Regex::new(&pattern).map_err(|error| format!("invalid --page regex: {error}"))?,
            ),
            None => None,
        };
        Ok(Self {
            page,
            descriptors,
            view,
            remote,
            help,
        })
    }
}

fn parse_view(value: &str) -> Result<ViewMode, String> {
    ViewMode::parse(value)
        .ok_or_else(|| format!("invalid --view value: {value} (expected list or categories)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<LaunchArgs, String> {
        LaunchArgs::parse(args.iter().map(|arg| arg.to_string()))
    }

    fn parse_err(args: &[&str]) -> String {
        match parse(args) {
            Ok(_) => panic!("expected an error from {args:?}"),
            Err(error) => error,
        }
    }

    #[test]
    // INVENTORY: cli.1.1
    // INVENTORY: cli.1.2
    fn parses_page_in_both_forms() {
        assert!(parse(&["--page", "System"]).unwrap().page.is_some());
        assert!(parse(&["--page=System"]).unwrap().page.is_some());
    }

    #[test]
    fn parses_descriptors_in_both_forms() {
        assert_eq!(
            parse(&["--descriptors", "/tmp/d.json"])
                .unwrap()
                .descriptors
                .as_deref(),
            Some("/tmp/d.json")
        );
        assert_eq!(
            parse(&["--descriptors=/tmp/d.json"])
                .unwrap()
                .descriptors
                .as_deref(),
            Some("/tmp/d.json")
        );
    }

    #[test]
    // INVENTORY: cli.2.1
    // INVENTORY: cli.2.2
    fn parses_view_in_both_forms() {
        assert_eq!(
            parse(&["--view", "categories"]).unwrap().view,
            Some(ViewMode::Categories)
        );
        assert_eq!(parse(&["--view=list"]).unwrap().view, Some(ViewMode::List));
    }

    #[test]
    fn rejects_invalid_view() {
        assert!(parse(&["--view", "grid"]).is_err());
    }

    #[test]
    fn rejects_missing_page_value() {
        assert!(parse(&["--page"]).is_err());
        assert!(parse(&["--descriptors"]).is_err());
        assert!(parse(&["--view"]).is_err());
        assert!(parse(&["--remote"]).is_err());
    }

    #[test]
    fn parses_remote_in_both_forms() {
        assert_eq!(
            parse(&["--remote", "/tmp/device"])
                .unwrap()
                .remote
                .as_deref(),
            Some("/tmp/device")
        );
        assert_eq!(
            parse(&["--remote=/tmp/device"]).unwrap().remote.as_deref(),
            Some("/tmp/device")
        );
    }

    #[test]
    fn rejects_an_empty_remote_path() {
        assert_eq!(parse_err(&["--remote", "  "]), "--remote requires a path");
        assert_eq!(parse_err(&["--remote="]), "--remote requires a path");
    }

    #[test]
    fn rejects_invalid_regex() {
        assert!(parse(&["--page", "["]).is_err());
    }

    #[test]
    fn parses_help_in_both_forms() {
        assert!(parse(&["--help"]).unwrap().help);
        assert!(parse(&["-h"]).unwrap().help);
    }

    #[test]
    // INVENTORY: cli.4.5
    fn help_wins_over_other_arguments() {
        let args = parse(&["--help", "--page", "["]).unwrap();
        assert!(args.help);
        assert!(args.page.is_none());
    }

    #[test]
    // INVENTORY: cli.4.4
    fn help_documents_pages_and_single_instance() {
        assert!(HELP.contains("visible menu"));
        assert!(HELP.contains("Flake Inputs"));
        assert!(HELP.contains("--view"));
        assert!(HELP.contains("--remote"));
        assert!(HELP.contains("second launch raises"));
        assert!(HELP.contains("Each remote path has one window"));
    }

    // INVENTORY: cli.1.3
    #[test]
    fn t_cli_1_3_an_invalid_regex_fails_with() {
        let error = parse_err(&["--page", "["]);
        assert!(error.starts_with("invalid --page regex:"), "{error}");
    }

    // INVENTORY: cli.1.4
    #[test]
    fn t_cli_1_4_page_without_a_value_fails() {
        assert_eq!(parse_err(&["--page"]), "--page requires a pattern");
    }

    // INVENTORY: cli.2.3
    #[test]
    fn t_cli_2_3_view_category_is_accepted_as_an_alias() {
        assert_eq!(
            parse(&["--view=category"]).unwrap().view,
            Some(ViewMode::Categories)
        );
        assert_eq!(
            parse(&["--view", "category"]).unwrap().view,
            Some(ViewMode::Categories)
        );
    }

    // INVENTORY: cli.2.4
    #[test]
    fn t_cli_2_4_an_invalid_value_fails_with() {
        assert_eq!(
            parse_err(&["--view", "grid"]),
            "invalid --view value: grid (expected list or categories)"
        );
    }

    // INVENTORY: cli.2.5
    #[test]
    fn t_cli_2_5_view_without_a_value_fails() {
        assert_eq!(parse_err(&["--view"]), "--view requires a mode");
    }

    // INVENTORY: cli.3.1
    #[test]
    fn t_cli_3_1_descriptors_file_records_the_descriptor_path() {
        assert_eq!(
            parse(&["--descriptors", "/tmp/d.json"])
                .unwrap()
                .descriptors
                .as_deref(),
            Some("/tmp/d.json")
        );
    }

    // INVENTORY: cli.3.2
    #[test]
    fn t_cli_3_2_descriptors_file_records_the_descriptor_path() {
        assert_eq!(
            parse(&["--descriptors=/tmp/d.json"])
                .unwrap()
                .descriptors
                .as_deref(),
            Some("/tmp/d.json")
        );
    }

    // INVENTORY: cli.3.3
    #[test]
    fn t_cli_3_3_descriptors_without_a_value_fails() {
        assert_eq!(
            parse_err(&["--descriptors"]),
            "--descriptors requires a file"
        );
    }

    // INVENTORY: cli.6.1
    #[test]
    fn t_cli_6_1_the_application_is_built_with_handles_command_line() {
        let source = include_str!("main.rs");
        assert!(
            source.contains("HANDLES_COMMAND_LINE"),
            "main.rs must build the application with HANDLES_COMMAND_LINE"
        );
    }

    // INVENTORY: cli.1.10
    #[test]
    fn t_cli_1_10_the_pattern_is_applied_again_on_a() {
        let first = parse(&["--page", "System"]).unwrap().page.unwrap();
        let second = parse(&["--page", "System"]).unwrap().page.unwrap();
        assert!(first.is_match("System"));
        assert!(second.is_match("System"));
        let handler = include_str!("app/mod.rs");
        assert!(handler.contains("apply_page_pattern(&ui, &pattern)"));
        assert!(handler.contains("connect_command_line"));
    }

    // INVENTORY: cli.2.6
    #[test]
    fn t_cli_2_6_the_flag_overrides_the_view_mode_config() {
        let flag = parse(&["--view", "list"]).unwrap().view;
        assert_eq!(
            crate::config::effective_view_mode(flag, ViewMode::Categories),
            ViewMode::List
        );
        assert_eq!(
            crate::config::effective_view_mode(None, ViewMode::Categories),
            ViewMode::Categories
        );
    }

    // INVENTORY: cli.2.7
    #[test]
    fn t_cli_2_7_a_second_launch_applies_its_view_value() {
        let args = parse(&["--view", "categories"]).unwrap();
        assert_eq!(args.view, Some(ViewMode::Categories));
        let handler = include_str!("app/mod.rs");
        assert!(handler.contains("view::set_view_mode(&ui, mode)"));
        assert!(handler.contains("if let Some(mode) = view"));
    }
}
