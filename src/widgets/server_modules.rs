//! The `server-modules` settings widget: repository configuration, catalogue,
//! preview and the install, ensure, reinstall and remove actions.
#![allow(dead_code)]

use adw::prelude::*;
use rnix::ast::{Attr, Expr, HasEntry};
use rowan::ast::AstNode;
use serde::Deserialize;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::context::{BuildContext, ChangeHook};
use super::editor::Editor;
use super::nix::{attr_key, parse_string_literal, quote};
use crate::model::Record;
use crate::scan;

pub(crate) const DEFAULT_MANIFEST: &str = "/etc/ojuny/server-modules/inputs.json";
pub(crate) const DEFAULT_COMMAND: &str = "server-modules";
pub(crate) const BASE_PACKAGE: &str = "ojuny-server-modules";

/// A CLI call. Arguments are passed as a vector, never as a shell string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Invocation {
    pub command: String,
    pub args: Vec<String>,
}

/// Why a CLI call failed. The exit message is shown exactly as the CLI wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CliError {
    Missing(String),
    Exit { code: i32, message: String },
    Spawn(String),
}

impl CliError {
    pub(crate) fn message(&self) -> String {
        match self {
            CliError::Missing(command) => missing_cli_message(command),
            CliError::Exit { code, message } => {
                format!("server-modules exited with {code}: {message}")
            }
            CliError::Spawn(error) => error.clone(),
        }
    }
}

/// Run the CLI with an argument vector and capture its standard output.
pub(crate) fn run_invocation(invocation: &Invocation) -> Result<String, CliError> {
    let output = std::process::Command::new(&invocation.command)
        .args(&invocation.args)
        .output();
    match output {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(CliError::Missing(invocation.command.clone()))
        }
        Err(error) => Err(CliError::Spawn(format!(
            "cannot run {}: {error}",
            invocation.command
        ))),
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if output.status.success() {
                return Ok(stdout);
            }
            let message = if stderr.trim().is_empty() {
                stdout.trim_end().to_string()
            } else {
                stderr.trim_end().to_string()
            };
            Err(CliError::Exit {
                code: output.status.code().unwrap_or(-1),
                message,
            })
        }
    }
}

/// The production runner, wired into `BuildContext` by the application.
pub(crate) fn exec_hook() -> super::context::ServerModulesExec {
    Rc::new(|invocation| run_invocation(&invocation))
}

/// Whether a command can be found. A path with a separator is checked directly;
/// a bare name is searched on `PATH`.
pub(crate) fn command_available(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() {
        return false;
    }
    if command.contains('/') {
        return is_executable(Path::new(command));
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| is_executable(&dir.join(command))))
        .unwrap_or(false)
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub(crate) fn missing_cli_message(command: &str) -> String {
    format!(
        "The {command} command was not found. Install the {BASE_PACKAGE} package that provides {command}."
    )
}

pub(crate) fn manifest_error_message(path: &str, error: &str) -> String {
    format!("Cannot read the server modules manifest at {path}: {error}")
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub api_version: u32,
    #[serde(default)]
    pub base_contract_version: u32,
    #[serde(default)]
    pub duplicate_policy: Option<String>,
    #[serde(default)]
    pub repositories: Vec<ManifestRepository>,
    #[serde(default)]
    pub modules: Vec<ManifestModule>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManifestRepository {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub declared_url: String,
    #[serde(default)]
    pub locked_url: String,
    #[serde(default)]
    pub rev: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub prio: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManifestModule {
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub backend_version: i64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub factory: String,
    #[serde(default)]
    pub option_path: String,
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub requires_repositories: Vec<String>,
    #[serde(default)]
    pub reusable: bool,
    #[serde(default)]
    pub default_instance: Option<String>,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Catalogue {
    #[serde(default)]
    pub duplicate_policy: String,
    #[serde(default)]
    pub repositories: Vec<CatalogueRepository>,
    #[serde(default)]
    pub modules: Vec<CatalogueModule>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogueRepository {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub input: String,
    #[serde(default)]
    pub declared_url: String,
    #[serde(default)]
    pub locked_url: String,
    #[serde(default)]
    pub rev: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub prio: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogueModule {
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub resolved_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub backend_version: i64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub reusable: bool,
    #[serde(default)]
    pub option_path: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub requires_repositories: Vec<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installed_version: Option<i64>,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub page: String,
}

impl CatalogueModule {
    fn resolved(&self) -> String {
        if self.resolved_id.is_empty() {
            self.id.clone()
        } else {
            self.resolved_id.clone()
        }
    }
}

/// The catalogue record the panel shows. It is the list output with the
/// manifest's page path and metadata overlaid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Module {
    pub repo: String,
    pub id: String,
    pub resolved_id: String,
    pub name: String,
    pub description: String,
    pub version: i64,
    pub backend_version: i64,
    pub kind: String,
    pub reusable: bool,
    pub option_path: String,
    pub page: String,
    pub dependencies: Vec<String>,
    pub requires_repositories: Vec<String>,
    pub installed: bool,
    pub installed_version: Option<i64>,
    pub available: bool,
    pub reason: Option<String>,
}

impl Module {
    pub(crate) fn reference(&self) -> String {
        let id = if self.resolved_id.is_empty() {
            &self.id
        } else {
            &self.resolved_id
        };
        format!("{}:{id}", self.repo)
    }

    pub(crate) fn is_meta(&self) -> bool {
        self.kind == "meta"
    }

    pub(crate) fn state_label(&self) -> &'static str {
        if !self.installed {
            return "not installed";
        }
        match self.installed_version {
            Some(installed) if installed < self.backend_version => "stale",
            _ => "current",
        }
    }
}

/// Build the catalogue from the CLI list output and the manifest. The manifest
/// supplies page paths and the repository revision; the list output supplies
/// resolution and installed state.
pub(crate) fn catalogue_modules(list: &Catalogue, manifest: Option<&Manifest>) -> Vec<Module> {
    let mut modules: Vec<Module> = list
        .modules
        .iter()
        .map(|entry| {
            let source = manifest.and_then(|manifest| {
                manifest
                    .modules
                    .iter()
                    .find(|module| module.repo == entry.repo && module.id == entry.id)
            });
            Module {
                repo: entry.repo.clone(),
                id: entry.id.clone(),
                resolved_id: entry.resolved(),
                name: entry.name.clone(),
                description: entry.description.clone(),
                version: entry.version,
                backend_version: entry.backend_version,
                kind: entry.kind.clone(),
                reusable: entry.reusable,
                option_path: entry.option_path.clone(),
                page: source.map(|module| module.page.clone()).unwrap_or_default(),
                dependencies: entry.dependencies.clone(),
                requires_repositories: entry.requires_repositories.clone(),
                installed: entry.installed,
                installed_version: entry.installed_version,
                available: entry.available,
                reason: entry.reason.clone(),
            }
        })
        .collect();
    modules.sort_by(|a, b| {
        a.repo
            .cmp(&b.repo)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    modules
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RepositoryRow {
    pub name: String,
    pub input: String,
    pub declared_url: String,
    pub locked_url: String,
    pub rev: String,
    pub enable: bool,
    pub prio: i64,
    pub enable_present: bool,
    pub prio_present: bool,
    pub baseline_enable: bool,
    pub baseline_prio: i64,
}

impl RepositoryRow {
    pub(crate) fn url_mismatch(&self) -> bool {
        !self.declared_url.is_empty()
            && !self.locked_url.is_empty()
            && self.declared_url != self.locked_url
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConfigState {
    pub enable: bool,
    pub enable_present: bool,
    pub duplicate_policy: String,
    pub policy_present: bool,
    pub repositories: Vec<RepositoryRow>,
    pub extras: Vec<(String, String)>,
    pub baseline: String,
}

impl Default for ConfigState {
    fn default() -> Self {
        Self {
            enable: false,
            enable_present: false,
            duplicate_policy: "priority".to_string(),
            policy_present: false,
            repositories: Vec::new(),
            extras: Vec::new(),
            baseline: String::new(),
        }
    }
}

impl ConfigState {
    fn repository_mut(&mut self, name: &str) -> &mut RepositoryRow {
        if let Some(index) = self
            .repositories
            .iter()
            .position(|repository| repository.name == name)
        {
            return &mut self.repositories[index];
        }
        self.repositories.push(RepositoryRow {
            name: name.to_string(),
            ..RepositoryRow::default()
        });
        self.repositories.last_mut().expect("just pushed")
    }
}

/// Parse the attached `ojuny.servermodules` value. Known leaves become fields;
/// every other leaf is preserved verbatim as a dotted assignment.
pub(crate) fn parse_config(value_text: &str) -> ConfigState {
    let mut state = ConfigState::default();
    for record in scan::scan_value(value_text) {
        let path = record.segments.join(".");
        if path == "enable" {
            if let Some(enabled) = bool_value(&record.value) {
                state.enable = enabled;
                state.enable_present = true;
                continue;
            }
        } else if path == "duplicatePolicy" {
            if let Some(policy) = string_value(&record.value) {
                state.duplicate_policy = policy;
                state.policy_present = true;
                continue;
            }
        } else if let Some(rest) = path.strip_prefix("repositories.") {
            let mut parts = rest.split('.');
            if let (Some(name), Some(field), None) = (parts.next(), parts.next(), parts.next()) {
                if field == "enable" {
                    if let Some(enabled) = bool_value(&record.value) {
                        let repository = state.repository_mut(name);
                        repository.enable = enabled;
                        repository.enable_present = true;
                        continue;
                    }
                } else if field == "prio" {
                    if let Ok(prio) = record.value.trim().parse::<i64>() {
                        let repository = state.repository_mut(name);
                        repository.prio = prio;
                        repository.prio_present = true;
                        continue;
                    }
                }
            }
        }
        state.extras.push((path, record.value.trim().to_string()));
    }
    state
}

fn bool_value(text: &str) -> Option<bool> {
    match text.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn string_value(text: &str) -> Option<String> {
    if text.trim().starts_with('"') || text.trim().starts_with("''") {
        Some(parse_string_literal(text))
    } else {
        None
    }
}

/// Overlay manifest repositories onto the configuration rows.
pub(crate) fn overlay_repositories(state: &mut ConfigState, manifest: &Manifest) {
    for repository in &manifest.repositories {
        let row = state.repository_mut(&repository.name);
        if row.input.is_empty() {
            row.input = repository.input.clone();
        }
        if row.declared_url.is_empty() {
            row.declared_url = repository.declared_url.clone();
        }
        if row.locked_url.is_empty() {
            row.locked_url = repository.locked_url.clone();
        }
        if row.rev.is_empty() {
            row.rev = repository.rev.clone();
        }
        if !row.enable_present {
            row.enable = repository.enabled;
        }
        if !row.prio_present {
            row.prio = repository.prio;
        }
        row.baseline_enable = row.enable;
        row.baseline_prio = row.prio;
    }
}

fn dotted_path(path: &str) -> String {
    path.split('.').map(attr_key).collect::<Vec<_>>().join(".")
}

/// Serialize the configuration back to the `ojuny.servermodules` attrset.
pub(crate) fn server_modules_nix(state: &ConfigState) -> String {
    let mut parts = Vec::new();
    if state.enable_present || state.enable {
        parts.push(format!("enable = {};", state.enable));
    }
    if state.policy_present || state.duplicate_policy != "priority" {
        parts.push(format!(
            "duplicatePolicy = {};",
            quote(&state.duplicate_policy)
        ));
    }
    for repository in &state.repositories {
        if repository.enable_present || repository.enable != repository.baseline_enable {
            parts.push(format!(
                "repositories.{}.enable = {};",
                attr_key(&repository.name),
                repository.enable
            ));
        }
        if repository.prio_present || repository.prio != repository.baseline_prio {
            parts.push(format!(
                "repositories.{}.prio = {};",
                attr_key(&repository.name),
                repository.prio
            ));
        }
    }
    for (path, value) in &state.extras {
        parts.push(format!("{} = {value};", dotted_path(path)));
    }
    format!("{{ {} }}", parts.join(" "))
}

#[derive(Clone)]
pub(crate) struct ServerModulesState {
    pub config: ConfigState,
    pub on_change: ChangeHook,
}

pub(crate) fn server_modules_value(state: &ServerModulesState) -> String {
    server_modules_nix(&state.config)
}

/// One preview tab. `rendered` selects the rendered-page text; the other tab
/// shows the page source from the manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreviewTab {
    pub title: String,
    pub content: String,
    pub rendered: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Rendered {
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub pages: Vec<RenderedPage>,
    #[serde(default)]
    pub content: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RenderedPage {
    #[serde(default)]
    pub member: String,
    #[serde(default)]
    pub content: String,
}

/// Accept the meta object, a single rendered object, or a bare JSON string.
pub(crate) fn parse_render(text: &str) -> Result<Rendered, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("malformed JSON: {error}"))?;
    match value {
        serde_json::Value::String(content) => Ok(Rendered {
            content: Some(content),
            ..Rendered::default()
        }),
        other => serde_json::from_value(other).map_err(|error| format!("malformed JSON: {error}")),
    }
}

fn read_page(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("cannot read page {path}: {error}"))
}

pub(crate) fn member_page<'a>(manifest: &'a Manifest, member: &str) -> Option<&'a str> {
    let (repo, id) = match member.split_once(':') {
        Some((repo, id)) => (Some(repo), id),
        None => (None, member),
    };
    manifest
        .modules
        .iter()
        .find(|module| module.id == id && repo.is_none_or(|repo| module.repo == repo))
        .map(|module| module.page.as_str())
}

/// Build the preview tabs for a selected module.
pub(crate) fn preview_tabs(
    module: &Module,
    manifest: &Manifest,
    rendered: &Rendered,
) -> Vec<PreviewTab> {
    if module.is_meta() {
        let mut tabs = Vec::new();
        for page in &rendered.pages {
            let source = member_page(manifest, &page.member)
                .map(|path| read_page(path).unwrap_or_else(|error| error))
                .unwrap_or_else(|| format!("No page source for member {}", page.member));
            tabs.push(PreviewTab {
                title: format!("{} source", page.member),
                content: source,
                rendered: false,
            });
            tabs.push(PreviewTab {
                title: format!("{} rendered", page.member),
                content: page.content.clone(),
                rendered: true,
            });
        }
        return tabs;
    }
    let source = if module.page.is_empty() {
        "No page path in the manifest.".to_string()
    } else {
        read_page(&module.page).unwrap_or_else(|error| error)
    };
    let rendered = rendered
        .content
        .clone()
        .or_else(|| rendered.pages.first().map(|page| page.content.clone()))
        .unwrap_or_else(|| "No rendered page returned.".to_string());
    vec![
        PreviewTab {
            title: "Page source".to_string(),
            content: source,
            rendered: false,
        },
        PreviewTab {
            title: "Rendered page".to_string(),
            content: rendered,
            rendered: true,
        },
    ]
}

/// The enable assignment read from an installed page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EnableState {
    Enabled,
    Disabled,
    Missing,
    Unreadable,
}

/// Read the page enable assignments. The widget refuses a remove only when a
/// single assignment is `true`; a page with no single readable assignment uses
/// the confirmed `--force` path.
pub(crate) fn page_enable_state(text: &str) -> EnableState {
    let Ok(root) = rnix::Root::parse(text).ok() else {
        return EnableState::Unreadable;
    };
    let Some(expression) = root.expr() else {
        return EnableState::Missing;
    };
    let mut values = Vec::new();
    collect_enable_assignments(&expression, &mut values);
    match values.as_slice() {
        [] => EnableState::Missing,
        [value] => *value,
        _ => EnableState::Unreadable,
    }
}

fn collect_enable_assignments(expression: &Expr, out: &mut Vec<EnableState>) {
    match expression {
        Expr::AttrSet(set) => {
            for binding in set.attrpath_values() {
                let Some(path) = binding.attrpath() else {
                    continue;
                };
                let segments: Vec<String> = path
                    .attrs()
                    .filter_map(|attr| match attr {
                        Attr::Ident(ident) => Some(ident.syntax().text().to_string()),
                        Attr::Str(string) => match string.normalized_parts().as_slice() {
                            [rnix::ast::InterpolPart::Literal(text)] => Some(text.clone()),
                            _ => None,
                        },
                        Attr::Dynamic(_) => None,
                    })
                    .collect();
                if segments.last().map(String::as_str) == Some("enable") {
                    match binding
                        .value()
                        .map(|value| value.syntax().text().to_string())
                    {
                        Some(value) => out.push(match value.trim() {
                            "true" => EnableState::Enabled,
                            "false" => EnableState::Disabled,
                            _ => EnableState::Unreadable,
                        }),
                        None => out.push(EnableState::Unreadable),
                    }
                }
                if let Some(value) = binding.value() {
                    collect_enable_assignments(&value, out);
                }
            }
        }
        Expr::Lambda(lambda) => {
            if let Some(body) = lambda.body() {
                collect_enable_assignments(&body, out);
            }
        }
        Expr::LetIn(let_in) => {
            if let Some(body) = let_in.body() {
                collect_enable_assignments(&body, out);
            }
        }
        Expr::With(with) => {
            if let Some(body) = with.body() {
                collect_enable_assignments(&body, out);
            }
        }
        Expr::Paren(paren) => {
            if let Some(inner) = paren.expr() {
                collect_enable_assignments(&inner, out);
            }
        }
        Expr::BinOp(op) => {
            if let Some(lhs) = op.lhs() {
                collect_enable_assignments(&lhs, out);
            }
            if let Some(rhs) = op.rhs() {
                collect_enable_assignments(&rhs, out);
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoveDecision {
    Refuse,
    Remove,
    ForceRemove,
}

pub(crate) fn remove_decision(state: EnableState) -> RemoveDecision {
    match state {
        EnableState::Enabled => RemoveDecision::Refuse,
        EnableState::Disabled => RemoveDecision::Remove,
        EnableState::Missing | EnableState::Unreadable => RemoveDecision::ForceRemove,
    }
}

/// Candidate installed page files. The CLI names the file after the resolved
/// service ID; `server-<id>` is also accepted for the installed module name.
pub(crate) fn installed_page_candidates(base: &str, resolved_id: &str) -> Vec<PathBuf> {
    let directory = Path::new(base).join("modules/00-modules");
    vec![
        directory.join(format!("{resolved_id}.nix")),
        directory.join(format!("server-{resolved_id}.nix")),
    ]
}

pub(crate) fn read_installed_page(base: &str, resolved_id: &str) -> Result<String, String> {
    let candidates = installed_page_candidates(base, resolved_id);
    for candidate in &candidates {
        if candidate.is_file() {
            return std::fs::read_to_string(candidate)
                .map_err(|error| format!("cannot read {}: {error}", candidate.display()));
        }
    }
    Err(format!(
        "installed page for {resolved_id} was not found under modules/00-modules"
    ))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Confirmation {
    pub heading: String,
    pub body: String,
}

pub(crate) fn install_confirmation(
    module: &Module,
    revision: &str,
    instance: Option<&str>,
    overwrite: bool,
    staged_edits: bool,
) -> Confirmation {
    let mut lines = vec![
        format!("Source repository: {}", module.repo),
        format!("Locked revision: {revision}"),
        format!("Module: {} ({})", module.name, module.reference()),
        format!("Backend version: {}", module.backend_version),
        format!("Dependencies: {}", list_or_none(&module.dependencies)),
        format!(
            "Required repositories: {}",
            list_or_none(&module.requires_repositories)
        ),
    ];
    if let Some(instance) = instance {
        lines.push(format!("Instance: {instance}"));
    }
    lines.push(if overwrite {
        "An existing page will be overwritten.".to_string()
    } else {
        "The page will be written to modules/00-modules/.".to_string()
    });
    if staged_edits {
        lines.push("The settings session has staged edits that are not saved yet.".to_string());
    }
    Confirmation {
        heading: format!("Install {}", module.name),
        body: lines.join("\n"),
    }
}

fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(", ")
    }
}

/// The CLI arguments for an install or ensure action.
pub(crate) fn install_args(
    module: &Module,
    manifest_path: &str,
    instance: Option<&str>,
) -> Vec<String> {
    let mut args = if module.is_meta() {
        vec!["ensure".to_string(), module.reference()]
    } else {
        vec!["install".to_string(), module.reference()]
    };
    if !module.is_meta() {
        if let Some(instance) = instance.filter(|instance| !instance.trim().is_empty()) {
            args.push("--instance".to_string());
            args.push(instance.trim().to_string());
        }
    }
    args.push("--yes".to_string());
    args.push("--manifest".to_string());
    args.push(manifest_path.to_string());
    args
}

pub(crate) fn reinstall_args(
    module: &Module,
    manifest_path: &str,
    instance: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["reinstall".to_string(), module.reference()];
    if let Some(instance) = instance.filter(|instance| !instance.trim().is_empty()) {
        args.push("--instance".to_string());
        args.push(instance.trim().to_string());
    }
    args.push("--yes".to_string());
    args.push("--manifest".to_string());
    args.push(manifest_path.to_string());
    args
}

pub(crate) fn remove_args(
    module: &Module,
    manifest_path: &str,
    instance: Option<&str>,
    force: bool,
) -> Vec<String> {
    let mut args = vec!["remove".to_string(), module.reference()];
    if let Some(instance) = instance.filter(|instance| !instance.trim().is_empty()) {
        args.push("--instance".to_string());
        args.push(instance.trim().to_string());
    }
    if force {
        args.push("--force".to_string());
    }
    args.push("--manifest".to_string());
    args.push(manifest_path.to_string());
    args
}

pub(crate) fn list_args(manifest_path: &str) -> Vec<String> {
    vec![
        "list".to_string(),
        "--json".to_string(),
        "--manifest".to_string(),
        manifest_path.to_string(),
    ]
}

pub(crate) fn render_args(
    module: &Module,
    manifest_path: &str,
    instance: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["render".to_string(), module.reference()];
    if let Some(instance) = instance.filter(|instance| !instance.trim().is_empty()) {
        args.push("--instance".to_string());
        args.push(instance.trim().to_string());
    }
    args.push("--json".to_string());
    args.push("--manifest".to_string());
    args.push(manifest_path.to_string());
    args
}

pub(crate) fn show_args(module: &Module, manifest_path: &str) -> Vec<String> {
    vec![
        "show".to_string(),
        module.reference(),
        "--json".to_string(),
        "--manifest".to_string(),
        manifest_path.to_string(),
    ]
}

/// Reject malformed JSON with the parse failure and the first output line.
pub(crate) fn malformed_json_message(error: &str, output: &str) -> String {
    let first = output.lines().next().unwrap_or("");
    format!("{error}; first line: {first}")
}

fn parse_command<T: for<'de> Deserialize<'de>>(text: &str) -> Result<T, String> {
    serde_json::from_str(text)
        .map_err(|error| malformed_json_message(&format!("malformed JSON: {error}"), text))
}

#[derive(Clone)]
struct PanelData {
    command: String,
    manifest_path: String,
    exec: Option<super::context::ServerModulesExec>,
    reload: Option<super::context::ServerModulesReload>,
    staged_edits: Option<super::context::HasStagedEdits>,
    base: String,
    manifest: Option<Manifest>,
    command_missing: bool,
}

impl PanelData {
    fn invocation(&self, args: Vec<String>) -> Invocation {
        Invocation {
            command: self.command.clone(),
            args,
        }
    }

    fn run(&self, args: Vec<String>) -> Result<String, CliError> {
        let Some(exec) = &self.exec else {
            return Err(CliError::Missing(self.command.clone()));
        };
        exec(self.invocation(args))
    }

    fn list(&self) -> Result<Catalogue, String> {
        let output = self.run(list_args(&self.manifest_path)).map_err(|error| {
            if let CliError::Exit { message, .. } = &error {
                message.clone()
            } else {
                error.message()
            }
        })?;
        parse_command(&output)
    }

    fn render(&self, module: &Module, instance: &str) -> Result<Rendered, String> {
        let instance = (!instance.trim().is_empty()).then_some(instance);
        let output = self
            .run(render_args(module, &self.manifest_path, instance))
            .map_err(|error| error.message())?;
        parse_render(&output)
    }

    /// Resolve the page path through `show` when the manifest did not carry it.
    fn resolve_page(&self, module: &Module) -> Module {
        if !module.page.is_empty() || self.command_missing {
            return module.clone();
        }
        let Ok(output) = self.run(show_args(module, &self.manifest_path)) else {
            return module.clone();
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&output) else {
            return module.clone();
        };
        let mut resolved = module.clone();
        if let Some(page) = value.get("page").and_then(|page| page.as_str()) {
            resolved.page = page.to_string();
        }
        resolved
    }

    fn revision(&self, repo: &str) -> String {
        self.manifest
            .as_ref()
            .and_then(|manifest| {
                manifest
                    .repositories
                    .iter()
                    .find(|repository| repository.name == repo)
            })
            .map(|repository| repository.rev.clone())
            .unwrap_or_default()
    }

    fn manifest_missing(&self) -> bool {
        self.manifest.is_none()
    }
}

fn set_banner(banner: &gtk::Label, text: &str) {
    banner.set_text(text);
    banner.set_visible(!text.is_empty());
}

fn banner_text(details: &[String]) -> String {
    details
        .iter()
        .filter(|line| !line.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

fn page_source_view(content: &str) -> gtk::ScrolledWindow {
    let view = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    view.buffer().set_text(content);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(220)
        .child(&view)
        .build();
    scroll
}

fn fill_notebook(notebook: &gtk::Notebook, tabs: &[PreviewTab]) {
    while notebook.n_pages() > 0 {
        notebook.remove_page(Some(0));
    }
    for tab in tabs {
        notebook.append_page(
            &page_source_view(&tab.content),
            Some(&gtk::Label::new(Some(&tab.title))),
        );
    }
}

fn metadata_row(group: &adw::PreferencesGroup, title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(title);
    group.add(&row);
    row
}

fn update_preview(
    data: &PanelData,
    module: &Module,
    instance: &str,
    metadata: &[adw::ActionRow; 6],
    notebook: &gtk::Notebook,
    install: &gtk::Button,
    banner: &gtk::Label,
) {
    let module = &data.resolve_page(module);
    let [name, reference, description, backend, dependencies, source] = metadata;
    name.set_subtitle(&format!("{} ({})", module.name, module.id));
    reference.set_subtitle(&format!(
        "{} · kind {} · catalogue {}",
        module.reference(),
        module.kind,
        module.version
    ));
    description.set_subtitle(if module.description.is_empty() {
        "No description"
    } else {
        &module.description
    });
    backend.set_subtitle(&format!(
        "backend {} · installed {}",
        module.backend_version,
        module
            .installed_version
            .map(|version| version.to_string())
            .unwrap_or_else(|| "no".to_string())
    ));
    dependencies.set_subtitle(&format!(
        "dependencies {} · requires {}",
        list_or_none(&module.dependencies),
        list_or_none(&module.requires_repositories)
    ));
    source.set_subtitle(&format!(
        "{} @ {} · {}",
        module.repo,
        if data.revision(&module.repo).is_empty() {
            "unknown revision".to_string()
        } else {
            data.revision(&module.repo)
        },
        module.option_path
    ));

    install.set_label(if module.is_meta() {
        "Ensure members"
    } else {
        "Install module"
    });
    install.set_sensitive(
        !data.command_missing && !data.manifest_missing() && module.available && !module.installed,
    );

    if data.command_missing {
        set_banner(banner, &missing_cli_message(&data.command));
    } else if let Some(reason) = &module.reason {
        set_banner(banner, reason);
    } else {
        set_banner(banner, "");
    }

    let rendered = if data.command_missing {
        Err(missing_cli_message(&data.command))
    } else {
        data.render(module, instance)
    };
    let manifest = data.manifest.as_ref();
    let tabs = match manifest {
        Some(manifest) => match &rendered {
            Ok(rendered) => preview_tabs(module, manifest, rendered),
            Err(error) => vec![
                PreviewTab {
                    title: "Page source".to_string(),
                    content: if module.page.is_empty() {
                        "No page path in the manifest.".to_string()
                    } else {
                        read_page(&module.page).unwrap_or_else(|error| error)
                    },
                    rendered: false,
                },
                PreviewTab {
                    title: "Rendered page".to_string(),
                    content: error.clone(),
                    rendered: true,
                },
            ],
        },
        None => vec![PreviewTab {
            title: "Preview".to_string(),
            content: "The manifest is not available.".to_string(),
            rendered: false,
        }],
    };
    fill_notebook(notebook, &tabs);
}

fn confirm(confirmation: Confirmation, action: &str, run: Rc<dyn Fn()>) {
    let dialog = adw::MessageDialog::builder()
        .heading(&confirmation.heading)
        .body(&confirmation.body)
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("confirm", action);
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("confirm"));
    dialog.connect_response(None, move |dialog: &adw::MessageDialog, response: &str| {
        if response == "confirm" {
            run();
        }
        dialog.close();
    });
    dialog.present();
}

fn reload_panel(data: &PanelData) {
    if let Some(reload) = &data.reload {
        reload();
    }
}

fn report_action_error(banner: &gtk::Label, error: &CliError) {
    set_banner(banner, &error.message());
}

/// Build the GTK panel for `ojuny.servermodules`.
pub(crate) fn build_server_modules(record: &Record, ctx: &BuildContext) -> Editor {
    let command = record
        .spec
        .command
        .clone()
        .filter(|command| !command.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_COMMAND.to_string());
    let manifest_path = record
        .spec
        .manifest_path
        .clone()
        .filter(|path| !path.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MANIFEST.to_string());
    let command_missing = !command_available(&command);

    let manifest_result = load_manifest(&manifest_path);
    let mut config = parse_config(&record.value);
    if let Ok(manifest) = &manifest_result {
        overlay_repositories(&mut config, manifest);
        if !config.policy_present {
            if let Some(policy) = &manifest.duplicate_policy {
                config.duplicate_policy = policy.clone();
            }
        }
    }
    config.baseline = server_modules_nix(&config);

    let data = PanelData {
        command: command.clone(),
        manifest_path: manifest_path.clone(),
        exec: ctx.server_modules.clone(),
        reload: ctx.server_modules_reload.clone(),
        staged_edits: ctx.has_staged_edits.clone(),
        base: ctx.base.clone(),
        manifest: manifest_result.as_ref().ok().cloned(),
        command_missing,
    };
    let catalogue_result = if command_missing {
        None
    } else {
        Some(data.list())
    };
    let catalogue = catalogue_result
        .as_ref()
        .and_then(|result| result.as_ref().ok())
        .cloned();
    let modules = catalogue
        .as_ref()
        .map(|catalogue| catalogue_modules(catalogue, data.manifest.as_ref()))
        .unwrap_or_default();

    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    root.set_hexpand(true);

    let banner = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["caption", "error"])
        .build();
    banner.set_visible(false);
    root.append(&banner);
    let mut banners = Vec::new();
    if command_missing {
        banners.push(missing_cli_message(&command));
    }
    match &manifest_result {
        Err(error) => banners.push(manifest_error_message(&manifest_path, error)),
        Ok(_) => {}
    }
    if let Some(Err(error)) = &catalogue_result {
        banners.push(error.clone());
    }
    if let Some(duplicate) = &catalogue
        .as_ref()
        .map(|catalogue| catalogue.duplicate_policy.clone())
        .filter(|policy| !policy.is_empty())
    {
        if !config.policy_present && config.duplicate_policy != *duplicate {
            config.duplicate_policy = duplicate.clone();
            config.baseline = server_modules_nix(&config);
        }
    }
    set_banner(&banner, &banner_text(&banners));

    let config_group = adw::PreferencesGroup::new();
    config_group.set_title("Configuration");
    root.append(&config_group);

    let config_state = Rc::new(RefCell::new(config));
    let on_change: ChangeHook = Rc::new(RefCell::new(None));
    let notify = super::submodule::hook_notify(&on_change);

    let enable_row = adw::ActionRow::new();
    enable_row.set_title("Enable server modules");
    enable_row.set_subtitle("Global switch for the module catalogue.");
    let enable_switch = gtk::Switch::new();
    enable_switch.set_active(config_state.borrow().enable);
    enable_switch.set_valign(gtk::Align::Center);
    enable_row.add_suffix(&enable_switch);
    enable_row.set_activatable_widget(Some(&enable_switch));
    config_group.add(&enable_row);
    {
        let state = config_state.clone();
        let notify = notify.clone();
        enable_switch.connect_active_notify(move |switch| {
            state.borrow_mut().enable = switch.is_active();
            state.borrow_mut().enable_present = true;
            notify();
        });
    }

    let policy_row = adw::ActionRow::new();
    policy_row.set_title("Duplicate policy");
    policy_row.set_subtitle("Priority keeps the highest priority; prefix renames collisions.");
    let policy = gtk::DropDown::from_strings(&["priority", "prefix"]);
    policy.set_valign(gtk::Align::Center);
    policy.set_selected(if config_state.borrow().duplicate_policy == "prefix" {
        1
    } else {
        0
    });
    policy_row.add_suffix(&policy);
    policy_row.set_activatable_widget(Some(&policy));
    config_group.add(&policy_row);
    {
        let state = config_state.clone();
        let notify = notify.clone();
        policy.connect_selected_notify(move |dropdown| {
            let mut state = state.borrow_mut();
            state.duplicate_policy = if dropdown.selected() == 1 {
                "prefix".to_string()
            } else {
                "priority".to_string()
            };
            state.policy_present = true;
            notify();
        });
    }

    for repository in config_state.borrow().repositories.clone() {
        let row = adw::ActionRow::new();
        row.set_title(&repository.name);
        let mut subtitle = format!(
            "input {} · priority {}\ndeclared {}\nlocked {}",
            repository.input, repository.prio, repository.declared_url, repository.locked_url
        );
        if !repository.rev.is_empty() {
            subtitle.push_str(&format!("\nrevision {}", repository.rev));
        }
        row.set_subtitle(&subtitle);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        controls.set_valign(gtk::Align::Center);
        let enable = gtk::Switch::new();
        enable.set_active(repository.enable);
        enable.set_tooltip_text(Some("Enable this repository"));
        let prio = gtk::SpinButton::with_range(-9999.0, 9999.0, 1.0);
        prio.set_value(repository.prio as f64);
        prio.set_tooltip_text(Some("Repository priority"));
        controls.append(&enable);
        controls.append(&prio);
        row.add_suffix(&controls);
        config_group.add(&row);
        if repository.url_mismatch() {
            let warning = adw::ActionRow::new();
            warning.set_title("Declared URL differs from the locked URL");
            warning.set_subtitle("Rebuild the flake lock before relying on this repository.");
            config_group.add(&warning);
        }
        {
            let state = config_state.clone();
            let name = repository.name.clone();
            let notify = notify.clone();
            enable.connect_active_notify(move |switch| {
                if let Some(row) = state
                    .borrow_mut()
                    .repositories
                    .iter_mut()
                    .find(|row| row.name == name)
                {
                    row.enable = switch.is_active();
                    row.enable_present = true;
                }
                notify();
            });
        }
        {
            let state = config_state.clone();
            let name = repository.name.clone();
            let notify = notify.clone();
            prio.connect_value_changed(move |spin| {
                if let Some(row) = state
                    .borrow_mut()
                    .repositories
                    .iter_mut()
                    .find(|row| row.name == name)
                {
                    row.prio = spin.value() as i64;
                    row.prio_present = true;
                }
                notify();
            });
        }
    }

    let catalogue_group = adw::PreferencesGroup::new();
    catalogue_group.set_title("Available modules");
    root.append(&catalogue_group);

    let filter = gtk::SearchEntry::new();
    filter.set_placeholder_text(Some("Filter by name, ID or kind"));
    filter.set_hexpand(true);
    catalogue_group.add(&filter);

    let module_list = gtk::ListBox::new();
    module_list.set_selection_mode(gtk::SelectionMode::Single);
    module_list.add_css_class("boxed-list");
    let filter_rows: Rc<RefCell<Vec<(String, gtk::ListBoxRow)>>> =
        Rc::new(RefCell::new(Vec::new()));
    for module in &modules {
        let row = adw::ActionRow::new();
        row.set_title(&format!("{} ({})", module.name, module.resolved_id));
        let mut subtitle = format!(
            "{} · {} · backend {} · {}",
            module.repo,
            module.kind,
            module.backend_version,
            module.state_label()
        );
        if !module.available {
            if let Some(reason) = &module.reason {
                subtitle.push_str(&format!("\n{reason}"));
            }
        }
        row.set_subtitle(&subtitle);
        let list_row = gtk::ListBoxRow::new();
        list_row.set_child(Some(&row));
        list_row.set_activatable(true);
        module_list.append(&list_row);
        filter_rows.borrow_mut().push((
            format!(
                "{} {} {}",
                module.name.to_lowercase(),
                module.id.to_lowercase(),
                module.kind.to_lowercase()
            ),
            list_row,
        ));
    }
    {
        let rows = filter_rows.clone();
        filter.connect_search_changed(move |entry| {
            let needle = entry.text().to_lowercase();
            for (haystack, row) in rows.borrow().iter() {
                row.set_visible(needle.is_empty() || haystack.contains(&needle));
            }
        });
    }
    let catalogue_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(180)
        .child(&module_list)
        .build();
    catalogue_group.add(&catalogue_scroll);

    let preview_group = adw::PreferencesGroup::new();
    preview_group.set_title("Preview");
    root.append(&preview_group);
    let preview_name = metadata_row(&preview_group, "Module");
    let preview_reference = metadata_row(&preview_group, "Reference");
    let preview_description = metadata_row(&preview_group, "Description");
    let preview_backend = metadata_row(&preview_group, "Version");
    let preview_dependencies = metadata_row(&preview_group, "Dependencies");
    let preview_source = metadata_row(&preview_group, "Source");
    let preview_notebook = gtk::Notebook::new();
    preview_notebook.set_vexpand(true);
    preview_group.add(&preview_notebook);

    let instance_row = adw::ActionRow::new();
    instance_row.set_title("Instance");
    instance_row.set_subtitle("Reusable modules need an instance name.");
    let instance_entry = gtk::Entry::new();
    instance_entry.set_placeholder_text(Some("proxy1"));
    instance_entry.set_width_chars(18);
    instance_row.add_suffix(&instance_entry);
    instance_row.set_visible(false);
    preview_group.add(&instance_row);

    let install_row = adw::ActionRow::new();
    install_row.set_title("Install");
    install_row.set_subtitle("Install the selected module and its missing dependencies.");
    let install = gtk::Button::with_label("Install module");
    install.add_css_class("suggested-action");
    install_row.add_suffix(&install);
    preview_group.add(&install_row);

    let action_status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["caption", "dim-label"])
        .build();
    preview_group.add(&action_status);

    let installed_group = adw::PreferencesGroup::new();
    installed_group.set_title("Installed pages");
    root.append(&installed_group);

    let selected: Rc<RefCell<Option<Module>>> = Rc::new(RefCell::new(None));
    let metadata = [
        preview_name.clone(),
        preview_reference.clone(),
        preview_description.clone(),
        preview_backend.clone(),
        preview_dependencies.clone(),
        preview_source.clone(),
    ];

    {
        let data = data.clone();
        let selected = selected.clone();
        let notebook = preview_notebook.clone();
        let install = install.clone();
        let instance_row = instance_row.clone();
        let banner = banner.clone();
        let metadata = metadata.clone();
        let module_rows = modules.clone();
        module_list.connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            let index = row.index();
            let Some(module) = module_rows.get(index as usize).cloned() else {
                return;
            };
            instance_row.set_visible(module.reusable);
            *selected.borrow_mut() = Some(module.clone());
            update_preview(&data, &module, "", &metadata, &notebook, &install, &banner);
        });
    }

    {
        let data = data.clone();
        let selected = selected.clone();
        let notebook = preview_notebook.clone();
        let banner = banner.clone();
        let metadata = metadata.clone();
        let action_status = action_status.clone();
        let instance_entry = instance_entry.clone();
        let install = install.clone();
        instance_entry.connect_changed(move |entry| {
            if let Some(module) = selected.borrow().as_ref() {
                if module.reusable {
                    update_preview(
                        &data,
                        module,
                        &entry.text(),
                        &metadata,
                        &notebook,
                        &install,
                        &banner,
                    );
                    action_status.set_text("");
                }
            }
        });
    }

    {
        let data = data.clone();
        let selected = selected.clone();
        let instance_entry = instance_entry.clone();
        let banner = banner.clone();
        let action_status = action_status.clone();
        install.connect_clicked(move |_| {
            let Some(module) = selected.borrow().clone() else {
                set_banner(&banner, "Select a module first.");
                return;
            };
            if module.reusable && instance_entry.text().trim().is_empty() {
                set_banner(&banner, "A reusable module needs an instance name.");
                return;
            }
            if data.command_missing {
                set_banner(&banner, &missing_cli_message(&data.command));
                return;
            }
            let instance = module
                .reusable
                .then(|| instance_entry.text().trim().to_string());
            let staged = data
                .staged_edits
                .as_ref()
                .map(|hook| hook())
                .unwrap_or(false);
            let confirmation = install_confirmation(
                &module,
                &data.revision(&module.repo),
                instance.as_deref(),
                false,
                staged,
            );
            let heading = confirmation.heading.clone();
            let data = data.clone();
            let banner = banner.clone();
            let action_status = action_status.clone();
            let run = Rc::new(move || {
                let args = install_args(&module, &data.manifest_path, instance.as_deref());
                match data.run(args) {
                    Ok(output) => {
                        action_status.set_text(if output.trim().is_empty() {
                            "Command finished."
                        } else {
                            output.trim()
                        });
                        reload_panel(&data);
                    }
                    Err(error) => report_action_error(&banner, &error),
                }
            });
            confirm(
                Confirmation {
                    heading,
                    body: confirmation.body,
                },
                "Install",
                run,
            );
        });
    }

    if modules.iter().any(|module| module.installed) {
        for module in modules.iter().filter(|module| module.installed) {
            let row = adw::ActionRow::new();
            row.set_title(&module.resolved_id);
            row.set_subtitle(&format!(
                "{} · {} · backend {} · installed {} · {}",
                module.repo,
                module.kind,
                module.backend_version,
                module
                    .installed_version
                    .map(|version| version.to_string())
                    .unwrap_or_else(|| "unknown".to_string()),
                module.state_label()
            ));
            let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            actions.set_valign(gtk::Align::Center);
            let reinstall = gtk::Button::with_label("Reinstall");
            let remove = gtk::Button::with_label("Remove");
            reinstall.set_sensitive(!command_missing);
            remove.set_sensitive(!command_missing);
            actions.append(&reinstall);
            actions.append(&remove);
            row.add_suffix(&actions);
            installed_group.add(&row);

            {
                let data = data.clone();
                let module = module.clone();
                let banner = banner.clone();
                let action_status = action_status.clone();
                reinstall.connect_clicked(move |_| {
                    if data.command_missing {
                        set_banner(&banner, &missing_cli_message(&data.command));
                        return;
                    }
                    let staged = data
                        .staged_edits
                        .as_ref()
                        .map(|hook| hook())
                        .unwrap_or(false);
                    let mut body = vec![
                        format!("Page: {}", module.resolved_id),
                        format!(
                            "New backend version: {} (installed {})",
                            module.backend_version,
                            module
                                .installed_version
                                .map(|version| version.to_string())
                                .unwrap_or_else(|| "unknown".to_string())
                        ),
                        "Local edits are listed as overwritten.".to_string(),
                    ];
                    if staged {
                        body.push(
                            "The settings session has staged edits that are not saved yet."
                                .to_string(),
                        );
                    }
                    let data = data.clone();
                    let banner = banner.clone();
                    let action_status = action_status.clone();
                    let run_module = module.clone();
                    let run = Rc::new(move || {
                        match data.run(reinstall_args(&run_module, &data.manifest_path, None)) {
                            Ok(output) => {
                                action_status.set_text(if output.trim().is_empty() {
                                    "Reinstalled."
                                } else {
                                    output.trim()
                                });
                                reload_panel(&data);
                            }
                            Err(error) => report_action_error(&banner, &error),
                        }
                    });
                    confirm(
                        Confirmation {
                            heading: format!("Reinstall {}", module.resolved_id),
                            body: body.join("\n"),
                        },
                        "Reinstall",
                        run,
                    );
                });
            }

            {
                let data = data.clone();
                let module = module.clone();
                let banner = banner.clone();
                let action_status = action_status.clone();
                remove.connect_clicked(move |_| {
                    if data.command_missing {
                        set_banner(&banner, &missing_cli_message(&data.command));
                        return;
                    }
                    let page = read_installed_page(&data.base, &module.resolved_id);
                    let decision = match &page {
                        Ok(text) => remove_decision(page_enable_state(text)),
                        Err(_) => RemoveDecision::ForceRemove,
                    };
                    if decision == RemoveDecision::Refuse {
                        set_banner(
                            &banner,
                            "Remove is refused while the page enable assignment is true.",
                        );
                        return;
                    }
                    let strict = decision == RemoveDecision::ForceRemove;
                    let staged = data
                        .staged_edits
                        .as_ref()
                        .map(|hook| hook())
                        .unwrap_or(false);
                    let mut body = vec![
                        format!("Page: {}", module.resolved_id),
                        "The page removal will be staged with git add -u.".to_string(),
                    ];
                    if strict {
                        body.push(
                            "The page has no single readable enable assignment; removal uses --force."
                                .to_string(),
                        );
                    }
                    if staged {
                        body.push(
                            "The settings session has staged edits that are not saved yet."
                                .to_string(),
                        );
                    }
                    let data = data.clone();
                    let banner = banner.clone();
                    let action_status = action_status.clone();
                    let run_module = module.clone();
                    let run = Rc::new(move || match data.run(remove_args(
                        &run_module,
                        &data.manifest_path,
                        None,
                        strict,
                    )) {
                        Ok(output) => {
                            action_status.set_text(if output.trim().is_empty() {
                                "Removed."
                            } else {
                                output.trim()
                            });
                            reload_panel(&data);
                        }
                        Err(error) => report_action_error(&banner, &error),
                    });
                    confirm(
                        Confirmation {
                            heading: format!("Remove {}", module.resolved_id),
                            body: body.join("\n"),
                        },
                        "Remove",
                        run,
                    );
                });
            }
        }
    } else {
        let row = adw::ActionRow::new();
        row.set_title("No installed pages");
        row.set_subtitle("Installed modules appear here after a successful install.");
        installed_group.add(&row);
    }

    if let Some(first) = module_list.row_at_index(0) {
        module_list.select_row(Some(&first));
    }

    let state = Rc::new(RefCell::new(ServerModulesState {
        config: config_state.borrow().clone(),
        on_change,
    }));
    Editor::ServerModules { root, state }
}

fn load_manifest(path: &str) -> Result<Manifest, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    serde_json::from_str(&text).map_err(|error| format!("invalid manifest JSON: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = include_str!("../../tests/fixtures/server-modules/inputs.json");
    const LIST: &str = include_str!("../../tests/fixtures/server-modules/list.json");

    fn manifest() -> Manifest {
        serde_json::from_str(MANIFEST).unwrap()
    }

    fn catalogue() -> Catalogue {
        serde_json::from_str(LIST).unwrap()
    }

    fn sample_module() -> Module {
        Module {
            repo: "ojuny-server-modules".into(),
            id: "nextcloud".into(),
            resolved_id: "nextcloud".into(),
            name: "Nextcloud".into(),
            kind: "service".into(),
            backend_version: 1,
            available: true,
            dependencies: vec!["databases".into()],
            requires_repositories: vec!["ojuny-server-modules".into()],
            page: concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/server-modules/page-nextcloud.nix"
            )
            .into(),
            ..Module::default()
        }
    }

    #[test]
    fn parses_the_fixture_manifest() {
        let manifest = manifest();
        assert_eq!(manifest.schema_version, 1);
        assert_eq!(manifest.duplicate_policy.as_deref(), Some("priority"));
        assert_eq!(manifest.repositories.len(), 2);
        assert_eq!(manifest.modules.len(), 5);
        assert_eq!(manifest.modules[0].backend_version, 1);
    }

    #[test]
    fn parses_the_fixture_catalogue() {
        let modules = catalogue_modules(&catalogue(), Some(&manifest()));
        assert_eq!(modules.len(), 3);
        assert!(modules.iter().any(|module| module.id == "nextcloud"));
        assert!(modules
            .iter()
            .any(|module| module.id == "nginx" && module.reusable));
        assert!(modules
            .iter()
            .any(|module| module.id == "media" && module.is_meta()));
    }

    #[test]
    fn parses_and_serializes_the_configuration() {
        let text = r#"{
          enable = true;
          duplicatePolicy = "prefix";
          repositories.ojuny-server-modules.enable = true;
          repositories.ojuny-server-modules.prio = 5;
          extra = "kept";
        }"#;
        let state = parse_config(text);
        assert!(state.enable);
        assert_eq!(state.duplicate_policy, "prefix");
        assert_eq!(state.repositories.len(), 1);
        assert_eq!(state.repositories[0].prio, 5);
        let nix = server_modules_nix(&state);
        assert!(nix.contains("enable = true;"), "{nix}");
        assert!(nix.contains("duplicatePolicy = \"prefix\";"), "{nix}");
        assert!(
            nix.contains("repositories.\"ojuny-server-modules\".enable = true;"),
            "{nix}"
        );
        assert!(
            nix.contains("repositories.\"ojuny-server-modules\".prio = 5;"),
            "{nix}"
        );
        assert!(nix.contains("extra = \"kept\";"), "{nix}");
    }

    #[test]
    fn repository_enable_and_priority_round_trip() {
        let text = r#"{
          repositories.ojuny-server-modules.enable = false;
          repositories.ojuny-server-modules.prio = 2;
        }"#;
        let state = parse_config(text);
        let nix = server_modules_nix(&state);
        let again = parse_config(&nix);
        assert_eq!(again.repositories, state.repositories);
    }

    #[test]
    fn manifest_overlay_keeps_config_values() {
        let mut state = parse_config(
            r#"{ repositories.ojuny-server-modules.enable = false; repositories.ojuny-server-modules.prio = 9; }"#,
        );
        overlay_repositories(&mut state, &manifest());
        let row = state
            .repositories
            .iter()
            .find(|row| row.name == "ojuny-server-modules")
            .unwrap();
        assert!(!row.enable);
        assert_eq!(row.prio, 9);
        let other = state
            .repositories
            .iter()
            .find(|row| row.name == "acme-modules")
            .unwrap();
        assert!(other.declared_url != other.locked_url);
        assert!(other.url_mismatch());
    }

    #[test]
    fn duplicate_policy_round_trips() {
        let state = parse_config(r#"{ duplicatePolicy = "prefix"; }"#);
        assert_eq!(state.duplicate_policy, "prefix");
        assert!(server_modules_nix(&state).contains("duplicatePolicy = \"prefix\";"));
    }

    #[test]
    fn preview_tabs_show_source_and_rendered_page() {
        let module = sample_module();
        let rendered = parse_render(
            r#"{"module":"nextcloud","content":"{ services.nextcloud.enable = false; }"}"#,
        )
        .unwrap();
        let tabs = preview_tabs(&module, &manifest(), &rendered);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].title, "Page source");
        assert!(tabs[0].content.contains("nextcloud"));
        assert!(tabs[1].rendered);
        assert!(tabs[1].content.contains("services.nextcloud"));
    }

    #[test]
    fn meta_preview_has_one_tab_pair_per_member() {
        let mut module = sample_module();
        module.id = "media".into();
        module.resolved_id = "media".into();
        module.kind = "meta".into();
        let rendered = parse_render(
            r#"{"module":"media","pages":[{"member":"media-stack","content":"{ }"},{"member":"media-movies","content":"{ }"}]}"#,
        )
        .unwrap();
        let tabs = preview_tabs(&module, &manifest(), &rendered);
        assert_eq!(tabs.len(), 4);
        assert_eq!(tabs[0].title, "media-stack source");
        assert_eq!(tabs[1].title, "media-stack rendered");
        assert_eq!(tabs[2].title, "media-movies source");
        assert_eq!(tabs[3].title, "media-movies rendered");
    }

    #[test]
    fn reusable_module_needs_an_instance_in_install_args() {
        let mut module = sample_module();
        module.reusable = true;
        let args = install_args(&module, "/tmp/inputs.json", Some("proxy1"));
        assert!(args.contains(&"--instance".to_string()));
        assert!(args.contains(&"proxy1".to_string()));
        let without = install_args(&module, "/tmp/inputs.json", None);
        assert!(!without.contains(&"--instance".to_string()));
    }

    #[test]
    fn meta_install_uses_ensure() {
        let mut module = sample_module();
        module.kind = "meta".into();
        let args = install_args(&module, "/tmp/inputs.json", None);
        assert_eq!(args[0], "ensure");
        assert!(args.contains(&"--yes".to_string()));
        assert!(args.contains(&"--manifest".to_string()));
    }

    #[test]
    fn remove_is_refused_while_the_page_is_enabled() {
        assert_eq!(
            page_enable_state("{ services.nextcloud.enable = true; }"),
            EnableState::Enabled
        );
        assert_eq!(
            remove_decision(page_enable_state("{ services.nextcloud.enable = true; }")),
            RemoveDecision::Refuse
        );
        assert_eq!(
            remove_decision(page_enable_state("{ services.nextcloud.enable = false; }")),
            RemoveDecision::Remove
        );
    }

    #[test]
    fn a_page_without_a_single_enable_uses_force() {
        assert_eq!(
            remove_decision(page_enable_state(
                "{ services.a.enable = true; services.b.enable = false; }"
            )),
            RemoveDecision::ForceRemove
        );
        assert_eq!(
            remove_decision(page_enable_state("{ services.a.port = 80; }")),
            RemoveDecision::ForceRemove
        );
        let args = remove_args(&sample_module(), "/tmp/inputs.json", None, true);
        assert!(args.contains(&"--force".to_string()));
    }

    #[test]
    fn malformed_json_names_the_parse_failure_and_first_line() {
        let message = malformed_json_message("malformed JSON: expected value", "not json\nmore");
        assert!(message.contains("expected value"));
        assert!(message.contains("first line: not json"));
    }

    #[test]
    fn cli_errors_are_displayed_unchanged() {
        let error = CliError::Exit {
            code: 5,
            message: "missing required repository ojuny-server-modules".to_string(),
        };
        assert!(error
            .message()
            .contains("missing required repository ojuny-server-modules"));
    }

    #[test]
    fn missing_cli_names_the_command_and_package() {
        let message = missing_cli_message("fixture-server-modules");
        assert!(message.contains("fixture-server-modules"));
        assert!(message.contains(BASE_PACKAGE));
        assert!(!command_available("/definitely/not/a/command"));
    }

    #[test]
    fn fixture_cli_returns_the_fixture_list() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/server-modules/server-modules"
        );
        let invocation = Invocation {
            command: "sh".to_string(),
            args: vec![
                fixture.to_string(),
                "list".to_string(),
                "--json".to_string(),
            ],
        };
        let output = run_invocation(&invocation).unwrap();
        let catalogue: Catalogue = serde_json::from_str(&output).unwrap();
        assert_eq!(catalogue.modules.len(), 3);
    }
}
