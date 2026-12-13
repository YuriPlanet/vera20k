//! The website's category memberships, shared with the open chooser. A local
//! copy becomes a library member only after the catalog scan matches its bytes.

use std::collections::HashMap;
use std::sync::Arc;

use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};

#[derive(Debug, Default, Clone)]
pub struct OnlineMapFolders {
    dimensions: Arc<HashMap<String, [u16; 2]>>,
    memberships: Arc<HashMap<String, Vec<String>>>,
    /// Actual scenario filename to the library SHA matched on disk.
    installed: Arc<HashMap<String, String>>,
}

impl OnlineMapFolders {
    pub fn has_categories(&self) -> bool {
        !self.memberships.is_empty()
    }

    pub fn digest<'a>(&'a self, record: &'a SkirmishScenarioRecord) -> Option<&'a str> {
        match &record.source {
            SkirmishScenarioSource::Online(sha) => Some(sha),
            _ => self.installed.get(&record.file_name).map(String::as_str),
        }
    }

    pub fn dimensions(&self, record: &SkirmishScenarioRecord) -> Option<[u16; 2]> {
        record
            .dimensions
            .or_else(|| self.dimensions.get(self.digest(record)?).copied())
    }

    pub fn set_dimensions(&mut self, dimensions: HashMap<String, [u16; 2]>) {
        self.dimensions = Arc::new(dimensions);
    }

    pub fn includes(&self, record: &SkirmishScenarioRecord, category: Option<&str>) -> bool {
        let Some(sha) = self.digest(record) else {
            return false;
        };
        category.is_none_or(|id| {
            self.memberships
                .get(sha)
                .is_some_and(|ids| ids.iter().any(|known| known == id))
        })
    }

    pub fn set_memberships(&mut self, memberships: HashMap<String, Vec<String>>) {
        self.memberships = Arc::new(memberships);
    }

    pub fn reset_installed(&mut self) {
        self.installed = Arc::default();
    }

    pub fn record_installed(&mut self, file_name: &str, digest: &str) {
        Arc::make_mut(&mut self.installed).insert(file_name.to_owned(), digest.to_owned());
    }

    #[cfg(test)]
    pub fn from_memberships(memberships: HashMap<String, Vec<String>>) -> Self {
        Self {
            memberships: Arc::new(memberships),
            ..Self::default()
        }
    }
}
