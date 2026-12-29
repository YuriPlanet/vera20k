//! Choose Map `0x6B` state (proc `0x005E6920`): the game-type list `0x6EB`,
//! the map list `0x553` and the three buttons.
//!
//! Both lists are the shell list subclass `0x00618D40` as `vera20k-gui`
//! lists ([`super::super::choose_map_page`]): a press on a row selects it and
//! plays GenericClick (`0x0061AA5A`), a press below the last row is ignored,
//! the scrollbar captures and repeats, and no key or wheel case exists
//! (`0x00618D40..0x0061C600`). This state keeps what the lists show.

#[path = "map_seats.rs"]
mod map_seats;

use crate::map::rmg::saved_seeds::SavedSeed;
use crate::map::skirmish_scenarios::{
    SkirmishScenarioRecord, SkirmishScenarioSource, filter_records_for_mode, is_valid_map,
    upsert_random_map_sentinel,
};
use crate::skirmish_modes::{SkirmishGameMode, mode_by_id};
use crate::ui::shell::modal::ShellBox;
use crate::ui::shell::static_reveal::DialogStatics;
use vera20k_gui::shell::list::{ListMetrics, ShellListGeometry};

use super::super::layout::{ChooseMapModalButton, ChooseMapModalLayout, RectPx};
use super::super::map_browser::{
    self, ALL, CAMPAIGNS, CHOICE, Campaigns, GAME_TYPES, MapFilters, MissionPick,
};
use super::super::online_map_folders::OnlineMapFolders;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishModeSelection {
    pub id: i32,
    /// Only needed for a non-first entry with this numeric ID. The catalog
    /// stays fixed for the lifetime of the shell.
    catalog_index: Option<usize>,
}

impl From<i32> for SkirmishModeSelection {
    fn from(id: i32) -> Self {
        Self {
            id,
            catalog_index: None,
        }
    }
}

impl SkirmishModeSelection {
    pub fn for_skirmish_row(index: usize, modes: &[SkirmishGameMode]) -> Option<Self> {
        let mode = modes.get(index)?;
        // The catalog is sorted by ID. Only a duplicate needs a row index.
        let use_index = index > 0 && modes[index - 1].id == mode.id;
        Some(Self {
            id: mode.id,
            catalog_index: use_index.then_some(index),
        })
    }

    pub fn resolve(self, modes: &[SkirmishGameMode]) -> Option<&SkirmishGameMode> {
        match self.catalog_index {
            Some(index) => modes.get(index).filter(|mode| mode.id == self.id),
            None => mode_by_id(modes, self.id),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChooseMapSelection {
    pub mode: SkirmishModeSelection,
    pub record_index: Option<usize>,
}

/// The buttons of Use Map's two-button box: OK (or Download) and Cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptButton {
    Ok,
    Cancel,
}

/// What Use Map's box asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptKind {
    /// Occupied AI rows would not fit the chosen map
    /// (`0x005E7285..0x005E7336`): `GUI:EjectAIPlayers` with OK and Cancel.
    /// OK goes on with the selection; Cancel keeps the chooser.
    EjectAi,
    /// A guest would leave the room or have to watch instead of playing.
    EjectPlayers,
    /// VERA: the chosen map is only in the online map library. Download
    /// saves it in VERA's maps folder.
    Download,
    /// Its download is running; only Cancel works.
    Downloading,
    /// Its download failed; Download tries again.
    DownloadFailed,
    /// It arrived but could not be saved in VERA's maps folder; Download
    /// tries again.
    SaveFailed,
    /// It is saved in VERA's maps folder. The box waits: OK goes on with the
    /// selection, and Cancel keeps the chooser with the map selected.
    Downloaded,
    /// VERA: the random-map dialog's seed could not be saved, so no random
    /// map is selected. Either button keeps the chooser.
    RandomMapFailed,
}

/// What answering Use Map's box does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapPromptAnswer {
    /// Go on with the selection.
    UseMap,
    /// Download the selected online map.
    Download,
    /// Close the box, stopping any download, and keep the chooser.
    Close,
    /// Nothing: Download waits while one runs.
    Wait,
}

/// Use Map's two-button box over the chooser. Its buttons are the shared
/// box's widgets ([`Self::shell_box`]), which keep the press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChooseMapPrompt {
    pub selection: ChooseMapSelection,
    pub kind: ChooseMapPromptKind,
}

impl ChooseMapPrompt {
    /// The box as it paints and takes the pointer: the two-button message
    /// box `0x120` with `body` over OK (`ok`'s caption) and Cancel, OK
    /// greyed while a download runs.
    pub fn shell_box(&self, body: String, ok: String, cancel: String) -> ShellBox {
        use crate::ui::shell::modal::control::{CANCEL, OK};
        ShellBox::new(crate::ui::shell::descriptor::DialogResourceId(0x120), body)
            .button(OK, ok)
            .button(CANCEL, cancel)
            .disabled(OK, !self.button_enabled(ChooseMapPromptButton::Ok))
    }

    /// The button Enter answers with: Cancel on the eject question
    /// (`0x005D370D`); VERA's boxes take it as OK, as the room's
    /// missing-map offer does (a running download's greyed OK takes none).
    pub fn default_button(&self) -> u16 {
        use crate::ui::shell::modal::control::{CANCEL, OK};
        match self.kind {
            ChooseMapPromptKind::EjectAi | ChooseMapPromptKind::EjectPlayers => CANCEL,
            _ => OK,
        }
    }

    /// Whether a button takes presses: Download waits while one runs.
    pub fn button_enabled(&self, button: ChooseMapPromptButton) -> bool {
        button == ChooseMapPromptButton::Cancel || self.kind != ChooseMapPromptKind::Downloading
    }

    /// What OK (`ok`) or Cancel does, from a click or a key.
    pub fn answer(&self, ok: bool) -> ChooseMapPromptAnswer {
        use ChooseMapPromptKind as Kind;
        match (self.kind, ok) {
            (_, false) | (Kind::RandomMapFailed, true) => ChooseMapPromptAnswer::Close,
            (Kind::EjectAi | Kind::EjectPlayers | Kind::Downloaded, true) => {
                ChooseMapPromptAnswer::UseMap
            }
            (Kind::Downloading, true) => ChooseMapPromptAnswer::Wait,
            (Kind::Download | Kind::DownloadFailed | Kind::SaveFailed, true) => {
                ChooseMapPromptAnswer::Download
            }
        }
    }
}

/// Whether any AI row at or past the map's player limit is occupied
/// (`0x006ACCA0`: rows from slot `limit` on whose type is Easy, Normal or
/// Hard; a limit of 8 or more never ejects). VERA's rows past the seventh
/// count the same way, so only a limit past every row never ejects.
pub fn ai_rows_beyond_limit_occupied(
    opponents: &[super::SkirmishShellOpponent],
    limit: i32,
) -> bool {
    opponents
        .iter()
        .skip(limit.max(1) as usize - 1)
        .any(|opponent| opponent.row_type != super::SkirmishAiRowType::None)
}

/// The library and its optional category list share one row.
pub const ONLINE_MAPS_ROW: i32 = i32::MIN;

/// Maps the player starred.
pub const FAVORITES_ROW: i32 = i32::MIN + 1;

/// The folder of seeds saved from Create Random Map.
pub const RANDOM_MAPS_ROW: i32 = i32::MIN + 2;

// The website's gallery category IDs. These chooser rows are local navigation;
// Use Map still returns the actual game type admitted by the selected map.
const FIRST_ONLINE_CATEGORY: i32 = RANDOM_MAPS_ROW + 1;
const ONLINE_CATEGORIES: [(&str, &str); 8] = [
    ("missions", "VERA:OnlineMapMissions"),
    ("survival", "VERA:OnlineMapSurvival"),
    ("duels", "VERA:OnlineMapDuels"),
    ("small", "VERA:OnlineMapSmall"),
    ("large", "VERA:OnlineMapLarge"),
    ("oil", "VERA:OnlineMapOil"),
    ("megawealth", "VERA:OnlineMapMegawealth"),
    ("navalwar", "VERA:OnlineMapNavalWar"),
];

impl SkirmishModeSelection {
    fn online_category(self) -> Option<(&'static str, &'static str)> {
        let index = self.id.checked_sub(FIRST_ONLINE_CATEGORY)?;
        ONLINE_CATEGORIES.get(usize::try_from(index).ok()?).copied()
    }

    pub fn online_category_label(self) -> Option<&'static str> {
        self.online_category().map(|(_, label)| label)
    }
}

/// Whether `mode_id` is a row VERA fills itself, not a game type.
fn is_own_row(mode_id: i32) -> bool {
    matches!(
        mode_id,
        ONLINE_MAPS_ROW | FAVORITES_ROW | RANDOM_MAPS_ROW | CAMPAIGNS | ALL | CHOICE | GAME_TYPES
    ) || SkirmishModeSelection::from(mode_id)
        .online_category()
        .is_some()
}

/// VERA: what a star is kept under: an online map's SHA-256, any other
/// map's lower-case file name. A random map has none.
pub fn favorite_key(record: &SkirmishScenarioRecord) -> Option<String> {
    match &record.source {
        SkirmishScenarioSource::Online(sha) => Some(sha.clone()),
        SkirmishScenarioSource::Synthetic => None,
        _ => (!record.file_name.is_empty()).then(|| record.file_name.to_ascii_lowercase()),
    }
}

/// Longest search text the chooser takes.
pub const SEARCH_MAX_CHARS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    GameTypes,
    OnlineMaps,
}

fn list_surface(window: RectPx) -> RectPx {
    RectPx::new(window.x, window.y, window.w + 1, window.h + 1)
}

#[derive(Debug, Clone)]
pub struct ChooseMapModalState {
    pub saved_selection: ChooseMapSelection,
    /// The room's eligible catalog entries, including duplicate IDs in mods.
    /// Folding the browser must never change which maps can be played.
    game_types: Vec<SkirmishModeSelection>,
    /// The visible destinations and the children of at most one open group.
    mode_rows: Vec<SkirmishModeSelection>,
    expanded: Option<Group>,
    online_folders: OnlineMapFolders,
    /// The game type whose maps are listed; the list cursor is on its row
    /// when it has one.
    pub selected_mode: SkirmishModeSelection,
    /// `0x583`'s enable, set when the map list is built (`0x005E6CB3`).
    random_maps_allowed: bool,
    context: ChooseMapContext,
    pub filtered_record_indices: Vec<usize>,
    /// A saved seed becomes a playable scenario only after generation.
    saved_seeds: Vec<SavedSeed>,
    filtered_seed_indices: Vec<usize>,
    campaigns: Campaigns,
    /// The last listed game type that allowed random maps.
    random_maps_mode: Option<SkirmishModeSelection>,
    /// Collections return an admitted game type for each map, preferring the current one.
    row_modes: Vec<SkirmishModeSelection>,
    /// VERA: typed text; every list shows only maps whose name holds it.
    pub search: String,
    pub filters: MapFilters,
    /// VERA: the maps the player starred, by [`favorite_key`]: a copy of
    /// the map library's, which owns and saves them.
    pub favorites: std::collections::BTreeSet<String>,
    /// The rows' text when the mode fills its own list (Cooperative's
    /// `+0x4C`: `"%d. %s"` per campaign); otherwise each record's name.
    pub row_labels: Option<Vec<String>>,
    /// VERA: per listed row, whether its map can be starred
    /// ([`favorite_key`]); the random map cannot.
    starrable_rows: Vec<bool>,
    /// The highlighted map's name when the game type was last clicked
    /// (`[0xAC0EC8]`), which a rebuilt list reselects.
    reselect_name: String,
    pub highlighted_filtered_index: Option<usize>,
    /// The lists' first rows; their scrollbars move them.
    pub mode_top_index: usize,
    pub map_top_index: usize,
    /// Partial wheel notches belong to the list under the pointer.
    pub(crate) mode_wheel: f32,
    pub(crate) map_wheel: f32,
    /// Heading `0x694` and status line `0x695`, alive while `0x105` hides
    /// the chooser. A child writes the status help from its own mouse moves;
    /// `0x6B` has no dialog hit test that clears it, so it keeps the last
    /// text over the background (`0x00611CBA..0x00611E8B`).
    pub statics: DialogStatics,
    /// Use Map's two-button box while it shows.
    pub message_box: Option<ChooseMapPrompt>,
    /// Exact seat changes awaiting a reply or the end of the chooser slide.
    seat_change: Option<map_seats::SeatChange>,
    /// The map Use Map accepted, kept here while `0x6B` slides out so a
    /// catalog change in the meantime (a kept online map replacing its row,
    /// `shell_maps::remap_catalog_rows`) can remap its record index.
    pub use_selection: Option<ChooseMapSelection>,
    /// Create Random Map hides the chooser (`0x005E6A0B`) until the
    /// random-map run returns. It then shows again (`0x005E6B51`) unless its
    /// Use Map closes it; it stays hidden while that Use Map's eject box asks.
    hidden: bool,
}

/// Native chooser admission depends on its caller: offline requires mode
/// vslot40, network lists all modes and observer callers require vslotBC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooseMapContext {
    Skirmish,
    /// `tournament_room`/`clan_room` are the WOL room tests `0x0077D940` and
    /// `0x0077D970`; both false on LAN.
    Network {
        observer: bool,
        tournament_room: bool,
        clan_room: bool,
    },
}
impl ChooseMapContext {
    /// `FillModeList` (`0x005D6130`), with its room tests at
    /// `0x005D6203..0x005D6237`.
    fn permits(self, mode: &SkirmishGameMode) -> bool {
        match self {
            Self::Skirmish => mode.class.policy().lists_in_skirmish,
            Self::Network {
                observer,
                tournament_room,
                clan_room,
            } => {
                (!observer || mode.class.policy().observers_allowed)
                    && (mode.wonline_tournament_allowed || !tournament_room)
                    && (mode.wonline_clan_tournament_allowed || !clan_room)
            }
        }
    }

    /// `IsValidMap`'s room test (`0x005D6409`): a tournament or clan room
    /// lists only official maps and the random map.
    fn official_only(self) -> bool {
        matches!(
            self,
            Self::Network {
                tournament_room: true,
                ..
            }
        )
    }
}

impl ChooseMapModalState {
    /// `0x497` (`0x005E6EA6`): the current game type (or the default) is
    /// selected, its maps listed with the current map selected and scrolled
    /// to the top of the list (`0x005E7000..0x005E701B`; the list clamps the
    /// top). The game-type list keeps its top at 0.
    ///
    /// Skirmish lists only the modes whose class answers vtable `+0x40`
    /// (`0x005D6263`). The fill's observer check (`0x005D6239`, vtable
    /// `+0xBC`) rejects only Cooperative, which that test already drops.
    pub fn open(
        context: ChooseMapContext,
        current_mode_id: i32,
        current_record_index: Option<usize>,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> Self {
        let selected_mode_id = mode_by_id(modes, current_mode_id)
            .or_else(|| modes.first())
            .map_or(current_mode_id, |mode| mode.id);
        let game_types: Vec<_> = modes
            .iter()
            .enumerate()
            .filter(|(_, mode)| context.permits(mode))
            .filter_map(|(index, mode)| {
                if context == ChooseMapContext::Skirmish {
                    SkirmishModeSelection::for_skirmish_row(index, modes)
                } else {
                    // Peers exchange only the ID, which resolves to the first match.
                    Some(mode.id.into())
                }
            })
            .collect();
        let mut state = Self {
            saved_selection: ChooseMapSelection {
                mode: current_mode_id.into(),
                record_index: current_record_index,
            },
            mode_rows: game_types.clone(),
            game_types,
            expanded: None,
            selected_mode: selected_mode_id.into(),
            online_folders: OnlineMapFolders::default(),
            random_maps_allowed: false,
            context,
            filtered_record_indices: Vec::new(),
            saved_seeds: Vec::new(),
            filtered_seed_indices: Vec::new(),
            campaigns: Campaigns::default(),
            random_maps_mode: None,
            row_modes: Vec::new(),
            search: String::new(),
            filters: MapFilters::default(),
            favorites: Default::default(),
            row_labels: None,
            starrable_rows: Vec::new(),
            reselect_name: String::new(),
            highlighted_filtered_index: None,
            mode_top_index: 0,
            map_top_index: 0,
            mode_wheel: 0.0,
            map_wheel: 0.0,
            statics: DialogStatics::default(),
            message_box: None,
            seat_change: None,
            use_selection: None,
            hidden: false,
        };
        state.build_map_list(modes, records);
        // The fill selects only the current scenario; when the list lacks it
        // no row is selected (`0x005D6504`, `0x005E6F99`).
        state.highlighted_filtered_index = current_record_index.and_then(|record| {
            state
                .filtered_record_indices
                .iter()
                .position(|idx| *idx == record)
        });
        state.scroll_map_selection_to_top(layout);
        state
    }

    /// Keep the real mode rows available for explicit rule selection.
    /// Collection IDs never leave the picker as launch modes.
    pub fn open_collections(
        &mut self,
        previous: Option<i32>,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.mode_rows = [
            CHOICE,
            ALL,
            FAVORITES_ROW,
            RANDOM_MAPS_ROW,
            CAMPAIGNS,
            GAME_TYPES,
            ONLINE_MAPS_ROW,
        ]
        .into_iter()
        .filter(|&id| match id {
            CHOICE | ALL => true,
            GAME_TYPES => !self.game_types.is_empty(),
            _ => self.mode_rows.contains(&id.into()),
        })
        .map(SkirmishModeSelection::from)
        .collect();
        self.expanded = None;
        if self.campaigns.current.is_some() {
            self.select_mode(CAMPAIGNS, modes, records, layout);
            return;
        }
        if self
            .selected_mode
            .resolve(modes)
            .is_some_and(|mode| mode.class == crate::skirmish_modes::MpModeClass::Cooperative)
        {
            return;
        }
        // A remembered view must not start a network request on opening
        // Skirmish. Local collections can still restore their selection.
        let previous = previous.filter(|&id| {
            self.context != ChooseMapContext::Skirmish
                || (id != ONLINE_MAPS_ROW
                    && SkirmishModeSelection::from(id).online_category().is_none())
        });
        // The library can arrive after the visit starts. Keep its root
        // selected if a remembered category isn't available yet.
        let target = match previous {
            Some(id) if self.can_browse(id.into()) => id,
            Some(id)
                if SkirmishModeSelection::from(id).online_category().is_some()
                    && self.can_browse(ONLINE_MAPS_ROW.into()) =>
            {
                ONLINE_MAPS_ROW
            }
            _ => CHOICE,
        };
        self.select_mode(target, modes, records, layout);
        if target == CHOICE
            && self.map_row_count() == 0
            && (!self.preloads_online_maps()
                || records.iter().any(SkirmishScenarioRecord::is_online))
        {
            self.select_mode(ALL, modes, records, layout);
        }
        self.restore_admitted_map(layout);
        self.mode_top_index = self
            .selected_mode_row()
            .unwrap_or(0)
            .saturating_add(1)
            .saturating_sub(self.mode_geometry(layout).visible_rows);
    }

    fn restore_admitted_map(&mut self, layout: &ChooseMapModalLayout) {
        if let Some(selected) = self.saved_selection.record_index
            && let Some(index) = self
                .filtered_record_indices
                .iter()
                .position(|i| *i == selected)
        {
            self.highlighted_filtered_index = Some(index);
            self.scroll_map_selection_to_top(layout);
        }
    }

    /// A campaign overlays the last ordinary map. Offer that map again when
    /// it is still playable, without changing the room until Use Map.
    pub fn back_to_maps(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.search.clear();
        self.select_mode(ALL, modes, records, layout);
        self.restore_admitted_map(layout);
        self.mode_top_index = 0;
    }

    pub fn map_title<'a>(&self, record: &'a SkirmishScenarioRecord) -> map_browser::MapTitle<'a> {
        map_browser::map_title(record, self.online_folders.digest(record))
    }

    pub fn dimensions(&self, record: &SkirmishScenarioRecord) -> Option<[u16; 2]> {
        self.online_folders.dimensions(record)
    }

    pub fn set_filters(
        &mut self,
        filters: MapFilters,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.filters = filters;
        if self.selected_mode.id == CHOICE && filters.active() {
            self.selected_mode = ALL.into();
        }
        self.rebuild_keeping_highlight(modes, records, layout);
    }

    pub fn game_types(&self) -> &[SkirmishModeSelection] {
        &self.game_types
    }

    /// The browser rows in display order, including group headings.
    pub fn mode_rows(&self) -> &[SkirmishModeSelection] {
        &self.mode_rows
    }

    /// Include the player's starred maps.
    pub fn add_favorites_row(&mut self, favorites: std::collections::BTreeSet<String>) {
        if !self.mode_rows.contains(&FAVORITES_ROW.into()) {
            self.mode_rows.push(FAVORITES_ROW.into());
        }
        self.favorites = favorites;
    }

    pub fn add_random_maps_row(&mut self, modes: &[SkirmishGameMode]) {
        let Some(mode) = self.random_maps_game_mode(modes) else {
            return;
        };
        self.random_maps_mode = Some(mode);
        if !self.mode_rows.contains(&RANDOM_MAPS_ROW.into()) {
            self.mode_rows.push(RANDOM_MAPS_ROW.into());
        }
    }

    /// Refresh the open folder by file identity so two saves with the same
    /// description remain distinct.
    pub fn set_saved_seeds(&mut self, mut seeds: Vec<SavedSeed>, layout: &ChooseMapModalLayout) {
        let selected = self
            .selected_saved_seed()
            .map(|seed| seed.file_name.clone());
        seeds.retain(SavedSeed::is_valid);
        seeds.sort_by_key(|seed| std::cmp::Reverse(seed.last_write_time));
        self.saved_seeds = seeds;
        self.filter_saved_seeds();
        self.highlighted_filtered_index = selected
            .and_then(|file| {
                self.filtered_seed_indices
                    .iter()
                    .position(|&idx| self.saved_seeds[idx].file_name == file)
            })
            .or_else(|| (!self.filtered_seed_indices.is_empty()).then_some(0));
        self.scroll_map_selection_to_top(layout);
    }

    /// Only an online host with a negotiated campaign catalog supplies rows.
    pub fn add_campaigns(&mut self, campaigns: Campaigns) {
        if self.context == ChooseMapContext::Skirmish || campaigns.is_empty() {
            return;
        }
        self.campaigns = campaigns;
        if !self.mode_rows.contains(&CAMPAIGNS.into()) {
            self.mode_rows.push(CAMPAIGNS.into());
        }
    }

    pub fn campaigns_selected(&self) -> bool {
        self.selected_mode.id == CAMPAIGNS
    }

    pub fn mission_row(&self, row: usize) -> Option<&map_browser::MissionRow> {
        self.campaigns.row(row)
    }

    pub fn selected_mission(&self) -> Option<&MissionPick> {
        self.mission_row(self.highlighted_filtered_index?)?
            .pick
            .as_ref()
    }

    pub(crate) fn selectable_row(&self, row: usize) -> bool {
        !self.campaigns_selected() || self.mission_row(row).is_some_and(|r| r.pick.is_some())
    }

    pub fn random_maps_selected(&self) -> bool {
        self.selected_mode.id == RANDOM_MAPS_ROW
    }

    /// Play a saved seed with the selected game type, the last eligible one,
    /// or the first listed type that allows the generator.
    pub fn random_maps_game_mode(
        &self,
        modes: &[SkirmishGameMode],
    ) -> Option<SkirmishModeSelection> {
        std::iter::once(self.selected_mode)
            .chain(self.random_maps_mode)
            .chain(self.game_types.iter().copied())
            .find(|row| {
                self.game_types.contains(row)
                    && row
                        .resolve(modes)
                        .is_some_and(|mode| mode.random_maps_allowed)
            })
    }

    pub fn selected_saved_seed(&self) -> Option<&SavedSeed> {
        self.saved_seed_at(self.highlighted_filtered_index?)
    }

    pub fn saved_seed_at(&self, row: usize) -> Option<&SavedSeed> {
        self.saved_seeds.get(*self.filtered_seed_indices.get(row)?)
    }

    fn filter_saved_seeds(&mut self) {
        let search = self.search.to_lowercase();
        self.filtered_seed_indices = self
            .saved_seeds
            .iter()
            .enumerate()
            .filter(|(_, seed)| {
                self.filters.matches(seed.players, seed.dimensions)
                    && (search.is_empty()
                        || seed
                            .description
                            .display_text()
                            .to_lowercase()
                            .contains(&search))
            })
            .map(|(index, _)| index)
            .collect();
    }

    fn map_row_indices(&self) -> &[usize] {
        if self.campaigns_selected() {
            &self.campaigns.filtered
        } else if self.random_maps_selected() {
            &self.filtered_seed_indices
        } else {
            &self.filtered_record_indices
        }
    }

    pub fn map_row_count(&self) -> usize {
        self.map_row_indices().len()
    }

    /// VERA: list the Online Maps row last. A room that takes only official
    /// maps has none.
    pub fn add_online_maps_row(&mut self) {
        if self.context.official_only() {
            return;
        }
        if !self.mode_rows.contains(&ONLINE_MAPS_ROW.into()) {
            self.mode_rows.push(ONLINE_MAPS_ROW.into());
        }
    }

    pub fn set_online_categories(&mut self, folders: OnlineMapFolders) {
        self.online_folders = folders;
    }

    fn can_browse(&self, mode: SkirmishModeSelection) -> bool {
        if mode.online_category().is_some() {
            self.online_folders.has_categories() && self.mode_rows.contains(&ONLINE_MAPS_ROW.into())
        } else if is_own_row(mode.id) {
            mode.id != GAME_TYPES && self.mode_rows.contains(&mode)
        } else {
            self.game_types.contains(&mode)
        }
    }

    /// The arrow on a parent reflects the open group, independently of the
    /// selection supplying the right-hand list.
    pub fn group_open(&self, id: i32) -> Option<bool> {
        match id {
            GAME_TYPES => Some(self.expanded == Some(Group::GameTypes)),
            ONLINE_MAPS_ROW => Some(self.expanded == Some(Group::OnlineMaps)),
            _ => None,
        }
    }

    fn toggle_group(&mut self, group: Group, layout: &ChooseMapModalLayout) {
        self.expanded = (self.expanded != Some(group)).then_some(group);
        self.sync_group_rows(layout);
    }

    fn sync_group_rows(&mut self, layout: &ChooseMapModalLayout) {
        self.mode_rows.retain(|row| row.online_category().is_none());
        if let Some(index) = self.mode_rows.iter().position(|row| row.id == GAME_TYPES) {
            self.mode_rows.retain(|row| is_own_row(row.id));
            if self.expanded == Some(Group::GameTypes) {
                self.mode_rows
                    .splice(index + 1..index + 1, self.game_types.iter().copied());
            }
        }
        if self.expanded == Some(Group::OnlineMaps) && self.online_folders.has_categories() {
            self.mode_rows.extend(
                (0..ONLINE_CATEGORIES.len())
                    .map(|i| SkirmishModeSelection::from(FIRST_ONLINE_CATEGORY + i as i32)),
            );
        }
        let geometry = self.mode_geometry(layout);
        self.mode_top_index = self.mode_top_index.min(geometry.max_top);
        if let Some(parent) = self
            .mode_rows
            .iter()
            .position(|row| self.group_open(row.id) == Some(true))
        {
            let focus = self
                .selected_mode_row()
                .filter(|&row| row > parent && self.mode_rows[row].id != ONLINE_MAPS_ROW)
                .unwrap_or(parent + 1);
            self.mode_top_index = self
                .mode_top_index
                .min(parent)
                .max((focus + 1).saturating_sub(geometry.visible_rows))
                .min(geometry.max_top);
        }
    }

    /// Whether the Favorites row is the selected one.
    pub fn favorites_selected(&self) -> bool {
        self.selected_mode.id == FAVORITES_ROW
    }

    /// VERA: the catalog's rows changed (the library arrived, or a map was
    /// kept): the list shows them, keeping the highlighted map.
    pub fn refresh(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        if self.selected_mode.online_category().is_some() && !self.online_folders.has_categories() {
            self.selected_mode = ONLINE_MAPS_ROW.into();
        }
        // New library data can add or remove category rows. Leave the
        // player's scroll position alone while browsing the same rows.
        if self.expanded == Some(Group::OnlineMaps)
            && self.online_folders.has_categories()
                != self
                    .mode_rows
                    .last()
                    .is_some_and(|row| row.online_category().is_some())
        {
            self.sync_group_rows(layout);
        }
        if self.row_labels.is_none() {
            self.rebuild_keeping_highlight(modes, records, layout);
        }
    }

    /// Only an online room can wait for library entries before the
    /// player chooses Online Maps. Skirmish starts with the local catalog.
    pub fn preloads_online_maps(&self) -> bool {
        self.context != ChooseMapContext::Skirmish
            && self.mode_rows.contains(&ONLINE_MAPS_ROW.into())
    }

    /// Whether Online Maps or one of its categories is selected.
    pub fn online_maps_selected(&self) -> bool {
        self.selected_mode.id == ONLINE_MAPS_ROW || self.selected_mode.online_category().is_some()
    }

    fn matches_search(&self, record: &SkirmishScenarioRecord, query: &str) -> bool {
        self.filters
            .matches(record.player_capacity, self.dimensions(record))
            && (query.is_empty()
                || record.display_name.to_lowercase().contains(query)
                || {
                    let title = self.map_title(record);
                    title.name.to_lowercase().contains(query)
                        || title.version.to_lowercase().contains(query)
                }
                || record.file_name.to_lowercase().contains(query)
                || record
                    .author
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase().contains(query))
                || ONLINE_CATEGORIES.iter().any(|(slug, label)| {
                    self.online_folders.includes(record, Some(slug))
                        && (slug.contains(query)
                            || crate::i18n::tr(label).to_lowercase().contains(query))
                }))
    }

    /// Whether `record` is a map the player starred.
    pub fn is_favorite(&self, record: &SkirmishScenarioRecord) -> bool {
        favorite_key(record).is_some_and(|key| self.favorites.contains(&key))
    }

    pub fn mode_geometry(&self, layout: &ChooseMapModalLayout) -> ShellListGeometry {
        let mut metrics = ListMetrics::scaled(layout.scale);
        if self.mode_rows.iter().any(|r| r.id == GAME_TYPES) {
            // Leave room for all nine standard modes and the seven root rows.
            // Larger mod catalogs keep the list's regular scroll behavior.
            let room = (layout.mode_list.h - 1) / 16;
            let scaled = |n: f32| (n * layout.scale.factor()).round() as i32;
            metrics.row_h = room.clamp(scaled(17.0).max(1), scaled(24.0).max(1));
        }
        ShellListGeometry::new(
            list_surface(layout.mode_list),
            self.mode_rows.len(),
            self.mode_top_index,
            metrics,
        )
    }

    /// Only scenario rows have terrain pictures. Campaigns, Cooperative
    /// stages and saved random seeds retain their compact text lists.
    pub fn shows_map_pictures(&self) -> bool {
        !self.campaigns_selected() && !self.random_maps_selected() && self.row_labels.is_none()
    }

    pub fn map_geometry(&self, layout: &ChooseMapModalLayout) -> ShellListGeometry {
        let mut metrics = ListMetrics::scaled(layout.scale);
        let surface = list_surface(layout.map_list);
        let count = self.map_row_count();
        if !self.shows_map_pictures() {
            return ShellListGeometry::new(surface, count, self.map_top_index, metrics);
        }
        // Fit the nearest whole number of two-line rows. The wide page is
        // one pixel shy of ten 40px rows and would leave a blank band.
        let height = (layout.map_list.h - 1).max(1) as f32;
        let visible = (height / (40.0 * layout.scale.factor())).round().max(1.0);
        metrics.row_h = (height / visible).round().max(1.0) as i32;
        ShellListGeometry::with_visible_rows(
            surface,
            count,
            visible as usize,
            self.map_top_index,
            metrics,
        )
    }

    pub fn selected_record_index(&self) -> Option<usize> {
        self.highlighted_filtered_index
            .and_then(|idx| self.filtered_record_indices.get(idx).copied())
    }

    /// A hidden selection highlights its parent without replacing the
    /// catalog entry used by Use Map.
    pub fn selected_mode_row(&self) -> Option<usize> {
        let find = |mode| self.mode_rows.iter().position(|&row| row == mode);
        find(self.selected_mode).or_else(|| {
            if self.selected_mode.online_category().is_some() {
                find(ONLINE_MAPS_ROW.into())
            } else if self.game_types.contains(&self.selected_mode) {
                find(GAME_TYPES.into())
            } else {
                None
            }
        })
    }

    fn build_map_list(&mut self, modes: &[SkirmishGameMode], records: &[SkirmishScenarioRecord]) {
        self.build_map_rows(modes, records);
        self.starrable_rows = self
            .filtered_record_indices
            .iter()
            .map(|index| records.get(*index).and_then(favorite_key).is_some())
            .collect();
    }

    fn build_map_rows(&mut self, modes: &[SkirmishGameMode], records: &[SkirmishScenarioRecord]) {
        self.row_labels = None;
        self.row_modes.clear();
        self.filtered_seed_indices.clear();
        self.campaigns.filtered.clear();
        if self.campaigns_selected() {
            self.filtered_record_indices.clear();
            self.random_maps_allowed = false;
            self.campaigns.filter(&self.search.trim().to_lowercase());
            return;
        }
        if self.random_maps_selected() {
            self.filtered_record_indices.clear();
            self.filter_saved_seeds();
            self.random_maps_allowed = self.random_maps_game_mode(modes).is_some();
            return;
        }
        let query = self.search.trim().to_lowercase();
        if is_own_row(self.selected_mode.id) {
            // Prefer the active game type, then the first listed one that
            // takes the map. Cooperative has its own campaign list.
            let favorites = self.favorites_selected();
            let collection = matches!(self.selected_mode.id, CHOICE | ALL);
            let category = self.selected_mode.online_category().map(|(slug, _)| slug);
            let online_listed = self.mode_rows.contains(&ONLINE_MAPS_ROW.into());
            let mut listed: Vec<_> = self
                .game_types
                .iter()
                .filter_map(|row| row.resolve(modes).map(|mode| (*row, mode)))
                .filter(|(_, mode)| mode.class != crate::skirmish_modes::MpModeClass::Cooperative)
                .collect();
            listed.sort_by_key(|(row, _)| *row != self.saved_selection.mode);
            let mut rows: Vec<_> = (0..records.len())
                .filter(|index| {
                    let record = &records[*index];
                    if record.is_online() && !online_listed {
                        return false;
                    }
                    let listed = if collection {
                        self.selected_mode.id == ALL
                            || map_browser::recommended(record, self.online_folders.digest(record))
                    } else if favorites {
                        self.is_favorite(record)
                    } else {
                        self.online_folders.includes(record, category)
                    };
                    listed && self.matches_search(record, &query)
                })
                .filter_map(|index| {
                    let (row, _) = listed.iter().find(|(_, mode)| {
                        is_valid_map(&records[index], mode, self.context.official_only())
                    })?;
                    Some((index, *row))
                })
                .collect();
            if collection {
                rows.sort_by_key(|(index, _)| {
                    let record = &records[*index];
                    let area = self
                        .dimensions(record)
                        .map_or(0, |[w, h]| u32::from(w) * u32::from(h));
                    std::cmp::Reverse((record.player_capacity, area))
                });
            } else if !favorites {
                rows.sort_by_key(|(index, _)| !self.is_favorite(&records[*index]));
            }
            (self.filtered_record_indices, self.row_modes) = rows.into_iter().unzip();
            self.random_maps_allowed = collection && self.random_maps_game_mode(modes).is_some();
            return;
        }
        let mode = self.selected_mode.resolve(modes);
        // A specific mode lists its installed scenarios.
        self.filtered_record_indices = mode
            .map(|mode| filter_records_for_mode(records, mode, self.context.official_only()))
            .unwrap_or_default()
            .into_iter()
            .filter(|index| {
                !records[*index].is_online() && self.matches_search(&records[*index], &query)
            })
            .collect();
        self.random_maps_allowed = mode.is_some_and(|mode| mode.random_maps_allowed);
    }

    /// `LB_SETTOPINDEX(selection)`, clamped by the list.
    fn scroll_map_selection_to_top(&mut self, layout: &ChooseMapModalLayout) {
        let max_top = self.map_geometry(layout).max_top;
        let index = self.highlighted_filtered_index.unwrap_or(0);
        self.map_top_index = index
            .saturating_sub(usize::from(self.campaigns_selected()))
            .min(max_top);
    }

    /// Rebuild the map list for the selected game type and reselect the map
    /// whose name matches the highlighted one (`[0xAC0EC8]`; the last match
    /// wins, row 0 when none), scrolled to the top (`0x005E6C81..0x005E6D43`).
    pub fn select_mode(
        &mut self,
        mode: impl Into<SkirmishModeSelection>,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> bool {
        let mode = mode.into();
        if !self.can_browse(mode) || (!is_own_row(mode.id) && mode.resolve(modes).is_none()) {
            return false;
        }
        self.reselect_name = self
            .selected_record_index()
            .and_then(|record| records.get(record))
            .map(|record| record.display_name.clone())
            .unwrap_or_default();
        self.selected_mode = mode;
        self.expanded = if self.online_maps_selected() {
            Some(Group::OnlineMaps)
        } else if !is_own_row(mode.id) && self.expanded == Some(Group::GameTypes) {
            Some(Group::GameTypes)
        } else {
            None
        };
        self.sync_group_rows(layout);
        self.random_maps_mode = self.random_maps_game_mode(modes);
        self.build_map_list(modes, records);
        self.reselect(records, layout);
        true
    }

    fn reselect(&mut self, records: &[SkirmishScenarioRecord], layout: &ChooseMapModalLayout) {
        if self.campaigns_selected() {
            self.highlighted_filtered_index = self
                .campaigns
                .current
                .as_ref()
                .and_then(|current| {
                    (0..self.map_row_count()).find(|&i| {
                        self.mission_row(i).and_then(|row| row.pick.as_ref()) == Some(current)
                    })
                })
                .or_else(|| self.first_selectable_row());
            self.scroll_map_selection_to_top(layout);
            return;
        }
        let name = &self.reselect_name;
        let matched = self.filtered_record_indices.iter().rposition(|record| {
            records
                .get(*record)
                .is_some_and(|record| &record.display_name == name)
        });
        self.highlighted_filtered_index =
            matched.or_else(|| (self.map_row_count() > 0).then_some(0));
        self.scroll_map_selection_to_top(layout);
    }

    /// VERA: new search text rebuilds the list, keeping the highlighted map
    /// when it still shows. A list the mode fills itself (Cooperative) stays.
    pub fn set_search(
        &mut self,
        text: String,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        self.search = text.chars().take(SEARCH_MAX_CHARS).collect();
        if self.selected_mode.id == CHOICE && !self.search.trim().is_empty() {
            self.selected_mode = ALL.into();
        }
        if self.row_labels.is_none() {
            self.rebuild_keeping_highlight(modes, records, layout);
        }
    }

    /// VERA: star or unstar the highlighted map. Returns its
    /// [`favorite_key`] and whether it is now starred.
    pub fn toggle_favorite(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) -> Option<(String, bool)> {
        let key = self
            .favorite_button(records)
            .and_then(|_| favorite_key(records.get(self.selected_record_index()?)?))?;
        let starred = !self.favorites.remove(&key);
        if starred {
            self.favorites.insert(key.clone());
        }
        self.rebuild_keeping_highlight(modes, records, layout);
        Some((key, starred))
    }

    /// The favorite button's state: `Some(starred)` while a map that can
    /// be starred is highlighted. A list the mode fills itself
    /// (Cooperative) and a random map have none.
    pub fn favorite_button(&self, records: &[SkirmishScenarioRecord]) -> Option<bool> {
        if self.row_labels.is_some() {
            return None;
        }
        let record = records.get(self.selected_record_index()?)?;
        favorite_key(record).map(|key| self.favorites.contains(&key))
    }

    fn first_selectable_row(&self) -> Option<usize> {
        (0..self.map_row_count()).find(|&i| self.selectable_row(i))
    }

    fn rebuild_keeping_highlight(
        &mut self,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
    ) {
        let highlighted = self
            .highlighted_filtered_index
            .and_then(|i| self.map_row_indices().get(i).copied());
        self.build_map_list(modes, records);
        self.highlighted_filtered_index = highlighted
            .and_then(|index| self.map_row_indices().iter().position(|row| *row == index))
            .or_else(|| self.first_selectable_row());
        self.keep_highlight_in_view(layout);
    }

    /// Keep a full row visible after filtering or keyboard navigation.
    pub(crate) fn keep_highlight_in_view(&mut self, layout: &ChooseMapModalLayout) {
        let geometry = self.map_geometry(layout);
        let mut top = self.map_top_index;
        if let Some(row) = self.highlighted_filtered_index {
            top = top
                .min(row)
                .max((row + 1).saturating_sub(geometry.visible_rows));
        }
        self.map_top_index = top.min(geometry.max_top);
    }

    /// A mode that fills its own list (Cooperative's `+0x4C`) replaces the
    /// rows built from the mode's valid records: `(record, text)` each. When
    /// the chooser opens the current record is selected (`0x005E6F99`);
    /// after a game-type click the name highlighted before it is
    /// (`0x005E6CA2..0x005E6D43`).
    pub fn replace_rows(
        &mut self,
        rows: Vec<(usize, String)>,
        records: &[SkirmishScenarioRecord],
        layout: &ChooseMapModalLayout,
        clicked: bool,
    ) {
        let current = self.saved_selection.record_index;
        let (indices, labels) = rows.into_iter().unzip();
        self.filtered_record_indices = indices;
        self.row_labels = Some(labels);
        if clicked {
            self.reselect(records, layout);
        } else {
            self.highlighted_filtered_index = current.and_then(|record| {
                self.filtered_record_indices
                    .iter()
                    .position(|idx| *idx == record)
            });
            self.scroll_map_selection_to_top(layout);
        }
    }

    /// `LB_ADDSTRING` then `LB_SETITEMDATA` on the map list: a row at the
    /// end, the selection unchanged.
    pub fn push_row(&mut self, record: usize, label: String) {
        self.filtered_record_indices.push(record);
        if let Some(labels) = self.row_labels.as_mut() {
            labels.push(label);
        }
    }

    /// The last row's `LB_DELETESTRING`; a selection on it first moves to
    /// the row before (`LB_SETCURSEL(count - 2)`, none for a single row).
    pub fn pop_row(&mut self) {
        let Some(last) = self.filtered_record_indices.len().checked_sub(1) else {
            return;
        };
        if self.highlighted_filtered_index == Some(last) {
            self.highlighted_filtered_index = last.checked_sub(1);
        }
        self.filtered_record_indices.pop();
        if let Some(labels) = self.row_labels.as_mut() {
            labels.pop();
        }
    }

    /// A group can put a different mode at the same row between clicks.
    /// Skip a repeated selection only when both row and catalog entry match.
    /// Returns whether the map list changed.
    pub fn click_mode_row(
        &mut self,
        row: usize,
        layout: &ChooseMapModalLayout,
        modes: &[SkirmishGameMode],
        records: &[SkirmishScenarioRecord],
        last_mode_row: &mut Option<usize>,
    ) -> bool {
        let Some(&mode) = self.mode_rows.get(row) else {
            return false;
        };
        // Folding a branch leaves the current selection, search, filters
        // and map preview intact. Never publish a group as a game type.
        if mode.id == GAME_TYPES {
            self.toggle_group(Group::GameTypes, layout);
            return false;
        }
        if mode.id == ONLINE_MAPS_ROW && self.online_maps_selected() {
            self.toggle_group(Group::OnlineMaps, layout);
            return false;
        }
        if *last_mode_row == Some(row) && self.selected_mode == mode && !is_own_row(mode.id) {
            return false;
        }
        *last_mode_row = Some(row);
        // A second press on the active category removes its filter.
        let mode = if mode.online_category().is_some() && self.selected_mode == mode {
            ONLINE_MAPS_ROW.into()
        } else {
            mode
        };
        if self.campaigns_selected()
            || matches!(
                mode.id,
                CHOICE | ALL | FAVORITES_ROW | RANDOM_MAPS_ROW | CAMPAIGNS
            )
        {
            self.filters = MapFilters::default();
            self.search.clear();
        }
        self.select_mode(mode, modes, records, layout);
        true
    }

    pub fn accept_selection(&self) -> Option<ChooseMapSelection> {
        let mode = if is_own_row(self.selected_mode.id) {
            *self.row_modes.get(self.highlighted_filtered_index?)?
        } else {
            self.selected_mode
        };
        Some(ChooseMapSelection {
            mode,
            record_index: Some(self.selected_record_index()?),
        })
    }

    /// Whether Create Random Map is enabled: the built list's mode admits
    /// random maps (`MultiplayerGameMode::RandomMapsAllowed` `0x005D6350`,
    /// read at `0x005E6CAF` and `0x005E6F6F`).
    pub fn random_map_button_enabled(&self) -> bool {
        self.random_maps_allowed
    }

    /// Create Random Map follows the game type; VERA's favorite button is
    /// enabled while a map that can be starred is highlighted in a list of
    /// maps.
    pub fn button_enabled(&self, button: ChooseMapModalButton) -> bool {
        match button {
            // The second button returns to maps while browsing missions.
            ChooseMapModalButton::CreateRandomMap0x583 => {
                self.campaigns_selected() || self.random_map_button_enabled()
            }
            ChooseMapModalButton::UseMap0x6c5 if self.campaigns_selected() => {
                self.selected_mission().is_some()
            }
            ChooseMapModalButton::UseMap0x6c5 if self.random_maps_selected() => {
                self.selected_saved_seed().is_some()
            }
            ChooseMapModalButton::UseMap0x6c5 => self.selected_record_index().is_some(),
            ChooseMapModalButton::Favorite => {
                self.row_labels.is_none()
                    && self
                        .highlighted_filtered_index
                        .and_then(|row| self.starrable_rows.get(row))
                        .is_some_and(|starrable| *starrable)
            }
            _ => true,
        }
    }

    pub const fn cancel_selection(&self) -> ChooseMapSelection {
        self.saved_selection
    }

    /// Create Random Map: the chooser has slid out and hides (`0x005E6A0B`).
    pub fn hide(&mut self) {
        self.hidden = true;
    }

    /// `ShowWindow` (`0x005E6B51`): a hidden chooser shows again, and its
    /// first paint slides it in.
    pub fn show(&mut self) {
        self.hidden = false;
    }

    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Cancel on Use Map's box: Use Map returns false and the chooser
    /// stays (`0x005E733B..0x005E7348`). A chooser the random-map run hid
    /// shows again (`0x005E6B47`). False when no box was up.
    pub fn close_prompt(&mut self) -> bool {
        if self.message_box.take().is_none() {
            return false;
        }
        self.seat_change = None;
        self.show();
        true
    }

    /// VERA: the random-map dialog could not save its seed. The box says so
    /// over the chooser the run hid, which has no random map selected.
    pub fn show_random_map_failure(&mut self) {
        self.message_box = Some(ChooseMapPrompt {
            selection: ChooseMapSelection {
                mode: self.selected_mode,
                record_index: None,
            },
            kind: ChooseMapPromptKind::RandomMapFailed,
        });
    }

    pub fn create_random_map(
        &mut self,
        records: &mut Vec<SkirmishScenarioRecord>,
        modes: &[SkirmishGameMode],
        display_name: impl Into<String>,
        player_capacity: i32,
        layout: &ChooseMapModalLayout,
    ) -> Option<usize> {
        // Keep the late defense even though normal input is disabled earlier:
        // direct/programmatic callers must not write a disallowed sentinel.
        if !self.random_map_button_enabled() {
            return None;
        }

        if is_own_row(self.selected_mode.id) {
            self.selected_mode = self.random_maps_game_mode(modes)?;
        }
        self.filters = MapFilters::default();
        self.search.clear();
        let record_index = upsert_random_map_sentinel(records, display_name, player_capacity);
        self.build_map_list(modes, records);
        self.highlighted_filtered_index = self
            .filtered_record_indices
            .iter()
            .position(|idx| *idx == record_index)
            .or_else(|| (!self.filtered_record_indices.is_empty()).then_some(0));
        self.scroll_map_selection_to_top(layout);
        Some(record_index)
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::skirmish_modes::stock_skirmish_modes;
    use crate::ui::skirmish_shell::compute_choose_map_modal_layout;

    // The chooser's widgets driven as the app drives them, one shell
    // controller per test thread.
    thread_local! {
        static UI: std::cell::RefCell<crate::ui::shell::controller::DialogController> =
            Default::default();
    }

    fn record(name: &str) -> SkirmishScenarioRecord {
        let mut record = SkirmishScenarioRecord::concrete_from_ini(
            0,
            crate::map::skirmish_scenarios::SkirmishScenarioSource::Synthetic,
            &format!("{name}.map"),
            &crate::rules::ini_parser::IniFile::from_str(""),
        );
        record.display_name = name.to_string();
        record.game_modes.clear();
        record
    }

    fn record_for(name: &str, game_modes: &[&str]) -> SkirmishScenarioRecord {
        let mut record = record(name);
        record.game_modes = game_modes.iter().map(|mode| mode.to_string()).collect();
        record
    }

    fn test_campaigns(current: Option<MissionPick>) -> Campaigns {
        let mut campaigns = Campaigns::new(current);
        for (id, title) in [("one", "Northern Front"), ("two", "Southern Front")] {
            campaigns.add_series(
                id,
                title.into(),
                None,
                [
                    ("intro".into(), "Arrival".into()),
                    ("end".into(), "Last Stand".into()),
                ]
                .into_iter(),
            );
        }
        campaigns
    }

    #[test]
    fn browser_folds_game_types_without_changing_the_selected_map() {
        use crate::ui::skirmish_shell::{choose_map_page, page::Pointer};
        let modes = stock_skirmish_modes();
        let mut map = record_for("Frozen sea", &["standard"]);
        map.player_capacity = 30;
        map.dimensions = Some([155, 335]);
        let records = [map];
        for (w, h) in [(640, 480), (800, 600), (1280, 720)] {
            let layout = compute_choose_map_modal_layout(w, h);
            let context = ChooseMapContext::Network {
                observer: false,
                tournament_room: false,
                clan_room: false,
            };
            let mut modal =
                ChooseMapModalState::open(context, 1, Some(0), &modes, &records, &layout);
            modal.add_favorites_row(Default::default());
            modal.add_random_maps_row(&modes);
            modal.add_campaigns(test_campaigns(None));
            modal.add_online_maps_row();
            modal.open_collections(Some(ALL), &modes, &records, &layout);
            let ids =
                |m: &ChooseMapModalState| m.mode_rows().iter().map(|m| m.id).collect::<Vec<_>>();
            assert_eq!(
                ids(&modal),
                [
                    CHOICE,
                    ALL,
                    FAVORITES_ROW,
                    RANDOM_MAPS_ROW,
                    CAMPAIGNS,
                    GAME_TYPES,
                    ONLINE_MAPS_ROW
                ]
            );
            assert!(!modal.select_mode(GAME_TYPES, &modes, &records, &layout));
            let mut controller = crate::ui::shell::controller::DialogController::default();
            let mut last = None;
            let mut press = |modal: &mut ChooseMapModalState, id| {
                let index = ids(modal).iter().position(|&i| i == id).unwrap();
                let rect = modal
                    .mode_geometry(&layout)
                    .row(index - modal.mode_top_index);
                assert!(rect.h > 0);
                let mut rebuilt = false;
                for at in [Pointer::Down, Pointer::Up] {
                    rebuilt |= choose_map_page::pointer(
                        &mut controller,
                        modal,
                        &layout,
                        (&modes, &records),
                        &mut last,
                        at,
                        rect.x + rect.w - 14,
                        rect.y + rect.h / 2,
                        &|_| 0,
                    )
                    .rebuilt;
                }
                rebuilt
            };
            assert!(!press(&mut modal, GAME_TYPES));
            assert_eq!(modal.selected_mode.id, ALL);
            assert_eq!(modal.mode_rows().len(), 7 + modes.len());
            assert_eq!(modal.mode_geometry(&layout).max_top, 0);
            assert!(press(&mut modal, 1));
            modal.set_search("sea".into(), &modes, &records, &layout);
            modal.set_filters(
                MapFilters {
                    size: 1,
                    players: 3,
                },
                &modes,
                &records,
                &layout,
            );
            let pick = modal.accept_selection().unwrap();
            assert_eq!(pick.mode.id, 1);
            assert!(!press(&mut modal, GAME_TYPES));
            assert_eq!(modal.selected_mode_row(), Some(5));
            assert_eq!(modal.mode_rows().len(), 7);
            assert_eq!(modal.accept_selection(), Some(pick));
            assert_eq!(modal.search, "sea");
            assert_eq!((modal.filters.size, modal.filters.players), (1, 3));
            assert!(modal.random_map_button_enabled());
            // Reopening uses the catalog entry, never the group ID.
            let mut next =
                ChooseMapModalState::open(context, 1, Some(0), &modes, &records, &layout);
            next.open_collections(Some(pick.mode.id), &modes, &records, &layout);
            assert_eq!(next.accept_selection(), Some(pick));
            assert_eq!(
                next.mode_rows()[next.selected_mode_row().unwrap()].id,
                GAME_TYPES
            );
        }
    }

    #[test]
    fn late_library_categories_respect_the_open_group() {
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut modal =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 1, None, &modes, &[], &layout);
        modal.add_online_maps_row();
        modal.open_collections(Some(ALL), &modes, &[], &layout);
        let mut last = None;
        let mut press = |m: &mut ChooseMapModalState, id| {
            let i = m.mode_rows().iter().position(|row| row.id == id).unwrap();
            m.click_mode_row(i, &layout, &modes, &[], &mut last)
        };
        assert!(press(&mut modal, ONLINE_MAPS_ROW));
        assert!(!press(&mut modal, GAME_TYPES));
        modal.set_online_categories(OnlineMapFolders::from_memberships(
            [("a".repeat(64), vec!["duels".into()])].into(),
        ));
        modal.refresh(&modes, &[], &layout);
        assert_eq!(modal.group_open(GAME_TYPES), Some(true));
        assert!(
            !modal
                .mode_rows()
                .iter()
                .any(|r| r.online_category().is_some())
        );
        assert!(!press(&mut modal, ONLINE_MAPS_ROW));
        assert_eq!(modal.group_open(GAME_TYPES), Some(false));
        assert!(
            !modal
                .mode_rows()
                .iter()
                .any(|r| r.resolve(&modes).is_some())
        );
        assert_eq!(modal.mode_rows().len(), 4 + ONLINE_CATEGORIES.len());
        assert!(press(&mut modal, FIRST_ONLINE_CATEGORY));
        assert!(!press(&mut modal, ONLINE_MAPS_ROW));
        assert_eq!(modal.selected_mode.id, FIRST_ONLINE_CATEGORY);
        assert_eq!(modal.mode_rows().len(), 4);
        assert!(!press(&mut modal, ONLINE_MAPS_ROW));
        assert!(press(&mut modal, FIRST_ONLINE_CATEGORY));
        assert_eq!(modal.selected_mode.id, ONLINE_MAPS_ROW);
        assert!(press(&mut modal, FIRST_ONLINE_CATEGORY));
        assert!(!press(&mut modal, GAME_TYPES));
        assert!(modal.online_maps_selected());
        assert_eq!(
            modal.mode_rows()[modal.selected_mode_row().unwrap()].id,
            ONLINE_MAPS_ROW
        );
        assert!(press(&mut modal, ALL));
        assert_eq!(modal.mode_rows().len(), 4);
        assert_eq!(modal.mode_top_index, 0);
    }

    #[test]
    fn folded_mod_game_types_preserve_duplicate_ids_and_scroll_to_the_selection() {
        let layout = compute_choose_map_modal_layout(640, 480);
        let mut modes = vec![stock_skirmish_modes()[0].clone(); 32];
        modes[31].map_filter = "modded".into();
        let records = [record_for("Bay", &["modded"])];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        modal.open_collections(Some(ALL), &modes, &records, &layout);
        let mut last = None;
        assert!(!modal.click_mode_row(2, &layout, &modes, &records, &mut last));
        let final_row = modal.mode_rows().len() - 1;
        assert!(modal.click_mode_row(final_row, &layout, &modes, &records, &mut last));
        let pick = modal.accept_selection().unwrap();
        assert_eq!(pick.mode.catalog_index, Some(31));
        assert!(!modal.click_mode_row(2, &layout, &modes, &records, &mut last));
        assert_eq!(modal.mode_top_index, 0);
        assert_eq!(modal.accept_selection(), Some(pick));
        assert!(!modal.click_mode_row(2, &layout, &modes, &records, &mut last));
        assert_eq!(modal.selected_mode_row(), Some(final_row));
        assert_eq!(modal.mode_top_index, modal.mode_geometry(&layout).max_top);
        modal.mode_top_index = 3;
        modal.refresh(&modes, &records, &layout);
        assert_eq!(modal.mode_top_index, 3);
        assert_eq!(modal.accept_selection(), Some(pick));
    }

    #[test]
    fn campaign_search_and_arrows_select_stages_not_headings_or_map_records() {
        use crate::ui::skirmish_shell::choose_map_page as page;

        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let records = [record_for("Home", &["standard"])];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: false,
                tournament_room: false,
                clan_room: false,
            },
            1,
            Some(0),
            &modes,
            &records,
            &layout,
        );
        modal.add_random_maps_row(&modes);
        modal.add_favorites_row(Default::default());
        modal.add_campaigns(test_campaigns(None));
        modal.open_collections(Some(ALL), &modes, &records, &layout);
        let mut last = None;
        let row = modal
            .mode_rows()
            .iter()
            .position(|mode| mode.id == CAMPAIGNS)
            .unwrap();
        assert_eq!(modal.mode_rows()[row - 1].id, RANDOM_MAPS_ROW);
        assert!(modal.click_mode_row(row, &layout, &modes, &records, &mut last));
        assert_eq!(modal.map_row_count(), 6);
        assert!(!modal.shows_map_pictures());
        assert_eq!(modal.map_geometry(&layout).visible_rows, 19);
        assert!(!modal.selectable_row(0));
        assert_eq!(modal.highlighted_filtered_index, Some(1));
        assert!(modal.accept_selection().is_none());
        assert!(modal.selected_record_index().is_none());
        assert!(modal.favorite_button(&records).is_none());
        assert!(!modal.random_map_button_enabled());

        let mut controller = crate::ui::shell::controller::DialogController::default();
        page::sync_page(&mut controller, &modal, &layout).unwrap();
        for (step, expected) in [(1, 2), (1, 4), (-1, 2), (1, 4), (1, 5)] {
            assert!(page::move_highlight(&controller, &mut modal, &layout, step));
            assert_eq!(modal.highlighted_filtered_index, Some(expected));
        }
        let pick = MissionPick {
            series: "two".into(),
            stage: "end".into(),
        };
        for search in ["last", "SOUTH", ""] {
            modal.set_search(search.into(), &modes, &records, &layout);
            modal.refresh(&modes, &records, &layout);
            assert_eq!(modal.selected_mission(), Some(&pick));
        }
        modal.set_search("missing".into(), &modes, &records, &layout);
        assert_eq!(modal.map_row_count(), 0);
        assert!(!modal.button_enabled(ChooseMapModalButton::UseMap0x6c5));
        assert_eq!(modal.cancel_selection().record_index, Some(0));
        let types = modal
            .mode_rows()
            .iter()
            .position(|r| r.id == GAME_TYPES)
            .unwrap();
        assert!(!modal.click_mode_row(types, &layout, &modes, &records, &mut last));
        let battle = modal
            .mode_rows()
            .iter()
            .position(|mode| mode.id == 1)
            .unwrap();
        assert!(modal.click_mode_row(battle, &layout, &modes, &records, &mut last));
        assert!(modal.search.is_empty() && modal.selected_mission().is_none());
        assert_eq!(modal.accept_selection(), Some(modal.saved_selection));
    }

    #[test]
    fn campaigns_reopen_at_the_admitted_mission_only_in_a_supported_room() {
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let current = MissionPick {
            series: "two".into(),
            stage: "end".into(),
        };
        let mut offline =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 1, None, &modes, &[], &layout);
        offline.add_campaigns(test_campaigns(None));
        assert!(!offline.select_mode(CAMPAIGNS, &modes, &[], &layout));
        let mut large = record_for("Large", &["standard"]);
        large.player_capacity = 30;
        let records = [large, record_for("Previous", &["standard"])];
        let mut online = ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: false,
                tournament_room: false,
                clan_room: false,
            },
            1,
            Some(1),
            &modes,
            &records,
            &layout,
        );
        online.add_campaigns(Campaigns::default());
        assert!(!online.select_mode(CAMPAIGNS, &modes, &records, &layout));
        online.add_campaigns(test_campaigns(Some(current.clone())));
        online.open_collections(Some(ALL), &modes, &records, &layout);
        assert_eq!(online.selected_mission(), Some(&current));
        assert!(online.button_enabled(ChooseMapModalButton::UseMap0x6c5));
        online.set_search("Last Stand".into(), &modes, &records, &layout);
        online.back_to_maps(&modes, &records, &layout);
        assert_eq!(online.accept_selection(), Some(online.saved_selection));
        assert!(online.search.is_empty());
    }

    #[test]
    fn commanders_choice_offers_eight_player_ice_crossings_in_battle() {
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let battle = crate::skirmish_modes::default_skirmish_mode(&modes).unwrap();
        let mut ice = record_for("[8] Arctic Circle - Ice Crossings", &["standard"]);
        ice.file_name = "8_Arctic_Circle_Ice_Crossings.yrm".into();
        ice.player_capacity = 8;
        let mut smaller = ice.clone();
        smaller.player_capacity = 4;
        let records = [smaller, ice];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            battle.id,
            None,
            &modes,
            &records,
            &layout,
        );
        modal.add_random_maps_row(&modes);
        modal.add_favorites_row(Default::default());
        modal.open_collections(None, &modes, &records, &layout);
        assert_eq!(modal.selected_mode.id, CHOICE);
        assert_eq!(modal.filtered_record_indices, [1]);
        let selection = modal.accept_selection().unwrap();
        assert_eq!(selection.record_index, Some(1));
        assert_eq!(selection.mode.id, battle.id);
    }

    #[test]
    fn commanders_choice_filters_battlefields_and_preserves_playable_modes() {
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let mut pick = record_for("Frozen sea", &["standard"]);
        pick.file_name = "Pack/Arctic_Circle_16.map".into();
        pick.player_capacity = 30;
        pick.dimensions = Some([155, 335]);
        let mut big = record_for("Long coast", &["standard"]);
        big.player_capacity = 120;
        big.dimensions = Some([446, 437]);
        big.author = Some("Snowfox".into());
        let mut small = record_for("Narrow pass", &["standard"]);
        small.player_capacity = 30;
        small.dimensions = Some([64, 64]);
        let mut online = pick.clone();
        online.source = SkirmishScenarioSource::Online("a".repeat(64));
        let records = [small, pick, big, online];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            2,
            None,
            &modes,
            &records,
            &layout,
        );
        modal.add_random_maps_row(&modes);
        modal.add_favorites_row(Default::default());
        modal.open_collections(None, &modes, &records, &layout);
        assert_eq!(modal.selected_mode.id, CHOICE);
        assert_eq!(modal.filtered_record_indices, [1]);
        assert_eq!(modal.accept_selection().unwrap().mode.id, 2);
        modal.set_filters(
            MapFilters {
                size: 1,
                players: 3,
            },
            &modes,
            &records,
            &layout,
        );
        assert_eq!(modal.filtered_record_indices, [2, 1]);
        modal.set_filters(
            MapFilters {
                size: 4,
                players: 3,
            },
            &modes,
            &records,
            &layout,
        );
        assert_eq!(modal.filtered_record_indices, [0]);
        modal.set_filters(MapFilters::default(), &modes, &records, &layout);
        modal.set_search("sNowfox".into(), &modes, &records, &layout);
        assert_eq!(modal.filtered_record_indices, [2]);
        modal.set_search("pack/".into(), &modes, &records, &layout);
        assert_eq!(modal.filtered_record_indices, [1]);
        assert!(modal.click_mode_row(1, &layout, &modes, &records, &mut None));
        assert_eq!(modal.selected_mode.id, ALL);
        assert!(modal.search.is_empty());
        assert_eq!(modal.filtered_record_indices, [2, 1, 0]);
        let mut restored = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            2,
            Some(0),
            &modes,
            &records,
            &layout,
        );
        restored.open_collections(Some(ALL), &modes, &records, &layout);
        assert_eq!(restored.selected_mode.id, ALL);
        assert_eq!(restored.selected_record_index(), Some(0));
    }

    #[test]
    fn size_and_capacity_dropdowns_accept_pointer_selections() {
        for (width, height) in [(640, 480), (800, 600)] {
            check_filter_selection(compute_choose_map_modal_layout(width, height));
        }
    }

    fn check_filter_selection(layout: ChooseMapModalLayout) {
        use crate::ui::skirmish_shell::{choose_map_page, page::Pointer};
        let modes = stock_skirmish_modes();
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut modal =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 1, None, &modes, &[], &layout);
        let mut last = None;
        let measure = |text: &str| text.chars().count() as u32 * 8;
        for (index, face) in layout.map_filters.into_iter().enumerate() {
            for at in [Pointer::Down, Pointer::Up] {
                choose_map_page::pointer(
                    &mut controller,
                    &mut modal,
                    &layout,
                    (&modes, &[]),
                    &mut last,
                    at,
                    face.x + 5,
                    face.y + 5,
                    &measure,
                );
            }
            let gui = controller.gui();
            let popup = gui.combo_drop_down(gui.popup().unwrap()).unwrap().popup;
            assert!(
                popup.rect.y >= 0 && popup.rect.y + popup.rect.h <= layout.status_help.y,
                "filter {index} popup {:?} must stay above the status bar",
                popup.rect
            );
            assert!(popup.scrollbar().is_none());
            let option = if index == 1 {
                // Even two-player maps must be reachable without scrolling.
                map_browser::CAPACITIES.len() - 1
            } else {
                1
            };
            let row = popup.row_rect(option).unwrap();
            for at in [Pointer::Move, Pointer::Down, Pointer::Up] {
                choose_map_page::pointer(
                    &mut controller,
                    &mut modal,
                    &layout,
                    (&modes, &[]),
                    &mut last,
                    at,
                    row.x + 4,
                    row.y + 4,
                    &measure,
                );
            }
        }
        assert_eq!(modal.filters.size, 1);
        assert_eq!(map_browser::CAPACITIES[modal.filters.players], 2);
    }

    /// The wheel over Choose Map's map list scrolls it three rows a notch, up
    /// toward the first. The chooser used to swallow the wheel, so the list
    /// could only be moved with its scrollbar.
    #[test]
    fn the_wheel_scrolls_the_map_list() {
        use crate::ui::skirmish_shell::choose_map_page;
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let records: Vec<_> = (0..60)
            .map(|index| record_for(&format!("Map {index:02}"), &["standard"]))
            .collect();
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        modal.open_collections(Some(ALL), &modes, &records, &layout);
        assert_eq!(modal.selected_mode.id, ALL);
        let over = (layout.map_list.x + 5, layout.map_list.y + 5);
        assert_eq!(
            modal.filtered_record_indices.len(),
            60,
            "every map is listed"
        );
        assert_eq!(modal.map_top_index, 0);
        assert!(choose_map_page::wheel(
            &mut controller,
            &mut modal,
            &layout,
            -1.0,
            over
        ));
        assert_eq!(modal.map_top_index, 3);
        assert!(choose_map_page::wheel(
            &mut controller,
            &mut modal,
            &layout,
            1.0,
            over
        ));
        assert_eq!(modal.map_top_index, 0);
        assert!(!choose_map_page::wheel(
            &mut controller,
            &mut modal,
            &layout,
            1.0,
            over
        ));

        let mode = (layout.mode_list.x + 5, layout.mode_list.y + 5);
        let mut scroll = |point, lines| {
            choose_map_page::wheel(&mut controller, &mut modal, &layout, lines, point)
        };
        assert!(!scroll(over, -0.5));
        assert!(!scroll(mode, -0.5));
        assert!(scroll(over, -0.5));
        assert_eq!(modal.map_top_index, 3);

        modal.hide();
        assert!(!choose_map_page::wheel(
            &mut controller,
            &mut modal,
            &layout,
            -1.0,
            over
        ));
        modal.show();
        let face = layout.map_filters[0];
        let measure = |text: &str| text.chars().count() as u32 * 8;
        use crate::ui::skirmish_shell::page::Pointer;
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                face.x + 5,
                face.y + 5,
                &measure,
            );
        }
        assert!(controller.gui().popup().is_some());
        assert!(!choose_map_page::move_highlight(
            &controller, &mut modal, &layout, 1
        ));
        assert!(controller.gui().popup().is_some());
        assert!(!choose_map_page::wheel(
            &mut controller,
            &mut modal,
            &layout,
            -1.0,
            over
        ));
        assert_eq!(modal.map_top_index, 3);
    }

    #[test]
    fn arrows_browse_filtered_maps_keep_the_row_visible_and_leave_search_focused() {
        use crate::ui::skirmish_shell::choose_map_page as page;
        use vera20k_gui::{InputEvent, Key, Prop, Value};

        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut records = vec![record_for("Island", &["standard"])];
        records.extend((0..60).map(|i| record_for(&format!("River {i:02}"), &["standard"])));
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            Some(0),
            &modes,
            &records,
            &layout,
        );
        let mut controller = crate::ui::shell::controller::DialogController::default();
        for event in [InputEvent::Text("River".into()), InputEvent::Key(Key::Left)] {
            page::search_input(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                event,
                &|text| text.len() as u32 * 8,
            );
        }
        let visible = modal.map_geometry(&layout).visible_rows;
        assert_eq!(modal.map_row_count(), 60);
        assert!(visible > 1 && visible < 60);
        for row in 1..60 {
            assert!(page::move_highlight(&controller, &mut modal, &layout, 1));
            assert_eq!(modal.highlighted_filtered_index, Some(row));
            assert_eq!(modal.map_top_index, (row + 1).saturating_sub(visible));
            assert_eq!(modal.selected_record_index(), Some(row + 1));
        }
        // Held keys stop at either end. Cancel keeps the pre-search map.
        assert!(page::move_highlight(&controller, &mut modal, &layout, 1));
        assert_eq!(modal.accept_selection().unwrap().record_index, Some(60));
        assert_eq!(modal.cancel_selection().record_index, Some(0));
        assert!(modal.use_selection.is_none());
        for _ in 0..60 {
            page::move_highlight(&controller, &mut modal, &layout, -1);
        }
        assert_eq!(modal.highlighted_filtered_index, Some(0));
        assert_eq!(modal.map_top_index, 0);
        page::sync_page(&mut controller, &modal, &layout).unwrap();
        assert_eq!(modal.search, "River");
        assert!(page::search_focused(&controller));
        assert_eq!(
            controller.prop(page::DIALOG, page::MAP_SEARCH, Prop::Caret),
            Some(&Value::Int(4))
        );
        modal.set_search("absent".into(), &modes, &records, &layout);
        assert!(!page::move_highlight(&controller, &mut modal, &layout, 1));
        assert_eq!(modal.highlighted_filtered_index, None);
    }

    #[test]
    fn arrows_start_on_the_first_visible_map_and_respect_modal_input() {
        use crate::ui::skirmish_shell::choose_map_page as page;

        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(640, 480);
        let records: Vec<_> = (0..60)
            .map(|i| record_for(&format!("Map {i:02}"), &["standard"]))
            .collect();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: false,
                tournament_room: false,
                clan_room: false,
            },
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let down = |c: &_, m: &mut _| page::move_highlight(c, m, &layout, 1);
        assert!(!down(&controller, &mut modal));
        let over = (layout.map_list.x + 5, layout.map_list.y + 5);
        assert!(page::wheel(&mut controller, &mut modal, &layout, -1.0, over));
        assert_eq!(modal.highlighted_filtered_index, None);
        assert!(down(&controller, &mut modal));
        assert_eq!(modal.highlighted_filtered_index, Some(3));
        assert_eq!(modal.map_top_index, 3);

        modal.hide();
        assert!(!down(&controller, &mut modal));
        modal.show();
        modal.show_random_map_failure();
        assert!(!down(&controller, &mut modal));
        assert!(modal.close_prompt());
        page::sync_page(&mut controller, &modal, &layout).unwrap();
        let thumb = modal.map_geometry(&layout).thumb.unwrap();
        controller.on_pointer_down(thumb.x + 2, thumb.y + 2);
        assert!(controller.gui().pressed().is_some());
        assert!(!down(&controller, &mut modal));
        controller.on_pointer_up(thumb.x + 2, thumb.y + 2);
        assert_eq!(modal.highlighted_filtered_index, Some(3));
    }

    #[test]
    fn skirmish_opens_local_maps_even_after_browsing_an_online_category() {
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let records = [record_for("Local Custom", &["standard"])];
        for previous in [None, Some(ONLINE_MAPS_ROW), Some(FIRST_ONLINE_CATEGORY)] {
            let mut modal = ChooseMapModalState::open(
                ChooseMapContext::Skirmish,
                1,
                None,
                &modes,
                &records,
                &layout,
            );
            modal.add_online_maps_row();
            modal.open_collections(previous, &modes, &records, &layout);
            assert!(!modal.preloads_online_maps());
            assert_eq!(modal.selected_mode.id, ALL);
            assert_eq!(modal.filtered_record_indices, [0]);
            assert!(modal.select_mode(CHOICE, &modes, &records, &layout));
            assert_eq!(modal.map_row_count(), 0);
            assert!(modal.select_mode(ONLINE_MAPS_ROW, &modes, &records, &layout));
            assert!(modal.online_maps_selected());
        }
    }

    #[test]
    fn online_collection_matches_verified_identity_and_keeps_restrictions() {
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut map = record_for("Renamed", &["standard"]);
        map.player_capacity = 120;
        map.source = SkirmishScenarioSource::Online(
            "26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac".into(),
        );
        let records = [map];
        for tournament_room in [false, true] {
            let context = ChooseMapContext::Network {
                observer: false,
                tournament_room,
                clan_room: false,
            };
            let mut modal = ChooseMapModalState::open(context, 1, None, &modes, &records, &layout);
            modal.add_online_maps_row();
            modal.open_collections(None, &modes, &records, &layout);
            assert_eq!(modal.accept_selection().is_some(), !tournament_room);
            modal.select_mode(ALL, &modes, &records, &layout);
            assert_eq!(modal.accept_selection().is_some(), !tournament_room);
        }
    }

    #[test]
    fn the_last_same_named_map_wins_and_no_match_takes_row_0() {
        // `0x005E6CDF..0x005E6D43`: `wcscmp` over the new list, the last
        // match kept; no match selects row 0.
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let all = vec![
            record_for("Alpha", &["standard"]),
            record_for("Bravo", &["standard", "teamgame"]),
            record_for("Charlie", &["teamgame"]),
            record_for("Bravo", &["teamgame"]),
            record_for("alpha", &["teamgame"]),
        ];
        let mut modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            Some(1),
            &modes,
            &all,
            &layout,
        );
        assert!(modal.select_mode(9, &modes, &all, &layout));
        assert_eq!(modal.filtered_record_indices, [1, 2, 3, 4]);
        assert_eq!(modal.selected_record_index(), Some(3), "the last Bravo");
        let mut modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            Some(0),
            &modes,
            &all,
            &layout,
        );
        assert!(modal.select_mode(9, &modes, &all, &layout));
        assert_eq!(
            modal.highlighted_filtered_index,
            Some(0),
            "case-sensitive: \"alpha\" is not \"Alpha\""
        );
    }

    #[test]
    fn saved_random_maps_filter_by_name_and_reopen_in_a_playable_mode() {
        use crate::map::rmg::saved_seeds::SavedSeedFile;
        use crate::ui::skirmish_shell::choose_map_page as page;

        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut records = vec![record("Ordinary map")];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            2,
            Some(0),
            &modes,
            &records,
            &layout,
        );
        let seed = |name: &str, description: &str, time| SavedSeed {
            file_name: SavedSeedFile::in_random_maps(name.into()),
            description: description.into(),
            last_write_time: time,
            dimensions: None,
            players: 4,
        };
        let older = seed("SAVE0001.SED", "Snow pass", 3);
        let newer = seed("SAVE0002.SED", "Twin peaks", 5);
        modal.add_random_maps_row(&modes);
        assert!(modal.select_mode(RANDOM_MAPS_ROW, &modes, &records, &layout));
        modal.set_saved_seeds(vec![older.clone(), newer.clone()], &layout);
        assert!(!modal.shows_map_pictures());
        assert_eq!(modal.map_geometry(&layout).visible_rows, 19);
        assert_eq!(modal.selected_saved_seed(), Some(&newer));
        let mut controller = crate::ui::shell::controller::DialogController::default();
        page::sync_page(&mut controller, &modal, &layout).unwrap();
        assert!(page::move_highlight(&controller, &mut modal, &layout, 1));
        assert_eq!(modal.selected_saved_seed(), Some(&older));
        assert_eq!(modal.selected_record_index(), None);
        assert_eq!(modal.favorite_button(&records), None);
        let use_map = ChooseMapModalButton::UseMap0x6c5;
        modal.set_search("missing".into(), &modes, &records, &layout);
        assert!(!modal.button_enabled(use_map));
        modal.set_search("SNOW".into(), &modes, &records, &layout);
        assert_eq!(modal.selected_saved_seed(), Some(&older));
        assert!(modal.button_enabled(use_map));

        let saved = modal.create_random_map(&mut records, &modes, "Snow pass", 4, &layout);
        assert_eq!(modal.selected_mode.id, 2, "keep Free For All");
        assert_eq!(modal.accept_selection().unwrap().record_index, saved);
    }

    #[test]
    fn online_folders_filter_search_and_use_the_maps_real_game_type() {
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let sha = "a".repeat(64);
        let mut sea = record_for("Open Sea", &["teamgame"]);
        sea.source = SkirmishScenarioSource::Online(sha.clone());
        let mut land = record_for("Mainland", &["standard"]);
        land.source = SkirmishScenarioSource::Online("b".repeat(64));
        let records = [sea, land];
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: false,
                clan_room: false,
                tournament_room: false,
            },
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        modal.add_online_maps_row();
        assert!(modal.select_mode(ONLINE_MAPS_ROW, &modes, &records, &layout));
        assert_eq!(modal.filtered_record_indices, [0, 1]);
        let root_rows = modal.mode_rows().len();

        // Memberships can arrive while the host already has Online Maps open.
        modal.set_online_categories(OnlineMapFolders::from_memberships(
            [(sha, vec!["megawealth".into(), "navalwar".into()])].into(),
        ));
        modal.refresh(&modes, &records, &layout);
        assert_eq!(modal.mode_rows().len(), root_rows + ONLINE_CATEGORIES.len());
        for category in ["megawealth", "navalwar"] {
            let row = modal
                .mode_rows()
                .iter()
                .position(|row| {
                    row.online_category()
                        .is_some_and(|(slug, _)| slug == category)
                })
                .unwrap();
            assert!(modal.click_mode_row(row, &layout, &modes, &records, &mut None));
            assert_eq!(modal.filtered_record_indices, [0]);
            assert_eq!(modal.accept_selection().unwrap().mode.id, 9);
        }
        let mut reopened = ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: false,
                clan_room: false,
                tournament_room: false,
            },
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        reopened.add_online_maps_row();
        reopened.set_online_categories(modal.online_folders.clone());
        reopened.open_collections(Some(modal.selected_mode.id), &modes, &records, &layout);
        assert_eq!(reopened.selected_mode, modal.selected_mode);
        assert_eq!(reopened.filtered_record_indices, [0]);
        modal.set_search("Mainland".into(), &modes, &records, &layout);
        assert!(modal.accept_selection().is_none());
        assert!(modal.select_mode(ONLINE_MAPS_ROW, &modes, &records, &layout));
        assert_eq!(modal.filtered_record_indices, [1]);
        assert!(modal.select_mode(1, &modes, &records, &layout));
        assert_eq!(modal.mode_rows().len(), root_rows);
    }

    #[test]
    fn a_current_map_outside_the_list_opens_with_no_row() {
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let all = vec![
            record_for("Alpha", &["standard"]),
            record_for("Charlie", &["teamgame"]),
        ];
        let modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            Some(1),
            &modes,
            &all,
            &layout,
        );
        assert_eq!(modal.highlighted_filtered_index, None);
        assert_eq!(modal.accept_selection(), None, "Use Map does nothing");
    }

    #[test]
    fn only_occupied_rows_past_the_limit_eject() {
        let mut shell = crate::ui::skirmish_shell::SkirmishShellState::default();
        for opponent in shell.opponents.iter_mut() {
            opponent.row_type = crate::ui::skirmish_shell::SkirmishAiRowType::None;
        }
        // Slots 0 (player) and 1 fit a two-player map.
        shell.opponents[0].row_type = crate::ui::skirmish_shell::SkirmishAiRowType::Hard;
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 2));
        shell.opponents[1].row_type = crate::ui::skirmish_shell::SkirmishAiRowType::Easy;
        assert!(ai_rows_beyond_limit_occupied(&shell.opponents, 2));
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 3));
        assert!(!ai_rows_beyond_limit_occupied(&shell.opponents, 8));
    }

    #[test]
    fn scenario_titles_preserve_variants_and_search_the_original_name() {
        use crate::map::skirmish_scenarios::SkirmishScenarioSource;

        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut modal =
            ChooseMapModalState::open(ChooseMapContext::Skirmish, 1, None, &modes, &[], &layout);
        let mut map = record_for("[120] Battle 4v4 v1.14", &["standard"]);
        map.player_capacity = 120;
        let title = modal.map_title(&map);
        assert_eq!((title.name, title.version), ("Battle 4v4", "v1.14"));
        for name in [
            "(4) Battle",
            "(2-4) Battle",
            "Battle v1.0b",
            "Battle (Night)",
            "[120]",
        ] {
            map.display_name = name.to_string();
            assert_eq!(modal.map_title(&map).name, name);
        }
        map.display_name = "Battle (120)".into();
        assert_eq!(modal.map_title(&map).name, "Battle");

        // A short library title applies only to the map with those bytes.
        map.player_capacity = 8;
        map.file_name = "custom.map".into();
        map.display_name = "WW5 - Alpaca.edit.v14.022 - Urban open".into();
        map.source = SkirmishScenarioSource::Online(
            "c74cbccb69b7246642c3fd3b73ebccf1b574b3fec5d935cc239fd62853d2df7a".into(),
        );
        let original = map.clone();
        let title = modal.map_title(&map);
        assert_eq!(
            (title.name, title.version),
            ("World War 5 - Urban Open", "v14.022")
        );
        modal.add_online_maps_row();
        let records = [map];
        assert!(modal.select_mode(ONLINE_MAPS_ROW, &modes, &records, &layout));
        for query in ["world war", "alpaca", "v14.022", "custom.map"] {
            modal.set_search(query.into(), &modes, &records, &layout);
            assert_eq!(modal.filtered_record_indices, [0], "{query}");
        }
        assert_eq!(records[0], original);
        let mut other = original;
        other.source = SkirmishScenarioSource::Synthetic;
        assert_eq!(modal.map_title(&other).name, other.display_name);
    }

    #[test]
    fn thumbnail_and_second_line_select_the_same_scrolled_map() {
        use crate::ui::skirmish_shell::{choose_map_page as page, page::Pointer};
        let modes = stock_skirmish_modes();
        let records: Vec<_> = (0..50)
            .map(|n| record_for(&format!("Battle {n}"), &["standard"]))
            .collect();
        for (layout, visible) in [
            (compute_choose_map_modal_layout(640, 480), 7),
            (compute_choose_map_modal_layout(800, 600), 9),
            (
                crate::ui::shell::geom::fit_window(1280, 720, compute_choose_map_modal_layout),
                9,
            ),
            (
                crate::ui::skirmish_shell::compute_wide_choose_map_layout(1600, 900).unwrap(),
                10,
            ),
        ] {
            let mut modal = ChooseMapModalState::open(
                ChooseMapContext::Skirmish,
                1,
                Some(0),
                &modes,
                &records,
                &layout,
            );
            let mut controller = crate::ui::shell::controller::DialogController::default();
            let geometry = modal.map_geometry(&layout);
            assert_eq!(geometry.visible_rows, visible);
            let row = geometry.row(geometry.visible_rows - 1);
            assert!(page::wheel(
                &mut controller,
                &mut modal,
                &layout,
                -100.0,
                (row.x + 12, row.y + 12)
            ));
            assert_eq!(modal.map_top_index, geometry.max_top);
            page::sync_page(&mut controller, &modal, &layout).unwrap();
            let list = controller.control(page::DIALOG, page::MAP_LIST).unwrap();
            let gui = controller.gui();
            let last = records.len() - 1;
            assert_eq!(gui.list_row_at(list, row.x + 12, row.y + 6), Some(last));
            assert_eq!(
                gui.list_row_at(list, row.x + 86, row.y + row.h - 3),
                Some(last)
            );
            assert_eq!(gui.list_row_at(list, row.x + 12, row.y + row.h), None);
            for at in [Pointer::Down, Pointer::Up] {
                page::pointer(
                    &mut controller,
                    &mut modal,
                    &layout,
                    (&modes, &records),
                    &mut None,
                    at,
                    row.x + 86,
                    row.y + row.h - 3,
                    &|_| 0,
                );
            }
            assert_eq!(modal.accept_selection().unwrap().record_index, Some(last));
            modal.replace_rows(vec![(2, "Cooperative".into())], &records, &layout, true);
            page::sync_page(&mut controller, &modal, &layout).unwrap();
            assert!(!modal.shows_map_pictures());
            assert_eq!(
                controller.gui().list_geometry(list).unwrap().metrics.row_h,
                ListMetrics::scaled(layout.scale).row_h
            );
        }
    }

    #[test]
    fn the_lists_match_the_retail_capture() {
        // Retail `0x6B` at 800x600 (cm-6b-steady.png): selection fills at
        // x 117..=311 (game types) and 339..=513 (maps, beside the
        // scrollbar), rows from y 128; scrollbar edge at x 514; the rings
        // at x 115/116 and 312/313, y 126/127 and 471/472.
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let mut modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &[],
            &layout,
        );
        // Browse keeps its compact rows. A map row includes the preview
        // and the second line, starting at the same top edge.
        let mode_geom = modal.mode_geometry(&layout);
        assert_eq!(mode_geom.visible_rows, 19);
        assert_eq!(mode_geom.row(0), RectPx::new(57, 105, 187, 19));
        modal.filtered_record_indices = (0..60).collect();
        let maps = modal.map_geometry(&layout);
        assert_eq!(maps.visible_rows, 9);
        assert_eq!(maps.row(0), RectPx::new(263, 105, 293, 40));
        assert_eq!(maps.scrollbar.map(|bar| bar.x), Some(556));
        let lines = vera20k_gui::shell::list::list_frame_lines(layout.mode_list);
        let left = lines.iter().map(|(r, _)| r.x).min();
        let right = lines.iter().map(|(r, _)| r.x + r.w - 1).max();
        let top = lines.iter().map(|(r, _)| r.y).min();
        let bottom = lines.iter().map(|(r, _)| r.y + r.h - 1).max();
        assert_eq!(
            (left, right, top, bottom),
            (Some(55), Some(245), Some(103), Some(467))
        );
    }

    #[test]
    fn skirmish_lists_battle_free_for_all_and_team_game() {
        let modes = stock_skirmish_modes();
        let layout = compute_choose_map_modal_layout(800, 600);
        let modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            9,
            None,
            &modes,
            &[],
            &layout,
        );
        assert_eq!(
            modal
                .mode_rows()
                .iter()
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            [1, 2, 9]
        );
        assert_eq!(modal.selected_mode_row(), Some(2));
        // A current mode Skirmish does not list keeps its maps, on no row.
        let modal = ChooseMapModalState::open(
            crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
            3,
            None,
            &modes,
            &[],
            &layout,
        );
        assert_eq!(modal.selected_mode.id, 3);
        assert_eq!(modal.selected_mode_row(), None);
    }

    #[test]
    fn search_box_supports_clicking_to_focus_caret_placement_and_direct_typing() {
        use crate::ui::skirmish_shell::{choose_map_page, page::Pointer};
        use vera20k_gui::{InputEvent, Key, Prop, Value};

        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let records = [
            record_for("Bay of Pigs", &["standard"]),
            record_for("Heck Freezes Over", &["standard"]),
            record_for("Arctic Circle", &["standard"]),
        ];
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        let measure = |text: &str| text.chars().count() as u32 * 8;
        let search_center = (
            layout.map_search.x + layout.map_search.w / 2,
            layout.map_search.y + layout.map_search.h / 2,
        );

        // Starts unfocused until the player clicks the box or starts typing.
        choose_map_page::sync_page(&mut controller, &modal, &layout).unwrap();
        let search_node = controller
            .control(choose_map_page::DIALOG, choose_map_page::MAP_SEARCH)
            .unwrap();
        assert!(!choose_map_page::search_focused(&controller));
        assert!(!controller.caret_visible(search_node));

        // Hovering hits the search widget so the renderer can show hover feedback.
        choose_map_page::pointer(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            &mut None,
            Pointer::Move,
            search_center.0,
            search_center.1,
            &measure,
        );
        assert_eq!(controller.gui().hovered(), Some(search_node));

        // Clicking inside the empty search box focuses it and shows the caret immediately.
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                search_center.0,
                search_center.1,
                &measure,
            );
        }
        assert!(choose_map_page::search_focused(&controller));
        assert!(controller.gui().pressed_edit());
        assert!(controller.caret_visible(search_node));

        // Typing filters maps while focused.
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("heck".into()),
            &measure,
        );
        assert_eq!(modal.search, "heck");
        assert_eq!(modal.filtered_record_indices, [1]);

        // Clicking between 'e' and 'c' (2 chars = 16 px after inset) places the caret there.
        let click_mid_x = layout.map_search.x + choose_map_page::MAP_SEARCH_INSET.x + 16;
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                click_mid_x,
                search_center.1,
                &measure,
            );
        }
        assert_eq!(
            controller.prop(
                choose_map_page::DIALOG,
                choose_map_page::MAP_SEARCH,
                Prop::Caret
            ),
            Some(&Value::Int(2))
        );
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("X".into()),
            &measure,
        );
        assert_eq!(modal.search, "heXck");

        // Left + Delete edits in place at the caret.
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Left),
            &measure,
        );
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Delete),
            &measure,
        );
        assert_eq!(modal.search, "heck");

        // Select-all followed by typing replaces the whole query.
        choose_map_page::select_all_search(&mut controller, &modal, &layout, &measure);
        assert_eq!(
            controller.prop(
                choose_map_page::DIALOG,
                choose_map_page::MAP_SEARCH,
                Prop::AllSelected
            ),
            Some(&Value::Bool(true))
        );
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("bay".into()),
            &measure,
        );
        assert_eq!(modal.search, "bay");
        assert_eq!(modal.filtered_record_indices, [0]);

        // Clicking a map row blurs the search box while keeping the query and selecting the row.
        let row0 = modal.map_geometry(&layout).row(0);
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                row0.x + 8,
                row0.y + 8,
                &measure,
            );
        }
        assert!(!choose_map_page::search_focused(&controller));
        assert_eq!(modal.search, "bay");
        assert_eq!(modal.highlighted_filtered_index, Some(0));

        // Direct typing or Backspace without clicking still focuses and edits from the end.
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Backspace),
            &measure,
        );
        assert!(choose_map_page::search_focused(&controller));
        assert_eq!(modal.search, "ba");
        assert_eq!(modal.filtered_record_indices, [0]);

        // Selecting all, then clicking away, drops the invisible selection so a
        // later unfocused Delete does not unexpectedly wipe the query.
        choose_map_page::select_all_search(&mut controller, &modal, &layout, &measure);
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                row0.x + 8,
                row0.y + 8,
                &measure,
            );
        }
        assert!(!choose_map_page::search_focused(&controller));
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Delete),
            &measure,
        );
        assert_eq!(modal.search, "ba");
    }

    #[test]
    fn search_box_starts_unfocused_for_direct_typing_and_closes_open_filter_popups() {
        use crate::ui::skirmish_shell::{choose_map_page, page::Pointer};
        use vera20k_gui::InputEvent;

        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let records = [
            record_for("Bay of Pigs", &["standard"]),
            record_for("Arctic Circle", &["standard"]),
        ];
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        let measure = |text: &str| text.chars().count() as u32 * 8;

        // Opening a filter dropdown, then clicking the search box once closes the popup
        // without stealing focus; clicking a second time focuses the search box.
        let filter = layout.map_filters[0];
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                filter.x + 5,
                filter.y + 5,
                &measure,
            );
        }
        assert!(controller.gui().popup().is_some());
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                layout.map_search.x + 10,
                layout.map_search.y + 10,
                &measure,
            );
        }
        assert!(controller.gui().popup().is_none());
        assert!(!choose_map_page::search_focused(&controller));

        // Typing directly while a dropdown is open closes it, focuses search, and filters.
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                filter.x + 5,
                filter.y + 5,
                &measure,
            );
        }
        assert!(controller.gui().popup().is_some());
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("arctic".into()),
            &measure,
        );
        assert!(controller.gui().popup().is_none());
        assert!(choose_map_page::search_focused(&controller));
        assert_eq!(modal.search, "arctic");
        assert_eq!(modal.filtered_record_indices, [1]);
    }

    #[test]
    fn search_box_resets_caret_on_blur_preserves_tail_at_max_chars_and_scales_clicks() {
        use crate::ui::skirmish_shell::{
            choose_map_page, compute_wide_choose_map_layout, page::Pointer,
        };
        use vera20k_gui::{InputEvent, Key, Prop, Value};

        // 1. Mid-string click followed by blur resets caret to end so unfocused
        // Delete or IME preedit never acts on a stale hidden position.
        let layout = compute_choose_map_modal_layout(800, 600);
        let modes = stock_skirmish_modes();
        let records = [record_for("Bay of Pigs", &["standard"])];
        let mut controller = crate::ui::shell::controller::DialogController::default();
        let mut modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &layout,
        );
        let measure = |text: &str| text.chars().count() as u32 * 8;
        let search_y = layout.map_search.y + layout.map_search.h / 2;
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("bay".into()),
            &measure,
        );
        let click_after_b = layout.map_search.x + choose_map_page::MAP_SEARCH_INSET.x + 8;
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                click_after_b,
                search_y,
                &measure,
            );
        }
        assert_eq!(
            controller.prop(
                choose_map_page::DIALOG,
                choose_map_page::MAP_SEARCH,
                Prop::Caret
            ),
            Some(&Value::Int(1))
        );
        let row0 = modal.map_geometry(&layout).row(0);
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut controller,
                &mut modal,
                &layout,
                (&modes, &records),
                &mut None,
                at,
                row0.x + 8,
                row0.y + 8,
                &measure,
            );
        }
        assert!(!choose_map_page::search_focused(&controller));
        assert_eq!(
            controller.prop(
                choose_map_page::DIALOG,
                choose_map_page::MAP_SEARCH,
                Prop::Caret
            ),
            Some(&Value::Int(3)),
            "blurring returns the caret to the end"
        );
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Delete),
            &measure,
        );
        assert_eq!(modal.search, "bay", "unfocused Delete must not eat mid-string");

        // 2. Typing or pasting mid-string near SEARCH_MAX_CHARS clips the
        // inserted text to the remaining budget rather than dropping tail chars.
        let thirty_chars: String = (0..30).map(|i| (b'a' + (i % 26) as u8) as char).collect();
        choose_map_page::select_all_search(&mut controller, &modal, &layout, &measure);
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text(thirty_chars.clone()),
            &measure,
        );
        assert_eq!(modal.search.chars().count(), 30);
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Key(Key::Home),
            &measure,
        );
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("WXYZ".into()),
            &measure,
        );
        assert_eq!(modal.search, format!("WX{thirty_chars}"));
        assert_eq!(modal.search.chars().count(), SEARCH_MAX_CHARS);
        // At full capacity, typing mid-string leaves all 32 chars intact.
        choose_map_page::search_input(
            &mut controller,
            &mut modal,
            &layout,
            (&modes, &records),
            InputEvent::Text("Q".into()),
            &measure,
        );
        assert_eq!(modal.search, format!("WX{thirty_chars}"));

        // 3. Scaled wide layout (factor != 1.0), scrolled text, and surrogate
        // pairs place the caret accurately and step whole characters.
        let wide = compute_wide_choose_map_layout(1920, 1080).unwrap();
        assert!(wide.scale.factor() > 1.0);
        let wide_measure = |text: &str| text.chars().count() as u32 * 20;
        let mut wide_controller = crate::ui::shell::controller::DialogController::default();
        let mut wide_modal = ChooseMapModalState::open(
            ChooseMapContext::Skirmish,
            1,
            None,
            &modes,
            &records,
            &wide,
        );
        // 20 chars * 20 px = 400 px > 254 px field width -> horizontal scroll (Top > 0).
        let long = "abcdefghijklmnopqrst";
        choose_map_page::search_input(
            &mut wide_controller,
            &mut wide_modal,
            &wide,
            (&modes, &records),
            InputEvent::Text(long.into()),
            &wide_measure,
        );
        let search_node = wide_controller
            .control(choose_map_page::DIALOG, choose_map_page::MAP_SEARCH)
            .unwrap();
        let scrolled_top = wide_controller
            .gui()
            .edit_state(search_node)
            .unwrap()
            .first_visible_unit;
        assert!(scrolled_top > 0, "long search must scroll horizontally");
        // Clicking 2 characters (40 base px) into the scrolled visible range.
        let click_scrolled_x = wide.map_search.x
            + ((choose_map_page::MAP_SEARCH_INSET.x + 40) as f32 * wide.scale.factor()).round()
                as i32;
        let wide_y = wide.map_search.y + wide.map_search.h / 2;
        for at in [Pointer::Down, Pointer::Up] {
            choose_map_page::pointer(
                &mut wide_controller,
                &mut wide_modal,
                &wide,
                (&modes, &records),
                &mut None,
                at,
                click_scrolled_x,
                wide_y,
                &wide_measure,
            );
        }
        assert_eq!(
            wide_controller.prop(
                choose_map_page::DIALOG,
                choose_map_page::MAP_SEARCH,
                Prop::Caret
            ),
            Some(&Value::Int((scrolled_top + 2) as i32))
        );

        // Non-BMP UTF-16 surrogate pair: click, ArrowLeft, and Delete work whole.
        choose_map_page::select_all_search(&mut wide_controller, &wide_modal, &wide, &wide_measure);
        choose_map_page::search_input(
            &mut wide_controller,
            &mut wide_modal,
            &wide,
            (&modes, &records),
            InputEvent::Text("a\u{1F600}b".into()),
            &wide_measure,
        );
        choose_map_page::search_input(
            &mut wide_controller,
            &mut wide_modal,
            &wide,
            (&modes, &records),
            InputEvent::Key(Key::Left),
            &wide_measure,
        );
        choose_map_page::search_input(
            &mut wide_controller,
            &mut wide_modal,
            &wide,
            (&modes, &records),
            InputEvent::Key(Key::Left),
            &wide_measure,
        );
        choose_map_page::search_input(
            &mut wide_controller,
            &mut wide_modal,
            &wide,
            (&modes, &records),
            InputEvent::Key(Key::Delete),
            &wide_measure,
        );
        assert_eq!(wide_modal.search, "ab");
    }
}
