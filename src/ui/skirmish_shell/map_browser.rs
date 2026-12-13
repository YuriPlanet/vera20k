//! Map collections affect browsing only. The chooser still checks the active
//! mode roster and room restrictions before offering a playable scenario.

use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
use std::sync::LazyLock;

pub const CHOICE: i32 = i32::MIN + 20;
pub const ALL: i32 = i32::MIN + 21;

#[derive(serde::Deserialize)]
struct Pick {
    file: String,
    players: i32,
    sha256: Option<String>,
}

static PICKS: LazyLock<Vec<Pick>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../data/commanders-choice.json")).unwrap_or_default()
});

/// Prefer verified library identities. Offline the filename and capacity
/// are display hints only, never evidence for accepting or transferring a map.
pub(super) fn recommended(record: &SkirmishScenarioRecord, digest: Option<&str>) -> bool {
    fn stem(name: &str) -> Option<&str> {
        std::path::Path::new(name).file_stem()?.to_str()
    }
    PICKS.iter().any(|pick| {
        pick.players == record.player_capacity
            && match digest {
                Some(sha) => pick.sha256.as_deref() == Some(sha),
                None => stem(&pick.file)
                    .zip(stem(&record.file_name))
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)),
            }
    })
}

pub(super) const SIZES: [&str; 5] = [
    "VERA:BrowseSize",
    "VERA:MapSizeHuge",
    "VERA:RandomMapExtraLarge",
    "VERA:BrowseMedium",
    "VERA:RandomMapExtraSmall",
];

pub(super) const CAPACITIES: [i32; 13] = [0, 120, 60, 30, 16, 9, 8, 7, 6, 5, 4, 3, 2];

#[derive(Default, Debug, Clone, Copy)]
pub struct MapFilters {
    pub size: usize,
    pub players: usize,
}

impl MapFilters {
    pub fn active(self) -> bool {
        self.size != 0 || self.players != 0
    }

    pub(super) fn matches(self, players: i32, dimensions: Option<[u16; 2]>) -> bool {
        let capacity = match CAPACITIES.get(self.players).copied().unwrap_or(0) {
            0 => true,
            n @ 9..=60 => players >= n,
            n => players == n,
        };
        capacity
            && (self.size == 0
                || dimensions.is_some_and(|[w, h]| {
                    self.size
                        == match u32::from(w) * u32::from(h) {
                            0..6400 => 4,
                            6400..12100 => 3,
                            12100..25600 => 2,
                            _ => 1,
                        }
                }))
    }
}
