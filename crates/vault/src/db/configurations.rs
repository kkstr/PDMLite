//! The SQL for configurations.

use rusqlite::params;

use super::Tx;
use crate::Result;
use crate::configuration::Recorded;
use crate::variables::renamed;

impl Tx<'_> {
    pub fn insert_configurations(&self, version: i64, recorded: &Recorded) -> Result<()> {
        for (name, values) in &recorded.values {
            let active = recorded.active.as_ref() == Some(name);
            self.0.execute(
                "INSERT INTO version_configurations (version_id, name, active)
                 VALUES (?1, ?2, ?3)",
                params![version, name, active],
            )?;
            for (field, value) in values {
                self.0.execute(
                    "INSERT INTO configuration_values (version_id, configuration, field, value)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![version, name, field, value],
                )?;
            }
        }
        Ok(())
    }

    pub fn configurations(&self, version: i64) -> Result<Recorded> {
        let names = self.variable_names()?;
        let mut recorded = Recorded::default();
        let mut query = self
            .0
            .prepare("SELECT name, active FROM version_configurations WHERE version_id = ?1")?;
        let mut rows = query.query([version])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            if row.get(1)? {
                recorded.active = Some(name.clone());
            }
            recorded.values.insert(name, Default::default());
        }
        let mut query = self.0.prepare(
            "SELECT field, value FROM configuration_values
             WHERE version_id = ?1 AND configuration = ?2",
        )?;
        for (name, values) in &mut recorded.values {
            let rows =
                query.query_map(params![version, name], |row| Ok((row.get(0)?, row.get(1)?)))?;
            *values = renamed(&names, rows.collect::<rusqlite::Result<_>>()?);
        }
        Ok(recorded)
    }
}
