//! VERA's last Skirmish setup; gamemd's `0x102` has no counterpart. Leaving
//! the page keeps the selected map's player rows and options, and the next
//! visit opens on that map and puts them back, so it can be played again
//! without setting every row. The app keeps the one page last left.
//!
//! Putting a setup back goes through the page's own combo rules: each saved
//! choice is picked as a click on its list would pick it, so a row gets only
//! what the page offers it. A colour or start an earlier row took, a start
//! past the map's or a team the mode does not list leaves the row as the
//! page opened it. Both reach every row the map seats, shown or not.

use std::ops::Range;

use crate::map::scenario_menu::MapMenuEntry;
use crate::skirmish_launch::LaunchStartPosition;

use super::super::layout::SkirmishTrackbarId;
use super::combos::{apply_combo_selection, combo_open};
use super::player_name::selected_player_rows;
use super::{
    SkirmishAiRowType, SkirmishComboId, SkirmishComboItem, SkirmishCountryChoice,
    SkirmishShellState, combo_items, selected_combo_item,
};

/// A seat team `apply` leaves as the page has it.
const KEEP_TEAM: i32 = i32::MIN;

/// One row's Side, Color, Start and Team picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishSetupSeat {
    pub country: SkirmishCountryChoice,
    /// `None` is Random.
    pub color: Option<usize>,
    pub start: LaunchStartPosition,
    /// The Team combo's item data: -2 for none, 0..=3 for A..D.
    pub team: i32,
}

/// A computer row: its player type, then its seat while it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkirmishSetupComputer {
    pub row_type: SkirmishAiRowType,
    pub seat: SkirmishSetupSeat,
    /// Explicit AI choice. A legacy or inherited seat follows Options.
    pub ai: Option<crate::rules::vera_ai::AiProfile>,
}

/// A map's saved page: the player's row, the computer rows the map shows and
/// the options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkirmishSavedSetup {
    pub player: SkirmishSetupSeat,
    pub computers: Vec<SkirmishSetupComputer>,
    /// As `[Skirmish] GameSpeed` stores it (0 fastest), not the slider's position.
    pub game_speed: i32,
    pub credits: i32,
    pub unit_count: i32,
    pub short_game: bool,
    pub super_weapons: bool,
    pub build_off_ally: bool,
    pub crates: bool,
    pub mcv_redeploy: bool,
    /// VERA's Game Options.
    pub session: crate::skirmish_launch::SessionOptions,
}

impl SkirmishSavedSetup {
    /// The page as it shows: what each combo shows and the options' values.
    pub fn capture(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> Self {
        let computers = computer_rows(state, maps)
            .map(|idx| SkirmishSetupComputer {
                row_type: state.opponents[idx].row_type,
                seat: seat_shown(state, idx + 1),
                ai: state.opponents[idx].ai,
            })
            .collect();
        Self {
            player: seat_shown(state, 0),
            computers,
            game_speed: state.game_speed,
            credits: state.credits(),
            unit_count: state.unit_count,
            short_game: state.short_game,
            super_weapons: state.super_weapons,
            build_off_ally: state.build_off_ally,
            crates: state.crates,
            mcv_redeploy: state.mcv_redeploy,
            session: state.session,
        }
    }

    /// Named presets store the effective AI so they reproduce the same seating.
    pub fn capture_named(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> Self {
        let mut setup = Self::capture(state, maps);
        for (computer, row) in setup.computers.iter_mut().zip(&state.opponents) {
            if row.uses_builtin_ai() {
                computer.ai = Some(row.ai.unwrap_or(state.computer_ai_default));
            }
        }
        setup
    }

    /// Leave every computer row's team as the page gives it when `apply`
    /// opens the row.
    pub fn keep_computer_teams_shown(&mut self) {
        for computer in &mut self.computers {
            computer.seat.team = KEEP_TEAM;
        }
    }

    /// Put the setup on the page.
    pub fn apply(&self, state: &mut SkirmishShellState, maps: &[MapMenuEntry]) {
        // Seat the player, close every computer row and free the player's
        // colour and start first, so no claim left on the page blocks a
        // saved one and the player's lists take their saved picks.
        state.player_observer = false;
        for idx in 0..state.opponents.len() {
            apply_combo_selection(
                state,
                SkirmishComboId::AiType(idx),
                SkirmishComboItem::AiType(SkirmishAiRowType::None),
            );
        }
        apply_combo_selection(
            state,
            SkirmishComboId::Color(0),
            SkirmishComboItem::ColorSentinel(-2),
        );
        apply_combo_selection(
            state,
            SkirmishComboId::Start(0),
            SkirmishComboItem::Start(LaunchStartPosition::Auto),
        );

        pick_seat(state, maps, 0, self.player);
        let rows = computer_rows(state, maps).len();
        for (idx, computer) in self.computers.iter().enumerate().take(rows) {
            let row_type = SkirmishComboItem::AiType(computer.row_type);
            pick(state, maps, SkirmishComboId::AiType(idx), row_type);
            if let Some(ai) = computer.ai {
                let ai = SkirmishComboItem::ComputerAi(Some(ai));
                pick(state, maps, SkirmishComboId::ComputerAi(idx), ai);
            }
            pick_seat(state, maps, idx + 1, computer.seat);
        }

        // A value outside its slider's range leaves the slider where it is.
        let bounds = state.trackbar_bounds;
        let fits = |id, value| {
            let range = bounds.range(id);
            (range.min..=range.max).contains(&value)
        };
        let speed =
            crate::ui::shell::game_speed::SpeedContext::Offline.visual_position(self.game_speed);
        if fits(SkirmishTrackbarId::GameSpeed0x529, speed) {
            state.game_speed = self.game_speed;
        }
        if bounds.accepts_credits(self.credits) {
            state.starting_credits = self.credits;
        }
        if fits(SkirmishTrackbarId::UnitCount0x50c, self.unit_count) {
            state.unit_count = self.unit_count;
        }
        state.short_game = self.short_game;
        state.super_weapons = self.super_weapons;
        state.build_off_ally = self.build_off_ally;
        state.crates = self.crates;
        state.mcv_redeploy = self.mcv_redeploy;
        state.session = crate::skirmish_launch::SessionOptions {
            tech_level: crate::ui::skirmish_shell::game_options::admitted_tech_level(
                self.session.tech_level,
            )
            .unwrap_or(state.session.tech_level),
            ..self.session
        };
    }
}

/// The computer rows the selected map seats, as `opponents` indices.
fn computer_rows(state: &SkirmishShellState, maps: &[MapMenuEntry]) -> Range<usize> {
    0..selected_player_rows(state, maps)
        .saturating_sub(1)
        .min(state.opponents.len())
}

/// What the row's Side, Color, Start and Team combos show. An observing
/// player's row shows none of the last three: it keeps the ones the player
/// will have when they play again.
fn seat_shown(state: &SkirmishShellState, row: usize) -> SkirmishSetupSeat {
    if row == 0 && state.player_observer {
        return SkirmishSetupSeat {
            country: SkirmishCountryChoice::Observer,
            color: state
                .player_color_claimed
                .then_some(state.player_color_index),
            start: state.player_start_position,
            team: state.player_team,
        };
    }
    let shown = |id| selected_combo_item(state, id);
    SkirmishSetupSeat {
        country: match shown(SkirmishComboId::Side(row)) {
            Some(SkirmishComboItem::Country(choice)) => choice,
            _ => SkirmishCountryChoice::Random,
        },
        color: match shown(SkirmishComboId::Color(row)) {
            Some(SkirmishComboItem::Color(color)) => Some(color),
            _ => None,
        },
        start: match shown(SkirmishComboId::Start(row)) {
            Some(SkirmishComboItem::Start(start)) => start,
            _ => LaunchStartPosition::Auto,
        },
        team: match shown(SkirmishComboId::Team(row)) {
            Some(SkirmishComboItem::Team(team)) => team,
            _ => -2,
        },
    }
}

fn pick_seat(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    row: usize,
    seat: SkirmishSetupSeat,
) {
    let color = seat.color.map_or(
        SkirmishComboItem::ColorSentinel(-2),
        SkirmishComboItem::Color,
    );
    // Observer closes the row's other lists, so the player's colour, start
    // and team go on first, for when they play again.
    let side = (
        SkirmishComboId::Side(row),
        SkirmishComboItem::Country(seat.country),
    );
    let observing = seat.country == SkirmishCountryChoice::Observer;
    if !observing {
        pick(state, maps, side.0, side.1);
    }
    for (id, item) in [
        (SkirmishComboId::Color(row), color),
        (
            SkirmishComboId::Start(row),
            SkirmishComboItem::Start(seat.start),
        ),
        (
            SkirmishComboId::Team(row),
            SkirmishComboItem::Team(seat.team),
        ),
    ] {
        if item == SkirmishComboItem::Team(KEEP_TEAM) {
            continue;
        }
        pick(state, maps, id, item);
    }
    if observing {
        pick(state, maps, side.0, side.1);
    }
}

/// Pick `item` as a click on the combo's list would: only on an open combo
/// that lists it.
fn pick(
    state: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
    item: SkirmishComboItem,
) {
    if combo_open(state, id) && combo_items(state, maps, id).contains(&item) {
        apply_combo_selection(state, id, item);
    }
}
