//! `CellClass::PickupCrate @ 0x00481A00`: the crate a Foot picks up when its
//! movement commits to a crate cell.
//!
//! Callers (`get_xrefs_to 0x00481A00`): Drive `Process_Movement` at the
//! first fresh candidate (`0x004B405D`) and the finalize tail (`0x004B46E6`),
//! its Ship twin (`0x006A3689`, `0x006A3D15`), Drive/Ship `Force_Track`
//! (`0x004B0D1B`, `0x006A03EB`), Hover `ProcessMovement` (`0x005153E9`),
//! Teleport's arrival (`0x0071972E`), Jumpjet touchdown (`0x0054C9F6`),
//! Drive/Ship `Process_Track` (`0x004B1DBE`, `0x006A1401`), Mech
//! (`0x005B1894`) and Walk (`0x0075C56C`). The sites the world still reaches
//! pick it up at once (`Simulation::pickup_crate_at`); Force_Track, the
//! finalize tail, Walk and Mech leave it for the world
//! (`crate::sim::movement::track_host::leave_crate_pickup`, sim-scale deviation).
//!
//! Body, in native order:
//! 1. `0x00481A12..0x00481A39`: null actor, `Cell+0x44 == -1`, or an
//!    OverlayType without `Crate=` returns true (nothing happened).
//! 2. `0x00481A3F..0x00481A67`: outside game mode 0 a `MultiplayPassive=`
//!    owner returns true.
//! 3. `0x00481A6D..0x00481AC1`: a `CrateTrigger=` overlay springs the actor's
//!    attached tag (event `0x31`), rereads Alive after a nonnull Tag callback,
//!    and latches `Scenario+0x34BE` if it survived.
//! 4. `0x00481AC8..0x00481B94`: [`select_pickup_outcome`].
//! 5. `0x00481B99..0x00481D81`: outside mode 0, the MCV pre-empt, the
//!    per-powerup eligibility switch and the over-water fallback, each falling
//!    back to Money (slot 0).
//! 6. `0x00481D86..0x00481DB3`: `MapClass` pickup removal (`0x0056C020`),
//!    then, outside mode 0 with the lobby Crates option, one replacement
//!    `MapClass::PlaceCrateAtRandomCell @ 0x0056BD40`.
//! 7. `0x00481DC3..0x00481DE0`: Squad becomes Money; the slot's magnitude is
//!    loaded; slots above 17 skip to the anim; the jump table at
//!    `0x004833C4` selects the arm.
//! 8. `0x004832F5..0x00483389`: the slot's `[Powerups]` anim at the cell
//!    centre 200 leptons above the ground (`AnimClass(type, coord, 0, 1,
//!    0x600, 0, 0)`); return true.
//!
//! Original-code comparisons: `tools/spatial_oracle/crate_pickup.json`
//! (guards, selection, removal and the Speed arm).

use super::effects::{self, Multiplier, UnitCrateOutcome};
use super::runtime::remove_pickup_crate;
use super::{ForcedPostPrecheckFailure, place_one_random_crate, read_crate_mark_fields};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::powerups::{
    POWERUP_ARMOR, POWERUP_COUNT, POWERUP_FIREPOWER, POWERUP_HEAL_BASE, POWERUP_MONEY,
    POWERUP_REVEAL, POWERUP_SPEED, POWERUP_SQUAD, POWERUP_UNIT, POWERUP_VETERAN,
};
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::components::{DriveCoord, Position};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{FrameChannel, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

/// `[Powerups]` slots the eligibility switch and dispatcher name beyond the
/// shared constants: the table order is the binary's (`0x007E523C`).
const POWERUP_CLOAK: usize = 3;
const POWERUP_DARKNESS: usize = 7;
/// The jump table's five residual effect slots. Retail `[Powerups]` weights
/// them all 0, so only a map's stored selection or a mod reaches them.
const POWERUP_EXPLOSION: usize = 4;
const POWERUP_NAPALM: usize = 5;
const POWERUP_ICBM: usize = 12;
const POWERUP_GAS: usize = 16;
const POWERUP_TIBERIUM: usize = 17;
/// VERA's Extra Upgrade Crates (`GameOptions::extra_upgrade_crates`): the
/// residual slots their upgrades take, and the kind each stands for.
const EXTRA_UPGRADE_SLOTS: [(usize, effects::UpgradeKind); 4] = [
    (POWERUP_EXPLOSION, effects::UpgradeKind::Range),
    (POWERUP_NAPALM, effects::UpgradeKind::RateOfFire),
    (POWERUP_GAS, effects::UpgradeKind::Hp),
    (POWERUP_TIBERIUM, effects::UpgradeKind::Healing),
];

/// The extra upgrade `slot` stands for while Extra Upgrade Crates is on.
fn extra_upgrade_kind(extra_upgrades: bool, slot: usize) -> Option<effects::UpgradeKind> {
    EXTRA_UPGRADE_SLOTS
        .iter()
        .find(|(each, _)| extra_upgrades && *each == slot)
        .map(|(_, kind)| *kind)
}
/// The last slot the jump table at `0x004833C4` covers (`CMP EBX,0x11`).
const LAST_DISPATCHED_SLOT: usize = 0x11;
/// `[General] CrateRadius=`'s MCV pre-empt credit floor (`0x00481BCC`).
const MCV_PREEMPT_CREDITS: i32 = 0x5DC;
/// The Unit arm's tracked-vehicle ceiling (`0x00481C27`).
const UNIT_CRATE_MAX_VEHICLES: i32 = 0x32;
/// The Squad arm's tracked-infantry ceiling (`0x00481C3B`).
const SQUAD_CRATE_MAX_INFANTRY: i32 = 0x64;
/// Lepton height of the pickup anim above the ground (`0x00483339`).
const PICKUP_ANIM_HEIGHT: i32 = 0xC8;

/// Transient selection before multiplayer eligibility checks. Solo money is
/// native's local override (zero means the Money arm still draws its amount).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PickupSelection {
    pub powerup: usize,
    pub solo_money: i32,
}

/// Cell481AC8..481B99: stored selections below19 spend no draw. Otherwise sum
/// all nineteen signed weights and use Scenario's inclusive RandomRanged. Solo
/// image overrides then run in Silver/Wood/Water order, independently: retail
/// aliases Silver and Wood to the same OverlayType, so the later write wins.
///
/// Call only after the null/overlay/passive guards and synchronous crate trigger.
/// Multiplayer eligibility and the post-removal Squad fallback follow later.
/// Original-code comparisons: tools/spatial_oracle/crate_pickup.json.
pub(super) fn select_pickup_outcome(
    rng: &mut SimRng,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    overlay_id: Option<u8>,
    stored_selection: u8,
    policy: RulePolicy,
    extra_upgrades: bool,
) -> PickupSelection {
    let mut powerup = usize::from(stored_selection);
    if powerup >= POWERUP_COUNT {
        // VERA's Extra Upgrade Crates give their slots Firepower's weight
        // where the rules weight them 0 (retail weights all four 0).
        let mut weights = rules.powerups.weights;
        if extra_upgrades {
            for (slot, _) in EXTRA_UPGRADE_SLOTS {
                if weights[slot] <= 0 {
                    weights[slot] = weights[POWERUP_FIREPOWER].max(0);
                }
            }
        }
        let total = weights.iter().copied().fold(0_i32, i32::wrapping_add);
        let draw = rng.next_range_i32_inclusive(1, total);
        let mut cumulative = 0_i32;
        powerup = weights
            .iter()
            .position(|weight| {
                cumulative = cumulative.wrapping_add(*weight);
                draw <= cumulative
            })
            .unwrap_or(POWERUP_COUNT);
    }
    let mut solo_money = 0;
    if !policy.uses_match_crates() && stored_selection == 0 {
        let crate_rules = &rules.crate_rules;
        solo_money = crate_rules.solo_crate_money;
        for (image, selection) in [
            (&crate_rules.crate_img, crate_rules.silver_crate),
            (&crate_rules.wood_crate_img, crate_rules.wood_crate),
            (&crate_rules.water_crate_img, crate_rules.water_crate),
        ] {
            if overlay_id.is_some()
                && image.as_deref().and_then(|name| registry.id_for_name(name)) == overlay_id
            {
                powerup = selection;
            }
        }
    }
    PickupSelection {
        powerup,
        solo_money,
    }
}

/// CellClass481AC8's retained signed `Cell+0x24` centre, shared with the Gas
/// arm's nine-cell walk. Pickup directly centers the retained signed
/// `Cell+0x24` words and calls `ComputeGroundHeightAtCoord @ 0x0047B3A0` with
/// offset `(0x80, 0x80)`. The existing Cell486840/480A30 kernel owns that same
/// arithmetic. This caller adapter preserves the receiver instead of doing
/// another Map578080 lookup from the original requested words.
pub(super) fn crate_center(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
    receiver: Option<NativeCellIdentity>,
) -> DriveCoord {
    if let Some((terrain, receiver)) = resolved_terrain.zip(receiver) {
        let cells = NativeCellQuery::canonical(terrain);
        if let Some((x, y, z)) = crate::sim::cell_kernel::native_cell_own_coords(receiver, &cells) {
            return DriveCoord {
                x: x as i32,
                y: y as i32,
                z: z as i32,
            };
        }
    }
    // Preserve the existing flat adapter for mapless/unsupported fixtures.
    // Unsupported ground is not a native parity claim.
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    DriveCoord {
        x: center.x,
        y: center.y,
        z: center.z,
    }
}

/// `CellClass+0xEC`, the land type the eligibility tests read
/// (`0x00481C4A`, `0x00481D52`).
fn crate_land_type(resolved_terrain: Option<&ResolvedTerrainGrid>, cell: (i16, i16)) -> u8 {
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return LandType::Clear.as_index();
    };
    resolved_terrain
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(LandType::Clear.as_index(), |terrain_cell| {
            terrain_cell.land_type
        })
}

/// `VocClass::PlayAt @ 0x007509E0` of one configured crate sound at the
/// crate centre. Every arm but Reveal plays it only when `HouseClass::
/// IsControlledByCurrentPlayer @ 0x0050B6F0` admits the actor's house
/// (`heard_by`): the event carries the collecting house and the app applies
/// the shared control predicate. Reveal (`0x0048202D..0x0048203C`)
/// plays it for everyone.
fn play_crate_sound(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    sound: Option<&str>,
    heard_by: Option<InternedId>,
    cell: (i16, i16),
    center: DriveCoord,
) {
    let Some(sound) = sound else {
        return;
    };
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return;
    };
    let position = Position::new(
        rx,
        ry,
        u8::try_from(center.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).unwrap_or(0),
        Some(center.z),
        SimFixed::from_num(128),
        SimFixed::from_num(128),
    );
    sound_events.emit(SimSoundEvent::voc_at_for(
        rules.sound_name(sound),
        heard_by.map(|owner| [owner, owner]),
        &position,
    ));
}

/// The crate pickup sound (the spoken "upgraded" line) of an upgrade kind:
/// VERA's extra kinds borrow Armor's (HP, Healing) or Firepower's (Range,
/// Rate of Fire).
pub(crate) fn upgrade_crate_sound(rules: &RuleSet, kind: effects::UpgradeKind) -> Option<&str> {
    let general = &rules.general;
    match kind {
        effects::UpgradeKind::Armor | effects::UpgradeKind::Hp | effects::UpgradeKind::Healing => {
            general.crate_armour_sound.as_deref()
        }
        effects::UpgradeKind::Speed => general.crate_speed_sound.as_deref(),
        effects::UpgradeKind::Firepower
        | effects::UpgradeKind::Range
        | effects::UpgradeKind::RateOfFire => general.crate_fire_sound.as_deref(),
    }
}

/// `VoxClass::PlayEVA @ 0x00752700` of a stat-upgrade line when a changed
/// object's owner is the local player; emitted per changed house for the
/// app's local test. Retail `evamd.ini` defines none of the three names, so
/// they resolve to silence there as natively.
fn announce_upgrade(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    owners: &[InternedId],
    event: &'static str,
) {
    for &owner in owners {
        sound_events.emit(SimSoundEvent::HouseEva { owner, event });
    }
}

/// `0x00481C03..0x00481D6B`: the multiplayer eligibility switch on the
/// selected slot and the over-water test. Returns the slot the arm runs.
/// `upgrade_limit` is VERA's Upgrade Crate Limit
/// ([`ScenarioSession::upgrade_crate_limit`]): with it an actor takes an
/// Armor, Speed or Firepower crate while below the limit's count of it,
/// instead of only while its multiplier is still 1.0. With
/// `extra_upgrades` (VERA's Extra Upgrade Crates) the residual slots are
/// upgrades an actor takes below the limit (once without one); Range and
/// Rate of Fire need a weapon, and over water each reads Firepower's flag.
///
/// [`ScenarioSession::upgrade_crate_limit`]: crate::sim::scenario_session::ScenarioSession::upgrade_crate_limit
pub(crate) fn multiplayer_eligible_slot(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    actor_id: u64,
    land: u8,
    powerup: usize,
    upgrade_limit: Option<u16>,
    extra_upgrades: bool,
) -> usize {
    let Some(actor) = entities.get(actor_id) else {
        return powerup;
    };
    let Some(house) = houses.get(&actor.owner()) else {
        return powerup;
    };
    let shore = land == LandType::Water.as_index() || land == LandType::Beach.as_index();
    let object = interner.object_type(actor.type_ref(), rules);
    let below_limit = |kind: effects::UpgradeKind, stock: bool| match upgrade_limit {
        None => stock,
        Some(limit) => actor.seldom.crate_multipliers.level(kind) < limit,
    };
    // A Speed stack at its cap gains nothing from one more crate, so the
    // slot re-rolls as for an actor already sped up.
    let speed_gains = || {
        upgrade_limit.is_none()
            || effects::speed_crate_changes(
                rules.powerups.magnitudes[POWERUP_SPEED],
                actor
                    .seldom
                    .crate_multipliers
                    .level(effects::UpgradeKind::Speed),
            )
    };
    let eligible = match powerup {
        // `0x00481C1E`: too many vehicles, or a shore cell. Phobos'
        // `CellClass_GoodieCheck_UnitCrateVehicleCap @ 0x481C27` replaces the
        // stock 50 with `[CrateRules] UnitCrateVehicleCap`; a negative cap
        // removes the ceiling.
        POWERUP_UNIT => {
            let cap = if rules.phobos() {
                rules.crate_rules.unit_crate_vehicle_cap
            } else {
                UNIT_CRATE_MAX_VEHICLES
            };
            (cap < 0 || house.tracking().vehicles() <= cap) && !shore
        }
        // `0x00481C32`: too much infantry, or a shore cell.
        POWERUP_SQUAD => house.tracking().infantry() <= SQUAD_CRATE_MAX_INFANTRY && !shore,
        // `0x00481D3A`: an already cloakable actor (`Techno+0x3D2`, seeded
        // from the type's `Cloakable=` or permanently granted by a crate).
        POWERUP_CLOAK => {
            if rules.ares_form() {
                // Cloak1@1005F8D0 calls builtin type/rank predicate10043450,
                // then checks permanent Ext+98 and TypeExt+1FA. Temporary
                // attachment cloak must not hide an unclaimed crate bonus.
                let builtin = object.is_some_and(|kind| {
                    kind.cloakable
                        || crate::sim::combat::veterancy::has_weapon_ability(
                            actor.veterancy.rank_kind(),
                            kind,
                            crate::rules::object_type::Ability::Cloak,
                        )
                });
                !builtin
                    && !actor.stealth_ability.granted()
                    && object.is_none_or(|kind| kind.cloak_allowed())
            } else {
                !actor
                    .stealth_ability
                    .active(object.is_some_and(|kind| kind.cloakable))
            }
        }
        // Stock 481C69; Ares Armor1@1005F840 instead reads the permanent
        // Ext+88, so an attached armor bonus does not consume the crate.
        POWERUP_ARMOR => below_limit(
            effects::UpgradeKind::Armor,
            actor.seldom.crate_multipliers.crate_armor() == NativeF64Bits::ONE,
        ),
        // `0x00481CDE`: an actor already sped up, or an Aircraft.
        POWERUP_SPEED => {
            below_limit(
                effects::UpgradeKind::Speed,
                actor.foot_speed.crate_multiplier() == NativeF64Bits::ONE,
            ) && speed_gains()
                // Ares Speed1@1005F9D0 returns481D52 directly after its
                // Ext+90 check, bypassing the stock Aircraft(+2C==2) gate.
                && (rules.ares() || actor.category() != EntityCategory::Aircraft)
        }
        // `0x00481D0B`: an actor already boosted, or unarmed (`Is_Armed`).
        POWERUP_FIREPOWER => {
            below_limit(
                effects::UpgradeKind::Firepower,
                actor.seldom.crate_multipliers.crate_firepower() == NativeF64Bits::ONE,
            )
                // Installed Firepower1@1005F940 returns481D52 directly,
                //bypassing stock Is_Armed just as Speed1 bypasses Aircraft.
                && (rules.ares() || object.is_some_and(|object| {
                    crate::sim::combat::combat_weapon::is_armed(actor, object, entities, rules, interner)
                }))
        }
        // `0x00481C91`: a Techno actor whose type is not `Trainable=`, or
        // one already elite.
        POWERUP_VETERAN => {
            object.is_some_and(|object| object.trainable)
                && !crate::sim::combat::veterancy::raw_is_elite(actor.veterancy.raw())
        }
        slot => match extra_upgrade_kind(extra_upgrades, slot) {
            None => true,
            Some(kind) => {
                actor.seldom.crate_multipliers.level(kind) < upgrade_limit.unwrap_or(1)
                    && (!matches!(
                        kind,
                        effects::UpgradeKind::Range | effects::UpgradeKind::RateOfFire
                    ) || object.is_some_and(|object| {
                        crate::sim::combat::combat_weapon::is_armed(
                            actor, object, entities, rules, interner,
                        )
                    }))
            }
        },
    };
    let mut slot = if eligible { powerup } else { POWERUP_MONEY };
    let water_slot = if extra_upgrade_kind(extra_upgrades, slot).is_some() {
        POWERUP_FIREPOWER
    } else {
        slot
    };
    // `0x00481D52`: on Water the slot needs its over-water flag.
    if land == LandType::Water.as_index()
        && !rules
            .powerups
            .over_water
            .get(water_slot)
            .copied()
            .unwrap_or(false)
    {
        slot = POWERUP_MONEY;
    }
    slot
}

/// `0x00481BB8..0x00481BFF`: with the lobby Bases option, a house with no
/// tracked building, more than 1500 available credits and no tracked first
/// ownable `BaseUnit=` is forced onto the Unit slot. Phobos'
/// `CellClass_GoodieCheck_FreeMCV` hook gates that pre-empt on `FreeMCV=`
/// (default on under Phobos) and replaces the 1500 floor with
/// `[CrateRules] FreeMCV.CreditsThreshold=`.
fn mcv_preempt(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    use crate::sim::ai_buildable::first_owner_compatible;
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.tracking().buildings() != 0 {
        return false;
    }
    let (free_mcv, credits_threshold) = if rules.phobos() {
        // Phobos patches the constructor's `FreeMCV` default to 1
        // (`0x006656B3`), so an absent key plays as yes; a written key wins.
        let free_mcv = !rules.crate_rules.free_mcv_present || rules.crate_rules.free_mcv;
        (free_mcv, rules.crate_rules.free_mcv_credits_threshold)
    } else {
        (true, MCV_PREEMPT_CREDITS)
    };
    if !free_mcv {
        return false;
    }
    if house.economy().available_money() <= credits_threshold {
        return false;
    }
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let mcv_tracked = first_owner_compatible(
        rules,
        &rules.general.base_unit_types,
        crate::rules::object_type::ObjectCategory::Vehicle,
        country_bit,
    )
    .and_then(|mcv| interner.get(&mcv.id))
    .map_or(0, |type_id| {
        house.tracking().owned_count(EntityCategory::Unit, type_id)
    });
    mcv_tracked == 0 && session.game_options().bases
}

/// Whether `cell` holds a crate for `CellClass::PickupCrate @ 0x00481A00`
/// to act on: an overlay whose OverlayType has `Crate=` (step 1,
/// `0x00481A12..0x00481A39`). A head commit leaves its pickup for the world
/// only then ([`crate::sim::movement::track_host::leave_crate_pickup`]); [`pickup_crate`] asks
/// again.
pub(crate) fn crate_pickup_due(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    let (overlay_id, _) = read_crate_mark_fields(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlays,
        cell,
    );
    overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.crate_type)
}

/// `CellClass::PickupCrate @ 0x00481A00` for `actor_id` committing to
/// `cell`. Returns native AL: false only when the sprung trigger killed the
/// actor or the Unit arm placed its vehicle (`0x00482449`); the hosts that
/// pick up at once then drop the head they were installing, while a head
/// commit that left the pickup for the world keeps its head.
pub(crate) fn pickup_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
    actor_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(actor) = sim.substrate.entities.get(actor_id) else {
        return true;
    };
    let owner = actor.owner();
    // 481A00 retains its caller's ESI Cell through synchronous effects. Carry
    // identity, not an early coordinate: nested map misses can restamp Dummy.
    let receiver = sim
        .map
        .resolved_terrain
        .as_ref()
        .map(|terrain| NativeCellQuery::canonical(terrain).lookup(cell));
    let (overlay_id, _) = read_crate_mark_fields(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        cell,
    );
    let Some(overlay_id) = overlay_id else {
        return true;
    };
    let Some(flags) = registry.flags(overlay_id) else {
        return true;
    };
    if !flags.crate_type {
        return true;
    }
    let policy = sim.session.rule_policy();
    if policy.uses_match_crates()
        && sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive())
    {
        return true;
    }
    //Steam gamemd:481A6D..481AC1, trigger_action_values --crate.
    //The original EmptyCell89E748 is initialized to(0,0) by47B2F0.
    //Only an actual nonnull Tag call gates on the actor's reread Alive byte;
    //a null Tag still sets Scenario34BE, even for an already-dead input.
    if flags.crate_trigger {
        let had_tag = sim.dispatch_object_tag_event(
            actor_id,
            49,
            Some(actor_id),
            None,
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );
        if had_tag
            && sim
                .substrate
                .entities
                .get(actor_id)
                .is_none_or(|actor| !actor.lifecycle.object_alive())
        {
            return false;
        }
        sim.trigger_runtime.mark_crate_pickup_event();
        // Wasm module triggers on event 50 (RFC 0001 appendix 4.1), at the
        // pickup the Scenario byte records.
        sim.raise_module_global_stock_event(
            50,
            None,
            crate::sim::trigger_runtime::StockInput::NONE,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    //481AC8/481B3D..481B90 reread Cell data/images;4824A7..4824CE
    //reread the actor's House. A synchronous Tag can change all three.
    let Some(actor) = sim.substrate.entities.get(actor_id) else {
        return false;
    };
    let owner = actor.owner();
    let (overlay_id, stored_selection) = read_crate_mark_fields(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        cell,
    );
    //A callback leaving no OverlayType has no supported native lookup
    //contract (solo's array[-1]); retain None as a nonmatching image rather
    //than reusing the pre-callback type. No parity claim for that invalid case.
    let selection = select_pickup_outcome(
        &mut sim.scenario_rng,
        rules,
        registry,
        overlay_id,
        stored_selection,
        policy,
        sim.session.extra_upgrade_crates(),
    );
    let mut powerup = selection.powerup;
    let mut preempted = false;
    if policy.uses_match_crates() {
        if mcv_preempt(&sim.interner, &sim.session, &sim.houses, rules, owner) {
            powerup = POWERUP_UNIT;
            preempted = true;
        }
        let land = crate_land_type(sim.map.resolved_terrain.as_ref(), cell);
        powerup = multiplayer_eligible_slot(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            actor_id,
            land,
            powerup,
            sim.session.upgrade_crate_limit(),
            sim.session.extra_upgrade_crates(),
        );
        // `0x00481D6B..0x00481D81`: game mode 4 counts the slot in the house's
        // statistics block (`0x00749020`). VERA runs no mode-4 session.
    }
    // `0x00481D86`: removal, then the replacement crate.
    let _ = remove_pickup_crate(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.session,
        &mut sim.scenario_rng,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.crate_authority,
        rules,
        registry,
        cell,
    );
    if policy.uses_match_crates() && sim.session.game_options().crates {
        if let Err(error) = place_one_random_crate(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &sim.debug_tools,
            &mut sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.load_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.map,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            registry,
            ForcedPostPrecheckFailure::None,
        ) {
            // The bool pickup receiver has no fallible continuation. Native
            // would fault in the replacement's invalid Image/Mark chain;
            // refuse the remaining pickup effect while keeping prior writes.
            log::error!("crate pickup replacement at {cell:?} stopped: {error}");
            return false;
        }
    }
    if powerup == POWERUP_SQUAD {
        powerup = POWERUP_MONEY;
    }
    // A draw past every cumulative weight (negative weights only) leaves slot
    // 19 natively, which reads beyond the magnitude table; nothing applies.
    if powerup >= POWERUP_COUNT {
        return true;
    }
    let magnitude = rules.powerups.magnitudes[powerup];
    let center = crate_center(sim.map.resolved_terrain.as_ref(), cell, receiver);
    let radius = rules.crate_rules.radius;
    let general = &rules.general;
    // The slot whose anim the tail spawns: the Unit arm's failure rewrites it
    // to Money (`0x0048245D`).
    let mut anim_slot = powerup;
    if powerup <= LAST_DISPATCHED_SLOT {
        let mut arm = powerup;
        if arm == POWERUP_UNIT {
            let chosen = effects::choose_unit_crate_type(
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.houses,
                rules,
                owner,
                preempted,
            )
            .map(|object| object.id.clone());
            let Some(type_id) = chosen else {
                return spawn_pickup_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    anim_slot,
                    cell,
                    receiver,
                );
            };
            match effects::place_unit_crate(
                sim,
                rules,
                registry,
                owner,
                &type_id,
                cell,
                center,
                frame_effects,
            ) {
                UnitCrateOutcome::Placed => {
                    play_crate_sound(
                        &mut sim.sound_events,
                        rules,
                        general.crate_unit_sound.as_deref(),
                        Some(owner),
                        cell,
                        center,
                    );
                    return false;
                }
                UnitCrateOutcome::NoObject => {
                    return spawn_pickup_anim(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &mut sim.alpha_shapes,
                        rules,
                        anim_slot,
                        cell,
                        receiver,
                    );
                }
                UnitCrateOutcome::FellBackToMoney => {
                    // `0x0048245D`: only the slot copy is rewritten; the
                    // magnitude stays the Unit slot's (`local_170` is not
                    // reloaded), so the Money draw's base is `ftol(Unit)`.
                    arm = POWERUP_MONEY;
                    anim_slot = POWERUP_MONEY;
                }
            }
        }
        match arm {
            POWERUP_MONEY => {
                let amount = effects::money_crate_amount(
                    &mut sim.scenario_rng,
                    rules,
                    selection.solo_money,
                    magnitude,
                );
                // PickupCrate4824A7..4824D4: every Money dispatch pays
                // PlayerPtr in mode0 when IsHumanPlayer50B6F0 admits the
                // collector, including the random and Unit-fallback routes.
                // Lockstep never reads the process-local PlayerPtr for payment.
                let recipient = if !policy.uses_match_crates()
                    && !sim.session.execution_topology().is_lockstep()
                    && house_is_human_player(&sim.session, &sim.houses, owner)
                {
                    sim.session.current_house()
                } else {
                    Some(owner)
                };
                if let Some(recipient) = recipient {
                    crate::sim::credit_income::add_credits(&mut sim.houses, recipient, amount);
                }
                // 4824EF..482529 samples retained ESI after amount/credits;
                // the independent 483307..483334 animation query follows sound.
                let center = crate_center(sim.map.resolved_terrain.as_ref(), cell, receiver);
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_money_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_HEAL_BASE => {
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    rules.crate_rules.heal_crate_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
                // PickupCrate482C13 plays before the first healing receiver
                // at482C8C, including that receiver's sound/RNG effects.
                frame_effects.flush_sound(|| sim.client_world(), rules);
                // The live Logic loop `0x00482C18..0x00482C9C`: each receiver
                // finishes before the walk reads the next slot.
                let mut walk = effects::HealBaseWalk::new(&mut sim.interner, rules);
                while let Some(event) = walk.next(
                    sim.logic_order(),
                    &sim.substrate.entities,
                    &sim.interner,
                    rules,
                    actor_id,
                ) {
                    let target = event.target_id;
                    let zero_scatters = event.damage == 0 && walk.scatters_at_zero();
                    sim.commit_direct_damage_receiver(rules, Some(registry), event, frame_effects);
                    if zero_scatters {
                        // Stock `HealBase` sends 0 to a full-health receiver;
                        // TechnoClass::ReceiveDamage's Scatter tail still runs
                        // (`0x00702B47..0x00702D0B`), with the null source's
                        // refused retaliation arm.
                        let _ = crate::sim::movement::receive_damage_scatter(
                            &sim.substrate.entities,
                            &mut sim.substrate.call_follow_ups,
                            &sim.interner,
                            &sim.session,
                            &sim.houses,
                            target,
                            crate::sim::movement::DamageRetaliation::Refused,
                            rules,
                        );
                        sim.apply_call_follow_ups(rules, frame_effects);
                    }
                }
            }
            POWERUP_DARKNESS => {
                sim.reset_shroud_for_owner(owner, rules);
            }
            POWERUP_REVEAL => {
                // `MapClass::Reveal @ 0x00577D90` for the actor's house.
                sim.reveal_map_for_owner(owner, rules);
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_reveal_sound.as_deref(),
                    None,
                    cell,
                    center,
                );
            }
            POWERUP_CLOAK => {
                effects::apply_cloak_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                );
            }
            POWERUP_ARMOR => {
                let owners = effects::apply_multiplier_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                    Multiplier::Armor,
                    sim.session.upgrade_crate_limit(),
                );
                announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitArmorUpgraded");
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_armour_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_SPEED => {
                if super::speed::apply_speed_crate(
                    &mut sim.substrate,
                    &sim.houses,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                    sim.session.upgrade_crate_limit(),
                ) {
                    // `0x00483072`: any recipient whose house has
                    // `PlayerControl` announces.
                    let owners: Vec<InternedId> = sim
                        .houses
                        .iter()
                        .filter(|(_, house)| house.player_control())
                        .map(|(&id, _)| id)
                        .collect();
                    announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitSpeedUpgraded");
                }
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_speed_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_FIREPOWER => {
                let owners = effects::apply_multiplier_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                    Multiplier::Firepower,
                    sim.session.upgrade_crate_limit(),
                );
                announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitFirePowerUpgraded");
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_fire_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_VETERAN => {
                effects::apply_veteran_crate(
                    &sim.interner,
                    &mut sim.substrate,
                    rules,
                    center,
                    radius,
                    magnitude,
                );
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_promote_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            // The residual jump-table arms. Every one jumps to the shared
            // anim tail past the `0x004832F0` pickup sound, so none plays a
            // crate sound here, and retail weights all five to 0 so no
            // random pickup reaches them (a map's stored selection or a mod
            // can). Invulnerability (13), IonStorm (15) and Pod (18) have no
            // native effect arm either. VERA's Extra Upgrade Crates take
            // four of them: they announce, sound and animate as the Armor
            // (HP, Healing) or Firepower (Range, Rate of Fire) arm.
            slot if extra_upgrade_kind(sim.session.extra_upgrade_crates(), slot).is_some() => {
                let kind = extra_upgrade_kind(true, slot).expect("an extra upgrade slot");
                let owners = effects::apply_extra_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    kind,
                    sim.session.upgrade_crate_limit().unwrap_or(1),
                );
                // Retail gives the residual slots no anim (`<none>`): show
                // the arm's they borrow the line of.
                let (eva, borrowed) = match kind {
                    effects::UpgradeKind::Hp | effects::UpgradeKind::Healing => {
                        ("EVA_UnitArmorUpgraded", POWERUP_ARMOR)
                    }
                    _ => ("EVA_UnitFirePowerUpgraded", POWERUP_FIREPOWER),
                };
                anim_slot = borrowed;
                announce_upgrade(&mut sim.sound_events, &owners, eva);
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    upgrade_crate_sound(rules, kind),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_EXPLOSION => {
                effects::apply_explosion_crate(
                    sim,
                    rules,
                    Some(registry),
                    actor_id,
                    center,
                    magnitude,
                    frame_effects,
                );
            }
            POWERUP_NAPALM => {
                effects::apply_napalm_crate(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    actor_id,
                    center,
                    magnitude,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
            POWERUP_ICBM => {
                effects::apply_icbm_crate(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    &mut sim.super_weapons,
                    rules,
                    owner,
                );
            }
            POWERUP_GAS => {
                effects::apply_gas_crate(
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    rules,
                    cell,
                    magnitude,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
            POWERUP_TIBERIUM => {
                if let Err(error) = effects::apply_tiberium_crate(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    registry,
                    cell,
                    center,
                ) {
                    // Native-invalid Image: stop this pickup arm after its
                    // preceding writes, with no later placement/animation draw.
                    log::error!("Tiberium crate failed: {error}");
                    return false;
                }
            }
            _ => {}
        }
    }
    spawn_pickup_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        anim_slot,
        cell,
        receiver,
    )
}

/// `0x004832F5..0x00483389`: the slot's `[Powerups]` anim 200 leptons above
/// the crate centre, `AnimClass(type, coord, 0, 1, 0x600, 0, 0)`; a slot whose
/// retained animation index is `-1` spawns nothing. Always true.
fn spawn_pickup_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
    cell: (i16, i16),
    receiver: Option<NativeCellIdentity>,
) -> bool {
    // Preserve the existing bounded lookup for a saved index whose Type was
    // deleted without a replacement. Native only checks -1 before indexing.
    let Some(anim) = rules.anim_type_runtime_key_by_index(rules.powerups.animation_index(slot))
    else {
        return true;
    };
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return true;
    };
    // 483307..483334 rereads the retained Cell only for an admitted anim.
    let center = crate_center(resolved_terrain.as_ref(), cell, receiver);
    let type_name = interner.intern(&anim);
    let mut descriptor = crate::sim::components::AnimClassSpawnDescriptor::new(
        type_name,
        rx,
        ry,
        SimFixed::from_num(0),
        SimFixed::from_num(0),
        0,
    );
    descriptor.delay = 0;
    descriptor.loop_count = 1;
    descriptor.draw_flags = 0x600;
    descriptor.z_adjust = 0;
    descriptor.reverse = false;
    // The retained index selects the current AnimTypeArray (483371..48337E),
    // including a reused slot after Type reset. No later name lookup admits a
    // failed INI read. Missing bound artwork remains an asset-loader gap.
    if let Err(error) = spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        crate::sim::anim_class::AnimWorldCoord {
            x: center.x,
            y: center.y,
            z: center.z.wrapping_add(PICKUP_ANIM_HEIGHT),
        },
    ) && !matches!(
        error,
        crate::sim::anim_class::AnimSpawnError::MissingType(_)
    ) {
        log::warn!("crate pickup anim [{anim}] did not spawn: {error}");
    }
    true
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "pickup_tests.rs"]
mod pickup_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::super::tests::crate_ruleset;
    use super::*;

    /// Entire Scenario RNG state, not merely the chosen result: rejection draws
    /// change subsequent production RNG even when two selections agree.
    #[test]
    fn selection_and_rng_match_original_pickup_prefix() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/crate_pickup.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in rows {
            if row["prepared"].as_array().unwrap().is_empty() {
                continue;
            }
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut rules = crate_ruleset("");
            rules.powerups.weights = [
                20, 20, 10, 0, 0, 0, 0, 0, 10, 10, 10, 10, 0, 0, 20, 0, 0, 0, 0,
            ];
            if let Some(weights) = input["weights"].as_array() {
                rules.powerups.weights =
                    std::array::from_fn(|i| weights[i].as_i64().unwrap() as i32);
            }
            let choices = input["solo_choices"].as_array().map_or([2, 10, 0], |v| {
                std::array::from_fn(|i| v[i].as_u64().unwrap() as usize)
            });
            rules.crate_rules.silver_crate = choices[0];
            rules.crate_rules.wood_crate = choices[1];
            rules.crate_rules.water_crate = choices[2];
            rules.crate_rules.solo_crate_money =
                input["solo_money"].as_i64().unwrap_or(2000) as i32;
            if input["different_image"] == true {
                rules.crate_rules.wood_crate_img = Some("SILVER".into());
            }
            if input["same_images"] == true {
                rules.crate_rules.crate_img = Some("WOOD".into());
                rules.crate_rules.water_crate_img = Some("WOOD".into());
            }
            let registry = rules.overlay_registry();
            let mut rng = SimRng::new(input["seed"].as_u64().unwrap_or(31));
            assert_eq!(
                rng.native_state_hex(),
                row["rng_before"].as_str().unwrap(),
                "{name}"
            );
            let selection = select_pickup_outcome(
                &mut rng,
                &rules,
                registry,
                registry.id_for_name("WOOD"),
                input["selection"].as_u64().unwrap_or(10) as u8,
                if input["mode"].as_i64() == Some(0) {
                    RulePolicy::stock_campaign()
                } else {
                    RulePolicy::stock_multiplayer()
                },
                false,
            );
            assert_eq!(
                serde_json::json!([[selection.powerup, selection.solo_money]]),
                row["prepared"],
                "{name}"
            );
            assert_eq!(
                rng.native_state_hex(),
                row["rng_after"].as_str().unwrap(),
                "{name}"
            );
            compared += 1;
        }
        assert_eq!(compared, 24);
    }
}
