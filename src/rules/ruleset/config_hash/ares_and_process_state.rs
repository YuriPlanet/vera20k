//! Build compatibility, Ares globals/factories/types, and retained process state.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::object_type::ObjectCategory;
use crate::util::native_x87::NativeF64Bits;
use crate::util::state_hasher::StateHasher;

use super::super::{RuleSet, default_fog_rate, default_shroud_rate};

impl RuleSet {
    pub(super) fn hash_ares_and_process_retained_state(&self, hasher: &mut StateHasher) {
        // The process registry is admitted only when its retained capability
        // matches this binary. Include that immutable build identity even if
        // the selected INIs contain no extension keys. The `false` held the
        // retired `ares` build feature and keeps a released game's hash.
        b"rules-build-compatibility-v1".hash(hasher);
        false.hash(hasher);
        // The game's Ares switch: two peers or a replay with the same layers
        // but another `ares.mix` answer play different games. Folded only
        // when Ares plays, so a stock game's hash stays as it was.
        if self.ares {
            b"ares-plays-v1".hash(hasher);
        }
        if self.ares {
            b"ares-global-controls-v1".hash(hasher);
            self.ares_global_controls.hash(hasher);
            b"ares-factory-owners-v1".hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.factory_owners_hash_state(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
            // A previous Process can retain this manual-action policy even
            // when the current source stack contains only invalid tokens.
            b"ares-no-manual-fire-v1".hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.no_manual_fire(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
            // ObjectType IgnoresFirestorm=, which only the Ares firestorm
            // walls read; folded only once a type sets it.
            let ignores_firestorm = self
                .object_list
                .iter()
                .filter(|object| object.ignores_firestorm)
                .map(|object| (object.category, object.id.to_ascii_uppercase()))
                .collect::<std::collections::BTreeSet<_>>();
            if !ignores_firestorm.is_empty() {
                b"ares-ignores-firestorm-v1".hash(hasher);
                ignores_firestorm.hash(hasher);
            }
            b"ares-keep-alive-v1".hash(hasher);
            let influence_types = self
                .object_list
                .iter()
                .filter(|object| {
                    object.designator_range().is_some()
                        || object.inhibitor_range().is_some()
                        || object.hunter_seeker_ignored()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.designator_range(),
                            object.inhibitor_range(),
                            object.hunter_seeker_ignored(),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !influence_types.is_empty() {
                b"ares-sw-influence-types-v2".hash(hasher);
                influence_types.hash(hasher);
            }
            let chronoshift = self
                .object_list
                .iter()
                .filter(|object| object.ares_chronoshift() != Default::default())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_chronoshift(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !chronoshift.is_empty() {
                b"ares-chronoshift-types-v1".hash(hasher);
                chronoshift.hash(hasher);
            }
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.keep_alive(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
            let conversions = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .script_conversion()
                        .map(|target| ((object.category, object.id.to_ascii_uppercase()), target))
                })
                .collect::<BTreeMap<_, _>>();
            if !conversions.is_empty() {
                b"ares-script-conversion-v1".hash(hasher);
                conversions.hash(hasher);
            }
            let surface_conversions = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let targets = (
                        object.surface_conversion(true),
                        object.surface_conversion(false),
                    );
                    (targets.0.is_some() || targets.1.is_some())
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), targets))
                })
                .collect::<BTreeMap<_, _>>();
            if !surface_conversions.is_empty() {
                b"ares-surface-conversion-v1".hash(hasher);
                surface_conversions.hash(hasher);
            }
            let turn_overrides = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .turret_rot_override()
                        .map(|rate| ((object.category, object.id.to_ascii_uppercase()), rate))
                })
                .collect::<BTreeMap<_, _>>();
            if !turn_overrides.is_empty() {
                b"ares-secondary-turn-rate-v1".hash(hasher);
                turn_overrides.hash(hasher);
            }
        }
        // Equal flattened INIs may have different retained group lists.
        self.ares_prerequisites.hash(hasher);
        b"retained-armor-bindings-and-ares-versus-v1".hash(hasher);
        self.ares_armors.hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.armor_id(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        Self::by_upper_id(
            self.terrain_object_types
                .iter()
                .map(|(name, terrain)| (name, terrain.armor_id())),
        )
        .hash(hasher);
        if self.phobos() {
            // TerrainTypeExt::LoadFromINI retains these across Process calls.
            // They change spawner placement, particle births and RNG draws.
            b"phobos-retained-ore-spawners-v2".hash(hasher);
            Self::by_upper_id(
                self.terrain_object_types
                    .iter()
                    .map(|(name, terrain)| (name, &terrain.spawns_tiberium_ext)),
            )
            .hash(hasher);
            b"phobos-terrain-animation-destroy-v1".hash(hasher);
            Self::by_upper_id(
                self.terrain_object_types
                    .iter()
                    .map(|(name, terrain)| (name, &terrain.phobos_terrain_ext)),
            )
            .hash(hasher);
            // TerrainTypeExt's crumbling layout, passability and buildability
            // change movement admission, placement and the collapse lifecycle,
            // so a game without them plays differently. The `[General]` pair
            // each type falls back to is part of the same answer.
            // `CrumblingSound`, `ConditionYellow.Terrain` and `MinimapColor`
            // are presentation only, and `AnimationLength` / `HasDamagedFrames`
            // are already hashed with `phobos_terrain_ext` above.
            b"phobos-terrain-object-keys-v1".hash(hasher);
            Self::by_upper_id(self.terrain_object_types.iter().map(|(name, terrain)| {
                (
                    name,
                    (
                        terrain.is_passable,
                        terrain.can_be_built_on,
                        terrain.has_crumbling_frames,
                    ),
                )
            }))
            .hash(hasher);
            (
                self.general.tibtree_is_passable,
                self.general.terrain_is_passable,
                self.general.tibtree_can_be_built_on,
                self.general.terrain_can_be_built_on,
            )
                .hash(hasher);
        }
        // TerrainTypeReadINI71DEA0 retains post-read writes and ReadInt
        // defaults across Process calls. Equal current text can admit
        // different Strength, Logic members, targets or occupation, so identify
        // the effective fields as well as the current source layers.
        b"terrain-strength-logic-targeting-occupation-and-foundation-v6".hash(hasher);
        Self::by_upper_id(self.terrain_object_types.iter().map(|(name, terrain)| {
            (
                name,
                (
                    terrain.strength,
                    terrain.is_logic(),
                    terrain.legal_target,
                    terrain.raw_occupation_bits(false),
                    terrain.raw_occupation_bits(true),
                    terrain.foundation.as_str(),
                    terrain.has_occupy_list(),
                ),
            )
        }))
        .hash(hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(name, warhead)| (name, warhead.ares_verses_hash_state())),
        )
        .hash(hasher);

        if self.ares {
            // TypeExt bounty values and the attacker's enable bit are gameplay
            // inputs; display-only overrides do not enter this map or its hash.
            let bounty = self
                .object_list
                .iter()
                .filter(|object| object.bounty_rules().has_gameplay_configuration())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.bounty_rules(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !bounty.is_empty() {
                b"ares-bounty-rules-v1".hash(hasher);
                bounty.hash(hasher);
            }
            // Ares TypeExt driver fields retain earlier successful reads even
            // when the merged text contains later invalid/empty values.
            let drivers = self
                .object_list
                .iter()
                .filter(|object| {
                    object.driver_rules() != &crate::rules::ares_driver::DriverTypeRules::default()
                        || object.vehicle_thief_sound(false).is_some()
                        || object.vehicle_thief_sound(true).is_some()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.driver_rules(),
                            object.vehicle_thief_sound(false),
                            object.vehicle_thief_sound(true),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !drivers.is_empty() {
                b"ares-driver-rules-v1".hash(hasher);
                drivers.hash(hasher);
            }
            let aircraft_crash_overrides = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .aircraft_crashable_override()
                        .map(|value| ((object.category, object.id.to_ascii_uppercase()), value))
                })
                .collect::<BTreeMap<_, _>>();
            if !aircraft_crash_overrides.is_empty() {
                b"ares-aircraft-crashable-v1".hash(hasher);
                aircraft_crash_overrides.hash(hasher);
            }
            // TypeExt IronCurtain.Modifier/ForceShield.Modifier scale every
            // curtain TechnoClass::IronCurtain (hook 70E2B0) applies.
            let curtain_modifiers = self
                .object_list
                .iter()
                .filter(|object| object.ares_curtain_modifiers() != [NativeF64Bits::ONE; 2])
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_curtain_modifiers(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !curtain_modifiers.is_empty() {
                b"ares-curtain-modifiers-v1".hash(hasher);
                curtain_modifiers.hash(hasher);
            }
            let cloak_power = self
                .object_list
                .iter()
                .filter(|object| {
                    object.cloak_power()
                        != &crate::rules::ares_cloak_power::CloakPowerTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.cloak_power(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !cloak_power.is_empty() {
                b"ares-cloak-power-rules-v1".hash(hasher);
                cloak_power.hash(hasher);
            }
            // TypeExt BuildTime.*, FactoryPlant.Multiplier and cloning
            // decide build times, prices and clones.
            let production = self
                .object_list
                .iter()
                .filter(|object| {
                    object.ares_production()
                        != &crate::rules::ares_production::ProductionTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_production(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !production.is_empty() {
                b"ares-production-rules-v1".hash(hasher);
                production.hash(hasher);
            }
            // TypeExt Experience.*/Promote.* and BuildingTypeExt Academy.*
            // decide who gains experience and what a promotion converts to.
            let veterancy = self
                .object_list
                .iter()
                .filter(|object| {
                    object.ares_veterancy()
                        != &crate::rules::ares_veterancy::VeterancyTypeRules::default()
                        || object.academy()
                            != &crate::rules::ares_veterancy::AcademyTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (object.ares_veterancy(), object.academy()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !veterancy.is_empty() || self.ares_veterancy().veteran_flash_timer() != 0 {
                b"ares-veterancy-rules-v1".hash(hasher);
                veterancy.hash(hasher);
                self.ares_veterancy().hash(hasher);
            }
            // BuildingTypeExt rubble, repair and garrison keys.
            let building_type_ext = self
                .object_list
                .iter()
                .filter(|object| {
                    object.building_type_ext()
                        != &crate::rules::ares_building_type::BuildingTypeExtRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.building_type_ext(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let building_globals = self.ares_building_globals();
            if !building_type_ext.is_empty()
                || building_globals
                    != &crate::rules::ares_building_type::BuildingGlobalRules::default()
            {
                b"ares-building-type-ext-rules-v1".hash(hasher);
                building_type_ext.hash(hasher);
                building_globals.hash(hasher);
            }
            let crews = self
                .object_list
                .iter()
                .filter(|object| {
                    object.crew_rules() != &crate::rules::ares_crew::CrewTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.crew_rules(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !crews.is_empty() {
                b"ares-survivor-rules-v1".hash(hasher);
                crews.hash(hasher);
            }
            b"ares-emp-rules-v1".hash(hasher);
            self.emp_sparkles.hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.emp_rules(),
                            object.promotion_abilities(),
                            object.self_attach_effect(),
                            object.cloak_allowed(),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
            Self::by_upper_id(
                self.warhead_entries()
                    .map(|(name, wh)| (name, wh.ares_rules())),
            )
            .hash(hasher);
        }

        // UnitType747734 retains CarriesCrate across later absent/invalid
        // keys; equal current source text can still mean different cargo.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Vehicle)
            .map(|object| (object.id.to_ascii_uppercase(), object.carries_crate()))
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Global construction order changes which category106 mutates when
        // IDs coincide. Current TechLevels can also differ after retained
        // default reads even when the compatibility INI is identical.
        b"native-techno-type-order-and-tech-level-v1".hash(hasher);
        self.native_techno_type_order.hash(hasher);
        for (category, id, handle) in &self.native_techno_type_order {
            (category, id).hash(hasher);
            handle
                .map(|handle| self.object_by_handle(handle).tech_level)
                .hash(hasher);
        }
        // A continued Rules process can retain a different BuildingType+EBC
        // for the same current source stack. Hash the effective projection.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object.target_coord_offset()))
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Process-resident Gravity and Weapon postpass results can differ for
        // identical current source stacks because earlier passes retained them.
        self.general.gravity.hash(hasher);
        self.general.tree_strength.hash(hasher);
        self.general.infantry_repair_step.hash(hasher);
        self.general.unit_repair_rate.to_bits().hash(hasher);
        self.general.charge_to_drain_ratio.hash(hasher);
        self.general.infantry_repair_rate.to_bits().hash(hasher);
        self.general.wind_direction.hash(hasher);
        self.general.parachute_max_fall_rate.hash(hasher);
        self.general.no_parachute_max_fall_rate.hash(hasher);
        self.general.detail.hash(hasher);
        [
            self.general.extra_unit_light,
            self.general.extra_infantry_light,
            self.general.extra_aircraft_light,
        ]
        .hash(hasher);
        self.general.ambient_change_rate_nonzero.hash(hasher);
        self.general.ambient_change_interval_frames.hash(hasher);
        self.general.ambient_change_step.hash(hasher);
        self.general.prism_support.hash(hasher);
        // These current-default inputs survive a process registry handoff.
        self.general.ion_cannon_damage.hash(hasher);
        self.general.spotlight.hash(hasher);
        if self.ares {
            let extensions: Vec<_> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.has_spotlight || object.spotlight_rules() != Default::default()
                })
                .map(|object| {
                    (
                        object.category,
                        &object.id,
                        object.has_spotlight,
                        object.spotlight_rules(),
                    )
                })
                .collect();
            if !extensions.is_empty() {
                b"ares-spotlight-type-v1".hash(hasher);
                extensions.hash(hasher);
            }
        }
        self.object_list
            .iter()
            .filter(|o| o.category == ObjectCategory::Building)
            .map(|o| (&o.id, o.has_spotlight))
            .collect::<Vec<_>>()
            .hash(hasher);
        self.general.ion_blast_anim.hash(hasher);
        self.general.ion_beam_anim.hash(hasher);
        self.bridge_warheads.ion_cannon_name.hash(hasher);
        // Earlier Rules passes retain these signed divisors even when the
        // current source stack omits them; sale crew and its RNG consumers
        // must not be presented as the same effective configuration.
        self.general.allied_survivor_divisor.hash(hasher);
        self.general.soviet_survivor_divisor.hash(hasher);
        self.general.third_survivor_divisor.hash(hasher);
        self.general.maximum_cheer_rate.hash(hasher);
        self.general.comp_easy_bonus.hash(hasher);
        self.general.patrol_scan_minutes.hash(hasher);
        if self.general.shroud_grow || self.general.shroud_rate != default_shroud_rate() {
            b"shroud-growth-controls-v1".hash(hasher);
            self.general.shroud_grow.hash(hasher);
            self.general.shroud_rate.hash(hasher);
        }
        if self.general.fog_rate != default_fog_rate() {
            b"fog-regrowth-rate-v1".hash(hasher);
            self.general.fog_rate.hash(hasher);
        }
        // Earlier Process passes can retain these despite identical current text.
        if self.general.drop_zone_anim.is_some() || self.general.drop_zone_radius != 1024 {
            b"drop-zone-controls-v1".hash(hasher);
            self.general.drop_zone_anim.hash(hasher);
            self.general.drop_zone_radius.hash(hasher);
        }
        // An earlier Process pass can retain Behind past an absent key.
        if self.general.behind.is_some() {
            b"behind-anim-v1".hash(hasher);
            self.general.behind.hash(hasher);
        }
        // CanBeHidden is read from ART (0x007121EB), outside the source INI
        // hash; it decides which objects construct the Behind anim.
        self.object_list
            .iter()
            .map(|o| (&o.id, o.can_be_hidden))
            .collect::<Vec<_>>()
            .hash(hasher);
        // So is Palette= (0x0071582B); DestructionEffects gives a custom
        // palette type's DestroyAnim its scheme (0x00441D2F).
        self.object_list
            .iter()
            .filter(|o| o.custom_palette_name().is_some())
            .map(|o| (&o.id, o.custom_palette_name()))
            .collect::<Vec<_>>()
            .hash(hasher);
        self.general.default_mirage_disguises.hash(hasher);
        self.general.infantry_disguises.hash(hasher);
        if self
            .general
            .secret_lab_choices
            .iter()
            .any(|list| !list.is_empty())
        {
            b"secret-production-choices-v1".hash(hasher);
            self.general.secret_lab_choices.hash(hasher);
        }
        for building in self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
        {
            if building.secret_lab() != &crate::rules::secret_lab::SecretLabRules::default() {
                b"secret-lab-type-v1".hash(hasher);
                building.id.hash(hasher);
                building.secret_lab().hash(hasher);
            }
        }
        self.general.infantry_blink_disguise_time.hash(hasher);
        let nominal_types = self
            .object_list
            .iter()
            .filter(|object| object.nominal())
            .map(|object| ((object.category, object.id.to_ascii_uppercase()), true))
            .collect::<BTreeMap<_, _>>();
        if !nominal_types.is_empty() {
            b"retained-type-nominal-v1".hash(hasher);
            nominal_types.hash(hasher);
        }
        // The native type reader retains these flags through missing keys
        // and later process passes. Equal current source text can therefore
        // yield different disguise admission, reveal and observer behavior.
        b"retained-type-disguise-v1".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        object.can_disguise,
                        object.perma_disguise,
                        object.detect_disguise,
                        object.disguise_when_still,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // The ordered Rules processor retains these references through
        // missing keys and later passes: each TechnoType's
        // (`TechnoTypeReferences`), ShrapnelWeapon +2B4, SuperWeapon
        // WeaponType +9C and AuxBuilding +C8, the WeaponType anims and
        // AttachedParticleSystem, ParticleType and VoxelAnimType references,
        // Warhead DebrisTypes, the AnimTypes' fixed-ART references and the
        // RulesClass Type pointers and lists. RulesClass also keeps the crate
        // and rocket blocks across Process calls, their scalars across
        // Full_Init's reset.
        // AircraftTypeSave41CE90/Load41CE20 retain this pair independently
        // of final source text. Native ComputeCRC41CDB0 omits it; this is
        // VERA's complete simulation configuration identity, not that CRC.
        b"aircraft-trailer-v1".hash(hasher);
        Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .map(|object| (&object.id, object.aircraft_trailer())),
        )
        .hash(hasher);
        b"retained-type-references-v3".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        (
                            &object.image,
                            &object.death_weapon,
                            &object.deploys_into,
                            &object.occupy_weapon,
                            &object.elite_occupy_weapon,
                            &object.undeploys_into,
                            &object.powers_unit,
                            &object.free_unit,
                            &object.to_overlay,
                        ),
                        (
                            &object.dock,
                            &object.unloading_class,
                            &object.deploying_anim,
                            &object.enslaves,
                            &object.spawns,
                            &object.explosion_anims,
                            &object.destroy_anims,
                            &object.phobos_destroy_anim_random,
                            &object.dead_bodies,
                        ),
                        (
                            &object.natural_particle_system,
                            &object.refinery_smoke_particle_system,
                            &object.damage_particle_systems,
                            &object.destroy_particle_systems,
                            &object.debris_types,
                            &object.debris_anims,
                        ),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        let building_guard_retry_delay = Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .filter_map(|object| object.guard_retry_delay().map(|delay| (&object.id, delay))),
        );
        if self.phobos() && !building_guard_retry_delay.is_empty() {
            b"building-guard-retry-delay-v1".hash(hasher);
            building_guard_retry_delay.hash(hasher);
        }
        b"vehicle-deploy-settings-v1".hash(hasher);
        Self::by_upper_id(self.object_list.iter().map(|object| {
            (
                &object.id,
                (
                    object.deploy_dir,
                    &object.deploying_anims,
                    object.deploying_anim_keep_unit_visible,
                    object.deploying_anim_reverse_for_undeploy,
                    object.deploying_anim_use_unit_drawer,
                    object.deploying_anim_allow_any_direction,
                    object.is_simple_deployer_consider_pathfinding,
                    object.is_simple_deployer_disallowed_land_types,
                ),
            )
        }))
        .hash(hasher);
        Self::by_upper_id(
            self.projectile_entries()
                .map(|(id, projectile)| (id, &projectile.shrapnel_weapon)),
        )
        .hash(hasher);
        let airburst_weapons =
            Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                projectile
                    .airburst_weapon
                    .as_ref()
                    .map(|weapon| (id, weapon))
            }));
        if !airburst_weapons.is_empty() {
            b"airburst-weapons-v1".hash(hasher);
            airburst_weapons.hash(hasher);
        }
        // A later invalid raw token retains BulletType+294. Equal flattened
        // INIs can therefore differ in the child-fan and parent-cluster gates.
        let airburst_flags = self
            .projectile_entries()
            .filter(|(_, projectile)| projectile.airburst)
            .map(|(id, _)| id.to_ascii_uppercase())
            .collect::<std::collections::BTreeSet<_>>();
        if !airburst_flags.is_empty() {
            b"airburst-retained-flag-v1".hash(hasher);
            airburst_flags.hash(hasher);
        }
    }
}
