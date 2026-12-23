//! The variables of data cards, and what an administrator may do with them.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::admin::check_name_of;
use crate::card::VAULT_FIELDS;
use crate::db::Tx;
use crate::error::{Error, Result};
use crate::{Actor, Vault};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariableType {
    Text,
    Number,
    Date,
    YesNo,
    List,
}

/// The kinds of file a variable can apply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Part,
    Assembly,
    Drawing,
    Other,
}

impl FileKind {
    pub const ALL: [Self; 4] = [Self::Part, Self::Assembly, Self::Drawing, Self::Other];

    /// Told from the extension.
    pub fn of(name: &str) -> Self {
        let name = name.to_lowercase();
        match name.rsplit_once('.').map_or("", |(_, end)| end) {
            "sldprt" => Self::Part,
            "sldasm" => Self::Assembly,
            "slddrw" => Self::Drawing,
            _ => Self::Other,
        }
    }
}

/// Where the add-in gets a value from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The custom property.
    #[default]
    Property,
    /// The mass of the model, in kg.
    Mass,
    /// The material of the model.
    Material,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variable {
    /// Never reused.
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: VariableType,
    /// Shown after a number.
    pub unit: String,
    /// What a list allows.
    pub values: Vec<String>,
    pub applies_to: Vec<FileKind>,
    pub required_for_release: bool,
    /// The SOLIDWORKS custom property it comes from.
    pub property: String,
    pub source: Source,
    pub built_in: bool,
    /// Not used any more. Versions that have a value still show it.
    pub retired: bool,
    pub changed: i64,
}

/// A variable to make, or what one is changed to.
#[derive(Debug, Clone, Deserialize)]
pub struct VariableInput {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: VariableType,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
    /// Every kind of file, if not given.
    pub applies_to: Option<Vec<FileKind>>,
    #[serde(default)]
    pub required_for_release: bool,
    /// The variable's name, if not given.
    pub property: Option<String>,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub retired: bool,
    /// The number it was read with. Not used when making one.
    pub changed: Option<i64>,
}

impl Vault {
    /// Every variable, retired ones too, in the order to show.
    pub fn variables(&self) -> Result<Vec<Variable>> {
        self.db.read(|tx| tx.variables())
    }

    pub fn add_variable(&self, actor: &Actor, input: &VariableInput) -> Result<Variable> {
        self.db.write(|tx| {
            let variable = checked(tx, input, None)?;
            let id = tx.insert_variable(&variable)?;
            tx.insert_admin_log(actor, &format!("added variable {}", variable.name))?;
            require_variable(tx, id)
        })
    }

    pub fn change_variable(
        &self,
        actor: &Actor,
        id: i64,
        input: &VariableInput,
    ) -> Result<Variable> {
        self.db.write(|tx| {
            let old = require_variable(tx, id)?;
            if input.changed != Some(old.changed) {
                return Err(Error::Changed);
            }
            let mut new = checked(tx, input, Some(id))?;
            if old.built_in && new.kind != old.kind {
                let message = format!("{} is built in, so its type stays", old.name);
                return Err(Error::Conflict(message));
            }
            new.changed = old.changed + 1;
            tx.write_variable(id, &new)?;
            let mut what = format!("changed variable {}", old.name);
            if new.name != old.name {
                what += &format!(", now called {}", new.name);
            }
            if new.retired != old.retired {
                what += if new.retired {
                    ", retired"
                } else {
                    ", back in use"
                };
            }
            tx.insert_admin_log(actor, &what)?;
            require_variable(tx, id)
        })
    }

    /// Puts the variables with these IDs first, in this order. The others follow as they were.
    pub fn order_variables(&self, actor: &Actor, ids: &[i64]) -> Result<Vec<Variable>> {
        self.db.write(|tx| {
            let all = tx.variables()?;
            let mut order: Vec<i64> = Vec::new();
            for &id in ids {
                if !all.iter().any(|variable| variable.id == id) {
                    return Err(Error::Invalid(format!("there is no variable number {id}")));
                }
                if !order.contains(&id) {
                    order.push(id);
                }
            }
            for variable in &all {
                if !order.contains(&variable.id) {
                    order.push(variable.id);
                }
            }
            for (position, id) in order.into_iter().enumerate() {
                tx.set_variable_position(id, position + 1)?;
            }
            tx.insert_admin_log(actor, "changed the order of the variables")?;
            tx.variables()
        })
    }
}

fn require_variable(tx: &Tx, id: i64) -> Result<Variable> {
    tx.variables()?
        .into_iter()
        .find(|variable| variable.id == id)
        .ok_or_else(|| Error::NotFound(format!("there is no variable number {id}")))
}

/// Checks what was asked for, and fills in what was left out.
fn checked(tx: &Tx, input: &VariableInput, own: Option<i64>) -> Result<Variable> {
    let name = input.name.clone();
    check_name_of("variable", &name)?;
    if VAULT_FIELDS
        .iter()
        .any(|field| field.eq_ignore_ascii_case(&name))
    {
        return Err(Error::VaultField(name));
    }
    if let Some(other) = tx.variable_named(&name)?
        && Some(other) != own
    {
        return Err(Error::Conflict(format!(
            "{name} is or was the name of another variable"
        )));
    }
    let plain = |text: &str| text.chars().count() <= 200 && !text.chars().any(char::is_control);
    let unit = input.unit.clone().unwrap_or_default();
    let property = match input.property.as_deref() {
        None | Some("") => name.clone(),
        Some(property) => property.to_owned(),
    };
    let values = if input.kind == VariableType::List {
        input.values.clone()
    } else {
        Vec::new()
    };
    let distinct = values
        .iter()
        .enumerate()
        .all(|(i, value)| !values[..i].contains(value));
    if input.kind == VariableType::List && (values.is_empty() || !distinct) {
        return Err(Error::Invalid(
            "a list needs at least one text, and none twice".into(),
        ));
    }
    if ![&unit, &property].into_iter().all(|text| plain(text))
        || !values.iter().all(|value| !value.is_empty() && plain(value))
    {
        return Err(Error::Invalid(
            "a unit, property or list text is too long or not plain text".into(),
        ));
    }
    let applies_to = match &input.applies_to {
        None => FileKind::ALL.to_vec(),
        Some(kinds) => FileKind::ALL
            .into_iter()
            .filter(|kind| kinds.contains(kind))
            .collect(),
    };
    Ok(Variable {
        id: 0,
        name,
        kind: input.kind,
        unit,
        values,
        applies_to,
        required_for_release: input.required_for_release,
        property,
        source: input.source,
        built_in: false,
        retired: input.retired,
        changed: 1,
    })
}

/// Stored values under the present names of their variables.
pub(crate) fn renamed(
    names: &HashMap<String, String>,
    card: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    card.into_iter()
        .map(|(field, value)| match names.get(&field.to_lowercase()) {
            Some(now) => (now.clone(), value),
            None => (field, value),
        })
        .collect()
}
