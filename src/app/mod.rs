use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use regex::Regex;

use crate::cli;
use crate::config::{AppConfig, ViewMode};

mod apply;
mod busy;
mod configure;
mod controls;
mod dialogs;
mod enrich;
mod file;
mod files;
mod git;
mod icon;
mod inputs;
pub(crate) mod menu;
mod nixpkgs;
mod pump;
mod save;
mod secureboot;
mod security_status;
mod state;
mod view;
mod wallpaper;

use apply::ApplyState;
use controls::apply_control_filter;
use dialogs::{open_add_file, open_configure};
use enrich::query_current_page;
use git::start_git_sync;
use menu::{apply_page_pattern, ensure_page, open_flake, rebuild_menu_list, rebuild_view};
use pump::{handle_msg, populate_flakes, populate_remote_flake, NO_FLAKE_STATUS};
use save::{collect_edits, discard_changes, preview_changes, reload, run_changes_prompt, save_all};
use state::{App, Msg, PackageService, PluginRegistryState, Tx};

pub const APP_ID: &str = "org.nix_settings_gui.NixSettingsGui";

// ---------------------------------------------------------------------------
// UI construction
// ---------------------------------------------------------------------------

fn nav_button(icon: &str, label: &str, tooltip: &str) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(&gtk::Label::new(Some(label)));
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.set_tooltip_text(Some(tooltip));
    button
}

pub(super) fn preference_row(label: &str, tooltip: &str, switch: &gtk::Switch) -> gtk::Box {
    let text = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .hexpand(true)
        .tooltip_text(tooltip)
        .build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&text);
    row.append(switch);
    row
}

/// Pick a non-blank `--descriptors` value before a non-blank environment value.
pub(crate) fn resolve_descriptor_path(flag: Option<&str>, env: Option<&str>) -> Option<String> {
    flag.filter(|path| !path.trim().is_empty())
        .or_else(|| env.filter(|path| !path.trim().is_empty()))
        .map(str::to_string)
}

/// Load the selected descriptor file, reporting a read or validation error
/// without failing the rest of the UI.
pub(crate) fn load_descriptors(
    path: Option<&str>,
) -> (Vec<crate::descriptors::Descriptor>, Option<String>) {
    match path {
        Some(path) => match crate::descriptors::load(path) {
            Ok(descriptors) => (descriptors, None),
            Err(error) => (Vec::new(), Some(error)),
        },
        None => (Vec::new(), None),
    }
}

fn build_ui(
    app: &adw::Application,
    tx: &Tx,
    page_pattern: Option<Regex>,
    descriptors_path: Option<String>,
    view: Option<ViewMode>,
    remote: bool,
) -> Rc<App> {
    let loaded_config = AppConfig::load();
    let view_mode = crate::config::effective_view_mode(view, loaded_config.view_mode);
    let env_path = std::env::var(crate::descriptors::ENV_VAR).ok();
    let descriptor_path = resolve_descriptor_path(descriptors_path.as_deref(), env_path.as_deref());
    let (descriptors, descriptor_error) = load_descriptors(descriptor_path.as_deref());
    let provider = gtk::CssProvider::new();
    provider.load_from_data(
        ".search-hit { outline: 2px solid @accent_color; border-radius: 6px; }\n\
         .group-header { color: @accent_color; font-weight: 700; }\n\
         .busy-scrim { background-color: rgba(0, 0, 0, 0.45); }\n\
         .busy-spinner { color: white; }\n\
         .settings-tile { border-radius: 12px; padding: 8px; }\n\
         .settings-tile:hover { background-color: alpha(@accent_bg_color, 0.12); }",
    );
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let title = gtk::Label::builder()
        .label("settings")
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["title-4"])
        .build();

    let flake_combo = gtk::ComboBoxText::new();
    flake_combo.set_tooltip_text(Some("Flake or config directory to open"));
    flake_combo.set_size_request(100, -1);

    let search = gtk::SearchEntry::builder()
        .placeholder_text("Search settings")
        .width_chars(8)
        .hexpand(true)
        .build();
    search.set_size_request(60, -1);

    let system_toggle = gtk::ToggleButton::builder()
        .label("System only")
        .tooltip_text("Show only the configured host's settings")
        .build();

    let host_combo = gtk::ComboBoxText::new();
    host_combo.set_tooltip_text(Some("Host to edit"));
    host_combo.set_visible(false);

    let advanced_toggle = gtk::ToggleButton::builder()
        .icon_name("emblem-system-symbolic")
        .tooltip_text("Show hidden menus and advanced options")
        .build();
    let sidebar_toggle = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-symbolic")
        .tooltip_text("Show icons only")
        .build();

    let title_widget = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    title_widget.set_hexpand(true);
    title_widget.append(&title);
    title_widget.append(&flake_combo);
    title_widget.append(&search);
    title_widget.append(&system_toggle);
    title_widget.append(&host_combo);
    title_widget.append(&sidebar_toggle);
    title_widget.append(&advanced_toggle);

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title_widget));

    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.add_css_class("navigation-sidebar");
    let list_scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(220)
        .vexpand(true)
        .build();

    let inputs_list = gtk::ListBox::new();
    inputs_list.set_selection_mode(gtk::SelectionMode::Single);
    inputs_list.add_css_class("navigation-sidebar");
    let inputs_row = gtk::ListBoxRow::new();
    inputs_row.set_widget_name(inputs::INPUTS_PAGE);
    let inputs_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    inputs_content.set_margin_top(6);
    inputs_content.set_margin_bottom(6);
    inputs_content.set_margin_start(6);
    inputs_content.set_margin_end(6);
    if let Some(icon) = inputs::flake_icon_image() {
        inputs_content.append(&icon);
    }
    inputs_content.append(
        &gtk::Label::builder()
            .label(inputs::INPUTS_LABEL)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    let inputs_warning = gtk::Image::from_icon_name("dialog-warning-symbolic");
    inputs_warning.set_visible(false);
    inputs_content.append(&inputs_warning);
    inputs_row.set_child(Some(&inputs_content));
    inputs_list.append(&inputs_row);

    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar.append(&list_scroll);
    sidebar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    sidebar.append(&inputs_list);

    let stack = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    let inputs_page = gtk::Box::new(gtk::Orientation::Vertical, 0);

    let nixd_banner = adw::Banner::new("");
    nixd_banner.set_revealed(false);

    let field_spinner = busy::ring(28, true);

    let field_scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
    field_scrim.set_halign(gtk::Align::Fill);
    field_scrim.set_valign(gtk::Align::Fill);
    field_scrim.set_hexpand(true);
    field_scrim.set_vexpand(true);
    field_scrim.set_visible(false);
    field_scrim.add_css_class("busy-scrim");
    field_scrim.append(&field_spinner);

    let content_overlay = gtk::Overlay::new();
    content_overlay.set_child(Some(&stack));
    content_overlay.add_overlay(&field_scrim);

    let page_area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page_area.append(&content_overlay);
    page_area.append(&nixd_banner);

    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_start_child(Some(&sidebar));
    paned.set_end_child(Some(&page_area));
    paned.set_position(220);
    paned.set_hexpand(true);
    paned.set_vexpand(true);
    paned.set_resize_start_child(false);
    paned.set_shrink_start_child(false);
    paned.set_shrink_end_child(true);

    let grid_back = nav_button("go-previous-symbolic", "Back", "Go up one level");
    let grid_top = nav_button("go-home-symbolic", "Top", "Go back to the category list");
    let grid_all = nav_button(
        "view-app-grid-symbolic",
        "All pages",
        "Show every page without categories",
    );
    let grid_title = gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["title-3"])
        .build();
    let grid_inputs_warning = view::grid_warning_button();
    let grid_chrome = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    grid_chrome.set_margin_top(8);
    grid_chrome.set_margin_bottom(8);
    grid_chrome.set_margin_start(12);
    grid_chrome.set_margin_end(12);
    grid_chrome.append(&grid_back);
    grid_chrome.append(&grid_top);
    grid_chrome.append(&grid_all);
    grid_chrome.append(&grid_title);
    grid_chrome.append(&grid_inputs_warning);

    let grid_flow = gtk::FlowBox::new();
    grid_flow.set_selection_mode(gtk::SelectionMode::Single);
    grid_flow.set_activate_on_single_click(false);
    grid_flow.set_homogeneous(false);
    grid_flow.set_halign(gtk::Align::Fill);
    grid_flow.set_valign(gtk::Align::Start);
    grid_flow.set_hexpand(true);
    grid_flow.set_min_children_per_line(2);
    grid_flow.set_max_children_per_line(8);
    grid_flow.set_column_spacing(12);
    grid_flow.set_row_spacing(12);
    grid_flow.set_margin_top(12);
    grid_flow.set_margin_bottom(12);
    grid_flow.set_margin_start(24);
    grid_flow.set_margin_end(24);
    let grid_scroller = gtk::ScrolledWindow::builder()
        .child(&grid_flow)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .hexpand(true)
        .build();
    let grid_empty = gtk::Label::builder()
        .label("No matches")
        .visible(false)
        .margin_top(24)
        .css_classes(["dim-label"])
        .build();
    let grid_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    grid_body.set_vexpand(true);
    grid_body.append(&grid_scroller);
    grid_body.append(&grid_empty);

    let grid_view = gtk::Box::new(gtk::Orientation::Vertical, 0);
    grid_view.set_visible(false);
    grid_view.append(&grid_chrome);
    grid_view.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    grid_view.append(&grid_body);

    let status = gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .max_width_chars(1)
        .css_classes(["dim-label"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let spinner = busy::ring(16, false);
    spinner.set_visible(false);
    spinner.set_tooltip_text(Some("Working..."));

    let apply_spinner = busy::ring(14, false);
    apply_spinner.set_visible(false);
    apply_spinner.set_tooltip_text(Some("Applying the changed setting..."));

    let progress = gtk::ProgressBar::new();
    progress.set_visible(false);
    progress.set_width_request(1);
    progress.set_valign(gtk::Align::Center);

    let configure_btn = gtk::Button::with_label("Configure");
    let add_file_btn = gtk::Button::with_label("Add file");
    let refresh_btn = gtk::Button::builder()
        .label("Reload")
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Reload from disk")
        .build();
    let save_btn = gtk::Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    let rebuild_btn = gtk::Button::with_label(if remote {
        "Save & pre-build"
    } else {
        "Save & rebuild"
    });
    rebuild_btn.set_tooltip_text(Some(if remote {
        "Save, then pre-build this remote flake without activating it"
    } else {
        "Save, then rebuild this system"
    }));
    let git_btn = gtk::Button::builder()
        .label("Git sync")
        .icon_name("emblem-synchronizing-symbolic")
        .tooltip_text("Pull, commit local changes, and push")
        .build();
    let info_btn = gtk::Button::builder()
        .label("Query info")
        .icon_name("dialog-information-symbolic")
        .tooltip_text("Query nixd for types and descriptions of this menu")
        .build();

    let menu_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    menu_box.set_margin_top(6);
    menu_box.set_margin_bottom(6);
    menu_box.set_margin_start(6);
    menu_box.set_margin_end(6);

    let live_apply_switch = gtk::Switch::new();
    menu_box.append(&preference_row(
        "Apply changes immediately",
        "Run each option's applyCommand as soon as it changes",
        &live_apply_switch,
    ));
    let expand_details_switch = gtk::Switch::new();
    menu_box.append(&preference_row(
        "Expand setting details",
        "Show setting descriptions and import origins by default",
        &expand_details_switch,
    ));
    let auto_git_switch = gtk::Switch::new();
    menu_box.append(&preference_row(
        "Sync git on open and save",
        "Pull on open, then commit and push after saving",
        &auto_git_switch,
    ));

    for button in [&configure_btn, &add_file_btn, &refresh_btn, &info_btn] {
        button.set_halign(gtk::Align::Fill);
        menu_box.append(button);
    }
    let menu_popover = gtk::Popover::new();
    menu_popover.set_child(Some(&menu_box));
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("More actions")
        .build();
    menu_button.set_popover(Some(&menu_popover));
    for button in [&configure_btn, &add_file_btn, &refresh_btn, &info_btn] {
        let popover = menu_popover.clone();
        button.connect_clicked(move |_| popover.popdown());
    }

    let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bottom.set_margin_top(6);
    bottom.set_margin_bottom(6);
    bottom.set_margin_start(8);
    bottom.set_margin_end(8);
    bottom.append(&menu_button);
    bottom.append(&spinner);
    bottom.append(&apply_spinner);
    bottom.append(&status);
    bottom.append(&progress);
    bottom.append(&save_btn);
    bottom.append(&rebuild_btn);
    bottom.append(&git_btn);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&paned);
    body.append(&grid_view);

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&body));
    toolbar_view.add_bottom_bar(&bottom);

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("settings")
        .default_width(1180)
        .default_height(760)
        .content(&toolbar_view)
        .build();

    let page_pending = page_pattern.is_some();

    let app_state = Rc::new(App {
        window,
        remote,
        title,
        flake_combo,
        search,
        host_combo,
        system_toggle,
        advanced_toggle,
        list,
        list_scroll: list_scroll.clone(),
        sidebar_icons_only: Cell::new(false),
        paned,
        page_area,
        grid_view,
        grid_body,
        grid_scroller,
        grid_flow,
        grid_empty,
        grid_title,
        grid_back,
        grid_top,
        grid_all,
        view_mode: Cell::new(view_mode),
        grid_level: RefCell::new(view::GridLevel::Home),
        grid_last: RefCell::new(HashMap::new()),
        inputs_list,
        inputs_page,
        inputs_warning,
        grid_inputs_warning,
        showing_inputs: Cell::new(true),
        stack,
        nixd_banner,
        status,
        spinner,
        apply_spinner,
        progress,
        field_scrim,
        saving: Cell::new(false),
        busy_timer: RefCell::new(None),
        scans_in_flight: Cell::new(0),
        scan_epoch: Cell::new(0),
        package_service: PackageService::new(),
        plugin_registry: Rc::new(PluginRegistryState::new()),
        wallpaper_set: RefCell::new(None),
        wallpaper_pending: RefCell::new(HashMap::new()),
        wallpaper_loading: RefCell::new(HashSet::new()),
        wallpaper_generation: Cell::new(0),
        secureboot_state: RefCell::new(None),
        secureboot_pending: RefCell::new(Vec::new()),
        secureboot_loading: Cell::new(false),
        security_status_pending: RefCell::new(Vec::new()),
        security_status_loading: Cell::new(false),
        input_checks: RefCell::new(HashMap::new()),
        input_rows: RefCell::new(HashMap::new()),
        input_checking: Cell::new(false),
        input_check_epoch: Cell::new(0),
        input_check_cancel: RefCell::new(None),
        apply_state: ApplyState::new(),
        tx: tx.clone(),
        descriptors: RefCell::new(descriptors),
        descriptor_path,
        descriptor_error: RefCell::new(descriptor_error),
        descriptor_cache: Arc::new(Mutex::new(HashMap::new())),
        config: RefCell::new(loaded_config),
        base: RefCell::new(String::new()),
        scan: RefCell::new(None),
        targets: RefCell::new(Vec::new()),
        target: RefCell::new(String::new()),
        hosts: RefCell::new(Vec::new()),
        current_host: RefCell::new(String::new()),
        current_file: RefCell::new(String::new()),
        page_pattern: RefCell::new(page_pattern),
        page_pending: Cell::new(page_pending),
        flakes: RefCell::new(Vec::new()),
        pages: RefCell::new(Vec::new()),
        pages_ready: Cell::new(false),
        suggest_store: RefCell::new(None),
        suggest_parent: RefCell::new(None),
        suggest_cache: RefCell::new(HashMap::new()),
        system_only: Cell::new(false),
        advanced: Cell::new(false),
        manual_host: Cell::new(false),
        pending_rebuild: Cell::new(false),
        watchers: RefCell::new(Vec::new()),
    });
    {
        let app = app_state.clone();
        app_state
            .grid_back
            .connect_clicked(move |_| view::back(&app));
    }
    {
        let app = app_state.clone();
        app_state
            .grid_top
            .connect_clicked(move |_| view::home(&app));
    }
    {
        let app = app_state.clone();
        app_state
            .grid_all
            .connect_clicked(move |_| view::all_pages(&app));
    }
    {
        let app = app_state.clone();
        app_state
            .grid_flow
            .connect_child_activated(move |_, child| {
                view::activate_tile(&app, &child.widget_name())
            });
    }
    {
        let app = app_state.clone();
        app_state
            .grid_inputs_warning
            .connect_clicked(move |_| menu::show_inputs_page(&app));
    }
    view::init_view(&app_state);
    if view_mode == ViewMode::List {
        view::show_page(&app_state, inputs::INPUTS_PAGE);
    }
    {
        let app = app_state.clone();
        sidebar_toggle.connect_toggled(move |button| {
            let icons = button.is_active();
            app.sidebar_icons_only.set(icons);
            app.list_scroll
                .set_width_request(if icons { 60 } else { 220 });
            rebuild_menu_list(&app);
        });
    }

    {
        let config = app_state.config.borrow();
        live_apply_switch.set_active(config.live_apply);
        expand_details_switch.set_active(config.expand_details_by_default);
        auto_git_switch.set_active(config.auto_git_sync);
    }

    wire(
        &app_state,
        tx,
        &configure_btn,
        &add_file_btn,
        &refresh_btn,
        &save_btn,
        &rebuild_btn,
        &git_btn,
        &info_btn,
    );
    wire_preferences(
        &app_state,
        &live_apply_switch,
        &expand_details_switch,
        &auto_git_switch,
    );
    inputs::refresh(&app_state);
    {
        let app = app_state.clone();
        app_state
            .inputs_list
            .clone()
            .connect_row_activated(move |_, _| {
                app.page_pending.set(false);
                app.showing_inputs.set(true);
                app.list.unselect_all();
                view::show_page(&app, inputs::INPUTS_PAGE);
                inputs::refresh(&app);
            });
    }
    install_actions(&app_state);
    {
        let app = app_state.clone();
        app_state
            .window
            .clone()
            .connect_close_request(move |window| {
                if collect_edits(&app).is_empty() {
                    glib::Propagation::Proceed
                } else {
                    let window = window.clone();
                    run_changes_prompt(&app, Box::new(move || window.destroy()));
                    glib::Propagation::Stop
                }
            });
    }
    app_state
}

#[allow(clippy::too_many_arguments)]
fn wire(
    app: &Rc<App>,
    tx: &Tx,
    configure_btn: &gtk::Button,
    add_file_btn: &gtk::Button,
    refresh_btn: &gtk::Button,
    save_btn: &gtk::Button,
    rebuild_btn: &gtk::Button,
    git_btn: &gtk::Button,
    info_btn: &gtk::Button,
) {
    {
        let app = app.clone();
        let tx = tx.clone();
        app.flake_combo.clone().connect_changed(move |combo| {
            if let Some(index) = combo.active() {
                let path = app
                    .flakes
                    .borrow()
                    .get(index as usize)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                if !path.is_empty() {
                    combo.set_tooltip_text(Some(&path));
                    if path != app.base.borrow().as_str() {
                        open_flake(&app, &tx, &path);
                    }
                }
            }
        });
    }
    {
        let app = app.clone();
        app.host_combo.clone().connect_changed(move |combo| {
            app.manual_host.set(true);
            if let Some(host) = combo.active_text() {
                *app.current_host.borrow_mut() = host.to_string();
                rebuild_view(&app);
            }
        });
    }
    {
        let app = app.clone();
        app.system_toggle.clone().connect_toggled(move |btn| {
            app.system_only.set(btn.is_active());
            app.host_combo.set_visible(btn.is_active());
            rebuild_view(&app);
        });
    }
    {
        let app = app.clone();
        app.advanced_toggle.clone().connect_toggled(move |btn| {
            app.advanced.set(btn.is_active());
            rebuild_view(&app);
        });
    }
    {
        let app = app.clone();
        app.search.clone().connect_search_changed(move |_| {
            rebuild_menu_list(&app);
            apply_control_filter(&app);
            view::refresh_search(&app);
        });
    }
    {
        let app = app.clone();
        app.list.clone().connect_row_selected(move |_, row| {
            let Some(row) = row else {
                return;
            };
            let name = row.widget_name();
            if name.is_empty() {
                return;
            }
            if !app.pages_ready.get() {
                return;
            }
            app.page_pending.set(false);
            app.showing_inputs.set(false);
            app.inputs_list.unselect_all();
            ensure_page(&app, name.as_str());
            view::show_page(&app, name.as_str());
            *app.current_file.borrow_mut() = name.to_string();
            apply_control_filter(&app);
            query_current_page(&app, &app.tx);
        });
    }
    {
        let app = app.clone();
        configure_btn
            .clone()
            .connect_clicked(move |_| open_configure(&app));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        add_file_btn
            .clone()
            .connect_clicked(move |_| open_add_file(&app, &tx));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        refresh_btn
            .clone()
            .connect_clicked(move |_| reload(&app, &tx));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        save_btn
            .clone()
            .connect_clicked(move |_| save_all(&app, &tx, false));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        rebuild_btn
            .clone()
            .connect_clicked(move |_| save_all(&app, &tx, true));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        git_btn
            .clone()
            .connect_clicked(move |_| start_git_sync(&app, &tx));
    }
    {
        let app = app.clone();
        let tx = tx.clone();
        info_btn
            .clone()
            .connect_clicked(move |_| query_current_page(&app, &tx));
    }
}

fn wire_preferences(
    app: &Rc<App>,
    live_apply: &gtk::Switch,
    expand_details: &gtk::Switch,
    auto_git: &gtk::Switch,
) {
    {
        let app = app.clone();
        live_apply.connect_active_notify(move |switch| {
            app.config.borrow_mut().live_apply = switch.is_active();
            let _ = app.config.borrow().save();
            controls::refresh_live_markers(&app);
        });
    }
    {
        let app = app.clone();
        expand_details.connect_active_notify(move |switch| {
            let expanded = switch.is_active();
            app.config.borrow_mut().expand_details_by_default = expanded;
            let _ = app.config.borrow().save();
            controls::set_all_details_expanded(&app, expanded);
        });
    }
    {
        let app = app.clone();
        auto_git.connect_active_notify(move |switch| {
            app.config.borrow_mut().auto_git_sync = switch.is_active();
            let _ = app.config.borrow().save();
        });
    }
}

/// Register the window actions named in the design's shortcut table and bind
/// them to accelers on the application.
fn install_actions(app: &Rc<App>) {
    let tx = app.tx.clone();

    {
        let window = app.window.clone();
        let app = app.clone();
        let tx = tx.clone();
        let action = gio::SimpleAction::new("save", None);
        action.connect_activate(move |_, _| save_all(&app, &tx, false));
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let app = app.clone();
        let tx = tx.clone();
        let action = gio::SimpleAction::new("save-rebuild", None);
        action.connect_activate(move |_, _| save_all(&app, &tx, true));
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let app = app.clone();
        let tx = tx.clone();
        let action = gio::SimpleAction::new("reload", None);
        action.connect_activate(move |_, _| reload(&app, &tx));
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let app = app.clone();
        let action = gio::SimpleAction::new("focus-search", None);
        action.connect_activate(move |_, _| {
            app.search.grab_focus();
        });
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let app = app.clone();
        let action = gio::SimpleAction::new("discard", None);
        action.connect_activate(move |_, _| discard_changes(&app));
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let app = app.clone();
        let tx = tx.clone();
        let action = gio::SimpleAction::new("preview", None);
        action.connect_activate(move |_, _| preview_changes(&app, &tx));
        window.add_action(&action);
    }
    {
        let window = app.window.clone();
        let action = gio::SimpleAction::new("close", None);
        action.connect_activate(move |_, _| window.close());
        app.window.add_action(&action);
    }

    if let Some(application) = app.window.application() {
        application.set_accels_for_action("win.save", &["<Primary>s"]);
        application.set_accels_for_action("win.save-rebuild", &["<Primary><Shift>s"]);
        application.set_accels_for_action("win.reload", &["<Primary>r"]);
        application.set_accels_for_action("win.focus-search", &["<Primary>f"]);
        application.set_accels_for_action("win.discard", &["<Primary><Shift>r"]);
        application.set_accels_for_action("win.preview", &["<Primary>d"]);
        application.set_accels_for_action("win.close", &["Escape"]);
        application.set_accels_for_action("app.quit", &["<Primary>q"]);
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum WindowKey {
    Normal,
    Remote(String),
}

fn window_target(remote: Option<&str>) -> Result<(WindowKey, Option<String>), String> {
    let Some(path) = remote else {
        return Ok((WindowKey::Normal, None));
    };
    let canonical = std::fs::canonicalize(path)
        .map_err(|error| format!("cannot open --remote path {path}: {error}"))?;
    if !canonical.is_dir() {
        return Err(format!(
            "--remote path is not a directory: {}",
            canonical.display()
        ));
    }
    let path = canonical.display().to_string();
    Ok((WindowKey::Remote(path.clone()), Some(path)))
}

fn spawn_window_pump(ui: &Rc<App>, rx: async_channel::Receiver<Msg>) {
    let weak = Rc::downgrade(ui);
    glib::MainContext::default().spawn_local(async move {
        while let Ok(msg) = rx.recv().await {
            let Some(app) = weak.upgrade() else {
                break;
            };
            let tx = app.tx.clone();
            handle_msg(&app, &tx, msg);
        }
    });
}

fn ensure_window(
    application: &adw::Application,
    windows: &Rc<RefCell<HashMap<WindowKey, Rc<App>>>>,
    key: WindowKey,
    remote_path: Option<String>,
    page_pattern: Option<Regex>,
    descriptors_path: Option<String>,
    view: Option<ViewMode>,
) -> Rc<App> {
    if let Some(ui) = windows.borrow().get(&key) {
        return ui.clone();
    }
    let (tx, rx) = async_channel::unbounded::<Msg>();
    let ui = build_ui(
        application,
        &tx,
        page_pattern,
        descriptors_path,
        view,
        remote_path.is_some(),
    );
    windows.borrow_mut().insert(key.clone(), ui.clone());
    spawn_window_pump(&ui, rx);
    let close_windows = windows.clone();
    let close_key = key;
    let close_ui = Rc::downgrade(&ui);
    ui.window.connect_destroy(move |_| {
        let empty = {
            let mut open = close_windows.borrow_mut();
            open.remove(&close_key);
            open.is_empty()
        };
        if let Some(app) = close_ui.upgrade() {
            app.watchers.borrow_mut().clear();
        }
        if empty {
            crate::nixd::shutdown_nixd();
        }
    });
    if let Some(path) = remote_path {
        open_flake(&ui, &ui.tx, &path);
        populate_remote_flake(&ui, &path);
    } else if let Some(path) = populate_flakes(&ui) {
        open_flake(&ui, &ui.tx, &path);
    } else {
        ui.status.set_text(NO_FLAKE_STATUS);
    }
    ui
}

/// Drop the program name from a forwarded command line, if GLib kept it.
fn forwarded_args(args: Vec<std::ffi::OsString>) -> Vec<String> {
    let mut args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let has_program_name = args
        .first()
        .map(|first| !first.starts_with('-'))
        .unwrap_or(false);
    if has_program_name {
        args.remove(0);
    }
    args
}

pub fn run(app: &adw::Application) -> glib::ExitCode {
    crate::nixd::init();
    let windows: Rc<RefCell<HashMap<WindowKey, Rc<App>>>> = Rc::new(RefCell::new(HashMap::new()));

    {
        let windows = windows.clone();
        app.connect_command_line(move |application, command_line| {
            let parsed = cli::LaunchArgs::parse(forwarded_args(command_line.arguments()));
            let (page_pattern, descriptors_path, view, remote) = match parsed {
                Ok(args) => (args.page, args.descriptors, args.view, args.remote),
                Err(error) => {
                    eprintln!("nix-settings-gui: {error}");
                    command_line.set_exit_status(2);
                    return 2;
                }
            };
            let (key, remote_path) = match window_target(remote.as_deref()) {
                Ok(target) => target,
                Err(error) => {
                    eprintln!("nix-settings-gui: {error}");
                    command_line.set_exit_status(2);
                    return 2;
                }
            };
            let ui = ensure_window(
                application,
                &windows,
                key,
                remote_path,
                page_pattern.clone(),
                descriptors_path,
                view,
            );
            if let Some(mode) = view {
                view::set_view_mode(&ui, mode);
            }
            match page_pattern {
                Some(pattern) => apply_page_pattern(&ui, &pattern),
                None => ui.window.present(),
            }
            command_line.set_exit_status(0);
            0
        });
    }

    {
        let windows = windows.clone();
        app.connect_activate(move |application| {
            let ui = ensure_window(
                application,
                &windows,
                WindowKey::Normal,
                None,
                None,
                None,
                None,
            );
            ui.window.present();
        });
    }

    app.run()
}

#[cfg(test)]
mod tests {
    use super::{forwarded_args, window_target, WindowKey};
    use std::ffi::OsString;

    #[test]
    fn normal_launch_uses_the_normal_window_key() {
        assert_eq!(window_target(None).unwrap(), (WindowKey::Normal, None));
    }

    #[test]
    fn remote_launch_uses_one_canonical_path_key() {
        let root = std::env::temp_dir().join(format!(
            "nsg-window-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("device")).unwrap();
        let path = root.join("device");
        let raw = path.display().to_string();
        let canonical = std::fs::canonicalize(&path).unwrap().display().to_string();
        let (first_key, first_path) = window_target(Some(&raw)).unwrap();
        let (second_key, second_path) = window_target(Some(&raw)).unwrap();
        assert_eq!(first_key, WindowKey::Remote(canonical.clone()));
        assert_eq!(first_key, second_key);
        assert_eq!(first_path.as_deref(), Some(canonical.as_str()));
        assert_eq!(second_path, first_path);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn remote_launch_rejects_a_missing_path() {
        let error = window_target(Some("/nonexistent/nsg/remote")).unwrap_err();
        assert!(error.contains("cannot open --remote path"), "{error}");
    }

    #[test]
    // INVENTORY: cli.6.3
    fn drops_a_forwarded_program_name() {
        let args = forwarded_args(vec![
            OsString::from("/usr/bin/nix-settings-gui"),
            OsString::from("--page"),
            OsString::from("Theme"),
        ]);
        assert_eq!(args, vec!["--page".to_string(), "Theme".to_string()]);
    }

    #[test]
    // INVENTORY: cli.6.4
    fn drops_a_forwarded_symlink_name() {
        let args = forwarded_args(vec![OsString::from("nsg"), OsString::from("--page")]);
        assert_eq!(args, vec!["--page".to_string()]);
    }

    #[test]
    // INVENTORY: cli.6.5
    fn keeps_flags_when_the_program_name_is_absent() {
        let args = forwarded_args(vec![OsString::from("--page"), OsString::from("Theme")]);
        assert_eq!(args, vec!["--page".to_string(), "Theme".to_string()]);
    }

    // INVENTORY: descriptors.1.1
    #[test]
    fn t_descriptors_1_1_a_descriptors_path_is_loaded() {
        assert_eq!(
            super::resolve_descriptor_path(Some("/tmp/descriptors.json"), None).as_deref(),
            Some("/tmp/descriptors.json")
        );
    }

    // INVENTORY: descriptors.1.2
    #[test]
    fn t_descriptors_1_2_nsg_descriptors_is_used_when_the_flag() {
        assert_eq!(
            super::resolve_descriptor_path(None, Some("/tmp/env.json")).as_deref(),
            Some("/tmp/env.json")
        );
    }

    // INVENTORY: descriptors.1.3
    #[test]
    fn t_descriptors_1_3_a_flag_path_wins_over_the_environment() {
        assert_eq!(
            super::resolve_descriptor_path(Some("/tmp/flag.json"), Some("/tmp/env.json"))
                .as_deref(),
            Some("/tmp/flag.json")
        );
    }

    // INVENTORY: cli.3.4
    #[test]
    fn t_cli_3_4_a_flag_path_wins_over_nsg_descriptors() {
        assert_eq!(
            super::resolve_descriptor_path(Some("/tmp/flag.json"), Some("/tmp/env.json"))
                .as_deref(),
            Some("/tmp/flag.json")
        );
    }

    // INVENTORY: cli.3.5
    #[test]
    fn t_cli_3_5_an_empty_flag_value_falls_back_to() {
        assert_eq!(
            super::resolve_descriptor_path(Some("  "), Some("/tmp/env.json")).as_deref(),
            Some("/tmp/env.json")
        );
    }

    // INVENTORY: cli.3.6
    #[test]
    fn t_cli_3_6_an_empty_environment_value_is_treated_as() {
        assert!(super::resolve_descriptor_path(None, Some(" ")).is_none());
        assert!(super::resolve_descriptor_path(Some(""), Some("")).is_none());
    }

    // INVENTORY: descriptors.1.4
    #[test]
    fn t_descriptors_1_4_an_empty_flag_value_is_ignored() {
        assert_eq!(
            super::resolve_descriptor_path(Some("  "), Some("/tmp/env.json")).as_deref(),
            Some("/tmp/env.json")
        );
    }

    // INVENTORY: descriptors.1.5
    #[test]
    fn t_descriptors_1_5_with_neither_source_the_feature_is_inert() {
        assert_eq!(super::resolve_descriptor_path(None, None), None);
        let (descriptors, error) = super::load_descriptors(None);
        assert!(descriptors.is_empty());
        assert!(error.is_none());
    }

    // INVENTORY: descriptors.1.6
    #[test]
    fn t_descriptors_1_6_a_load_failure_is_reported_in_the() {
        let (descriptors, error) =
            super::load_descriptors(Some("/nonexistent/nsg/descriptors.json"));
        assert!(descriptors.is_empty());
        assert!(error.unwrap().contains("cannot read descriptor file"));
    }
}
