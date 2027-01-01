//! The fire-range gate: `TechnoClass::CanFireAt` 0x006F77B0 builds the world
//! point a shot is measured FROM, `TechnoClass::InRange` 0x006F7220 decides
//! whether the target sits inside the weapon's reach from there.
//!
//! `TechnoClass::CanFireAtTarget` 0x006F7780 ([`can_fire_at_target`]) asks both
//! for the weapon it selects. In a world without resolved terrain the fire
//! gate, the threat scan and the cursor ask [`mapless_in_range`] instead,
//! which runs the steps that read no cell. Implements 3D distance,
//! IsLowFlying ground-snap, AirRange bonus, bunker and open-topped range
//! bonuses, the elevation bonus for a shot fired
//! downhill (`0x006F6F60`, `0x006F70E0`), the arcing arm's 2-D distance,
//! foundation bonus, the InRange bridge gate (0x006F75FB), the verified
//! boundary semantics (<= max inclusive, < min strict, -512 lep sentinel), and
//! the two caller-side source substitutions — `CellRangefinding=` and the
//! high-flying attacker's target-Z swap — that let a Kirov reach the ground
//! below it.
//!
//! Ranges are compared in LEPTONS throughout: `CCINIClass::ReadRange`
//! 0x00474620 scales `Range=` by 256 before truncating, so the fraction on 60
//! of the 256 stock `Range=` weapons is real reach, not rounding noise.
//!
//! The gate's LAST step, on BOTH the arcing and the ground arm, is the
//! line-of-fire walk at 0x006F7642, which `sim::combat::line_of_fire` owns: a
//! wall or a cliff on the line refuses the shot outright. That is why this
//! module takes `LineOfFireInputs` alongside the terrain grid.
//!
//! The arcing arm also runs the native arc test (`Ballistic_Launch_Speed`
//! `0x0048AB90`, `Ballistic_Can_Reach` `0x0048ABC0`, owned by
//! `util::native_ballistics`) and the bridge ceiling (`0x006F74D7`).
//!
//! An occupied building's range replaces its weapon's range (`IsOccupied`,
//! `0x006F727E`); a bunkered non-building then adds BunkerWeaponRangeBonus
//! (`0x006F72A2`), before the open-topped stage and both distance arms. The
//! resulting range also determines the arcing arm's launch speed.
//!
//! Depends on: rules (ObjectType, Weapon, ProjectileType, ElevationModel), map
//! (terrain height + bridge), sim/combat/line_of_fire, sim/map/bridge_topology
//! (effective cell height), util/lepton (constants), util/native_x87,
//! util/native_ballistics.
//! Does NOT depend on render/ui/audio/net.

use crate::map::cell_index::NativeCellIdentity;
#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_kernel::native_cell_own_coords;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon;
use crate::sim::combat::line_of_fire::{self, LineOfFireInputs};
use crate::sim::combat::phobos_multiweapon::{
    WeaponSelectionWorld, select_weapon_against_in_query_with_world,
};
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::movement::air_movement::{
    flight_predicate_with, is_high_flying, queried_flight_height_with_quiet,
};
use crate::sim::movement::ground_pose::{
    object_center_xy, object_get_coords, object_world_z_leptons, position_world_coord,
};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{LEPTONS_PER_LEVEL, WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS};
use crate::util::native_ballistics::{
    BallisticGravity, ballistic_can_reach, ballistic_launch_speed,
};
use crate::util::native_x87::{
    NativeF64Bits, X87Chop53, X87Ordering, sqrt_approx_f32, sqrt_approx_length,
};

/// `AirRangeBonus=` reaches `TechnoTypeClass+0x68C` through
/// `CCINIClass::ReadRange` 0x00474620 (the call at 0x007147A9), so the native
/// field already holds LEPTONS and `TechnoClass::InRange` adds it raw at
/// 0x006F7274 with no cell scaling. VERA keeps the key as cells, so the scale
/// happens here, on the fixed-point bits rather than through a truncating
/// `to_num` — `AirRangeBonus=1.5` is 384 leptons, not 256.
///
/// RESIDUAL: VERA parses the key through `f32`, so a fractional value picks up
/// an I16F16 rounding the native `ReadRange` double does not have, and this
/// floors where `Math__ftol` chops. Both are inert on stock data — the one
/// stock `AirRangeBonus=4` is an exact non-negative integer.
fn cells_fixed_to_leptons(cells: SimFixed) -> i64 {
    (i64::from(cells.to_bits()) * 256) >> 16
}

/// The range before target-coordinate resolution, 6F7261..6F72E1, for both
/// arms and abstract and retained Cell targets alike: the weapon's, plus
/// AirRangeBonus when the target flies high (its +54 query precedes +48/+50,
/// even when MinimumRange later rejects the shot); an occupied building's
/// reach in place of that ([`occupied_range_leptons`]); then the bunker and
/// open-topped bonuses. Each arm adds its own elevation bonus, and the
/// non-arcing arm the target's foundation ([`foundation_reach_leptons`]).
/// `weapon_range` is the weapon's [`modified_weapon_range`].
fn reach_leptons(
    attacker: &GameEntity,
    target_flies_high: bool,
    weapon_range: i64,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> i64 {
    let mut range_lep = weapon_range;
    if target_flies_high
        && let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules)
        && let Some(air_bonus) = attacker_obj.air_range_bonus
    {
        range_lep += cells_fixed_to_leptons(air_bonus);
    }
    let mut range_lep =
        occupied_range_leptons(attacker, rules, interner, entities).unwrap_or(range_lep);
    // Active-YR InRange6F72A2..6F72C8: +2E4 on a non-Building adds
    // Rules+F54 cells before open-topped, MinimumRange and the arcing split.
    // Both SHL and ADD operate on signed dword bits, including overflow.
    // Steam executable controls: tools/spatial_oracle/walk_cell_range_bunker.json.
    if !attacker.category().is_structure()
        && attacker.bunker.link().installed_in().is_some()
    {
        range_lep = i64::from(
            (range_lep as i32).wrapping_add(
                rules
                    .garrison_rules
                    .bunker_weapon_range_bonus
                    .wrapping_shl(8),
            ),
        );
    }
    range_lep + open_topped_range_bonus_leptons(attacker, rules, interner, entities)
}

/// The weapon's range with the AttachEffect and module modifiers of the
/// object whose modifiers count ([`crate::sim::attach_effect::range_modifier_source`]):
/// what the sentinel test reads and [`reach_leptons`] starts from.
fn modified_weapon_range(
    attacker: &GameEntity,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> i64 {
    i64::from(crate::sim::attach_effect::range_with_modifiers(
        attacker,
        &weapon.id,
        weapon.range_leptons,
        rules,
        entities,
        interner,
    ))
}

/// What a range question reads that a later read of the same attacker,
/// target and weapon would repeat: both flight heights, the modified range
/// and the reach, the elevation drop, the target's point and the bridge
/// ceiling's flags. A value that read only real cells, or none, is kept:
/// such a lookup stamps nothing, so reading it again would only repeat it.
/// One that met the shared Dummy is read again each time, so its stamps keep
/// their order.
///
/// A memo serves one attacker, target and weapon while nothing is written
/// (VERA-only cost): one GetFireError (`fire_error_world::WorldQuery`), one
/// Approach search whose mover is not picked up between candidates
/// (`movement::foot_approach`), one greatest-threat candidate's source and
/// range (`greatest_threat::evaluate_candidate`), and one call of each
/// wrapper here: [`cell_target_in_range`] and [`can_fire_at_target_in_query`]
/// for the source and the range, [`compute_in_range_in_query`],
/// [`fire_source_coords_in_query`] and [`resolve_target_coords_3d`] for one
/// question.
#[derive(Default)]
pub(crate) struct RangeMemo {
    /// The attacker's and the target's [`queried_flight_height`]: `None`
    /// unread, `Some(None)` read through the Dummy.
    attacker_high: Option<Option<bool>>,
    target_high: Option<Option<bool>>,
    weapon_range: Option<i64>,
    /// [`reach_leptons`], by whether the target flies high.
    reach: Option<(bool, i64)>,
    elevation: Option<Option<(i32, i32)>>,
    coords: Option<Option<(i64, i64, i64)>>,
    /// Whether the cell under a target point carries a structural bridge deck.
    ceiling_bridge: Option<((i64, i64), bool)>,
    /// Whether the attacker's type gives it a SpawnManager (`+0x2D0`).
    spawns: Option<bool>,
}

impl RangeMemo {
    /// A memo for a carrier whose aircraft are already out: standing beside a
    /// bridge does not put their target out of its range.
    pub(crate) fn for_launched_wing() -> Self {
        Self {
            spawns: Some(false),
            ..Self::default()
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Test builds: what every [`RangeMemo`] on this thread keeps; see
    /// [`with_forced_keep`].
    static FORCED_KEEP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test builds: `work` with every [`RangeMemo`] on this thread keeping each
/// read (`Some(true)`, even one that stamped the Dummy), none (`Some(false)`,
/// as reading everything again), or what its rule keeps (`None`).
#[cfg(test)]
pub(crate) fn with_forced_keep<R>(keep: Option<bool>, work: impl FnOnce() -> R) -> R {
    let enclosing = FORCED_KEEP.replace(keep);
    let result = work();
    FORCED_KEEP.set(enclosing);
    result
}

/// Whose flight height [`RangeMemo::flies`] reads.
#[derive(Clone, Copy)]
enum Party {
    Attacker,
    Target,
}

impl RangeMemo {
    /// The attacker's `ObjectClass::IsHighFlying @ 0x005F6B90` (`high`) or
    /// `ObjectClass::IsLowFlying @ 0x005F6B60`, through its kept height.
    pub(crate) fn attacker_flies(
        &mut self,
        attacker: &GameEntity,
        status: crate::sim::entity_store::HotStatus,
        cells: Option<&NativeCellQuery<'_>>,
        rules_context: (&RuleSet, &StringInterner),
        high: bool,
    ) -> bool {
        self.flies(
            Party::Attacker,
            attacker,
            status,
            cells,
            rules_context,
            high,
        )
        .0
    }

    /// The target's `ObjectClass::IsHighFlying @ 0x005F6B90` (`high`) or
    /// `ObjectClass::IsLowFlying @ 0x005F6B60`, through its kept height.
    pub(crate) fn target_flies(
        &mut self,
        target: &GameEntity,
        status: crate::sim::entity_store::HotStatus,
        cells: Option<&NativeCellQuery<'_>>,
        rules_context: (&RuleSet, &StringInterner),
        high: bool,
    ) -> bool {
        self.flies(Party::Target, target, status, cells, rules_context, high)
            .0
    }

    /// Whether a read is kept: when `quiet` answers that it stamped nothing,
    /// unless a test forces the answer ([`with_forced_keep`]).
    fn keeps(quiet: impl FnOnce() -> bool) -> bool {
        #[cfg(test)]
        {
            if let Some(keep) = FORCED_KEEP.get() {
                return keep;
            }
        }
        quiet()
    }

    /// `ObjectClass::IsHighFlying @ 0x005F6B90` (`high`) or
    /// `ObjectClass::IsLowFlying @ 0x005F6B60` of the attacker or the target
    /// through its kept flight classification, and whether it read a kept
    /// value, or none.
    #[inline]
    fn flies(
        &mut self,
        party: Party,
        entity: &GameEntity,
        status: crate::sim::entity_store::HotStatus,
        cells: Option<&NativeCellQuery<'_>>,
        (rules, interner): (&RuleSet, &StringInterner),
        high: bool,
    ) -> (bool, bool) {
        let slot = match party {
            Party::Attacker => &mut self.attacker_high,
            Party::Target => &mut self.target_high,
        };
        let mut quiet = true;
        let on_bridge = status.on_bridge();
        let threshold = crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32;
        let eval_high = || -> (bool, bool) {
            let Some(z) = entity.position.exact_z_leptons() else {
                return (false, true);
            };
            if !on_bridge && let Some(cells) = cells {
                let terrain = cells.terrain();
                if (0..threshold).contains(&z) && terrain.level_span_min() >= 0 {
                    let xy = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                    if cells.find_world(xy[0], xy[1]).is_some() {
                        debug_assert_eq!(
                            crate::sim::movement::air_movement::queried_flight_height(
                                entity,
                                false,
                                Some(cells),
                            ) >= threshold,
                            false
                        );
                        return (false, true);
                    }
                } else if let Some(level) = terrain.uniform_flat_level() {
                    let xy = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                    if cells.find_world(xy[0], xy[1]).is_some() {
                        let height =
                            z.wrapping_sub(crate::util::lepton::flat_ground_height_leptons(level));
                        let is_high = height >= threshold;
                        debug_assert_eq!(
                            crate::sim::movement::air_movement::queried_flight_height(
                                entity,
                                false,
                                Some(cells),
                            ) >= threshold,
                            is_high
                        );
                        return (is_high, true);
                    }
                }
            }
            let (height, is_quiet) = queried_flight_height_with_quiet(entity, on_bridge, cells);
            (height >= threshold, is_quiet)
        };
        let answer = flight_predicate_with(entity, status, Some((rules, interner)), high, || {
            let is_high = match *slot {
                Some(Some(is_high)) => is_high,
                Some(None) => eval_high().0,
                None => {
                    let (is_high, is_quiet) = eval_high();
                    let kept = Self::keeps(|| is_quiet);
                    *slot = Some(kept.then_some(is_high));
                    is_high
                }
            };
            quiet = matches!(slot, Some(Some(_)));
            if is_high { threshold } else { 0 }
        });
        (answer, quiet)
    }

    /// [`elevation_drop`], kept when it read only real cells.
    fn elevation(
        &mut self,
        attacker: &GameEntity,
        attacker_status: crate::sim::entity_store::HotStatus,
        target: RangeTarget<'_>,
        rules: &RuleSet,
        interner: &StringInterner,
        cells: &NativeCellQuery<'_>,
    ) -> Option<(i32, i32)> {
        if let Some(drop) = self.elevation {
            return drop;
        }
        let (drop, quiet) = elevation_drop(
            attacker,
            attacker_status,
            target,
            rules,
            interner,
            cells,
            self,
        );
        if Self::keeps(|| quiet) {
            self.elevation = Some(drop);
        }
        drop
    }

    /// Whether the cell under the target point carries a structural bridge
    /// deck, kept when that cell is real.
    #[inline]
    fn ceiling_has_structural_bridge(
        &mut self,
        (x, y): (i64, i64),
        cells: &NativeCellQuery<'_>,
    ) -> bool {
        if let Some((point, has_bridge)) = self.ceiling_bridge
            && point == (x, y)
        {
            return has_bridge;
        }
        let (has_bridge, is_real) = if !cells.terrain().has_bridge_height_flags()
            && cells.find_world(x as i32, y as i32).is_some()
        {
            (false, true)
        } else {
            let cell = cells.lookup_world(x as i32, y as i32);
            (
                cells.flags(cell) & 0x100 != 0,
                matches!(cell, NativeCellIdentity::Real(_)),
            )
        };
        if Self::keeps(|| is_real) {
            self.ceiling_bridge = Some(((x, y), has_bridge));
        }
        has_bridge
    }
}

/// Whether reading `entity`'s flight height ([`queried_flight_height`])
/// stamps nothing: it needs no lookup, or its lookup finds a real cell.
/// Debug builds read the height again apart from the shared Dummy, and check
/// that a read called quiet stamps nothing.
pub(crate) fn flight_height_is_quiet(
    entity: &GameEntity,
    on_bridge: bool,
    cells: Option<&NativeCellQuery<'_>>,
) -> bool {
    let Some(cells) = cells else {
        return true;
    };
    let quiet = entity.position.exact_z_leptons().is_none() || {
        let point = position_world_coord(&entity.position);
        cells.find_world(point.x, point.y).is_some()
    };
    if quiet {
        debug_assert!(
            !cells
                .dummy()
                .detached_stamps(|| {
                    crate::sim::movement::air_movement::queried_flight_height(
                        entity,
                        on_bridge,
                        Some(cells),
                    )
                })
                .1,
            "a flight height called quiet stamped the Dummy"
        );
    }
    quiet
}

/// `0x006F7525..0x006F7554`, on the non-arcing arm after the target's
/// coordinates and MinimumRange: a building target adds 64 leptons for each
/// cell of its foundation's width and height.
fn foundation_reach_leptons(
    target: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i64 {
    if !target.category().is_structure() {
        return 0;
    }
    interner
        .object_type(target.type_ref(), rules)
        .map_or(0, |object| {
            let (width, height) = object.foundation.dimensions();
            (width as i64 + height as i64) * 0x40
        })
}

/// The arcing arm's reach, `0x006F7404..0x006F74D1`: the 2-D distance through
/// Sqrt_Approx and ftol against `range`, then a shell launched at the speed
/// that range gives (`Ballistic_Launch_Speed`) must reach the target's height,
/// under Rules `Gravity=`, halved for a `Floater=` projectile. With retail
/// gravity, a target 834 leptons away and two levels up needs a range of 912;
/// four levels up needs 1126.
fn arcing_reaches(
    src: (i64, i64, i64),
    target: (i64, i64, i64),
    range: i64,
    projectile: &ProjectileType,
    rules: &RuleSet,
) -> bool {
    let distance = sqrt_approx_length([
        (target.0 as i32).wrapping_sub(src.0 as i32),
        (target.1 as i32).wrapping_sub(src.1 as i32),
    ]);
    if i64::from(distance) > range {
        return false;
    }
    let rise = (target.2 as i32).wrapping_sub(src.2 as i32);
    let gravity = match projectile.gravity(rules.phobos()) {
        Some(bits) => BallisticGravity::Value(bits),
        None => BallisticGravity::Rules(rules.general.gravity),
    };
    let speed = ballistic_launch_speed(range as i32, gravity, projectile.floater);
    ballistic_can_reach(speed, distance, rise, gravity, projectile.floater)
}

/// The non-arcing arm's reach, `0x006F7594..0x006F75F2`: the 3-D distance,
/// approximated as MinimumRange measures it, at most `range`. The arm's
/// planar branch (`0x006F75B2`, `dx² + dy²`) tests the firer for
/// AircraftType (`0x006F7561`), which no object is; Ares 3.0 Arcing_Aircraft
/// (1005C450, hook 0x6F7561) takes it for an Aircraft firer (`planar`).
fn direct_reaches(src: (i64, i64, i64), target: (i64, i64, i64), range: i64, planar: bool) -> bool {
    let distance = if planar {
        crate::util::native_x87::sqrt_approx_length([
            (src.0 as i32).wrapping_sub(target.0 as i32),
            (src.1 as i32).wrapping_sub(target.1 as i32),
        ])
    } else {
        crate::util::native_x87::distance_3d_leptons(
            [src.0 as i32, src.1 as i32, src.2 as i32],
            [target.0 as i32, target.1 as i32, target.2 as i32],
        )
    };
    i64::from(distance) <= range
}

/// The `planar` argument of [`direct_reaches`] for `attacker`.
fn direct_reach_is_planar(attacker: &GameEntity, ares: bool) -> bool {
    ares && attacker.category().is_aircraft()
}

/// `0x006F727E..0x006F729F`: an occupied building
/// ([`combat_weapon::is_occupied`]) measures with its reach
/// ([`combat_weapon::occupied_reach_cells`]) shifted to leptons (`SHL EDI,0x8`)
/// in place of the range so far, AirRangeBonus included. The bunker and
/// open-topped arms then add to it, and both arms measure from it. VERA's
/// Extra Upgrade Crates widen it by the occupants' Range crates
/// ([`combat_weapon::occupied_reach_leptons_upgraded`]).
fn occupied_range_leptons(
    attacker: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> Option<i64> {
    // Only a building overrides vt+0x400; every other class answers false
    // (`0x0041BFB0`) without a type lookup.
    if !attacker.category().is_structure() {
        return None;
    }
    let obj = interner.object_type(attacker.type_ref(), rules)?;
    combat_weapon::is_occupied(attacker, obj).then(|| {
        i64::from(combat_weapon::occupied_reach_leptons_upgraded(
            attacker, obj, rules, entities,
        ))
    })
}

/// `0x006F72C8..0x006F72E1`: a passenger of an open-topped transport
/// (`+0x82`) reaches `[CombatDamage] OpenToppedRangeBonus=` cells farther
/// (`Rules+0xF5C`, shifted to leptons). The stage runs before the
/// MinimumRange test and the arcing split, so both arms and a cell target
/// read it.
fn open_topped_range_bonus_leptons(
    attacker: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> i64 {
    if !attacker.passenger_role().in_open_transport() {
        return 0;
    }
    // Stock `0x006F72C8..0x006F72E1`: the global cell bonus, shifted to
    // leptons. Phobos off always keeps this path.
    let stock = || i64::from(rules.garrison_rules.open_topped_range_bonus.wrapping_shl(8));
    if !rules.phobos() {
        return stock();
    }
    // Phobos `0x6F72D2` only overrides when `Techno+0x11C Transporter` is
    // set; without it the hook returns 0 and the stock global bonus runs.
    let Some(transporter_id) = attacker.passenger_role().transporter() else {
        return stock();
    };
    let transport_bonus = entities
        .and_then(|entities| entities.get(transporter_id))
        .and_then(|transport| interner.object_type(transport.type_ref(), rules))
        .and_then(|obj| obj.open_topped_range_bonus())
        .unwrap_or(rules.garrison_rules.open_topped_range_bonus);
    let passenger_bonus = interner
        .object_type(attacker.type_ref(), rules)
        .and_then(|obj| obj.open_transport_range_bonus())
        .unwrap_or(rules.garrison_rules.open_transport_range_bonus);
    // Phobos `0x6F72D2..0x6F72E1`: the hook returns the sum of both signed
    // cell bonuses in EAX; the stock tail shifts it left 8 and adds it to
    // the lepton reach with 32-bit wrapping.
    i64::from(
        transport_bonus
            .wrapping_add(passenger_bonus)
            .wrapping_shl(8),
    )
}

/// Which of InRange's two elevation bonuses to compute.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ElevationArm {
    /// `0x006F6F60`, called at `0x006F72FF` for both arms but kept only by the
    /// direct one, which measures in 3-D: the bonus and the drop's height
    /// make a hypotenuse.
    Direct,
    /// `0x006F70E0`, called at `0x006F746B` on the arcing arm, which measures
    /// in 2-D: the bonus alone.
    Arcing,
}

/// The range InRange adds for a `SubjectToElevation=` projectile
/// (`BulletType+0x297`) fired down at a lower target, in leptons.
///
/// 0 unless the firer and the target both answer vt+0x50: an object on the
/// map below two levels of height (`0x005F6B60`; Aircraft `0x0041B980`), a
/// Cell outside the WaterSet window (`0x004867E0`). The cells under both GetCoords points (vt+0x48, a
/// signed /256 into `MapClass::operator[] @ 0x005657A0`, firer first) give the
/// drop in `CellClass::GetEffectiveHeight @ 0x00487D50` levels, at least 0.
/// Each whole `[ElevationModel] ElevationIncrement=` of drop adds
/// `ElevationIncrementBonus=` cells, at most `ElevationBonusCap=`, chopped to
/// whole cells by ftol and shifted to leptons. The arcing arm returns that; the
/// direct arm the Sqrt_Approx length of it and the drop at 104 leptons a level
/// (`[0x00B0EB34]`), squared and summed in signed 32 bits
/// ([`elevation_arm_leptons`]).
///
/// This answers the bonus in leptons and the drop in levels, `None` for no
/// bonus, and whether it read only real cells, so a later read may keep it.
///
/// Native execution: `tools/spatial_oracle/walk_cell_range.py` (its elevation
/// rows), through `TechnoClass::InRange`.
fn elevation_drop(
    attacker: &GameEntity,
    attacker_status: crate::sim::entity_store::HotStatus,
    target: RangeTarget<'_>,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    memo: &mut RangeMemo,
) -> (Option<(i32, i32)>, bool) {
    let context = (rules, interner);
    let (low, mut quiet) = memo.flies(
        Party::Attacker,
        attacker,
        attacker_status,
        Some(cells),
        context,
        false,
    );
    if !low {
        return (None, quiet);
    }
    let target_xy = match target {
        RangeTarget::Techno(target, target_status) => {
            let (low, target_quiet) = memo.flies(
                Party::Target,
                target,
                target_status,
                Some(cells),
                context,
                false,
            );
            quiet &= target_quiet;
            if !low {
                return (None, quiet);
            }
            object_center_xy(target)
        }
        RangeTarget::Terrain(target) => {
            // Its flight test makes lookups the memo does not track, so the
            // drop is never kept.
            quiet = false;
            if !target.is_low_flying_in_query(Some(cells)) {
                return (None, quiet);
            }
            let point = target.world_coord();
            [point.x, point.y]
        }
        RangeTarget::Cell(cell) => {
            // A Dummy's point is its latest stamp: never kept.
            quiet &= matches!(cell, NativeCellIdentity::Real(_));
            if cells.terrain().native_cell_is_water_set_tile(cell) {
                return (None, quiet);
            }
            crate::sim::cell_kernel::native_cell_own_xy(cell, cells)
        }
        RangeTarget::Missing => return (None, quiet),
    };
    let attacker_xy = object_center_xy(attacker);
    let drop = if cells.terrain().uniform_flat_no_cliffs()
        && cells.find_world(attacker_xy[0], attacker_xy[1]).is_some()
        && cells.find_world(target_xy[0], target_xy[1]).is_some()
    {
        0
    } else {
        let mut height = |[x, y]: [i32; 2]| {
            let cell = cells.lookup(((x / 256) as i16, (y / 256) as i16));
            quiet &= matches!(cell, NativeCellIdentity::Real(_));
            let view = crate::sim::map::bridge_topology::CellBridgeView::from_query(cells, cell);
            if view.is_anchor()
                && let Some(deck) = cells.terrain().corrected_high_bridge_deck_at(cell)
            {
                return i32::from(deck);
            }
            view.effective_height()
        };
        let firer_height = height(attacker_xy);
        firer_height.wrapping_sub(height(target_xy)).max(0)
    };

    let model = &rules.elevation_model;
    // `IDIV` at `0x006F705A`/`0x006F71D6` faults on the constructor's
    // ElevationIncrement=0; see the residual in `rules::ruleset::ElevationModel`.
    let Some(steps) = drop.checked_div(model.increment) else {
        return (None, quiet);
    };
    let load = |bits: NativeF64Bits| X87Chop53::load_f64(bits).ok();
    let (Some(increment_bonus), Some(cap)) = (load(model.increment_bonus), load(model.bonus_cap))
    else {
        // A non-finite key is outside the emulated x87 domain.
        return (None, quiet);
    };
    let scaled = X87Chop53::mul(X87Chop53::load_i32(steps), increment_bonus);
    // FCOMPP against the cap: the scaled bonus survives only when it is below.
    let capped = if X87Chop53::compare(scaled, cap) == X87Ordering::Less {
        scaled
    } else {
        cap
    };
    let bonus = X87Chop53::ftol_i32_low_masked(capped).wrapping_shl(8);
    (Some((bonus, drop)), quiet)
}

/// The bonus `arm` adds for an [`elevation_drop`] of `drop`.
fn elevation_arm_leptons(drop: Option<(i32, i32)>, arm: ElevationArm) -> i64 {
    let Some((bonus, drop)) = drop else {
        return 0;
    };
    let leptons = match arm {
        ElevationArm::Arcing => bonus,
        ElevationArm::Direct => {
            let rise = (LEPTONS_PER_LEVEL as i32).wrapping_mul(drop);
            let sum = bonus
                .wrapping_mul(bonus)
                .wrapping_add(rise.wrapping_mul(rise));
            let root = sqrt_approx_f32(X87Chop53::load_i32(sum))
                .expect("a finite int32 has a finite root");
            X87Chop53::ftol_i32_low_masked(
                X87Chop53::load_f32(root).expect("Sqrt_Approx returns a finite value"),
            )
        }
    };
    i64::from(leptons)
}

/// The `MinimumRange` arm of `TechnoClass::InRange` on its own.
///
/// 0x006F737F–0x006F73E8. Native runs it BEFORE the arcing split, always in
/// 3-D, and gates on `!= 0` rather than `> 0`; the strict `JL` at 0x006F73E8
/// makes the boundary itself legal.
fn minimum_range_blocks(weapon: &WeaponType, src: (i64, i64, i64), tgt: (i64, i64, i64)) -> bool {
    if weapon.minimum_range_leptons == 0 {
        return false;
    }
    // 6F7386..6F73E4 and6F7594..6F75F2 use the same native approximate
    // distance as CoordStruct41C380. Executed lepton ties (255→254,
    // 1537→1536) are retained in fv_cell_attack/range_vectors.json.
    crate::util::native_x87::distance_3d_leptons(
        [src.0 as i32, src.1 as i32, src.2 as i32],
        [tgt.0 as i32, tgt.1 as i32, tgt.2 as i32],
    ) < weapon.minimum_range_leptons
}

/// Full 3D range check. Returns true if `attacker` (firing from `src`) can
/// hit `target` with `weapon`, through every ported gate.
///
/// `src` is caller-supplied as `(attacker_x_lep, attacker_y_lep,
/// object_world_z_leptons(attacker, Some(terrain)))`.
pub fn compute_in_range(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: &TargetKind,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: &ResolvedTerrainGrid,
    los: &LineOfFireInputs<'_>,
) -> bool {
    compute_in_range_in_query(
        attacker,
        src,
        target,
        weapon,
        rules,
        interner,
        entities,
        terrain_objects,
        &NativeCellQuery::canonical(terrain),
        los,
    )
}

/// Run the shared range decision in the caller's cell-query domain. Cursor
/// probing supplies one isolated domain across source construction and range;
/// simulation wrappers retain canonical lookup order and Dummy side effects.
pub(crate) fn compute_in_range_in_query(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: &TargetKind,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
) -> bool {
    compute_in_range_kept(
        attacker,
        src,
        target,
        weapon,
        rules,
        interner,
        entities,
        terrain_objects,
        cells,
        los,
        &mut RangeMemo::default(),
    )
}

/// [`compute_in_range_in_query`] through the caller's memo, for a caller that
/// asks it again of the same attacker, target and weapon from other sources.
pub(crate) fn compute_in_range_kept(
    attacker: &GameEntity,
    src: (i64, i64, i64),
    target: &TargetKind,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
    memo: &mut RangeMemo,
) -> bool {
    compute_range_target(
        attacker,
        entities.status(attacker.stable_id()).unwrap_or_default(),
        src,
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        weapon,
        rules,
        interner,
        cells,
        los,
        Some(entities),
        memo,
    )
}

/// Borrowed native receiver for this source/range query. This is not target
/// state: World adapters resolve stable Object IDs once, while callers already
/// holding a Techno (EvaluateCandidate6F8178) retain that same receiver.
#[derive(Clone, Copy)]
pub(crate) enum RangeTarget<'a> {
    Techno(&'a GameEntity, crate::sim::entity_store::HotStatus),
    Terrain(&'a TerrainObjectState),
    Cell(NativeCellIdentity),
    // InRange6F724E's -512 sentinel precedes even a missing target read.
    Missing,
}

impl<'a> RangeTarget<'a> {
    fn from_target(
        target: &TargetKind,
        entities: &'a crate::sim::entity_store::EntityStore,
        terrain_objects: &'a TerrainObjectStore,
        terrain: &ResolvedTerrainGrid,
    ) -> Self {
        match *target {
            TargetKind::Entity(id) => entities
                .get_with_status(id)
                .map(|(entity, status)| Self::Techno(entity, status))
                .or_else(|| terrain_objects.objects().get(&id).map(Self::Terrain))
                .unwrap_or(Self::Missing),
            TargetKind::Cell(..) => target
                .cell_identity(terrain)
                .map_or(Self::Missing, Self::Cell),
        }
    }
}

/// Foot6F7970 has already converted the target's coordinates to a CellClass.
/// Retain that identity through the source builder: CellRangefinding and
/// height queries may restamp the same Dummy before InRange reads its target.
/// tools/spatial_oracle/walk_cell_range executes the complete non-arcing
/// source/Cell/range path, with the selected weapon supplied independently.
pub(crate) fn cell_target_in_range(
    attacker: &GameEntity,
    target: NativeCellIdentity,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: &ResolvedTerrainGrid,
    los: &LineOfFireInputs<'_>,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> Option<bool> {
    let cells = NativeCellQuery::canonical(terrain);
    let target = RangeTarget::Cell(target);
    let attacker_status = entities
        .and_then(|store| store.status(attacker.stable_id()))
        .unwrap_or_default();
    let mut memo = RangeMemo::default();
    let source = fire_source_for_target(
        attacker,
        attacker_status,
        target,
        weapon,
        &cells,
        (rules, interner),
        &mut memo,
    )?;
    Some(compute_range_target(
        attacker,
        attacker_status,
        source,
        target,
        weapon,
        rules,
        interner,
        &cells,
        los,
        entities,
        &mut memo,
    ))
}

pub(crate) fn compute_range_target(
    attacker: &GameEntity,
    attacker_status: crate::sim::entity_store::HotStatus,
    src: (i64, i64, i64),
    target: RangeTarget<'_>,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
    entities: Option<&crate::sim::entity_store::EntityStore>,
    memo: &mut RangeMemo,
) -> bool {
    let weapon_range_lep = *memo
        .weapon_range
        .get_or_insert_with(|| modified_weapon_range(attacker, weapon, rules, interner, entities));

    // Sentinel — always-in-range short-circuit (`CMP EDI,0xFFFFFE00` at
    // 0x006F724E, before every other read).
    if weapon_range_lep == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return true;
    }

    let target_flies_high = match target {
        RangeTarget::Techno(target, target_status) => {
            memo.target_flies(target, target_status, Some(cells), (rules, interner), true)
        }
        RangeTarget::Terrain(target) => target.is_high_flying_in_query(Some(cells)),
        RangeTarget::Cell(_) | RangeTarget::Missing => false,
    };
    let initial_range_lep = match memo.reach {
        Some((high, reach)) if high == target_flies_high => reach,
        _ => {
            let reach = reach_leptons(
                attacker,
                target_flies_high,
                weapon_range_lep,
                rules,
                interner,
                entities,
            );
            memo.reach = Some((target_flies_high, reach));
            reach
        }
    };

    let projectile = rules.weapon_projectile(weapon);
    let subject_to_elevation = projectile.is_some_and(|p| p.subject_to_elevation);
    // `0x006F72E3..0x006F7306`: the direct bonus is computed here for both
    // arms, before the target's coordinates, so its cell lookups come first.
    // Only the direct arm adds it, so it finishes it there.
    let direct_drop = if subject_to_elevation {
        memo.elevation(attacker, attacker_status, target, rules, interner, cells)
    } else {
        None
    };

    let coords = range_target_coords_3d(target, rules, interner, cells, memo);
    let Some((tx, ty, tz)) = coords else {
        return false;
    };

    // MinimumRange, 0x006F737F–0x006F73E8, before the arcing split.
    if minimum_range_blocks(weapon, src, (tx, ty, tz)) {
        return false;
    }

    if rules.phobos()
        && attacker.category().is_foot()
        && *memo.spawns.get_or_insert_with(|| {
            interner
                .object_type(attacker.type_ref(), rules)
                .and_then(|obj| crate::sim::spawn_manager::manager_spawn_type(obj, rules))
                .is_some()
        })
        && !attacker_status.on_bridge()
        && near_bridge_for_firing(src.0 as i32 >> 8, src.1 as i32 >> 8, cells.terrain())
        && !memo.attacker_flies(
            attacker,
            attacker_status,
            Some(cells),
            (rules, interner),
            true,
        )
    {
        // Phobos asks this as the last step (`0x006F7647`), at the firing point
        // the caller names, so that a search for a firing cell passes over the
        // cells beside a bridge. It covers every weapon of such a unit.
        return false;
    }

    // The arcing arm, `0x006F7404..0x006F7519`: every cannon tank's shot
    // (`Cannon`, `Ballistic`, `FlakTProj`, `GrandCannonBall`, `Lobbed`,
    // `Lobbed2` and `DogShard` are the stock arcing projectiles). It measures
    // the 2-D distance through Sqrt_Approx and ftol, and against the range
    // without the direct bonus or a building's foundation (`EBX = EDI` at
    // `0x006F7457`), plus the arcing bonus.
    if let Some(projectile) = projectile.filter(|p| p.arcing) {
        // `0x006F746B`: the arcing bonus reads the drop again.
        let drop = if subject_to_elevation {
            memo.elevation(attacker, attacker_status, target, rules, interner, cells)
        } else {
            None
        };
        let range = initial_range_lep + elevation_arm_leptons(drop, ElevationArm::Arcing);
        if !arcing_reaches(src, (tx, ty, tz), range, projectile, rules) {
            return false;
        }
        // The bridge ceiling, `0x006F74D7..0x006F7504`: a target whose cell
        // (`0x00565730` at the target point) carries the structural bridge
        // bit and sits three or more levels above the source is refused. A
        // target on the deck stands at deck height, and the target snap
        // (`0x006F7336`) lifts a marked target under the deck there too, so a
        // cannon at the bridge's ground level can shell neither.
        let rise = (tz as i32).wrapping_sub(src.2 as i32);
        let has_bridge = memo.ceiling_has_structural_bridge((tx, ty), cells);
        // NPatch (NPExt bug-fix changelog item 84, issue #2948): the ceiling
        // consults the projectile's SubjectToCliffs=. A projectile that
        // ignores cliffs (the retail Ballistic, Lobbed and GrandCannonBall
        // shells, not the V3's InvisibleHigh) may shell a deck three or more
        // levels up; native (0x006F74D7..0x006F7504) refuses regardless of
        // any flag.
        if !(rules.npatch_fixes() && !projectile.subject_to_cliffs)
            && has_bridge
            && i64::from(rise) >= 3 * LEPTONS_PER_LEVEL
        {
            return false;
        }
        // The arcing arm is NOT exempt from the line-of-fire walk: 0x006F7519
        // pushes the same two arguments and jumps straight to 0x006F763C, so
        // both arms share the `CALL 0x004CC310`. This matters on stock data —
        // `[Cannon]`, the projectile behind every cannon tank, is
        // `Arcing=true` AND `SubjectToWalls=yes`/`SubjectToCliffs=yes`.
        return line_of_fire_clear(
            attacker,
            target,
            src,
            (tx, ty, tz),
            weapon,
            rules,
            interner,
            cells,
            los,
        );
    }

    let mut max_range_lep =
        initial_range_lep + elevation_arm_leptons(direct_drop, ElevationArm::Direct);
    if let RangeTarget::Techno(entity, _) = target {
        max_range_lep += foundation_reach_leptons(entity, rules, interner);
    }
    if !direct_reaches(
        src,
        (tx, ty, tz),
        max_range_lep,
        direct_reach_is_planar(attacker, rules.ares()),
    ) {
        return false;
    }

    if native_source_under_bridge(src, tz, cells) {
        return false;
    }

    // 0x006F7642 — the last thing `InRange` does. `TEST EAX,EAX; SETZ AL`
    // means a blocking cell is a refusal, not a warning.
    line_of_fire_clear(
        attacker,
        target,
        src,
        (tx, ty, tz),
        weapon,
        rules,
        interner,
        cells,
        los,
    )
}

/// `CALL 0x004CC310` at 0x006F7642 with `InRange`'s own source and target
/// coordinates, the weapon from `[EBP+0x10]`, and the firer's house from
/// `this->+0x21C` (loaded at 0x006F7631 / 0x006F7511). Ares replaces the
/// call at those two loads (`TechnoClass_IsCloseEnoughToTarget_Obstacle
/// 1004D120`) and also passes the firer and the target `[EBP+0xC]`.
fn line_of_fire_clear(
    attacker: &GameEntity,
    target: RangeTarget<'_>,
    src: (i64, i64, i64),
    target_xyz: (i64, i64, i64),
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    los: &LineOfFireInputs<'_>,
) -> bool {
    line_of_fire::line_of_fire_blocking_cell(
        src,
        target_xyz,
        weapon,
        line_of_fire::LineOfFireParties {
            firing_house: Some(attacker.owner()),
            source_object: Some(attacker.stable_id()),
            target_object: match target {
                RangeTarget::Techno(target, _) => Some(target.stable_id()),
                _ => None,
            },
        },
        rules,
        cells,
        interner,
        los,
    )
    .is_none()
}

/// Resolve target coords for the 3D path. Applies LowFlying ground-snap on
/// entity targets; Cell targets retain their allocation and run their native
/// +48/+50 getters, including the WaterSet gate and raw structural bridge bit.
/// FootApproach4D5F6F shares this target surface read before its candidate scan.
pub(crate) fn resolve_target_coords_3d(
    target: &TargetKind,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
) -> Option<(i64, i64, i64)> {
    range_target_coords_3d(
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        rules,
        interner,
        cells,
        &mut RangeMemo::default(),
    )
}

/// The target's point as InRange measures to it, kept in `memo` when it read
/// only real cells.
fn range_target_coords_3d(
    target: RangeTarget<'_>,
    rules: &RuleSet,
    interner: &StringInterner,
    cells: &NativeCellQuery<'_>,
    memo: &mut RangeMemo,
) -> Option<(i64, i64, i64)> {
    if let Some(coords) = memo.coords {
        return coords;
    }
    let (coords, quiet) = match target {
        RangeTarget::Techno(target, target_status) => {
            let (rx, ry, sub_x, sub_y) = super::target_coords(target);
            let tx = i64::from(rx) * 256 + sub_x.to_num::<i64>();
            let ty = i64::from(ry) * 256 + sub_y.to_num::<i64>();
            let (low, quiet) = memo.flies(
                Party::Target,
                target,
                target_status,
                Some(cells),
                (rules, interner),
                false,
            );
            if low {
                let (tz, ground_quiet) = ground_target_z(tx as i32, ty as i32, cells);
                (tz.map(|tz| (tx, ty, tz)), quiet && ground_quiet)
            } else {
                // `object_world_z_leptons` has no fallback-cell side effects,
                // so compute it only when the target is not snapped to ground.
                let own_z = i64::from(object_world_z_leptons(
                    target,
                    target_status.on_bridge(),
                    Some(cells.terrain()),
                ));
                (Some((tx, ty, own_z)), quiet)
            }
        }
        RangeTarget::Terrain(target) => {
            // Terrain VT7F522C+48=5F65A0 retains Object Location; +50
            // remains Object5F6B60 before InRange6F7332's ground snap. That
            // flight test makes lookups the memo does not track, so the point
            // is not kept.
            let point = target.world_coord();
            let z = if target.is_low_flying_in_query(Some(cells)) {
                native_ground_target_z(point.x, point.y, cells)
            } else {
                Some(i64::from(point.z))
            };
            (
                z.map(|z| (i64::from(point.x), i64::from(point.y), z)),
                false,
            )
        }
        RangeTarget::Cell(cell) => cell_range_coords(cell, cells),
        RangeTarget::Missing => (None, true),
    };
    if RangeMemo::keeps(|| quiet) {
        memo.coords = Some(coords);
    }
    coords
}

pub(crate) fn native_cell_range_coords(
    cell: NativeCellIdentity,
    cells: &NativeCellQuery<'_>,
) -> Option<(i64, i64, i64)> {
    cell_range_coords(cell, cells).0
}

/// [`native_cell_range_coords`], and whether it read only real cells.
fn cell_range_coords(
    cell: NativeCellIdentity,
    cells: &NativeCellQuery<'_>,
) -> (Option<(i64, i64, i64)>, bool) {
    // A Dummy's point is its latest stamp: never kept.
    let real = matches!(cell, NativeCellIdentity::Real(_));
    let Some((x, y, z)) = native_cell_own_coords(cell, cells) else {
        return (None, real);
    };
    // Cell vt+0x50 (`0x004867E0`): true outside the WaterSet window.
    if cells.terrain().native_cell_is_water_set_tile(cell) {
        return (Some((x, y, z)), real);
    }
    let (z, quiet) = ground_target_z(x as i32, y as i32, cells);
    (z.map(|z| (x, y, z)), real && quiet)
}

/// InRange6F7340/6F7353: first read ground through Map578080, then
/// independently resolve Cell flags through Map565730. Both may stamp Dummy.
pub(crate) fn native_ground_target_z(x: i32, y: i32, cells: &NativeCellQuery<'_>) -> Option<i64> {
    ground_target_z(x, y, cells).0
}

/// [`native_ground_target_z`], and whether it read only real cells: a single
/// lookup at `(x, y)` supplies both ground height and bridge flags.
#[inline]
fn ground_target_z(x: i32, y: i32, cells: &NativeCellQuery<'_>) -> (Option<i64>, bool) {
    let terrain = cells.terrain();
    if let Some(level) = terrain.uniform_flat_level()
        && !terrain.has_bridge_height_flags()
        && cells.find_world(x, y).is_some()
    {
        return (
            Some(i64::from(crate::util::lepton::flat_ground_height_leptons(
                level,
            ))),
            true,
        );
    }
    let cell = cells.lookup_world(x, y);
    let Ok(ground) = crate::sim::sim_geo::ground_height_in_cell(
        cells,
        cell,
        crate::sim::components::DriveCoord { x, y, z: 0 },
    ) else {
        // Its cell is not known here, so nothing is kept.
        return (None, false);
    };
    let z = i64::from(if cells.flags(cell) & 0x100 != 0 {
        crate::sim::movement::ground_pose::deck_surface_z(cells, cell, ground)
    } else {
        ground
    });
    (Some(z), matches!(cell, NativeCellIdentity::Real(_)))
}

/// InRange6F7601 first reads source flags; only a structural span reaches
/// Map578080 at6F7617. The source comparison is strict, the target inclusive.
#[inline]
fn native_source_under_bridge(
    src: (i64, i64, i64),
    target_z: i64,
    cells: &NativeCellQuery<'_>,
) -> bool {
    let sx = src.0 as i32;
    let sy = src.1 as i32;
    if !cells.terrain().has_bridge_height_flags() && cells.find_world(sx, sy).is_some() {
        return false;
    }
    let cell = cells.lookup_world(sx, sy);
    if cells.flags(cell) & 0x100 == 0 {
        return false;
    }
    let Ok(ground) = crate::sim::sim_geo::ground_height_in_cell(
        cells,
        cell,
        crate::sim::components::DriveCoord { x: sx, y: sy, z: 0 },
    ) else {
        return false;
    };
    let top = i64::from(crate::sim::movement::ground_pose::deck_surface_z(
        cells, cell, ground,
    ));
    src.2 < top && target_z >= top
}

/// The target's own `GetCoords` Z (`vtable+0x48`), with NO low-flying snap —
/// the snap belongs to `InRange` 0x006F7332, not to this read.
fn target_own_z_leptons(target: RangeTarget<'_>, cells: &NativeCellQuery<'_>) -> Option<i64> {
    match target {
        RangeTarget::Techno(target, target_status) => Some(i64::from(object_world_z_leptons(
            target,
            target_status.on_bridge(),
            Some(cells.terrain()),
        ))),
        RangeTarget::Terrain(target) => Some(i64::from(target.world_coord().z)),
        RangeTarget::Cell(cell) => native_cell_own_coords(cell, cells).map(|(_, _, z)| z),
        RangeTarget::Missing => None,
    }
}

/// `TechnoClass::CanFireAt` 0x006F77B0 — the world point the range gate
/// measures FROM. Native builds it in three steps and hands the result to
/// `TechnoClass::InRange` 0x006F7220 at 0x006F78B8:
///
/// 1. `this->GetCoords()` at 0x006F77D3 — the attacker's own world point,
///    altitude included.
/// 2. `CellRangefinding=` (`WeaponType+0x134`, read at 0x006F7803): the point
///    is replaced by the attacker's OWN CELL — cell index from
///    `(coord + (coord < 0 ? 0xFF : 0)) >> 8` at 0x006F7821–0x006F7845, then
///    `CellClass::GetCoords` at 0x006F7866, so X/Y become the cell centre and Z
///    the ground under it. `+0x8C` (OnBridge) adds the deck offset at
///    0x006F7887. This is the key `[BlimpBomb]` carries and the reason the
///    Kirov's `Range=1.5` is measured from the ground, not from 750 leptons up.
/// 3. `this->IsHighFlying()` at 0x006F7895: the source Z is replaced by the
///    TARGET's own `GetCoords` Z, which cancels the height term for a
///    high-flying attacker. This is why a Kirov, a MiG or a Jumpjet never pays
///    its own altitude in the range check.
///
/// Both steps write the same Z slot, so a high-flying attacker with
/// `CellRangefinding=` ends on the target's Z — step 3 runs last.
///
/// Source CellRangefinding now resolves the real-or-Dummy allocation through
/// the caller's query domain, including signed truncation. The remaining
/// `Option` is a compatibility boundary for targets removed from the store,
/// unsupported slopes, or fixtures lacking exact physical Z and terrain;
/// ordinary live objects retain exact coordinates. Cell targets recover their
/// allocation before source queries, without restamping a retained Dummy.
pub fn fire_source_coords(
    attacker: &GameEntity,
    target: &TargetKind,
    weapon: &WeaponType,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: &ResolvedTerrainGrid,
    rules_context: (&RuleSet, &StringInterner),
) -> Option<(i64, i64, i64)> {
    fire_source_coords_in_query(
        attacker,
        target,
        weapon,
        entities,
        terrain_objects,
        &NativeCellQuery::canonical(terrain),
        rules_context,
    )
}

/// Source substitutions share the range caller's retained query identity.
pub(crate) fn fire_source_coords_in_query(
    attacker: &GameEntity,
    target: &TargetKind,
    weapon: &WeaponType,
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    cells: &NativeCellQuery<'_>,
    rules_context: (&RuleSet, &StringInterner),
) -> Option<(i64, i64, i64)> {
    fire_source_for_target(
        attacker,
        entities.status(attacker.stable_id()).unwrap_or_default(),
        RangeTarget::from_target(target, entities, terrain_objects, cells.terrain()),
        weapon,
        cells,
        rules_context,
        &mut RangeMemo::default(),
    )
}

/// [`fire_source_coords`] for a resolved target, reading the attacker's
/// flight height through `memo`.
pub(crate) fn fire_source_for_target(
    attacker: &GameEntity,
    attacker_status: crate::sim::entity_store::HotStatus,
    target: RangeTarget<'_>,
    weapon: &WeaponType,
    cells: &NativeCellQuery<'_>,
    rules_context: (&RuleSet, &StringInterner),
    memo: &mut RangeMemo,
) -> Option<(i64, i64, i64)> {
    let terrain = cells.terrain();
    let attacker_on_bridge = attacker_status.on_bridge();
    // `this->GetCoords()` at `0x006F77D3`, for every target class: a
    // building's foundation centre, any other object's Location.
    let origin = object_get_coords(attacker, attacker_on_bridge, Some(terrain));
    let mut x = i64::from(origin.x);
    let mut y = i64::from(origin.y);
    let mut z = i64::from(origin.z);

    if weapon.cell_rangefinding {
        // 6F7821..6F7845 truncates signed world XY toward zero before the
        // packed CellCoord lookup5657A0. Source substitution is independent
        // of whether the target is an Abstract or retained Cell receiver.
        let cell = cells.lookup(((x / 256) as i16, (y / 256) as i16));
        let (cell_x, cell_y, cell_z) = native_cell_own_coords(cell, cells)?;
        x = cell_x;
        y = cell_y;
        z = if attacker_on_bridge {
            i64::from(crate::sim::movement::ground_pose::deck_surface_z(
                cells,
                cell,
                cell_z as i32,
            ))
        } else {
            cell_z
        };
    }

    if memo.attacker_flies(attacker, attacker_status, Some(cells), rules_context, true) {
        z = target_own_z_leptons(target, cells)?;
    }

    Some((x, y, z))
}

/// `TechnoClass::IsOnBridge_ForFiring @ 0x00703B10`, GetFireError T35's
/// refusal of a Spawner launch: an object not on a deck (OnBridge `+0x8C`,
/// VERA's `on_bridge`) in or beside a bridge cell
/// ([`crate::map::bridge_facts::near_bridge`], shared with the render depth
/// fudge). A missing cell (off the map) answers nothing.
pub(crate) fn is_on_bridge_for_firing(
    entity: &GameEntity,
    on_bridge: bool,
    terrain: &ResolvedTerrainGrid,
) -> bool {
    !on_bridge
        && near_bridge_for_firing(
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
            terrain,
        )
}

/// The cell half of [`is_on_bridge_for_firing`], for any cell.
fn near_bridge_for_firing(rx: i32, ry: i32, terrain: &ResolvedTerrainGrid) -> bool {
    let flags = |dx: i32, dy: i32| {
        let x = u16::try_from(rx + dx).ok()?;
        let y = u16::try_from(ry + dy).ok()?;
        terrain.hot_cell_at(x, y).map(|cell| cell.raw_flags)
    };
    let Some(own) = flags(0, 0) else {
        return false;
    };
    crate::map::bridge_facts::near_bridge(
        own,
        [flags(0, 1), flags(0, -1), flags(1, 0), flags(-1, 0)],
        crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL,
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "in_range_cell_tests.rs"]
mod cell_query_tests;

/// Whether the attacker's normally selected weapon can currently reach this
/// target through the authoritative 3D `InRange` path.
///
/// gamemd-derived: SpawnManager mode 0 in `SpawnManagerClass::AI` @
/// `0x006B7230` calls the Unit owner's `TechnoClass::CanFireAtTarget` vslot
/// `0x006F7780`, which is `CanFireAt(target, SelectWeapon(target))`
/// (`0x006F77B0`) and ordinary `TechnoClass::InRange` @ `0x006F7220`. It asks
/// no legality: a target the weapon may not fire at is still in range.
pub fn can_fire_at_target(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    terrain: &ResolvedTerrainGrid,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
) -> bool {
    can_fire_at_target_kept(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        terrain,
        alliances,
        los,
        &mut RangeMemo::default(),
        None,
    )
}

/// [`can_fire_at_target`] with the live world for Phobos
/// `MultiWeaponCanFire` target qualification.
#[allow(clippy::too_many_arguments)]
pub fn can_fire_at_target_with_world(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    terrain: &ResolvedTerrainGrid,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> bool {
    can_fire_at_target_kept(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        terrain,
        alliances,
        los,
        &mut RangeMemo::default(),
        world,
    )
}

/// [`can_fire_at_target`] with the caller's memo and optional live world.
pub(crate) fn can_fire_at_target_kept(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    terrain: &ResolvedTerrainGrid,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    memo: &mut RangeMemo,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> bool {
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    can_fire_at_target_in_query_kept(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        &cells,
        alliances,
        los,
        Some(target),
        memo,
        world,
    )
}

/// `TechnoClass::Assign_Target`'s fire-particle teardown
/// (`0x006FCF61..0x006FCF86`) after an object or cell target was stored:
/// a live `+0x304` system is released unless CanFireAtTarget (vt+0x3AC)
/// accepts that target. The NULL case runs in the entity-local setter.
pub(crate) fn assign_target_fire_teardown(
    occupancy: &OccupancyGrid,
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    world: Option<&WeaponSelectionWorld<'_>>,
) {
    let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
        return;
    };
    if !entity.has_live_fire_particles() {
        return;
    }
    let Some(target) = entities.attack_target_at(slot).target() else {
        return;
    };
    if !techno_can_fire_at_target_with_world(
        occupancy,
        &*entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        id,
        target,
        rules,
        registry,
        world,
    ) && let Some(entity) = entities.get_mut(id)
    {
        entity.release_fire_particle_system();
    }
}

/// [`can_fire_at_target`] for the object `id` against `target`, on the
/// live map with the house alliances; false without a map.
pub fn techno_can_fire_at_target(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    techno_can_fire_at_target_with_world(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        target,
        rules,
        registry,
        None,
    )
}

/// [`techno_can_fire_at_target`] with the live world for Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn techno_can_fire_at_target_with_world(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> bool {
    resolved_terrain.is_some_and(|terrain| {
        can_fire_at_target_with_world(
            entities,
            terrain_objects,
            overlays,
            binary_frame,
            rules,
            interner,
            id,
            &target,
            terrain,
            Some(alliances),
            &LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(line_of_fire::CellBuildings::of(occupancy, entities)),
            },
            world,
        )
    })
}

/// [`techno_can_fire_at_target`] with a caller-chosen weapon record, the
/// shape Phobos' `KeepTargetOnMove` needs after it temporarily adds its
/// `ExtraDistance` to `WeaponType::Range`. The source, target class and every
/// other InRange gate stay the same owner as the ordinary check; only the
/// weapon argument differs, so a caller must have resolved it through
/// `GetWeapon`/`SelectWeapon` first.
pub(crate) fn in_range_with_weapon(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    terrain: &ResolvedTerrainGrid,
    los: &line_of_fire::LineOfFireInputs<'_>,
    weapon: &WeaponType,
    rules: &RuleSet,
) -> bool {
    let Some((attacker, status)) = entities.get_with_status(attacker_id) else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let target = RangeTarget::from_target(target, entities, terrain_objects, terrain);
    let mut memo = RangeMemo::default();
    let Some(source) = fire_source_for_target(
        attacker,
        status,
        target,
        weapon,
        &cells,
        (rules, interner),
        &mut memo,
    ) else {
        return false;
    };
    compute_range_target(
        attacker,
        status,
        source,
        target,
        weapon,
        rules,
        interner,
        &cells,
        los,
        Some(entities),
        &mut memo,
    )
}

/// CanFireAtTarget6F7780 with an explicit native map-query identity. This is
/// the same selected-weapon/source/InRange chain for simulation and input.
/// Ordinary callers select against `Some(target)`; the deployed Unit action
/// wrappers (740793/7403AA) explicitly select against NULL before measuring
/// their original target. The range itself remains one owner.
pub fn can_fire_at_target_in_query(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    selection_target: Option<&TargetKind>,
) -> bool {
    can_fire_at_target_in_query_kept(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        cells,
        alliances,
        los,
        selection_target,
        &mut RangeMemo::default(),
        None,
    )
}

/// [`can_fire_at_target_in_query`] with the live world for Phobos
/// `MultiWeaponCanFire`.
#[allow(clippy::too_many_arguments)]
pub fn can_fire_at_target_in_query_with_world(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    selection_target: Option<&TargetKind>,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> bool {
    can_fire_at_target_in_query_kept(
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        rules,
        interner,
        attacker_id,
        target,
        cells,
        alliances,
        los,
        selection_target,
        &mut RangeMemo::default(),
        world,
    )
}

/// [`can_fire_at_target_in_query`] with the caller's memo and optional live world.
fn can_fire_at_target_in_query_kept(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    target: &TargetKind,
    cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    alliances: Option<&HouseAlliances>,
    los: &line_of_fire::LineOfFireInputs<'_>,
    selection_target: Option<&TargetKind>,
    memo: &mut RangeMemo,
    world: Option<&WeaponSelectionWorld<'_>>,
) -> bool {
    let Some((attacker_slot, attacker)) = entities.get_in_hot_slot(attacker_id) else {
        return false;
    };
    let attacker_status = entities.status_at(attacker_slot);
    let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules) else {
        return false;
    };
    let Some((index, _)) = select_weapon_against_in_query_with_world(
        rules,
        attacker,
        attacker_obj,
        &combat_weapon::attacker_facts_with_gattling_stage(
            attacker,
            entities.mission_at(attacker_slot),
            attacker_obj,
            entities.gattling_at(attacker_slot).stage(),
        ),
        selection_target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        Some(cells),
        alliances,
        world,
    ) else {
        return false;
    };
    // CanFireAt6F77B0 reads GetWeapon(index), not a Warhead pointer. Keep
    // selection's index even when the selected slot has no resolved warhead.
    let Some(weapon) = combat_weapon::get_weapon_against(
        attacker,
        attacker_obj,
        index,
        entities,
        rules,
        interner,
        selection_target.copied(),
    ) else {
        return false;
    };
    let target = RangeTarget::from_target(target, entities, terrain_objects, cells.terrain());
    let Some(source) = fire_source_for_target(
        attacker,
        attacker_status,
        target,
        weapon,
        cells,
        (rules, interner),
        memo,
    ) else {
        return false;
    };
    compute_range_target(
        attacker,
        attacker_status,
        source,
        target,
        weapon,
        rules,
        interner,
        cells,
        los,
        Some(entities),
        memo,
    )
}

/// What [`mapless_in_range`] measures to.
#[derive(Clone, Copy)]
pub enum MaplessTarget<'a> {
    /// A Techno: its GetCoords, and its flight height and foundation.
    Techno(&'a GameEntity),
    /// Any other target's coordinates: a cell, a terrain object.
    Point(DriveCoord),
}

/// InRange in a world without resolved terrain (headless fixtures, pre-map
/// bring-up): the one answer the fire gate, the threat scan and the attack
/// cursor give there. gamemd always has a map, so this is VERA's policy, not
/// a second port of `TechnoClass::InRange` 0x006F7220: it runs that port's
/// steps that read no cell, in its order, between the GetCoords points.
///
/// Kept: the -512 sentinel first (`0x006F724E`), the reach
/// ([`reach_leptons`]: AirRangeBonus against a high flyer, an occupied
/// building's reach, the bunker and open-topped bonuses), MinimumRange, then
/// the arcing arm ([`arcing_reaches`]) or the target's foundation and the 3-D
/// distance ([`direct_reaches`]).
///
/// Only cells answer the rest, which this lets pass: the elevation bonus,
/// the low-flying target's ground snap, the source substitutions
/// (`CellRangefinding=`, a high flyer's target height), the bridge ceiling,
/// the under-bridge refusal and the line-of-fire walk.
pub fn mapless_in_range(
    attacker: &GameEntity,
    target: MaplessTarget<'_>,
    weapon: &WeaponType,
    rules: &RuleSet,
    interner: &StringInterner,
    entities: Option<&crate::sim::entity_store::EntityStore>,
) -> bool {
    if i64::from(weapon.range_leptons) == WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS {
        return true;
    }
    let (techno, point) = match target {
        MaplessTarget::Techno(entity) => {
            let status = entities
                .and_then(|store| store.status(entity.stable_id()))
                .unwrap_or_default();
            (
                Some((entity, status)),
                object_get_coords(entity, status.on_bridge(), None),
            )
        }
        MaplessTarget::Point(point) => (None, point),
    };
    let flies_high = techno.is_some_and(|(entity, status)| {
        is_high_flying(entity, status, None, Some((rules, interner)))
    });
    let range = reach_leptons(
        attacker,
        flies_high,
        modified_weapon_range(attacker, weapon, rules, interner, entities),
        rules,
        interner,
        entities,
    );
    let attacker_on_bridge = entities.is_some_and(|store| store.on_bridge(attacker.stable_id()));
    let source = object_get_coords(attacker, attacker_on_bridge, None);
    let src = (
        i64::from(source.x),
        i64::from(source.y),
        i64::from(source.z),
    );
    let target = (i64::from(point.x), i64::from(point.y), i64::from(point.z));
    if minimum_range_blocks(weapon, src, target) {
        return false;
    }
    let projectile = rules.weapon_projectile(weapon);
    if let Some(projectile) = projectile.filter(|p| p.arcing) {
        return arcing_reaches(src, target, range, projectile, rules);
    }
    let foundation = techno.map_or(0, |(entity, _)| {
        foundation_reach_leptons(entity, rules, interner)
    });
    direct_reaches(
        src,
        target,
        range + foundation,
        direct_reach_is_planar(attacker, rules.ares()),
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_interner;
    use crate::sim::movement::air_movement::{is_high_flying, is_low_flying};
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::Simulation;
    use crate::util::fixed_math::SimFixed;
    use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
    use crate::util::lepton::{HIGH_FLIGHT_THRESHOLD_LEPTONS, LEPTONS_PER_LEVEL};

    fn marked_status() -> crate::sim::entity_store::HotStatus {
        let mut status = crate::sim::entity_store::HotStatus::default();
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        status
    }

    fn ground_entity_at_level(level: u8) -> GameEntity {
        let mut e = GameEntity::test_default(1, "MTNK", "Test", 10, 10);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e
    }

    /// An aircraft `altitude_lep` above level-0 flat ground.
    fn aircraft_at_altitude(altitude_lep: i64) -> GameEntity {
        let mut e = GameEntity::test_default(2, "ORCA", "Test", 10, 10);
        e.set_category_for_test(EntityCategory::Aircraft);
        e.position
            .set_exact_z_leptons_for_test(Some(altitude_lep as i32));
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Fly);
        loco.set_speed_type_for_test(SpeedType::Winged);
        loco.set_movement_zone_for_test(MovementZone::Fly);
        e.locomotor = Some(loco);
        e
    }

    #[test]
    fn gsi_04_15_world_z_prefers_exact_signed_world_coordinate() {
        let mut entity = aircraft_at_altitude(1500);
        entity.position.set_rx_for_test(600);
        entity.position.set_ry_for_test(600);
        entity.position.set_z_for_test(9);
        entity.position.set_exact_z_leptons_for_test(Some(-137));

        let terrain = flat_terrain(1, 1);
        assert_eq!(
            crate::sim::movement::ground_pose::object_world_z_leptons(
                &entity,
                true,
                Some(&terrain)
            ),
            -137
        );
    }

    #[test]
    fn low_flight_includes_marked_ground_objects_below_the_native_threshold() {
        let marked = marked_status();
        let ground = ground_entity_at_level(5);
        assert!(is_low_flying(&ground, marked, None, None));

        let grounded_air = aircraft_at_altitude(0);
        assert!(is_low_flying(&grounded_air, marked, None, None));

        let low = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(is_low_flying(&low, marked, None, None));

        let high = aircraft_at_altitude(1500);
        assert!(!is_low_flying(&high, marked, None, None));
    }

    #[test]
    fn is_high_flying_inverse_threshold() {
        let marked = marked_status();
        let just_below = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS - 1);
        assert!(!is_high_flying(&just_below, marked, None, None));

        let at_threshold = aircraft_at_altitude(HIGH_FLIGHT_THRESHOLD_LEPTONS);
        assert!(is_high_flying(&at_threshold, marked, None, None));

        let cruise = aircraft_at_altitude(1500);
        assert!(is_high_flying(&cruise, marked, None, None));

        let ground = ground_entity_at_level(5);
        assert!(!is_high_flying(&ground, marked, None, None));
    }

    // ─── Fixtures for compute_in_range tests ────────────────────────────

    pub(super) fn flat_terrain(w: u16, h: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            w,
            h,
            crate::map::resolved_terrain::test_filled_smudge_cell,
        )
    }

    #[test]
    fn retained_cell_range_matches_original_geometry_and_query_order() {
        let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/walk_cell_range.json",
        ))
        .unwrap();
        assert_original_range_rows(&rows);
    }

    #[test]
    fn bunker_range_matches_original_direct_arcing_and_class_controls() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/walk_cell_range_bunker.json",
        ))
        .unwrap();
        assert_original_range_rows(&native["rows"]);
    }

    fn assert_original_range_rows(rows: &serde_json::Value) {
        // The projectile's Arcing=, SubjectToElevation= and Floater=
        // combinations, one bit each.
        let projectile_ini = |bits: usize| {
            let flag = |bit: usize| if bits & bit != 0 { "yes" } else { "no" };
            format!(
                "Range=3\nProjectile=Bullet\nWarhead=WH\n[Bullet]\nArcing={}\n\
                     SubjectToElevation={}\nFloater={}\nSubjectToWalls=no\nSubjectToCliffs=no",
                flag(4),
                flag(2),
                flag(1)
            )
        };
        let mut variants: [RuleSet; 8] =
            std::array::from_fn(|bits| rules_with_weapon(&projectile_ini(bits), "", ""));
        // GameEntity fixtures use the thread's interner; register these
        // identities before taking the read-only snapshot for native queries.
        for name in ["ATKR", "TGT", "Test"] {
            crate::sim::intern::test_intern(name);
        }
        let interner = test_interner();
        let entities = Simulation::new();
        for (index, row) in rows.as_array().unwrap().iter().enumerate() {
            let input = &row["input"];
            let bits = usize::from(input["arcing"] == true) * 4
                + usize::from(input["subject_to_elevation"] == true) * 2
                + usize::from(input["floater"] == true);
            let mut building_rules = input.get("building").map(|building| {
                let foundation = crate::rules::foundation::FOUNDATION_TABLE[
                    building["foundation_id"].as_u64().unwrap() as usize
                ];
                RuleSet::from_ini_with_fixed_art_for_test(
                    &IniFile::from_str(&format!(
                        "[BuildingTypes]\n0=ATKR\n[InfantryTypes]\n0=TGT\n\
                         [ATKR]\nPrimary=GUN\nCanBeOccupied={}\nCanOccupyFire={}\nAirRangeBonus={}\n\
                         [TGT]\nStrength=300\n[GUN]\n{}\n[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
                        building["can_be_occupied"].as_bool().unwrap_or(true),
                        building["can_occupy_fire"].as_bool().unwrap_or(true),
                        input["air_range_bonus"].as_i64().unwrap_or(0) / 256,
                        projectile_ini(bits),
                    )),
                    &IniFile::from_str(&format!("[ATKR]\nFoundation={}\n", foundation.name)),
                ).unwrap()
            });
            let mut mobile_rules = input.get("air_range_bonus").map(|bonus| {
                rules_with_weapon(
                    &projectile_ini(bits),
                    &format!("AirRangeBonus={}\n", bonus.as_i64().unwrap() / 256),
                    "",
                )
            });
            let rules = building_rules
                .as_mut()
                .or(mobile_rules.as_mut())
                .unwrap_or(&mut variants[bits]);
            rules.garrison_rules.bunker_weapon_range_bonus =
                input["bunker_bonus"].as_i64().unwrap_or(0) as i32;
            rules.general.gravity = input["gravity"].as_i64().unwrap_or(0) as i32;
            rules.garrison_rules.occupy_weapon_range =
                input["occupy_range"].as_i64().unwrap_or(5) as i32;
            rules.garrison_rules.open_topped_range_bonus =
                input["open_topped_bonus"].as_i64().unwrap_or(2) as i32;
            rules.elevation_model = input.get("elevation").map_or_else(
                crate::rules::ruleset::ElevationModel::default,
                |model| crate::rules::ruleset::ElevationModel {
                    increment: model[0].as_i64().unwrap() as i32,
                    increment_bonus: NativeF64Bits::from_bits(model[1].as_f64().unwrap().to_bits()),
                    bonus_cap: NativeF64Bits::from_bits(model[2].as_f64().unwrap().to_bits()),
                },
            );
            let rules = &*rules;
            let mut terrain = flat_terrain(32, 32);
            terrain
                .set_projectile_water_set_base(input["water_base"].as_i64().unwrap_or(314) as i32);
            let defaults = serde_json::json!([{"coord":[10,10]},{"coord":[11,10]}]);
            let cells = input.get("cells").unwrap_or(&defaults).as_array().unwrap();
            let mut allocated = Vec::new();
            for cell in cells {
                let x = cell["coord"][0].as_u64().unwrap() as u16;
                let y = cell["coord"][1].as_u64().unwrap() as u16;
                allocated.push((x, y));
                let out = terrain.cell_mut_for_test(x, y).unwrap();
                out.level = cell["level"].as_i64().unwrap_or(0) as u8;
                out.slope_type = cell["slope"].as_u64().unwrap_or(0) as u8;
                out.final_tile_index = cell["tile"].as_i64().unwrap_or(0) as i32;
                out.bridge_facts.raw_flags = cell["flags"].as_u64().unwrap_or(0) as u32;
            }
            terrain.test_set_native_allocated_cells(&allocated);
            terrain.test_set_dummy_cell_level_slope(
                input["dummy"]["level"].as_i64().unwrap_or(0) as i8,
                input["dummy"]["slope"].as_u64().unwrap_or(0) as u8,
            );
            terrain
                .shared_cell_dummy()
                .write_raw_flags(input["dummy"]["flags"].as_u64().unwrap_or(0) as u32);
            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let source = input
                .get("source")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([2624, 2624, 0]));
            let (x, y, z) = (
                source[0].as_i64().unwrap() as i32,
                source[1].as_i64().unwrap() as i32,
                source[2].as_i64().unwrap() as i32,
            );
            let mut actor =
                GameEntity::test_default(1, "ATKR", "Test", (x / 256) as u16, (y / 256) as u16);
            let category = if let Some(building) = input.get("building") {
                actor.seldom.type_facts.set_foundation_for_test(
                    rules.object("ATKR").unwrap().foundation.clone().into(),
                );
                actor
                    .passenger_role_mut_for_test()
                    .occupants_mut()
                    .set_ids_for_test(
                        (2..2 + building["occupants"].as_u64().unwrap_or(1))
                            .rev()
                            .collect(),
                    );
                EntityCategory::Structure
            } else if input["unit"] == true {
                EntityCategory::Unit
            } else {
                EntityCategory::Infantry
            };
            actor.set_category_for_test(category);
            if input["bunkered"] == true {
                actor.bunker.set_bunker_link_for_test(
                    crate::sim::docking::bunker_link::BunkerLink::Installed(3),
                );
            }
            actor
                .position
                .set_sub_x_for_test(SimFixed::from_num(x % 256));
            actor
                .position
                .set_sub_y_for_test(SimFixed::from_num(y % 256));
            actor.position.set_exact_z_leptons_for_test(Some(z));
            let actor_marked = input["marked"].as_bool().unwrap_or(false);
            let actor_on_bridge = input["on_bridge"].as_bool().unwrap_or(false);
            let mut actor_store = Simulation::new();
            actor_store.substrate.entities.insert(actor.clone());
            if let Some(status) = actor_store.substrate.entities.status_mut_for_test(1) {
                status
                    .lifecycle_mut_for_test()
                    .set_cell_marked_for_test(actor_marked);
                status.set_on_bridge_for_test(actor_on_bridge);
            }
            let actor_status = actor_store.substrate.entities.status(1).unwrap();
            if !row["source_geometry"].is_null() {
                let geometry = object_get_coords(&actor, actor_on_bridge, Some(&terrain));
                assert_eq!(
                    serde_json::json!([geometry.x, geometry.y, geometry.z]),
                    row["source_geometry"],
                    "row {index}: GetCoords"
                );
            }
            if input["open_topped"] == true {
                actor.set_passenger_role_for_test(
                    crate::sim::passenger::PassengerRole::inside_for_test(2, true),
                );
            }
            let mut weapon = rules.weapon("GUN").unwrap().clone();
            weapon.range_leptons = input["range"].as_i64().unwrap_or(768) as i32;
            weapon.minimum_range_leptons = input["minimum"].as_i64().unwrap_or(0) as i32;
            weapon.cell_rangefinding = input["cell_rangefinding"].as_bool().unwrap_or(false);
            let native_source = row["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event[0] == "range")
                .unwrap();
            // Each bonus InRange computed (`0x006F6F60`, `0x006F70E0`), from
            // the target lookup's Dummy state: no elevation row's source
            // lookups (CellRangefinding) restamp it first.
            let assert_bonuses = |target: RangeTarget<'_>, cells: &NativeCellQuery<'_>| {
                for bonus in row["bonuses"].as_array().into_iter().flatten() {
                    let arm = match bonus[0].as_str().unwrap() {
                        "direct" => ElevationArm::Direct,
                        _ => ElevationArm::Arcing,
                    };
                    let (drop, _) = elevation_drop(
                        &actor,
                        actor_status,
                        target,
                        rules,
                        &interner,
                        cells,
                        &mut RangeMemo::default(),
                    );
                    assert_eq!(
                        elevation_arm_leptons(drop, arm),
                        bonus[1].as_i64().unwrap(),
                        "row {index}: {} bonus",
                        bonus[0]
                    );
                }
            };
            if let Some(object) = input.get("target_object") {
                // CanFireAt `0x006F77B0` against an Infantry object.
                let at = |axis: usize| object["location"][axis].as_i64().unwrap() as i32;
                let mut target = GameEntity::test_default(
                    2,
                    "TGT",
                    "Test",
                    (at(0) / 256) as u16,
                    (at(1) / 256) as u16,
                );
                target.set_category_for_test(EntityCategory::Infantry);
                target
                    .position
                    .set_sub_x_for_test(SimFixed::from_num(at(0) % 256));
                target
                    .position
                    .set_sub_y_for_test(SimFixed::from_num(at(1) % 256));
                target.position.set_exact_z_leptons_for_test(Some(at(2)));
                let target_marked = object["marked"].as_bool().unwrap_or(true);
                let mut objects = Simulation::new();
                objects.substrate.entities.insert(actor.clone());
                if let Some(status) = objects.substrate.entities.status_mut_for_test(1) {
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(actor_marked);
                    status.set_on_bridge_for_test(actor_on_bridge);
                }
                objects.substrate.entities.insert(target);
                if let Some(status) = objects.substrate.entities.status_mut_for_test(2) {
                    status
                        .lifecycle_mut_for_test()
                        .set_cell_marked_for_test(target_marked);
                }
                let target = TargetKind::Entity(2);
                let cells = NativeCellQuery::canonical(&terrain);
                let source = fire_source_coords_in_query(
                    &actor,
                    &target,
                    &weapon,
                    &objects.substrate.entities,
                    &objects.terrain_objects,
                    &cells,
                    (rules, &interner),
                )
                .unwrap();
                assert_eq!(
                    serde_json::json!([source.0, source.1, source.2]),
                    native_source[1],
                    "row {index}: source"
                );
                let actual = compute_in_range_in_query(
                    &actor,
                    source,
                    &target,
                    &weapon,
                    rules,
                    &interner,
                    &objects.substrate.entities,
                    &objects.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                );
                assert_eq!(Some(actual), row["result"].as_bool(), "row {index}: object");
                let dummy = cells.dummy().snapshot().coord;
                assert_eq!(serde_json::json!([dummy.0, dummy.1]), row["dummy_coord"]);
                assert_bonuses(
                    RangeTarget::from_target(
                        &target,
                        &objects.substrate.entities,
                        &objects.terrain_objects,
                        &terrain,
                    ),
                    &cells,
                );
                continue;
            }
            let target = input
                .get("target")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([3036, 2780, 123]));
            let coord = (
                (target[0].as_i64().unwrap() / 256) as i16,
                (target[1].as_i64().unwrap() / 256) as i16,
            );
            let identity = terrain.native_cell_identity(coord);
            let range_target = RangeTarget::Cell(identity);
            let cells = NativeCellQuery::canonical(&terrain);
            let source = fire_source_for_target(
                &actor,
                actor_status,
                range_target,
                &weapon,
                &cells,
                (rules, &interner),
                &mut RangeMemo::default(),
            )
            .unwrap();
            assert_eq!(
                serde_json::json!([source.0, source.1, source.2]),
                native_source[1],
                "row {index}: source"
            );
            if !row["target_geometry"].is_null() {
                let geometry = native_cell_range_coords(identity, &cells).unwrap();
                assert_eq!(
                    serde_json::json!([geometry.0, geometry.1, geometry.2]),
                    row["target_geometry"],
                    "row {index}: target geometry"
                );
            }
            // Restart only the supplied coordinate prestate for the composed
            // production call; all queried level/slope/flags stayed unchanged.
            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let identity = terrain.native_cell_identity(coord);
            let actual = cell_target_in_range(
                &actor,
                identity,
                &weapon,
                rules,
                &interner,
                &terrain,
                &LineOfFireInputs::terrain_only(),
                Some(&actor_store.substrate.entities),
            );
            assert_eq!(actual, row["result"].as_bool(), "row {index}: full range");
            let dummy = terrain.dummy_cell_requested_coord();
            assert_eq!(
                serde_json::json!([dummy.0, dummy.1]),
                row["dummy_coord"],
                "row {index}: final Dummy"
            );
            // Ordinary force-fire represents the same retained allocation as
            // TargetKind::Cell. Source lookups must be allowed to restamp a
            // shared Dummy before target+48 reads it; resolving the requested
            // target coordinate again would undo that native ordering.
            for isolated in [true, false] {
                terrain.stamp_dummy_cell_requested_coord(99, 98);
                let cells = if isolated {
                    NativeCellQuery::isolated(&terrain)
                } else {
                    NativeCellQuery::canonical(&terrain)
                };
                cells.lookup(coord);
                let target = TargetKind::Cell(coord.0 as u16, coord.1 as u16);
                let source = fire_source_coords_in_query(
                    &actor,
                    &target,
                    &weapon,
                    &actor_store.substrate.entities,
                    &entities.terrain_objects,
                    &cells,
                    (rules, &interner),
                )
                .unwrap();
                let actual = compute_in_range_in_query(
                    &actor,
                    source,
                    &target,
                    &weapon,
                    rules,
                    &interner,
                    &actor_store.substrate.entities,
                    &entities.terrain_objects,
                    &cells,
                    &LineOfFireInputs::terrain_only(),
                );
                assert_eq!(
                    Some(actual),
                    row["result"].as_bool(),
                    "row {index}: ordinary isolated={isolated}"
                );
                let dummy = cells.dummy().snapshot().coord;
                assert_eq!(
                    serde_json::json!([dummy.0, dummy.1]),
                    row["dummy_coord"],
                    "row {index}: ordinary Dummy isolated={isolated}"
                );
                if isolated {
                    assert_eq!(terrain.dummy_cell_requested_coord(), (99, 98));
                }
            }
            terrain.stamp_dummy_cell_requested_coord(99, 98);
            let identity = terrain.native_cell_identity(coord);
            assert_bonuses(
                RangeTarget::Cell(identity),
                &NativeCellQuery::canonical(&terrain),
            );
        }
    }

    /// The body [`NativeCellQuery::lookup_world`] had before it asked
    /// [`NativeCellQuery::find_world`], kept as the reference: the real cell
    /// it found, or the coordinate its miss stamped.
    fn old_lookup_world(cells: &NativeCellQuery<'_>, x: i32, y: i32) -> Result<usize, (i16, i16)> {
        let (x, y) = (x / 256, y / 256);
        let grid = cells.terrain().cell_grid();
        let index = y.wrapping_shl(grid.shift()).wrapping_add(x);
        if let Some((rx, ry)) = grid.coord_from_index(i64::from(index))
            && let Some(real) = cells
                .terrain()
                .native_fixed_cell_index(rx as i16, ry as i16)
        {
            return Ok(real);
        }
        Err((x as i16, y as i16))
    }

    /// [`NativeCellQuery::find_world`] finds the cell the old lookup
    /// arithmetic found, and stamps nothing, and
    /// [`NativeCellQuery::lookup_world`] answers and stamps as that body did:
    /// on both grid widths, at points that wrap by row or past `i32`, are
    /// negative, lie off the map, or fall on a cell left unallocated.
    #[test]
    fn find_world_finds_what_the_old_lookup_arithmetic_found() {
        let mut unallocated = flat_terrain(16, 16);
        let allocated: Vec<(u16, u16)> = (0..16)
            .flat_map(|y| (0..16).map(move |x| (x, y)))
            .filter(|&cell| cell != (3, 4))
            .collect();
        unallocated.test_set_native_allocated_cells(&allocated);
        let (mut real, mut missed) = (0, 0);
        for terrain in [flat_terrain(16, 16), unallocated, flat_terrain(520, 3)] {
            let cells = NativeCellQuery::canonical(&terrain);
            let side = i32::from(terrain.cell_grid().side());
            let axis = [
                i32::MIN,
                i32::MIN + 255,
                -side * 256 - 1,
                -(side - 3) * 256 - 7,
                -257,
                -256,
                -255,
                -1,
                0,
                128,
                3 * 256 + 5,
                4 * 256 + 128,
                15 * 256 + 255,
                16 * 256,
                519 * 256,
                520 * 256,
                (side + 3) * 256 + 9,
                i32::MAX - 256,
                i32::MAX,
            ];
            for x in axis {
                for y in axis {
                    let old = old_lookup_world(&cells, x, y);
                    cells.dummy().stamp_coord(1, 1);
                    assert_eq!(cells.find_world(x, y), old.ok(), "({x}, {y})");
                    assert_eq!(cells.coord(NativeCellIdentity::Dummy), (1, 1), "({x}, {y})");
                    let cell = cells.lookup_world(x, y);
                    let stamped = cells.coord(NativeCellIdentity::Dummy);
                    match old {
                        Ok(index) => {
                            assert_eq!(cell, NativeCellIdentity::Real(index), "({x}, {y})");
                            assert_eq!(stamped, (1, 1), "({x}, {y})");
                            real += 1;
                        }
                        Err(stamp) => {
                            assert_eq!(cell, NativeCellIdentity::Dummy, "({x}, {y})");
                            assert_eq!(stamped, stamp, "({x}, {y})");
                            missed += 1;
                        }
                    }
                }
            }
        }
        assert!(real > 0 && missed > 0, "{real} found, {missed} missed");
        // Points that wrap onto real cells of the 512-wide grid: by row, both
        // ways, and past `i32` in the row shift.
        let terrain = flat_terrain(16, 16);
        let cells = NativeCellQuery::canonical(&terrain);
        for ((x, y), cell) in [
            ((513 * 256, 128), (1, 1)),
            ((-509 * 256 - 7, 4 * 256 + 128), (3, 3)),
            ((128, i32::MIN), (0, 0)),
            ((515 * 256 + 9, i32::MAX), (3, 0)),
        ] {
            let found = cells
                .find_world(x, y)
                .map(|index| cells.coord(NativeCellIdentity::Real(index)));
            assert_eq!(found, Some(cell), "({x}, {y})");
        }
    }

    /// A memo kept across one attacker's range questions answers, and stamps
    /// the shared Dummy, as reading everything again does: it keeps only the
    /// reads that stamped nothing. Every case but the first reads one of the
    /// memo's values through the Dummy (an attacker or a target off the map,
    /// a target with no exact point, the bridge ceiling's cell), and each
    /// question's stamps are compared in order. A memo that kept everything
    /// leaves some of them out, which the comparison sees.
    #[test]
    fn a_kept_range_memo_answers_and_stamps_as_reading_again() {
        let elevation = "[ElevationModel]\nElevationIncrement=1\n\
                         ElevationIncrementBonus=1\nElevationBonusCap=4\n";
        let interner = test_interner();
        let mut terrain = flat_terrain(16, 16);
        // The attacker's half stands four levels up.
        for cell in terrain
            .cells_mut_for_test()
            .iter_mut()
            .filter(|cell| cell.rx < 8)
        {
            cell.level = 4;
        }
        let at = |mut entity: GameEntity, z: Option<i32>| {
            entity.position.set_exact_z_leptons_for_test(z);
            entity
        };
        let up = Some(4 * LEPTONS_PER_LEVEL as i32);
        let attacker = at(ground_attacker(6, 8, 4, "ATKR"), up);
        let target = at(ground_target(11, 8, 0, "TGT"), Some(0));
        let off_target = at(ground_target(40, 3, 0, "TGT"), Some(0));
        let marked = marked_status();
        let mut unmarked_status = marked;
        unmarked_status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
        let unmarked = off_target.clone();
        // Each case, and the arms (`Arcing=`) on which it reads a value the
        // memo could keep through the Dummy.
        let cases: [(
            &str,
            GameEntity,
            GameEntity,
            crate::sim::entity_store::HotStatus,
            &[&str],
        ); 6] = [
            (
                "both on the map",
                attacker.clone(),
                target.clone(),
                marked,
                &[],
            ),
            (
                "a high attacker off the map",
                at(ground_attacker(20, 8, 4, "ATKR"), up),
                target.clone(),
                marked,
                &["yes", "no"],
            ),
            (
                "a low attacker off the map",
                at(ground_attacker(20, 8, 4, "ATKR"), Some(0)),
                target,
                marked,
                &["yes", "no"],
            ),
            (
                "a target off the map",
                attacker.clone(),
                off_target,
                marked,
                &["yes", "no"],
            ),
            (
                "a target off the map with no exact point",
                attacker.clone(),
                at(ground_target(40, 3, 0, "TGT"), None),
                marked,
                &["yes", "no"],
            ),
            // Only the arcing arm's ceiling reads its cell.
            (
                "an unmarked target off the map",
                attacker,
                unmarked,
                unmarked_status,
                &["yes"],
            ),
        ];
        let sources = [
            (6, 8, 4),
            (2, 8, 4),
            (9, 8, 0),
            (13, 3, 0),
            (-3, 8, 0),
            (6, 30, 0),
            (20, 8, 0),
            (36, 3, 0),
            (38, 3, 0),
            (41, 5, 0),
        ]
        .map(|(x, y, level)| (x * 256 + 128, y * 256 + 128, level * LEPTONS_PER_LEVEL));
        for arcing in ["yes", "no"] {
            let rules = rules_with_weapon(
                &format!(
                    "Damage=10\nROF=20\nRange=6\nWarhead=WH\nProjectile=SHOT\n\n\
                     [SHOT]\nArcing={arcing}\nSubjectToElevation=yes\n\n{elevation}"
                ),
                "",
                "",
            );
            let weapon = rules.weapon("GUN").expect("weapon");
            for (name, attacker, target, target_status, dummy_arms) in &cases {
                // Each question's answer, its stamps in order and the Dummy
                // after it, with one memo kept across the questions.
                let ask_all = |keep: Option<bool>| {
                    with_forced_keep(keep, || {
                        let cells = NativeCellQuery::canonical(&terrain);
                        let mut memo = RangeMemo::default();
                        let asked: Vec<_> = sources
                            .iter()
                            .map(|&src| {
                                cells.dummy().stamp_coord(1, 1);
                                let (answer, stamps) = cells.dummy().trace_stamps(|| {
                                    compute_range_target(
                                        attacker,
                                        marked,
                                        src,
                                        RangeTarget::Techno(target, *target_status),
                                        weapon,
                                        &rules,
                                        &interner,
                                        &cells,
                                        &LineOfFireInputs::default(),
                                        None,
                                        &mut memo,
                                    )
                                });
                                (answer, stamps, cells.coord(NativeCellIdentity::Dummy))
                            })
                            .collect();
                        (asked, memo)
                    })
                };
                let (again, _) = ask_all(Some(false));
                let (kept, memo) = ask_all(None);
                assert_eq!(kept, again, "{name}, arcing {arcing}");
                if dummy_arms.contains(&arcing) {
                    assert_ne!(
                        ask_all(Some(true)).0,
                        again,
                        "{name}, arcing {arcing}: keeping every read leaves out no stamp"
                    );
                } else if dummy_arms.is_empty() {
                    // Every read found a real cell, so all of them are kept.
                    assert!(
                        matches!(memo.attacker_high, Some(Some(_)))
                            && matches!(memo.target_high, Some(Some(_)))
                            && matches!(memo.elevation, Some(Some(_)))
                            && matches!(memo.coords, Some(Some(_))),
                        "{name}, arcing {arcing}"
                    );
                }
            }
        }
    }

    fn rules_with_weapon(weapon_ini: &str, attacker_ini: &str, target_ini: &str) -> RuleSet {
        let ini_str = format!(
            "[InfantryTypes]\n\n\
             [VehicleTypes]\n0=ATKR\n1=TGT\n\n\
             [AircraftTypes]\n\n\
             [BuildingTypes]\n\n\
             [ATKR]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=GUN\n{attacker_ini}\n\n\
             [TGT]\nStrength=300\nArmor=heavy\nSpeed=6\n{target_ini}\n\n\
             [GUN]\n{weapon_ini}\n\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let ini = IniFile::from_str(&ini_str);
        RuleSet::from_ini(&ini).expect("rules parse")
    }

    fn ground_attacker(rx: u16, ry: u16, level: u8, type_ref: &str) -> GameEntity {
        let mut e = GameEntity::test_default(100, type_ref, "Attackers", rx, ry);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e
    }

    fn ground_target(rx: u16, ry: u16, level: u8, type_ref: &str) -> GameEntity {
        let mut e = GameEntity::test_default(200, type_ref, "Defenders", rx, ry);
        e.position.set_z_for_test(level);
        e.set_category_for_test(EntityCategory::Unit);
        e
    }

    fn src_at_cell(rx: u16, ry: u16, level: u8) -> (i64, i64, i64) {
        (
            rx as i64 * 256 + 128,
            ry as i64 * 256 + 128,
            level as i64 * LEPTONS_PER_LEVEL,
        )
    }

    #[test]
    fn gsi_04_03b_cell_ground_z_uses_center_and_range_bridge_delta() {
        let mut terrain = flat_terrain(1, 1);
        terrain.set_projectile_water_set_base(314);
        terrain.cells_mut_for_test()[0].slope_type = 1;
        let cell = terrain.native_cell_identity((0, 0));
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52))
        );
        terrain.cells_mut_for_test()[0].has_bridge_deck = true;
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52))
        );
        terrain.cells_mut_for_test()[0].bridge_facts.raw_flags = 0x100;
        assert_eq!(
            native_cell_range_coords(cell, &NativeCellQuery::canonical(&terrain)),
            Some((128, 128, 52 + i64::from(BRIDGE_DECK_HEIGHT_LEPTONS)))
        );
    }

    // Test 11: the `TechnoClass::InRange` 0x006F7220 bridge gate (block at
    // 0x006F75FB), plus recorded residuals for the separate bridge gates that
    // live in `TechnoClass::GetFireError` 0x006FC0B0 and are not ported.

    /// Ares InRange hooks 0x6F7511/0x6F7631 (`1004D120`) hand the firer and
    /// its target to `FindFirstImpenetrableObstacle 1006E1F0`: a solid
    /// building refuses a `SubjectToBuildings=` shot past it, while its own
    /// cells never block a shot at it.
    #[test]
    fn ares_a_solid_building_refuses_shots_past_it_but_not_at_it() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=ATKR\n1=TGT\n[BuildingTypes]\n0=BLDG\n\
                 [ATKR]\nPrimary=GUN\n[TGT]\nStrength=300\n[BLDG]\nStrength=300\n\
                 [GUN]\nDamage=1\nROF=20\nRange=8\nWarhead=WH\nProjectile=SHOT\n\
                 [SHOT]\nSubjectToBuildings=yes\n[WH]\nVerses=100%\n",
            ),
            &IniFile::from_str("[BLDG]\nSolidHeight=2\n"),
        )
        .unwrap();
        let weapon = rules.weapon("GUN").expect("weapon");
        let attacker = ground_attacker(2, 2, 0, "ATKR");
        let mut world = Simulation::new();
        world.substrate.entities.insert(attacker.clone());
        world
            .substrate
            .entities
            .status_mut_for_test(100)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        world
            .substrate
            .entities
            .insert(ground_target(6, 2, 0, "TGT"));
        world
            .substrate
            .entities
            .status_mut_for_test(200)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        world
            .substrate
            .entities
            .insert(GameEntity::test_default_of_category(
                300,
                "BLDG",
                "Defenders",
                4,
                2,
                EntityCategory::Structure,
            ));
        // Its cells: the shot at it samples (3, 2) before reaching (4, 2).
        for rx in [3, 4] {
            world.substrate.occupancy.add(
                rx,
                2,
                300,
                MovementLayer::Ground,
                None,
                CellListInsertion::AppendBuilding,
            );
        }
        let interner = test_interner();
        let terrain = flat_terrain(16, 16);
        let in_range = |target| {
            compute_in_range(
                &attacker,
                src_at_cell(2, 2, 0),
                &TargetKind::Entity(target),
                weapon,
                &rules,
                &interner,
                &world.substrate.entities,
                &world.terrain_objects,
                &terrain,
                &LineOfFireInputs {
                    buildings: Some(line_of_fire::CellBuildings::of(
                        &world.substrate.occupancy,
                        &world.substrate.entities,
                    )),
                    ..Default::default()
                },
            )
        };
        assert!(!in_range(200), "the building between them refuses the shot");
        assert!(in_range(300), "a shot at the building itself");
    }

    #[test]
    fn open_topped_range_bonus_sums_type_overrides_then_global_fallbacks() {
        let make_rules = |transport_key: &str, passenger_key: &str| {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nPhobos=yes\n\
                 [CombatDamage]\nOpenToppedRangeBonus=5\nOpenTransport.RangeBonus=2\n\
                 [VehicleTypes]\n0=APC\n[APC]\nStrength=100\nOpenTopped=yes\n\
                 {transport_key}\n\
                 [InfantryTypes]\n0=GI\n[GI]\nStrength=100\n\
                 {passenger_key}\n"
            )))
            .expect("open-topped range rules")
        };
        let rules = make_rules("OpenTopped.RangeBonus=3", "OpenTransport.RangeBonus=4");
        let mut sim = Simulation::new();
        sim.interner = test_interner();
        let apc_id = sim.interner.intern("APC");
        let gi_id = sim.interner.intern("GI");
        let mut transport = GameEntity::test_default(1, "APC", "Test", 10, 10);
        transport.set_type_ref_for_test(apc_id);
        transport.set_category_for_test(EntityCategory::Unit);
        sim.substrate.entities.insert(transport);
        let mut passenger = GameEntity::test_default(2, "GI", "Test", 10, 10);
        passenger.set_type_ref_for_test(gi_id);
        passenger.set_category_for_test(EntityCategory::Infantry);
        passenger.set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::boarded_for_test(1, true),
        );
        sim.substrate.entities.insert(passenger.clone());
        let bonus = |passenger: &GameEntity, rules: &RuleSet| {
            open_topped_range_bonus_leptons(
                passenger,
                rules,
                &sim.interner,
                Some(&sim.substrate.entities),
            )
        };
        assert_eq!(
            bonus(&passenger, &rules),
            (3 + 4) * 256,
            "transport type bonus + passenger type bonus"
        );
        let without_passenger = make_rules("OpenTopped.RangeBonus=3", "");
        assert_eq!(
            bonus(&passenger, &without_passenger),
            (3 + 2) * 256,
            "passenger type falls back to [CombatDamage] OpenTransport.RangeBonus"
        );
        let without_transport = make_rules("", "");
        assert_eq!(
            bonus(&passenger, &without_transport),
            (5 + 2) * 256,
            "transport type falls back to [CombatDamage] OpenToppedRangeBonus"
        );
        let mut outside = passenger.clone();
        outside.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::default());
        assert_eq!(
            bonus(&outside, &rules),
            0,
            "a passenger not in an open transport gets no bonus"
        );

        let stock_rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n\
             [CombatDamage]\nOpenToppedRangeBonus=5\nOpenTransport.RangeBonus=2\n\
             [VehicleTypes]\n0=APC\n[APC]\nStrength=100\nOpenTopped=yes\n\
             OpenTopped.RangeBonus=3\n\
             [InfantryTypes]\n0=GI\n[GI]\nStrength=100\n\
             OpenTransport.RangeBonus=4\n",
        ))
        .expect("stock open-topped range rules");
        assert!(!stock_rules.phobos());
        assert_eq!(
            bonus(&passenger, &stock_rules),
            5 * 256,
            "Phobos=no ignores the type keys and adds only [CombatDamage] OpenToppedRangeBonus"
        );

        let mut without_transporter = passenger.clone();
        without_transporter.set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::inside_for_test(1, true),
        );
        assert_eq!(
            bonus(&without_transporter, &rules),
            5 * 256,
            "Phobos 0x6F72D2 with no Transporter falls back to the stock global bonus"
        );
    }
}
