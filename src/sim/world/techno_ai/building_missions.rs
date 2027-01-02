//! A building's mission work in `BuildingClass::Update` (`0x0043FB20`),
//! around and inside `TechnoClass::AI_Update`:
//!
//! - the ready check before the Techno AI (`0x0043FE27..0x0043FE54`) and the
//!   one after it (`0x0043FF91..0x0043FFB4`): with `+0x6DD` set, a successful
//!   Commence of the queued mission clears the byte
//!   ([`ObjectSubstrate::mission_building_ready_commence`](crate::sim::world::ObjectSubstrate::mission_building_ready_commence)). The first also needs
//!   BState (`+0x534`) out of 0, the construction body. UpdateAnimation
//!   (`0x004509D0`) steps the one body StageClass before these checks;
//!   construction and sale consume its shared ready byte.
//! - `MissionClass::AI` (`0x005B3060`, called at `0x006FA655`): when the
//!   dispatch timer (`+0xC8`) is due and Health is above zero, the current
//!   mission's handler runs and its return is the next delay
//!   (`0x005B32F2..0x005B3302`). Guard and Sticky run Mission_Guard
//!   (`0x004496B0`, dispatch table `0x005B34E8`), Area Guard too (`0x00449A40`
//!   jumps to it), Attack runs Mission_Attack (`0x0044ACF0`), Selling runs
//!   Sell ([`Simulation::visit_building_down`]), Construction runs
//!   [`mission_construction`] (`0x00449A50`), and a mission the building
//!   has no handler for, or none, a MissionClass stub (450 frames).
//! - the Gattling block after the Techno AI (`0x0043FE5B..0x0043FF8B`): the
//!   idle decay of a Gattling type and its turret-animation steps
//!   ([`gattling_idle`]).
//! - `ProcessDelayedFire` (`0x004503F0`, called at `0x004400F4` while Health
//!   is above zero): the countdown of a delayed fire Mission_Attack armed,
//!   and what it does when the countdown ends ([`process_delayed_fire`]).
//! - the range drop at the end of the Update (`0x00440378..0x004403C6`).
//!
//! A Gattling type (`IsGattling=`, the Gattling Cannon) charges and decays its
//! stages inside both handlers (`combat::gattling`), each call taking the
//! mission's `+0xC4` count, the frames since it was last zeroed, and zeroing
//! it: Mission_Guard decays first thing on every dispatch (`0x004496C1..
//! 0x004496DF`), Mission_Attack charges after its FireAt and on FACING and
//! REARM, and decays on its drop tail, BUSY and CLOAKED. In Attack the count
//! is the previous handler's return, so a cannon charges RateUp per frame it
//! spends attacking; outside Attack, Update's idle decay takes RateDown per
//! frame once `GuardAreaTargetingDelay + 5` frames have passed since its last
//! shot.
//!
//! The Update's two FireAts, Mission_Attack's (`0x0044B6D0`) and
//! ProcessDelayedFire's (`0x00450492`), enter the existing live combat
//! receiver synchronously. Rearm, Main/Scenario draws and object appends
//! finish before the following Gattling work or the next Logic object.
//!
//! A Prism tower (`[General] PrismType=`) never takes Mission_Attack's FireAt
//! arm: it recruits one charged tower of its House per visit to beam at it,
//! then arms its own delayed shot, whose damage grows with the count
//! ([`prism_arm`], [`ObjectSubstrate::take_support_bonus`](crate::sim::world::ObjectSubstrate::take_support_bonus)).
//!
//! An unarmed Mission_Guard of a UnitRepair, UnitReload or Bunker type
//! (`+0x16A9/+0x16AA/+0x16AB`) queues Repair without Commence from two arms:
//! at status 1 for a contact in Enter under 64 leptons that answers
//! NEED_TO_MOVE with ROGER, returning 1 with no draw (`0x00449817..
//! 0x00449950`; with Phobos a UnitReload type also takes any aircraft on the
//! ground), and, for a UnitReload type only, from any status when its
//! first contact refuses QUERY_RELOADED and answers NEED_TO_MOVE with ROGER,
//! before the Rate tail's draw (`0x00449970..0x004499B5`). Neither writes
//! `+0x6DD`: UpdateAnimation sets it on every frame its stage does not step
//! while BState is -1 or the stage rate (`+0x10C`) is 0 (`0x00451205..
//! 0x00451218`), past its turret gate (`0x00451145..0x0045116F`). So a
//! building without a turret on its idle body (rate 0), as every stock type
//! of the three is, commences that Repair at the after-AI ready check of the
//! same frame (`0x0043FF91..0x0043FFAD`) and runs its handler
//! (`docking::building_dock::mission_repair`) on the next. An airfield whose
//! first contact sits stopped in Enter and refuses QUERY_RELOADED therefore
//! alternates Guard and Repair every frame, one Scenario draw per Guard
//! visit, until that contact changes: its Repair skips a contact in Enter and
//! queues Guard (`docking::airfield_reload`).
//!
//! Evidence: `tools/spatial_oracle/building_guard_attack.json`, replayed in
//! the tests below: Mission_Guard's returns and Scenario draws per arm,
//! Mission_Attack's return and actions per fire-error code,
//! BuildingClass::SetTarget's decisions, Unlimbo's mission (`0x0044D6A0`) and
//! the dispatch cadence of Update's mission pieces run natively frame by
//! frame (the shot every ROF + 1 frames for an even ROF, every ROF frames
//! for an odd one). `tools/spatial_oracle/building_prism.json`: the Prism
//! arm's recruitment and master arm, ProcessDelayedFire's two modes, the
//! support bonus and its damage, the multi-tower cadence and the `[General]`
//! Prism reader, run natively. `tools/spatial_oracle/building_gattling.json`
//! (`building_gattling_tests`): every Gattling call of both handlers and of
//! the idle decay, and whole engagements frame by frame.
//!
//! RESIDUALS, each with its later owner:
//! The house-color Prism support/main lasers now emit ordered copied births
//! through `combat::laser` and share the app LaserDraw/DSurface owner. The
//! remaining non-house randomized spread path belongs to DrawBeam550260.
//! - Guard's status-1 contact arm: foundation waiters and the full arrival
//!   position producer are bounded by the depot corpus.
//! - Voxel HVA frames now reach `emit_building_turret_vxl`: original43DA80
//!   selects +148 modulo the turret's frames (or the barrel's frames on the
//!   barrel-only arm); a separate barrel uses frame0. Native component
//!   comparisons live in tools/voxel_oracle/building_barrel.json. This does
//!   not close the other building Attack residuals in #757.
//! - Dormant with retail data: the SAM arm (`0x0044AD07`, `SAM=` unset), Mission_Guard's
//!   SuperWeapon gate (`0x00449716..0x00449753`, no armed type sets
//!   `SuperWeapon=`) and BuildingClass::SetTarget's TickTank/Artillary
//!   undeploy (`0x00443C07..0x00443C54`, neither key set).
//! Installed-upgrade Attack44B2BC is handled in fire_arm: its first stored
//! type's normal records decide suppression or fixed slots0/1, ahead of
//! Prism and delayed-fire handling. Legal authored maps can reach it.
//!
//! ## Dependency rules
//! - Part of sim/; sim/ never depends on render/, ui/, audio/, net/.

use super::ObjectAiCtx;
use super::target_scan::{can_fire_at, fire_error_at, select_weapon, weapon_at_index};
use crate::rules::ruleset::RuleSet;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::building_art::requested_damage_state;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::{self, WeaponSlot};
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::gattling::{StageCall, is_elite};
use crate::sim::combat::{BuildingShot, fire_coord};
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MISSION_STUB_FRAMES, MissionId, MissionType};
use crate::sim::projectile::ProjectilePayload;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::world_spawn::structure_start_facing_applies;

pub use vera20k_sim_world::sim::world::building_missions_state::{
    BuildingDelayedFire, DelayedFire, PendingBuildingFire, PrismSupport,
};

#[path = "ares_prism_forwarding.rs"]
mod ares_prism_forwarding;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::ares_transports::ares_kick_out_hospital_armory;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::aim_building_turret_anim;
use crate::sim::building_art::begin_building_turret_anim_firing;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_art::update_super_weapon_anims;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::combat::gattling::gattling_increase;
use crate::sim::combat::gattling::gattling_update;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::movement::force_track;
use crate::sim::movement::scatter_cell_objects;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::WorldMap;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gap_generator::toggle_gap_supercharge;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::planning_enter_idle;
use crate::sim::world::world_spawn::building_enter_idle_mode;
pub(crate) use ares_prism_forwarding::ares_prism_breaks_support;
pub(crate) use ares_prism_forwarding::ares_prism_change_owner;
pub(crate) use ares_prism_forwarding::ares_prism_shot_damage_add;

/// An unarmed HasStupidGuardMode building's Guard return (`0x004497F4`).
const STUPID_GUARD_DELAY: i32 = 100;
/// The building anim slots of `ActiveAnim=` and `SpecialAnim=` (Building
/// `+0x55C` + 4 x slot; their names at BuildingType `+0x1018` and `+0x11F4`).
const ACTIVE_ANIM_SLOT: u8 = 3;
const SPECIAL_ANIM_SLOT: u8 = 10;

///4509D0 runs once before Techno AI. The native type/control owner decides
/// Stage/ready, including idle and sale; neither mission steps its own clock.
pub fn update_animation(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some((slot, entity)) = substrate.entities.get_in_hot_slot(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let mission = substrate.entities.mission_at(slot);
    // UpdateAnimation451149 calls the same Building HasTurret query as firing.
    let has_turret = entity
        .building_upgrades()
        .has_turret(object, rules, &*interner);
    let archive_less_sale_length =
        crate::sim::production::archive_less_sale_length(rules.into(), &object.id, entity, mission);
    let now = session.binary_frame() as i32;
    let options = session.game_options();
    if let Some((entity, stage)) = substrate
        .entities
        .get_mut_if_with_stage(id, |entity, stage| {
            entity.building_body_advances(stage, mission, now, has_turret)
        })
    {
        entity.advance_building_body(
            stage,
            mission,
            now,
            archive_less_sale_length,
            has_turret,
            options,
        );
    }
    // 450F9E..451145, between the step and the ready admission, which it
    // does not touch.
    update_super_weapon_anims(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        houses,
        expiry_listeners,
        map,
        dirty_cells,
        power_states,
        super_weapons,
        alpha_shapes,
        id,
        rules,
    );
    // 451234..45128C, the tail before the ready admission: the turret
    // animation in slot 9 takes its frame from the heading.
    // Phobos `BuildingExt::GetTurretFrame` reads the power/stuff state when
    // the hook runs, after the building body step above.
    let low_power = substrate
        .entities
        .get(id)
        .is_some_and(|entity| !entity.building_art.stuff_enabled() || !entity.building_online());
    aim_building_turret_anim(
        &mut substrate.entities,
        &mut substrate.anims,
        session.binary_frame(),
        id,
        has_turret,
        object,
        low_power,
        rules.phobos(),
    );
}

///43FE27's first check requires BState!=0;43FF91's second does not.
pub(super) fn ready_commence(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
    before_techno: bool,
) {
    if before_techno
        && substrate
            .entities
            .get(id)
            .is_none_or(|entity| entity.in_construction_bstate())
    {
        return;
    }
    let _ = substrate.mission_building_ready_commence(id, session.binary_frame());
}

pub(super) fn apply_queued_body(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
) {
    let Some(mission) = substrate.entities.mission(id) else {
        return;
    };
    if let Some((entity, stage)) = substrate
        .entities
        .get_mut_if_with_stage(id, |entity, _| entity.building_body_queued())
    {
        entity.apply_queued_building_body(
            stage,
            mission,
            session.binary_frame() as i32,
            session.game_options(),
        );
    }
}

/// `MissionClass::AI` (`0x005B3060`) for a building (module doc).
pub(super) fn dispatch(sim: &mut Simulation, id: u64, rules: &RuleSet, ctx: &mut ObjectAiCtx<'_>) {
    let Some(mut slot) = sim.substrate.entities.slot_of(id) else {
        return;
    };
    let current = sim.substrate.entities.mission_at(slot).current().known();
    let now = sim.session.binary_frame();
    if rules.phobos()
        && current == Some(MissionType::Repair)
        && {
            let core = sim.substrate.entities.core_at(slot);
            core.status().is_active() && core.is_alive()
        }
        && crate::sim::docking::airfield_reload::periodic_repairs_for_dock(
            sim,
            rules,
            id,
            &mut ctx.effects,
        )
    {
        let Some(refreshed) = sim.substrate.entities.slot_of(id) else {
            return;
        };
        slot = refreshed;
    }
    if !sim.substrate.entities.mission_handler_due_at(slot, now) {
        return;
    }
    if current == Some(MissionType::Selling) {
        // Sell shares the same gate as Construction.
        sim.visit_building_down(id, rules, ctx.overlay_registry, &mut ctx.effects);
        return;
    }
    let delay = match current {
        Some(MissionType::Guard | MissionType::Sticky | MissionType::AreaGuard) => {
            let visit = mission_guard(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                &sim.map,
                &sim.super_weapons,
                &sim.ares_tunnels,
                id,
                rules,
                ctx,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            match visit {
                GuardVisit::Done(delay) => delay,
                GuardVisit::RateTail => {
                    let delay = mission_guard_rate_tail(
                        &mut sim.substrate,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &sim.house_alliances,
                        &mut sim.lifecycle_test_events,
                        &sim.houses,
                        &sim.map,
                        &sim.ares_tunnels,
                        id,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                    delay
                }
            }
        }
        Some(MissionType::Attack) => mission_attack(sim, id, rules, ctx),
        Some(MissionType::Construction) => mission_construction(sim, id, rules, ctx),
        Some(MissionType::Unload) => {
            let delay = match mission_unload(sim, id, rules, ctx) {
                Some(delay) => delay,
                None => return,
            };
            if rules.phobos()
                && crate::sim::no_queue::building_no_queue_up_to_unload(
                    &sim.substrate.entities,
                    &sim.interner,
                    id,
                    rules,
                )
            {
                // Phobos hook 0x44DCB1 overwrites BuildingClass_Mi_Unload's
                // epilogue return after its RNG draw with 0.
                0
            } else {
                delay
            }
        }
        Some(MissionType::Open) => crate::sim::gate_runtime::mission_open(
            sim.object_placement_scope_depth(),
            sim.buildup_bypass_active(),
            &mut sim.substrate,
            &sim.interner,
            &mut sim.scenario_rng,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
        ),
        // BuildingRepair44B780 runs at this visit before the Factory sweep;
        // unsupported repair families leave dispatch with their current owner.
        Some(MissionType::Repair) => match crate::sim::docking::building_dock::mission_repair(
            sim,
            rules,
            id,
            ctx.overlay_registry,
            &mut ctx.effects,
        ) {
            Some(delay) => delay,
            None => return,
        },
        Some(MissionType::Missile) => super::building_missile::mission_missile(sim, id, rules, ctx),
        // Every other slot of the building's table, and no mission (above
        // `0x1F`, `0x005B30BB`), is a MissionClass stub; its Capture, Sabotage
        // and Harvest slots jump to them (`0x0044B760`, `0x0044B770`).
        _ => MISSION_STUB_FRAMES,
    };
    if let Some(mission) = sim.substrate.entities.mission_mut(id) {
        mission.write_dispatch_epilogue(now as i32, delay);
    }
}

/// Original449A50, with the native first-contact calls (vt27465ACB0),
/// queued body handoff and shared445F80 opening, inside this object's visit.
fn mission_construction(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    use crate::sim::building_construction::BuildingBodyMode;
    use crate::sim::radio::{RadioMessage, transmit_to_contact};
    let Some((entity, hot)) = sim.substrate.entities.get_with_hot(id) else {
        return 1;
    };
    let status = hot.mission().handler_state();
    let now = sim.session.binary_frame();
    if status == 0 {
        sim.substrate
            .entities
            .begin_building_body(id, BuildingBodyMode::Construction, now as i32);
        transmit_to_contact(sim, id, RadioMessage::DockApproach, rules, &mut ctx.effects);
        let sound = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| sim.object_type(entity.type_ref(), rules))
            .and_then(|object| object.buildup_sound.as_deref())
            .or(rules.general.construction_sound.as_deref());
        if let Some(sound) = sound {
            let sound_id = sim.interner.intern(sound);
            if let Some(world) = anim_owner_coords(
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                id,
            ) {
                sim.sound_events
                    .emit(crate::sim::world::SimSoundEvent::ObjectSoundStarted {
                        owner: id,
                        sound_id,
                        world,
                    });
            }
        }
        if let Some(mission) = sim.substrate.entities.mission_mut(id) {
            mission.set_handler_state(1);
        }
    } else if status == 1 && entity.building_ready_latch() != 0 {
        transmit_to_contact(sim, id, RadioMessage::DockArrived, rules, &mut ctx.effects);
        transmit_to_contact(sim, id, RadioMessage::Break, rules, &mut ctx.effects);
        sim.substrate
            .entities
            .begin_building_body(id, BuildingBodyMode::Idle, now as i32);
        sim.grand_opening(
            id,
            false,
            false,
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        );
        let facing = sim.substrate.entities.get(id).and_then(|entity| {
            let object = sim.object_type(entity.type_ref(), rules)?;
            if object.laser_fence {
                return None;
            }
            // Phobos `BuildingStartFacing` replaces this ready step's
            // dormant `BuildingType+0xED8` write (`0x00449AFE`) with the
            // ruled direction, which the constructor already put in the
            // body facing; the three hooks keep it through the missions.
            Some(
                if structure_start_facing_applies(object, entity.category(), rules) {
                    sim.substrate
                        .entities
                        .body_facing_dir(id, now)
                        .unwrap_or(crate::rules::object_type::ObjectType::BUILDING_FACING)
                } else {
                    crate::rules::object_type::ObjectType::BUILDING_FACING
                },
            )
        });
        if let Some((entity, mut hot)) = sim.substrate.entities.hot_slot_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                hot.mission_mut(),
                MissionId::from_known(MissionType::Guard),
            );
            if let Some(facing) = facing {
                hot.body_facing_mut().snap(u16::from(facing) << 8, now);
            }
        }
        //465AF0 clears the shared type's loaded Buildup cache in native; VERA
        //keeps immutable retail metadata, while drawing reads BState/Stage.
        sim.sound_events
            .emit(crate::sim::world::SimSoundEvent::ObjectSoundReleased { owner: id });
    }
    1
}

/// `BuildingClass::Mission_Unload` (`0x0044D880`). A building with
/// occupants (`vt+0x408`) first hands every one to `SellBuilding(0, 0)`
/// (`0x0044D89C`). Native admits the shared absorber scan when either
/// `UnitAbsorb=` (`Type+0x16AE`) or `InfantryAbsorb=` (`+0x16AF`) is set
/// (`0x0044D8A7..0x0044D8DF`); the later success tail independently checks
/// `InfantryAbsorb` (`0x0044DBA9..0x0044DBB7`).
///
/// A `WeaponsFactory=` (`+0x16BD`)
/// then takes its own arm; the factory arm below uses the shared Techno Door,
/// Drive track and Unit PerCell owners.
/// Every other building queues Guard
/// (`vt+0x1E8(5, 0)` at `0x0044E379`) and returns 1; a gap generator
/// first toggles its super-charge (`0x0044E29D..0x0044E36B`,
/// [`Simulation::toggle_gap_supercharge`]).
fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> Option<i32> {
    crate::sim::passenger::garrison_eject::sell_building_occupants(
        sim,
        rules,
        id,
        crate::sim::passenger::garrison_eject::GarrisonEjectMode::Release,
        &mut ctx.effects,
    );
    // Ares 3.0 BuildingClass_UnloadPassengers_Unload 100145B0 (hook
    // 0x0044D8A1): a `Hospital=` or `Armory=` building kicks out its first
    // passenger (BuildingExt::KickOutHospitalArmory, `sim::ares_transports`).
    if rules.ares() {
        ares_kick_out_hospital_armory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, &mut ctx.effects);
    }
    // Ares 3.0 100174A0 (hook 0x0044D8A7): a loaded tunnel entrance unloads
    // one member of its owner's network (`sim::ares_tunnel`).
    if rules.ares()
        && let Some((owner, tunnel, member)) =
            crate::sim::transport_unload::ares_tunnel_unload_member(
                &sim.substrate.entities,
                &sim.interner,
                &sim.ares_tunnels,
                rules,
                id,
            )
    {
        crate::sim::transport_unload::ares_tunnel_unload_one(
            sim,
            rules,
            id,
            owner,
            tunnel,
            member,
            &mut ctx.effects,
        );
        return Some(crate::sim::transport_unload::unload_epilogue(
            &mut sim.scenario_rng,
            &sim.substrate,
            rules,
            id,
        ));
    }
    let entity = sim.substrate.entities.get(id)?;
    let object = sim.object_type(entity.type_ref(), rules)?;
    let holds_passengers = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| !cargo.is_empty());
    if (object.infantry_absorb || object.unit_absorb) && holds_passengers {
        return Some(
            crate::sim::transport_unload::building_mission_unload_absorber(
                sim,
                rules,
                id,
                &mut ctx.effects,
            ),
        );
    }
    if object.weapons_factory {
        return Some(mission_factory_unload(sim, id, rules, ctx));
    }
    // Native's absorber arm only runs for an absorb building with cargo; any
    // other loaded building falls through to the DeployFire hook. An empty
    // `Passengers=` capacity never blocks it either.
    let deploy_fire = rules.phobos() && object.building_deploy_fire_admitted();
    toggle_gap_supercharge(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &sim.houses,
        &sim.reveal_viewers,
        &sim.map.resolved_terrain,
        &mut sim.power_states,
        id,
        rules,
    );
    if deploy_fire {
        return Some(mission_building_deploy_fire(sim, id, rules, ctx));
    }
    let now = sim.session.binary_frame();
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &mut sim.substrate.miners,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &readiness,
    );
    Some(1)
}

/// Phobos `BuildingClass_Mission_Unload_DeployFire` (hook `0x0044E371`): after
/// the factory, passenger and GapGenerator arms, a `DeployFire` building fires
/// its `DeployFireWeapon` (or `SelectWeapon` when the type leaves it at -1) at
/// its own cell. `ILLEGAL` and a successful `FireOnce` shot force Guard;
/// every other fire error retries after `DeployFireDelay` or the native
/// `RandomRanged(0, 2) + 14`. The hook's `SkipGameCode` (`0x44E37F`) is the
/// function epilogue, so it skips stock's Queue_Mission(Guard); the mission
/// stays Unload and this returns the delay to the dispatch epilogue.
fn mission_building_deploy_fire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    let Some((deploy_fire_weapon, deploy_fire_delay)) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| sim.object_type(entity.type_ref(), rules))
        .map(|object| (object.deploy_fire_weapon, object.deploy_fire_delay()))
    else {
        force_building_guard(&mut sim.substrate, &sim.session, id);
        return 1;
    };
    let Some((rx, ry)) = sim.substrate.entities.get(id).and_then(|entity| {
        crate::sim::deploy::building_own_map_cell(entity, sim.map.resolved_terrain.as_ref())
    }) else {
        force_building_guard(&mut sim.substrate, &sim.session, id);
        return 1;
    };
    let target = TargetKind::Cell(rx, ry);
    if sim.substrate.entities.attack_target_of(id) != Some(target) {
        let _ = sim.assign_target_represented(id, Some(target), rules, &mut ctx.effects);
    }
    let weapon_index = if deploy_fire_weapon >= 0 {
        deploy_fire_weapon
    } else {
        let selection_world = crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
            houses: &sim.houses,
            bombs: &sim.bombs,
            occupancy: Some(&sim.substrate.occupancy),
        };
        select_weapon(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            id,
            Some(target),
            Some(&selection_world),
        )
    };
    let code = fire_error_at(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        id,
        Some(target),
        weapon_index,
        true,
    );
    if code == FireError::Illegal {
        force_building_guard(&mut sim.substrate, &sim.session, id);
        return 1;
    }
    let fire_once = code == FireError::Ok
        && weapon_at_index(
            &sim.substrate.entities,
            &sim.interner,
            rules,
            id,
            weapon_index,
        )
        .is_some_and(|weapon| weapon.fire_once);
    let fired = if code == FireError::Ok {
        let before = sim.fire_events.len();
        let _ = sim.commit_fire_visit(
            crate::sim::combat::world_fire::FireVisit::Direct {
                id,
                target,
                weapon_index,
            },
            rules,
            ctx.overlay_registry,
            &mut ctx.effects,
        );
        sim.fire_events.len() > before
    } else {
        false
    };
    if fire_once && fired {
        force_building_guard(&mut sim.substrate, &sim.session, id);
        return 1;
    }
    // Phobos returns the delay to the caller, which schedules the next
    // dispatch, instead of stock's epilogue that queues Guard.
    let delay = deploy_fire_delay
        .unwrap_or_else(|| sim.scenario_rng.next_range_u32_inclusive(0, 2) as i32 + 14);
    delay
}

/// `ForceMission(Mission::Guard)` for the ILLEGAL and FireOnce exits: unlike
/// Queue it replaces the current mission without asking Ready_To_Commence.
fn force_building_guard(substrate: &mut ObjectSubstrate, session: &ScenarioSession, id: u64) {
    let _ = substrate.mission_assign_exact(
        id,
        MissionId::from_known(MissionType::Guard),
        session.binary_frame(),
    );
}

///WeaponsFactory arm44DCB9..44E293 of the sole Building44D880 receiver.
///The common Drive product crosses the actual foundation on ForceTrack66;
///Unit PerCell owns clearance8/Scatter, and the producer's tether controls
///closing. Native frame/timer/track/RNG controls: unit_unlimbo continuation.
fn mission_factory_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    use crate::sim::door::DoorPhase;
    let Some((entity, hot)) = sim.substrate.entities.get_with_hot(id) else {
        return 0;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let status = hot.mission().handler_state();
    let now = sim.session.binary_frame();
    let ticks = object.deploy_time_ticks;
    let naval = object.naval;
    let phase = entity.door_phase();
    let contact = entity.seldom.radio_contacts.slot(0);
    let tethered = entity.seldom.tether.partner().is_some();
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let track = crate::sim::movement::factory_exit_track_coordinate(location, object);
    let damaged = requested_damage_state(
        hot.health(),
        object.strength,
        rules.general.condition_yellow,
    );
    match status {
        0 => {
            //44DD56..44DD75: contact0 queues Guard and Commences before
            //the producer opens its own Door and publishes state1 (4 naval).
            if let Some(product) = contact {
                queue_and_commence(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    product,
                    MissionType::Guard,
                    rules,
                );
            }
            // VERA: the Unload keeps this art choice until its door has closed
            // (BuildingArt::factory_unload_roof); gamemd's DrawIt re-reads
            // contact 0 every frame (0x0043D33F).
            let roof = contact
                .and_then(|product| sim.substrate.entities.get(product))
                .and_then(|product| sim.object_type(product.type_ref(), rules))
                .is_some_and(|product| product.jumpjet || product.balloon_hover);
            let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
            entity.building_art.set_factory_unload_roof(roof);
            entity.open_door(ticks, now);
            mission.set_handler_state(if naval { 4 } else { 1 });
            //44DDBF/44DE16: use the existing animation lifetime owner. The
            //original ART readers leave both names empty for stock GAWEAP.
            sim.clear_building_anim_slot(id, 18);
            let _ = sim.set_building_anim_slot(id, 8, damaged, false, 0, rules);
            //Draw-dirty and activation sound remain presentation dependencies.
        }
        1 if phobos_skips_exit_bib(&sim.substrate.entities, &sim.interner, id, rules) => {
            let mission = sim.substrate.entities.mission_mut(id).unwrap();
            mission.set_handler_state(2);
        }
        1 => {
            let busy = clear_factory_exit_bib(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.interner,
                &sim.houses,
                id,
                track,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            if !busy {
                //44DE3C: no synchronous early fallthrough into state2.
                sim.substrate
                    .entities
                    .mission_mut(id)
                    .unwrap()
                    .set_handler_state(2);
            }
        }
        2 if phase == DoorPhase::OpenStable => {
            if let Some(product) = contact {
                let _ = mission_queue_exact(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.miners,
                    &sim.interner,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.session.binary_frame(),
                    product,
                    MissionId::from_known(MissionType::Move),
                    0,
                    now,
                    &LiveReadyInputProvider { rules },
                );
                use crate::rules::locomotor_type::LocomotorKind;
                let active = sim
                    .substrate
                    .entities
                    .get(product)
                    .and_then(|unit| unit.locomotor.as_ref())
                    .map(|loco| loco.active_kind());
                //44DED8..44DF1A dispatch on the active locomotor's CLSID.
                //44DF72..44DFA4: a Drive product runs track 0x42 out of the
                //bay. 44DFAD..44E163: a Teleport one (the Chrono Miner) or a
                //Tunnel one (44DEDD; no retail type) first takes a Drive
                //piggyback over it, then runs the same track. For Teleport
                //that is the Unit setter's own install. Native ends a carried
                //piggyback when Is_Piggybacking (IPiggyback vt+0x1C) holds,
                //where the shared install asks Is_Ok_To_End; a product fresh
                //from the factory carries none, and Tunnel has no IPiggyback.
                //The no-IPiggyback C4 arm (44E165) is dead: Drive implements it.
                if let Some(unit) = sim.substrate.entities.get_mut(product) {
                    match active {
                        Some(LocomotorKind::Teleport) => {
                            crate::sim::movement::locomotor_owner::begin_drive_for_teleporter(
                                unit, now,
                            );
                        }
                        Some(LocomotorKind::Tunnel) => {
                            if let Some(locomotor) = unit.locomotor.as_mut() {
                                locomotor.begin_piggyback(LocomotorKind::Drive, now);
                            }
                        }
                        _ => {}
                    }
                }
                let drive = sim
                    .substrate
                    .entities
                    .get(product)
                    .and_then(|unit| unit.locomotor.as_ref())
                    .is_some_and(|loco| loco.active_kind() == LocomotorKind::Drive);
                if drive {
                    force_track(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &mut sim.substrate,
                        &sim.map.path_grid,
                        &sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        sim.map.overlay_grid.as_ref(),
                        product,
                        0x42,
                        track,
                        rules,
                        ctx.overlay_registry,
                    );
                    sim.apply_call_follow_ups(rules, &mut ctx.effects);
                } else {
                    //44DF1C: any other locomotor takes the Cell beyond the bay.
                    let cell = crate::sim::movement::war_factory_exit_cell(location, rules.ra2());
                    sim.set_unit_destination(
                        product,
                        crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                        rules,
                        true,
                        &mut ctx.effects,
                    );
                }
                if let Some(product) = sim.substrate.entities.get_mut(product) {
                    //44E1B8 dispatches the existing Foot4D3710 owner.
                    product
                        .foot_speed
                        .set_speed_fraction(crate::util::fixed_math::SIM_HALF);
                }
                sim.substrate
                    .entities
                    .mission_mut(id)
                    .unwrap()
                    .set_handler_state(3);
            } else {
                let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
                entity.close_door(ticks, now);
                mission.set_handler_state(4);
            }
        }
        3 if tethered && rules.phobos() => {
            restart_stopped_product(sim, id, contact, track, rules, &mut ctx.effects);
        }
        3 if !tethered => {
            let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
            entity.close_door(ticks, now);
            mission.set_handler_state(4);
        }
        4 if phase == DoorPhase::ClosedStable || naval => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity.building_art.clear_factory_unload_roof();
            }
            building_enter_idle_mode(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                sim.object_placement_scope.depth(),
                sim.buildup_bypass,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                false,
                rules,
            );
            if rules.phobos() {
                unload_stuck_vehicle(sim, id, rules, &mut ctx.effects);
            }
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Unload,
    )
}

///Building449540: ask the head Cell's nearest object excluding the producer.
///A busy head is scattered synchronously (`Scatter_Objects(null, 1, 1, 0)`,
///`0x00449626`), then each of its eight neighbours (`Adjacent_Cell`
///`0x00481810` from North) holding an object other than the producer scatters
///away from the head's centre (`0x0044962F..0x0044968F`), and the handler
///remains at state1. The empty-head path executes no Scatter and advances on
///its next dispatch.
///
///The head's Scatters are left for the world caller, and the neighbours'
///pass behind them ([`CallFollowUp::ExitBibNeighbours`]): it reads the
///neighbours after those Scatters, as gamemd does, since a Teleport man's
///immediate Process (`0x0051D478`) can carry him into one.
///
///[`CallFollowUp::ExitBibNeighbours`]: crate::sim::world::CallFollowUp::ExitBibNeighbours
fn clear_factory_exit_bib(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    producer: u64,
    track: crate::sim::components::DriveCoord,
    rules: &RuleSet,
) -> bool {
    let head = ((track.x / 256) as i16, (track.y / 256) as i16);
    let Some(cell) = exit_bib_busy(occupancy, entities, producer, head) else {
        return false;
    };
    scatter_cell_objects(
        occupancy,
        entities,
        &mut *call_follow_ups,
        interner,
        houses,
        cell,
        crate::sim::movement::locomotor::MovementLayer::Ground,
        None,
        crate::sim::movement::CellScatter::Insist,
        rules,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::ExitBibNeighbours { producer, cell });
    true
}

/// Phobos `0x0044955D`, before [`clear_factory_exit_bib`] in each of its
/// callers: the bib counts as clear, and nothing on it scatters, unless the
/// producer's first contact is there to drive over it. A `JumpJet=` type with
/// `BalloonHover=` flies out.
fn phobos_skips_exit_bib(
    entities: &EntityStore,
    interner: &StringInterner,
    producer: u64,
    rules: &RuleSet,
) -> bool {
    rules.phobos()
        && entities
            .get(producer)
            .and_then(|producer| producer.seldom.radio_contacts.slot(0))
            .and_then(|product| entities.get(product))
            .is_none_or(|product| {
                interner
                    .object_type(product.type_ref(), rules)
                    .is_some_and(|ty| ty.jumpjet && ty.balloon_hover)
            })
}

/// Phobos `0x0044E202`, on each Unload visit while the product is still
/// tethered: one whose locomotor has no destination is sent on, after
/// another clear of the bib. It gets the door Cell, or the Cell beyond it if
/// the door Cell already is its NavCom, since a hover vehicle may stop one
/// Cell short.
fn restart_stopped_product(
    sim: &mut Simulation,
    producer: u64,
    product: Option<u64>,
    track: crate::sim::components::DriveCoord,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    use crate::sim::components::NavTargetRef;
    let Some(product) = product.filter(|&product| {
        sim.substrate
            .entities
            .get(product)
            .is_some_and(|unit| {
                let blocks_landing =
                    sim.substrate.entities.flight_attitude(product).blocks_landing();
                unit.category().is_unit() && has_no_destination(unit, blocks_landing)
            })
    }) else {
        return;
    };
    if !phobos_skips_exit_bib(&sim.substrate.entities, &sim.interner, producer, rules) {
        clear_factory_exit_bib(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.houses,
            producer,
            track,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    let (x, y) = ((track.x / 256) as u16, (track.y / 256) as u16);
    let door = NavTargetRef::cell(x, y);
    let at_door = sim
        .substrate
        .entities
        .get(product)
        .is_some_and(|unit| unit.navigation.nav_com() == Some(door));
    let destination = if at_door {
        NavTargetRef::cell(x.wrapping_add(1), y)
    } else {
        door
    };
    sim.set_unit_destination(product, destination, rules, true, effects);
}

/// Phobos `KickOutStuckUnits` (`0x0044E260`), once an Unload has ended: the
/// first own vehicle standing between the door and the exit Cell, from the
/// door inward, is linked again and the factory queues another Unload for
/// it. One vehicle at a time; whether the link was accepted does not matter.
fn unload_stuck_vehicle(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) {
    use crate::sim::radio::{RadioMessage, RadioPayload};
    let Some(unit) = stuck_vehicle(
        &sim.substrate,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        id,
        rules,
    ) else {
        return;
    };
    crate::sim::radio::transmit(
        sim,
        id,
        unit,
        RadioMessage::Hello,
        RadioPayload::default(),
        rules,
        effects,
    );
    let now = sim.session.binary_frame();
    let _ = sim.mission_queue_exact(
        id,
        MissionId::from_known(MissionType::Unload),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// The vehicle [`unload_stuck_vehicle`] takes: on the row of the exit Cell,
/// from two Cells inside the foundation's far edge back to the exit Cell, the
/// first own Unit in Cell order without a locomotor destination, zero to one
/// level above the ground.
fn stuck_vehicle(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    use crate::sim::movement::{self, ground_pose};
    let (factory, status) = substrate.entities.get_with_status(id)?;
    let ty = interner.object_type(factory.type_ref(), rules)?;
    let location = ground_pose::position_world_coord(&factory.position);
    let exit = movement::building_exit_coordinate(location, ty, || {
        ground_pose::object_get_coords(factory, status.on_bridge(), terrain)
    });
    let (exit_x, y) = movement::coord_cell(exit);
    let door_x = location.x / 256 + crate::sim::ai_base_site::foundation_size(ty).0 - 2;
    let is_stuck = |&unit: &u64| {
        let blocks_landing = substrate.entities.flight_attitude(unit).blocks_landing();
        let Some((unit, status)) = substrate.entities.get_with_status(unit) else {
            return false;
        };
        let height = movement::air_movement::current_fly_height(unit, status.on_bridge(), terrain);
        unit.category().is_unit()
            && unit.owner() == factory.owner()
            && has_no_destination(unit, blocks_landing)
            && (0..=crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).contains(&height)
    };
    // The door's Cell is read even where the exit lies beyond it.
    let row = i32::from(exit_x).min(door_x)..=door_x;
    row.rev().find_map(|x| {
        let cell = substrate
            .occupancy
            .get(u16::try_from(x).ok()?, u16::try_from(y).ok()?)?;
        cell.iter_layer(movement::locomotor::MovementLayer::Ground)
            .map(|entry| entry.entity_id)
            .find(is_stuck)
    })
}

/// Whether the locomotor's `Destination` (ILocomotion+14) is null. A Teleport
/// one at rest answers its own place, so a resting Chrono Miner never counts.
fn has_no_destination(
    unit: &crate::sim::game_entity::GameEntity,
    blocks_landing: bool,
) -> bool {
    crate::sim::movement::motion_query::destination(unit, blocks_landing)
        .is_some_and(|to| (to.x, to.y, to.z) == (0, 0, 0))
}

/// The bib clear's test of one Cell (`0x0044956B`, `0x0044963A`): its
/// nearest ground object other than `producer`, by Find_Nearest_Object
/// (`0x0047C3D0`). A negative word misses the map: the shared dummy holds
/// no object.
fn exit_bib_busy(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    producer: u64,
    (x, y): (i16, i16),
) -> Option<(u16, u16)> {
    let cell = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    nearest_cell_object(
        occupancy,
        entities,
        cell,
        crate::sim::movement::locomotor::MovementLayer::Ground,
        Some(producer),
    )
    .map(|_| cell)
}

/// Scatter one neighbour of `cell` (direction `(dx, dy)`) away from the head
/// cell's centre at Z 0 (`0x0044962F..0x0044968F`) if it holds an object other
/// than `producer`. Returns whether any scatter follow-ups were queued.
pub(crate) fn scatter_exit_bib_neighbour(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut crate::sim::world::CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    producer: u64,
    cell: (u16, u16),
    (dx, dy): (i32, i32),
    rules: &RuleSet,
) -> bool {
    let head = (cell.0 as i16, cell.1 as i16);
    let Some(neighbour) = exit_bib_busy(
        occupancy,
        entities,
        producer,
        (
            head.0.wrapping_add(dx as i16),
            head.1.wrapping_add(dy as i16),
        ),
    ) else {
        return false;
    };
    let centre = crate::sim::components::DriveCoord::cell(cell.0, cell.1, 0);
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        neighbour,
        crate::sim::movement::locomotor::MovementLayer::Ground,
        Some(centre),
        crate::sim::movement::CellScatter::Insist,
        rules,
    );
    true
}

/// `Queue_Mission(mission, false)` then Commence, as both handlers switch
/// missions (`0x00449792`/`0x0044979C`, `0x0044B13E`/`0x0044B148`) and
/// `SuperClass::Launch` starts a silo's Missile (`0x006CDDAD`/`0x006CDDB7`).
pub(crate) fn queue_and_commence(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let readiness = LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        now,
        &readiness,
    );
    let _ = substrate.mission_commence_exact(id, now);
}

/// `ftol(rate x 900) + RandomRanged(0, 2)` on the Scenario stream, the rate
/// being the MissionControl entry of the building's current mission
/// (`0x005B3A00`).
fn rate_delay(scenario_rng: &mut SimRng, frames: i32, multiplier: i32) -> i32 {
    let base = frames;
    let jitter = scenario_rng.next_range_u32_inclusive(0, 2) as i32;
    base.wrapping_mul(multiplier).wrapping_add(jitter)
}

/// Where [`mission_guard`] left `BuildingClass::Mission_Guard`.
pub enum GuardVisit {
    /// It returned this delay.
    Done(i32),
    /// It goes on to the reload query and the Rate tail
    /// ([`mission_guard_rate_tail`]) once the notes its bib clear left have
    /// applied, as gamemd Scatters before them.
    RateTail,
}

/// `BuildingClass::Mission_Guard` (`0x004496B0`) up to the reload query
/// (`0x00449970`).
pub fn mission_guard(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    map: &WorldMap,
    super_weapons: &SuperWeapons,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> GuardVisit {
    // The head (`0x004496C1..0x004496DF`), armed or not, before anything else
    // the handler reads or draws.
    gattling_step(
        &mut *substrate,
        interner,
        session,
        &mut *main_rng,
        fog,
        alliances,
        &mut *sounds,
        houses,
        map.resolved_terrain.as_ref(),
        super_weapons,
        id,
        rules,
        StageCall::Update,
        &mut ctx.effects,
    );
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return GuardVisit::Done(0);
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return GuardVisit::Done(0);
    };
    let current = hot
        .mission()
        .current()
        .known()
        .unwrap_or(MissionType::Guard);
    // vt+0x2AC, `BuildingClass::Is_Armed 0x00458DB0`.
    if combat_weapon::is_armed(entity, obj, &substrate.entities, rules, interner) {
        let empty_garrison = obj.can_be_occupied && entity.passenger_role().occupants().is_empty();
        let has_target = substrate.entities.attack_target_of(id).is_some();
        if let Some(entity) = substrate.entities.get_mut(id) {
            // `0x00449701`.
            entity.mission_leaf.set_building_ready_latch(1);
        }
        if !obj.emp_pulse_cannon && !empty_garrison && has_target {
            queue_and_commence(
                &mut *substrate,
                interner,
                houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                id,
                MissionType::Attack,
                rules,
            );
            return GuardVisit::Done(1);
        }
        // Phobos hook 0x4496FB (`Ext/Building/Hooks.cpp:1278..1312`): the
        // armed return reads the type's `GuardRetryDelay=` (a
        // `Nullable<PartialVector2D<int>>`), falls back to
        // `[General] BuildingGuardRetryDelay=`, and only when neither is set
        // runs the stock `AARate * 900 + Random(0, 2)`. A single value draws
        // nothing; a range draws the Scenario RNG.
        let custom_retry = if rules.phobos() {
            obj.guard_retry_delay()
                .or(rules.phobos_globals.building_guard_retry_delay)
        } else {
            None
        };
        if let Some(range) = custom_retry {
            return GuardVisit::Done(if range.is_single() {
                range.low
            } else {
                rng.next_range_i32_inclusive(range.low, range.high)
            });
        }
        // `0x004497AF..0x004497DA`: the AARate delay.
        let frames = rules.mission_control.aa_rate_frames(current);
        return GuardVisit::Done(rate_delay(&mut *rng, frames, 1));
    }
    if obj.has_stupid_guard_mode {
        return GuardVisit::Done(STUPID_GUARD_DELAY);
    }
    let status = hot.mission().handler_state();
    if status == 0
        && let Some((entity, mut hot)) = substrate.entities.hot_slot_mut(id)
    {
        // `0x0044995D..0x00449966`: the idle body, then status 1.
        let (stage, mission) = hot.stage_and_mission_mut();
        entity.begin_building_body(
            stage,
            *mission,
            crate::sim::building_construction::BuildingBodyMode::Idle,
            session.binary_frame() as i32,
        );
        mission.set_handler_state(1);
    }
    // `0x00449817..0x00449833`: UnitRepair, UnitReload or Bunker
    // (`+0x16A9/+0x16AA/+0x16AB`) takes the contact arm.
    if status == 1
        && (obj.unit_repair || obj.unit_reload || obj.bunker)
        && let Some(depot) = substrate.entities.get(id)
    {
        //449839..44994A: scan contacts in slot order, raw GetCoords 3D
        //distance <64 (no Building foundation discount), then NEED_MOVE;
        //on ROGER queue Repair and return 1 with no Scenario draw. Each
        //NEED_MOVE runs the contact's receivers, so the scan walks the
        //contacts as they stood when it began.
        let contacts: Vec<_> = depot.seldom.radio_contacts.iter_live().collect();
        for contact in contacts {
            let Some((unit, unit_hot)) = substrate.entities.get_with_hot(contact) else {
                continue;
            };
            let unit_status = unit_hot.status();
            // Phobos `BuildingClass_Mission_Guard_UnitReload` (hook
            // `0x44985B`): an aircraft on the ground skips the Enter and
            // distance checks, so NEED_MOVE alone decides for it.
            let grounded_aircraft = rules.phobos()
                && obj.unit_reload
                && unit.category().is_aircraft()
                && !crate::sim::movement::air_movement::is_high_flying(
                    unit,
                    unit_status,
                    map.resolved_terrain.as_ref(),
                    Some((rules, interner)),
                );
            if !grounded_aircraft
                && unit_hot.mission().effective() != MissionId::from_known(MissionType::Enter)
            {
                continue;
            }
            let Some((depot, depot_status)) = substrate.entities.get_with_status(id) else {
                break;
            };
            let center = crate::sim::movement::ground_pose::object_get_coords(
                depot,
                depot_status.on_bridge(),
                map.resolved_terrain.as_ref(),
            );
            let position = crate::sim::movement::ground_pose::object_get_coords(
                unit,
                unit_status.on_bridge(),
                map.resolved_terrain.as_ref(),
            );
            if !grounded_aircraft
                && crate::util::native_x87::distance_3d_leptons(
                    [center.x, center.z, center.y],
                    [position.x, position.z, position.y],
                ) >= 64
            {
                continue;
            }
            if crate::sim::radio::transmit_object_message(
                &mut *substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                contact,
                crate::sim::radio::RadioMessage::NeedToMove,
                crate::sim::radio::RadioPayload::default(),
                rules,
            ) == crate::sim::radio::RadioResponse::Roger
            {
                let _ = mission_queue_exact(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &mut substrate.miners,
                    interner,
                    houses,
                    map.resolved_terrain.as_ref(),
                    session.binary_frame(),
                    id,
                    MissionId::from_known(MissionType::Repair),
                    0,
                    session.binary_frame(),
                    &LiveReadyInputProvider { rules },
                );
                return GuardVisit::Done(1);
            }
        }
    }
    //449929..449940: after status1's contact scan, re-read the factory type
    //and clear its bib through the same449540 owner as Unload. Ignore its
    //answer: Guard remains in status1 even when the head is already clear.
    //The bib's Scatters and its neighbours' pass are notes the dispatch
    //applies before the tail.
    if status == 1
        && let Some(entity) = substrate.entities.get(id)
        && let Some(object) = interner.object_type(entity.type_ref(), rules)
        && object.weapons_factory
        && !phobos_skips_exit_bib(&substrate.entities, interner, id, rules)
    {
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let track = crate::sim::movement::factory_exit_track_coordinate(location, object);
        clear_factory_exit_bib(
            &substrate.occupancy,
            &substrate.entities,
            &mut substrate.call_follow_ups,
            interner,
            houses,
            id,
            track,
            rules,
        );
    }
    GuardVisit::RateTail
}

/// `BuildingClass::Mission_Guard`'s tail (`0x00449970..0x00449A36`): the
/// reload query, then the Rate draw.
pub fn mission_guard_rate_tail(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    map: &WorldMap,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some((entity, hot)) = substrate.entities.get_with_hot(id) else {
        return 0;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let current = hot
        .mission()
        .current()
        .known()
        .unwrap_or(MissionType::Guard);
    // `0x00449970..0x004499B5`, reached from every status: a UnitReload
    // type in radio contact (`0x0065AE30`, any slot filled) asks its first
    // contact QUERY_RELOADED 0x1D (vt+0x274, `0x0065ACB0`: slot 0 only, 0
    // when it is empty); unless that is ROGER it sends NEED_TO_MOVE 0x13 the
    // same way, and on ROGER queues Repair without Commence (vt+0x1E8). It
    // falls through to the Rate tail and its draw either way.
    if obj.unit_reload
        && substrate
            .entities
            .get(id)
            .is_some_and(|entity| !entity.seldom.radio_contacts.is_empty())
    {
        use crate::sim::radio::{RadioMessage, RadioResponse};
        if crate::sim::radio::transmit_object_message_to_contact(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            RadioMessage::QueryReloaded,
            rules,
        ) != RadioResponse::Roger
            && crate::sim::radio::transmit_object_message_to_contact(
                &mut *substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                &mut *lifecycle_test_events,
                id,
                RadioMessage::NeedToMove,
                rules,
            ) == RadioResponse::Roger
        {
            let _ = mission_queue_exact(
                &substrate.occupancy,
                &mut substrate.entities,
                &mut substrate.miners,
                interner,
                houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                id,
                MissionId::from_known(MissionType::Repair),
                0,
                session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
        }
    }
    // `0x004499BB..0x00449A36`: Rate for a depot, three times it otherwise.
    let frames = rules.mission_control.rate_frames(current);
    rate_delay(&mut *rng, frames, if obj.unit_repair { 1 } else { 3 })
}

/// `BuildingClass::Mission_Attack` (`0x0044ACF0`).
fn mission_attack(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    let prelude = attack_prelude(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.bombs,
        &sim.map,
        &mut sim.planning,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, &mut ctx.effects);
    let Some((target, weapon)) = prelude else {
        return 1;
    };
    let mut code = fire_error_at(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        rules,
        id,
        Some(target),
        weapon,
        true,
    );
    if code == FireError::Facing
        && voxel_turret_snaps(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            rules,
            target,
        )
    {
        code = fire_error_at(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.spawn_managers,
            &sim.bombs,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            rules,
            id,
            Some(target),
            weapon,
            true,
        );
    }
    attack_arm(sim, id, rules, target, weapon, code, ctx)
}

/// Mission_Attack up to its GetFireError (`0x0044B00F`): with no target, the
/// null-target tail (`0x0044AF86..0x0044AFE0`, `+0x664 = 0` at `0x0044AF9F`),
/// which answers `None`;
/// otherwise SelectWeapon (`0x0044AFF2`) and `+0x6DD = 1` (`0x0044B008`),
/// answering the target and weapon.
pub fn attack_prelude(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &crate::sim::bomb::BombList,
    map: &WorldMap,
    planning: &mut PlanningState,
    id: u64,
    rules: &RuleSet,
) -> Option<(TargetKind, i32)> {
    let _ = substrate.entities.get(id)?;
    let Some(target) = substrate.entities.attack_target_of(id) else {
        let _ = crate::sim::mission::authority::leave_target_represented(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            None,
            rules,
            true,
        );
        clear_support_count(&mut *substrate, id);
        //44AFA5..44AFB1: the warp-in readiness gate precedes705D60 ->6385C0.
        planning_enter_idle(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            interner,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            &mut *planning,
            id,
            rules,
            true,
        );
        if !waits(&substrate.entities, id) {
            queue_and_commence(
                &mut *substrate,
                interner,
                houses,
                map.resolved_terrain.as_ref(),
                session.binary_frame(),
                id,
                MissionType::Guard,
                rules,
            );
        }
        return None;
    };
    let weapon = select_weapon(
        &substrate.entities,
        interner,
        terrain_objects,
        alliances,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(
            &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(&substrate.occupancy),
            },
        ),
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.mission_leaf.set_building_ready_latch(1);
    }
    Some((target, weapon))
}

/// Mission_Attack's arm for GetFireError's `code` (the table at
/// `0x0044B728`): its actions, then its return.
pub fn attack_arm(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
    weapon: i32,
    code: FireError,
    ctx: &mut ObjectAiCtx<'_>,
) -> i32 {
    match code {
        FireError::Ok => {
            // Phobos `BuildingClass_Mission_Attack_TurretAnim` (`0x44B6C7`):
            // start the firing block before the native FireAt call at
            // `0x44B6D0`, which `fire_arm` makes. A delayed-fire weapon that
            // skips FireAt still shows its pre-fire frames.
            begin_building_turret_anim_firing(&mut sim.substrate, &sim.interner, rules, id);
            fire_arm(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.expiry_listeners,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                rules,
                target,
                weapon,
                ctx,
            );
            sim.apply_call_follow_ups(rules, &mut ctx.effects);
            // The tail every OK arm reaches (`0x0044B6D6..0x0044B724`).
            if !gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Increase,
                &mut ctx.effects,
            ) {
                advance_turret_anim(&mut sim.substrate, id);
            }
            1
        }
        // `0x0044B0DE`: the drop tail (`+0x664 = 0` at `0x0044B0ED`).
        FireError::Ammo | FireError::Illegal | FireError::Cant | FireError::Range => {
            let _ = sim.assign_target_represented(id, None, rules, &mut ctx.effects);
            clear_support_count(&mut sim.substrate, id);
            //44B0F3..44B0FF: retain the Wait queued by planned dispatch.
            planning_enter_idle(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.substrate.miners,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.planning,
                id,
                rules,
                true,
            );
            if waits(&sim.substrate.entities, id) {
                return 1;
            }
            // `0x0044B113..0x0044B131`, before Commence zeroes the count.
            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            queue_and_commence(
                &mut sim.substrate,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                MissionType::Guard,
                rules,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }
        // `0x0044B187` and `0x0044B1DE`: after Set_Desired, a Gattling type
        // charges (`0x0044B1C6`, `0x0044B21D`); any other keeps the count, and
        // on REARM advances `+0x148` (`0x0044B235..0x0044B23C`).
        FireError::Facing | FireError::Rearm => {
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            if !gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Increase,
                &mut ctx.effects,
            ) && code == FireError::Rearm
            {
                advance_turret_anim(&mut sim.substrate, id);
            }
            2
        }
        // `0x0044B284`: uncloak, a Gattling type's decay (`0x0044B2AC`), then
        // the `0x0044B14E` tail.
        FireError::Cloaked => {
            crate::sim::combat::world_fire::start_uncloaking_to_fire(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.receiver_fixture,
                &mut sim.sound_events,
                rules,
                id,
            );
            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }
        // `0x0044B24F`: a Gattling type decays (`0x0044B26C`); any other
        // keeps the count.
        FireError::Busy => {
            gattling_step(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.main_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                id,
                rules,
                StageCall::Update,
                &mut ctx.effects,
            );
            1
        }
        // Codes 4, 7 and above 10 (`0x0044B14E`).
        FireError::Rotating | FireError::Moving | FireError::MustDeploy => {
            aim_turret(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
                target,
            );
            clear_ai_counter(&mut sim.substrate, id);
            1
        }
    }
}

/// `Get_Mission() == Wait` (vt+0x184, `0x0044AFBA`/`0x0044B108`): the current
/// mission, else the queued one.
fn waits(entities: &EntityStore, id: u64) -> bool {
    entities.mission(id).is_some_and(|mission| {
        mission.effective() == MissionId::from_known(MissionType::Deliberate)
    })
}

/// `+0x664 = 0`, the Prism support count, after both tails' SetTarget(0).
fn clear_support_count(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.building.prism_support_count.reset();
    }
}

/// `+0xC4 = 0`: Mission_Attack's zeroes (`0x0044B131`, `0x0044B174`,
/// `0x0044B1CB`, `0x0044B222`, `0x0044B271`, `0x0044B2B1`, `0x0044B6F4`) and
/// Mission_Guard's (`0x004496DF`).
fn clear_ai_counter(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(mission) = substrate.entities.mission_mut(id) {
        mission.clear_ai_counter();
    }
}

/// Whether the building's type is a Gattling one (TechnoType `+0xCD5`).
fn is_gattling(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|obj| obj.is_gattling)
    })
}

/// A Gattling type's stage call with the mission's `+0xC4` count, then
/// `+0xC4 = 0`, as both handlers make it. Answers whether the type is a
/// Gattling one; any other makes no call and keeps the count.
/// `BuildingClass::Mission_Guard @ 0x004496B0`'s head (`0x004496C1..0x004496DF`) and
/// `Mission_Attack @ 0x0044ACF0`'s Gattling calls (`0x0044B1C6`, `0x0044B26C`, ...).
fn gattling_step(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    main_rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    call: StageCall,
    effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    if !is_gattling(&substrate.entities, interner, id, rules) {
        return false;
    }
    let Some(ticks) = substrate
        .entities
        .mission_ai_counter(id)
        .map(|count| count as i32)
    else {
        return false;
    };
    match call {
        StageCall::Increase => gattling_increase(
            &mut substrate.entities,
            interner,
            session,
            main_rng,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            rules,
            ticks,
            effects,
        ),
        StageCall::Update => gattling_update(
            &mut substrate.entities,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            rules,
            ticks,
            effects,
        ),
    }
    clear_ai_counter(&mut *substrate, id);
    true
}

/// `+0x148 += 1`, the voxel turret's animation counter.
/// `BuildingClass::Mission_Attack @ 0x0044ACF0` for a non-Gattling type: the OK tail
/// (`0x0044B6D6..0x0044B724`) and REARM (`0x0044B235..0x0044B23C`).
fn advance_turret_anim(substrate: &mut ObjectSubstrate, id: u64) {
    if let Some(counter) = substrate.entities.turret_anim_frame_mut(id) {
        counter.advance();
    }
}

/// BuildingClass::Update's Gattling block once the Techno AI has returned
/// with the building alive (`0x0043FE5B`; a dead one returns from the Update),
/// with the generic zero-Ammo refill between its two Gattling arms:
/// - a value above 0 advances `+0x148` (`0x0043FE69..0x0043FE88`);
/// - unless the building's mission, else its queued one, is Attack
///   (`0x0043FEBE..0x0043FECB`): the idle decay
///   ([`crate::sim::combat::gattling::GattlingState::idle_decay`]) once more
///   than `GuardAreaTargetingDelay + 5` frames have passed since the last
///   shot (`0x0043FEE9..0x0043FF67`: `Frame - LastFireFrame`, signed, whatever
///   the target), then `+0x148` again while the value is above 0
///   (`0x0043FF6C..0x0043FF8B`).
pub fn gattling_idle(
    interner: &StringInterner,
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    id: u64,
    rules: &RuleSet,
) {
    if !super::ai_alive(&*substrate, id) {
        return;
    }
    let Some(obj) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    let now = session.binary_frame() as i32;
    let refills = !obj.hospital && !obj.armory();
    let last_fire_frame = if obj.is_gattling {
        substrate
            .entities
            .last_fire_frame(id)
            .map_or(-1, |frame| frame.frame())
    } else {
        -1
    };
    let effective_mission = substrate.entities.mission(id).map(|m| m.effective());
    // Ares 3.0 BuildingClass_Update_Reload (100478E0, hook 0x43FE8E) calls
    // TechnoClass::Reload (vt+0x424) with its clock and ReloadAmount. Run it
    // through the Phobos shared-ammo hook before the Gattling arms; the
    // `get_mut_if` guard below admits every refilling type when Ares plays.
    if refills && rules.ares() && substrate.entities.get(id).is_some() {
        crate::sim::transport_reloaders::reload_techno_ammo_with_shared(
            &mut substrate.entities,
            interner,
            rules,
            id,
            now,
        );
    }
    let mut advance_anim_steps = 0u8;
    // Only a Gattling type, or an empty count it refills, changes anything.
    // Ares reloads by its own clock, so there every refilling type is taken.
    // Pre-decay value, read from the column before the hand-out: reads
    // never wake, and the decay below runs only after the borrow drops.
    let pre_decay_positive = obj.is_gattling && substrate.entities.gattling(id).value() > 0;
    // Building Update43FE8E..43FEB8: after TechnoAI/mission and the first
    // Gattling step, exactly zero refills from the live type. No timer or
    // rearm mutation; Hospital/Armory retain their depleted count.
    // Ares 3.0 BuildingClass_Update_Reload (100478E0, hook 0x43FE8E) calls
    // TechnoClass::Reload (vt+0x424) there instead, with its clock and
    // `ReloadAmount`.
    let elite = {
        let Some(entity) = substrate.entities.get_mut_if(id, |entity| {
            obj.is_gattling
                || (refills && (rules.ares() || entity.ammo().is_some_and(TechnoAmmo::is_empty)))
        }) else {
            return;
        };
        if pre_decay_positive {
            advance_anim_steps += 1;
        }
        if refills && !rules.ares() {
            if let Some(ammo) = entity.ammo_mut() {
                ammo.refill_empty_from_type(obj.ammo);
            }
        }
        is_elite(entity)
    };
    if obj.is_gattling && effective_mission != Some(MissionId::from_known(MissionType::Attack)) {
        let since = now.wrapping_sub(last_fire_frame as i32);
        let mut post_positive = pre_decay_positive;
        if since > rules.general.guard_area_targeting_delay.wrapping_add(5) {
            let ammo = substrate
                .entities
                .get(id)
                .map(|entity| entity.ammo_current())
                .unwrap_or(-1);
            post_positive = if rules.phobos() {
                let settings = obj.phobos_rate_down;
                substrate.entities.idle_decay_gattling_phobos(
                    id,
                    &obj.gattling_stages,
                    elite,
                    &settings,
                    ammo,
                )
            } else {
                substrate
                    .entities
                    .idle_decay_gattling(id, &obj.gattling_stages, elite)
            };
        }
        if post_positive {
            advance_anim_steps += 1;
        }
    }
    if advance_anim_steps != 0
        && let Some(counter) = substrate.entities.turret_anim_frame_mut(id)
    {
        for _ in 0..advance_anim_steps {
            counter.advance();
        }
    }
}

/// The OK arm (`0x0044B2BC`): an installed slot-0 upgrade first decides
/// whether to fire both slots; otherwise a Prism tower forwards ([`prism_arm`]); an
/// `IsAnimDelayedFire=` building arms its delayed shot (`0x0044B630..
/// 0x0044B666`: `+0x714` = DelayedFireDelay, `+0x708` = the weapon, `+0x704`
/// = 1) for [`process_delayed_fire`]; any other calls the existing live
/// receiver at FireAt (`0x0044B6D0`) before the Gattling charge in its tail.
fn fire_arm(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
    weapon: i32,
    ctx: &ObjectAiCtx<'_>,
) {
    //44B2BC..44B2F7: any nonzero count admits slot0 only. A hole falls
    //through; a present type suppresses all other shot arms, even when its
    //712130 predicate refuses to fire. The common OK tail still runs.
    let first_upgrade = substrate.entities.get(id).and_then(|entity| {
        let upgrades = entity.building_upgrades();
        (upgrades.count() != 0)
            .then(|| upgrades.types()[0])
            .flatten()
            .and_then(|type_ref| interner.object_type(type_ref, rules))
    });
    if let Some(upgrade) = first_upgrade {
        if combat_weapon::has_shared_or_bursting_weapons(upgrade, rules) {
            for weapon in [0, 1] {
                //44B2DD/44B6C7 reload TarCom for EACH FireAt. The previous
                //transaction may clear/retask it or remove the actor; no
                //extra rearm, health or selection gate belongs here. A null
                //target returns before FireAt6FDDAE has any side effect. The
                //shots are the arm's last act: each note reloads the TarCom
                //when it applies, after the shot before it.
                substrate
                    .call_follow_ups
                    .push(CallFollowUp::BuildingFireAt {
                        id,
                        weapon,
                        target: None,
                        registry: ctx.overlay_registry.is_some(),
                    });
            }
        }
        return;
    }
    let Some(obj) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    if rules.ares() {
        // Ares BuildingClass_Mi_Attack_IsPrism (100167E0, hook 0x44B2FE) takes
        // the arm for a `PrismForwarding=` tower in place of the PrismType test.
        if ares_prism_forwarding::mission_attack_prism(
            object_placement_scope.depth(),
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            houses,
            expiry_listeners,
            map,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
            obj,
        ) {
            return;
        }
    } else if rules.is_prism_type(obj) {
        prism_arm(
            object_placement_scope.depth(),
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            houses,
            expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
            obj,
        );
        return;
    }
    let burst_index = substrate
        .entities
        .get(id)
        .map_or(0, |entity| entity.seldom.weapon_burst.index());
    match rules
        .art()
        .resolve_metadata_entry(&obj.id, &obj.image)
        .filter(|art| art.is_anim_delayed_fire)
    {
        Some(art) if rules.phobos() && burst_index != 0 && !art.is_anim_delayed_burst => {
            // Phobos `IsAnimDelayedBurst=false`: `CurrentBurstIndex != 0`
            // jumps straight to `FireAt` (`0x0044B6C4`), skipping the charge
            // for later shots of a burst. The first shot (`burst_index == 0`)
            // still takes the stock delayed arm; a Prism tower returned above
            // and never reaches this branch. With Phobos off the ART value is
            // retained but stock behaviour charges every shot.
            substrate
                .call_follow_ups
                .push(CallFollowUp::BuildingFireAt {
                    id,
                    weapon,
                    target: Some(target),
                    registry: ctx.overlay_registry.is_some(),
                });
        }
        Some(art) => {
            let slot = WeaponSlot::from_index(weapon);
            arm_delayed_fire(
                object_placement_scope.depth(),
                substrate,
                interner,
                building_upgrade_art_names,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                fog,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                expiry_listeners,
                &mut map.resolved_terrain,
                &map.shared_cell_dummy,
                &mut map.overlay_grid,
                &mut map.smudge_grid,
                dirty_cells,
                power_states,
                alpha_shapes,
                id,
                rules,
                obj,
                art.delayed_fire_delay,
                DelayedFire::Weapon(slot),
            );
        }
        None => {
            substrate
                .call_follow_ups
                .push(CallFollowUp::BuildingFireAt {
                    id,
                    weapon,
                    target: Some(target),
                    registry: ctx.overlay_registry.is_some(),
                });
        }
    }
}

/// Arms a delayed fire (`+0x714` = `delay`, `+0x704` and `+0x708..+0x710`
/// from `fire`) and swaps the building's anims: the Active anim's slot 3 is
/// emptied (`0x00451E40`) and the SpecialAnim plays in slot 10, its Damaged
/// variant at or below ConditionYellow (`0x00451890`, the Tesla Coil's and
/// the Prism tower's charge, with their `Report=`). Normal SpecialAnim
/// completion restores Active through Building451B40's delayed-fire slot
/// callback. The separate PointerExpired44E9AA hook handles Grinding types;
/// `building_art` owns both callbacks and the ordered slot replacement.
fn arm_delayed_fire(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
    delay: i32,
    fire: DelayedFire,
) {
    let Some((entity, health)) = substrate.entities.get_mut_with_health(id) else {
        return;
    };
    entity.building.pending_building_fire.arm(delay, fire);
    let damaged = requested_damage_state(*health, obj.strength, rules.general.condition_yellow);
    clear_building_anim_slot(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *fog,
        &mut *sounds,
        &mut *projectiles,
        &mut *expiry_listeners,
        &mut *alpha_shapes,
        id,
        ACTIVE_ANIM_SLOT,
    );
    let _ = set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        SPECIAL_ANIM_SLOT,
        damaged,
        false,
        0,
        rules,
    );
}

/// Mission_Attack's PrismType arm (`0x0044B310..0x0044B62B`), which never
/// reaches FireAt and does not read IsAnimDelayedFire or SelectWeapon's
/// weapon. While the tower's support count (`+0x664`) is below
/// `PrismSupportMax` (`0x0044B349`), the tower its House can recruit
/// ([`prism_supporter`]) is armed with a support beam aimed at this tower's
/// weapon-0 FLH and the count goes up (`0x0044B4CB..0x0044B590`). With none,
/// or at the cap, the tower arms its own delayed shot with weapon 0
/// (`0x0044B595..0x0044B62B`). Both arm through [`arm_delayed_fire`], with
/// the type's `DelayedFireDelay=` (`+0x16EC`; the supporter is a PrismType
/// tower too), and the arm returns 1 either way, so one tower is recruited per
/// visit.
fn prism_arm(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
) {
    let delay = rules
        .art()
        .resolve_metadata_entry(&obj.id, &obj.image)
        .map_or(0, |art| art.delayed_fire_delay);
    let Some(master) = substrate.entities.get(id) else {
        return;
    };
    let supporter = (master.building.prism_support_count.count() < rules.general.prism_support.max)
        .then(|| {
            prism_supporter(
                &substrate.entities,
                &*interner,
                houses,
                session.binary_frame(),
                id,
                rules,
                obj,
            )
        })
        .flatten();
    let Some(supporter) = supporter else {
        arm_delayed_fire(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            id,
            rules,
            obj,
            delay,
            DelayedFire::Weapon(WeaponSlot::Primary),
        );
        return;
    };
    if let Some(master) = substrate.entities.get_mut(id) {
        master.building.prism_support_count.recruit();
    }
    // `vt+0xB0(out, 0, {0, 0, 0})` (`0x0044B4F6`): the master's weapon-0 FLH.
    let Some((slot, master)) = substrate.entities.get_in_hot_slot(id) else {
        return;
    };
    let master_hot = substrate.entities.hot_at(slot);
    let to = fire_coord::fire_coordinate(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        session.binary_frame(),
        rules,
        &fire_coord::FireSource::of_entity(
            master,
            master_hot.body_facing(),
            master_hot.attack_target().target(),
        ),
        obj,
        0,
        master.seldom.weapon_burst.index(),
        crate::rules::flh::Flh::default(),
    )
    .coord;
    arm_delayed_fire(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        supporter,
        rules,
        obj,
        delay,
        DelayedFire::SupportBeam { to },
    );
}

/// The Prism arm's walk (`0x0044B357..0x0044B4BD`) over the master's House's
/// buildings (House+0x68) in vector order. A tower is admitted when it is
/// alive (`+0x90`), of PrismType (the master's own type), its rearm timer
/// has run out, it counts no delayed fire down (`+0x714 == 0`; the mode is
/// not read), no Floating Disc drains it (`0x0070FEC0`), its mission
/// (current, else queued) is not Attack, it is not the master, and its
/// distance from the master (`Distance3D` of the two Locations: Sqrt_Approx,
/// ftol) is at most the master's weapon 1 range (`vt+0x168(1)`, the Secondary
/// `PrismSupport`'s 2048 in retail; inclusive, `0x0044B49A`). The nearest
/// wins; a tie keeps the lower vector index (`0x0044B49E..0x0044B4AA`).
/// Power, EMP, the tower's own target, a build-up or a sale are not asked,
/// except that NPatch refuses a tower in body state 0 (Building+534), which
/// covers both a build-up and a sale.
///
/// FireAt already started the shooter's actual rearm inside its visit
/// (`0x006FF2B2..0x006FF2BB`); a zero ROF remains expired, as in native.
fn prism_supporter(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    obj: &crate::rules::object_type::ObjectType,
) -> Option<u64> {
    let master = entities.get(id)?;
    let house = houses.get(&master.owner())?;
    let now = binary_frame as i32;
    let location = |entity: &crate::sim::game_entity::GameEntity| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        [coord.x, coord.y, coord.z]
    };
    let origin = location(master);
    let attack = MissionId::from_known(MissionType::Attack);
    let mut best: Option<(u64, i32)> = None;
    for &candidate_id in house.base_projection().buildings() {
        let Some((candidate, candidate_hot)) = entities.get_with_hot(candidate_id) else {
            continue;
        };
        // NPatch (NPExt bug-fix changelog item 18, issue #2978): a tower
        // still under construction (Building+534 == 0) supplies no support
        // beam. Native's walk asked alive/same-type/rearm/idle-ish but never
        // the build state.
        let admitted = candidate_hot.status().is_object_alive()
            && candidate.type_ref() == master.type_ref()
            && candidate_hot.rearm_timer().remaining(now) == 0
            && candidate.building.pending_building_fire.remaining_ticks() == 0
            && candidate.drain.draining_me().is_none()
            && candidate_hot.mission().effective() != attack
            && candidate_id != id
            && !(rules.prism_support_skips_unfinished_tower()
                && candidate.in_construction_bstate());
        if !admitted {
            continue;
        }
        let distance = crate::util::native_x87::distance_3d_leptons(origin, location(candidate));
        let range = combat_weapon::weapon_range(master, obj, 1, entities, rules, interner);
        if distance > range {
            continue;
        }
        if best.is_none_or(|(_, nearest)| distance < nearest) {
            best = Some((candidate_id, distance));
        }
    }
    best.map(|(supporter, _)| supporter)
}

/// `BuildingClass::ProcessDelayedFire` (`0x004503F0`), from Update
/// (`0x004400F4`) once Health is above zero, whatever the mission, power or
/// owner. An armed delayed fire (`+0x704` nonzero) counts `+0x714` down with a
/// signed pre-decrement and ends when it reaches zero or below, `+0x714 = 0`
/// (`0x00450401..0x00450419`); every end clears the mode (`0x00450452`,
/// `0x004504D7`).
/// - A shot (mode 1, `0x0045045E..0x00450492`) needs a target and
///   GetFireError(target, `+0x708`, range) answering OK; then its FireAt at
///   that target commits synchronously through [`BuildingShot::Delayed`],
///   whose bullet takes the support bonus ([`ObjectSubstrate::take_support_bonus`](crate::sim::world::ObjectSubstrate::take_support_bonus)).
///   Otherwise the shot is dropped and `+0x664` kept.
/// - A support beam (mode 2, `0x0044ABD0`): construct the beam, then
///   `+0x664 = 0` (`0x0044ACCA`) and the downtime: the rearm timer
///   becomes {Frame, `PrismSupportDelay=`} (`0x0044ACD0..0x0044ACDC`). No
///   check, damage or Scenario draw.
///
/// Ares replaces the whole body (`ares_prism_forwarding::update_prism`).
pub(super) fn process_delayed_fire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) {
    let Some(core) = sim.substrate.entities.core_of(id) else {
        return;
    };
    // Health 0 returned before the call (`0x00440072`).
    if core.status().is_dying() || core.health().current() == 0 {
        return;
    }
    if rules.ares() {
        ares_prism_forwarding::update_prism(sim, id, rules, ctx);
    } else if let Some(shot) = stock_delayed_fire(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_outputs,
        &sim.active_wave_links,
        &sim.houses,
        &sim.map,
        &sim.power_states,
        id,
        rules,
    ) {
        let _ = sim.commit_fire_visit(shot, rules, ctx.overlay_registry, &mut ctx.effects);
    }
}

/// The stock body of [`process_delayed_fire`], up to its FireAt: the shot
/// (`0x00450492`) its caller makes right after.
fn stock_delayed_fire(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) -> Option<crate::sim::combat::world_fire::FireVisit> {
    let now = session.binary_frame() as i32;
    let core = entities.core_of(id)?;
    // Health 0 returned before the call (`0x00440072`), and an unarmed slot
    // counts nothing.
    if core.status().is_dying() || core.health().current() == 0 {
        return None;
    }
    let entity = entities.get_mut_if(id, |entity| {
        entity.building.pending_building_fire.pending().is_some()
    })?;
    let fire = entity.building.pending_building_fire.count_down()?;
    match fire {
        DelayedFire::Weapon(slot) => {
            let target = entities.attack_target_of(id)?;
            let weapon = slot.index();
            let fires = fire_error_at(
                occupancy,
                entities,
                spawn_managers,
                bombs,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                fog,
                alliances,
                active_wave_links,
                houses,
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                power_states,
                rules,
                id,
                Some(target),
                weapon,
                true,
            ) == FireError::Ok;
            fires.then_some(crate::sim::combat::world_fire::FireVisit::Building {
                id,
                shot: BuildingShot::Delayed { slot, target },
            })
        }
        DelayedFire::SupportBeam { to } => {
            crate::sim::combat::laser::support(
                entities,
                interner,
                terrain_objects,
                session,
                lifecycle_outputs,
                map.resolved_terrain.as_ref(),
                rules,
                id,
                to,
            );
            let (entity, rearm_timer) = entities
                .get_mut_with_rearm_timer(id)
                .expect("live support source");
            entity.building.prism_support_count.reset();
            rearm_timer.start(now, rules.general.prism_support.delay);
            None
        }
    }
}

/// ProcessDelayedFire's support bonus (`0x004504A8..0x004504C7`):
/// `((PrismSupportModifier * count + 100) << 8) / 100`, the `imul` and add
/// wrapping in 32 bits and the division unsigned (`mul 0x51EB851F; shr edx,
/// 5`), in the bullet's 1/256 damage units.
fn support_multiplier(modifier: i32, count: i32) -> i32 {
    let scaled = (modifier.wrapping_mul(count).wrapping_add(100) as u32) << 8;
    (scaled / 100) as i32
}

/// Whether the building's weapon 0 (vt+0x3F8, `0x004526F0`) has a WeaponType
/// whose projectile is not `AA=` (BulletType `+0x2A4`). BuildingClass::SetTarget
/// admits every target when it has not (`0x00443BC0..0x00443BED`), and
/// ReceiveDamage's retaliation block stops (`0x004429B4..0x004429E5`).
pub(super) fn building_weapon0_aims(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    weapon_at_index(entities, interner, rules, id, 0).is_some_and(|weapon| {
        !rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.aa)
    })
}

/// The voxel-turret retry (`0x0044B017..0x0044B0CC`): a building with a turret
/// whose `TurretAnimIsVoxel=` is set, within one `ROT=` step of the target's
/// direction (vt+0x4E8 at `0x0044B056`, [`fire_coord::building_direction_to`];
/// `abs(low-byte ROT << 8)` as signed16, without FacingClass
/// SetROT's clamp; any miss at ROT 0), snaps its turret (`0x0044B0AC`) and
/// asks GetFireError again. Original decisions: building_fire_turn.json.
fn voxel_turret_snaps(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
) -> bool {
    let now = binary_frame;
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !(entity.building_upgrades().has_turret(obj, rules, interner) && obj.turret_anim_is_voxel) {
        return false;
    }
    let Some(direction) = fire_coord::building_direction_to(
        &*entities,
        interner,
        terrain_objects,
        terrain,
        rules,
        entity,
        target,
    ) else {
        return false;
    };
    let delta = i32::from(
        entities
            .body_facing_current(id, now)
            .unwrap_or(0)
            .wrapping_sub(direction) as i16,
    );
    let rot_step = i32::from(((obj.turret_rot as u8 as u16) << 8) as i16).abs();
    if obj.turret_rot != 0 && delta.abs() > rot_step {
        return false;
    }
    if let Some(body_facing) = entities.body_facing_mut(id) {
        body_facing.snap(direction, now);
    }
    true
}

/// `+0x388.Set_Desired(vt+0x4E8(Target))` (`0x0044B16F`, `0x0044B1A8`,
/// `0x0044B1FF`; [`fire_coord::building_direction_to`]), at the `ROT=` rate
/// `BuildingClass::Init` gave it: the turret of a `Turret=yes` type, the body
/// of any other.
fn aim_turret(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    target: TargetKind,
) {
    let now = binary_frame;
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(desired) = fire_coord::building_direction_to(
        &*entities,
        interner,
        terrain_objects,
        terrain,
        rules,
        entity,
        target,
    ) else {
        return;
    };
    if let Some(body_facing) = entities.body_facing_mut(id) {
        body_facing.set(desired, now);
    }
}

/// The end of `BuildingClass::Update` (`0x00440378..0x004403C6`), whatever the
/// mission: a target out of range of the weapon SelectWeapon picks for it
/// (`vt+0x3AC`, `0x006F7780`) is dropped; an aircraft only while it is low
/// (`AircraftClass 0x0041B980`, the V3 and Dreadnought rockets asking their
/// locomotor: [`crate::sim::movement::air_movement::is_low_flying`]).
pub fn range_drop(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some(core) = entities.core_of(id) else {
        return;
    };
    // Health 0 returned before it (`0x00440072`).
    if core.status().is_dying() || core.health().current() == 0 {
        return;
    }
    let Some(target) = core.attack_target().target() else {
        return;
    };
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(
            &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(occupancy),
            },
        ),
    );
    if can_fire_at(
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        target,
        weapon,
    ) {
        return;
    }
    if let TargetKind::Entity(target_id) = target
        && entities
            .get_with_status(target_id)
            .is_some_and(|(target, target_status)| {
                target.category().is_aircraft()
                    && !crate::sim::movement::air_movement::is_low_flying(
                        target,
                        target_status,
                        terrain,
                        Some((rules, interner)),
                    )
            })
    {
        return;
    }
    let _ = leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        None,
        rules,
        false,
    );
}

/// `BuildingClass::SetTarget` (vt+0x3C8, `0x00443B90`)'s admission of a
/// requested target for a building: a Selling building (`+0xAC`) or one
/// not operational (vt+0x350, `0x004555D0`) takes none; any other keeps a
/// target its slot-0 weapon cannot aim (none, or an `AA=` projectile,
/// BulletType `+0x2A4`) or one in range of SelectWeapon's weapon
/// (vt+0x3AC), including its overlay line-of-fire checks. Other objects
/// admit every target here.
///
pub fn building_admits_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    requested: Option<TargetKind>,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return true;
    };
    if !entity.category().is_structure() {
        return true;
    }
    if entities
        .mission(id)
        .is_some_and(|mission| mission.current().known() == Some(MissionType::Selling))
        || building_operational_state(
            entities,
            interner,
            power_states,
            session.binary_frame(),
            id,
            rules,
        ) == Some(false)
    {
        return false;
    }
    let Some(target) = requested else {
        return true;
    };
    if !building_weapon0_aims(entities, interner, rules, id) {
        return true;
    }
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
        Some(
            &crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld {
                houses,
                bombs,
                occupancy: Some(occupancy),
            },
        ),
    );
    can_fire_at(
        occupancy,
        entities,
        spawn_managers,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        id,
        target,
        weapon,
    )
}

impl Simulation {
    /// The phase-level combat fixture's stand-in for a building's object-pass
    /// visit (`combat::receiver_fixture`): Mission_Attack when the building
    /// holds a target, then ProcessDelayedFire. Both use the live receiver;
    /// the fixture honours no mission or dispatch timer.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture_building_visit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) {
        let mut ctx = ObjectAiCtx {
            overlay_registry,
            ..Default::default()
        };
        if self.substrate.entities.attack_target_of(id).is_some() {
            let _ = mission_attack(self, id, rules, &mut ctx);
        }
        process_delayed_fire(self, id, rules, &mut ctx);
    }
}

impl crate::sim::world::ObjectSubstrate {
    /// The bonus ProcessDelayedFire writes on the bullet its FireAt returned
    /// (`0x00450496..0x004504CD`): a building with a support count (`+0x664`)
    /// gives the bullet the [`support_multiplier`] of it (`+0x150`) and
    /// restarts the count; with none the bullet keeps Construct's
    /// [`ProjectilePayload::UNSCALED`](crate::sim::projectile::ProjectilePayload::UNSCALED). The live receiver asks it for a
    /// launched delayed shot only ([`BuildingShot::Delayed`]); FireAt's early
    /// exits and a refused launch return no bullet and keep the count.
    ///
    /// Ares BuildingClass_Update_Prism (100169A0) writes the reserves'
    /// multiplier instead and clears them after the shot.
    pub(crate) fn take_support_bonus(&mut self, id: u64, rules: &RuleSet) -> i32 {
        if rules.ares() {
            self.ares_prism_shot_multiplier(id)
        } else {
            self.stock_support_bonus(id, rules)
        }
    }

    fn stock_support_bonus(&mut self, id: u64, rules: &RuleSet) -> i32 {
        let Some(entity) = self.entities.get_mut(id) else {
            return ProjectilePayload::UNSCALED;
        };
        let count = entity.building.prism_support_count.count();
        if count == 0 {
            return ProjectilePayload::UNSCALED;
        }
        entity.building.prism_support_count.reset();
        support_multiplier(rules.prism_support_modifier(), count)
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "prism_support_tests.rs"]
mod prism_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_construction_tests.rs"]
mod construction_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_opening_oracle_tests.rs"]
mod opening_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "factory_unload_tests.rs"]
mod factory_unload_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "../../docking/building_repair_service_oracle_tests.rs"]
mod repair_service_oracle_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "airfield_guard_tests.rs"]
mod airfield_guard_tests;
