//! Shared match-layer network and lobby protocol vocabulary (`Layer::Match`):
//! plain data types, map-transfer identity/staging checks, and campaign-room
//! invariants shared between match sessions, network services, and setup pages.

pub(crate) mod campaign_room;
pub(crate) mod lan;
pub(crate) mod maps;
pub(crate) mod network_setup;
pub(crate) mod wol;
