//! Streaming compatibility follows the wire contract, never the app release.
//! Keep requests at their negotiated schema; additive response metadata is safe.
use crate::Result;
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) enum Contract {
    Keyboard,
    WiiLobby,
    WiiInput,
}

impl Contract {
    pub(crate) fn validate(self, value: &Value) -> Result<()> {
        let (name, version, features): (&str, u64, &[&str]) = match self {
            Self::Keyboard => ("Keyboard controls", 1, &["keyboard-24-v1"]),
            Self::WiiLobby => ("Wii lobby", 1, &["wii-lobby-v1"]),
            Self::WiiInput => ("Wii controls", 2, &["wii-input-v2"]),
        };
        if !value.is_object() {
            return Err(format!("Invalid {name} response from the host."));
        }
        // Legacy keyboard acknowledgements have no version field. This is the
        // documented v1 contract, not a fallback for an unknown advertised version.
        let legacy_keyboard = matches!(self, Self::Keyboard) && value.get("v").is_none();
        if !legacy_keyboard && value.get("v").and_then(Value::as_u64) != Some(version) {
            return Err(format!(
                "{name} uses an unsupported connection format. Update this PC or the host's streaming tools. App versions do not need to match."
            ));
        }
        // Future hosts may declare mandatory extensions. Missing means the
        // baseline contract. Unknown optional fields never imply support for
        // an unknown mandatory feature.
        if let Some(required) = value.get("required_features") {
            let required = required
                .as_array()
                .filter(|items| items.len() <= 16)
                .ok_or_else(|| format!("Invalid {name} requirements from the host."))?;
            for feature in required {
                let feature = feature
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 64)
                    .ok_or_else(|| format!("Invalid {name} requirements from the host."))?;
                if !features.contains(&feature) {
                    return Err(format!(
                        "{name} requires a feature this PC does not support. Update this PC before joining."
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn release_numbers_and_unrelated_console_metadata_do_not_gate_connections() {
        for (contract, v, feature) in [
            (Contract::Keyboard, 1, "keyboard-24-v1"),
            (Contract::WiiLobby, 1, "wii-lobby-v1"),
            (Contract::WiiInput, 2, "wii-input-v2"),
        ] {
            for app in ["0.1.3", "0.1.4", "2.0.0"] {
                assert!(contract
                    .validate(&json!({"v": v, "app_version": app,
                    "consoles": ["n64", "wii", "ps1"], "required_features": [feature]}))
                    .is_ok());
            }
            for bad in [
                json!({"v": v + 1}),
                json!({"v": "1"}),
                json!({"v": null}),
                json!({"v": v, "required_features": ["unknown-mandatory-feature"]}),
                json!({"v": v, "required_features": null}),
                json!({"v": v, "required_features": [1]}),
            ] {
                assert!(contract.validate(&bad).is_err());
            }
        }
        assert!(Contract::Keyboard
            .validate(&json!({"status": true}))
            .is_ok());
        assert!(Contract::WiiLobby.validate(&json!({})).is_err());
        assert!(Contract::WiiInput.validate(&json!({})).is_err());
    }
}
