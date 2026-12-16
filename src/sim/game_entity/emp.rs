//! Ares EMP for every Foot mover and for every EMP-prone building.
//! The Techno+504 counter and held Anim have one private owner; the existing powered-unit owner keeps +1C8.
//! Installed Bullet46920B ->100536E0/10062320 and AI6FAF0D ->10053DF0.
//! Evidence/transport bounds: tools/rules_oracle/ares_emp.{py,json,meta.json};
//! full chain ownership and residuals: docs/en/ares-emp.md.
use super::GameEntity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::AnimStore;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::ObjectPlacementScope;
pub(crate) use receiver::ares_cell_spread_items;
pub(crate) use receiver::ares_cell_spread_technos;
pub(crate) use receiver::copy_ares_emp_to_undeployed;
pub(crate) use receiver::finish_ares_emp_recovery;
pub(crate) use receiver::update_ares_emp_operability;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct EmpState {
    remaining: i32,
    sparkle: Option<u64>,
    last_mission: i32,
}
const DEFAULT_EMP_STATE: EmpState = EmpState {
    remaining: 0,
    sparkle: None,
    last_mission: -1,
};

impl Default for EmpState {
    fn default() -> Self {
        // Installed TechnoExt constructor10042D20/10042D27.
        DEFAULT_EMP_STATE
    }
}

impl crate::util::sparse::SparseDefault for EmpState {
    fn sparse_default() -> &'static Self {
        &DEFAULT_EMP_STATE
    }
}
impl GameEntity {
    /// Techno+504, the signed EMP counter (positive while under EMP).
    pub fn emp_remaining(&self) -> i32 {
        self.attachments().emp.remaining
    }
    /// vt+0x37C IsUnderEMP: Techno `0x0070EFD0` reads `+0x504 > 0`, and the
    /// Unit override `0x00746C90` also answers yes while the Unit's death
    /// counter (`+0x6D8`) runs.
    pub fn is_under_emp(
        &self,
        unit_death_counter: crate::sim::animation::UnitDeathCounter,
    ) -> bool {
        Self::under_emp(
            self.attachments().emp.remaining,
            (self.category() == crate::map::entities::EntityCategory::Unit)
                .then_some(unit_death_counter.get()),
        )
    }
    /// Firestorm 2.0 `Is_Immobilized` (vt+0x2A4), the ancestor of vt+0x37C:
    /// the Infantry override `0x004D5B10` answers yes while the web timer
    /// (`+0x370`) runs, else the Techno body `0x006321A0` (EMP). Only the
    /// Firestorm consumers read it: Can_Fire, Can_Player_Move/Fire, the
    /// deploy admissions, Walk's step, recloaking and the lead-object ranker.
    pub fn is_immobilized(
        &self,
        frame: i32,
        unit_death_counter: crate::sim::animation::UnitDeathCounter,
    ) -> bool {
        self.is_under_emp(unit_death_counter) || self.is_webbed(frame)
    }
    /// [`Self::is_under_emp`] from the raw counters: `+0x504` and, for a
    /// Unit, `+0x6D8`.
    pub(crate) fn under_emp(emp_remaining: i32, unit_death_counter: Option<i32>) -> bool {
        emp_remaining > 0 || unit_death_counter.is_some_and(|counter| counter != -1)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_emp_remaining_for_test(&mut self, remaining: i32) {
        if self.attachments().emp.remaining != remaining {
            self.attachments_mut().emp.remaining = remaining;
        }
    }
    /// Kratos `ImmuneEffect::ImmuneLogic`: `Immune.EMP=yes` writes the
    /// Techno EMP lock counter to zero on every active frame.
    pub(crate) fn clear_kratos_ae_emp_lock(&mut self) {
        if self.attachments().emp.remaining != 0 {
            self.attachments_mut().emp.remaining = 0;
        }
    }
    pub(crate) fn emp_sparkle(&self) -> Option<u64> {
        self.attachments().emp.sparkle
    }
    /// UpdateSparkle10062FE0 holds its new sparkle, through
    /// [`EntityStore::hold_emp_sparkle`](crate::sim::entity_store::EntityStore::hold_emp_sparkle).
    pub(in crate::sim) fn hold_emp_sparkle(
        &mut self,
        anim: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.attachments_mut().emp.sparkle = Some(anim);
    }
    pub(crate) fn emp_anim_pointer_expired(&mut self, expired: u64) {
        if self.attachments().emp.sparkle == Some(expired) {
            self.attachments_mut().emp.sparkle = None;
        }
    }
    /// Ares TechnoExt+14 EMPLastMission, which EnableEMPEffect2 (10062980,
    /// `sim::powered_by`) also writes and DisableEMPEffect2 reads.
    pub(crate) fn emp_last_mission(&self) -> i32 {
        self.attachments().emp.last_mission
    }
    /// EnableEMPEffect2 saves the mission DisableEMPEffect2 restores.
    pub(crate) fn remember_emp_last_mission(&mut self, raw: i32) {
        if self.attachments().emp.last_mission != raw {
            self.attachments_mut().emp.last_mission = raw;
        }
    }
    /// Installed IsDeactivationAdvisable10062D60, shared by the EMP and
    /// PoweredBy (`sim::powered_by`) deactivations.
    pub(crate) fn ares_deactivation_advisable(
        &self,
        mission: crate::sim::mission::MissionCom,
    ) -> bool {
        receiver::advisable(mission)
    }
    pub(crate) fn hash_emp_state<H: Hasher>(&self, hasher: &mut H) {
        if self.attachments().emp.is_stored() && *self.attachments().emp != DEFAULT_EMP_STATE {
            b"techno-emp-v1".hash(hasher);
            self.attachments().emp.hash(hasher);
        }
    }
}

mod receiver {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::{object_type::ObjectType, ruleset::RuleSet, warhead_type::WarheadType};
    use crate::sim::ext_modules::modifiers::Immunity;
    use crate::sim::{
        anim_class::AnimWorldCoord,
        components::AnimClassSpawnDescriptor,
        mission::MissionType,
        world::{FrameEffects, Simulation},
    };
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum EmpDelivery {
        Rejected,
        Applied,
        /// Deliberate later mechanisms; never represented by a generic offline bool.
        Unsupported,
    }
    /// Installed10062476..100624B4: the shared getCappedDuration branches
    /// (signed32 addition wraps), then max0.
    fn capped_duration(old: i32, delta: i32, cap: i32) -> i32 {
        crate::sim::timer::ares_capped_duration(old, delta, cap).max(0)
    }
    fn duration_delta(duration: i32, modifier: NativeF64Bits) -> i32 {
        X87::fistp_i32_masked(X87::mul(
            X87::load_i32(duration),
            X87::load_f64(if duration > 0 {
                modifier
            } else {
                NativeF64Bits::ONE
            }),
        ))
    }
    pub(super) fn advisable(mission: crate::sim::mission::MissionCom) -> bool {
        // Installed10062D60 calls vt184: original5B3040 returns current+AC,
        // or queued+B4 when current is NONE. LastMission separately saves rawAC.
        !matches!(
            mission.effective().known(),
            Some(MissionType::Unload | MissionType::Selling | MissionType::Construction)
        )
    }
    impl GameEntity {
        /// isEMPImmune10062D90's type and rank terms: the type's
        /// `ImmuneToEMP=`, else IsTypeEMPProne's default, or the rank's
        /// `EMPIMMUNE`. A type without EMP rules is immune.
        pub(crate) fn ares_emp_immune(&self, object: &ObjectType, rules: &RuleSet) -> bool {
            let Some(kind) = object.emp_rules() else {
                return true;
            };
            let default_immune = match self.category() {
                EntityCategory::Infantry => !object.cyborg,
                // IsTypeEMPProne: every other Foot type is prone unless Organic.
                EntityCategory::Unit | EntityCategory::Aircraft => object.organic,
                EntityCategory::Structure => !building_emp_prone(object, rules),
            };
            kind.immune().unwrap_or(default_immune)
                || object
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.emp_immune(self.veterancy.rank()))
        }
    }
    /// IsTypeEMPProne for a BuildingType, inlined in isEMPImmune10062D90
    /// (10062DC0..10062E32): an InvisibleInGame (+0x1701) type never is; a
    /// Powered (+0x1573) type with a positive drain (+0xEE4) is, and so is a
    /// Radar (+0x16A4) type, one whose SuperWeapon (+0x16F0) or SuperWeapon2
    /// (+0x16F4) index is not negative, an UndeploysInto (+0x408), PowersUnit
    /// (+0x40C), Sensors (+0xC9D), LaserFencePost (+0x16BE) or GapGenerator
    /// (+0xCD1) one. Each kind's effect is its existing owner's: the shared
    /// Deactivate/Reactivate (factory queues, Ares1004CCB0/1004CDC0), the
    /// operational edge4549B0 (gap, PowersUnit, sensors, Prism network,
    /// captives) and Is_Operational4555D0 (clones, fire), the House tech and
    /// Super passes, and Mission_Selling's hook44A04C for an undeployer.
    fn building_emp_prone(object: &crate::rules::object_type::ObjectType, rules: &RuleSet) -> bool {
        let super_weapon = |name: Option<&str>| {
            name.and_then(|name| rules.super_weapon_index(name))
                .is_some()
        };
        !object.invisible_in_game
            && ((object.powered && object.power_drain() > 0)
                || object.radar
                || super_weapon(object.super_weapon.as_deref())
                || super_weapon(object.super_weapon2.as_deref())
                || object.undeploys_into.is_some()
                || object.powers_unit.is_some()
                || object.sensors
                || object.laser_fence_post
                || object.gap_generator)
    }
    /// Installed10035C26..10035D74 ring/row cursor. The first ring differs
    /// from gamemd's static AreaDamage table, and this cursor extends to256.
    fn visit_emp_cells(center: (i16, i16), radius: i32, mut visit: impl FnMut((i16, i16))) {
        visit(center);
        for ring in 1..=radius {
            let (mut x, mut y) = (-1i32, -ring);
            let (mut advance, mut mirror_advance) = (true, true);
            loop {
                visit((
                    center.0.wrapping_add(x as i16),
                    center.1.wrapping_add(y as i16),
                ));
                if x == 1 && y == ring {
                    break;
                }
                if advance {
                    x += 1;
                    advance = x == 0;
                } else if x < 0 {
                    x = -x;
                    advance = mirror_advance;
                } else {
                    y += 1;
                    let magnitude = y.abs();
                    x = -2 * (ring - magnitude) - 1;
                    let edge = x + magnitude;
                    advance = edge >= 0;
                    if edge < 0 {
                        x = if edge == -1 {
                            x + 1
                        } else {
                            -ring + magnitude / 2
                        };
                    }
                    mirror_advance = advance;
                }
            }
        }
    }
    /// Native100767F2 squares signed wrapped XYZ differences, FSQRTs and
    /// compares against CellSpread*256. Compare squared nonnegative lengths
    /// instead: ordinary map deltas have exact integer squares in binary64,
    /// avoid integer sqrt truncation, and are deterministic on every target.
    /// Native FSQRT rounding at arbitrary fractional boundaries is a residual;
    /// native corpus pins exact zero, half-cell and nonzero-Z controls.
    fn emp_ground_in_range(
        impact: crate::sim::projectile::ProjectileCoord,
        coord: [i32; 3],
        spread: f64,
    ) -> bool {
        let delta = [
            coord[0].wrapping_sub(impact.x),
            coord[1].wrapping_sub(impact.y),
            coord[2].wrapping_sub(impact.z),
        ];
        let cutoff = spread * 256.0;
        if cutoff < 0.0 || cutoff.is_nan() {
            return false;
        }
        let square = delta.map(|value| {
            let value = f64::from(value);
            value * value
        });
        square[0] + square[1] + square[2] <= cutoff * cutoff
    }
    impl Simulation {
        /// Installed Bullet46920B calls this pre-effect even when Damage=0.
        /// The victims are getCellSpreadItems' (ground lists and the in-air
        /// FootClass pass); the airborne ones are mostly Fly/Jumpjet movers,
        /// which [`Self::deliver_ares_emp`] takes like the ground ones.
        pub(crate) fn apply_ares_emp_detonation(
            &mut self,
            impact: crate::sim::projectile::ProjectileCoord,
            source: Option<u64>,
            warhead: &WarheadType,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) {
            if !warhead.ares_rules().is_some_and(|emp| emp.duration() != 0) {
                return;
            }
            for target in ares_cell_spread_items(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                impact,
                warhead.cell_spread_f64,
                rules,
            ) {
                let result = self.deliver_ares_emp(target, source, warhead, rules, effects);
                if result == EmpDelivery::Unsupported {
                    log::debug!("Ares EMP victim {target} requires a later dependency chain");
                }
            }
        }
    }

    /// Helpers::Alex::getCellSpreadItems (Ares.dll 10076660) with
    /// includeInAir, as all three callers (applyIronCurtain 10052890,
    /// applyAttachedEffect 10052700, CreateEMPulse 10062240) pass it: the
    /// Technos on the cells [`Self::ares_cell_spread_technos`] walks, then
    /// every FootClass::Array object (`0x8B3DC4`) whose Location lies
    /// within `spread * 256` of the impact and whose GetHeight (vt+0x1C8)
    /// is above 0, as one set in UniqueID order. The final pass drops an
    /// InvisibleInGame Building and any object whose GetCoords (vt+0x48)
    /// lies beyond `spread * 256`; an Aircraft whose IsInAir (vt+0x54)
    /// holds counts half its distance.
    pub(crate) fn ares_cell_spread_items(
        occupancy: &OccupancyGrid,
        entity_store: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        impact: crate::sim::projectile::ProjectileCoord,
        spread: f64,
        rules: &RuleSet,
    ) -> Vec<u64> {
        use crate::sim::movement::{air_movement, ground_pose};
        let range = X87::fistp_i32_masked(X87::add(
            X87::load_f64(NativeF64Bits::from_bits(spread.to_bits())),
            X87::load_f64(NativeF64Bits::from_bits(0.99f64.to_bits())),
        )) as u32;
        let cells = resolved_terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let center = crate::sim::movement::coord_cell(crate::sim::components::DriveCoord {
            x: impact.x,
            y: impact.y,
            z: impact.z,
        });
        let terrain = resolved_terrain;
        let keep = |occupant: u64| -> Option<(i32, u64)> {
            let entity = entity_store.get(occupant)?;
            if entity.category() == EntityCategory::Structure
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|kind| kind.invisible_in_game)
            {
                return None;
            }
            let coord = ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(occupant),
                entity_store,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )?;
            // `dist * 0.5 <= spread * 256` is `dist <= 2 * spread * 256`
            // exactly: both scale by a power of two.
            let reach = if entity.category() == EntityCategory::Aircraft
                && air_movement::is_high_flying(
                    entity,
                    entity_store.status(occupant).unwrap_or_default(),
                    terrain,
                    Some((rules, interner)),
                ) {
                spread * 2.0
            } else {
                spread
            };
            emp_ground_in_range(impact, [coord.x, coord.y, coord.z], reach)
                .then(|| (entity.native_unique_id(), occupant))
        };
        let mut candidates = Vec::new();
        ares_cell_spread_technos(occupancy, resolved_terrain, center, range, |occupant| {
            candidates.extend(keep(occupant));
        });
        // The includeInAir pass: the whole FootClass array, limbo and dead
        // rows too (each caller rejects those itself).
        let entities = entity_store;
        for index in 0..entities.foot_registry_len() {
            let Some(foot) = entities.foot_registry_at(index) else {
                continue;
            };
            let Some((entity, status)) = entities.get_with_status(foot) else {
                continue;
            };
            let location = ground_pose::object_location(entity, status.on_bridge(), terrain);
            if emp_ground_in_range(impact, [location.x, location.y, location.z], spread)
                && air_movement::current_fly_height(entity, status.on_bridge(), terrain) > 0
            {
                candidates.extend(keep(foot));
            }
        }
        // Native set comparator10035BA8/100765BA uses signed Abstract+10,
        // including equality: two references to the same UID deliver once.
        candidates.sort_by_key(|(uid, _)| *uid);
        candidates.dedup_by_key(|(uid, _)| *uid);
        candidates.into_iter().map(|(_, id)| id).collect()
    }

    /// Ares `CellSpreadIterator<TechnoClass>`, the walk getCellSpreadItems
    /// (10035C26..10035D74) and the IvanBombs spread (10056550) share:
    /// each object, in list order, on the ground list of every cell
    /// within `range` rings of `center` (the range clamped to 256), or on
    /// the bridge list of a bridge cell (`+0x100`).
    pub(crate) fn ares_cell_spread_technos(
        occupancy_grid: &OccupancyGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        center: (i16, i16),
        range: u32,
        mut visit: impl FnMut(u64),
    ) {
        use crate::map::{cell_index::NativeCellIdentity, resolved_terrain::NativeCellQuery};
        use crate::sim::movement::locomotor::MovementLayer;
        let cells = terrain.map(NativeCellQuery::canonical);
        visit_emp_cells(center, range.min(256) as i32, |requested| {
            let (rx, ry, layer) = if let Some(cells) = cells.as_ref() {
                //10035B2A..10035B48 indexes the fixed cell array and
                // skips null, rather than stamping MapClass's Dummy.
                let Some(index) = cells
                    .terrain()
                    .native_fixed_cell_index(requested.0, requested.1)
                else {
                    return;
                };
                let cell = NativeCellIdentity::Real(index);
                let (x, y) = cells.coord(cell);
                (
                    x as u16,
                    y as u16,
                    if cells.flags(cell) & 0x100 != 0 {
                        MovementLayer::Bridge
                    } else {
                        MovementLayer::Ground
                    },
                )
            } else {
                (
                    requested.0 as u16,
                    requested.1 as u16,
                    MovementLayer::Ground,
                )
            };
            if let Some(occupancy) = occupancy_grid.get(rx, ry) {
                for occupant in occupancy.iter_layer(layer) {
                    visit(occupant.entity_id);
                }
            }
        });
    }

    impl Simulation {
        /// One actual10062320 delivery. Supported victims are the Foots of
        /// every mover, human or AI, in or out of a team, with or
        /// without spawn, slave or capture managers, harvesters, falling and
        /// mind-controlled ones included, and every EMP-prone building.
        fn deliver_ares_emp(
            &mut self,
            target: u64,
            source: Option<u64>,
            warhead: &WarheadType,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) -> EmpDelivery {
            let Some(settings) = warhead
                .ares_rules()
                .filter(|settings| settings.duration() != 0)
            else {
                return EmpDelivery::Rejected;
            };
            let Some((victim, status)) = self.substrate.entities.get_with_status(target) else {
                return EmpDelivery::Rejected;
            };
            let Some(object) = self.interner.object_type(victim.type_ref(), rules) else {
                return EmpDelivery::Rejected;
            };
            let Some(kind) = object.emp_rules() else {
                return EmpDelivery::Rejected;
            };
            let source_owner = source
                .and_then(|source| self.substrate.entities.get(source))
                .map(|source| source.owner());
            let allied = source_owner.is_some_and(|owner| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(&self.house_alliances),
                    &self.interner,
                    owner,
                    victim.owner(),
                )
            });
            if !settings.can_affect_house(
                source_owner.is_some(),
                source_owner == Some(victim.owner()),
                allied,
                warhead.affects_allies,
            )
                // 10062357..10062376: a victim whose BunkerLinkedItem
                // (Techno+0x2E4) is a Building, a tank in a Tank Bunker, is
                // spared unless the Warhead PenetratesBunker (+0x146).
                || (victim.bunker.link().installed_in().is_some() && !warhead.penetrates_bunker)
                || status.is_warped_out()
                || crate::sim::superweapon::invulnerability::is_invulnerable(
                    victim.invulnerability(),
                    self.session.binary_frame(),
                )
                || status.in_limbo()
                || !status.is_object_alive()
            {
                return EmpDelivery::Rejected;
            }
            // A module's `ImmunityFlags` bit 5 replaces the type and rank terms.
            if victim.module_immune(Immunity::Emp, victim.ares_emp_immune(object, rules)) {
                return EmpDelivery::Rejected;
            }
            if source_owner == Some(victim.owner()) && object.type_immune {
                // Reuse every represented rank-specific weapon slot. Native
                // scans20; semantics/configuration of18/19 are a separate
                // unresolved getter/reader boundary, not guessed new slots.
                let elite = victim.veterancy.rank() >= 200;
                if (0..crate::rules::object_type::WEAPON_SLOT_COUNT).any(|index| {
                    (if elite {
                        object.elite_weapon_at(index)
                    } else {
                        object.weapon_at(index)
                    })
                    .and_then(|name| rules.weapon(name))
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .and_then(|wh| wh.ares_rules())
                    .is_some_and(|emp| emp.duration() != 0)
                }) {
                    return EmpDelivery::Rejected;
                }
            }
            let verses = f64::from_bits(warhead.interaction(object.armor_id()).multiplier().bits());
            if verses.abs() < 0.001 {
                return EmpDelivery::Rejected;
            }
            // Restrict the new producer by actual dependency support, not a
            // fabricated immunity. An unsupported victim is observable to tests.
            // Native10062320 tests no mover. Every admitted one reaches only
            // shared owners: Deactivate's Power_Off (Hover's override spins and
            // settles, Fly's spins a moving one), the Ares deactivated-Unit
            // stop, Teleport's deactivated MoveTo refusal1005D3E0, and for a
            // flying Aircraft (a Rocket too) the crash of enableEMPEffect10062B40
            // or the inlined Threshold in-air arm. A falling object keeps falling (ObjectAI5F3F11 tests
            // no deactivation) and lands offline; a mind-controlled one keeps
            // its controller. A Tunnel mover keeps the base Power_Off and a
            // Process (0x00728E30) that tests no power. Deactivate's
            // ResetOrdersToGuard (0x0070F850) clears its destination
            // (vt+0x480 with null), which reaches its Stop_Moving (0x00728C00):
            // a dig-in becomes DugOut and a sinking one PreDigOut. Below the cells it
            // is off every cell list (Mark UP) and below height 0, so neither
            // gather pass reaches it. A Foot without a locomotor stays
            // unsupported. A Prism tower in a forwarding
            // network leaves it at its next operational sample (Ares
            // 10016950, hook454B3D on the4549B0 off edge), as it does going
            // offline; delivery itself touches no network link.
            if victim.category() != EntityCategory::Structure && victim.locomotor.is_none() {
                return EmpDelivery::Unsupported;
            }
            if crate::sim::production::unit_in_contact_war_factory(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                target,
                rules,
            ) {
                return EmpDelivery::Rejected;
            }
            let delta = duration_delta(settings.duration(), kind.modifier());
            let threshold = kind.threshold();
            let old = victim.attachments().emp.remaining;
            let remaining = capped_duration(old, delta, settings.cap());
            //10062625 first activation may select Type/General fallback;
            //1006256D refresh only supplies the explicit WH pointer. Preserve
            // that provenance when a prior held Anim has expired.
            let first_activation = old <= 0 && remaining > 0;
            let sparkle_name = settings
                .sparkles()
                .or_else(|| {
                    if first_activation {
                        kind.sparkles().unwrap_or_else(|| rules.emp_sparkles())
                    } else {
                        None
                    }
                })
                .map(str::to_owned);
            if remaining != old {
                self.substrate
                    .entities
                    .get_mut(target)
                    .expect("live EMP target")
                    .attachments_mut()
                    .emp
                    .remaining = remaining;
            }
            if old > 0 && remaining == 0 {
                disable_ares_emp(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &*self.team_script_vm,
                    &mut self.houses,
                    &self.map,
                    &mut self.power_states,
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    target,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                // Ares3.0 10062526..10062563: healing EMP raises65 then64.
                // Natural expiry calls Disable directly and raises neither.
                // Both calls resolve the current Tag; actions may remove it.
                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(effects);
                self.dispatch_object_tag_event(
                    target,
                    65,
                    Some(target),
                    source,
                    context.reborrow(),
                );
                if self.substrate.entities.is_object_alive(target) {
                    self.dispatch_object_tag_event(target, 64, Some(target), None, context);
                }
            } else if old <= 0 && remaining > 0 {
                let died = self.enable_ares_emp(target, source, rules, effects);
                // 100624C5..10062509 checks Alive before63 and again before
                //62. The generic raise has no source; retain the current Tag
                //rather than a pre-callback attachment. Neither check skips
                //the common threshold/sparkle tail in the native body.
                let mut context =
                    crate::sim::world::UninitContext::new(rules).with_effects(effects);
                if self.substrate.entities.is_object_alive(target) {
                    self.dispatch_object_tag_event(
                        target,
                        63,
                        Some(target),
                        source,
                        context.reborrow(),
                    );
                    if self.substrate.entities.is_object_alive(target) {
                        self.dispatch_object_tag_event(target, 62, Some(target), None, context);
                    }
                }
                // LAB_100625EF: a crashing Aircraft goes through TechnoExt::Destroy
                // (10044300) with the firer as killer, after both events.
                if died {
                    crate::sim::powered_by::ares_techno_destroy(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        target,
                        source,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, effects);
                    return EmpDelivery::Applied;
                }
            } else if old == remaining {
                return EmpDelivery::Applied;
            }
            if remaining > 0
                && ares_emp_threshold_exceeded(
                    &self.substrate.entities,
                    &self.interner,
                    self.map.resolved_terrain.as_ref(),
                    target,
                    threshold,
                    rules,
                )
            {
                crate::sim::powered_by::ares_techno_destroy(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    target,
                    source,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                return EmpDelivery::Applied;
            }
            if first_activation || settings.sparkles().is_some() {
                ares_emp_sparkle(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    target,
                    sparkle_name.as_deref(),
                    rules,
                );
            }
            EmpDelivery::Applied
        }
    }

    /// TechnoTypeExt+13C EMP.Threshold, inlined in10062320 after a
    /// delivery leaves the counter positive: the live counter above
    /// |Threshold| destroys a positive-Threshold victim, and a negative
    /// one only while IsInAir (vt+0x54) without a Parachute (+0x88), not
    /// crashing, and, for a Foot, neither held (+0x6AD) nor dropped
    /// (+0x6AE) by a Magnetron.
    fn ares_emp_threshold_exceeded(
        entities: &EntityStore,
        interner: &StringInterner,
        terrain: Option<&ResolvedTerrainGrid>,
        target: u64,
        threshold: i32,
        rules: &RuleSet,
    ) -> bool {
        let Some((entity, status)) = entities.get_with_status(target) else {
            return false;
        };
        // Signed compare of the wrapped absolute value, as native.
        if threshold == 0 || threshold.wrapping_abs() >= entity.attachments().emp.remaining {
            return false;
        }
        threshold > 0
            || (crate::sim::movement::air_movement::is_high_flying(
                entity,
                status,
                terrain,
                Some((rules, interner)),
            ) && entity.parachute_animation().is_none()
                && !entity.crash.is_crashing()
                && (!entity.category().is_foot()
                    || (!entity.lift().may_end() && !entity.lift().swap_active())))
    }

    impl Simulation {
        /// Installed enableEMPEffect10062B40. True when a flying Aircraft
        /// must crash instead (its first branch, before any other write).
        fn enable_ares_emp(
            &mut self,
            target: u64,
            source: Option<u64>,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) -> bool {
            let Some((entity, status)) = self.substrate.entities.get_with_status(target) else {
                return false;
            };
            let category = entity.category();
            let building = category == EntityCategory::Structure;
            // GetHeight (vt+0x1C8) above 0 crashes it unless a Magnetron
            // holds (+0x6AD) or dropped (+0x6AE) it.
            if category == EntityCategory::Aircraft
                && crate::sim::movement::air_movement::current_fly_height(
                    entity,
                    status.on_bridge(),
                    self.map.resolved_terrain.as_ref(),
                ) > 0
                && !entity.lift().may_end()
                && !entity.lift().swap_active()
            {
                return true;
            }
            if building {
                //10062B58..98: House dirty, then DisableStuff452480. Online660
                // is independent and must stay unchanged during EMP.
                let owner = self.substrate.entities.get(target).unwrap().owner();
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.request_tech_recheck();
                }
                Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
                crate::sim::building_art::set_building_stuff_enabled(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lighting_sources,
                    &self.houses,
                    &self.map.resolved_terrain,
                    &self.power_states,
                    target,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
                //10062B73..10062B91: a Radar (+16A4) or SpySat (+16A5) type
                // dirties RecheckRadar (House+5779).
                if ares_emp_radar_provider(&self.substrate.entities, &self.interner, target, rules)
                {
                    self.power_states.house_mut(owner).recheck_radar();
                }
            }
            if let Some((entity, mission)) = self.substrate.entities.get_mut_with_mission(target) {
                entity.attachments_mut().emp.last_mission = mission.current().raw();
            }
            // After LastMission (TechnoExt+14): a Temporal warper lets go, a Magnetron
            // releases its held object, and a Foot leaves its team
            // (LiberateMember(this, -1, false)), all before Deactivate.
            Self::temporal_release_if_warping(
                &mut self.substrate,
                &mut self.houses,
                &mut self.power_states,
                target,
                rules.ares_form(),
            );
            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.lift().target().is_some())
            {
                self.release_locomotor(
                    target,
                    true,
                    rules,
                    Some(rules.overlay_registry()),
                    effects,
                );
            }
            if category.is_foot() {
                let placement_scope_depth = self.object_placement_scope_depth();
                crate::sim::teams::leave_team(
                    placement_scope_depth,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.session,
                    &mut *self.team_script_vm,
                    &self.houses,
                    &mut self.trigger_runtime,
                    target,
                    false,
                );
                self.apply_call_follow_ups(rules, effects);
            }
            if self
                .substrate
                .entities
                .hot_of(target)
                .is_some_and(|hot| !hot.status().is_offline() && advisable(hot.mission()))
            {
                self.ares_deactivate_with_reselection(target, rules, effects);
            }
            // After Deactivate: CaptureManager FreeAll, updateSpawnManager
            //(10063070) with the firer, then the inlined SuspendWork.
            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.capture_manager().is_some())
            {
                self.free_all_captures(target, rules, Some(rules.overlay_registry()), effects);
            }
            crate::sim::powered_by::ares_update_spawn_manager(
                &mut self.substrate,
                &mut self.interner,
                self.session.binary_frame(),
                target,
                source,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate
                .update_slave_manager(target, SlaveManager::suspend_work);
            announce_ares_emp_attack(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.super_weapons,
                target,
                rules,
                effects,
            );
            // NotifyUnderAttack's House Tag walk, before 100624C5 reads Alive.
            self.apply_call_follow_ups(rules, effects);
            false
        }
    }

    /// Installed EMPulse::announceAttack10062150, the last call of
    /// enableEMPEffect10062B40. Its Owner == PlayerPtr test (10062162)
    /// is the human-house test here: the House Tags NotifyUnderAttack
    /// raises are state every peer shares, and the app plays the radar
    /// event and EVA for the local owner alone. In a game with several
    /// humans native raises those Tags on the victim's client only.
    /// A gatherer building (Type+5EC) and a Unit Harvester (+E0E) or
    /// gatherer get CreateRadarEvent(4) at GetMapCoords41BEA0 and
    /// EVA_OreMinerUnderAttack (100621F9..1006222C); another building
    /// neither Insignificant (+232) nor BaseNormal=no (+154F) gets
    /// NotifyUnderAttack4F93E0 for PlayerPtr (100621B3..100621CB),
    /// which returns at once for a 1x1 undeployer (4F93EB..4F93FB).
    fn announce_ares_emp_attack(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        fog: &FogState,
        alliances: &crate::sim::house_diplomacy::HouseAlliances,
        sounds: &mut FrameChannel<SimSoundEvent>,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        super_weapons: &SuperWeapons,
        target: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::combat::{UnderAttackEvent, UnderAttackLine};
        let Some(entity) = entities.get(target) else {
            return;
        };
        if !houses
            .get(&entity.owner())
            .is_some_and(|house| house.is_human())
        {
            return;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            return;
        };
        let line = match entity.category() {
            EntityCategory::Structure if object.resource_gatherer => UnderAttackLine::OreMiner,
            EntityCategory::Structure
                if !object.insignificant
                    && object.base_normal
                    && !object.is_1x1_with_undeploy() =>
            {
                UnderAttackLine::House { allies: false }
            }
            EntityCategory::Unit if object.harvester || object.resource_gatherer => {
                UnderAttackLine::OreMiner
            }
            _ => return,
        };
        // The ore-miner cell is Location's; NotifyUnderAttack's own radar
        // cell is GetCoords' (the foundation centre, 4F950E).
        let (rx, ry) = if line == UnderAttackLine::OreMiner {
            (entity.position.rx(), entity.position.ry())
        } else {
            let Some((rx, ry, _, _)) = crate::sim::combat::resolve_target_coords(
                &crate::sim::combat::TargetKind::Entity(target),
                entities,
                terrain_objects,
                terrain,
            ) else {
                return;
            };
            (rx, ry)
        };
        let event = UnderAttackEvent {
            rx,
            ry,
            owner: entity.owner(),
            victim_type: entity.type_ref(),
            // Ares Malicious hook 10053980 reads the global ReceiveDamage
            // sets (100536A0); outside it the own line plays.
            own_alert: true,
            line,
        };
        if line == UnderAttackLine::OreMiner {
            crate::sim::world::submit_under_attack_warning(
                entities,
                interner,
                session,
                fog,
                alliances,
                &mut *sounds,
                houses,
                terrain,
                super_weapons,
                event,
                rules,
                effects,
            );
        } else {
            crate::sim::world::notify_house_under_attack(
                entities,
                call_follow_ups,
                interner,
                session,
                fog,
                alliances,
                sounds,
                houses,
                terrain,
                super_weapons,
                event,
                rules,
                effects,
            );
        }
    }

    impl Simulation {}

    /// Ares EMPulse::DisableEMPEffect (`100627F0`). Reactivate's notes
    /// apply before the rest ([`finish_ares_emp_recovery`]): when it
    /// left any, the rest waits behind them as
    /// [`CallFollowUp::AresEmpRecovery`](crate::sim::world::CallFollowUp::AresEmpRecovery).
    /// The notes are left for the caller, which applies them right
    /// after the call.
    fn disable_ares_emp(
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        substrate: &mut ObjectSubstrate,
        interner: &mut StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        object_placement_scope: &ObjectPlacementScope,
        rng: &mut SimRng,
        fog: &mut FogState,
        alliances: &crate::sim::house_diplomacy::HouseAlliances,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
        lighting_sources: &mut LightingSources,
        teams: &dyn TeamRoster,
        houses: &mut Houses,
        map: &crate::sim::world::WorldMap,
        power_states: &mut crate::sim::power_system::PowerStates,
        ares_firestorm: &FirestormHouses,
        ares_tunnels: &AresTunnels,
        triggers: &TriggerRuntime,
        target: u64,
        rules: &RuleSet,
    ) {
        let building = substrate
            .entities
            .get(target)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure);
        let operational = !building
            || crate::sim::world::building_operational_state(
                &substrate.entities,
                &*interner,
                &*power_states,
                session.binary_frame(),
                target,
                rules,
            ) == Some(true);
        if building {
            //1006280F..67 samples4555D0 before dirties; low power must not
            //enable Stuff or Reactivate, but Anim retirement still follows.
            let owner = substrate.entities.get(target).unwrap().owner();
            if let Some(house) = houses.get_mut(&owner) {
                house.request_tech_recheck();
            }
            Simulation::invalidate_house_power(&*houses, &mut *power_states, owner, false);
            //100627F0 also enables the Stuff of a LaserFencePost (+0x16BE)
            // type whatever the power; its fence recalc4533A0 has no
            // VERA port (no fence sections exist).
            let fence_post = substrate
                .entities
                .get(target)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                .is_some_and(|object| object.laser_fence_post);
            if operational || fence_post {
                crate::sim::building_art::set_building_stuff_enabled(
                    &mut *substrate,
                    &*interner,
                    session,
                    &mut *fog,
                    alliances,
                    &mut *lifecycle_outputs,
                    &mut *lighting_sources,
                    &*houses,
                    &map.resolved_terrain,
                    &*power_states,
                    target,
                    true,
                    rules,
                );
            }
            //10062840..1006285E: RecheckRadar whatever the power.
            if ares_emp_radar_provider(&substrate.entities, &*interner, target, rules) {
                power_states.house_mut(owner).recheck_radar();
            }
        }
        let ai_mission = rules
            .ares_emp_ai_recover_mission()
            .unwrap_or(MissionType::Hunt);
        let mut focus = None;
        if operational && substrate.entities.is_offline(target) {
            focus = building.then(|| substrate.entities.get(target).unwrap().archive_target());
            let left = substrate.call_follow_ups.len();
            crate::sim::powered_unit::techno_reactivate(
                playfield_bounds,
                playfield_size_height,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                object_placement_scope,
                &mut *rng,
                &*fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                &*houses,
                map,
                ares_firestorm,
                ares_tunnels,
                triggers,
                target,
                rules,
            );
            if substrate.call_follow_ups.len() > left {
                substrate
                    .call_follow_ups
                    .push(crate::sim::world::CallFollowUp::AresEmpRecovery {
                        id: target,
                        focus,
                        sparkle: true,
                        ai_mission,
                    });
                return;
            }
        }
        finish_ares_emp_recovery(
            &mut *substrate,
            &mut *interner,
            session,
            &*houses,
            map,
            target,
            focus,
            true,
            ai_mission,
            rules,
        );
    }

    impl Simulation {
        /// The applier's call of [`finish_ares_emp_recovery`]
        /// ([`CallFollowUp::AresEmpRecovery`](crate::sim::world::CallFollowUp::AresEmpRecovery)),
        /// out of line: its owners would widen the applier's frame, which
        /// the 2 MB Tag chain test bounds in unoptimized builds.
        #[inline(never)]
        pub(crate) fn finish_ares_emp_recovery(
            &mut self,
            target: u64,
            focus: Option<Option<crate::sim::combat::TargetKind>>,
            sparkle: bool,
            ai_mission: MissionType,
            rules: &RuleSet,
        ) {
            finish_ares_emp_recovery(
                &mut self.substrate,
                &mut self.interner,
                &self.session,
                &self.houses,
                &self.map,
                target,
                focus,
                sparkle,
                ai_mission,
                rules,
            );
        }
    }

    fn ares_emp_radar_provider(
        entities: &EntityStore,
        interner: &StringInterner,
        target: u64,
        rules: &RuleSet,
    ) -> bool {
        entities
            .get(target)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.radar || object.spy_sat)
    }

    /// Installed common TechnoUpdate1004B528..575, before original tint:
    /// an offline Building of any type recovers on its next reached head
    /// after power returns. This is not EnableStuff and does not restore
    /// saved Focus. The Reactivate and then the owner's tech recheck are
    /// left for the world caller, in that order
    /// ([`CallFollowUp::Reactivate`](crate::sim::world::CallFollowUp::Reactivate),
    /// [`CallFollowUp::TechRecheck`](crate::sim::world::CallFollowUp::TechRecheck)).
    pub(crate) fn update_ares_emp_operability(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        interner: &StringInterner,
        power_states: &crate::sim::power_system::PowerStates,
        binary_frame: u32,
        target: u64,
        rules: &RuleSet,
    ) {
        let Some((entity, status)) = entities.get_with_status(target) else {
            return;
        };
        if entity.category() != EntityCategory::Structure
            || !status.is_offline()
            || entity.emp_remaining() > 0
            || crate::sim::world::building_operational_state(
                entities,
                interner,
                power_states,
                binary_frame,
                target,
                rules,
            ) != Some(true)
        {
            return;
        }
        let house = entity.owner();
        call_follow_ups.push(crate::sim::world::CallFollowUp::Reactivate { id: target });
        call_follow_ups.push(crate::sim::world::CallFollowUp::TechRecheck { house });
    }

    /// The recovery after Reactivate shared by Ares's DisableEMPEffect
    /// (`100627F0`, from `LAB_1006288A`) and PoweredBy's DisableEMPEffect2
    /// (`10062650`): a building's Focus (`+0x218`) saved before Reactivate
    /// is restored (`focus`), updateSpawnManager (`10063070`, NULL Source)
    /// resumes the spawn timers, the inlined ResumeWork runs, the EMP
    /// sparkle ends (`sparkle`, DisableEMPEffect only) and the Foot
    /// recovers ([`recover_ares_emp_foot_mission`]). Its notes are left for
    /// the caller.
    pub(crate) fn finish_ares_emp_recovery(
        substrate: &mut ObjectSubstrate,
        interner: &mut StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        map: &crate::sim::world::WorldMap,
        target: u64,
        focus: Option<Option<crate::sim::combat::TargetKind>>,
        sparkle: bool,
        ai_mission: MissionType,
        rules: &RuleSet,
    ) {
        if let Some(focus) = focus
            && let Some(entity) = substrate.entities.get_mut(target)
        {
            entity.set_archive_target(focus);
        }
        crate::sim::powered_by::ares_update_spawn_manager(
            &mut *substrate,
            &mut *interner,
            session.binary_frame(),
            target,
            None,
            rules,
        );
        let frame = session.binary_frame() as i32;
        substrate.update_slave_manager(target, |manager| manager.resume_work(frame));
        if sparkle {
            retire_ares_emp_sparkle(&mut substrate.entities, &mut substrate.anims, target);
        }
        recover_ares_emp_foot_mission(
            &substrate.occupancy,
            &mut substrate.entities,
            &substrate.miners,
            interner,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            target,
            ai_mission,
            rules,
        );
    }

    /// The Foot tail of disable100627F0 (100628B2..10062972), after the
    /// Reactivate/manager/Anim owners, which PoweredBy's DisableEMPEffect2
    /// 10062650 repeats with Hunt for `ai_mission`. A driverless Foot
    /// queues and starts Harmless; a Unit Harvester (+E0E) or gatherer
    /// (+5EC) queues and starts its saved TechnoExt+14 LastMission, Enter
    /// for a saved Guard; any other Foot of a house no human controls
    /// (50B730, not merely LocalPlayer) queues `ai_mission` unstarted.
    /// Keep QueueMission5B35E0's same-current and timer guards.
    pub(crate) fn recover_ares_emp_foot_mission(
        occupancy: &OccupancyGrid,
        entities: &mut EntityStore,
        miners: &crate::sim::miner::MinerStore,
        interner: &StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        target: u64,
        ai_mission: MissionType,
        rules: &RuleSet,
    ) {
        use crate::sim::mission::MissionId;
        let Some(entity) = entities.get(target) else {
            return;
        };
        //100628B2 tests AbstractFlags bit4 before Foot recovery. Buildings
        //never queue Hunt, even in a computer House.
        if !entity.category().is_foot() {
            return;
        }
        let (mission, commence) = if entity.driver_killed() {
            (MissionId::from_known(MissionType::Harmless), 1)
        } else if entity.category() == EntityCategory::Unit
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.harvester || object.resource_gatherer)
        {
            //100628DF..10062911: "prevent unloading harvesters from being
            // irritated".
            let saved = MissionId::from_raw(entity.emp_last_mission());
            if saved.known() == Some(MissionType::Guard) {
                (MissionId::from_known(MissionType::Enter), 1)
            } else {
                (saved, 1)
            }
        } else if !crate::sim::world::owner_is_human(session, houses, entity.owner()) {
            (MissionId::from_known(ai_mission), 0)
        } else {
            return;
        };
        let _ = crate::sim::mission::authority::mission_queue_exact(
            occupancy,
            entities,
            miners,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            target,
            mission,
            commence,
            session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }

    impl Simulation {
        /// Installed10053DF0 is reached once per actual Techno AI visit.
        pub(crate) fn tick_ares_emp(
            &mut self,
            target: u64,
            rules: &RuleSet,
            effects: &mut FrameEffects<'_>,
        ) {
            let Some((entity, hot)) = self.substrate.entities.hot_slot_mut(target) else {
                return;
            };
            if entity.attachments().emp.remaining == 0 {
                return;
            }
            let remaining = entity.attachments().emp.remaining.wrapping_sub(1);
            entity.attachments_mut().emp.remaining = remaining;
            let mission = hot.mission();
            let delayed = !hot.status().is_offline() && advisable(mission);
            if remaining == 0 {
                disable_ares_emp(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.lighting_sources,
                    &*self.team_script_vm,
                    &mut self.houses,
                    &self.map,
                    &mut self.power_states,
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    target,
                    rules,
                );
                self.apply_call_follow_ups(rules, effects);
            } else if delayed {
                // Installed10053E1A..3E: deferred deactivation saves rawAC then
                // calls only Deactivate. First-hit House/Stuff writes and the
                // Building Focus save/restore belong to10062B40, not this tail.
                entity.attachments_mut().emp.last_mission = mission.current().raw();
                self.techno_deactivate(target, rules, effects);
            }
        }
    }

    fn ares_emp_sparkle(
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
        overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
        smudge_grid_slot: &mut Option<SmudgeGrid>,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        target: u64,
        name: Option<&str>,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(target) else {
            return;
        };
        // UpdateSparkle10062FE0 reads the live counter after tag callbacks.
        // A nested effect can replace the state used by the outer delivery.
        if entity.attachments().emp.remaining <= 0 {
            retire_ares_emp_sparkle(&mut substrate.entities, &mut substrate.anims, target);
            return;
        }
        if entity.attachments().emp.sparkle.is_some() {
            return;
        }
        let Some(name) = name else {
            return;
        };
        let building = entity.category() == EntityCategory::Structure;
        let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let world = AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let name = interner.intern(name);
        // Native10063012..10063029 constructor pushes loop1,flags600.
        let descriptor = AnimClassSpawnDescriptor {
            draw_flags: 0x600,
            ..AnimClassSpawnDescriptor::new(name, rx, ry, sub_x, sub_y, z)
        };
        if let Ok(anim) = crate::sim::anim_class::spawn_anim_at_world(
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
            world,
        ) {
            crate::sim::anim_class::set_anim_owner_object(
                &mut *substrate,
                &*interner,
                &mut *terrain_objects,
                resolved_terrain.as_ref(),
                anim,
                Some(target),
                rules,
            );
            // UpdateSparkleAnim10062FD0 then writes a Building's sparkle
            // ZAdjust (Anim+0x100) to -1024.
            if building {
                substrate.set_anim_z_adjust(anim, -1024);
            }
            substrate.entities.hold_emp_sparkle(target, anim);
        }
    }

    /// Installed BuildingClass_Mi_Selling_EMPDuration10053D60 (hook
    /// 44A04C, after Mission_Selling hands the slave manager over): the
    /// undeployed `unit` takes the `building`'s counter (+0x504), then
    /// UpdateSparkleAnim10062F70 gives it the building's held sparkle
    /// type when that is not the building type's default, else its own
    /// default. A positive copied counter deactivates the unit at its
    /// next AI visit (10053DF0's deferred arm).
    pub(crate) fn copy_ares_emp_to_undeployed(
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
        overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
        smudge_grid_slot: &mut Option<SmudgeGrid>,
        dirty_cells: &mut DirtyCells,
        alpha_shapes: &mut AlphaShapes,
        building: u64,
        unit: u64,
        rules: &RuleSet,
    ) {
        let Some(source) = substrate.entities.get(building) else {
            return;
        };
        let remaining = source.attachments().emp.remaining;
        let source_default = interner
            .object_type(source.type_ref(), rules)
            .and_then(|object| object.emp_rules())
            .and_then(|kind| kind.sparkles())
            .unwrap_or_else(|| rules.emp_sparkles());
        let specific = source
            .attachments()
            .emp
            .sparkle
            .and_then(|anim| substrate.anims.get(anim))
            .map(|anim| interner.resolve(anim.type_id()).to_owned())
            .filter(|held| {
                source_default.is_none_or(|default| !default.eq_ignore_ascii_case(held))
            });
        let Some(target) = substrate.entities.get_mut(unit) else {
            return;
        };
        if remaining != 0 || target.attachments().emp.remaining != 0 {
            target.attachments_mut().emp.remaining = remaining;
        }
        // getSparkleAnimType: the Type override, else General
        // EMPulseSparkles.
        let name = specific.or_else(|| {
            interner
                .object_type(target.type_ref(), rules)
                .and_then(|object| object.emp_rules())
                .and_then(|kind| kind.sparkles())
                .unwrap_or_else(|| rules.emp_sparkles())
                .map(str::to_owned)
        });
        ares_emp_sparkle(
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
            unit,
            name.as_deref(),
            rules,
        );
    }

    fn retire_ares_emp_sparkle(entities: &mut EntityStore, anims: &mut AnimStore, target: u64) {
        let anim = entities
            .get_mut_if(target, |entity| entity.attachments().emp.sparkle.is_some())
            .and_then(|entity| entity.attachments_mut().emp.sparkle.take());
        if let Some(anim) = anim.and_then(|id| anims.get_mut(id)) {
            anim.end_loops();
        }
    }

    #[cfg(all(test, tests_sim_c_g))]
    mod tests {
        use super::*;
        use crate::rules::ini_parser::IniFile;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::CellListInsertion;
        use crate::sim::projectile::ProjectileCoord;
        fn corpus() -> serde_json::Value {
            serde_json::from_str(crate::test_fixture::text(
                "tools/rules_oracle/ares_emp.json",
            ))
            .unwrap()
        }
        fn int(value: &serde_json::Value) -> i32 {
            value.as_i64().unwrap() as i32
        }
        fn rules(extra: &str) -> RuleSet {
            let ini = IniFile::from_str(
                "[VehicleTypes]\n0=TANK\n[Warheads]\n0=EMPWH\n[Animations]\n0=SPARK\n[TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n[EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nEMP.Duration=2\nEMP.Cap=2\nEMP.Sparkles=SPARK\n",
            );
            let art = IniFile::from_str("[SPARK]\nImage=SPARK\nLoopCount=-1\nRate=1\nEnd=4\n");
            let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            if !extra.is_empty() {
                // Native INI duplicate keys within one physical file are
                // first-wins. Apply corpus priors through a real later Rules
                // layer, not duplicate keys after the two-tick scene defaults.
                layers.push(
                    crate::rules::native_processing::RulesLayerKind::Scenario,
                    IniFile::from_str(&format!("[EMPWH]\n{extra}")),
                );
            }
            let processed = layers.process_with_fixed_art(&art).unwrap();
            let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
            let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
            // Synthetic frame-count asset boundary, not an art extraction.
            registry.bind_anim_frame_count_for_test("SPARK", 4);
            rules.install_art_data(registry);
            rules
        }

        fn building_scene(extra: &str) -> (Simulation, RuleSet, u64, u64, u64) {
            let ini = crate::sim::arena_fixture::clear_ground_ini(
                "[VehicleTypes]\n0=EMITTER\n[BuildingTypes]\n0=TOWER\n[Warheads]\n0=EMPWH\n1=HURT\n[Animations]\n0=SPARK\n1=ELECTRO\n2=TOWER_B\n[General]\nEMPulseSparkles=SPARK\nPrismType=TOWER\n[EMITTER]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=PULSE\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n[TOWER]\nImage=TOWERART\nStrength=1000\nArmor=steel\nPowered=yes\nPower=-75\nPrimary=BEAM\nCanPassiveAquire=no\nHasStupidGuardMode=no\n[PULSE]\nDamage=1\nROF=1\nRange=9.5\nSpeed=100\nProjectile=INVIS\nWarhead=EMPWH\n[BEAM]\nDamage=20\nROF=1\nRange=10\nSpeed=100\nProjectile=INVIS\nWarhead=HURT\n[INVIS]\nAirburst=yes\nInviso=yes\nAG=yes\nAA=no\n[EMPWH]\nCellSpread=.7\nVerses=0%,0%,0%,0%,0%,0%,3%,3%,3%,0%,0%\nEMP.Duration=5\nEMP.Cap=10\nAffectsAllies=yes\n[HURT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            );
            let art = IniFile::from_str(
                "[TOWERART]\nFoundation=1x1\nDelayedFireDelay=1\nActiveAnim=TOWER_B\nActiveAnimPowered=yes\n[TOWER_B]\nLoopCount=-1\nRate=1\nEnd=100\n[SPARK]\nLoopCount=-1\nRate=1\nEnd=4\n",
            );
            let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            if !extra.is_empty() {
                layers.push(
                    crate::rules::native_processing::RulesLayerKind::Scenario,
                    IniFile::from_str(&format!("[TOWER]\n{extra}")),
                );
            }
            let processed = layers.process_with_fixed_art(&art).unwrap();
            let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
            let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
            for name in ["SPARK", "TOWER_B"] {
                registry
                    .bind_anim_frame_count_for_test(name, if name == "TOWER_B" { 100 } else { 4 });
            }
            rules.install_art_data(registry);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            let target = sim
                .spawn_object("TOWER", "Russians", 10, 10, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object("EMITTER", "Americans", 12, 10, 0, &rules)
                .unwrap();
            sim.resolve_type_handles(&rules);
            let owner = sim.entities().get(target).unwrap().owner();
            let power = sim
                .power_states
                .map_mut_for_test()
                .entry(owner)
                .or_default();
            power.set_total_output_for_test(100);
            power.set_total_drain_for_test(75);
            let slot = crate::sim::building_art::set_building_anim_slot(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                target,
                3,
                false,
                false,
                0,
                &rules,
            )
            .unwrap();
            sim.visit_building_operational_for_test(
                target,
                &rules,
                None,
                &mut FrameEffects::empty(),
            );
            sim.substrate
                .entities
                .mission_mut_for_test(target)
                .unwrap()
                .set_current_for_test(
                    crate::sim::mission::MissionId::from_known(MissionType::Guard),
                    0,
                );
            (sim, rules, target, source, slot)
        }

        #[test]
        fn ares_emp_building_native_admission_refresh_and_slot_lifecycle() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{
                combat::TargetKind,
                mission::{MissionId, state::MissionTestFixture, timer::MissionDispatchTimer},
                power_system::PowerState,
            };
            let native = corpus();
            for row in native["building_admission"].as_array().unwrap() {
                let f = &row["fixture"];
                let mut extra = String::new();
                if let Some(immune) = f["immune"].as_bool() {
                    extra.push_str(if immune {
                        "ImmuneToEMP=yes\n"
                    } else {
                        "ImmuneToEMP=no\n"
                    });
                }
                if f["powered"].as_bool() == Some(false) {
                    extra.push_str("Powered=no\nPower=0\n");
                }
                if f["invisible"].as_bool() == Some(true) {
                    extra.push_str("InvisibleInGame=yes\n");
                }
                let (mut sim, rules, target, source, _) = building_scene(&extra);
                let result = sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty(),
                );
                assert_eq!(
                    result == EmpDelivery::Rejected,
                    row["result"]["immune"].as_bool().unwrap(),
                    "{}",
                    row["name"]
                );
                assert_ne!(result, EmpDelivery::Unsupported, "{}", row["name"]);
            }
            for row in native["parent_impact_snap"].as_array().unwrap() {
                let f = &row["fixture"];
                let offset: Vec<_> = f["target_offset"]
                    .as_array()
                    .map(|values| values.iter().map(int).collect())
                    .unwrap_or_else(|| vec![0; 3]);
                let (mut sim, rules, tower, emitter, _) = building_scene(&format!(
                    "TargetCoordOffset={},{},{}\n",
                    offset[0], offset[1], offset[2]
                ));
                let target = match f["target_kind"].as_str().unwrap() {
                    "building" => Some(tower),
                    "unit" => Some(emitter),
                    "none" => None,
                    value => panic!("unhandled native snap target {value}"),
                };
                if let Some(target) = target {
                    let entity = sim.substrate.entities.get_mut(target).unwrap();
                    entity
                        .position
                        .put_world_xy([int(&f["target_coords"][0]), int(&f["target_coords"][1])]);
                    entity
                        .position
                        .set_exact_z_leptons_for_test(Some(int(&f["target_coords"][2])));
                }
                // Production construction supplies the unique Bullet identity;
                //case location/target/impact are declared native caller inputs.
                sim.commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::Direct {
                        id: emitter,
                        target: crate::sim::combat::TargetKind::Entity(tower),
                        weapon_index: 0,
                    },
                    &rules,
                    None,
                    &mut FrameEffects::empty(),
                );
                let bullet_id = *sim.projectiles.iter().next().unwrap().0;
                let target = target.map_or(
                    crate::sim::projectile::ProjectileTarget::None,
                    crate::sim::projectile::ProjectileTarget::Entity,
                );
                let coordinate = |value: &serde_json::Value| {
                    ProjectileCoord::new(int(&value[0]), int(&value[1]), int(&value[2]))
                };
                let bullet = sim.projectiles.get_mut(bullet_id).unwrap();
                bullet.set_position_for_test(coordinate(&f["location"]));
                bullet.set_target_for_test(target);
                let detonation = crate::sim::projectile::ProjectileDetonation {
                    projectile_id: bullet_id,
                    source_id: emitter,
                    target,
                    impact: coordinate(&f["impact"]),
                    payload: bullet.payload(),
                    reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
                };
                let distance = match target {
                    crate::sim::projectile::ProjectileTarget::Entity(id) => {
                        crate::sim::combat::object_distance_to(
                            bullet_id,
                            &crate::sim::combat::TargetKind::Entity(id),
                            &sim.substrate.entities,
                            &sim.terrain_objects,
                            &sim.projectiles,
                            sim.map.resolved_terrain.as_ref(),
                        )
                    }
                    _ => None,
                };
                assert_eq!(
                    distance,
                    row["result"]["distance"].as_i64().map(|value| value as i32),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    crate::sim::combat::world_receiver::ares_warhead_effect_coordinate(
                        &sim.substrate.entities,
                        &sim.substrate.voxel_anims,
                        &sim.terrain_objects,
                        &sim.projectiles,
                        sim.map.resolved_terrain.as_ref(),
                        &detonation
                    ),
                    coordinate(&row["result"]["impact"]),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    detonation.impact,
                    coordinate(&f["impact"]),
                    "original receiver's impact stays separate"
                );
            }
            for row in native["building_collectors"].as_array().unwrap() {
                let (mut sim, rules, target, _, _) = building_scene("");
                let f = &row["fixture"];
                // The first tower was production-spawned from fixed ART's1x1
                //foundation. Extra overlap/neighbor references are explicit
                //structural inputs, not legal placement of overlapping towers.
                let template = sim.entities().get(target).unwrap().clone();
                for (index, input) in f["objects"].as_array().unwrap().iter().enumerate() {
                    let id = if index == 0 {
                        target
                    } else {
                        sim.substrate.allocate_stable_id()
                    };
                    let mut entity = template.clone();
                    entity.set_stable_id_for_test(id);
                    entity.set_native_unique_id_for_test(int(&input["uid"]));
                    entity
                        .position
                        .put_world_xy([int(&input["coords"][0]), int(&input["coords"][1])]);
                    entity
                        .position
                        .set_exact_z_leptons_for_test(Some(int(&input["coords"][2])));
                    sim.substrate.entities.insert(entity);
                    let rx = int(&input["cell"][0]) as u16;
                    let ry = int(&input["cell"][1]) as u16;
                    if index != 0 {
                        sim.substrate.occupancy.add(
                            rx,
                            ry,
                            id,
                            MovementLayer::Ground,
                            None,
                            CellListInsertion::PrependNonBuilding,
                        );
                    }
                    if f["duplicate_neighbor"].as_bool().unwrap() {
                        sim.substrate.occupancy.add(
                            11,
                            10,
                            id,
                            MovementLayer::Ground,
                            None,
                            CellListInsertion::PrependNonBuilding,
                        );
                    }
                }
                let impact = ProjectileCoord {
                    x: int(&f["impact"][0]),
                    y: int(&f["impact"][1]),
                    z: int(&f["impact"][2]),
                };
                let actual: Vec<_> = ares_cell_spread_items(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    sim.map.resolved_terrain.as_ref(),
                    impact,
                    f["spread"].as_f64().unwrap(),
                    &rules,
                )
                .iter()
                .map(|id| sim.entities().get(*id).unwrap().native_unique_id())
                .collect();
                let expected: Vec<_> = row["result"]["ordered_uids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(int)
                    .collect();
                assert_eq!(actual, expected, "{}", row["name"]);
            }
            for row in native["building_chains"]
                .as_array()
                .unwrap()
                .iter()
                .chain(native["building_deferred_deactivation"].as_array().unwrap())
            {
                let (mut sim, rules, target, source, slot) = building_scene("");
                let owner = sim.entities().get(target).unwrap().owner();
                sim.houses
                    .get_mut(&owner)
                    .unwrap()
                    .set_is_human_for_test(row["fixture"]["human"].as_bool().unwrap_or(false));
                let before = &row["result"][0];
                let focus = Some(TargetKind::Entity(source));
                {
                    let (victim, mut hot) = sim
                        .substrate
                        .entities
                        .hot_slot_mut_for_test(target)
                        .unwrap();
                    victim.attachments_mut().emp.last_mission = int(&before["saved_mission"]);
                    victim.set_archive_target(focus);
                    hot.mission_mut().apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_raw(int(&before["current_mission"])),
                        queued: MissionId::from_raw(int(&before["queued_mission"])),
                        suspended: MissionId::NONE,
                        movement_bypass_latch: int(&before["bypass"]) as u8,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: int(&before["mission_timer"][1]) as u32,
                        dispatch_timer: MissionDispatchTimer::from_raw(
                            int(&before["mission_timer"][0]),
                            int(&before["mission_timer"][2]),
                        ),
                    });
                }
                // Match the native producer's supplied settled House prior; later
                //ack_dirty is diagnostic input, not a simulated House scan.
                let mut output = 1000;
                let settle = |sim: &mut Simulation, output| {
                    let mut state = PowerState::settled_for_test();
                    state.set_total_output_for_test(output);
                    state.set_total_drain_for_test(75);
                    sim.power_states.map_mut_for_test().insert(owner, state);
                    sim.houses.get_mut(&owner).unwrap().take_tech_recheck();
                };
                settle(&mut sim, output);
                let timer = sim.anim(slot).unwrap().runtime().frame_timer;
                let rng =
                    crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
                for (index, step) in row["steps"].as_array().unwrap().iter().enumerate() {
                    match step["action"].as_str().unwrap() {
                        "prepared" => {}
                        "head" => {
                            update_ares_emp_operability(
                                &sim.substrate.entities,
                                &mut sim.substrate.call_follow_ups,
                                &sim.interner,
                                &sim.power_states,
                                sim.session.binary_frame(),
                                target,
                                &rules,
                            );
                            sim.apply_call_follow_ups_for_test(&rules);
                        }
                        "hit" => assert_eq!(
                            sim.deliver_ares_emp(
                                target,
                                Some(source),
                                rules.warhead("EMPWH").unwrap(),
                                &rules,
                                &mut FrameEffects::empty()
                            ),
                            EmpDelivery::Applied
                        ),
                        "edge" => sim.visit_building_operational_for_test(
                            target,
                            &rules,
                            None,
                            &mut FrameEffects::empty(),
                        ),
                        "tick" => sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty()),
                        "power" => {
                            output = int(&step["output"]);
                            sim.power_states
                                .map_mut_for_test()
                                .get_mut(&owner)
                                .unwrap()
                                .set_total_output_for_test(output);
                        }
                        "mission" => sim
                            .substrate
                            .entities
                            .mission_mut_for_test(target)
                            .unwrap()
                            .set_current_for_test(MissionId::from_raw(int(&step["value"])), 0),
                        "ack_dirty" => settle(&mut sim, output),
                        "queue_guard_and_ack" => {
                            // Native producer input: queued+B4 changes without
                            // Commence or QueueMission; House acknowledges dirty.
                            let mission =
                                sim.substrate.entities.mission_mut_for_test(target).unwrap();
                            mission.apply_test_fixture(MissionTestFixture {
                                current: mission.current(),
                                queued: MissionId::from_known(MissionType::Guard),
                                suspended: MissionId::NONE,
                                movement_bypass_latch: mission.movement_bypass_latch(),
                                handler_state: 0,
                                mission_start_frame: 0,
                                ai_counter: mission.ai_counter(),
                                dispatch_timer: mission.dispatch_timer(),
                            });
                            settle(&mut sim, output);
                        }
                        action => panic!("unhandled native Building action {action}"),
                    }
                    let expected = &row["result"][index];
                    let (victim, victim_hot) = sim.entities().get_with_hot(target).unwrap();
                    let victim_status = victim_hot.status();
                    let victim_mission = victim_hot.mission();
                    let label = format!("{} step{index}", row["name"]);
                    assert_eq!(victim.emp_remaining(), int(&expected["counter"]), "{label}");
                    assert_eq!(
                        victim_status.is_offline(),
                        expected["deactivated"].as_bool().unwrap(),
                        "{label}"
                    );
                    assert_eq!(
                        victim.attachments().emp.last_mission,
                        int(&expected["saved_mission"]),
                        "{label}"
                    );
                    assert_eq!(
                        victim.archive_target(),
                        (int(&expected["focus"]) != 0).then_some(focus.unwrap()),
                        "{label}"
                    );
                    assert_eq!(
                        victim.building_online(),
                        expected["online"].as_bool().unwrap(),
                        "{label}"
                    );
                    assert_eq!(
                        victim.building_art.stuff_enabled(),
                        expected["stuff"].as_bool().unwrap(),
                        "{label}"
                    );
                    assert_eq!(
                        victim_mission.current().raw(),
                        int(&expected["current_mission"]),
                        "{label}"
                    );
                    assert_eq!(
                        victim_mission.queued().raw(),
                        int(&expected["queued_mission"]),
                        "{label}"
                    );
                    if let Some(effective) = expected["effective_mission"].as_i64() {
                        assert_eq!(
                            victim_mission.effective().raw(),
                            effective as i32,
                            "{label}"
                        );
                    }
                    assert_eq!(
                        i32::from(victim_mission.movement_bypass_latch()),
                        int(&expected["bypass"]),
                        "{label}"
                    );
                    assert_eq!(
                        [
                            victim_mission.dispatch_timer().start_frame(),
                            sim.entities().mission_ai_counter(target).unwrap() as i32,
                            victim_mission.dispatch_timer().delay()
                        ],
                        [
                            int(&expected["mission_timer"][0]),
                            int(&expected["mission_timer"][1]),
                            int(&expected["mission_timer"][2])
                        ],
                        "{label}"
                    );
                    let power = sim.power_states.get(&owner).unwrap();
                    assert_eq!(
                        [
                            sim.houses.get(&owner).unwrap().tech_recheck_pending(),
                            power.power_recheck_for_test(),
                            power.radar_recheck_for_test()
                        ],
                        [
                            expected["house_dirty"][0].as_i64().unwrap() != 0,
                            expected["house_dirty"][1].as_i64().unwrap() != 0,
                            expected["house_dirty"][2].as_i64().unwrap() != 0
                        ],
                        "{label}"
                    );
                    assert_eq!(
                        crate::sim::world::building_operational_state(
                            &sim.substrate.entities,
                            &sim.interner,
                            &sim.power_states,
                            sim.session.binary_frame(),
                            target,
                            &rules
                        ),
                        expected["operational"].as_bool(),
                        "{label}"
                    );
                    assert_eq!(
                        sim.anim(slot).unwrap().runtime().paused,
                        expected["slot_paused"].as_bool().unwrap(),
                        "{label}"
                    );
                    assert_eq!(
                        sim.anim(slot).unwrap().runtime().frame_timer,
                        timer,
                        "{label}"
                    );
                    assert_eq!(victim.building_art.anim_slots()[3], Some(slot), "{label}");
                }
                assert_eq!(
                    crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                    rng,
                    "bounded state/art services draw no RNG: {}",
                    row["name"]
                );
                assert!(
                    row["queue_calls"].as_array().unwrap().is_empty(),
                    "native Structure skips Foot AI recovery"
                );
                assert_eq!(row["code_unchanged"], true);
                assert_eq!(row["rng_streams_unchanged"], true);
            }
            for row in native["building_slot_timer"].as_array().unwrap() {
                let (mut sim, rules, target, _, slot) = building_scene("");
                let fixture = &row["fixture"];
                let before = &row["result"]["before"];
                {
                    let runtime = sim
                        .substrate
                        .anims
                        .get_mut(slot)
                        .unwrap()
                        .runtime_mut_for_test();
                    runtime.current_frame = int(&before["frame"]);
                    runtime.first_ai_guard = false;
                    runtime.rate_reload = int(&fixture["rate_reload"]) as u16;
                    runtime.frame_step = int(&fixture["frame_step"]);
                    runtime.frame_timer = crate::sim::timer::CdTimer::started(
                        int(&fixture["timer_start"]),
                        int(&fixture["timer_duration"]),
                    );
                }
                sim.session
                    .set_binary_frame_for_test(int(&fixture["global_frame"]) as u32);
                crate::sim::building_art::set_building_stuff_enabled(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.lifecycle_outputs,
                    &mut sim.lighting_sources,
                    &sim.houses,
                    &sim.map.resolved_terrain,
                    &sim.power_states,
                    target,
                    false,
                    &rules,
                );
                for (name, enabled) in [("paused", false), ("resumed", true)] {
                    if enabled {
                        crate::sim::building_art::set_building_stuff_enabled(
                            &mut sim.substrate,
                            &sim.interner,
                            &sim.session,
                            &mut sim.fog,
                            &sim.house_alliances,
                            &mut sim.lifecycle_outputs,
                            &mut sim.lighting_sources,
                            &sim.houses,
                            &sim.map.resolved_terrain,
                            &sim.power_states,
                            target,
                            true,
                            &rules,
                        );
                    }
                    sim.object_ai_visit_one(
                        slot,
                        Some(&rules),
                        &mut crate::sim::world::ObjectAiCtx::default(),
                    );
                    let runtime = sim.anim(slot).unwrap().runtime();
                    let expected = &row["result"][name];
                    assert_eq!(runtime.current_frame, int(&expected["frame"]));
                    assert_eq!(runtime.paused, expected["paused"].as_bool().unwrap());
                    assert_eq!(
                        [
                            runtime.frame_timer.start_frame(),
                            runtime.frame_timer.duration()
                        ],
                        [
                            int(&expected["timer_start"]),
                            int(&expected["timer_duration"])
                        ]
                    );
                }
            }
        }

        #[test]
        fn ares_emp_ai_recovery_queue_matches_native_post_reactivate_controls() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::mission::{
                MissionId, state::MissionTestFixture, timer::MissionDispatchTimer,
            };
            for row in corpus()["ai_expiry"].as_array().unwrap() {
                let fixture = &row["fixture"];
                let extra = fixture["raw"].as_str().map_or(String::new(), |raw| {
                    format!("[CombatDamage]\nEMPAIRecoverMission={raw}\n")
                });
                let rules = rules(&extra);
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
                let target = sim
                    .spawn_object_at_height("TANK", "Russians", 10, 10, 0, 0, &rules)
                    .unwrap();
                let owner = sim.substrate.entities.get(target).unwrap().owner();
                let house = sim.houses.get_mut(&owner).unwrap();
                house.set_is_human_for_test(int(&fixture["house_1ec"]) != 0);
                house.set_player_control_for_test(int(&fixture["house_1ed"]) != 0);
                sim.session.set_game_mode(
                    crate::sim::scenario_session::ScenarioGameMode::from_game_mode(int(
                        &fixture["mode"],
                    )),
                );
                let before = &row["before"];
                let expected = &row["after"];
                // The native corpus substitutes Reactivate. Start this comparison
                // at its declared post-Reactivate boundary: only the final Ares
                // mission decision and actual QueueMission5B35E0 are compared.
                let (victim, mut victim_hot) = sim
                    .substrate
                    .entities
                    .hot_slot_mut_for_test(target)
                    .unwrap();
                victim.attachments_mut().emp.remaining = int(&expected["counter"]);
                victim_hot
                    .status_mut()
                    .deactivated_mut_for_test()
                    .set_for_test(expected["deactivated"].as_bool().unwrap());
                victim_hot
                    .mission_mut()
                    .apply_test_fixture(MissionTestFixture {
                        current: MissionId::from_raw(int(&before["current_mission"])),
                        queued: MissionId::from_raw(int(&before["queued_mission"])),
                        suspended: MissionId::NONE,
                        movement_bypass_latch: int(&before["bypass"]) as u8,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: int(&before["mission_timer"][1]) as u32,
                        dispatch_timer: MissionDispatchTimer::from_raw(
                            int(&before["mission_timer"][0]),
                            int(&before["mission_timer"][2]),
                        ),
                    });
                let rng =
                    crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
                recover_ares_emp_foot_mission(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.substrate.miners,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    target,
                    rules
                        .ares_emp_ai_recover_mission()
                        .unwrap_or(MissionType::Hunt),
                    &rules,
                );
                let mission = sim.substrate.entities.mission(target).unwrap();
                assert_eq!(
                    mission.current().raw(),
                    int(&expected["current_mission"]),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    mission.queued().raw(),
                    int(&expected["queued_mission"]),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    i32::from(mission.movement_bypass_latch()),
                    int(&expected["bypass"]),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    [
                        mission.dispatch_timer().start_frame(),
                        sim.substrate.entities.mission_ai_counter(target).unwrap() as i32,
                        mission.dispatch_timer().delay()
                    ],
                    [
                        int(&expected["mission_timer"][0]),
                        int(&expected["mission_timer"][1]),
                        int(&expected["mission_timer"][2])
                    ],
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                    rng,
                    "{}",
                    row["name"]
                );
            }
        }
        #[test]
        fn ares_emp_ai_drive_hit_and_actual_visits_queue_recovery_after_sparkle() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{mission::MissionId, world::ObjectAiCtx};
            let rules = rules("[CombatDamage]\nEMPAIRecoverMission=Area Guard\n");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("TANK", "Russians", 10, 10, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Americans", 12, 10, 0, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .mission_mut_for_test(target)
                .unwrap()
                .set_current_for_test(MissionId::from_raw(5), 0);
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            let sparkle = sim
                .substrate
                .entities
                .get(target)
                .unwrap()
                .emp_sparkle()
                .unwrap();
            assert!(sim.substrate.entities.is_offline(target));
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            assert_eq!(
                sim.substrate.entities.get(target).unwrap().emp_remaining(),
                1
            );
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            let (victim, victim_hot) = sim.substrate.entities.get_with_hot(target).unwrap();
            assert_eq!(victim.emp_remaining(), 0);
            assert!(!victim_hot.status().is_offline());
            assert_eq!(
                victim_hot.mission().current().raw(),
                5,
                "queue(false) must not Commence"
            );
            assert_eq!(victim_hot.mission().queued().raw(), 11);
            assert!(victim.emp_sparkle().is_none());
            assert_eq!(
                sim.substrate
                    .anims
                    .get(sparkle)
                    .unwrap()
                    .runtime()
                    .loop_remaining,
                0
            );
        }
        fn mcv_emp_scene() -> (Simulation, RuleSet, u64, u64) {
            use crate::rules::{art_data::ArtRegistry, native_processing::RulesLayerStack};
            let ini = IniFile::from_str(
                "[VehicleTypes]\n0=MCV\n1=SOURCE\n[BuildingTypes]\n0=YARD\n[Warheads]\n0=EMPWH\n[Animations]\n0=SPARK\n[AI]\nBuildConst=YARD\n[MCV]\nStrength=1000\nArmor=heavy\nSpeed=5\nROT=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nDeploysInto=YARD\n[SOURCE]\nStrength=400\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[YARD]\nStrength=1000\nConstructionYard=yes\nDeployFacing=4\n[EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nEMP.Duration=3\nEMP.Cap=3\nEMP.Sparkles=SPARK\n[Clear]\nBuildable=yes\n[Hunt]\nRate=0.016\n[Guard]\nRate=0.016\n[Unload]\nRate=0.016\n",
            );
            let art =
                IniFile::from_str("[YARD]\nFoundation=4x3\n[SPARK]\nLoopCount=-1\nRate=1\nEnd=4\n");
            let mut rules = RuleSet::from_processed_rules(
                &RulesLayerStack::new(ini)
                    .process_with_fixed_art(&art)
                    .unwrap(),
            )
            .unwrap();
            let mut art = ArtRegistry::from_ini(&art);
            art.bind_anim_frame_count_for_test("SPARK", 4);
            rules.install_art_data(art);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let target = sim
                .spawn_object_at_height("MCV", "Americans", 20, 22, 128, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("SOURCE", "Russians", 5, 5, 0, 0, &rules)
                .unwrap();
            (sim, rules, target, source)
        }
        #[test]
        fn ares_emp_mcv_shared_admission_and_pending_unload_respect_emp() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::{
                mission::{MissionId, authority::LiveReadyInputProvider},
                world::ObjectAiCtx,
            };
            let (mut sim, rules, target, source) = mcv_emp_scene();
            // A deploy already commenced before the hit. Unload defers EMP
            // Deactivate, so the shared CanDeploy owner must protect its AI.
            crate::sim::mission::authority::mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                target,
                MissionId::from_known(MissionType::Unload),
                1,
                0,
                &LiveReadyInputProvider { rules: &rules },
            )
            .unwrap();
            assert_eq!(
                sim.substrate
                    .entities
                    .mission(target)
                    .unwrap()
                    .current()
                    .known(),
                Some(MissionType::Unload)
            );
            assert_eq!(
                sim.deliver_ares_emp(
                    target,
                    Some(source),
                    rules.warhead("EMPWH").unwrap(),
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            assert!(!crate::sim::deploy::can_deploy_slash_unload(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                Some(&sim.substrate.raw_cell_occupation),
                sim.map.zone_grid.as_ref(),
                sim.map.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                target,
                &rules
            ));
            sim.session.set_binary_frame_for_test(1);
            assert!(sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default()));
            let (mcv, mcv_status) = sim
                .substrate
                .entities
                .get_with_status(target)
                .expect("pending Unload must not convert during EMP");
            assert!(mcv_status.is_object_alive());
            assert_eq!(mcv.emp_remaining(), 2);
            assert!(
                !sim.substrate
                    .entities
                    .values()
                    .any(|entity| sim.interner.resolve(entity.type_ref()) == "YARD")
            );
        }
        #[test]
        fn ares_emp_native_ai_visits_defer_unload_and_restore_without_reselect() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            let rules = rules("EMP.Sparkles=none\n");
            for row in corpus()["ticks"].as_array().unwrap() {
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
                let target = sim
                    .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                    .unwrap();
                {
                    let (victim, victim_status) = sim
                        .substrate
                        .entities
                        .get_mut_with_status_for_test(target)
                        .unwrap();
                    victim.attachments_mut().emp.remaining = int(&row["fixture"]["old"]);
                    victim.attachments_mut().emp.last_mission = 0; // Explicit prior in native fixture, not constructor.
                    victim_status
                        .deactivated_mut_for_test()
                        .set_for_test(row["fixture"]["deactivated"].as_bool().unwrap_or(false));
                    victim.seldom.selection.select();
                }
                let rng = sim.scenario_rng.logical_state();
                for (index, mission) in row["missions"].as_array().unwrap().iter().enumerate() {
                    sim.substrate
                        .entities
                        .mission_mut_for_test(target)
                        .unwrap()
                        .set_current_for_test(
                            crate::sim::mission::MissionId::from_raw(int(mission)),
                            0,
                        );
                    sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
                    let (actual, actual_status) =
                        sim.substrate.entities.get_with_status(target).unwrap();
                    let expected = &row["result"][index];
                    assert_eq!(
                        actual.emp_remaining(),
                        int(&expected["counter"]),
                        "{} visit{index}",
                        row["name"]
                    );
                    assert_eq!(
                        actual.attachments().emp.last_mission,
                        int(&expected["saved_mission"]),
                        "{} visit{index}",
                        row["name"]
                    );
                    assert_eq!(
                        actual_status.is_offline(),
                        expected["deactivated"].as_bool().unwrap(),
                        "{} visit{index}",
                        row["name"]
                    );
                    assert_eq!(
                        actual.seldom.selection.is_selected(),
                        expected["selected"].as_bool().unwrap(),
                        "{} visit{index}",
                        row["name"]
                    );
                }
                assert_eq!(sim.scenario_rng.logical_state(), rng, "{}", row["name"]);
            }
        }
        #[test]
        fn ares_emp_ground_hit_save_expiry_and_anim_pointer_lifecycle() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            let rules = rules("");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            sim.session
                .set_current_house_for_test(sim.interner.get("Americans"));
            let target = sim
                .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Russians", 12, 10, 0, 0, &rules)
                .unwrap();
            {
                let (victim, mut hot) = sim
                    .substrate
                    .entities
                    .hot_slot_mut_for_test(target)
                    .unwrap();
                hot.mission_mut()
                    .set_current_for_test(crate::sim::mission::MissionId::from_raw(5), 0);
                victim.seldom.selection.select();
            }
            let coord = crate::sim::movement::ground_pose::position_world_coord(
                &sim.substrate.entities.get(target).unwrap().position,
            );
            let impact = ProjectileCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            };
            let rng = sim.scenario_rng.logical_state();
            sim.apply_ares_emp_detonation(
                impact,
                Some(source),
                rules.warhead("EMPWH").unwrap(),
                &rules,
                &mut FrameEffects::empty(),
            );
            let expected = &corpus()["connected"][0]["result"];
            let assert_state = |sim: &Simulation, phase: usize| {
                let (victim, victim_status) =
                    sim.substrate.entities.get_with_status(target).unwrap();
                assert_eq!(victim.emp_remaining(), int(&expected[phase]["counter"]));
                assert_eq!(
                    victim_status.is_offline(),
                    expected[phase]["deactivated"].as_bool().unwrap()
                );
                assert_eq!(
                    victim.seldom.selection.is_selected(),
                    expected[phase]["selected"].as_bool().unwrap()
                );
                assert_eq!(
                    victim.attachments().emp.last_mission,
                    int(&expected[phase]["saved_mission"])
                );
                assert_eq!(
                    victim.emp_sparkle().is_some(),
                    expected[phase]["sparkle_present"].as_bool().unwrap()
                );
            };
            assert_state(&sim, 0);
            assert!(!crate::sim::world::techno_player_controllable(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                target,
                &rules
            ));
            let held = sim
                .substrate
                .entities
                .get(target)
                .unwrap()
                .emp_sparkle()
                .unwrap();
            assert_eq!(
                sim.substrate
                    .anims
                    .get(held)
                    .unwrap()
                    .runtime()
                    .loop_remaining,
                255
            );
            // Actual hit and Drive/Walk transition draw no RNG; the Anim's
            // constructor uses its own established allocation/initialization owner.
            assert_eq!(sim.scenario_rng.logical_state(), rng);
            let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "EMP", 0);
            for row in corpus()["pointer_expiry"].as_array().unwrap() {
                let mut probe = crate::sim::snapshot::GameSnapshot::load(&bytes)
                    .unwrap()
                    .sim;
                let expired = if row["fixture"]["matching"].as_bool().unwrap() {
                    held
                } else {
                    held + 1
                };
                probe.notify_anim_pointer_expired(expired);
                let victim = probe.substrate.entities.get(target).unwrap();
                assert_eq!(victim.emp_remaining(), int(&row["result"]["counter"]));
                assert_eq!(
                    victim.emp_sparkle().is_some(),
                    row["result"]["sparkle_present"].as_bool().unwrap()
                );
                assert_eq!(
                    probe
                        .substrate
                        .anims
                        .get(held)
                        .unwrap()
                        .runtime()
                        .loop_remaining,
                    int(&row["result"]["animation_iterations"][0]) as u8
                );
            }
            sim = crate::sim::snapshot::GameSnapshot::load(&bytes)
                .unwrap()
                .sim;
            sim.resolve_type_handles(&rules);
            assert_state(&sim, 0);
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            assert_state(&sim, 1);
            sim.tick_ares_emp(target, &rules, &mut FrameEffects::empty());
            assert_state(&sim, 2);
            assert!(crate::sim::world::techno_player_controllable(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                target,
                &rules
            ));
            assert_eq!(
                sim.substrate
                    .anims
                    .get(held)
                    .unwrap()
                    .runtime()
                    .loop_remaining,
                0
            );
            sim.substrate
                .entities
                .hold_emp_sparkle(target, held)
                .unwrap();
            let victim = sim.substrate.entities.get_mut(target).unwrap();
            victim.emp_anim_pointer_expired(held + 1);
            assert_eq!(victim.emp_sparkle(), Some(held));
            sim.notify_anim_pointer_expired(held);
            assert_eq!(
                sim.substrate.entities.get(target).unwrap().emp_sparkle(),
                None
            );
        }

        /// Fly/Jumpjet fixtures for the airborne delivery: a Fly Aircraft and
        /// a Jumpjet Unit (its `extra` keys appended), both prone by default.
        /// TechnoExt::Destroy10044300 hits with RulesClass::C4Warhead, which
        /// the Rules constructor leaves null, so the fixture names retail's.
        fn air_rules(extra: &str) -> RuleSet {
            let ini = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=TANK\n1=JJ\n[AircraftTypes]\n0=JET\n\
                 [Warheads]\n0=EMPWH\n1=Super\n[CombatDamage]\nC4Warhead=Super\n\
                 [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\n\
                 Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
                 [JET]\nStrength=200\nArmor=light\nSpeed=12\n\
                 Locomotor={{4A582746-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Fly\n\
                 [JJ]\nStrength=200\nArmor=light\nSpeed=6\nJumpJet=yes\n\
                 Locomotor={{92612C46-F71F-11d1-AC9F-006008055BB5}}\nMovementZone=Fly\n{extra}\
                 [EMPWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 EMP.Duration=2\nEMP.Cap=2\n"
            ));
            let layers = crate::rules::native_processing::RulesLayerStack::new(ini);
            let processed = layers
                .process_with_fixed_art(&IniFile::from_str(""))
                .unwrap();
            RuleSet::from_processed_rules(&processed).unwrap()
        }
        fn raise(
            entities: &mut EntityStore,
            terrain: Option<&ResolvedTerrainGrid>,
            id: u64,
            height: i32,
        ) {
            let (entity, status) = entities.get_with_status(id).unwrap();
            let ground = crate::sim::movement::ground_pose::object_location(
                entity,
                status.on_bridge(),
                terrain,
            )
            .z;
            entities
                .get_mut(id)
                .unwrap()
                .position
                .set_exact_z_leptons_for_test(Some(ground + height));
        }
        fn destroyed(entities: &EntityStore, id: u64) -> bool {
            entities
                .health(id)
                .is_none_or(|health| health.current() == 0)
        }

        /// Installed enableEMPEffect10062B40 crashes an Aircraft whose
        /// GetHeight is above 0 (before any write) and delivery
        /// destroys it through TechnoExt::Destroy10044300 after the events
        /// (LAB_100625EF). A Jumpjet Unit in the air is deactivated, and the
        /// default EMP.Threshold=-1 in-air arm of10062320 then
        /// destroys it once the counter exceeds 1; Threshold=0 keeps it.
        #[test]
        fn ares_emp_flying_aircraft_crash_and_airborne_jumpjet_threshold() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            for (extra, jumpjet_dies) in [("", true), ("EMP.Threshold=0\n", false)] {
                let rules = air_rules(extra);
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
                sim.resolve_type_handles(&rules);
                let jet = sim
                    .spawn_object_at_height("JET", "Americans", 10, 10, 0, 0, &rules)
                    .unwrap();
                let jumpjet = sim
                    .spawn_object_at_height("JJ", "Americans", 14, 10, 0, 0, &rules)
                    .unwrap();
                let source = sim
                    .spawn_object_at_height("TANK", "Russians", 20, 10, 0, 0, &rules)
                    .unwrap();
                for id in [jet, jumpjet] {
                    raise(
                        &mut sim.substrate.entities,
                        sim.map.resolved_terrain.as_ref(),
                        id,
                        600,
                    );
                }
                let wh = rules.warhead("EMPWH").unwrap();
                assert_eq!(
                    sim.deliver_ares_emp(jet, Some(source), wh, &rules, &mut FrameEffects::empty()),
                    EmpDelivery::Applied
                );
                assert!(destroyed(&sim.substrate.entities, jet), "{extra}");
                assert_eq!(
                    sim.deliver_ares_emp(
                        jumpjet,
                        Some(source),
                        wh,
                        &rules,
                        &mut FrameEffects::empty()
                    ),
                    EmpDelivery::Applied
                );
                assert_eq!(
                    destroyed(&sim.substrate.entities, jumpjet),
                    jumpjet_dies,
                    "{extra}"
                );
                if !jumpjet_dies {
                    let (victim, victim_status) =
                        sim.substrate.entities.get_with_status(jumpjet).unwrap();
                    assert_eq!(victim.emp_remaining(), 2);
                    assert!(victim_status.is_offline());
                }
            }
        }

        /// enableEMPEffect10062B40 runs updateSpawnManager10063070 with the
        /// firer: a rocket node (`+0x14`) in flight is destroyed, an
        /// ordinary child is not, and both manager timers pause; the
        /// natural expiry's DisableEMPEffect100627F0 resumes them.
        #[test]
        fn ares_emp_spawner_loses_flying_rockets_and_holds_timers_until_expiry() {
            let _ares = crate::rules::ares_switch::read_ares_way(true);
            use crate::sim::spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState};
            use crate::sim::timer::CdTimer;
            let rules = air_rules("");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            let spawner = sim
                .spawn_object_at_height("TANK", "Americans", 10, 10, 0, 0, &rules)
                .unwrap();
            let rocket = sim
                .spawn_object_at_height("TANK", "Americans", 16, 16, 0, 0, &rules)
                .unwrap();
            let child = sim
                .spawn_object_at_height("TANK", "Americans", 18, 16, 0, 0, &rules)
                .unwrap();
            let source = sim
                .spawn_object_at_height("TANK", "Russians", 12, 10, 0, 0, &rules)
                .unwrap();
            sim.session.set_binary_frame_for_test(100);
            let spawn_type = sim.interner.intern("TANK");
            let mut manager = SpawnManagerState::for_test(
                spawn_type,
                vec![
                    SpawnSlot::for_test(
                        Some(rocket),
                        SpawnSlotState::InFlight,
                        CdTimer::default(),
                        true,
                    ),
                    SpawnSlot::for_test(
                        Some(child),
                        SpawnSlotState::InFlight,
                        CdTimer::default(),
                        false,
                    ),
                ],
            );
            manager.set_update_timer_for_test(CdTimer::started(90, 30));
            sim.substrate
                .entities
                .get_mut(spawner)
                .unwrap()
                .install_spawn_manager(Box::new(manager));
            let wh = rules.warhead("EMPWH").unwrap();
            assert_eq!(
                sim.deliver_ares_emp(
                    spawner,
                    Some(source),
                    wh,
                    &rules,
                    &mut FrameEffects::empty()
                ),
                EmpDelivery::Applied
            );
            assert!(destroyed(&sim.substrate.entities, rocket));
            assert!(!destroyed(&sim.substrate.entities, child));
            let timer = |sim: &Simulation| {
                let manager = sim
                    .substrate
                    .entities
                    .get(spawner)
                    .unwrap()
                    .spawn_manager()
                    .unwrap();
                let update = manager.update_timer();
                (update.start_frame(), update.duration())
            };
            assert_eq!(timer(&sim), (-1, 20));
            sim.session.set_binary_frame_for_test(105);
            sim.tick_ares_emp(spawner, &rules, &mut FrameEffects::empty());
            assert_eq!(timer(&sim), (-1, 20));
            sim.tick_ares_emp(spawner, &rules, &mut FrameEffects::empty());
            assert_eq!(
                sim.substrate.entities.get(spawner).unwrap().emp_remaining(),
                0
            );
            assert_eq!(timer(&sim), (105, 20));
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "emp_victim_tests.rs"]
mod victim_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "emp_building_tests.rs"]
mod building_tests;
