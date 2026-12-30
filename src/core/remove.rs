use crate::storage::Database;
use anyhow::Result;

pub fn remove_unstarred(row: &crate::storage::SessionSummary) -> Result<()> {
    Database::open()?.remove_unstarred(row)
}

pub fn remove_session(key: &str) -> Result<()> {
    let database = Database::open()?;
    database.remove_session(key)
}
