// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Closed owners for online shell state (LAN/network room setup state, room
//! creation preferences, WOL page art, WOL account globals, and WOL live
//! preferences).

use crate::render::main_menu_shell_chrome::WolPageArt;
use crate::ui::multiplayer_setup::MultiplayerSetupState;
use crate::ui::room_limits::RoomLimits;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::wol_lobby::RoomWatching;
use crate::ui::wol_login::WolAccountGlobals;
use crate::ui::wol_options::WolPreferences;

/// Active network setup UI interaction state; admitted session participants
/// belong to `MatchSession`.
#[derive(Debug, Default)]
pub struct MultiplayerSetupOwner {
    state: Option<MultiplayerSetupState>,
}

impl MultiplayerSetupOwner {
    pub fn is_some(&self) -> bool {
        self.state.is_some()
    }

    pub fn is_none(&self) -> bool {
        self.state.is_none()
    }

    pub fn as_ref(&self) -> Option<&MultiplayerSetupState> {
        self.state.as_ref()
    }

    pub fn as_mut(&mut self) -> Option<&mut MultiplayerSetupState> {
        self.state.as_mut()
    }

    pub fn set(&mut self, state: Option<MultiplayerSetupState>) {
        self.state = state;
    }
}

/// Host's remembered Create Game choices across LAN and online rooms.
#[derive(Debug, Default, Clone)]
pub struct OnlineRoomPrefsOwner {
    room_limits: RoomLimits,
    wol_room_name: Option<String>,
    wol_room_unranked: bool,
    wol_room_watching: RoomWatching,
    /// The host's last Auto-ready switch in its game room; `None` until it
    /// switches one, when an online room starts with the lobby's default.
    auto_ready: Option<bool>,
}

impl OnlineRoomPrefsOwner {
    pub fn room_limits(&self) -> RoomLimits {
        self.room_limits
    }

    pub fn set_room_limits(&mut self, limits: RoomLimits) {
        self.room_limits = limits;
    }

    pub fn set_room_players(&mut self, players: u8) {
        self.room_limits.players = players;
    }

    pub fn set_room_spectators(&mut self, spectators: bool) {
        self.room_limits.spectators = spectators;
    }

    pub fn wol_room_name(&self) -> Option<&str> {
        self.wol_room_name.as_deref()
    }

    pub fn set_wol_room_name(&mut self, name: Option<String>) {
        self.wol_room_name = name;
    }

    pub fn wol_room_unranked(&self) -> bool {
        self.wol_room_unranked
    }

    pub fn set_wol_room_unranked(&mut self, unranked: bool) {
        self.wol_room_unranked = unranked;
    }

    pub fn wol_room_watching(&self) -> RoomWatching {
        self.wol_room_watching
    }

    pub fn set_wol_room_watching(&mut self, watching: RoomWatching) {
        self.wol_room_watching = watching;
    }

    pub fn auto_ready(&self) -> Option<bool> {
        self.auto_ready
    }

    pub fn set_auto_ready(&mut self, on: bool) {
        self.auto_ready = Some(on);
    }
}

/// Loaded GPU art for active Westwood Online pages, freed as each page closes.
#[derive(Default)]
pub struct WolArtOwner {
    entries: Vec<(DialogResourceId, WolPageArt)>,
}

impl WolArtOwner {
    pub fn get(&self, dialog: DialogResourceId) -> Option<&WolPageArt> {
        self.entries
            .iter()
            .find(|(id, _)| *id == dialog)
            .map(|(_, art)| art)
    }

    pub fn insert(&mut self, dialog: DialogResourceId, art: WolPageArt) {
        self.free(dialog);
        self.entries.push((dialog, art));
    }

    pub fn free(&mut self, dialog: DialogResourceId) {
        self.entries.retain(|(id, _)| *id != dialog);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Process-lifetime Westwood Online account login globals.
#[derive(Debug, Default)]
pub struct WolAccountOwner {
    globals: WolAccountGlobals,
}

impl WolAccountOwner {
    pub fn globals(&self) -> &WolAccountGlobals {
        &self.globals
    }

    pub fn globals_mut(&mut self) -> &mut WolAccountGlobals {
        &mut self.globals
    }

    pub fn nickname(&self) -> &str {
        &self.globals.nickname
    }

    pub fn set_nickname(&mut self, nickname: String) {
        self.globals.nickname = nickname;
    }

    pub fn clear_password(&mut self) {
        self.globals.password.clear();
    }

    pub fn take_password(&mut self) -> String {
        std::mem::take(&mut self.globals.password)
    }

    pub fn generated_guest(&self) -> bool {
        self.globals.generated_guest
    }

    pub fn set_nickname_allocated(&mut self, allocated: bool) {
        self.globals.nickname_allocated = allocated;
    }

    pub fn clone_globals(&self) -> WolAccountGlobals {
        self.globals.clone()
    }

    pub fn auto_login_names(&self, auto_login: &str) -> bool {
        self.globals.auto_login_names(auto_login)
    }
}

/// Live `[WOnline]` preferences for the running client session.
#[derive(Debug, Default, Clone, Copy)]
pub struct WolPreferencesOwner {
    preferences: WolPreferences,
}

impl WolPreferencesOwner {
    pub fn get(&self) -> WolPreferences {
        self.preferences
    }

    pub fn as_ref(&self) -> &WolPreferences {
        &self.preferences
    }

    pub fn set(&mut self, preferences: WolPreferences) {
        self.preferences = preferences;
    }

    pub fn set_lobby_music(&mut self, lobby_music: i32) {
        self.preferences.lobby_music = lobby_music;
    }

    pub fn toggle_display_buddies(&mut self) -> bool {
        self.preferences.display_buddies = !self.preferences.display_buddies;
        self.preferences.display_buddies
    }

    pub fn toggle_display_clan(&mut self) -> bool {
        self.preferences.display_clan = !self.preferences.display_clan;
        self.preferences.display_clan
    }

    pub fn set_display_latin(&mut self, value: i32) {
        self.preferences.display_latin = value;
    }

    pub fn set_display_asian(&mut self, value: i32) {
        self.preferences.display_asian = value;
    }
}
