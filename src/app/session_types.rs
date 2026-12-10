//! Plain session and network-map value types shared across Leaf and higher
//! client layers (`scenario_catalog`, `skirmish_session`, `movie_playback`,
//! `match_runtime::session`).

pub(crate) use crate::sim::scenario_session::ScenarioGameMode as SessionMode;

/// The shell and offline matches honor the focus-pause setting. Network matches
/// keep running when another window takes focus.
pub(crate) fn focus_freeze_from_flags(
    pause_on_focus_loss: bool,
    window_active: bool,
    session: Option<SessionMode>,
) -> bool {
    pause_on_focus_loss && !window_active && session.is_none_or(|mode| mode.is_single_player())
}

/// Also each row of the online options' `vacancies` (docs/en/lobby-protocol.md),
/// whose lobby refuses any other value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NetworkVacancy {
    Open,
    Closed,
    #[serde(rename = "observer")]
    OpenObserver,
    /// 5E8EA0's AC11B0: a roster name whose type3 node has not arrived.
    Waiting,
}

/// Decoded full-options fields 5E4F97..5E513F. Filename remains solely in
/// the launch; player_capacity is raw A8BB0C, not effective 831700 row capacity.
/// Online it is the options' `map_metadata` (docs/en/lobby-protocol.md), whose
/// lobby refuses any other key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NetworkMapMetadata {
    pub display_name: String,
    pub player_capacity: i32,
    pub official: bool,
    pub byte_length: i32,
    pub digest: String,
    /// Exact physical bytes for VERA online agreement and map transfer. Native
    /// [Digest] text above remains a separate compatibility field.
    pub source_sha256: String,
    pub effective_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NetworkMapAdmission {
    Unavailable,
    Present,
    NeedsTransfer,
}

impl NetworkMapAdmission {
    pub const fn status(self) -> u8 {
        match self {
            Self::Unavailable => 0,
            Self::Present => 1,
            Self::NeedsTransfer => 2,
        }
    }

    pub const fn accept_eligible(self) -> bool {
        !matches!(self, Self::Unavailable)
    }
}

impl NetworkMapMetadata {
    /// 5E5500..5844: custom missing maps permit Accept and request transfer;
    /// RandMap.Sed bypasses physical availability.
    pub fn admission(&self, file: &str, local_present: bool) -> NetworkMapAdmission {
        if local_present || file.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED) {
            NetworkMapAdmission::Present
        } else if self.official {
            NetworkMapAdmission::Unavailable
        } else {
            NetworkMapAdmission::NeedsTransfer
        }
    }
}

/// A WOL game channel's kind from its record: tournament `+0x14` and the
/// clan bit `+0x20 & 0x100` of the current channel `[0xB76B10]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NetworkRoom {
    pub(crate) tournament: bool,
    pub(crate) clan: bool,
}

impl NetworkRoom {
    /// `0x0077D940`: a tournament or clan room (GameMode 4 only).
    pub(crate) const fn tournament_or_clan(self) -> bool {
        self.tournament || self.clan
    }
}
