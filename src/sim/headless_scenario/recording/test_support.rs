//! A recorded match made up for tests, here and in the crates above.

use std::sync::Arc;

use super::RecordedMatch;
use crate::rules::cncnet_client::CncnetClient;
use crate::sim::replay::yrrp::{
    RecordedFrame, RecordedPlayer, RecordedRng, RecordedSettings, Recording,
};
use crate::sim::rng::SimRng;

impl RecordedMatch {
    /// No client's files belong to it, so it loads no further than its map.
    pub fn for_test(recording: Recording) -> Self {
        Self {
            recording: Arc::new(recording),
            folders: Vec::new(),
        }
    }
}

pub(super) fn player(index: u8, recorder: bool) -> RecordedPlayer {
    RecordedPlayer {
        name: format!("P{index}"),
        country: Some(index * 2),
        color: index + 1,
        start: None,
        recorder,
    }
}

/// Two players' Battle match, before its first frame. Its map is empty.
pub fn recording() -> Recording {
    let rng = SimRng::new(77).logical_state();
    Recording {
        client: CncnetClient::V9_5_4,
        seed: 77,
        rng: RecordedRng {
            indices: [rng.index_a as u32, rng.index_b as u32],
            words: rng.words.to_vec(),
        },
        next_object_id: 1_000_000,
        game_speed: 1,
        started_unix: 0,
        settings: RecordedSettings {
            players: vec![player(0, false), player(3, true)],
            game_mode: "Battle".into(),
            map_name: "Map".into(),
            client_version: "YR 9.5.4".into(),
            ra2_mode: false,
            tournament: 0,
            credits: 7500,
            unit_count: 3,
            tech_level: 9,
            short_game: true,
            bases: true,
            super_weapons: false,
            crates: true,
            mcv_redeploy: false,
            multi_engineer: true,
            build_off_ally: true,
            bridges_destroyable: false,
            allies_allowed: false,
            harvester_truce: true,
            fog_of_war: false,
        },
        client_files: vec![],
        map: vec![],
        frames: vec![RecordedFrame::default()],
        complete: true,
    }
}
