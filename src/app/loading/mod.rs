//! Loading owner (F12): map-load pipeline — init, init helpers, the loading
//! pump/session, native composition, progress rows, and the install
//! transition into InGame.

pub(crate) use vera20k_app_frontend::app::loading::{
    campaign_presentation, composition, progress_row, progress_state, render,
};
pub(crate) mod fresh_scenario;
pub(crate) mod init;
pub(crate) mod init_helpers;
pub(crate) mod network_rules;
pub(crate) mod part;
pub(crate) mod pump;
pub(crate) mod transitions;
