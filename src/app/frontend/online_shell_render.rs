// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Online shell renderers (LAN lobby, multiplayer setup, co-op score, WOL
//! dialogs) split out of `skirmish_shell_render` so the offline frontend layer
//! (`vera20k-app-frontend`) stays strictly free of online modules.

use super::skirmish_shell_render::{
    BoxLook, SHELL_CONTROL_DEPTH, SHELL_CONTROL_TEXT_DEPTH, SHELL_LABEL_TEXT_RGB,
    SHELL_LOWER_STRIP_DEPTH, SHELL_PARENT_BACKGROUND_DEPTH, chrome, controls, controller_tree,
    draw_order, gui_paint, in_game_shell, launcher_options, modals, paint_shell_box, preview,
    push_chat_send_key, shell_box, text, type3_button_frames,
};

mod coop_score;
mod lan_lobby;
mod multiplayer_setup;
mod wol_buddy;
mod wol_lobby;
mod wol_login;
mod wol_page;
mod wol_quick_match;

pub(crate) use coop_score::render_coop_score;
pub(crate) use lan_lobby::render_lan_lobby;
pub(crate) use multiplayer_setup::render_multiplayer_setup;
pub(crate) use wol_buddy::paint_wol_buddy_children;
pub(crate) use wol_lobby::{
    WolLobbyPaint, paint_wol_card_countries, paint_wol_lobby_children, paint_wol_lobby_popup,
    paint_wol_player_card,
};
pub(crate) use wol_login::{paint_wol_account_form, paint_wol_login_children};
pub(crate) use wol_page::{
    paint_wol_add_buddy, paint_wol_page_dialog, paint_wol_page_received, paint_wol_verify,
    surrender_draw,
};
pub(crate) use wol_quick_match::paint_wol_quick_match_children;
