use crate::{
    providers,
    storage::{CleanupRow, Database},
};
use anyhow::Result;
use chrono::{Duration, Utc};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
pub enum Policy {
    Inactive(u32),
    Missing,
    Purge,
}

pub struct Plan {
    pub rows: Vec<CleanupRow>,
    pub protected: usize,
    pub skipped: Vec<String>,
    policy: Policy,
}

pub fn preview(policy: Policy) -> Result<Plan> {
    let mut rows = Database::cleanup_rows()?;
    let total = rows.len();
    rows.retain(|row| !row.starred);
    let protected = total - rows.len();
    let mut skipped = Vec::new();
    match policy {
        Policy::Inactive(days) => {
            let age = Duration::days(days.into());
            let now = Utc::now();
            rows.retain(|row| match row.last_active() {
                Ok(active) => now - active > age,
                Err(_) => {
                    skipped.push(format!("{} has an invalid timestamp", row.id));
                    false
                }
            });
        }
        Policy::Missing => retain_missing(&mut rows, &mut skipped),
        Policy::Purge => {}
    }
    Ok(Plan {
        rows,
        protected,
        skipped,
        policy,
    })
}

fn retain_missing(rows: &mut Vec<CleanupRow>, skipped: &mut Vec<String>) {
    let mut missing = HashMap::<String, HashSet<String>>::new();
    for row in rows.iter() {
        missing
            .entry(row.provider.clone())
            .or_default()
            .insert(row.session_id.clone());
    }
    for (name, ids) in &mut missing {
        let result = providers::get_provider(name)
            .ok_or_else(|| anyhow::anyhow!("unknown provider"))
            .and_then(|provider| provider.missing_sessions(ids));
        if let Err(error) = result {
            skipped.push(format!("{name} store could not be verified ({error})"));
            ids.clear();
        }
    }
    rows.retain(|row| missing[&row.provider].contains(&row.session_id));
}

impl Plan {
    pub fn apply(mut self) -> Result<usize> {
        if matches!(self.policy, Policy::Missing) {
            retain_missing(&mut self.rows, &mut Vec::new());
        }
        Database::open()?.remove_reviewed(&self.rows)
    }
}
