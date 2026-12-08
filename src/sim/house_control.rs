//! *(VERA)* Who controls a House, changed at any frame of a running match.
//!
//! gamemd fixes control at Create_Houses: a House is either a network
//! player's (`IsHuman`, its sender is the House index) or the computer's.
//! VERA adds one ordered event, [`HouseControlRecord`], that every peer
//! executes at the same frame, so control can move while the match runs:
//!
//! - [`HouseControl::Players`]: human; with a sender, that sender now
//!   commands this House (and no longer the one it commanded before).
//! - [`HouseControl::Nobody`]: human, but no sender commands it; the House
//!   stands where it is (its objects still defend themselves).
//! - [`HouseControl::StockAi`]: the computer player at that difficulty takes
//!   over, as Create_Houses seats a computer slot, and Execute30 (Auto Base
//!   Building on, `0x006DE206`) hands it the House's base.
//!
//! A second event, [`AddHouseRecord`], adds a House to the running match.
//! Both are offered on the in-game Diplomacy page (`docs/en/house-control.md`).
//!
//! Senders: the network layer still sees one sender per peer. The sender to
//! House map lives in the session (`shared_house_sources`); a sender whose
//! House was handed to nobody or the computer is muted there, so its gameplay
//! commands are dropped at execution while its frames keep the lockstep
//! going. The records stay raw synchronized records until they execute, so
//! neither event changes the save layout.

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::command::{CommandRecord, CommandRecordError};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::{FrameEffects, Simulation};

/// VERA record for a control change: House index, control kind, control
/// argument, sender. (0x33 and 0x34 are the TargetHouse and module-message
/// records; 0x35 and 0x36 stay free.)
pub const VERA_HOUSE_CONTROL_OPCODE: u8 = 0x37;
pub const VERA_HOUSE_CONTROL_PAYLOAD_LEN: u8 = 4;

/// VERA record for a new House: country (u16), ally (House index or -1),
/// control kind, control argument, sender.
pub const VERA_ADD_HOUSE_OPCODE: u8 = 0x38;
pub const VERA_ADD_HOUSE_PAYLOAD_LEN: u8 = 6;

/// The most Houses a match may hold after [`AddHouseRecord`]s: the per-House
/// bit sets (cloak, firestorm, limpet and seen-by masks) hold 32.
const MAX_HOUSES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HouseControl {
    Players,
    Nobody,
    StockAi(HouseDifficulty),
}

impl HouseControl {
    fn encode(self) -> (u8, u8) {
        match self {
            Self::Players => (0, 0),
            Self::Nobody => (1, 0),
            Self::StockAi(difficulty) => (2, difficulty as u8),
        }
    }

    fn decode(kind: u8, arg: u8) -> Option<Self> {
        Some(match kind {
            0 => Self::Players,
            1 => Self::Nobody,
            2 => Self::StockAi(HouseDifficulty::from_native(i32::from(arg))?),
            _ => return None,
        })
    }
}

/// The control record's fields; `house_id` is the issuing sender, as in
/// every record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HouseControlRecord {
    pub house_id: i8,
    pub frame: i32,
    pub house: u8,
    pub control: HouseControl,
    pub sender: i8,
}

impl HouseControlRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let (kind, arg) = self.control.encode();
        CommandRecord::encode(
            VERA_HOUSE_CONTROL_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &[self.house, kind, arg, self.sender as u8],
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_HOUSE_CONTROL_OPCODE {
            return None;
        }
        let payload = record.payload();
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            house: payload[0],
            control: HouseControl::decode(payload[1], payload[2])?,
            sender: payload[3] as i8,
        })
    }
}

/// The add record's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddHouseRecord {
    pub house_id: i8,
    pub frame: i32,
    pub country: u16,
    pub ally: i8,
    pub control: HouseControl,
    pub sender: i8,
}

impl AddHouseRecord {
    pub fn encode(self) -> Result<CommandRecord, CommandRecordError> {
        let (kind, arg) = self.control.encode();
        let [lo, hi] = self.country.to_le_bytes();
        CommandRecord::encode(
            VERA_ADD_HOUSE_OPCODE,
            i32::from(self.house_id),
            self.frame,
            &[lo, hi, self.ally as u8, kind, arg, self.sender as u8],
        )
    }

    pub fn decode(record: &CommandRecord) -> Option<Self> {
        if record.opcode() != VERA_ADD_HOUSE_OPCODE {
            return None;
        }
        let p = record.payload();
        Some(Self {
            house_id: record.house_id(),
            frame: record.frame_stamp(),
            country: u16::from_le_bytes([p[0], p[1]]),
            ally: p[2] as i8,
            control: HouseControl::decode(p[3], p[4])?,
            sender: p[5] as i8,
        })
    }
}

impl Simulation {
    /// Who controls House `owner` now.
    pub fn house_control(&self, owner: InternedId) -> Option<HouseControl> {
        house_control(&self.session, &self.houses, owner)
    }

    /// The sender this process issues records with: its shared-control
    /// source, else its House's index.
    pub fn local_house_control_sender(&self) -> i8 {
        self.session
            .local_shared_house_source()
            .or_else(|| {
                let current = self.session.current_house()?;
                i8::try_from(self.houses.index_of(current)?).ok()
            })
            .unwrap_or(0)
    }
}

/// Who controls House `owner` now.
pub fn house_control(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> Option<HouseControl> {
    let house = houses.get(&owner)?;
    if !house.is_human() {
        return Some(HouseControl::StockAi(house.difficulty()));
    }
    let index = houses.index_of(owner)?;
    let commanded = if session.execution_topology().is_lockstep() {
        let timing = session.network_command_timing();
        session
            .network_sources(houses.order().len())
            .any(|(sender, house)| {
                house == index
                    && !session.sender_muted(sender)
                    && timing.is_none_or(|timing| timing.admits_source(sender))
            })
    } else {
        // Offline only this process sends.
        session.current_house() == Some(owner) && !session.local_sender_muted()
    };
    Some(if commanded {
        HouseControl::Players
    } else {
        HouseControl::Nobody
    })
}

/// What a [`HouseControlRecord`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandOver {
    /// Nothing: the House does not play (passive, an observer, defeated or
    /// gone), or the match's launch admitted control grants, which own its
    /// source roster.
    Refused,
    /// Control moved between players or nobody.
    Done,
    /// The computer took House `.0`: its caller abandons the factories it
    /// held for its players and runs Execute30's base hand-over
    /// (`trigger_auto_base_building`).
    ToComputer(InternedId),
    /// The computer gave House `.0` back: its caller abandons the factories
    /// the computer held.
    FromComputer(InternedId),
}

/// Whether network sender `source`, whose record names `issuer`, may change
/// what House index `target` (none: a new House) plays and hand it to
/// `new_sender`. Offline (no lockstep) everything is the local player's.
/// Online a record never runs in a tournament game or from an observer, may
/// name only its own sender as the new player, and may change only a House
/// no other player commands: its own, the computer's or nobody's.
pub(crate) fn network_issuer_may(
    session: &ScenarioSession,
    houses: &Houses,
    source: Option<i8>,
    issuer: Option<InternedId>,
    target: Option<usize>,
    new_sender: i8,
) -> bool {
    let Some(source) = source.filter(|_| session.execution_topology().is_lockstep()) else {
        return true;
    };
    if session.wol_tournament_game() || issuer.is_none_or(|house| session.is_observer_house(house))
    {
        return false;
    }
    if new_sender >= 0 && new_sender != source {
        return false;
    }
    target.is_none_or(|target| {
        !session
            .network_sources(houses.order().len())
            .any(|(other, house)| {
                house == target && other != source && !session.sender_muted(other)
            })
    })
}

/// Execute a [`HouseControlRecord`] on the session's sender map and the
/// House, as [`HandOver`] says.
pub(crate) fn apply_house_control(
    session: &mut ScenarioSession,
    houses: &mut Houses,
    interner: &StringInterner,
    rules: &RuleSet,
    house_index: u8,
    control: HouseControl,
    sender: i8,
) -> HandOver {
    if session.has_custom_control_grants() {
        return HandOver::Refused;
    }
    let Some(&owner) = houses.order().get(usize::from(house_index)) else {
        return HandOver::Refused;
    };
    let Some(house) = houses.get(&owner) else {
        return HandOver::Refused;
    };
    if house.multiplay_passive() || house.is_defeated() || session.is_observer_house(owner) {
        return HandOver::Refused;
    }
    let was_computer = !house.is_human();
    let house_count = houses.order().len();
    let index = usize::from(house_index);
    let local_index = session
        .current_house()
        .and_then(|current| houses.index_of(current));
    let outcome = match control {
        HouseControl::Players => {
            make_house_human(session, houses, interner, rules, owner, was_computer);
            if sender >= 0 {
                session.assign_sender(sender, index, house_count, local_index);
            }
            if was_computer {
                HandOver::FromComputer(owner)
            } else {
                HandOver::Done
            }
        }
        HouseControl::Nobody => {
            make_house_human(session, houses, interner, rules, owner, was_computer);
            session.mute_senders_of(index, house_count, local_index);
            if was_computer {
                HandOver::FromComputer(owner)
            } else {
                HandOver::Done
            }
        }
        // The computer already plays it: only its difficulty changes, and
        // its production and AI profile stay.
        HouseControl::StockAi(difficulty) if was_computer => {
            set_computer_difficulty(session, houses, interner, rules, owner, difficulty);
            HandOver::Done
        }
        HouseControl::StockAi(difficulty) => {
            session.mute_senders_of(index, house_count, local_index);
            make_house_computer(session, houses, interner, rules, owner, difficulty);
            HandOver::ToComputer(owner)
        }
    };
    refresh_local_house(session, houses);
    log::info!(
        "House control: {} -> {control:?} (sender {sender}) at frame {}",
        interner.resolve(owner),
        session.binary_frame()
    );
    outcome
}

/// A House handed to players or nobody is human. One the computer played
/// takes back what Create_Houses gives a human slot: SetDifficulty with 1
/// (`0x00688132`), the Original AI profile, no AI latch and CurrentIQ zero.
fn make_house_human(
    session: &ScenarioSession,
    houses: &mut Houses,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    was_computer: bool,
) {
    let country = house_country_name(houses, interner, owner);
    let array_index = houses.index_of(owner).unwrap_or(0) as i32;
    let frame = session.binary_frame() as i32;
    let house = houses.get_mut(&owner).expect("checked House");
    house.make_human();
    if was_computer {
        house.clear_computer_play();
        house.set_difficulty(
            HouseDifficulty::Normal,
            &rules.general,
            rules.country_difficulty_biases(country.as_deref().unwrap_or("")),
            session.rule_policy(),
            array_index,
            frame,
        );
        house.play_ai_profile(
            crate::rules::vera_ai::AiProfile::Original,
            rules,
            array_index,
            frame,
        );
    }
}

/// The computer takes House `owner` over at `difficulty`: what Create_Houses
/// writes for a computer slot (SetDifficulty `0x006882B9`, the match's AI
/// profile, IQ from Rules.MaxIQLevels) and the deploy latches a computer's
/// Construction Yard sets (`0x007398FF`). Its caller then runs Execute30's
/// base hand-over, which picks the base from its Construction Yard when its
/// plan is empty. Nothing else touches its production, so it builds as any
/// computer House with that base: every factory starts the House's current
/// choice (`BuildingClass::Factory_AI`).
fn make_house_computer(
    session: &ScenarioSession,
    houses: &mut Houses,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    difficulty: HouseDifficulty,
) {
    let country = house_country_name(houses, interner, owner);
    let array_index = houses.index_of(owner).unwrap_or(0) as i32;
    let frame = session.binary_frame() as i32;
    let policy = session.rule_policy();
    let profile = if !rules.general.vera_ai || session.uses_campaign_world() {
        crate::rules::vera_ai::AiProfile::Original
    } else {
        crate::rules::vera_ai::AiProfile::Vera
    };
    let biases = rules.country_difficulty_biases(country.as_deref().unwrap_or(""));
    let house = houses.get_mut(&owner).expect("checked House");
    house.make_computer();
    // PlayerControl is the local node's flag; a computer House has none,
    // so EventClass admission stays the same on every peer.
    house.assign_player_control(false);
    house.set_difficulty(
        difficulty,
        &rules.general,
        biases,
        policy,
        array_index,
        frame,
    );
    house.play_ai_profile(profile, rules, array_index, frame);
    if house.commander_uses_player_rules(policy) {
        house.set_difficulty_multipliers(HouseDifficulty::Normal, &rules.general, biases, policy);
    }
    house.stamp_computer_iq(rules.general.max_iq_levels);
    house.enable_ai_deploy_latches();
}

/// A computer House's new `difficulty`, as SetDifficulty writes it for its
/// slot (`0x006882B9`).
fn set_computer_difficulty(
    session: &ScenarioSession,
    houses: &mut Houses,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    difficulty: HouseDifficulty,
) {
    let country = house_country_name(houses, interner, owner);
    let array_index = houses.index_of(owner).unwrap_or(0) as i32;
    let frame = session.binary_frame() as i32;
    let policy = session.rule_policy();
    let biases = rules.country_difficulty_biases(country.as_deref().unwrap_or(""));
    let house = houses.get_mut(&owner).expect("checked House");
    house.set_difficulty(
        difficulty,
        &rules.general,
        biases,
        policy,
        array_index,
        frame,
    );
    if house.commander_uses_player_rules(policy) {
        house.set_difficulty_multipliers(HouseDifficulty::Normal, &rules.general, biases, policy);
    }
}

fn house_country_name(
    houses: &Houses,
    interner: &StringInterner,
    owner: InternedId,
) -> Option<String> {
    houses[&owner]
        .country()
        .map(|id| interner.resolve(id).to_owned())
}

/// The local process's House follows its sender: a sender now assigned to
/// another House views and commands that one. A muted local sender keeps the
/// view of the House it had.
fn refresh_local_house(session: &mut ScenarioSession, houses: &mut Houses) {
    let Some(sender) = session.local_shared_house_source() else {
        return;
    };
    if session.sender_muted(sender) {
        return;
    }
    let Some(owner) = session
        .network_source_house(sender)
        .and_then(|index| houses.order().get(index).copied())
    else {
        return;
    };
    if let Some(old) = session.current_house()
        && old != owner
        && let Some(house) = houses.get_mut(&old)
    {
        house.assign_player_control(false);
    }
    session.install_current_house(Some(owner));
    if let Some(house) = houses.get_mut(&owner) {
        house.assign_player_control(true);
    }
}

impl Simulation {
    /// Execute an [`AddHouseRecord`]: a new House of `country` joins the
    /// running match with its side's MCV and the match's starting credits,
    /// on open ground farthest from every building, allied with House `ally`
    /// (and its allies) or at war with all, and is handed to `control`. The
    /// House constructor and its Supers are the launch's own
    /// (`populate_launch_houses`).
    pub(crate) fn add_house(
        &mut self,
        country: u16,
        ally: i8,
        control: HouseControl,
        sender: i8,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if self.session.has_custom_control_grants() {
            return false;
        }
        let Some(country_name) = rules
            .country_name(crate::rules::ruleset::CountryIdx(country))
            .map(str::to_owned)
        else {
            return false;
        };
        // A country that sits matches out (MultiplayPassive) never joins.
        if self.houses.order().len() >= MAX_HOUSES
            || crate::sim::house_state::resolve_multiplay_passive(rules, Some(&country_name))
        {
            return false;
        }
        let mut n = self.houses.order().len();
        let name = loop {
            let name = format!("Added{n}");
            if self
                .interner
                .get(&name)
                .is_none_or(|id| !self.houses.contains_key(&id))
            {
                break name;
            }
            n += 1;
        };
        let slot = crate::sim::scenario_bootstrap::NormalizedSkirmishSlot {
            owner_name: name.clone(),
            country: crate::skirmish_launch::LaunchCountry::from_country_index(u32::from(country)),
            color_index: (self.houses.order().len() % 8) as u8,
            start_position: crate::skirmish_launch::LaunchStartPosition::Auto,
            team: crate::skirmish_launch::LaunchTeam::None,
            is_human: true,
            observer: false,
            controllers: Vec::new(),
            handle: None,
            difficulty: HouseDifficulty::Normal,
            commander: None,
            original_ai: false,
            previous_vera: false,
        };
        crate::sim::scenario_bootstrap::populate_launch_houses_into(
            &mut self.interner,
            &mut self.native_unique_ids,
            &mut self.super_weapons,
            &mut self.session,
            &mut self.houses,
            std::slice::from_ref(&slot),
            rules,
        );
        let Some(owner) = self.interner.get(&name) else {
            return false;
        };
        self.place_added_house_mcv(&name, &country_name, rules, overlay_registry);
        // Alliances: with `ally` and everybody allied with it.
        if let Some(&friend) = usize::try_from(ally)
            .ok()
            .and_then(|i| self.houses.order().get(i))
        {
            let friends: Vec<_> = self
                .houses
                .order()
                .iter()
                .copied()
                .filter(|&other| {
                    other != owner
                        && (other == friend
                            || self
                                .house_alliances()
                                .is_allied(&self.interner, friend, other))
                        && self
                            .houses
                            .get(&other)
                            .is_some_and(|h| !h.multiplay_passive())
                })
                .collect();
            for other in friends {
                self.make_ally(owner, other, rules, overlay_registry, effects, false);
                self.make_ally(other, owner, rules, overlay_registry, effects, false);
            }
        }
        let index = self.houses.index_of(owner).unwrap_or(0) as u8;
        log::info!(
            "House added: {name} ({country_name}) at frame {}",
            self.session.binary_frame()
        );
        let handed = apply_house_control(
            &mut self.session,
            &mut self.houses,
            &self.interner,
            rules,
            index,
            control,
            sender,
        );
        // A new House holds no factory yet: only the base hand-over is due.
        if let HandOver::ToComputer(owner) = handed {
            let _ = self.trigger_auto_base_building(owner, 1, rules, overlay_registry, effects);
        }
        handed != HandOver::Refused
    }

    /// The new House's MCV (its country's `BaseUnit=`, else the first) on
    /// open ground: the free start waypoints first, then a coarse grid of
    /// the map, farthest from every building first.
    fn place_added_house_mcv(
        &mut self,
        name: &str,
        country_name: &str,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        let buildings: Vec<(i32, i32)> = self
            .entities()
            .values()
            .filter(|e| {
                e.is_alive()
                    && e.category() == crate::map::entities::EntityCategory::Structure
                    && self
                        .houses
                        .get(&e.owner())
                        .is_some_and(|h| !h.multiplay_passive())
            })
            .map(|e| (i32::from(e.position.rx()), i32::from(e.position.ry())))
            .collect();
        let far = |x: i32, y: i32| {
            buildings
                .iter()
                .map(|&(bx, by)| (bx - x).pow(2) + (by - y).pow(2))
                .min()
                .unwrap_or(i32::MAX)
        };
        // A free start (nothing within 20 cells) ranks above any grid cell.
        let mut candidates: Vec<(i32, i32, i32)> = (0..8)
            .filter_map(|i| self.session.waypoint_cell(i))
            .map(|(x, y)| (i32::from(x), i32::from(y)))
            .map(|(x, y)| (far(x, y).saturating_add(1 << 20), x, y))
            .filter(|&(d, _, _)| d > (1 << 20) + 400)
            .collect();
        let (w, h) = (
            i32::from(self.session.map_width()),
            i32::from(self.session.map_height()),
        );
        for y in (4..h - 4).step_by(4) {
            for x in (4..w - 4).step_by(4) {
                candidates.push((far(x, y), x, y));
            }
        }
        candidates.retain(|&(_, x, y)| {
            [(0, 0), (4, 0), (-4, 0), (0, 4), (0, -4)]
                .iter()
                .all(|(dx, dy)| self.map_cell_in_bounds(((x + dx) as i16, (y + dy) as i16)))
        });
        candidates.sort_by_key(|&(d, x, y)| (std::cmp::Reverse(d), x, y));
        let Some(mcv) = rules
            .general
            .base_unit_types
            .iter()
            .find(|unit| {
                rules.object(unit).is_some_and(|o| {
                    o.owner
                        .iter()
                        .any(|owner| owner.eq_ignore_ascii_case(country_name))
                })
            })
            .or_else(|| rules.general.base_unit_types.first())
            .cloned()
        else {
            return;
        };
        let placed = candidates
            .iter()
            .take(64)
            .find_map(|&(_, x, y)| match overlay_registry {
                Some(_) => self.spawn_object_with_map_overlays(
                    mcv.as_str(),
                    name,
                    x as u16,
                    y as u16,
                    0,
                    rules,
                ),
                None => self.spawn_object(mcv.as_str(), name, x as u16, y as u16, 0, rules),
            });
        if placed.is_none() {
            log::warn!("AddHouse: no room for {mcv}");
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_control_tests.rs"]
mod tests;
