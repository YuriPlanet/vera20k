//! LAN lobby semantic request and event vocabulary (`Layer::Match`).

use crate::ui::lan_shell::{LanGameRow, LanPlayerRow, LanSelectionChange};

/// Semantic UI requests consumed by the LAN transport adapter. Controlled
/// captures use the same boundary; no request manufactures a successful reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LanServiceRequest {
    Refresh,
    SelectGame {
        game_id: Option<u64>,
        change: LanSelectionChange,
    },
    NameChanged,
    Chat {
        text: Vec<u16>,
    },
    Join {
        game_id: u64,
        observe: bool,
    },
    CancelJoin {
        game_id: u64,
    },
}

pub(crate) enum LanServiceEvent {
    Games(Vec<LanGameRow>),
    /// Projection of discovery, never the admitted MatchSession roster.
    Players {
        game_id: Option<u64>,
        players: Vec<LanPlayerRow>,
    },
    JoinDenied {
        game_id: u64,
        reason: u32,
    },
    JoinCanceled {
        game_id: u64,
    },
}
