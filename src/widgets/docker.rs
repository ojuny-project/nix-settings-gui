use super::basic::build_list;
use super::basic::build_raw;
use super::context::ChangeHook;
use super::editor::Editor;
use super::nix::{attr_key, entry_text, parse_string_literal, quote, truthy};
use crate::dsl::OptionSpec;
use crate::model::Record;
use crate::scan;
use crate::value;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub(crate) struct ContainerSchema {
    pub(crate) image: String,
    pub(crate) ports: String,
    pub(crate) volumes: String,
    pub(crate) environment: String,
    pub(crate) auto_start: String,
    pub(crate) auto_start_default: bool,
}

impl Default for ContainerSchema {
    fn default() -> Self {
        Self {
            image: "image".to_string(),
            ports: "ports".to_string(),
            volumes: "volumes".to_string(),
            environment: "environment".to_string(),
            auto_start: "autoStart".to_string(),
            auto_start_default: true,
        }
    }
}

impl ContainerSchema {
    pub(crate) fn from_spec(spec: &OptionSpec) -> Self {
        let default = Self::default();
        Self {
            image: spec.container_image.clone().unwrap_or(default.image),
            ports: spec.container_ports.clone().unwrap_or(default.ports),
            volumes: spec.container_volumes.clone().unwrap_or(default.volumes),
            environment: spec
                .container_environment
                .clone()
                .unwrap_or(default.environment),
            auto_start: spec
                .container_auto_start
                .clone()
                .unwrap_or(default.auto_start),
            auto_start_default: spec
                .container_auto_start_default
                .unwrap_or(default.auto_start_default),
        }
    }

    fn has_auto_start(&self) -> bool {
        !self.auto_start.trim().is_empty()
    }

    fn field_names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for name in [
            &self.image,
            &self.ports,
            &self.volumes,
            &self.environment,
            &self.auto_start,
        ] {
            if !name.trim().is_empty() {
                names.push(name.as_str());
            }
        }
        names
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ContainerFields {
    pub name: String,
    pub image: String,
    pub ports: Vec<String>,
    pub volumes: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub auto_start: bool,
    pub extras: String,
    pub image_present: bool,
    pub ports_present: bool,
    pub volumes_present: bool,
    pub environment_present: bool,
    pub auto_start_present: bool,
}

#[derive(Clone)]
pub(crate) struct EnvRow {
    key: gtk::Entry,
    value: gtk::Entry,
    row: gtk::Box,
}

#[derive(Clone)]
pub(crate) struct DockerRow {
    pub(crate) key: gtk::Entry,
    pub(crate) image: gtk::Entry,
    pub(crate) ports: Editor,
    pub(crate) volumes: Editor,
    pub(crate) environment: Rc<RefCell<Vec<EnvRow>>>,
    pub(crate) auto_start: gtk::Switch,
    pub(crate) extras: gtk::TextView,
    pub(crate) remove: gtk::Button,
    pub(crate) expander: gtk::Expander,
    pub(crate) orig: ContainerFields,
    pub(crate) schema: ContainerSchema,
}

impl DockerRow {
    fn read_fields(&self) -> ContainerFields {
        let ports = list_values(&self.ports);
        let volumes = list_values(&self.volumes);
        let environment: Vec<(String, String)> = self
            .environment
            .borrow()
            .iter()
            .map(|row| {
                (
                    row.key.text().trim().to_string(),
                    row.value.text().to_string(),
                )
            })
            .filter(|(key, _)| !key.is_empty())
            .collect();
        let auto_start = self.auto_start.is_active();
        ContainerFields {
            name: self.key.text().trim().to_string(),
            image: self.image.text().to_string(),
            image_present: !self.image.text().trim().is_empty(),
            ports_present: self.orig.ports_present || !ports.is_empty(),
            volumes_present: self.orig.volumes_present || !volumes.is_empty(),
            environment_present: self.orig.environment_present || !environment.is_empty(),
            auto_start_present: self.orig.auto_start_present
                || (self.schema.has_auto_start() && auto_start != self.schema.auto_start_default),
            ports,
            volumes,
            environment,
            auto_start,
            extras: text_of(&self.extras),
        }
    }
}

impl ContainerFields {
    fn new(name: String, schema: &ContainerSchema) -> Self {
        Self {
            name,
            auto_start: schema.auto_start_default,
            auto_start_present: schema.has_auto_start(),
            ..Self::default()
        }
    }
}

fn list_values(editor: &Editor) -> Vec<String> {
    let Editor::List { entries, .. } = editor else {
        return Vec::new();
    };
    entries
        .borrow()
        .iter()
        .map(|entry| parse_string_literal(&entry.text()))
        .filter(|item| !item.is_empty())
        .collect()
}

fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

fn string_list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| quote(item)).collect();
    format!("[ {} ]", quoted.join(" "))
}

fn dotted_key(segments: &[String]) -> String {
    segments
        .iter()
        .map(|segment| attr_key(segment))
        .collect::<Vec<_>>()
        .join(".")
}

#[allow(dead_code)]
pub(crate) fn scan_containers(value_text: &str) -> Vec<ContainerFields> {
    scan_containers_with(value_text, &ContainerSchema::default())
}

pub(crate) fn scan_containers_with(
    value_text: &str,
    schema: &ContainerSchema,
) -> Vec<ContainerFields> {
    scan::scan_value_direct(value_text)
        .into_iter()
        .filter(|record| record.segments.len() == 1)
        .map(|record| scan_container(&record.segments[0], &record.value, schema))
        .collect()
}

fn scan_container(name: &str, value_text: &str, schema: &ContainerSchema) -> ContainerFields {
    let mut fields = ContainerFields {
        name: name.to_string(),
        auto_start: schema.auto_start_default,
        ..ContainerFields::default()
    };
    if value::classify(value_text) != value::ValueKind::AttrSet {
        fields.extras = value_text.trim().to_string();
        return fields;
    }
    for record in scan::scan_value_direct(value_text) {
        let key = record.segments.join(".");
        if key == schema.image {
            fields.image = entry_text(&record.value);
            fields.image_present = true;
        } else if key == schema.ports {
            fields.ports = parse_string_list(&record.value);
            fields.ports_present = true;
        } else if key == schema.volumes {
            fields.volumes = parse_string_list(&record.value);
            fields.volumes_present = true;
        } else if key == schema.environment {
            fields.environment = scan_environment(&record.value);
            fields.environment_present = true;
        } else if key == schema.auto_start {
            fields.auto_start = truthy(&record.value);
            fields.auto_start_present = true;
        } else {
            fields.extras.push_str(&format!(
                "{} = {}; ",
                dotted_key(&record.segments),
                record.value.trim()
            ));
        }
    }
    fields.extras = fields.extras.trim().to_string();
    fields
}

fn scan_environment(value_text: &str) -> Vec<(String, String)> {
    if value::classify(value_text) != value::ValueKind::AttrSet {
        return Vec::new();
    }
    scan::scan_value_direct(value_text)
        .into_iter()
        .map(|record| {
            (
                dotted_key(&record.segments),
                parse_string_literal(&record.value),
            )
        })
        .collect()
}

fn parse_string_list(value_text: &str) -> Vec<String> {
    value::list_items(value_text)
        .unwrap_or_default()
        .into_iter()
        .map(|item| parse_string_literal(&item))
        .filter(|item| !item.is_empty())
        .collect()
}

/// Render the whole editor back to a container attribute set.
#[allow(dead_code)]
pub(crate) fn serialize_containers(containers: &[ContainerFields]) -> String {
    serialize_containers_with(containers, &ContainerSchema::default())
}

pub(crate) fn serialize_containers_with(
    containers: &[ContainerFields],
    schema: &ContainerSchema,
) -> String {
    let mut entries = Vec::new();
    for container in containers {
        let mut fields = Vec::new();
        if !schema.image.trim().is_empty() && container.image_present {
            fields.push(format!(
                "{} = {};",
                attr_key(&schema.image),
                quote(&container.image)
            ));
        }
        if !schema.ports.trim().is_empty() && container.ports_present {
            fields.push(format!(
                "{} = {};",
                attr_key(&schema.ports),
                string_list(&container.ports)
            ));
        }
        if !schema.volumes.trim().is_empty() && container.volumes_present {
            fields.push(format!(
                "{} = {};",
                attr_key(&schema.volumes),
                string_list(&container.volumes)
            ));
        }
        if !schema.environment.trim().is_empty() && container.environment_present {
            let environment: Vec<String> = container
                .environment
                .iter()
                .map(|(key, value)| format!("{} = {};", attr_key(key), quote(value)))
                .collect();
            fields.push(format!(
                "{} = {{ {} }};",
                attr_key(&schema.environment),
                environment.join(" ")
            ));
        }
        if schema.has_auto_start() && container.auto_start_present {
            fields.push(format!(
                "{} = {};",
                attr_key(&schema.auto_start),
                container.auto_start
            ));
        }
        let extras = container.extras.trim();
        if !extras.is_empty() {
            fields.push(extras.to_string());
        }
        entries.push(format!(
            "{} = {{ {} }};",
            attr_key(container.name.trim()),
            fields.join(" ")
        ));
    }
    format!("{{ {} }}", entries.join(" "))
}

pub(crate) fn docker_nix(editor: &Editor) -> String {
    let Editor::Docker { rows, .. } = editor else {
        return "{ }".to_string();
    };
    let rows = rows.borrow();
    let schema = rows
        .first()
        .map(|row| row.schema.clone())
        .unwrap_or_default();
    let containers: Vec<ContainerFields> = rows.iter().map(DockerRow::read_fields).collect();
    serialize_containers_with(&containers, &schema)
}

pub(crate) fn docker_unchanged(rows: &Rc<RefCell<Vec<DockerRow>>>, orig_count: usize) -> bool {
    let rows = rows.borrow();
    rows.len() == orig_count && rows.iter().all(|row| row.read_fields() == row.orig)
}

/// Build the container list editor. Every container is an expander with the
/// configured image, port, volume, environment, and auto-start fields.
pub(crate) fn build_docker(record: &Record) -> Editor {
    let schema = ContainerSchema::from_spec(&record.spec);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_hexpand(true);

    let fields_text = schema.field_names().join(", ");
    let hint_text = if fields_text.is_empty() {
        "Manage the declarative containers.".to_string()
    } else {
        format!("Manage the declarative containers. Each container writes {fields_text}.")
    };
    let hint = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .label(&hint_text)
        .css_classes(["dim-label", "caption"])
        .build();
    root.append(&hint);

    let rows_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    rows_box.set_hexpand(true);
    root.append(&rows_box);

    let rows: Rc<RefCell<Vec<DockerRow>>> = Rc::new(RefCell::new(Vec::new()));
    let on_change: ChangeHook = Rc::new(RefCell::new(None));
    let notify = super::submodule::hook_notify(&on_change);

    let scans = scan_containers_with(&record.value, &schema);
    let orig_count = scans.len();
    for scan in scans {
        let row = make_docker_row(scan, &schema, &rows_box, &rows, &notify);
        rows_box.append(&row.expander);
        rows.borrow_mut().push(row);
    }

    let add = gtk::Button::with_label("Add container");
    add.set_halign(gtk::Align::Start);
    {
        let rows_box = rows_box.clone();
        let rows = rows.clone();
        let notify = notify.clone();
        let schema = schema.clone();
        add.connect_clicked(move |_| {
            let name = unique_container_name(&rows.borrow());
            let row = make_docker_row(
                ContainerFields::new(name, &schema),
                &schema,
                &rows_box,
                &rows,
                &notify,
            );
            rows_box.append(&row.expander);
            rows.borrow_mut().push(row);
            notify();
        });
    }
    root.append(&add);

    Editor::Docker {
        root,
        rows,
        on_change,
        orig_count,
    }
}

fn unique_container_name(rows: &[DockerRow]) -> String {
    let names: Vec<String> = rows
        .iter()
        .map(|row| row.key.text().trim().to_string())
        .collect();
    next_container_name(&names)
}

fn next_container_name(names: &[String]) -> String {
    let mut index = 1;
    loop {
        let candidate = if index == 1 {
            "container".to_string()
        } else {
            format!("container{index}")
        };
        if !names.iter().any(|name| name == &candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn make_docker_row(
    fields: ContainerFields,
    schema: &ContainerSchema,
    rows_box: &gtk::Box,
    rows: &Rc<RefCell<Vec<DockerRow>>>,
    notify: &Rc<dyn Fn()>,
) -> DockerRow {
    let orig = fields.clone();
    let expander = gtk::Expander::new(Some(&fields.name));
    expander.set_expanded(true);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    content.set_margin_start(6);
    content.set_margin_end(6);

    let key = gtk::Entry::new();
    key.set_text(&fields.name);
    key.set_hexpand(true);
    let remove = gtk::Button::from_icon_name("user-trash-symbolic");
    remove.add_css_class("flat");
    remove.set_tooltip_text(Some("Remove container"));
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    header.append(&key);
    header.append(&remove);
    content.append(&header);

    {
        let expander = expander.clone();
        let notify = notify.clone();
        key.connect_changed(move |entry| {
            expander.set_label(Some(&entry.text()));
            notify();
        });
    }

    let image = gtk::Entry::new();
    image.set_text(&fields.image);
    image.set_hexpand(true);
    if !schema.image.trim().is_empty() {
        content.append(&field_block("Image", &image));
    }

    let ports = build_list(&string_list(&fields.ports), false, None, true);
    ports.connect_changed(notify);
    if !schema.ports.trim().is_empty() {
        content.append(&field_block("Ports", &ports.root()));
    }

    let volumes = build_list(&string_list(&fields.volumes), false, None, true);
    volumes.connect_changed(notify);
    if !schema.volumes.trim().is_empty() {
        content.append(&field_block("Volumes", &volumes.root()));
    }

    let environment: Rc<RefCell<Vec<EnvRow>>> = Rc::new(RefCell::new(Vec::new()));
    let environment_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    for (name, value) in &fields.environment {
        let row = env_row(name, value, &environment_box, &environment, notify);
        environment_box.append(&row.row);
        environment.borrow_mut().push(row);
    }
    let add_environment = gtk::Button::with_label("Add environment variable");
    add_environment.set_halign(gtk::Align::Start);
    {
        let environment_box = environment_box.clone();
        let environment = environment.clone();
        let notify = notify.clone();
        add_environment.connect_clicked(move |_| {
            let row = env_row("", "", &environment_box, &environment, &notify);
            environment_box.append(&row.row);
            environment.borrow_mut().push(row);
            notify();
        });
    }
    environment_box.append(&add_environment);
    if !schema.environment.trim().is_empty() {
        content.append(&field_block("Environment", &environment_box));
    }

    let auto_start = gtk::Switch::new();
    auto_start.set_active(fields.auto_start);
    auto_start.set_halign(gtk::Align::Start);
    if schema.has_auto_start() {
        content.append(&field_block("Start at boot", &auto_start));
    }

    let (extras, extras_root) = build_raw(
        &fields.extras,
        &OptionSpec {
            rows: Some(3),
            ..OptionSpec::default()
        },
    );
    content.append(&field_block("Extra options", &extras_root));

    expander.set_child(Some(&content));

    let row = DockerRow {
        key,
        image,
        ports,
        volumes,
        environment,
        auto_start,
        extras,
        remove,
        expander,
        orig,
        schema: schema.clone(),
    };
    connect_docker_row(&row, notify);

    {
        let rows = rows.clone();
        let rows_box = rows_box.clone();
        let notify = notify.clone();
        let key = row.key.clone();
        let expander = row.expander.clone();
        row.remove.connect_clicked(move |_| {
            rows_box.remove(&expander);
            rows.borrow_mut().retain(|row| row.key != key);
            notify();
        });
    }

    row
}

fn env_row(
    name: &str,
    initial_value: &str,
    environment_box: &gtk::Box,
    environment: &Rc<RefCell<Vec<EnvRow>>>,
    notify: &Rc<dyn Fn()>,
) -> EnvRow {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let key = gtk::Entry::new();
    key.set_text(name);
    key.set_width_chars(20);
    key.set_placeholder_text(Some("NAME"));
    let value = gtk::Entry::new();
    value.set_text(initial_value);
    value.set_hexpand(true);
    value.set_placeholder_text(Some("value"));
    let remove = gtk::Button::with_label("Remove");
    row.append(&key);
    row.append(&value);
    row.append(&remove);
    for entry in [&key, &value] {
        let notify = notify.clone();
        entry.connect_changed(move |_| notify());
    }
    {
        let environment_box = environment_box.clone();
        let environment = environment.clone();
        let notify = notify.clone();
        let row_widget = row.clone();
        let key = key.clone();
        remove.connect_clicked(move |_| {
            environment_box.remove(&row_widget);
            environment.borrow_mut().retain(|row| row.key != key);
            notify();
        });
    }
    EnvRow { key, value, row }
}

fn connect_docker_row(row: &DockerRow, notify: &Rc<dyn Fn()>) {
    {
        let notify = notify.clone();
        row.image.connect_changed(move |_| notify());
    }
    {
        let notify = notify.clone();
        row.auto_start.connect_active_notify(move |_| notify());
    }
    {
        let notify = notify.clone();
        row.extras.buffer().connect_changed(move |_| notify());
    }
}

fn field_block(label: &str, child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let caption = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .css_classes(["dim-label", "caption"])
        .build();
    block.append(&caption);
    block.append(child);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        web = {
            image = "nginx:latest";
            ports = [ "127.0.0.1:8080:80" ];
            volumes = [ "html:/usr/share/nginx/html" ];
            environment = { TZ = "Europe/Amsterdam"; };
            autoStart = true;
        };
        db = {
            image = "postgres:16";
            ports = [ ];
            volumes = [ "pgdata:/var/lib/postgresql/data" ];
            environment = { POSTGRES_DB = "app"; };
            autoStart = false;
        };
    }"#;

    #[test]
    fn scans_container_fields() {
        let containers = scan_containers(SAMPLE);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "web");
        assert_eq!(containers[0].image, "nginx:latest");
        assert_eq!(containers[0].ports, vec!["127.0.0.1:8080:80"]);
        assert_eq!(containers[0].volumes, vec!["html:/usr/share/nginx/html"]);
        assert_eq!(
            containers[0].environment,
            vec![("TZ".to_string(), "Europe/Amsterdam".to_string())]
        );
        assert!(containers[0].auto_start);
        assert!(!containers[1].auto_start);
    }

    #[test]
    // INVENTORY: docker.2.1
    // INVENTORY: docker.2.2
    // INVENTORY: docker.2.3
    // INVENTORY: docker.2.4
    // INVENTORY: docker.2.6
    fn serializes_and_rescans_the_same_containers() {
        let containers = scan_containers(SAMPLE);
        let nix = serialize_containers(&containers);
        assert!(nix.contains("web = {"));
        assert!(nix.contains("image = \"nginx:latest\";"));
        assert!(nix.contains("ports = [ \"127.0.0.1:8080:80\" ];"));
        assert!(nix.contains("environment = { TZ = \"Europe/Amsterdam\"; };"));
        assert!(nix.contains("autoStart = false;"));
        let round_trip = scan_containers(&nix);
        assert_eq!(round_trip, containers);
    }

    #[test]
    // INVENTORY: docker.1.8
    fn keeps_unknown_container_fields() {
        let containers = scan_containers("{ web = { image = \"nginx\"; user = \"1000:1000\"; }; }");
        assert!(containers[0].extras.contains("user = \"1000:1000\";"));
        let nix = serialize_containers(&containers);
        assert!(nix.contains("user = \"1000:1000\";"));
    }

    #[test]
    // INVENTORY: docker.1.7
    fn keeps_absent_fields_absent() {
        let containers = scan_containers("{ web = { image = \"nginx\"; }; }");
        let nix = serialize_containers(&containers);
        assert!(nix.contains("image = \"nginx\";"));
        assert!(!nix.contains("ports ="));
        assert!(!nix.contains("volumes ="));
        assert!(!nix.contains("environment ="));
        assert!(!nix.contains("autoStart ="));
    }

    #[test]
    // INVENTORY: docker.1.1
    fn default_field_names_match_the_declarative_schema() {
        let schema = ContainerSchema::default();
        assert_eq!(schema.image, "image");
        assert_eq!(schema.ports, "ports");
        assert_eq!(schema.volumes, "volumes");
        assert_eq!(schema.environment, "environment");
        assert_eq!(schema.auto_start, "autoStart");
        assert_eq!(
            schema.field_names(),
            ["image", "ports", "volumes", "environment", "autoStart"]
        );
    }

    #[test]
    // INVENTORY: docker.1.3
    fn an_empty_field_name_hides_that_field() {
        let schema = ContainerSchema {
            ports: "".to_string(),
            auto_start: " ".to_string(),
            ..ContainerSchema::default()
        };
        assert!(!schema.field_names().contains(&"ports"));
        let containers = vec![ContainerFields {
            name: "web".into(),
            image: "nginx".into(),
            image_present: true,
            ports: vec!["8080:80".into()],
            ports_present: true,
            auto_start: true,
            auto_start_present: true,
            ..ContainerFields::default()
        }];
        let nix = serialize_containers_with(&containers, &schema);
        assert!(!nix.contains("ports ="), "{nix}");
        assert!(!nix.contains("autoStart ="), "{nix}");
    }

    #[test]
    // INVENTORY: docker.1.9
    fn empty_port_volume_and_environment_rows_are_dropped() {
        assert_eq!(parse_string_list("[ \"\" \"8080:80\" ]"), ["8080:80"]);
        let containers = vec![ContainerFields {
            name: "web".into(),
            image: "nginx".into(),
            image_present: true,
            ports: parse_string_list("[ \"\" \"8080:80\" ]"),
            ports_present: true,
            volumes: parse_string_list("[ \"\" ]"),
            volumes_present: true,
            environment: vec![("TZ".into(), "UTC".into())],
            environment_present: true,
            ..ContainerFields::default()
        }];
        let nix = serialize_containers(&containers);
        assert!(nix.contains("ports = [ \"8080:80\" ];"), "{nix}");
        assert!(nix.contains("volumes = [  ];"), "{nix}");
        assert!(nix.contains("environment = { TZ = \"UTC\"; };"), "{nix}");
    }

    #[test]
    // INVENTORY: docker.2.5
    fn non_identifier_environment_keys_are_quoted() {
        let containers = vec![ContainerFields {
            name: "web".into(),
            environment: vec![("bad key".into(), "x".into())],
            environment_present: true,
            ..ContainerFields::default()
        }];
        let nix = serialize_containers(&containers);
        assert!(nix.contains("\"bad key\" = \"x\";"), "{nix}");
    }

    #[test]
    // INVENTORY: docker.2.7
    fn an_empty_container_set_writes_an_empty_set() {
        assert_eq!(serialize_containers(&[]), "{  }");
        assert_eq!(serialize_containers(&[]).trim(), "{  }");
    }

    #[test]
    // INVENTORY: docker.2.8
    fn auto_start_is_omitted_when_its_field_is_hidden() {
        let schema = ContainerSchema {
            auto_start: String::new(),
            ..ContainerSchema::default()
        };
        let containers = vec![ContainerFields {
            name: "web".into(),
            auto_start: true,
            auto_start_present: true,
            ..ContainerFields::default()
        }];
        let nix = serialize_containers_with(&containers, &schema);
        assert!(!nix.contains("autoStart"), "{nix}");
    }

    #[test]
    // INVENTORY: docker.1.2
    fn supports_custom_field_names() {
        let schema = ContainerSchema {
            image: "image".into(),
            ports: "publishedPorts".into(),
            volumes: "mounts".into(),
            environment: "env".into(),
            auto_start: "enabled".into(),
            auto_start_default: false,
        };
        let text = "{ web = { image = \"nginx\"; publishedPorts = [ \"8080:80\" ]; env = { A = \"b\"; }; enabled = true; }; }";
        let containers = scan_containers_with(text, &schema);
        assert_eq!(containers[0].ports, vec!["8080:80"]);
        assert!(containers[0].auto_start);
        let nix = serialize_containers_with(&containers, &schema);
        assert!(nix.contains("publishedPorts = [ \"8080:80\" ];"));
        assert!(nix.contains("env = { A = \"b\"; };"));
        assert!(nix.contains("enabled = true;"));
        let round_trip = scan_containers_with(&nix, &schema);
        assert_eq!(round_trip, containers);
    }

    #[test]
    // INVENTORY: docker.1.4
    fn t_docker_1_4_add_appends_a_unique_container_with_the_configured_default() {
        assert_eq!(next_container_name(&[]), "container");
        assert_eq!(
            next_container_name(&["container".to_string(), "container2".to_string()]),
            "container3"
        );
        let schema = ContainerSchema {
            auto_start_default: false,
            ..ContainerSchema::default()
        };
        let fields = ContainerFields::new("container".to_string(), &schema);
        assert_eq!(fields.name, "container");
        assert!(!fields.auto_start);
        assert!(fields.auto_start_present);
        let nix = serialize_containers_with(&[fields], &schema);
        assert!(nix.contains("container = {"), "{nix}");
        assert!(nix.contains("autoStart = false;"), "{nix}");
    }

    #[test]
    // INVENTORY: docker.1.5
    fn t_docker_1_5_each_container_edits_image_ports_volumes_environment_and_autostart() {
        let mut fields = scan_containers(SAMPLE);
        let edited = &mut fields[0];
        edited.image = "nginx:1.29".to_string();
        edited.ports = vec!["8080:80".to_string()];
        edited.volumes = vec!["conf:/etc/nginx".to_string()];
        edited.environment = vec![("TZ".to_string(), "UTC".to_string())];
        edited.auto_start = false;
        let nix = serialize_containers(&fields);
        let rescanned = scan_containers(&nix);
        assert_eq!(rescanned[0].image, "nginx:1.29");
        assert_eq!(rescanned[0].ports, ["8080:80"]);
        assert_eq!(rescanned[0].volumes, ["conf:/etc/nginx"]);
        assert_eq!(
            rescanned[0].environment,
            [("TZ".to_string(), "UTC".to_string())]
        );
        assert!(!rescanned[0].auto_start);
    }

    #[test]
    // INVENTORY: docker.1.6
    fn t_docker_1_6_remove_drops_the_container_from_the_serialized_set() {
        let mut fields = scan_containers(SAMPLE);
        fields.retain(|container| container.name != "web");
        let nix = serialize_containers(&fields);
        assert!(!nix.contains("web = {"), "{nix}");
        assert!(nix.contains("db = {"), "{nix}");
        assert_eq!(scan_containers(&nix).len(), 1);
    }
}
