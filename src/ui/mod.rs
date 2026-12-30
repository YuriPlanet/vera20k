//! Render-agnostic retail UI models and dialogs.
//!
//! Shells and the in-game sidebar keep layout and state here; app/render
//! layers draw them with the shared retail artwork and bitmap font.
//!
//! ## Dependency rules
//! - ui/ depends on: sim/ (reads game state, produces commands)
//! - ui/ does NOT depend on: assets/, render/, audio/, net/

pub mod campaign_score_shell;
pub mod asset_import;
pub mod coop_score_shell;
pub mod campaign_shell;
pub mod chat_box;
pub mod chat_translation;
pub mod game_screen;
pub mod get_mods_shell;
pub mod lan_shell;
pub mod left_sw_bar;
pub mod main_menu_dialogs;
pub mod main_menu_shell;
pub mod added_parts;
pub mod field_layout;
pub mod match_layout;
mod match_layout_tree;
pub mod messages;
pub mod mix_mods_shell;
pub mod mods_shell;
pub mod movies_credits_shell;
pub mod multiplayer_setup;
pub mod pause_menu;
pub mod per_factory;
pub mod play_profiles_shell;
pub mod replays_shell;
pub mod room_limits;
pub mod score_shell;
pub mod shell;
pub mod sidebar;
pub mod single_player_shell;
pub mod skirmish_shell;
pub mod sw_sidebar;
pub mod team_tools;
pub mod tooltips;
pub mod wol_buddy;
pub mod wol_chat;
pub mod wol_lobby;
pub mod wol_account;
pub mod wol_login;
pub mod wol_my_info;
pub mod wol_options;
pub mod wol_page;
pub mod wol_persona;
pub mod wol_quick_match;
pub mod wol_shell;
pub mod wol_verify;
// pub mod skirmish;
// pub mod dialog;
// pub mod settings;
