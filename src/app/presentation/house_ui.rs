//! Re-export of match-layer House UI naming and colour helpers.
//!
//! Callers in `Layer::Match` and below import directly from
//! `crate::app::match_protocol::house_ui`.

pub(crate) use crate::app::match_protocol::house_ui::{HouseUiSources, country_display_name};
