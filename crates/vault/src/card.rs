//! Data card fields. Part number, revision, state and release date belong to the vault, so they
//! are not among them, and who checked and approved is set by the workflow.

use std::collections::{BTreeMap, HashMap};

use crate::variables::BY_TRANSITION;
use crate::{Error, Result};

/// The built-in variables, under the names they start with and in their order. An administrator
/// can add more, and rename or retire these: `Vault::variables` says what there is now.
pub const CARD_FIELDS: [&str; 19] = [
    "Document Number",
    "CAD Number",
    "Part Name",
    "Description",
    "R&D Number",
    "Drawn By",
    "Date Drawn",
    "Checked By",
    "Checked Date",
    "Approved By",
    "Approved Date",
    "Project Name",
    "Project Number",
    "Material",
    "Heat Treatment",
    "Surface Treatment",
    "Weight",
    "Watermark",
    "Project Path",
];

pub(crate) const VAULT_FIELDS: [&str; 4] = ["Part Number", "Revision", "State", "Release Date"];

/// Applies changes to a card. An empty value clears its field, and fields not mentioned stay.
/// `names` leads from each name of a variable, past or present, to its name now.
pub(crate) fn apply(
    card: &mut BTreeMap<String, String>,
    changes: &BTreeMap<String, String>,
    names: &HashMap<String, String>,
) -> Result<()> {
    for (field, value) in changes {
        let matches = |known: &&&str| known.eq_ignore_ascii_case(field);
        if let Some(field) = VAULT_FIELDS.iter().find(matches) {
            return Err(Error::VaultField((*field).to_owned()));
        }
        let Some(field) = names.get(&field.to_lowercase()) else {
            return Err(Error::NoSuchField(field.clone()));
        };
        // Worked out by the vault. A program may still send what it read from the file.
        if field.is_empty() {
            continue;
        }
        if let Some(field) = field.strip_prefix(BY_TRANSITION) {
            return Err(Error::VaultField(field.to_owned()));
        }
        match value.trim() {
            "" => card.remove(field),
            value => card.insert(field.clone(), value.to_owned()),
        };
    }
    Ok(())
}

/// Parts and assemblies get a part number. A drawing shows the number of what it draws.
pub(crate) fn is_numbered(name_key: &str) -> bool {
    name_key.ends_with(".sldprt") || name_key.ends_with(".sldasm")
}

pub(crate) fn is_drawing(name: &str) -> bool {
    name.to_lowercase().ends_with(".slddrw")
}
