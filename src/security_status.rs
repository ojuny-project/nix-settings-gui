//! Pure security status model and parser for the `security-status` widget.
//!
//! The Nix extractor evaluates the selected configuration and emits one status
//! row per security topic. This module owns the row shape and the mapping from
//! a state to its display icon, with no GTK or process handling.

use serde::{Deserialize, Serialize};

/// The severity of one security status row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusState {
    Ok,
    Warn,
    Neutral,
    Unknown,
}

impl StatusState {
    /// The symbolic icon used in front of a row.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Ok => "emblem-ok-symbolic",
            Self::Warn => "dialog-warning-symbolic",
            Self::Neutral | Self::Unknown => "dialog-information-symbolic",
        }
    }

    /// The lowercase state name used by the JSON protocol.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Neutral => "neutral",
            Self::Unknown => "unknown",
        }
    }
}

/// One evaluated security topic shown on the status card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusRow {
    pub key: String,
    pub label: String,
    pub status: String,
    pub state: StatusState,
}

impl StatusRow {
    /// The icon for this row's state.
    pub fn icon(&self) -> &'static str {
        self.state.icon()
    }
}

/// Parse the JSON array emitted by `nix/security-status-to-json.nix`.
pub fn parse(json: &str) -> Result<Vec<StatusRow>, String> {
    serde_json::from_str(json).map_err(|error| format!("cannot parse security status output: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_extractor_rows() {
        let json = r#"[
            {"key":"disk-encryption","label":"Disk encryption","status":"encrypted (LUKS)","state":"ok"},
            {"key":"secure-boot","label":"Secure Boot","status":"not configured","state":"neutral"},
            {"key":"firewall","label":"Firewall","status":"disabled","state":"warn"},
            {"key":"update-checker","label":"Update checker","status":"not available","state":"unknown"}
        ]"#;
        let rows = parse(json).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].key, "disk-encryption");
        assert_eq!(rows[0].label, "Disk encryption");
        assert_eq!(rows[0].status, "encrypted (LUKS)");
        assert_eq!(rows[0].state, StatusState::Ok);
        assert_eq!(rows[1].state, StatusState::Neutral);
        assert_eq!(rows[2].state, StatusState::Warn);
        assert_eq!(rows[3].state, StatusState::Unknown);
    }

    #[test]
    fn classifies_states_and_their_icons() {
        let cases = [
            ("ok", StatusState::Ok, "emblem-ok-symbolic"),
            ("warn", StatusState::Warn, "dialog-warning-symbolic"),
            ("neutral", StatusState::Neutral, "dialog-information-symbolic"),
            ("unknown", StatusState::Unknown, "dialog-information-symbolic"),
        ];
        for (name, state, icon) in cases {
            let json = format!(
                r#"{{"key":"k","label":"L","status":"s","state":"{name}"}}"#
            );
            let row: StatusRow = serde_json::from_str(&json).unwrap();
            assert_eq!(row.state, state, "{name}");
            assert_eq!(state.as_str(), name);
            assert_eq!(state.icon(), icon, "{name}");
            assert_eq!(row.icon(), icon, "{name}");
        }
    }

    #[test]
    fn rejects_malformed_output() {
        assert!(parse("not json").is_err());
        assert!(parse(r#"[{"key":"k","label":"L","status":"s","state":"nope"}]"#).is_err());
        assert!(parse(r#"[{"key":"k","label":"L","status":"s"}]"#).is_err());
    }
}
