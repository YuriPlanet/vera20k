//! The computer's team creation: when a house creates teams, and of which
//! TeamTypes.
//!
//! Native owner: `HouseClass`. Every frame each house's update
//! (`HouseClass::Update`, `0x004F8A00..0x004F8B08`) looks at its team timer
//! (`+0x5798`/`+0x57A0`). Once the timer has expired, a house no human
//! controls and not `MultiplayPassive=` picks TeamTypes from the AI triggers
//! (`0x006F0AB0`, [`select_team_types`]), creates a team of each
//! (`TeamTypeClass::Create_Team @ 0x006F09C0`,
//! `TeamScriptVm::construct_team`) and restarts the timer with its
//! difficulty's `[General] TeamDelays=`. A human or passive house leaves its
//! expired timer as it is. `HouseClass::SetDifficulty` seeds the timer,
//! staggered by 175 frames per house (`HouseState::set_difficulty`).
//!
//! A new team is empty and forming: the unit choosers
//! (`sim::ai_unit_choice`) build what the forming teams still need.
//!
//! Evidence: instruction reading of the update block, the selector, the
//! eligibility test `0x0041E720` and its helpers. `tools/ai_team_oracle.py`
//! executes the update block (its timer, gates and restart), the selector
//! (draws, team counts, eviction, weights and cancel pass), the eligibility
//! test's defense gate and its power and money conditions, and the Iron
//! Curtain readiness `0x0041F0D0`; `ai_team_creation_tests` replays them.
//! The other eligibility gates, which counter a condition reads and the
//! Super lookup rest on instruction reading.
//!
//! Scenario draws: `RandomRanged(1, 100)` on every pass that reaches the
//! selector, then `RandomRanged(1, total weight)` when an AI trigger
//! qualifies (no draw when the total is 1). Timer writes: the restart after
//! every such pass. Detach calls: the evicted defense team's destructor
//! (`TeamClass::~TeamClass @ 0x006E8DE0`, `TeamScriptVm::destroy_team`).
//!
//! Campaign selection reads ScenarioSession's startup difficulty, independently
//! of each House's difficulty. HouseClass::Has_Factories_For_TeamType accepts
//! each required type with an online factory, or in a campaign an existing Foot
//! that TeamTypeClass::Can_Recruit admits (the membership owner). The later
//! TeamClass recruitment, script execution and cleanup keep their existing owners.

use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::FrameEffects;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::ai_observation;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::module_claims;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::production::find_factory;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::{super_nearly_ready, super_types_with_type};
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::team_type_can_recruit;
use crate::sim::team_script_vm::{
    TeamAiTriggerDefinition, TeamAiTriggerOwner, TeamMemberTypeIdentity, TeamTypeDefinition,
    member_type_identity,
};
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::DebugTools;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::{civilian_side_house, last_civilian_side_house};
use crate::util::native_x87::MaskedX87Chop53;

/// The AI trigger weight that takes precedence (`0x006F0C72`): once one
/// qualifies, only triggers of this weight compete.
const PRIORITY_WEIGHT: i32 = 5000;

/// The team block of `HouseClass::Update` for house `owner` (see the module
/// doc).
pub(crate) fn update_team_creation(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session().binary_frame() as i32;
    let Some(house) = sim.houses().get(&owner) else {
        return;
    };
    if !house.team_creation().timer().expired(frame)
        || house.is_controlled_by_human(sim.session().rule_policy())
        || house.multiplay_passive()
    {
        return;
    }
    // VERA: a Wasm module that claimed `Forces` raises the house's forces
    // itself; the timer stays expired, as for a human house (RFC 0001 6i,
    // `sim::ext_modules::claims`).
    if module_claims(
        sim.houses(),
        sim.ext_modules(),
        owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) {
        return;
    }
    let admission = AiTriggerAdmission::resolve(sim.session(), house);
    let mut team_types = select_team_types(sim, rules, owner, admission, frame_effects);
    // A selected type may still fail its creation limit. Report only teams that exist.
    team_types.retain(|&team_type| sim.create_team(team_type, Some(owner), rules).is_some());
    let created = team_types.len();
    if let Some(house) = sim.houses().get(&owner) {
        // VERA improvement: a house that plays VERA AI restarts on VERA AI's
        // own `TeamDelays=` (docs/en/vera-ai.md).
        let delay = house.difficulty_value(house.ai_rules(rules).team_delays());
        // A commander's `TeamDelayPercent=` re-paces every round after the
        // first. Reading it here instead of caching it on the house keeps the
        // personality in rules, where every client already agrees on it, and
        // leaves `HouseTeamCreation` unchanged (no save-schema bump).
        let delay = house
            .personality()
            .and_then(|index| rules.personalities().get(index))
            .map_or(delay, |definition| {
                crate::rules::personality::scale_team_delay(delay, definition.team_delay_percent)
            });
        sim.restart_house_team_creation(owner, frame, delay);
        for team_type in team_types {
            ai_observation::record(
                owner,
                "team_creation",
                "team_created",
                Some(team_type),
                i64::from(frame),
                i64::from(delay),
                created as i64,
            );
        }
    }
}

/// The selector `0x006F0AB0` for house `owner`: the TeamTypes to create.
///
/// It always draws `RandomRanged(1, 100)`; at or below the house's
/// `RatioAITriggerTeam=` (`+0x565C`), and while its AI triggers are active
/// (`+0x1F2`), it counts the house's teams and its base-defense teams
/// (`IsBaseDefense=`):
/// - below `TotalAITeamCap=`, or with fewer defense teams than half its
///   teams, the defense teams are full when they exceed
///   `MaximumAIDefensiveTeams=`;
/// - otherwise the oldest defense team (the first of the lowest creation
///   frame) is destroyed, and the defense teams are full.
///
/// Still below the cap, every AI trigger in order that qualifies
/// ([`is_eligible`]) joins the draw with its weight (`ftol`); the first one
/// weighing 5000 restarts the list, and from then on only those of 5000
/// join. A non-zero total draws `RandomRanged(1, total)`, and the first
/// trigger whose running sum reaches it (unsigned) gives its TeamTypes, the
/// second after the first.
///
/// When one of the house's teams is still forming and is of a picked type,
/// nothing is created. Otherwise each picked TeamType is marked
/// `Autocreate=` (`+0xA9`).
fn select_team_types(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    admission: AiTriggerAdmission,
    frame_effects: &mut FrameEffects<'_>,
) -> Vec<InternedId> {
    select_team_types_with(
        sim,
        rules,
        owner,
        |sim, trigger, enemy, defense_full| {
            is_eligible(
                sim.entities(),
                sim.interner(),
                sim.type_tech_levels(),
                sim.production(),
                sim.session(),
                sim.debug_tools(),
                sim.team_script_vm().vm(),
                sim.houses(),
                sim.zone_grid(),
                sim.resolved_terrain(),
                sim.power_states(),
                sim.super_weapon_store(),
                sim.trigger_runtime(),
                sim.ext_modules(),
                rules,
                trigger,
                owner,
                enemy,
                defense_full,
                admission,
            )
        },
        |sim, low, high| sim.scenario_random_i32(low, high),
        frame_effects,
    )
}

/// [`select_team_types`] with `eligible` as the eligibility test
/// ([`is_eligible`] in play) and `draw` as `RandomRanged` on the Scenario RNG.
pub(crate) fn select_team_types_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    eligible: impl FnMut(&Simulation, &TeamAiTriggerDefinition, Option<InternedId>, bool) -> bool,
    mut draw: impl FnMut(&mut Simulation, i32, i32) -> i32,
    frame_effects: &mut FrameEffects<'_>,
) -> Vec<InternedId> {
    let Some(house) = sim.houses().get(&owner) else {
        return Vec::new();
    };
    let enemy = house.enemy_house();
    let ratio = house.team_creation().ratio();
    let triggers_active = house.ai_activation().ai_triggers_active;
    // VERA improvement: VERA AI's own caps for a house that plays it
    // (docs/en/vera-ai.md).
    let ai = house.ai_rules(rules);
    let team_cap = house.difficulty_value(ai.total_ai_team_cap());
    let max_defensive = house.difficulty_value(ai.maximum_ai_defensive_teams());
    let mut picked = Vec::new();
    let roll = draw(sim, 1, 100);
    if roll > ratio {
        ai_observation::record_transition(
            owner,
            "team_creation",
            "roll_above_ratio",
            None,
            i64::from(roll),
            i64::from(ratio),
            0,
        );
    } else if !triggers_active {
        ai_observation::record_transition(
            owner,
            "team_creation",
            "ai_triggers_inactive",
            None,
            i64::from(roll),
            i64::from(ratio),
            0,
        );
    } else {
        let (mut teams, defense_teams) = count_teams(sim.team_script_vm().vm(), owner);
        let mut defense_full = false;
        if teams < team_cap || defense_teams < teams / 2 {
            defense_full = max_defensive < defense_teams;
        } else if let Some(oldest) = oldest_defense_team(sim.team_script_vm().vm(), owner) {
            teams -= 1;
            defense_full = true;
            sim.destroy_team(oldest, rules);
            sim.apply_call_follow_ups(rules, frame_effects);
            ai_observation::record(
                owner,
                "team_creation",
                "defense_team_evicted",
                None,
                i64::from(teams),
                i64::from(defense_teams),
                i64::from(max_defensive),
            );
        }
        if teams < team_cap {
            picked = draw_ai_trigger(sim, rules, owner, enemy, defense_full, eligible, draw);
            if picked.is_empty() {
                ai_observation::record_transition(
                    owner,
                    "team_creation",
                    "no_eligible_trigger",
                    None,
                    i64::from(teams),
                    i64::from(defense_teams),
                    i64::from(team_cap),
                );
            }
        } else {
            ai_observation::record_transition(
                owner,
                "team_creation",
                "team_cap_reached",
                None,
                i64::from(teams),
                i64::from(team_cap),
                i64::from(defense_teams),
            );
        }
    }
    let vm = sim.team_script_vm().vm();
    let cancelled = vm.teams_in_order().any(|team| {
        team.owner() == owner
            && team.is_forming()
            && team
                .team_type_id()
                .is_some_and(|team_type| picked.contains(&team_type))
    });
    if cancelled {
        ai_observation::record_transition(
            owner,
            "team_creation",
            "forming_team_blocks",
            picked.first().copied(),
            picked.len() as i64,
            0,
            0,
        );
        return Vec::new();
    }
    for &team_type in &picked {
        ai_observation::record_transition(
            owner,
            "team_creation",
            "team_selected",
            Some(team_type),
            picked.len() as i64,
            0,
            0,
        );
        sim.team_script_vm_mut().vm_mut().mark_autocreate(team_type);
    }
    picked
}

/// The house's teams, and those of an `IsBaseDefense=` TeamType. The latter
/// is also the house's `+0x566C`, which the TeamClass constructor and
/// destructor keep (`0x006E8D14`, `0x006E8E58`).
fn count_teams(team_script_vm: &TeamScriptVm, owner: InternedId) -> (i32, i32) {
    let vm = team_script_vm;
    vm.teams_in_order()
        .filter(|team| team.owner() == owner)
        .fold((0, 0), |(teams, defense), team| {
            let is_defense = team
                .team_type_id()
                .and_then(|id| vm.team_type_definition(id))
                .is_some_and(|team_type| team_type.is_base_defense);
            (teams + 1, defense + i32::from(is_defense))
        })
}

/// The house's defense team of the lowest creation frame (`+0x50`, signed
/// `<` from `0x7FFFFFFF`, so the first of equals).
fn oldest_defense_team(teams: &TeamScriptVm, owner: InternedId) -> Option<u64> {
    let vm = teams;
    let mut oldest: Option<(u64, i32)> = None;
    for team in vm.teams_in_order() {
        let is_defense = team
            .team_type_id()
            .and_then(|id| vm.team_type_definition(id))
            .is_some_and(|team_type| team_type.is_base_defense);
        if team.owner() == owner
            && is_defense
            && team.created_frame() < oldest.map_or(i32::MAX, |(_, frame)| frame)
        {
            oldest = Some((team.id(), team.created_frame()));
        }
    }
    oldest.map(|(id, _)| id)
}

/// The weighted draw among the qualifying AI triggers (`0x006F0C3E..
/// 0x006F0DC2`).
///
/// Product extension: when the house carries a commander personality, that
/// personality's `TriggerDeny` entries leave the draw and its
/// `TriggerWeight.<id>=` percentages scale the surviving weights. Without one
/// — every retail rules set — `personality` is `None` and this is the native
/// draw field for field.
fn draw_ai_trigger(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    enemy: Option<InternedId>,
    defense_full: bool,
    mut eligible: impl FnMut(&Simulation, &TeamAiTriggerDefinition, Option<InternedId>, bool) -> bool,
    mut draw: impl FnMut(&mut Simulation, i32, i32) -> i32,
) -> Vec<InternedId> {
    let personality = sim
        .houses()
        .get(&owner)
        .and_then(|house| house.personality())
        .and_then(|index| rules.personalities().get(index));
    let mut entries: Vec<(Option<InternedId>, Option<InternedId>, i32)> = Vec::new();
    let mut priority = false;
    let mut total: i32 = 0;
    for (trigger, record) in sim.team_script_vm().vm().ai_triggers_in_order() {
        if !eligible(sim, trigger, enemy, defense_full) {
            continue;
        }
        // The running weight is saved state, so a damaged save can hold a
        // non-finite one; the masked load converts it as native's FLD/FISTP
        // do (to 0) instead of trusting the record() clamp alone.
        let native =
            MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f64(record.weight()));
        let weight = match personality {
            Some(personality) => {
                match personality.effective_weight(
                    sim.interner().resolve(trigger.id),
                    native,
                    PRIORITY_WEIGHT,
                ) {
                    Some(weight) => weight,
                    // A denied trigger leaves the draw entirely.
                    None => continue,
                }
            }
            None => native,
        };
        if weight == PRIORITY_WEIGHT {
            if !priority {
                priority = true;
                entries.clear();
                total = 0;
            }
        } else if priority {
            continue;
        }
        entries.push((
            trigger.primary_team_type,
            trigger.secondary_team_type,
            weight,
        ));
        total = total.wrapping_add(weight);
    }
    if total == 0 || entries.is_empty() {
        return Vec::new();
    }
    let roll = draw(sim, 1, total) as u32;
    let mut sum: u32 = 0;
    for (primary, secondary, weight) in entries {
        sum = sum.wrapping_add(weight as u32);
        if roll <= sum {
            return primary.into_iter().chain(secondary).collect();
        }
    }
    Vec::new()
}

/// `AITriggerTypeClass::Is_Eligible`-like test `0x0041E720` of `trigger`
/// for house `owner`, whose enemy (`+0x5600`) is `enemy`.
///
/// In order:
/// - a trigger without its first TeamType fails;
/// - with no enemy, or with `UseMinDefenseRule=` and fewer defense teams
///   than `MinimumAIDefensiveTeams=`, only a trigger with a base-defense
///   TeamType passes, and only while the defense teams are not full;
///   otherwise a base-defense trigger fails while they are full (original
///   RA2 needs both TeamTypes base defense, [`trigger_is_base_defense`]);
/// - a global (`AIMD.INI`) trigger fails in a map with
///   `IgnoreGlobalAITriggers=` (`Scenario+0x34B4`);
/// - a disabled trigger fails;
/// - in a multiplayer game a trigger without `IsForMultiplayer` fails;
///   difficulty flags use the house's hardest-first row there and the
///   scenario's easiest-first row in a campaign;
/// - its owner, side (1 Allied, 2 Soviet, 3 Yuri) and TechLevel (`+0xB0`)
///   must admit the house;
/// - its condition ([`condition_holds`]);
/// - each TeamType's base zones ([`zones_admit`]), factories
///   ([`factories_admit`]) and `Max=` (the house's teams of the type,
///   `0x005095D0`).
/// Ares `AITriggerTypeClass_ConditionMet_SideIndex @ 0x1002F2D0` accepts
/// every registered side: 0 is unrestricted, otherwise token-1 must equal the
/// house's side index. NPatch uses that same mapping without Ares; NPatch
/// supplies the extra Side registry. A game with neither extension keeps the
/// stock three-token domain.
fn side_admits(trigger_side: i32, house_side: i32, ares: bool, npatch: bool) -> bool {
    if ares || npatch {
        trigger_side == 0 || house_side == trigger_side - 1
    } else {
        match trigger_side {
            1 => house_side == 0,
            2 => house_side == 1,
            3 => house_side == 2,
            _ => true,
        }
    }
}

#[derive(Clone, Copy)]
struct AiTriggerAdmission {
    uses_house_team_rules: bool,
    difficulty: usize,
}

impl AiTriggerAdmission {
    fn resolve(session: &ScenarioSession, house: &HouseState) -> Self {
        let uses_house_team_rules = session.rule_policy().uses_house_team_rules();
        // AITriggerTypeClass::Is_Eligible @ 0x0041E7D7..0x0041E84A
        // selects House+184 (hardest first) or Scenario+60C (easiest first).
        let difficulty = if uses_house_team_rules {
            2 - house.difficulty().table_index()
        } else {
            session
                .campaign_house_difficulties()
                .map_or(1, |(player, _)| player.table_index())
        };
        Self {
            uses_house_team_rules,
            difficulty,
        }
    }
}

fn is_eligible(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    trigger: &TeamAiTriggerDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
    defense_full: bool,
    admission: AiTriggerAdmission,
) -> bool {
    let vm = teams;
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let team_type = |id: Option<InternedId>| id.and_then(|id| vm.team_type_definition(id));
    let primary = team_type(trigger.primary_team_type);
    let secondary = team_type(trigger.secondary_team_type);
    let Some(primary) = primary else {
        return false;
    };
    let base_defense = trigger_is_base_defense(
        primary.is_base_defense,
        secondary.map(|tt| tt.is_base_defense),
        rules.ra2(),
    );
    let (_, defense_teams) = count_teams(teams, owner);
    let defense_admits = defense_gate(
        enemy.is_some(),
        rules.general.use_min_defense_rule,
        defense_teams,
        // VERA improvement: VERA AI's own floor (docs/en/vera-ai.md).
        house.difficulty_value(house.ai_rules(rules).minimum_ai_defensive_teams()),
        base_defense,
        defense_full,
    );
    if !defense_admits {
        return false;
    }
    let global = trigger.source == TeamAiDefinitionSource::FixedAimd;
    if global && session.ignore_global_ai_triggers() {
        return false;
    }
    // VERA improvement: VERA AI's commander leads the house's army in place
    // of the global AI teams (`sim::vera_commander`).
    if global && house.plays_commander() {
        return false;
    }
    if !trigger.enabled {
        return false;
    }
    // AITriggerTypeClass::Is_Eligible @ 0x0041E7D7..0x0041E84A.
    if (admission.uses_house_team_rules && !trigger.multiplayer)
        || !trigger.difficulty_enabled[admission.difficulty]
    {
        return false;
    }
    match trigger.owner {
        None => return false,
        Some(TeamAiTriggerOwner::All) => {}
        Some(TeamAiTriggerOwner::Country(country)) => {
            let house_country = rules.country_index(interner.resolve(house.house_type_id()));
            if house_country != Some(country) {
                return false;
            }
        }
    }
    if !side_admits(
        trigger.side,
        house.side_index(),
        rules.ares_form(),
        rules.npatch(),
    ) || house.tech_level() < trigger.threshold
    {
        return false;
    }
    if !condition_holds(
        interner,
        houses,
        power_states,
        super_weapons,
        session.binary_frame(),
        rules,
        trigger,
        owner,
        enemy,
    ) {
        return false;
    }
    // AITriggerTypeClass::Is_Eligible (41EA71/41EAA4) checks the
    // creating House even in a campaign.
    let team_types = std::iter::once(primary).chain(secondary);
    team_types
        .clone()
        .all(|tt| zones_admit(houses, zone_grid, terrain, tt, owner, enemy))
        && team_types.clone().all(|tt| {
            factories_admit(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                teams,
                houses,
                triggers,
                ext_modules,
                rules,
                tt,
                owner,
                !admission.uses_house_team_rules,
            )
        })
        && team_types
            .clone()
            .all(|tt| !vm.at_max_teams(tt.id, owner, TeamLimitScope::PerHouse))
}

/// Whether the eligibility test counts a trigger as base defense from its
/// TeamTypes' `IsBaseDefense=`: either one in gamemd (`0x0041E720`); in
/// original RA2 the first, and the second when it has one (game.exe
/// `Is_Eligible @ 0x0041C990..0x0041C9C4`).
pub(crate) fn trigger_is_base_defense(primary: bool, secondary: Option<bool>, ra2: bool) -> bool {
    if ra2 {
        primary && secondary.unwrap_or(true)
    } else {
        primary || secondary == Some(true)
    }
}

/// The eligibility test's defense gate (`0x0041E740..0x0041E7AD`): with no
/// enemy, or with `UseMinDefenseRule=` and fewer defense teams (`+0x566C`)
/// than `MinimumAIDefensiveTeams=`, only a base-defense trigger passes, and
/// only while the defense teams are not full; otherwise a base-defense
/// trigger fails while they are full.
pub(crate) fn defense_gate(
    has_enemy: bool,
    use_min_defense_rule: bool,
    defense_teams: i32,
    min_defensive: i32,
    base_defense: bool,
    defense_full: bool,
) -> bool {
    let needs_defense = !has_enemy || (use_min_defense_rule && defense_teams < min_defensive);
    if needs_defense {
        base_defense && !defense_full
    } else {
        !(base_defense && defense_full)
    }
}

/// The trigger's condition (`+0x98`, switch `0x0041E908`). With no enemy,
/// only -1 (always) and 1 (the house owns) are asked; otherwise:
/// - -1: always;
/// - 0: the enemy owns ([`owned_count_holds`], `0x0041EAF0`);
/// - 1: the house owns (`0x0041EE90`);
/// - 2: the enemy's power output less its drain (IHouse `+0x20`, `+0x24`)
///   is below 100; 3: below 0;
/// - 4: the enemy's available money compares (`0x0041F230`);
/// - 5: the house's Iron Curtain is nearly ready (`0x0041F0D0`); 6: its
///   Chronosphere (`0x0041F180`), see [`super_weapon_nearly_ready`];
/// - 7: the first house of the Civilian side owns (`0x0041EC90`); game.exe's
///   (`0x0041CEF0`) asks the last ([`last_civilian_side_house`]);
/// - any other fails.
fn condition_holds(
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    trigger: &TeamAiTriggerDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
) -> bool {
    let Some(enemy) = enemy else {
        return match trigger.condition {
            -1 => true,
            1 => owned_count_holds(interner, rules, houses, trigger, owner),
            _ => false,
        };
    };
    let power = || {
        power_states
            .get(&enemy)
            .map_or((0, 0), |power| (power.total_output(), power.total_drain()))
    };
    match trigger.condition {
        -1 => true,
        0 => owned_count_holds(interner, rules, houses, trigger, enemy),
        1 => owned_count_holds(interner, rules, houses, trigger, owner),
        2 | 3 => {
            let (output, drain) = power();
            power_condition_holds(trigger.condition, output, drain)
        }
        4 => compare(
            &trigger.comparison_mask,
            crate::sim::credit_income::available_money(houses, enemy),
        ),
        5 => super_weapon_nearly_ready(
            interner,
            super_weapons,
            binary_frame,
            rules,
            owner,
            SuperWeaponKind::IronCurtain,
        ),
        6 => super_weapon_nearly_ready(
            interner,
            super_weapons,
            binary_frame,
            rules,
            owner,
            SuperWeaponKind::ChronoSphere,
        ),
        7 => if rules.ra2() {
            last_civilian_side_house(interner, houses, rules)
        } else {
            civilian_side_house(interner, houses, rules)
        }
        .is_some_and(|house| owned_count_holds(interner, rules, houses, trigger, house)),
        _ => false,
    }
}

/// Conditions 2 and 3 (`0x0041E92B..0x0041E999`): the enemy's power output
/// less its drain (IHouse `+0x20` less `+0x24`, a wrapping `SUB`, then
/// `FILD`) is below 100.0 (2) or 0.0 (3).
pub(crate) fn power_condition_holds(condition: i32, output: i32, drain: i32) -> bool {
    let surplus = output.wrapping_sub(drain);
    if condition == 2 {
        surplus < 100
    } else {
        surplus < 0
    }
}

/// A condition's comparison (`+0xE8`, the second word of `mask`) of `value`
/// with its amount (`+0xE4`, the first): 0 `<`, 1 `<=`, 2 `==`, 3 `>=`,
/// 4 `>`, 5 `!=`; any other fails.
pub(crate) fn compare(mask: &[u8; 32], value: i32) -> bool {
    let word = |at: usize| i32::from_le_bytes(mask[at..at + 4].try_into().expect("four bytes"));
    let amount = word(0);
    match word(4) {
        0 => value < amount,
        1 => value <= amount,
        2 => value == amount,
        3 => value >= amount,
        4 => value > amount,
        5 => value != amount,
        _ => false,
    }
}

/// Whether `house`'s count of the trigger's type (`+0xD8`) on the map
/// (`HouseTracking::active_count`: `+0x5564`, `+0x5578`, `+0x558C`,
/// `+0x5550` by class) compares; a trigger without a type counts 0.
fn owned_count_holds(
    interner: &StringInterner,
    rules: &RuleSet,
    houses: &Houses,
    trigger: &TeamAiTriggerDefinition,
    house: InternedId,
) -> bool {
    let count = match (trigger.object_type, houses.get(&house)) {
        (Some(TeamMemberTypeIdentity { category, id }), Some(state)) => {
            let category = EntityCategory::from(category);
            let mut count = state.tracking().active_count(category, id);
            if rules.phobos()
                && category == EntityCategory::Structure
                && interner.object_type(id, rules).is_some_and(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                        && object.legal_target
                })
            {
                count = count.saturating_add(state.phobos_limbo_building_count(id));
            }
            count
        }
        _ => 0,
    };
    compare(&trigger.comparison_mask, count)
}

/// `0x0041F0D0` (Iron Curtain) and `0x0041F180` (Chronosphere): the house's
/// first super weapon of `kind`, in `[SuperWeaponTypes]` order, is
/// [`super_nearly_ready`].
fn super_weapon_nearly_ready(
    interner: &StringInterner,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    kind: SuperWeaponKind,
) -> bool {
    super_types_with_type(rules, kind.native_index())
        .next()
        .is_some_and(|type_name| {
            super_nearly_ready(
                interner,
                super_weapons,
                binary_frame,
                rules,
                owner,
                type_name,
            )
        })
}

/// `0x0041FEE0` for TeamType `team_type`: with `+0xF0` and an enemy, the
/// house's and the enemy's base cells (`HouseClass+0x5494`, else `+0x5490`,
/// `0x0050DEF0`) share a zone under the TeamType's movement zone (`+0xEC`);
/// with `+0xF1` they must not, but must share one as Amphibious.
fn zones_admit(
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    team_type: &TeamTypeDefinition,
    owner: InternedId,
    enemy: Option<InternedId>,
) -> bool {
    let Some(enemy) = enemy else {
        return true;
    };
    if !team_type.base_zone_relation_enforced {
        return true;
    }
    let base_cell = |house: InternedId| {
        let (x, y) = houses
            .get(&house)
            .map_or((0, 0), |house| house.base_origin());
        (i32::from(x), i32::from(y))
    };
    let (own, theirs) = (base_cell(owner), base_cell(enemy));
    let zone = |cell: (i32, i32), movement_zone: MovementZone| {
        zone_grid
            .zip(resolved_terrain)
            .and_then(|(zones, terrain)| {
                zones.get_zone_id_native(
                    terrain,
                    (cell.0 as u16, cell.1 as u16),
                    movement_zone,
                    false,
                )
            })
    };
    let movement_zone = team_type.combined_movement_zone;
    let same_zone = zone(own, movement_zone) == zone(theirs, movement_zone);
    if !team_type.transport_crossing_required {
        return same_zone;
    }
    !same_zone && zone(own, MovementZone::Amphibious) == zone(theirs, MovementZone::Amphibious)
}

/// gamemd.exe, `HouseClass::Has_Factories_For_TeamType @ 0x00509610`:
/// every TaskForce entry needs an online factory (`FindFactory(1, 1, 0,
/// house)`, without CanBuild), or in a campaign an owned Foot of that type
/// admitted by `TeamTypeClass::Can_Recruit`. The reverse Foot-array scan
/// (`0x00509671..0x005096B9`) asks only whether one exists, not its count.
/// A TeamType without a TaskForce fails; an empty TaskForce passes.
fn factories_admit(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    teams: &TeamScriptVm,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    team_type: &TeamTypeDefinition,
    owner: InternedId,
    allow_recruits_without_factory: bool,
) -> bool {
    let Some(task_force) = teams.task_force_of(team_type.id) else {
        return false;
    };
    task_force.entries.iter().all(|entry| {
        let object = rules.object_in_category(
            entry.member_type.category,
            interner.resolve(entry.member_type.id),
        );
        // Ares 3.0 HouseClass_CanInstantiateTeam 100240D0 (hook 0x0050965E)
        // fails an entry without a type (0x005096F1).
        let ares = rules.ares_form();
        if ares && object.is_none() {
            return false;
        }
        let factory = object.is_some_and(|obj| {
            find_factory(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                houses,
                triggers,
                ext_modules,
                rules,
                owner,
                obj,
                true,
                true,
                false,
            )
            .is_some()
        });
        // The same hook admits a factory's entry only while the type's
        // `BuildLimit=` leaves room for the entry's whole count, unless the
        // house's difficulty has `[GlobalControls] AllowBypassBuildLimit`;
        // otherwise the entry takes the no-factory path (0x00509671).
        let factory = factory
            && (!ares
                || object.is_some_and(|obj| {
                    houses.get(&owner).is_some_and(|house| {
                        !house.uses_player_economy_or_combat_rules(session.rule_policy())
                            && rules.ares_ai_bypasses_build_limit(house.difficulty().table_index())
                    }) || crate::sim::production::ares_build_limit_remaining(
                        entities, interner, houses, rules, owner, obj,
                    ) >= entry.count
                }));
        if factory {
            return true;
        }
        if !allow_recruits_without_factory {
            return false;
        }
        entities
            .values()
            .rev()
            .filter(|entity| entity.category().is_foot())
            .any(|foot| {
                foot.owner() == owner
                    && teams
                        .definitions()
                        .accepts(member_type_identity(foot), entry.member_type)
                    && team_type_can_recruit(
                        entities,
                        interner,
                        teams,
                        team_type.id,
                        foot.stable_id(),
                        owner,
                        rules,
                    )
            })
    })
}

#[cfg(all(test, tests_sim_teams))]
#[path = "ai_team_creation_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, tests_sim_teams))]
#[path = "ai_team_creation_campaign_tests.rs"]
mod campaign_tests;
