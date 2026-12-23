//! What the configurations of a version hold, such as a mass and a material for each.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::{UsedVersion, card};

/// Each configuration by name, with the values of its variables.
pub type ConfigurationValues = BTreeMap<String, BTreeMap<String, String>>;

/// The configurations that go with a version. `None` and `None` means "not stated", and then
/// those of the version before are kept.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Configurations {
    #[serde(default)]
    pub configurations: Option<ConfigurationValues>,
    #[serde(default)]
    pub active_configuration: Option<String>,
}

/// The configurations of a version as recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Recorded {
    pub values: ConfigurationValues,
    pub active: Option<String>,
}

/// A recorded reference, with the configuration of the child if that was recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfiguredUse {
    #[serde(flatten)]
    pub used: UsedVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
}

pub(crate) fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.chars().count() > 255 || name.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "a configuration name needs 1 to 255 characters".into(),
        ));
    }
    Ok(())
}

/// What a new version records, given what the one before it had.
pub(crate) fn next(
    before: Recorded,
    stated: &Configurations,
    names: &HashMap<String, String>,
) -> Result<Recorded> {
    let mut next = match &stated.configurations {
        None => before,
        Some(configurations) => {
            let mut values = ConfigurationValues::new();
            for (configuration, fields) in configurations {
                check_name(configuration)?;
                let mut card = BTreeMap::new();
                card::apply(&mut card, fields, names)?;
                values.insert(configuration.clone(), card);
            }
            Recorded {
                values,
                active: None,
            }
        }
    };
    if let Some(active) = &stated.active_configuration {
        check_name(active)?;
        next.values.entry(active.clone()).or_default();
        next.active = Some(active.clone());
    }
    Ok(next)
}
