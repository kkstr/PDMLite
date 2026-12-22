//! Data card fields that are typed in or read from the CAD file. Part number, revision, state,
//! checked by and release date belong to the vault, so they are not in this list.

use std::collections::BTreeMap;

use crate::{Error, Result};

pub const CARD_FIELDS: [&str; 10] = [
    "Document Number",
    "CAD Number",
    "Part Name",
    "Description",
    "Drawn By",
    "Project Name",
    "Project Number",
    "Material",
    "Heat Treatment",
    "Surface Treatment",
];

const VAULT_FIELDS: [&str; 5] = [
    "Part Number",
    "Revision",
    "State",
    "Checked By",
    "Release Date",
];

/// Applies changes to a card. An empty value clears its field, and fields not mentioned stay.
pub(crate) fn apply(
    card: &mut BTreeMap<String, String>,
    changes: &BTreeMap<String, String>,
) -> Result<()> {
    for (field, value) in changes {
        let matches = |known: &&&str| known.eq_ignore_ascii_case(field);
        if let Some(field) = VAULT_FIELDS.iter().find(matches) {
            return Err(Error::VaultField((*field).to_owned()));
        }
        let Some(field) = CARD_FIELDS.iter().find(matches) else {
            return Err(Error::NoSuchField(field.clone()));
        };
        match value.trim() {
            "" => card.remove(*field),
            value => card.insert((*field).to_owned(), value.to_owned()),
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
