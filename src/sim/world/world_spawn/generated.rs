//! Generated-map identities are validated before the first placement.
//! Keep the rows in entity order so a successful check yields the binding slice itself.

use crate::map::entities::MapEntity;
use crate::sim::game_entity::GeneratedTechnoInit;
use std::fmt;

/// Exact generated-object constructor handoff. The later RMG lifecycle owner
/// supplies this table after replaying all successful and discarded native
/// constructor events on the launch Scenario cursor.
#[derive(Debug, Clone, Default)]
pub struct GeneratedTechnoInitTable {
    entries: Vec<GeneratedTechnoInit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratedTechnoInitError {
    TraceOrdinalMismatch {
        expected: usize,
        found: usize,
    },
    DuplicateEntityIndex(usize),
    MissingEntityIndex(usize),
    UnexpectedEntityIndex(usize),
    IdentityMismatch {
        entity_index: usize,
        expected_type: String,
        found_type: String,
        expected_cell: (u16, u16),
        found_cell: (u16, u16),
    },
    UnresolvableEntity {
        entity_index: usize,
        techno_type: String,
        owner: String,
    },
}

impl fmt::Display for GeneratedTechnoInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TraceOrdinalMismatch { expected, found } => write!(
                f,
                "generated construction trace expected ordinal {expected}, found {found}"
            ),
            Self::DuplicateEntityIndex(index) => {
                write!(
                    f,
                    "duplicate generated Techno binding for entity index {index}"
                )
            }
            Self::MissingEntityIndex(index) => {
                write!(
                    f,
                    "missing generated Techno binding for entity index {index}"
                )
            }
            Self::UnexpectedEntityIndex(index) => {
                write!(
                    f,
                    "unexpected generated Techno binding for entity index {index}"
                )
            }
            Self::IdentityMismatch {
                entity_index,
                expected_type,
                found_type,
                expected_cell,
                found_cell,
            } => write!(
                f,
                "generated Techno binding {entity_index} expected {expected_type} at {expected_cell:?}, found {found_type} at {found_cell:?}"
            ),
            Self::UnresolvableEntity {
                entity_index,
                techno_type,
                owner,
            } => write!(
                f,
                "generated Techno {entity_index} cannot resolve type {techno_type} or owner {owner}"
            ),
        }
    }
}

impl std::error::Error for GeneratedTechnoInitError {}

impl GeneratedTechnoInitTable {
    pub(crate) fn try_new(
        entries: impl IntoIterator<Item = GeneratedTechnoInit>,
    ) -> Result<Self, GeneratedTechnoInitError> {
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_unstable_by_key(|row| row.entity_index);
        for pair in entries.windows(2) {
            if pair[0].entity_index == pair[1].entity_index {
                return Err(GeneratedTechnoInitError::DuplicateEntityIndex(
                    pair[0].entity_index,
                ));
            }
        }
        Ok(Self { entries })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entry(&self, entity_index: usize) -> Option<&GeneratedTechnoInit> {
        let index = self
            .entries
            .binary_search_by_key(&entity_index, |row| row.entity_index)
            .ok()?;
        self.entries.get(index)
    }

    pub(super) fn validate(
        &self,
        entities: &[MapEntity],
    ) -> Result<&[GeneratedTechnoInit], GeneratedTechnoInitError> {
        if let Some(extra) = self
            .entries
            .iter()
            .find(|row| row.entity_index >= entities.len())
        {
            return Err(GeneratedTechnoInitError::UnexpectedEntityIndex(
                extra.entity_index,
            ));
        }
        for (entity_index, entity) in entities.iter().enumerate() {
            let init = self
                .entries
                .get(entity_index)
                .filter(|row| row.entity_index == entity_index)
                .ok_or(GeneratedTechnoInitError::MissingEntityIndex(entity_index))?;
            if !init.techno_type.eq_ignore_ascii_case(&entity.type_id)
                || init.cell != (entity.cell_x, entity.cell_y)
            {
                return Err(GeneratedTechnoInitError::IdentityMismatch {
                    entity_index,
                    expected_type: init.techno_type.clone(),
                    found_type: entity.type_id.clone(),
                    expected_cell: init.cell,
                    found_cell: (entity.cell_x, entity.cell_y),
                });
            }
        }
        Ok(&self.entries)
    }
}
