//! Map collections affect browsing only. The chooser still checks the active
//! mode roster and room restrictions before offering a playable scenario.

use crate::map::skirmish_scenarios::SkirmishScenarioRecord;
use crate::ui::campaign_shell::CampaignSide;
use std::sync::LazyLock;

pub const CHOICE: i32 = i32::MIN + 20;
pub const ALL: i32 = i32::MIN + 21;
pub const CAMPAIGNS: i32 = i32::MIN + 22;
/// A disclosure only. This row can never be selected as the match mode.
pub const GAME_TYPES: i32 = i32::MIN + 23;

/// A mission belongs to the room catalog, never to the map library. Keep
/// its identity independent of translated names, search results and row order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionPick {
    pub series: String,
    pub stage: String,
}

#[derive(Debug, Clone)]
pub struct MissionRow {
    pub label: String,
    pub emblem: Option<CampaignSide>,
    /// A series heading has no mission and cannot be accepted.
    pub pick: Option<MissionPick>,
}

#[derive(Debug, Default, Clone)]
pub struct Campaigns {
    rows: Vec<MissionRow>,
    pub(super) filtered: Vec<usize>,
    pub(super) current: Option<MissionPick>,
}

impl Campaigns {
    pub fn new(current: Option<MissionPick>) -> Self {
        Self {
            current,
            ..Self::default()
        }
    }

    pub fn add_series(
        &mut self,
        id: &str,
        title: String,
        emblem: Option<CampaignSide>,
        stages: impl Iterator<Item = (String, String)>,
    ) {
        let mut stages = stages.peekable();
        if stages.peek().is_none() {
            return;
        }
        self.rows.push(MissionRow {
            label: title,
            emblem,
            pick: None,
        });
        for (index, (stage, name)) in stages.enumerate() {
            self.rows.push(MissionRow {
                label: format!("    {:02}    {name}", index + 1),
                emblem,
                pick: Some(MissionPick {
                    series: id.to_owned(),
                    stage,
                }),
            });
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn row(&self, index: usize) -> Option<&MissionRow> {
        self.rows.get(*self.filtered.get(index)?)
    }

    /// Include a heading only if it has results. A matching series title
    /// shows all its missions, in campaign order.
    pub(super) fn filter(&mut self, query: &str) {
        self.filtered.clear();
        let mut header = None;
        let mut series_matches = false;
        for (index, row) in self.rows.iter().enumerate() {
            if row.pick.is_none() {
                header = Some(index);
                series_matches = query.is_empty() || row.label.to_lowercase().contains(query);
            } else if series_matches || row.label.to_lowercase().contains(query) {
                self.filtered.extend(header.take());
                self.filtered.push(index);
            }
        }
    }
}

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
