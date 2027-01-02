//! A computer house's superweapon use: `HouseClass::AI_TryFireSW @
//! 0x005098F0`, which AI_Building_Strategy runs (`sim::house_strategy`), and
//! the target pickers of its arms.
//!
//! AI_TryFireSW skips a human-controlled house (`+0x1EC`, in game mode 0 also
//! PlayerControl `+0x1ED`), then walks the house's Supers (`+0x254`: one per
//! `[SuperWeaponTypes]` entry in list order, built by the House constructor
//! `0x004F620E..0x004F6290`) and takes, for each charged one (`+0x6F`), the
//! arm of its `Type=` (jump table `0x00509AE8`, [`AiFireArm`]). An arm that
//! finds a cell calls Fire_SW (`0x004FAE50`) with the Super's vector index
//! (its FindIndex, vt+0x10), the type's `[SuperWeaponTypes]` index, so a
//! later Super sees what an earlier launch changed.
//!
//! Evidence: `tools/superweapon_oracle.py` sections `ai_try_fire`,
//! `ai_best_rally_target`, `ai_ground_rally_point`, `ai_genetic_mutator` and
//! `ai_psydom` execute the original code; `ai_fire_tests.rs` replays them.
//!
//! The second preferred defensive cell (`+0x54F8`) keeps its constructor
//! value, as in gamemd: its setter House50DA40 has no call, jump or stored
//! pointer, and the only other writers are the constructor (`0x004F5A9D`) and
//! TAction141's clear (`0x0050DA6B`). The ForceShield arm (`0x00509A4B`) and
//! Ares's IsTargetConstraintsEligible10032110 therefore see an unset cell.
//! TAction35's type54EC and TAction135/136's cell54F0 are retained by
//! HouseState and consumed here; a nonzero cell54F0 bypasses the
//! MultiMissile/Storm/GroundRally pickers and suppresses Genetic/Dominator.
//! TAction140/141 set/clear the separate timed defensive alert54F4/54FC
//! through that same HouseState owner.
//!
//! RESIDUALS:
//! - A difficulty past a short `AIIonCannon*Value=` list reads 0
//!   ([`HouseState::difficulty_value`]); native reads past the vector (a null
//!   one for the three keys retail comments out, which no retail building
//!   reaches).

#[cfg(all(test, tests_sim_superweapon))]
#[path = "ai_fire_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::capture_manager::can_be_perma_mind_controlled;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::module_claims;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::building_operational_state;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_display_layer;
use crate::sim::world::greatest_threat_represented;
use crate::sim::world::house_random_cell_in_zone;
use crate::util::lepton::lepton_to_cell_packed;

/// The empty cell `0x00A8EF98`, every picker's "no target".
const NO_CELL: (i16, i16) = (0, 0);

/// AI_Fire_GenMutator walks the cell-offset table (`0x00ABD490`, filled by
/// the startup initializer `0x00561910`) through the radius-1 band's count
/// (`0x007ED3D4`, 9) inclusive: the cell, its eight neighbours, and
/// `(-1, -2)` (`0x00509FEB..0x0050A0BD`).
const GENETIC_MUTATOR_SPREAD_BAND: usize = 1;

/// AI_Fire_PsyDom walks the same table through the radius-3 band's count
/// (`0x007ED3DC`, 37) inclusive: 38 cells around each Foot
/// (`0x0050A1E1..0x0050A2B3`), whatever `DominatorCaptureRange=` says.
const PSYCHIC_DOMINATOR_SPREAD_BAND: usize = 3;

/// The arm AI_TryFireSW's jump table (`0x00509AE8`) takes for a `Type=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AiFireArm {
    /// `0x00509968`: [`rally_target`].
    MultiMissile,
    /// `0x00509A0A`, `AI_Fire_LightningStorm @ 0x00509E00`: the MultiMissile
    /// arm behind the raging-storm gate (`0x0053A100`).
    LightningStorm,
    /// `0x00509A31`: [`ground_rally_point`].
    GroundRallyPoint,
    /// `0x00509A17`: [`psychic_dominator_target`].
    PsychicDominator,
    /// `0x00509A24`: [`genetic_mutator_target`].
    GeneticMutator,
    /// `0x00509A3E`: [`force_shield_target`].
    ForceShield,
    /// VERA's Tiberian Sun Ion Cannon: Firestorm 2.0's House AI Super loop
    /// (`0x4C9E20`) case 3, [`ion_cannon_target`].
    IonCannon,
    /// `0x00509AD2`: Iron Curtain and the Chronosphere pair are left to team
    /// scripts.
    None,
}

impl AiFireArm {
    /// `ares` is [`RuleSet::ares`]: when Ares plays, UnitDelivery takes the
    /// GroundRallyPoint arm; otherwise it has no arm. game.exe's switch
    /// (`AI_TryFireSW @ 0x004F3910`, RA2 Mode: `ra2`) has only the
    /// MultiMissile, LightningStorm and two ParaDrop arms; VERA's Tiberian
    /// Sun Ion Cannon, a type neither original has, keeps its arm.
    const fn of(kind: SuperWeaponKind, ares: bool, ra2: bool) -> Self {
        if ra2 {
            return match kind {
                SuperWeaponKind::MultiMissile => Self::MultiMissile,
                SuperWeaponKind::LightningStorm => Self::LightningStorm,
                SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop => Self::GroundRallyPoint,
                SuperWeaponKind::IonCannon => Self::IonCannon,
                _ => Self::None,
            };
        }
        match kind {
            SuperWeaponKind::MultiMissile => Self::MultiMissile,
            SuperWeaponKind::LightningStorm => Self::LightningStorm,
            SuperWeaponKind::ParaDrop
            | SuperWeaponKind::AmerParaDrop
            | SuperWeaponKind::SpyPlane
            | SuperWeaponKind::PsychicReveal => Self::GroundRallyPoint,
            SuperWeaponKind::UnitDelivery => {
                if ares {
                    Self::GroundRallyPoint
                } else {
                    Self::None
                }
            }
            SuperWeaponKind::PsychicDominator => Self::PsychicDominator,
            SuperWeaponKind::GeneticConverter => Self::GeneticMutator,
            SuperWeaponKind::ForceShield => Self::ForceShield,
            SuperWeaponKind::IonCannon => Self::IonCannon,
            SuperWeaponKind::GenericWarhead => Self::None,
            SuperWeaponKind::IronCurtain
            | SuperWeaponKind::ChronoSphere
            | SuperWeaponKind::ChronoWarp
            | SuperWeaponKind::NoEffect
            | SuperWeaponKind::HunterSeeker
            | SuperWeaponKind::Protect
            | SuperWeaponKind::Battery
            | SuperWeaponKind::SonarPulse
            | SuperWeaponKind::EMPulse
            | SuperWeaponKind::Firestorm
            | SuperWeaponKind::DropPod
            | SuperWeaponKind::PsychicGas => Self::None,
        }
    }
}

/// What [`try_fire`] did, and each Fire_SW, in the oracle's terms
/// (observation only).
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AiFireEvent {
    /// AI_TryFireSW ran (the Strategy replay's gate).
    TryFire,
    /// AI_FindBestRallyTarget ran.
    BestRallyTarget,
    /// A Super of this type took the GroundRallyPoint, PsychicDominator or
    /// GeneticMutator arm, a tail call that fires on its own.
    TailArm(AiFireArm, InternedId),
    /// Fire_SW ([`Simulation::fire_super_weapon`], from any caller) for a
    /// Super of this type at this cell.
    Fire(InternedId, (u16, u16)),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Observation only: what [`try_fire`] and Fire_SW did on this thread
    /// while a test holds `Some`.
    pub(crate) static AI_FIRE_LOG: std::cell::RefCell<Option<Vec<AiFireEvent>>> =
        const { std::cell::RefCell::new(None) };
}

/// Each Fire_SW on this thread while `run` ran, in order: the Super's type
/// and its target cell.
#[cfg(any(test, feature = "test-support"))]
pub fn ai_fires_during_for_test<R>(run: impl FnOnce() -> R) -> Vec<(InternedId, (u16, u16))> {
    AI_FIRE_LOG.set(Some(Vec::new()));
    let _ = run();
    AI_FIRE_LOG
        .take()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|event| match event {
            AiFireEvent::Fire(id, cell) => Some((id, cell)),
            _ => None,
        })
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn observe(event: AiFireEvent) {
    AI_FIRE_LOG.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(event);
        }
    });
}

/// `HouseClass::AI_TryFireSW @ 0x005098F0` for `owner`: see the module doc.
pub(crate) fn try_fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    #[cfg(any(test, feature = "test-support"))]
    observe(AiFireEvent::TryFire);
    let ares = rules.ares_form();
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let human = house.is_controlled_by_human(sim.session.rule_policy());
    if !ares && human {
        return;
    }
    // VERA: a Wasm module that claimed `SuperWeapons` chooses and fires
    // them by order (RFC 0001 6i, `sim::ext_modules::claims`).
    if module_claims(
        &sim.houses,
        &sim.ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
    ) {
        return;
    }
    let mut held_converter = false;
    for name in &rules.super_weapon_order {
        let Some(sw) = rules.super_weapon(name) else {
            continue;
        };
        let Some(sw_type_id) = sim.interner.get(name) else {
            continue;
        };
        if ares
            && human
            && rules
                .super_weapon_target_policy(name)
                .is_none_or(|policy| !policy.auto_fire())
        {
            continue;
        }
        if !super::is_charged(&sim.super_weapons, owner, sw_type_id) {
            continue;
        }
        // Team commanders issue player launch orders after comparing the
        // two weapons. Do not spend the charge here first.
        if matches!(sw.kind, SuperWeaponKind::MultiMissile | SuperWeaponKind::LightningStorm)
            && !sw.use_charge_drain
            && !crate::sim::commander_bridge::strike_partners(sim,rules,owner).is_empty()
        {
            continue;
        }
        // The commander takes the first usable charged converter in rules
        // order. Other converters can still target enemies during assembly.
        if sw.kind == SuperWeaponKind::GeneticConverter
            && sim.houses.get(&owner).is_some_and(|h| h.plays_commander())
        {
            use crate::sim::commander_state::{MUTATION_TIMEOUT, STAGE_MUTATION};
            let instance = &sim.super_weapons[&owner][&sw_type_id];
            let gathering = !held_converter
                && !sw.use_charge_drain
                && instance.is_active()
                && !instance.is_suspended()
                && sim.houses[&owner].vera_commander().is_some_and(|c| {
                    c.army.orders.values().any(|o| {
                        o.kind == STAGE_MUTATION
                            && sim.session.battle_frame().saturating_sub(o.frame) < MUTATION_TIMEOUT
                    })
                });
            // Playback still consumes every hold in older recordings.
            if sim.computer_inputs.hold_converter(owner, sw_type_id, gathering) {
                held_converter = true;
                continue;
            }
        }
        // VERA AI drops its paratroopers itself, where it sees fit, before
        // any target search draws on the RNG (`ParaDrops=`,
        // `vera_commander::paradrop`).
        if crate::sim::commander_bridge::commander_takes_paradrop(rules, name)
            && crate::sim::commander_bridge::commander_drops_paradrops(
                &sim.houses,
                &sim.ext_modules,
                rules,
                owner,
            )
        {
            continue;
        }
        // Reject extension-gated types before target search can consume RNG.
        if (ares || cfg!(feature = "phobos"))
            && !super::super_weapon_available(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                &sim.super_weapons,
                rules,
                owner,
                &sw.id,
            )
        {
            continue;
        }
        if ares
            && sw.kind == SuperWeaponKind::UnitDelivery
            && !super::unit_delivery::configured(&sim.interner, &sim.houses, rules, owner, sw)
        {
            continue;
        }
        // Do not spend targeting RNG or attempt an unaffordable paid launch.
        // The Fire_SW transaction checks the current wallet again.
        if ares
            && (!super::money::configuration_supported(sw)
                || !super::money::can_afford(&sim.houses, owner, sw))
        {
            continue;
        }
        if ares && rules.super_weapon_target_policy(name).is_some() {
            // House AI hook10038E10 also excludes drain state2.
            if sim.super_weapons[&owner][&sw_type_id].charge_drain_state() != 2 {
                fire_extension_automatic(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    None,
                    registry,
                    frame_effects,
                    false,
                );
            }
            continue;
        }
        let arm = AiFireArm::of(sw.kind, ares, rules.ra2());
        #[cfg(any(test, feature = "test-support"))]
        if matches!(
            arm,
            AiFireArm::GroundRallyPoint | AiFireArm::PsychicDominator | AiFireArm::GeneticMutator
        ) {
            observe(AiFireEvent::TailArm(arm, sw_type_id));
        }
        let cell = match arm {
            AiFireArm::MultiMissile => rally_target(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.bombs,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.production,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                owner,
                registry,
            ),
            // `LightningStorm::IsActive @ 0x0053A100`: no storm rages (a
            // countdown still picks a target, and ClickFire refuses the
            // launch); under VERA's `LightningStormMaxConcurrent=`, fewer than
            // that many.
            AiFireArm::LightningStorm
                if sim.lightning_storm.count_raging()
                    < rules.general.lightning_storm_max_concurrent =>
            {
                rally_target(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.bombs,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &*sim.team_script_vm,
                    &sim.houses,
                    sim.map.zone_grid.as_ref(),
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    &sim.power_states,
                    rules,
                    owner,
                    registry,
                )
            }
            AiFireArm::GroundRallyPoint => ground_rally_point(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.bombs,
                &sim.interner,
                &sim.type_tech_levels,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &*sim.team_script_vm,
                &sim.houses,
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                owner,
                registry,
            ),
            AiFireArm::PsychicDominator => psychic_dominator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.psychic_dominator,
                sim.session.binary_frame(),
                rules,
                owner,
            ),
            AiFireArm::GeneticMutator => genetic_mutator_target(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                rules,
                owner,
            ),
            AiFireArm::ForceShield => sim.houses.get(&owner).and_then(|house| {
                force_shield_target(house, rules, sim.session.binary_frame() as i32)
            }),
            AiFireArm::IonCannon => ion_cannon_target(
                sim.playfield_bounds(),
                &sim.substrate.entities,
                &sim.interner,
                &sim.production,
                &mut sim.scenario_rng,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                rules,
                owner,
            ),
            AiFireArm::LightningStorm | AiFireArm::None => None,
        };
        let cell = if sw.use_charge_drain {cell} else {
            strike_value_target(sim, rules, owner, arm, cell).or(cell)
        };
        if let Some(cell) = cell {
            sim.fire_super_weapon(
                rules,
                owner,
                sw_type_id,
                cell,
                registry,
                frame_effects,
                true,
            );
        }
    }
}

/// `IsTargetConstraintsEligible`10032110 for `owner`, with the manual return
/// of a SPECIAL_PLACE launch, through the one [`TargetConstraints`] owner.
///
/// [`TargetConstraints`]: crate::rules::superweapon_targeting::TargetConstraints
fn extension_constraints(
    houses: &crate::sim::houses::Houses,
    power_states: &PowerStates,
    lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    binary_frame: u32,
    owner: InternedId,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    manual: bool,
    lightning_capacity: i32,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    let constraints = policy.constraints();
    let observations = house.target_constraints_observations();
    if manual {
        return constraints.allows_manual_fire(observations);
    }
    let power = power_states.get(&owner);
    constraints.allows_automatic_fire(
        observations,
        crate::rules::superweapon_targeting::AutomaticConstraintObservations {
            // The native IsActive byte (`0x0053A100`); under VERA's
            // `LightningStormMaxConcurrent=`, that many storms rage.
            lightning_storm_active: lightning_storm.count_raging() >= lightning_capacity,
            dominator_active: super::psychic_dominator::active(psychic_dominator),
            last_building_attack_frame: house.strategy_emergency().last_building_attack_frame(),
            frame: binary_frame as i32,
            power_output: power.map_or(0, |power| power.total_output()),
            power_drain: power.map_or(0, |power| power.total_drain()),
        },
    )
}

/// Sidebar select hook10034DA0: base CanFire, which `SW.AutoFire` without
/// `SW.ManualFire` skips, refuses with `EVA.Impatient`; then the wallet,
/// then the UseAI constraint warning; an AutoFire-only or a draining
/// `SW.Unstoppable` type is then refused silently. The constraint result is
/// the view's `constraints_blocked`. The AutoFire-only refusal applies to the
/// extension types whose automatic launch VERA ports.
pub(super) fn manual_cameo_refusal(
    rules: &RuleSet,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    native_can_fire: bool,
    can_afford: bool,
    constraints_blocked: bool,
    unstoppable: bool,
) -> Option<super::AresCameoRefusal> {
    use super::AresCameoRefusal as R;
    let manual_disabled = manual_fire_disabled(rules, sw);
    if !native_can_fire && !manual_disabled {
        Some(R::NotReady)
    } else if !can_afford {
        Some(R::InsufficientFunds)
    } else if constraints_blocked {
        Some(R::CannotFire)
    } else if manual_disabled {
        Some(R::ManualFireDisabled)
    } else {
        unstoppable.then_some(R::Unstoppable)
    }
}

pub(super) fn manual_fire_disabled(
    rules: &RuleSet,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
) -> bool {
    rules
        .super_weapon_target_policy(&sw.id)
        .is_some_and(|policy| policy.auto_fire() && !policy.manual_fire())
}

/// Shared automatic launch100382D0 for House AI and SPECIAL_PLACE. Target
/// selection owns any RNG; Fire_SW remains the one charge/effect transaction.
pub(super) fn fire_extension_automatic(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_id: InternedId,
    preferred_building: Option<u64>,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    manual: bool,
) -> bool {
    let Some(sw) = rules.super_weapon(sim.interner.resolve(sw_id)) else {
        return false;
    };
    let Some(policy) = rules.super_weapon_target_policy(&sw.id) else {
        return false;
    };
    // Keep the sidebar's manual constraints, but a stop needs no new
    // target search or funds. House AI never schedules a periodic stop.
    if sim
        .super_weapons
        .get(&owner)
        .and_then(|supers| supers.get(&sw_id))
        .is_some_and(|inst| inst.draining_paid_battery(sw))
    {
        if manual
            && !sim.houses.get(&owner).is_some_and(|house| {
                policy
                    .constraints()
                    .allows_manual_fire(house.target_constraints_observations())
            })
        {
            return false;
        }
        return sim.fire_super_weapon_selected(
            rules,
            owner,
            sw_id,
            preferred_building,
            (0, 0),
            registry,
            effects,
            super::SuperWeaponTargetSource::SelectedAutomatic,
            None,
        );
    }
    if !super::money::can_afford(&sim.houses, owner, sw) {
        return false;
    }
    if !super::super_weapon_available(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        &sim.super_weapons,
        rules,
        owner,
        &sw.id,
    ) {
        return false;
    }
    if !extension_constraints(
        &sim.houses,
        &sim.power_states,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        sim.session.binary_frame(),
        owner,
        policy,
        manual,
        rules.general.lightning_storm_max_concurrent,
    ) {
        return false;
    }
    let Some(cell) = extension_target(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.bombs,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.super_weapons,
        rules,
        owner,
        sw,
        policy,
        registry,
    ) else {
        return false;
    };
    let _ = sim.fire_super_weapon_selected(
        rules,
        owner,
        sw_id,
        preferred_building,
        cell,
        registry,
        effects,
        super::SuperWeaponTargetSource::SelectedAutomatic,
        None,
    );
    // AutoFire10038373..10038386 returns Fire_SW's AL via bridge100385A0.
    // Native Fire_SW4FAE50 returns1 even when ClickFire declines; the Rust
    // launch path above reports whether it called Launch. A selected
    // but now-unready event is handled, not a CannotFire selector refusal.
    true
}

fn extension_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    use crate::rules::superweapon_targeting::{AiTargetPreference as P, AiTargetingMode as M};
    // PickTarget10038640 prefers these cells without a CanFireAt call. It
    // constructs the same ephemeral data even when a preference wins.
    let data = super::targeting::prepare(
        &substrate.entities,
        interner,
        session,
        alliances,
        houses,
        terrain,
        power_states,
        super_weapons,
        rules,
        owner,
        sw,
    );
    let house = houses.get(&owner)?;
    if policy.preference() == P::Offensive && house.preferred_super_weapon_target() != (0, 0) {
        return Some(house.preferred_super_weapon_target());
    }
    // Defensive preference reads +54F8, which gamemd never sets (0x0050DA40).
    let kind = house.preferred_super_weapon_target_kind();
    match policy.mode() {
        M::None | M::IronCurtain => None,
        M::NoTarget | M::HunterSeeker | M::Attack | M::LowPower | M::LowPowerAttack => Some((0, 0)),
        M::PsychicDominator => ares_spread_target(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            terrain_objects,
            fog,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            owner,
            sw,
            policy,
            &data,
            false,
        ),
        M::GeneticMutator => ares_spread_target(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            terrain_objects,
            fog,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            owner,
            sw,
            policy,
            &data,
            true,
        ),
        M::Offensive => offensive_target(
            playfield_bounds,
            &substrate.occupancy,
            &substrate.entities,
            interner,
            production,
            &mut *rng,
            fog,
            alliances,
            houses,
            terrain,
            rules,
            owner,
            sw,
            policy,
            &data,
        ),
        M::Nuke | M::LightningStorm => {
            //100386CE: type1 uses the shared rating selector. Team quarry
            // results bypass CanFireAt, like the preferred-cell path.
            if kind == 1 {
                offensive_target(
                    playfield_bounds,
                    &substrate.occupancy,
                    &substrate.entities,
                    interner,
                    production,
                    &mut *rng,
                    fog,
                    alliances,
                    houses,
                    terrain,
                    rules,
                    owner,
                    sw,
                    policy,
                    &data,
                )
            } else {
                let cell = find_team_target(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    bombs,
                    interner,
                    type_tech_levels,
                    terrain_objects,
                    session,
                    rng,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    zone_grid,
                    path_grid,
                    terrain,
                    overlays,
                    power_states,
                    rules,
                    owner,
                    kind,
                    registry,
                );
                (cell != NO_CELL).then_some((cell.0 as u16, cell.1 as u16))
            }
        }
        M::ParaDrop => {
            let cell = ground_rally_point(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                bombs,
                interner,
                type_tech_levels,
                terrain_objects,
                session,
                rng,
                fog,
                alliances,
                active_wave_links,
                teams,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                power_states,
                rules,
                owner,
                registry,
            )?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }
        M::ForceShield => {
            let cell =
                force_shield_target(houses.get(&owner)?, rules, session.binary_frame() as i32)?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }
        // PickTarget10038640's case 0x13 (Ares `Mode::DropPod`): a Scenario
        // RandomRanged(1, 4) zone, House501AC0's random cell in it, and the
        // nearby Foot cell there (FNPC 0x56DC20: no zone, Normal, 1x1,
        // bridges allowed, no target). The empty cell or a refused CanFireAt
        // (vt+4, not manual) is no target.
        M::DropPod => {
            let zone = rng.next_range_i32_inclusive(1, 4);
            let seed = house_random_cell_in_zone(
                playfield_bounds,
                playfield_size_height,
                &mut *rng,
                houses,
                terrain,
                owner,
                zone,
                rules.ra2(),
            )?;
            let cell = nearby_passable_cell(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                terrain_objects,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                session.binary_frame(),
                seed,
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: SpeedType::Foot,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
            .filter(|&cell| cell != (0, 0))?;
            super::targeting::check_with_data(
                &substrate.occupancy,
                &substrate.entities,
                interner,
                fog,
                alliances,
                terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                &data,
            )
            .is_ok()
            .then_some(cell)
        }
        // PickTarget10038640's case 10 (100389C9..10038AEC): the first of
        // the House's buildings (+0x6C, in order) that has the type
        // (HasSuperWeapon 10011E60, upgrades too) and is operational
        // (vt+0x350, Building4555D0) whose own cell CanFireAt (vt+4, not
        // manual) admits; the cell of its GetCoords.
        M::SelfTarget => houses
            .get(&owner)?
            .base_projection()
            .buildings()
            .iter()
            .find_map(|&id| {
                let (building, building_status) = substrate.entities.get_with_status(id)?;
                if !super::building_has_super_weapon(
                    &substrate.entities,
                    interner,
                    session,
                    houses,
                    super_weapons,
                    rules,
                    building,
                    &sw.id,
                ) || building_operational_state(
                    &substrate.entities,
                    interner,
                    power_states,
                    session.binary_frame(),
                    id,
                    rules,
                ) != Some(true)
                {
                    return None;
                }
                let coord = crate::sim::movement::ground_pose::object_get_coords(
                    building,
                    building_status.on_bridge(),
                    terrain,
                );
                let cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
                super::targeting::check_with_data(
                    &substrate.occupancy,
                    &substrate.entities,
                    interner,
                    fog,
                    alliances,
                    terrain,
                    rules,
                    owner,
                    sw,
                    cell,
                    true,
                    &data,
                )
                .is_ok()
                .then_some(cell)
            }),
        // These distinct3.0 selectors are still pending native ports. Do not
        // silently replace a parsed mode with Offensive or another behavior.
        M::Stealth | M::Base | M::MultiMissile | M::EnemyBase | M::LightningRandom => None,
    }
}

/// GetPotentialAITargets100328D0 chooses native registries from the effective
/// automatic target mask. All arrays retain construction/removal order.
fn potential_targets(
    entity_store: &EntityStore,
    mask: crate::rules::superweapon_targeting::TargetMask,
) -> impl Iterator<Item = &GameEntity> {
    use crate::rules::superweapon_targeting::TargetMask as T;
    let buildings = mask.intersects(T::BUILDING);
    let infantry = mask.intersects(T::INFANTRY);
    let units = mask.intersects(T::UNIT);
    entity_store.values_filtered(move |category| match (buildings, infantry, units) {
        (true, false, false) => category.is_structure(),
        (false, true, false) => category.is_infantry(),
        (false, _, true) => category.is_foot(),
        _ => true,
    })
}

/// The MultiMissile arm (`0x00509968..0x005099E6`), also
/// AI_Fire_LightningStorm's body: with an enemy (`+0x5600`), the preferred
/// cell, else for preferred type 1 [`find_best_rally_target`]; the empty cell
/// fires nothing.
fn rally_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    let house = houses.get(&owner)?;
    let enemy = house.enemy_house()?;
    let preferred = house.preferred_super_weapon_target();
    let kind = house.preferred_super_weapon_target_kind();
    //509968..5099E6 /509E00: the enemy gate precedes this preference.
    if preferred != (0, 0) {
        return Some(preferred);
    }
    let (x, y) = if kind == 1 {
        #[cfg(any(test, feature = "test-support"))]
        observe(AiFireEvent::BestRallyTarget);
        find_best_rally_target(
            playfield_bounds,
            &substrate.entities,
            interner,
            production,
            &mut *rng,
            houses,
            terrain,
            rules,
            owner,
            enemy,
            RallyLadder::BestRally,
        )
    } else {
        find_team_target(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            bombs,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            rules,
            owner,
            kind,
            registry,
        )
    };
    // A cell left of or above the map wraps like the native CellStruct.
    ((x, y) != NO_CELL).then_some((x as u16, y as u16))
}

/// HouseClass::AI_FindTeamTarget50D170 (Steam gamemd):
/// first own Team in registration order, shared GetLeader6EC3D0, then its
/// GreatestThreat with QuarryToThreat645BB0 and OnlyTargetHouseEnemy=true.
/// The caller stages that true argument BEFORE GetCoords(vt48); it is not
/// a GetCoords parameter. Signed coordinates truncate toward zero to cells.
fn find_team_target(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    quarry: i32,
    registry: Option<&OverlayTypeRegistry>,
) -> (i16, i16) {
    let Some(team) = teams
        .teams_in_order()
        .find(|team| team.owner() == owner)
        .map(|team| team.id())
    else {
        return NO_CELL;
    };
    let Some(leader) = teams.team_leader(
        object_placement_scope_depth,
        &substrate.entities,
        interner,
        team,
        rules,
    ) else {
        return NO_CELL;
    };
    let Some((entity, status)) = substrate.entities.get_with_status(leader) else {
        return NO_CELL;
    };
    let origin =
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    let Some(target) = greatest_threat_represented(
        playfield_bounds,
        playfield_size_height,
        substrate,
        bombs,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        rng,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        rules,
        registry,
        leader,
        crate::sim::combat::ScanMission::Quarry {
            mask: crate::sim::combat::quarry_mask(quarry),
            only_target_house_enemy: true,
        },
        Some([origin.x, origin.y, origin.z]),
    ) else {
        return NO_CELL;
    };
    // A wall Cell from the ring walk's fallback is its own cell.
    let target = match target {
        crate::sim::combat::TargetKind::Entity(target) => target,
        crate::sim::combat::TargetKind::Cell(x, y) => return (x as i16, y as i16),
    };
    let Some((entity, status)) = substrate.entities.get_with_status(target) else {
        return NO_CELL;
    };
    let coord =
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    (
        crate::util::lepton::lepton_to_cell_packed(coord.x),
        crate::util::lepton::lepton_to_cell_packed(coord.y),
    )
}

/// `HouseClass::AI_FindBestRallyTarget @ 0x0050CBF0`, or Firestorm 2.0's Ion
/// Cannon walk (`0x4C9F30`) for [`RallyLadder::IonCannon`]: every Techno of
/// TechnoClass::Array (stable-id order) read as a [`RallyEntry`], then
/// [`pick_best_rally_target`]. Ares hooks only gamemd's walk.
fn find_best_rally_target(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    enemy: InternedId,
    ladder: RallyLadder,
) -> (i16, i16) {
    let Some(house) = houses.get(&owner) else {
        return NO_CELL;
    };
    let entries: Vec<RallyEntry> = entities
        .values()
        .map(|entity| {
            rally_entry(
                playfield_bounds,
                entities,
                interner,
                production,
                terrain,
                rules,
                house,
                Some(enemy),
                entity,
                ladder,
            )
        })
        .collect();
    let ares = ladder == RallyLadder::BestRally && rules.ares_form();
    pick_best_rally_target(&entries, &mut *rng, ares, rules.npatch_fixes())
}

/// VERA's Tiberian Sun Ion Cannon arm: Firestorm 2.0's House AI picker
/// (`0x4C9F30`, from the Super loop `0x4C9E20` case 3). With an enemy
/// (`+0x3F8`), [`find_best_rally_target`] values each of the enemy's Technos
/// by [`ion_cannon_value`], with no playfield test and no scripted
/// preference, and chooses as gamemd does: a cloaked Techno's Scenario draw
/// `Random(0, best + 10)` (`0x4CA1DD..0x4CA212`), ties joined, then
/// `Random(0, picks - 1)` (`0x4CA310`). The chosen Techno's Center_Coord
/// (vt+0x4C, gamemd's GetCoords) over 256, toward zero, is the cell; the
/// empty cell (`0x7E4AD0`) fires nothing (`0x4CA34F..0x4CA371`).
///
/// Firestorm calls this loop from its timed strategy function (`0x4C05B0`,
/// at `0x4C0796`), gamemd AI_Building_Strategy's ancestor, behind the same
/// gate as gamemd's caller. RESIDUAL: Firestorm then calls Discharge
/// directly; VERA fires through Fire_SW, whose computer-house alert answers
/// a type with `AIDefendAgainst=`.
fn ion_cannon_target(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    let enemy = houses.get(&owner)?.enemy_house()?;
    let (x, y) = find_best_rally_target(
        playfield_bounds,
        entities,
        interner,
        production,
        rng,
        houses,
        terrain,
        rules,
        owner,
        enemy,
        RallyLadder::IonCannon,
    );
    ((x, y) != NO_CELL).then_some((x as u16, y as u16))
}

/// Ares Hooks.Targeting.cpp: OffensiveTargetSelector/ PickIonCannonTarget.
/// Shares native eligibility and values, but ignores cloaked objects and
/// scripted target preferences. Only a final tie selection draws Scenario RNG.
fn offensive_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    data: &super::targeting::TargetingData,
) -> Option<(u16, u16)> {
    let house = houses.get(&owner)?;
    let enemy = house.enemy_house();
    let mut best = 0;
    let mut picks = Vec::new();
    let mask = policy.automatic().target;
    for entity in potential_targets(entities, mask) {
        if enemy.is_some_and(|enemy| entity.owner() != enemy) {
            continue;
        }
        let entry = rally_entry(
            playfield_bounds,
            entities,
            interner,
            production,
            terrain,
            rules,
            house,
            enemy,
            entity,
            RallyLadder::BestRally,
        );
        let cell = (entry.cell.0 as u16, entry.cell.1 as u16);
        if !entry.candidate
            || !entry.in_playfield
            || entry.cloaked
            || entry.value < best
            || super::targeting::check_with_data(
                occupancy, entities, interner, fog, alliances, terrain, rules, owner, sw, cell,
                true, data,
            )
            .is_err()
        {
            continue;
        }
        if entry.value > best {
            best = entry.value;
            picks.clear();
        }
        picks.push(cell);
    }
    if picks.is_empty() {
        return None;
    }
    let last = i32::try_from(picks.len() - 1).unwrap_or(i32::MAX);
    let cell = picks[rng.next_range_i32_inclusive(0, last) as usize];
    (cell != (0, 0)).then_some(cell)
}

/// Ares PsychicDominator10038070 and GeneticMutator10037EB0 share the
/// density kernel with retail, but use forward potential registries, exclude
/// cloak2, and require CanFireAt before changing the maximum. Ares iterates
/// exactly37/9 cells, unlike the retail inclusive38/10 loops.
fn ares_spread_target(
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    fog: &FogState,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    policy: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    data: &super::targeting::TargetingData,
    genetic: bool,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let infantry = |member: &CellObjectMember| {
        counted(entity_store, member, |entity, _| {
            entity.category().is_infantry()
        })
    };
    let foot = |member: &CellObjectMember| {
        counted(entity_store, member, |entity, _| {
            !entity.category().is_structure()
        })
    };
    let mask = policy.automatic().target;
    let (id, _) = best_spread_center(
        entity_store,
        terrain,
        potential_targets(entity_store, mask),
        crate::sim::combat::cell_spread::sweep(if genetic { 1 } else { 3 }),
        |entity| {
            if genetic && entity_store.on_bridge(entity.stable_id()) {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            }
        },
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .skip_while(|member| genetic && !infantry(member))
                .take_while(|member| {
                    if genetic {
                        infantry(member)
                    } else {
                        foot(member)
                    }
                })
                .filter(|member| {
                    counted(entity_store, member, |entity, status| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, entity, status)
                            && !entity_store
                                .cloak(entity.stable_id())
                                .is_some_and(|cloak| cloak.is_fully_cloaked())
                            && (genetic
                                || can_be_perma_mind_controlled(
                                    entity_store,
                                    interner,
                                    resolved_terrain,
                                    binary_frame,
                                    entity.stable_id(),
                                    rules,
                                ))
                    })
                })
                .count()
        },
        |cell| {
            super::targeting::check_with_data(
                occupancy,
                entity_store,
                interner,
                fog,
                alliances,
                resolved_terrain,
                rules,
                owner,
                sw,
                cell,
                true,
                data,
            )
            .is_ok()
        },
    )?;
    // Convert the chosen object's GetCoords, not its GetCell center; buildings
    // selected through an explicit mask can have different foundation centers.
    let (entity, status) = entities.get_with_status(id)?;
    let at = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        Some(terrain),
    );
    Some(((at.x / 256) as u16, (at.y / 256) as u16))
}

/// What AI_FindBestRallyTarget reads of one TechnoClass::Array entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RallyEntry {
    /// An enemy object on the ground (InWhichLayer, vt+0x78, is 2), alive
    /// (`+0x90`) and out of limbo (`+0x81`); or, for a Hard house (`+0x184`
    /// 0), one a running factory is building
    /// (`FactoryRegistry::is_building`, `0x0050CC98..0x0050CCDC`).
    candidate: bool,
    /// The ladder's value for an enemy object ([`rally_value`], or
    /// [`ion_cannon_value`] for the Ion Cannon walk), else 0.
    value: i32,
    /// GetCoords (vt+0x48) over 256, toward zero, as 16 bits
    /// (`0x0050CF44..0x0050CF6E`).
    cell: (i16, i16),
    /// `MapClass::IsCellInPlayfield(cell, 1) @ 0x00578460`; off it the value
    /// is 0. The Ion Cannon walk and game.exe's (`0x004F65A0`, RA2 Mode)
    /// have no playfield test and are always true.
    in_playfield: bool,
    /// CloakState (`+0x220`) 2, or a Building faded out (`+0x6ED` 15,
    /// `0x0050CF99..0x0050CFA8`): the value becomes a Scenario draw.
    cloaked: bool,
}

/// Whose walk reads the objects: gamemd's or Firestorm's Ion Cannon picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RallyLadder {
    /// `AI_FindBestRallyTarget` ([`rally_value`], the playfield test).
    BestRally,
    /// Firestorm 2.0 `0x4C9F30` ([`ion_cannon_value`]); it has no playfield
    /// test.
    IonCannon,
}

/// What the walk reads of one object (`0x0050CC4E..0x0050CFA8`; Firestorm
/// 2.0 `0x4C9F94..0x4CA21B` reads the same candidate test and cloak). For
/// gamemd's walk each one's cell goes through the playfield test, whose cell
/// lookup stamps the shared dummy on a miss, as native.
fn rally_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    house: &HouseState,
    enemy: Option<InternedId>,
    entity: &crate::sim::game_entity::GameEntity,
    ladder: RallyLadder,
) -> RallyEntry {
    let id = entity.stable_id();
    let core = entities.core_of(id);
    let status = core.map(crate::sim::entity_store::HotCore::status);
    let (candidate, value) = if enemy.is_none_or(|enemy| entity.owner() == enemy) {
        let standing = entity_display_layer(entities, interner, terrain, id, rules)
            == Some(crate::sim::world::display_layers::DisplayLayer::GROUND)
            && status.is_some_and(|status| status.is_object_alive() && !status.in_limbo());
        let candidate = standing
            || (house.difficulty() == HouseDifficulty::Hard
                && production.factories().is_building(id));
        let ty = interner.object_type(entity.type_ref(), rules);
        let value = match ladder {
            RallyLadder::BestRally => rally_value(entity.category(), ty, rules, house),
            RallyLadder::IonCannon => ion_cannon_value(
                entity.category(),
                ty,
                core.map_or(0, |c| c.health().current()),
                rules,
                house,
            ),
        };
        (candidate, value)
    } else {
        (false, 0)
    };
    let coords = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.is_some_and(|status| status.on_bridge()),
        terrain,
    );
    let cell = (
        lepton_to_cell_packed(coords.x),
        lepton_to_cell_packed(coords.y),
    );
    RallyEntry {
        candidate,
        value,
        cell,
        in_playfield: ladder == RallyLadder::IonCannon
            || rules.ra2()
            || crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(cell.0), i32::from(cell.1)),
                playfield_bounds,
                terrain,
                None,
            ),
        cloaked: entities
            .cloak(id)
            .is_some_and(|cloak| cloak.is_fully_cloaked())
            || entity.building_cloak_stage(entities.cloak(id)) == 15,
    }
}

/// The value AI_FindBestRallyTarget gives an enemy object
/// (`0x0050CCE2..0x0050CF34`): by its WhatAmI (vt+0x2C), its kind's
/// `[General] AIIonCannon*Value=` entry at the firing house's difficulty,
/// tested in this order; an aircraft is worth 1.
/// - Unit (type `+0x6C4`): Harvester= (`+0xE0E`); DeploysInto= (`+0x404`)
///   in `[AI] BuildConst=` (MCV); Passengers= (`+0x5E0`) above 0 (APC); else 2.
/// - Building (type `+0x520`): Factory= (`+0xEB8`) BuildingType (ConYard);
///   UnitType and not Naval= (`+0xCCE`; WarFactory); Power= above 0 (bonus
///   `+0xEE0` over drain `+0xEE4`); IsBaseDefense=; IsPlug=; IsTemple=;
///   HoverPad= (Helipad); in `[AI] BuildTech=` (TechCenter); else 4.
/// - Infantry (type `+0x6C0`): Engineer= (`+0xEC3`); VehicleThief= (`+0xEC6`,
///   Thief); else 2.
///
/// game.exe's (`AI_FindBestRallyTarget @ 0x004F65A0`, RA2 Mode) takes any
/// UnitType factory as a WarFactory (`0x004F672A`) and has no TechCenter
/// step (`0x004F67DB`).
fn rally_value(
    category: EntityCategory,
    ty: Option<&ObjectType>,
    rules: &RuleSet,
    house: &HouseState,
) -> i32 {
    let values = &rules.general.ai_ion_cannon_values;
    let value = |list: &[i32]| house.difficulty_value(list);
    // Every Techno of these classes has a type.
    let Some(ty) = ty.filter(|_| !category.is_aircraft()) else {
        return 1;
    };
    match category {
        EntityCategory::Unit if ty.harvester => value(&values.harvester),
        EntityCategory::Unit
            if ty
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .is_some_and(|building| building.build_const_eligible()) =>
        {
            value(&values.mcv)
        }
        EntityCategory::Unit if ty.passengers > 0 => value(&values.apc),
        EntityCategory::Unit => 2,
        EntityCategory::Structure => match ty.factory_type() {
            Some(FactoryType::BuildingType) => value(&values.con_yard),
            Some(FactoryType::UnitType) if !ty.naval || rules.ra2() => value(&values.war_factory),
            // `Power=` as the reader stores it (`0x00461080..0x0046109A`):
            // the bonus when not negative, else the negated drain.
            _ if ty.power.max(0) > ty.power_drain() => value(&values.power),
            _ if ty.is_base_defense => value(&values.base_defense),
            _ if ty.is_plug => value(&values.plug),
            _ if ty.is_temple => value(&values.temple),
            _ if ty.hover_pad => value(&values.helipad),
            _ if !rules.ra2() && rules.is_build_tech(&ty.id) => value(&values.tech_center),
            _ => 4,
        },
        EntityCategory::Infantry if ty.engineer => value(&values.engineer),
        EntityCategory::Infantry if ty.vehicle_thief => value(&values.thief),
        EntityCategory::Infantry => 2,
        EntityCategory::Aircraft => 1,
    }
}

/// The value Firestorm 2.0's Ion Cannon picker gives an enemy object
/// (`0x4CA025..0x4CA1D8`), by its WhatAmI (vt+0x2C): an object whose
/// `strength` (ObjectClass `+0x28`) is above `[CombatDamage]
/// IonCannonDamage=` (`Rules+0x280`, a signed compare) is worth 1, or 3 for a
/// Building; otherwise its kind's `AIIonCannon*Value=` entry at the firing
/// house's difficulty, tested in this order (an aircraft is worth 1):
/// - Unit: Harvester=; DeploysInto= the first `[AI] BuildConst=` entry
///   (MCV, `**(Rules+0x5B4)`); Passengers= above 0 (APC); else 2.
/// - Building: Factory= BuildingType (ConYard); UnitType (WarFactory, with no
///   Naval= test); Power= above its drain; IsBaseDefense=; IsPlug=;
///   IsTemple=; HoverPad= (Helipad); else 4. No TechCenter step.
/// - Infantry: Engineer=; VehicleThief= (Thief); else 2.
fn ion_cannon_value(
    category: EntityCategory,
    ty: Option<&ObjectType>,
    strength: i32,
    rules: &RuleSet,
    house: &HouseState,
) -> i32 {
    let values = &rules.general.ai_ion_cannon_values;
    let value = |list: &[i32]| house.difficulty_value(list);
    let Some(ty) = ty.filter(|_| !category.is_aircraft()) else {
        return 1;
    };
    if strength > rules.general.ion_cannon_damage {
        return if category.is_structure() {
            3
        } else {
            1
        };
    }
    let first_build_const = rules
        .build_const_types()
        .first()
        .and_then(|id| rules.object(id));
    match category {
        EntityCategory::Unit if ty.harvester => value(&values.harvester),
        EntityCategory::Unit
            if ty
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .zip(first_build_const)
                .is_some_and(|(building, yard)| building.id == yard.id) =>
        {
            value(&values.mcv)
        }
        EntityCategory::Unit if ty.passengers > 0 => value(&values.apc),
        EntityCategory::Unit => 2,
        EntityCategory::Structure => match ty.factory_type() {
            Some(FactoryType::BuildingType) => value(&values.con_yard),
            Some(FactoryType::UnitType) => value(&values.war_factory),
            _ if ty.power.max(0) > ty.power_drain() => value(&values.power),
            _ if ty.is_base_defense => value(&values.base_defense),
            _ if ty.is_plug => value(&values.plug),
            _ if ty.is_temple => value(&values.temple),
            _ if ty.hover_pad => value(&values.helipad),
            _ => 4,
        },
        EntityCategory::Infantry if ty.engineer => value(&values.engineer),
        EntityCategory::Infantry if ty.vehicle_thief => value(&values.thief),
        EntityCategory::Infantry => 2,
        EntityCategory::Aircraft => 1,
    }
}

/// AI_FindBestRallyTarget's choice (`0x0050CF38..0x0050D16B`): in array
/// order, an entry off the playfield is worth 0 and a cloaked one (of any
/// house) a Scenario draw `RandomRanged(0, best + 10)`; candidates worth more
/// than the best so far replace the picks, as much join them. The final
/// Scenario draw `RandomRanged(0, picks - 1)` chooses; none is the empty cell.
/// `ares` is [`RuleSet::ares`] for the BestRally ladder, false for the Ion
/// Cannon walk.
fn pick_best_rally_target(
    entries: &[RallyEntry],
    rng: &mut SimRng,
    ares: bool,
    npatch: bool,
) -> (i16, i16) {
    let mut best = 0i32;
    let mut picks: Vec<(i16, i16)> = Vec::new();
    for entry in entries {
        let mut value = if entry.in_playfield { entry.value } else { 0 };
        // Ares 3.0 HouseClass_PickOffensiveSWTarget 10034C50 (hook
        // 0x0050CFAA, size 0, resuming at 0x0050CFC9) replaces the cloaked
        // entry's draw: its value becomes 0 and it is no candidate. NPATCH
        // (NPExt bug-fix changelog item 9, issue #2935) does the same, so the
        // AI super weapon no longer aims at submerged subs or stealth tanks.
        if (ares || npatch) && entry.cloaked {
            continue;
        }
        if entry.cloaked {
            value = rng.next_range_i32_inclusive(0, best.wrapping_add(10));
        }
        if !entry.candidate {
            continue;
        }
        if value > best {
            picks.clear();
            best = value;
            picks.push(entry.cell);
        } else if value == best {
            picks.push(entry.cell);
        }
    }
    if picks.is_empty() {
        return NO_CELL;
    }
    let last = i32::try_from(picks.len() - 1).unwrap_or(i32::MAX);
    picks[rng.next_range_i32_inclusive(0, last) as usize]
}

/// `HouseClass::AI_GroundRallyPoint @ 0x00509CD0`, the ParaDrop,
/// AmerParaDrop, SpyPlane and PsychicReveal arm: a nonempty scripted
/// preference returns directly; otherwise a passable cell near [`ground_rally_seed`]
/// (`Find_Nearby_Passable_Cell(seed, Foot, no zone, Normal, 5x5, bridges
/// allowed)`, `0x00509D61..0x00509D9A`; none found is the empty cell: its
/// `0x0056E7A1` reads `0x00ABD480`, which only the startup `0x005618B0`
/// writes, with zero), then [`ground_rally_cell`].
fn ground_rally_point(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &crate::sim::houses::Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<(u16, u16)> {
    if let Some(preferred) = houses
        .get(&owner)
        .map(HouseState::preferred_super_weapon_target)
        .filter(|&cell| cell != (0, 0))
    {
        //509CF8: neither FNPC nor the two-cell offset applies to this branch.
        return Some(preferred);
    }
    let kind = houses.get(&owner)?.preferred_super_weapon_target_kind();
    if kind != 1 {
        let cell = find_team_target(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            bombs,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            rules,
            owner,
            kind,
            registry,
        );
        //509D34 jumps straight to the empty-cell gate, bypassing FNPC/+2.
        return (cell != NO_CELL).then_some((cell.0 as u16, cell.1 as u16));
    }
    let (x, y) = ground_rally_seed(houses, owner);
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        (i32::from(x as i16), i32::from(y as i16)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Foot,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(5, 5),
        ),
    )
    .unwrap_or((0, 0));
    ground_rally_cell(found)
}

/// AI_GroundRallyPoint's seed: the enemy's base cell (`+0x5600`), the
/// house's own without an enemy ([`HouseState::base_origin`],
/// `0x00509D41..0x00509D5B`).
fn ground_rally_seed(houses: &crate::sim::houses::Houses, owner: InternedId) -> (u16, u16) {
    let Some(house) = houses.get(&owner) else {
        return (0, 0);
    };
    house
        .enemy_house()
        .and_then(|enemy| houses.get(&enemy))
        .unwrap_or(house)
        .base_origin()
}

/// AI_GroundRallyPoint's cell: the found one moved two cells along both axes
/// (`0x00509DA1..0x00509DAF`, 16-bit adds); the empty cell fires nothing
/// (`0x00509DB4..0x00509DCD`).
fn ground_rally_cell((x, y): (u16, u16)) -> Option<(u16, u16)> {
    let cell = (x.wrapping_add(2), y.wrapping_add(2));
    (cell != (0, 0)).then_some(cell)
}

/// `HouseClass::AI_Fire_GenMutator @ 0x00509F60` with an
/// empty preferred cell (a set one returns at once, `0x00509F78..
/// 0x00509F93`): [`densest_spread_cell`] around each infantry of
/// InfantryClass::Array with [`GENETIC_MUTATOR_SPREAD_BAND`]. Per cell it
/// reads the list the centre's own OnBridge (`+0x8C`) picks, from its first
/// infantry (CellClass::GetInfantry, `0x0047EC40`) up to the next object that
/// is not one, and counts each infantry that passes [`hostile_and_low`].
fn genetic_mutator_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    if houses.get(&owner)?.preferred_super_weapon_target() != (0, 0) {
        return None;
    }
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let is_infantry = |member: &CellObjectMember| match member {
        CellObjectMember::Entity(id) => entities
            .get(*id)
            .is_some_and(|object| object.category().is_infantry()),
        CellObjectMember::Terrain(_) => false,
    };
    let centres = entities.values_of_category(EntityCategory::Infantry).rev();
    densest_spread_cell(
        playfield_bounds,
        entities,
        terrain,
        centres,
        GENETIC_MUTATOR_SPREAD_BAND,
        |infantry| {
            if entities.on_bridge(infantry.stable_id()) {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            }
        },
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .skip_while(|member| !is_infantry(member))
                .take_while(is_infantry)
                .filter(|member| {
                    counted(entity_store, member, |object, status| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, object, status)
                    })
                })
                .count()
        },
    )
}

/// `HouseClass::AI_Fire_PsyDom @ 0x0050A150`: nothing while a Dominator runs
/// (`PsyDom::Active`, `0x0050A157`) or without an enemy (`+0x5600`); with the
/// empty preferred cell (a set one returns at once,
/// `0x0050A171..0x0050A19D`), [`densest_spread_cell`]
/// around each Foot of FootClass::Array (`0x008B3DC4`, which the Foot
/// constructor appends to at `0x004D34D7`: stable-id order) with
/// [`PSYCHIC_DOMINATOR_SPREAD_BAND`]. Per cell it reads the ground list
/// (`+0xE4`) whatever the bridge, from its head while each object is a Foot
/// (`+0x14 & 4`, set at `0x004D34DD`; a list that starts with another object
/// counts nothing), and counts each that passes [`hostile_and_low`] and
/// CanBePermaMindControlled (`0x0053C450`). No random draws.
fn psychic_dominator_target(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    psychic_dominator: &PsychicDominatorState,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    if super::psychic_dominator::active(psychic_dominator) {
        return None;
    }
    houses.get(&owner)?.enemy_house()?;
    if houses.get(&owner)?.preferred_super_weapon_target() != (0, 0) {
        return None;
    }
    let terrain = resolved_terrain?;
    let entities = entity_store;
    let is_foot = |member: &CellObjectMember| match member {
        CellObjectMember::Entity(id) => entities
            .get(*id)
            .is_some_and(|object| !object.category().is_structure()),
        CellObjectMember::Terrain(_) => false,
    };
    let feet: Vec<&GameEntity> = entities
        .values()
        .filter(|object| !object.category().is_structure())
        .collect();
    densest_spread_cell(
        playfield_bounds,
        entities,
        terrain,
        feet.into_iter().rev(),
        PSYCHIC_DOMINATOR_SPREAD_BAND,
        |_| MovementLayer::Ground,
        |cell, layer| {
            cell_objects(occupancy, terrain_objects, cell, layer)
                .take_while(is_foot)
                .filter(|member| {
                    counted(entity_store, member, |object, status| {
                        hostile_and_low(interner, alliances, rules, terrain, owner, object, status)
                            && can_be_perma_mind_controlled(
                                entity_store,
                                interner,
                                resolved_terrain,
                                binary_frame,
                                object.stable_id(),
                                rules,
                            )
                    })
                })
                .count()
        },
    )
}

/// What AI_Fire_GenMutator and AI_Fire_PsyDom share. From the array's last
/// centre to its first (`centres`, in that order), each one out of limbo
/// (`+0x81`) sums `count` over the real cells (`MapClass::operator[] @
/// 0x005657A0`; the shared dummy lists nothing) of `band`'s inclusive spread
/// sweep around its own cell (vt+0x1BC), in the ground or bridge list `list`
/// picks for it. The first centre with strictly the most gives its cell,
/// which fires when one counted at all, it is not the empty cell and
/// `MapClass::Is_Cell_In_Playfield(cell, 1) @ 0x00578460` passes
/// (`0x0050A0E7..0x0050A120`, `0x0050A2DD..0x0050A316`).
///
/// Nothing changes during the walk, so each list is counted once and reused
/// by every centre that sweeps it (natively each centre recounts it). Every
/// lookup still runs: a miss stamps the shared dummy's coordinates.
fn densest_spread_cell<'a>(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    terrain: &ResolvedTerrainGrid,
    centres: impl Iterator<Item = &'a GameEntity>,
    band: usize,
    list: impl Fn(&GameEntity) -> MovementLayer,
    count: impl FnMut((u16, u16), MovementLayer) -> usize,
) -> Option<(u16, u16)> {
    let (_, at) = best_spread_center(
        entities,
        terrain,
        centres,
        crate::sim::combat::cell_spread::inclusive_sweep(band),
        list,
        count,
        |_| true,
    )?;
    (at != NO_CELL
        && crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
            (i32::from(at.0), i32::from(at.1)),
            playfield_bounds,
            Some(terrain),
            None,
        ))
    .then_some((at.0 as u16, at.1 as u16))
}

/// Shared density kernel; callers retain their own registry, spread boundary,
/// eligibility and final conversion. Counts are read-only per-attempt caches.
fn best_spread_center<'a>(
    entities: &EntityStore,
    terrain: &ResolvedTerrainGrid,
    centres: impl Iterator<Item = &'a GameEntity>,
    offsets: &[(i16, i16)],
    list: impl Fn(&GameEntity) -> MovementLayer,
    mut count: impl FnMut((u16, u16), MovementLayer) -> usize,
    accept: impl Fn((u16, u16)) -> bool,
) -> Option<(u64, (i16, i16))> {
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    // Per real cell, its ground and bridge counts once read.
    let mut counts = vec![[None; 2]; terrain.cells().len()];
    let mut best = 0usize;
    let mut best_cell = NO_CELL;
    let mut best_id = None;
    for centre in centres {
        if entities.in_limbo(centre.stable_id()) {
            continue;
        }
        let layer = list(centre);
        let at = (centre.position.rx() as i16, centre.position.ry() as i16);
        let mut total = 0usize;
        for &(dx, dy) in offsets {
            let looked = cells.lookup((at.0.wrapping_add(dx), at.1.wrapping_add(dy)));
            let crate::map::cell_index::NativeCellIdentity::Real(index) = looked else {
                continue;
            };
            let slot = &mut counts[index][usize::from(layer == MovementLayer::Bridge)];
            total += *slot.get_or_insert_with(|| {
                let (x, y) = cells.coord(looked);
                count((x as u16, y as u16), layer)
            });
        }
        if total > best && accept((at.0 as u16, at.1 as u16)) {
            best = total;
            best_cell = at;
            best_id = Some(centre.stable_id());
        }
    }
    best_id.map(|id| (id, best_cell))
}

/// Whether a cell-list member is an object `test` accepts.
fn counted(
    entities: &EntityStore,
    member: &CellObjectMember,
    test: impl FnOnce(&GameEntity, crate::sim::entity_store::HotStatus) -> bool,
) -> bool {
    match member {
        CellObjectMember::Entity(id) => entities
            .get_with_status(*id)
            .is_some_and(|(entity, status)| test(entity, status)),
        CellObjectMember::Terrain(_) => false,
    }
}

/// The test both pickers apply to an object they count: owned by neither the
/// house nor an ally of it (`+0x5788`; natively an object of no house also
/// passes) and not high-flying (vt+0x54).
fn hostile_and_low(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    rules: &RuleSet,
    terrain: &ResolvedTerrainGrid,
    owner: InternedId,
    object: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
) -> bool {
    object.owner() != owner
        && !alliances.is_allied(interner, owner, object.owner())
        && !crate::sim::movement::air_movement::is_high_flying(
            object,
            status,
            Some(terrain),
            Some((rules, interner)),
        )
}

/// The ForceShield arm (`0x00509A3E..0x00509AAF`): with no second preferred
/// defensive cell (module RESIDUALS), the launch alert's cell (`+0x54F4`)
/// while the alert's frame (`+0x54FC`) plus `[General]
/// AISuperDefenseFrames=` is later than now (`0x00509A7F..0x00509A99`, a
/// wrapping add and a signed compare).
fn force_shield_target(house: &HouseState, rules: &RuleSet, frame: i32) -> Option<(u16, u16)> {
    let (cell, alerted) = house.super_weapon_defense();
    (cell != (0, 0) && alerted.wrapping_add(rules.general.ai_super_defense_frames) > frame)
        .then_some(cell)
}

// Keep the native aim as a candidate. A moving cluster may scatter
// during the launch delay. Buildings cannot evade the blast.
fn impact_score(structures: i64, mobile: i64, friendly: i64, capture: bool) -> i64 {
    structures + if capture { mobile * 3 / 2 } else { mobile / 4 } - 2 * friendly
}

fn strike_value_target(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    arm: AiFireArm,
    old: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    let capture = matches!(arm, AiFireArm::PsychicDominator);
    if !(capture || matches!(arm, AiFireArm::MultiMissile))
        || !crate::sim::commander_bridge::plans_strikes(sim, rules, owner)
        || (capture && super::psychic_dominator::active(&sim.psychic_dominator))
    {
        return None;
    }
    // The stock picker nominates one opponent. A better impact can be
    // available against any active opponent in a free-for-all.
    let (damage, wh) = if capture {
        (
            rules.general.dominator_damage,
            rules.warhead(&rules.general.dominator_warhead)?,
        )
    } else {
        let payload = rules.weapon(crate::sim::combat::world_receiver::NUKE_PAYLOAD_WEAPON)?;
        (payload.damage, rules.weapon_warhead(payload)?)
    };
    if damage <= 0 || !wh.cell_spread_f64.is_finite() || wh.cell_spread_f64 < 0.0 {
        return None;
    }
    let radius = wh.cell_spread_f64.min(64.0).floor() as i32;
    let capture_range = rules.general.dominator_capture_range.clamp(0, 64);
    let entities = &sim.substrate.entities;
    let mut sites = Vec::new();
    let mut assets = Vec::new();
    for u in entities.values() {
        let id = u.stable_id();
        if entities.in_limbo(id) || !entities.is_object_alive(id) {
            continue;
        }
        let friendly = u.owner() == owner
            || sim
                .house_alliances
                .is_allied(&sim.interner, owner, u.owner());
        if !friendly && sim.houses.get(&u.owner())
            .is_none_or(|h| h.multiplay_passive() || h.is_defeated())
        {
            continue;
        }
        let Some(ty) = sim.interner.object_type(u.type_ref(), rules) else {
            continue;
        };
        if ty.wall || ty.cost <= 0 {
            continue;
        }
        let building = u.category() == crate::map::entities::EntityCategory::Structure;
        let at = (u.position.rx(), u.position.ry());
        let hp = entities.health(id).map_or(1, |h| h.current().max(1));
        let armor = crate::rules::armor::armor_index(&ty.armor).index();
        let base = wh.verses_f64.get(armor).copied().unwrap_or(0.0);
        let hit = ((f64::from(damage) * base) as i32).clamp(0, hp);
        let value = i64::from(ty.cost);
        let expected = value * i64::from(hit) / i64::from(hp);
        let can_take = capture
            && !building
            && !friendly
            && can_be_perma_mind_controlled(
                entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            );
        if building && !friendly && expected > 0 {
            sites.push(at);
        }
        assets.push((at, building, friendly, expected, can_take.then_some(value)));
    }
    let score = |at: (u16, u16)| {
        let (mut fixed, mut moving, mut allies) = (0, 0, 0);
        for &(cell, building, friendly, hit, take) in &assets {
            let dx = i64::from(cell.0) - i64::from(at.0);
            let dy = i64::from(cell.1) - i64::from(at.1);
            let d = dx * dx + dy * dy;
            let loss = if d <= i64::from(radius * radius) {
                hit
            } else {
                0
            };
            if friendly {
                allies += loss;
            } else if building {
                fixed += loss;
            } else if capture {
                if d <= i64::from(capture_range * capture_range) {
                    moving += take.unwrap_or(0);
                }
            } else {
                moving += loss;
            }
        }
        impact_score(fixed, moving, allies, capture)
    };
    let baseline = old.map_or(0, score);
    sites
        .into_iter()
        .map(|at| (score(at), at))
        .filter(|&(v, _)| v > baseline.max(0))
        .max()
        .map(|(_, at)| at)
}

#[cfg(test)]
#[test]
fn a_base_can_outweigh_two_captures_but_a_large_army_still_wins() {
    let base = impact_score(4200, 0, 0, true);
    assert!(base > impact_score(0, 1800, 0, true));
    assert!(base < impact_score(0, 6000, 0, true));
    assert!(impact_score(1800, 0, 0, false) > impact_score(0, 2000, 0, false));
    assert!(impact_score(1800, 0, 1200, false) < 0);
}
