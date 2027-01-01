//! House domain claims (RFC 0001 section 6i, "Driving a house"): the house
//! property `ControlDomains` and the native AI decisions a claim makes
//! yield.
//!
//! [`DomainClaims`] is the one owner: per house array index, the claimed
//! `Domain` bits (appendix 8.3, enum 25) and which module source owns each.
//! It is saved with the modules and folded into the state hash and the
//! multiplayer checksum only once a house has been claimed, so stock play
//! hashes as before. [`Simulation::module_claims`] is the read the native AI asks; with
//! no claim it costs one emptiness check.
//!
//! Writes (`set` of `ControlDomains` on a house reference): the value is the
//! set of bits the writing module wants to hold on that house, inside
//! `DOMAIN_ALL` (anything else is an invalid argument). It is `Refused` for a
//! human house, a defeated house or the local player's house (the condition
//! `order` uses), and when it names a bit the other source holds. Bits the
//! value leaves out are released, but only the writer's own; the other
//! source's bits stay. A module that stops releases every bit it held
//! (`Simulation::disable_ext_module`); the native AI takes the domain back
//! at its next entry.
//!
//! Bot seats (RFC 0001 6j): a house a bot module plays records its seat
//! (`HouseClaim::bot_seat`), so this store is the one owner of which house
//! each bot plays ([`DomainClaims::bot_house`]). The bot holds its bits in
//! `by_bot`; only that bot may claim on the house, and it claims on no other
//! house. [`seat_bot_houses`] gives each bot its house's four bits once the
//! launch houses exist. A bot that stops releases them as any module does
//! (`disable_ext_module`), and the native AI plays on for the house; the house
//! keeps its `bot_seat`, so no other module claims there. While the bot holds
//! `Forces`, its units keep own and allied targets as a player's units do.
//! A mod or map module holding the same domain keeps the computer rules.
//!
//! "Mod AI" seats: the launch session marks computer seats
//! (`SkirmishLaunchSession::mod_ai_slots`). Once the launch houses exist
//! (`initialize_skirmish_launch_houses`, which runs after
//! `install_scenario_ext_modules`: the modules are installed before the
//! houses are built), [`Simulation::seat_mod_ai_houses`] gives each such
//! house all four bits, owned by the mod module, when the mod says
//! `[VeraWasm] Controller=yes` and its module runs. Otherwise the seat keeps
//! the native AI and the log says so.
//!
//! Sight: each house a module claims is a "seat" (RFC 6i) and keeps a sight
//! map as a player's, under the same rules (`Houses::module_seats`, read by
//! `shroud_refresh::fog_viewers`), so `Visible` and `Revealed` answer for it
//! what that player's screen would show. It stays a seat to the end of the
//! match, also once its claims are released ([`SEAT_SIGHT`]): its map keeps
//! following its sight and never notifies. [`sync_module_seats`] derives
//! the seats from the claims after every claim write and after a load (a
//! release keeps every seat); a house that becomes a seat during a match first takes every
//! source's sight on its map (`Simulation::admit_module_seat_sight`).
//!
//! Where the native AI yields (each gate asks [`Simulation::module_claims`]
//! at the decision's entry; what the units do on their own is untouched):
//! - `Production`:
//!   - `HouseClass::Update`'s chooser block (`0x004F9038..0x004F9265`,
//!     `ai_base_building::update_production_choices`: `AI_Choose_Building`
//!     and the unit choosers);
//!   - `BuildingClass::Factory_AI @ 0x004500F0`'s start of production
//!     (`production::factory_ai::factory_ai`, before `start_factory`; the exit
//!     of an object already finished still runs);
//!   - the strategy tick's `AI_Manage_Build_Queue @ 0x004FDD10`
//!     (`house_strategy::building_strategy`) and its `Fire_Sale @
//!     0x005013A0` (`house_strategy::sell_off_and_hunt`,
//!     `phobos_last_legs_actions`);
//!   - the house AI's MCV deploy (`mcv_deploy::owner_builds_its_own_base`,
//!     read by `UnitClass::AI`'s Hunt queue `0x007363DE..0x0073645B` and
//!     `Mission_Guard`'s Unload arm `0x007408C7..`); the Hunt that
//!     `Mission_Unload` queues after a refused deploy (`0x0073DDCB..`,
//!     `mcv_deploy::finish_initial_attempt`) becomes Guard; and when the
//!     claim starts, an MCV the house AI already sent to Hunt queues Guard
//!     (`mcv_deploy::yield_base_hunts`), so Mission_Hunt's deploy arm does
//!     not deploy it;
//!   - a computer harvester's return from Guard to Harvest (`UnitClass::
//!     Mission_Guard`'s arm `0x00740880..0x0074092C`,
//!     `mission_handlers::harvester_guard_override_requeues_harvest`): the
//!     house's economy.
//! - `Forces`:
//!   - the team block of `HouseClass::Update` (`0x004F8A00..0x004F8B08`,
//!     `ai_team_creation::update_team_creation` in `vera20k-sim-teams`): AI
//!     trigger evaluation (`0x006F0AB0`) and team creation;
//!   - `TeamClass::AI @ 0x006E9140` for the house's teams
//!     (`team_script_vm::team_ai::team_ai` in `vera20k-sim-teams`):
//!     recruiting, regrouping, the under-strength retreat and the team
//!     script. The teams stay as they are until the claim goes;
//!   - the strategy tick's `All_To_Hunt @ 0x00501400`
//!     (`house_strategy::sell_off_and_hunt`, `phobos_last_legs_actions`);
//!   - the regroup after an MCV deploys (`move_ground_forces_to_base`, the
//!     hook at `0x739920`, in `world_spawn`'s deploy);
//!   - the base defense response (`TechnoClass::RespondToBaseAttack @
//!     0x00708080`, `combat::base_defense_response`), beside VERA AI's
//!     commander gate: no team suspension, responder draws, Rescue or Area
//!     Guard orders or attacker cooldown, so the house's units keep their
//!     orders when its base is attacked;
//!   - where the units' missions place them for the house: the computer
//!     infantry's idle stance pick (`InfantryClass::Enter_Idle_Mode`
//!     `0x0051CCB9..0x0051CD75`, which then takes the units' own rule),
//!     a campaign hunter's march on the player (`Mission_Hunt` `0x004D5506`),
//!     Area Guard's move of a post off an own building (`0x004D6B8D`), the
//!     computer's repair seek (`UnitClass::AI` `0x0073671F`) and a captured
//!     unit's fate (`CaptureManagerClass::DecideUnitFate @ 0x004723B0`, whose
//!     roll is still drawn; the unit keeps its orders as a human's does),
//!     and the Hunt `FootClass::Mission_Capture` queues for a capturer or C4
//!     unit with no target (`0x004D4C14..0x004D4C6B`, `mission::capture`):
//!     a `CaptureBuilding` or `PlantC4` order heads for its building with no
//!     target, as a player's does;
//!   - the computer's Hunt for the house's units, which take a human house's
//!     arm instead: a unit calming down from berserk Guards
//!     (`TechnoClass::AI_Update` `0x006F9F0D..0x006F9F6E`,
//!     `techno_ai::berserk_step`); a building's survivors Move, a vehicle's
//!     crewman Guards and the passengers leaving a destroyed or sold
//!     building or a destroyed transport neither hunt nor join its team
//!     (`crew_survival`, grounded Ares survivors included); a vehicle its
//!     driver takes Guards (Ares, `vehicle_theft`). None of these arms draws.
//! - `Abilities` (the computer-only arms of the unit missions that act for
//!   the house AI):
//!   - the AI auto-deploy of `Deployer=` infantry (Infantry Guard
//!     `0x005214F7..0x005216B6`, `mission_handlers::infantry_automatic_guard_delay`);
//!   - `InfantryClass::Mission_Hunt`'s computer undeploy (`0x0051F5C0..0x0051F609`);
//!   - the computer capture arm of `Mission_Attack`/`Mission_Hunt`
//!     (`mission_handlers::computer_capture_building`): engineer capture,
//!     spy infiltration and garrisoning a building the unit targets;
//!   - the computer demolition arm of `Mission_Guard` and `Mission_AreaGuard`
//!     (`0x004D523A`, `0x004D6DBE`, `mission_handlers::guard_queues_sabotage`):
//!     a C4 infantryman holding a building target queues Sabotage.
//! - `SuperWeapons`: `HouseClass::AI_TryFireSW @ 0x005098F0`
//!   (`superweapon::ai_fire::try_fire`), choosing and firing.
//!
//! With `Production` claimed, a module may order a computer's Construction
//! Yard to redeploy as a player would. The usual multiplayer, `MCVRedeploy`
//! and mind-control checks still apply. VERA AI's own orders retain the
//! computer's restrictions.
//!
//! Residuals:
//! - The strategy tick still runs for a claimed house: the enemy search, the
//!   anger nodes and its timer draw keep their place; only the decisions
//!   above yield. So does the emergency state's own counter.
//! - A building the yard already had in production when `Production` was
//!   claimed is still placed by `Exit_Object` (`ai_base_building::exit_building`).
//!   The production mode (`EconomyStateMachine @ 0x00509700`,
//!   `ai_base_building::economy_state_machine`) still steps at an exit; it
//!   only steers the choosers, which yield.
//! - `Abilities` has no house-level entry: the house AI's own ability orders
//!   mostly come through team scripts (`Forces`). Ungarrisoning
//!   (occupants leaving under fire) and units' automatic deployment stay the
//!   units' own. Computer-owned targeting that picks a building for an
//!   engineer (`greatest_threat`) is target acquisition and stays.
//! - Other computer arms that send a house's units hunting are not gated
//!   yet: the riders of an AI paradrop (including airborne parachuting Ares
//!   survivors) and of an Ares unit delivery, Psychic Dominator minions,
//!   Ares EMP recovery, a unit a Magnetron drops, an ambusher once
//!   discovered.
//! - A frozen team of a house that claimed `Forces` is not dissolved while
//!   the claim lasts, even when emptied.
//! - A claim still leaves the computer's restriction on firing at targets
//!   protected by the Iron Curtain in place.

use std::collections::BTreeMap;

use vera20k_wasm_ext_abi::{DOMAIN_ALL, DOMAIN_PRODUCTION, Status};

use super::ModuleSource;
use crate::skirmish_launch::BotSeatPolicy;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::world::Simulation;

/// One house's claimed bits, by owner.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct HouseClaim {
    /// Bits the mod module holds; [`SEAT_SIGHT`] beside them.
    by_mod: u8,
    /// Bits stacked Multi-Mod layers hold (`ModLayer(layer)` -> bits).
    #[serde(default)]
    by_mod_layer: BTreeMap<u8, u8>,
    /// Bits the map module holds.
    by_map: u8,
    /// Bits the bot module of [`Self::bot_seat`] holds (RFC 0001 6j).
    #[serde(default)]
    by_bot: u8,
    /// The bot seat (`raw_slot_index` + 1) that plays this house; 0 for a
    /// house no bot plays.
    #[serde(default)]
    bot_seat: u8,
    /// The host contract selected for the bot of [`Self::bot_seat`]. Default
    /// for old claims; the save codec always writes it, so it is not skipped
    /// like the self-describing launch JSON's optional field.
    #[serde(default)]
    bot_policy: BotSeatPolicy,
}

/// A house no bot or mod layer plays hashes identically to before.
impl std::hash::Hash for HouseClaim {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.by_mod.hash(state);
        if !self.by_mod_layer.is_empty() {
            self.by_mod_layer.hash(state);
        }
        self.by_map.hash(state);
        if self.bot_seat != 0 {
            self.by_bot.hash(state);
            self.bot_seat.hash(state);
        }
        if !self.bot_policy.is_compatibility() {
            self.bot_policy.hash(state);
        }
    }
}

/// Kept in `by_mod` above the `Domain` bits: a module has claimed this house
/// during the match, so it is a seat whose sight map the engine keeps to the
/// end, claimed or not (module docs, "Sight"). The saved claim layout holds
/// it without a new field.
const SEAT_SIGHT: u8 = 0x80;

impl HouseClaim {
    fn of(&self, source: ModuleSource) -> u8 {
        match source {
            ModuleSource::Mod => self.by_mod & DOMAIN_ALL as u8,
            ModuleSource::ModLayer(layer) => self.by_mod_layer.get(&layer).copied().unwrap_or(0),
            ModuleSource::Map => self.by_map,
            ModuleSource::Bot(seat) if self.is_bot(seat) => self.by_bot,
            ModuleSource::Bot(_) => 0,
        }
    }

    /// Whether the bot of seat `seat` plays this house.
    const fn is_bot(&self, seat: u8) -> bool {
        self.bot_seat != 0 && self.bot_seat - 1 == seat
    }

    /// Whether `source` may claim here: a bot only on its own house, and
    /// the mod's and the map's modules on no bot's house (RFC 0001 6j).
    const fn admits(&self, source: ModuleSource) -> bool {
        match source {
            ModuleSource::Bot(seat) => self.is_bot(seat),
            _ => self.bot_seat == 0,
        }
    }

    /// `source` holds exactly `bits`. A house whose last bit goes takes
    /// [`SEAT_SIGHT`]; a claim drops it again, so a claimed house's entry
    /// is the bits alone.
    fn set(&mut self, source: ModuleSource, bits: u8) {
        let claimed = self.mask() != 0;
        match source {
            ModuleSource::Mod => self.by_mod = (self.by_mod & SEAT_SIGHT) | bits,
            ModuleSource::ModLayer(layer) => {
                if bits == 0 {
                    self.by_mod_layer.remove(&layer);
                } else {
                    self.by_mod_layer.insert(layer, bits);
                }
            }
            ModuleSource::Map => self.by_map = bits,
            ModuleSource::Bot(_) => self.by_bot = bits,
        }
        if self.mask() != 0 {
            self.by_mod &= !SEAT_SIGHT;
        } else if claimed {
            self.by_mod |= SEAT_SIGHT;
        }
    }

    /// Every claimed `Domain` bit.
    fn mask(&self) -> u8 {
        let layers = self.by_mod_layer.values().fold(0u8, |acc, &bits| acc | bits);
        (self.by_mod | layers | self.by_map | self.by_bot) & DOMAIN_ALL as u8
    }

    /// Whether the house is a seat: claimed now or before, or a bot's.
    fn seat(&self) -> bool {
        self.mask() != 0 || self.by_mod & SEAT_SIGHT != 0 || self.bot_seat != 0
    }
}

/// The claim store (module docs). A house never claimed has no entry; one
/// whose claims were all released keeps an entry with [`SEAT_SIGHT`] alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DomainClaims {
    /// By house array index.
    houses: BTreeMap<u32, HouseClaim>,
}

impl DomainClaims {
    /// Bot seats are fixed at launch, but their owners can relinquish
    /// domains. Reapply just the allowed bits to the original seat so that
    /// ownership and the sight marker still have to match exactly.
    pub(crate) fn matches_checkpoint_roster(&self, launch: &Self) -> bool {
        self.houses.len() == launch.houses.len()
            && launch.houses.iter().all(|(index, start)| {
                let Some(saved) = self.houses.get(index) else {
                    return false;
                };
                let mut expected = start.clone();
                if let Some(seat) = start.bot_seat.checked_sub(1) {
                    expected.set(ModuleSource::Bot(seat), saved.by_bot & DOMAIN_ALL as u8);
                }
                saved == &expected
            })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.houses.is_empty()
    }

    /// House `index`'s `ControlDomains`: every claimed bit, whoever holds it.
    pub fn mask(&self, index: usize) -> i64 {
        u32::try_from(index)
            .ok()
            .and_then(|index| self.houses.get(&index))
            .map_or(0, |claim| i64::from(claim.mask()))
    }

    /// The houses in which `source` holds any bit: its "seats" (RFC 6i,
    /// "Budget and memory").
    pub(crate) fn seats(&self, source: ModuleSource) -> usize {
        self.houses
            .values()
            .filter(|claim| claim.of(source) != 0)
            .count()
    }

    /// `source` holds exactly `bits` (within `DOMAIN_ALL`) on house `index`;
    /// `Refused`, changing nothing, when another source holds one of them,
    /// or when the house is a bot's and `source` is not that bot, or
    /// `source` is a bot and the house is not its own (RFC 0001 6j).
    fn write(&mut self, index: u32, source: ModuleSource, bits: u8) -> Status {
        let mut claim = self.houses.get(&index).cloned().unwrap_or_default();
        if !claim.admits(source) {
            return Status::Refused;
        }
        let other = claim.mask() & !claim.of(source);
        if bits & other != 0 {
            return Status::Refused;
        }
        claim.set(source, bits);
        if claim.seat() {
            self.houses.insert(index, claim);
        }
        Status::Ok
    }

    /// The house the bot of seat `seat` plays, by array index (RFC 0001 6j).
    pub fn bot_house(&self, seat: u8) -> Option<usize> {
        self.houses
            .iter()
            .find(|(_, claim)| claim.is_bot(seat))
            .map(|(&index, _)| index as usize)
    }

    /// The houses bots play, by array index, ascending.
    fn bot_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.houses
            .iter()
            .filter(|(_, claim)| claim.bot_seat != 0)
            .map(|(&index, _)| index as usize)
    }

    /// The seat (`raw_slot_index`) of the bot that plays house `index`, also
    /// after it stopped; `None` for a house no bot plays (RFC 0001 6j).
    pub fn bot_seat(&self, index: usize) -> Option<u8> {
        u32::try_from(index)
            .ok()
            .and_then(|index| self.houses.get(&index))
            .and_then(|claim| claim.bot_seat.checked_sub(1))
    }

    /// Whether a bot plays house `index`.
    pub fn is_bot_house(&self, index: usize) -> bool {
        u32::try_from(index)
            .ok()
            .and_then(|index| self.houses.get(&index))
            .is_some_and(|claim| claim.bot_seat != 0)
    }

    /// The host contract of the bot that plays house `index`, also after it
    /// stopped; `None` for a house no bot plays.
    pub fn bot_policy(&self, index: usize) -> Option<BotSeatPolicy> {
        u32::try_from(index)
            .ok()
            .and_then(|index| self.houses.get(&index))
            .filter(|claim| claim.bot_seat != 0)
            .map(|claim| claim.bot_policy)
    }

    /// The host contract of the bot of seat `seat` (its `raw_slot_index`).
    pub fn bot_policy_of_seat(&self, seat: u8) -> Option<BotSeatPolicy> {
        self.bot_house(seat).and_then(|index| self.bot_policy(index))
    }

    /// Makes house `index` the bot of seat `seat`'s, with every domain its
    /// own; `false`, changing nothing, when another source claims there or
    /// another bot plays it.
    fn seat_bot(&mut self, index: u32, seat: u8, policy: BotSeatPolicy) -> bool {
        let mut claim = self.houses.get(&index).cloned().unwrap_or_default();
        if claim.mask() != 0 || claim.bot_seat != 0 || seat == u8::MAX {
            return false;
        }
        claim.bot_seat = seat + 1;
        claim.bot_policy = policy;
        claim.set(ModuleSource::Bot(seat), DOMAIN_ALL as u8);
        self.houses.insert(index, claim);
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seat_bot_for_test(&mut self, index: u32, seat: u8) -> bool {
        self.seat_bot(index, seat, BotSeatPolicy::Compatibility)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seat_bot_with_policy_for_test(
        &mut self,
        index: u32,
        seat: u8,
        policy: BotSeatPolicy,
    ) -> bool {
        self.seat_bot(index, seat, policy)
    }

    /// Releases every bit `source` holds; the seats stay seats.
    pub(crate) fn release(&mut self, source: ModuleSource) {
        for claim in self
            .houses
            .values_mut()
            .filter(|claim| claim.admits(source))
        {
            claim.set(source, 0);
        }
    }

    /// The seats' house indices, ascending (registration order): every
    /// house claimed during the match.
    fn seat_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.houses
            .iter()
            .filter(|(_, claim)| claim.seat())
            .map(|(&index, _)| index as usize)
    }

    /// The store as checksum bytes, in house order; a bot's house adds its
    /// bits and seat and stacked mod layers add theirs, so one without
    /// either reads as before.
    pub(crate) fn state_bytes(&self) -> impl Iterator<Item = u8> + '_ {
        self.houses.iter().flat_map(|(index, claim)| {
            let bot = (claim.bot_seat != 0).then_some([claim.by_bot, claim.bot_seat]);
            index
                .to_le_bytes()
                .into_iter()
                .chain([claim.by_mod, claim.by_map])
                .chain(bot.into_iter().flatten())
                .chain(claim.bot_policy.checksum_tag())
                .chain(claim.by_mod_layer.iter().flat_map(|(&layer, &bits)| [layer, bits]))
        })
    }
}

impl super::ExtModules {
    /// The houses in which modules of `source` claim any domain (RFC 6i
    /// seats), from the claim state now.
    pub fn claimed_seats(&self, source: ModuleSource) -> usize {
        self.claims.seats(source)
    }
}

impl Simulation {
    /// Whether a module claimed `domain` (a `Domain` bit, e.g.
    /// `vera20k_wasm_ext_abi::DOMAIN_PRODUCTION`) of house `house`, so the native
    /// AI yields that decision (module docs).
    #[cfg(any(test, feature = "test-support"))]
    pub fn module_claims(&self, house: InternedId, domain: i64) -> bool {
        module_claims(&self.houses, &self.ext_modules, house, domain)
    }
}

/// Whether a module claimed `domain` (a `Domain` bit, e.g.
/// `vera20k_wasm_ext_abi::DOMAIN_PRODUCTION`) of house `house`, so the native
/// AI yields that decision (module docs).
#[inline]
pub fn module_claims(
    houses: &Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    house: InternedId,
    domain: i64,
) -> bool {
    let claims = &ext_modules.claims;
    !claims.is_empty()
        && houses
            .index_of(house)
            .is_some_and(|index| claims.mask(index) & domain != 0)
}

/// `source` holds exactly `bits` on house `owner` (array index `index`;
/// [`DomainClaims::write`]). A claim that newly covers `Production`
/// turns the house AI's MCV Hunt into Guard
/// ([`crate::sim::mcv_deploy::yield_base_hunts`]).
pub(crate) fn write_claim(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ext_modules: &mut crate::sim::ext_modules::ExtModules,
    binary_frame: u32,
    owner: InternedId,
    index: u32,
    source: ModuleSource,
    bits: u8,
    rules: &RuleSet,
) -> Status {
    let claims = &mut ext_modules.claims;
    let had_production = claims.mask(index as usize) & DOMAIN_PRODUCTION != 0;
    let status = claims.write(index, source, bits);
    if !had_production && claims.mask(index as usize) & DOMAIN_PRODUCTION != 0 {
        crate::sim::mcv_deploy::yield_base_hunts(
            occupancy,
            entities,
            miners,
            interner,
            houses,
            terrain,
            binary_frame,
            owner,
            rules,
        );
    }
    status
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// The mod module claims `bits` of house `name`, as its `ControlDomains`
    /// write does.
    pub fn claim_for_test(&mut self, name: &str, bits: u8, rules: &RuleSet) -> Status {
        let owner = self.interner.get(name).expect("house");
        let index = self.houses.index_of(owner).expect("house index") as u32;
        let status = write_claim(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &mut self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.ext_modules,
            self.session.binary_frame(),
            owner,
            index,
            ModuleSource::Mod,
            bits,
            rules,
        );
        sync_module_seats(&mut self.houses, &self.ext_modules.claims);
        status
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`seat_mod_ai_houses`] for the houses named in `houses`.
    pub fn seat_mod_ai_houses_for_test(&mut self, houses: &[String]) {
        seat_mod_ai_houses(
            &self.interner,
            &mut self.houses,
            &mut self.ext_modules,
            houses,
        );
    }
}

/// "Mod AI" seats (module docs): each house named in `houses` starts
/// with every domain claimed by the mod module when the mod is a
/// controller and its module runs; otherwise the native AI plays it and
/// the log says so.
pub fn seat_mod_ai_houses(
    interner: &StringInterner,
    houses_owner: &mut Houses,
    ext_modules: &mut crate::sim::ext_modules::ExtModules,
    houses: &[String],
) {
    if houses.is_empty() {
        return;
    }
    let modules = &*ext_modules;
    let controller = modules.controller
        && modules
            .status()
            .iter()
            .any(|(source, disabled)| *source == ModuleSource::Mod && disabled.is_none());
    for name in houses {
        let index = interner
            .get(name)
            .filter(|id| houses_owner.get(id).is_some_and(|house| !house.is_human()))
            .and_then(|id| houses_owner.index_of(id))
            .and_then(|index| u32::try_from(index).ok());
        let notice = match index {
            Some(index) if controller => {
                let bits = DOMAIN_ALL as u8;
                let _ = ext_modules.claims.write(index, ModuleSource::Mod, bits);
                continue;
            }
            Some(_) => format!(
                "mod AI seat {name}: the mod has no controller module \
                 ([VeraWasm] Controller=yes and a rules.wasm); the native AI plays it"
            ),
            None => format!("mod AI seat {name}: no such computer house"),
        };
        log::warn!(target: "ext_module", "{notice}");
        ext_modules.keep_log(notice);
    }
    sync_module_seats(houses_owner, &ext_modules.claims);
}

/// Bot seats (module docs): each (seat, house name) pair's house becomes
/// that seat's bot's, with every domain claimed. The loader installs a
/// launch's bots before the houses exist and refuses the match when one
/// cannot load, so each seat finds its module here. A seat that still
/// cannot be given is logged and returned, for the caller to tell the
/// players; its bot then plays no house (`SeatHouse` reads 0).
pub fn seat_bot_houses(
    interner: &StringInterner,
    houses_owner: &mut Houses,
    ext_modules: &mut crate::sim::ext_modules::ExtModules,
    seats: &[(u8, String, BotSeatPolicy)],
) -> Vec<String> {
    let mut notices = Vec::new();
    if seats.is_empty() {
        return notices;
    }
    for (seat, name, policy) in seats {
        let number = u16::from(*seat) + 1;
        let loaded = ext_modules.recorded_bots().seats().contains(seat)
            || ext_modules
                .status()
                .iter()
                .any(|(source, _)| *source == ModuleSource::Bot(*seat));
        let index = interner
            .get(name)
            .filter(|id| houses_owner.get(id).is_some_and(|house| !house.is_human()))
            .and_then(|id| houses_owner.index_of(id))
            .and_then(|index| u32::try_from(index).ok());
        let notice = match index {
            _ if !loaded => format!("bot seat {number}: its bot module was not loaded"),
            None => format!("bot seat {number}: no computer house {name}"),
            Some(index) if ext_modules.claims.seat_bot(index, *seat, *policy) => continue,
            Some(_) => format!("bot seat {number}: {name} is already claimed"),
        };
        log::warn!(target: "ext_module", "{notice}");
        ext_modules.keep_log(notice.clone());
        notices.push(notice);
    }
    sync_module_seats(houses_owner, &ext_modules.claims);
    notices
}

/// Derive [`Houses::module_seats`] from `claims`: the houses with a claim,
/// in registration order, and which houses bots play
/// ([`Houses::mark_bot_seats`]). Every claim writer calls it, and so does a
/// load (`restore_ext_modules`), so the seats always follow the saved claims;
/// a release keeps every seat ([`SEAT_SIGHT`]). Returns the houses that
/// became seats.
pub fn sync_module_seats(houses: &mut Houses, claims: &DomainClaims) -> Vec<InternedId> {
    if claims.is_empty() && houses.module_seats().is_empty() && houses.bot_seats().is_empty() {
        return Vec::new();
    }
    // The bot seats' houses play the player's economy (RFC 0001 6j); a
    // load has only the claims to say which they are.
    for index in claims.seat_indices() {
        if claims.mask(index) & vera20k_wasm_ext_abi::DOMAIN_FORCES != 0
            && let Some(&owner) = houses.order().get(index)
            && let Some(house) = houses.get_mut(&owner)
        {
            house.release_commander_holds();
        }
    }
    houses.mark_bot_seats(claims.bot_indices());
    houses.seat_module_houses(claims.seat_indices())
}

impl Simulation {
    /// A module's `ControlDomains` write: `source` claims `bits` of house
    /// `owner`, the house at `index` (`write_claim`). A house that becomes
    /// a seat takes its sight now; inside the object pass, whose sight walks
    /// keep their viewers, the pass seats it at its end.
    pub fn write_module_claim(
        &mut self,
        owner: InternedId,
        index: u32,
        source: ModuleSource,
        bits: u8,
        rules: &RuleSet,
    ) -> Status {
        let status = write_claim(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.ext_modules,
            self.session.binary_frame(),
            owner,
            index,
            source,
            bits,
            rules,
        );
        if !self.reveal_viewers.in_pass() {
            self.settle_module_seats(rules);
        }
        status
    }

    /// [`settle_module_seats`] on the world's owners.
    pub(crate) fn settle_module_seats(&mut self, rules: &RuleSet) {
        settle_module_seats(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            &self.ext_modules.claims,
            rules,
        )
    }
}

/// [`sync_module_seats`], then each new seat's map takes its sight
/// (`world::admit_module_seat_sight`). The object pass, whose sight walks
/// keep its viewers, runs it at its end for a claim made inside it (an
/// atomic `SetProperty` at an event's safe point).
pub(crate) fn settle_module_seats(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    session: &crate::sim::scenario_session::ScenarioSession,
    fog: &mut crate::sim::vision::FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &crate::sim::vision::RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    power_states: &mut crate::sim::power_system::PowerStates,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    claims: &DomainClaims,
    rules: &RuleSet,
) {
    for seat in sync_module_seats(houses, claims) {
        crate::sim::world::admit_module_seat_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            seat,
            rules,
        );
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    /// Players compare these bytes online, so a stacked mod's claims are in
    /// them, and a game without a stack reads as before.
    #[test]
    fn a_stacked_mods_claims_are_in_the_checksum() {
        let mut claims = DomainClaims::default();
        assert_eq!(claims.write(3, ModuleSource::Mod, 0b0001), Status::Ok);
        let bytes = |claims: &DomainClaims| claims.state_bytes().collect::<Vec<u8>>();
        let base = bytes(&claims);
        assert_eq!(claims.write(3, ModuleSource::ModLayer(1), 0b0010), Status::Ok);
        let one = bytes(&claims);
        assert_eq!(one.len(), base.len() + 2);
        assert_eq!(claims.write(3, ModuleSource::ModLayer(1), 0), Status::Ok);
        assert_eq!(bytes(&claims), base);
        assert_eq!(claims.write(3, ModuleSource::ModLayer(2), 0b0010), Status::Ok);
        assert_ne!(bytes(&claims), one);
    }
}
