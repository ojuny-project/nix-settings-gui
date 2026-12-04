//! Read-only metadata for non-GTK frontends.

use serde_json::{json, Value};

/// Provider choices for the menu widget. `top_level` hides Apps List, which is
/// only valid on a top-level menu entry.
pub fn menu_providers(top_level: bool) -> Value {
    let providers: Vec<Value> = crate::widgets::names::MENU_PROVIDERS
        .iter()
        .filter(|choice| top_level || choice.provider != "apps")
        .map(|choice| {
            json!({
                "label": choice.label,
                "provider": choice.provider,
                "fields": choice.fields,
            })
        })
        .collect();
    Value::Array(providers)
}

pub fn menu_field_help(name: &str) -> Option<&'static str> {
    crate::widgets::names::menu_field_help(name)
}

pub fn keybind_field_help(name: &str) -> Option<&'static str> {
    crate::widgets::names::keybind_field_help(name)
}

/// Default card sizes across the grid surfaces, sorted by height then width.
pub fn grid_card_sizes() -> Value {
    let mut sizes = crate::widgets::grid_catalog::size_metadata();
    sizes.sort_by_key(|size| (size.h, size.w));
    sizes.dedup_by_key(|size| (size.w, size.h));
    Value::Array(
        sizes
            .iter()
            .map(|size| {
                json!({
                    "w": size.w,
                    "h": size.h,
                    "label": format!("{}x{}", size.w, size.h),
                })
            })
            .collect(),
    )
}

/// Every grid surface with its column count, row limit, and registry cards.
pub fn grid_profiles() -> Value {
    let profiles: Vec<Value> = crate::widgets::grid_catalog::profile_metadata()
        .into_iter()
        .map(|profile| {
            let registry: Vec<Value> = profile
                .registry
                .iter()
                .map(|id| {
                    json!({
                        "id": id,
                        "label": crate::widgets::names::widget_display_name(id),
                    })
                })
                .collect();
            json!({
                "surface": profile.key,
                "label": profile.label,
                "columns": profile.columns,
                "maxRows": profile.max_rows,
                "hasEnabled": profile.has_enabled,
                "registry": registry,
            })
        })
        .collect();
    Value::Array(profiles)
}

/// The controls declared by a plugin's Settings.qml.
#[cfg(feature = "ojuny-widgets")]
pub fn plugin_settings_schema(qml: &str) -> Value {
    use crate::plugin_schema::{parse_settings, SchemaKind};
    let fields: Vec<Value> = parse_settings(qml)
        .into_iter()
        .map(|field| {
            let (kind, choices) = match &field.kind {
                SchemaKind::Bool => ("bool", Vec::new()),
                SchemaKind::Int => ("int", Vec::new()),
                SchemaKind::Float => ("float", Vec::new()),
                SchemaKind::Text => ("text", Vec::new()),
                SchemaKind::Dropdown(choices) => ("dropdown", choices.clone()),
                SchemaKind::Color => ("color", Vec::new()),
                SchemaKind::Raw => ("raw", Vec::new()),
            };
            json!({
                "key": field.key,
                "label": field.label,
                "description": field.description,
                "kind": kind,
                "choices": choices,
                "default": field.default,
                "minimum": field.minimum,
                "maximum": field.maximum,
            })
        })
        .collect();
    Value::Array(fields)
}

#[cfg(all(test, feature = "ojuny-widgets"))]
mod tests {
    use super::*;

    #[test]
    fn grid_metadata_is_populated_with_the_dms_catalog() {
        let sizes = grid_card_sizes();
        let profiles = grid_profiles();
        assert!(!sizes.as_array().unwrap().is_empty());
        assert!(!profiles.as_array().unwrap().is_empty());
    }

    #[test]
    // INVENTORY: ojuny.5.4
    fn grid_card_sizes_is_sorted_by_height_then_width_and_deduplicated() {
        let sizes = grid_card_sizes();
        let entries = sizes.as_array().unwrap();
        assert!(!entries.is_empty());
        let pairs: Vec<(u64, u64)> = entries
            .iter()
            .map(|entry| (entry["h"].as_u64().unwrap(), entry["w"].as_u64().unwrap()))
            .collect();
        let mut sorted = pairs.clone();
        sorted.sort();
        assert_eq!(pairs, sorted);
        let mut unique = pairs.clone();
        unique.dedup();
        assert_eq!(unique.len(), pairs.len());
        for entry in entries {
            assert_eq!(
                entry["label"].as_str().unwrap(),
                format!("{}x{}", entry["w"], entry["h"])
            );
        }
    }

    #[test]
    // INVENTORY: ojuny.5.5
    fn grid_profiles_lists_surface_label_columns_max_rows_enabled_flag_and_registry_ids_with_labels(
    ) {
        let profiles = grid_profiles();
        let entries = profiles.as_array().unwrap();
        assert!(!entries.is_empty());
        let mut saw_registry = false;
        for profile in entries {
            for key in ["surface", "label", "columns", "maxRows", "hasEnabled"] {
                assert!(profile.get(key).is_some(), "missing {key} in {profile}");
            }
            assert!(profile["columns"].is_u64());
            assert!(profile["maxRows"].is_u64());
            assert!(profile["hasEnabled"].is_boolean());
            let registry = profile["registry"].as_array().unwrap();
            if !registry.is_empty() {
                saw_registry = true;
            }
            for card in registry {
                assert!(!card["id"].as_str().unwrap().is_empty());
                assert!(!card["label"].as_str().unwrap().is_empty());
            }
        }
        assert!(saw_registry);
    }

    #[test]
    // INVENTORY: ojuny.5.6
    fn plugin_settings_schema_maps_each_kind_to_a_string_with_choices_default_and_bounds() {
        let qml = r##"
            PluginSettings {
                ToggleSetting {
                    settingKey: "enabled"
                    defaultValue: true
                }
                SliderSetting {
                    settingKey: "opacity"
                    defaultValue: 80
                    minimum: 0
                    maximum: 100
                }
                StringSetting {
                    settingKey: "label"
                    defaultValue: ""
                }
                SelectionSetting {
                    settingKey: "display"
                    defaultValue: "icon"
                    options: [
                        { "label": "Icon only", "value": "icon" },
                        { "label": "Icon and label", "value": "both" }
                    ]
                }
                ColorSetting {
                    settingKey: "accent"
                    defaultValue: "#ff0000"
                }
                ListSetting {
                    settingKey: "targets"
                    defaultValue: []
                }
            }
        "##;
        let fields = plugin_settings_schema(qml);
        let entries = fields.as_array().unwrap();
        assert_eq!(entries.len(), 6);
        let by_key = |key: &str| entries.iter().find(|entry| entry["key"] == key).unwrap();
        assert_eq!(by_key("enabled")["kind"], "bool");
        assert_eq!(by_key("enabled")["default"], "true");
        assert_eq!(by_key("opacity")["kind"], "int");
        assert_eq!(by_key("opacity")["minimum"], "0");
        assert_eq!(by_key("opacity")["maximum"], "100");
        assert_eq!(by_key("label")["kind"], "text");
        assert_eq!(by_key("display")["kind"], "dropdown");
        assert_eq!(
            by_key("display")["choices"],
            serde_json::json!(["icon", "both"])
        );
        assert_eq!(by_key("accent")["kind"], "color");
        assert_eq!(by_key("targets")["kind"], "raw");
    }

    #[test]
    // INVENTORY: ojuny.5.7
    fn plugin_settings_schema_is_compiled_only_with_the_ojuny_widgets_feature() {
        assert!(cfg!(feature = "ojuny-widgets"));
        assert!(plugin_settings_schema("").is_array());
    }
}

#[cfg(all(test, not(feature = "ojuny-widgets")))]
mod no_ojuny_widgets_tests {
    #[test]
    fn plugin_settings_schema_is_compiled_only_with_the_ojuny_widgets_feature() {
        assert!(!cfg!(feature = "ojuny-widgets"));
    }
}
