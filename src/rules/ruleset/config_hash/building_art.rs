//! Building ART slot and body geometry configuration folds for
//! [`RuleSet::simulation_config_hash`].

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::rules::object_type::ObjectCategory;

use super::super::RuleSet;

impl RuleSet {
    /// Slot constructors consume selected names, offsets and the common runtime
    /// metadata. Canonical ordering makes ART section insertion order irrelevant.
    pub(super) fn hash_building_slot_config(&self, hasher: &mut impl Hasher) {
        b"building-slot-config-v1".hash(hasher);
        self.anim_type_names.hash(hasher);
        self.anim_type_art_read_states.hash(hasher);
        self.anim_type_images.hash(hasher);
        self.art_registry.scheduler_anim_types().hash(hasher);
        let mut types = self.anim_type_names.clone();
        types.extend(self.art_registry.scheduler_anim_types().iter().cloned());
        let mut phobos_anim_owners = Vec::new();
        let mut phobos_death_fact_flags = Vec::new();
        let mut phobos_anim_fire = Vec::new();
        let mut phobos_anim_elements = Vec::new();
        let mut phobos_crater_destroy = Vec::new();
        let mut kratos_anim_damage_types = Vec::new();
        for name in types {
            name.hash(hasher);
            let config = self.art_registry.anim_runtime_config(&name);
            config.hash(hasher);
            if self.kratos()
                && let Some(config) = config
            {
                if config.kratos_damage_delay != 0
                    || config.kratos_damage_init_delay != 0
                    || config.kratos_damage_kill_by_creater
                    || config.kratos_warhead_play_anim
                    || config.kratos_weapon.is_some()
                    || config.kratos_weapon_allow_damage
                {
                    kratos_anim_damage_types.push((
                        name.clone(),
                        config.kratos_damage_delay,
                        config.kratos_damage_init_delay,
                        config.kratos_damage_kill_by_creater,
                        config.kratos_warhead_play_anim,
                        config.kratos_weapon.clone(),
                        config.kratos_weapon_allow_damage,
                    ));
                }
            }
            if self.phobos()
                && let Some(config) = config
            {
                if config.phobos_make_infantry_owner
                    != crate::rules::ares_warhead::HouseSelector::Victim
                    || config.phobos_create_unit.is_some()
                {
                    phobos_anim_owners.push((
                        name.clone(),
                        config.phobos_make_infantry_owner,
                        config.phobos_create_unit,
                    ));
                }
                if config.phobos_create_unit_inherit_facings
                    || config.phobos_create_unit_inherit_turret_facings
                {
                    phobos_death_fact_flags.push((
                        name.clone(),
                        config.phobos_create_unit_inherit_facings,
                        config.phobos_create_unit_inherit_turret_facings,
                    ));
                }
                if config.phobos_fire_behavior_custom() {
                    phobos_anim_fire.push((
                        name.clone(),
                        (
                            config.phobos_constrain_fire_anims_to_cell_spots,
                            config.phobos_fire_anim_disallowed_land_types,
                            config.phobos_attach_fire_anims_to_parent,
                            config.phobos_small_fire_count,
                            config.phobos_small_fire_anims.clone(),
                            config.phobos_small_fire_chances.clone(),
                            config.phobos_small_fire_distances.clone(),
                        ),
                        (
                            config.phobos_large_fire_count,
                            config.phobos_large_fire_anims.clone(),
                            config.phobos_large_fire_chances.clone(),
                            config.phobos_large_fire_distances.clone(),
                            config.phobos_explode_on_water,
                            config.phobos_warhead_detonate,
                            config.phobos_wake_anim.clone(),
                            config.phobos_splash_anims.clone(),
                            config.phobos_splash_anims_pick_random,
                        ),
                    ));
                }
                let attached_position = config.phobos_attached_anim_position;
                if config.phobos_layer_use_object_layer.is_some()
                    || attached_position != crate::rules::art_data::AttachedAnimPosition::Default
                    || config.phobos_weapon.is_some()
                    || config.phobos_damage_delay != 0
                    || config.phobos_damage_dealt_by_invoker.is_some()
                    || config.phobos_damage_apply_once_per_loop
                    || config.phobos_damage_apply_firepower_mult.is_some()
                {
                    phobos_anim_elements.push((
                        name.clone(),
                        config.phobos_layer_use_object_layer,
                        attached_position,
                        config.phobos_weapon.clone(),
                        config.phobos_damage_delay,
                        config.phobos_damage_dealt_by_invoker,
                        config.phobos_damage_apply_once_per_loop,
                        config.phobos_damage_apply_firepower_mult,
                    ));
                }
                if let Some(destroy) = config.phobos_crater_destroy_tiberium {
                    phobos_crater_destroy.push((name.clone(), destroy));
                }
            }
        }
        if !phobos_anim_owners.is_empty() {
            b"phobos-anim-owner-v1".hash(hasher);
            phobos_anim_owners.hash(hasher);
        }
        if !phobos_death_fact_flags.is_empty() {
            b"phobos-anim-death-facts-v1".hash(hasher);
            phobos_death_fact_flags.hash(hasher);
        }
        if !phobos_anim_fire.is_empty() {
            b"phobos-anim-fire-v1".hash(hasher);
            phobos_anim_fire.hash(hasher);
        }
        if !phobos_anim_elements.is_empty() {
            b"phobos-anim-elements-v1".hash(hasher);
            phobos_anim_elements.hash(hasher);
        }
        if self.phobos()
            && (!self.general.anim_crater_destroy_tiberium || !phobos_crater_destroy.is_empty())
        {
            b"phobos-anim-crater-destroy-v1".hash(hasher);
            self.general.anim_crater_destroy_tiberium.hash(hasher);
            phobos_crater_destroy.hash(hasher);
        }
        if self.kratos() {
            b"kratos-anim-damage-types-v1".hash(hasher);
            kratos_anim_damage_types.hash(hasher);
        }
        let buildings = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object))
            .collect::<BTreeMap<_, _>>();
        // Phobos `Refinery.UseNormalActiveAnim=` changes the opening slots and
        // the storage update, and ART is not part of `source_ini_hash`. The
        // key belongs to one BuildingType, so the digest names each building's
        // flag; a single "some refinery" tag would collide when two ART files
        // put it on different types. Absent from every building, nothing is
        // added, so older saves keep their identity.
        let refinery_normal = buildings
            .iter()
            .map(|(name, object)| {
                (
                    name.as_str(),
                    object.refinery
                        && self
                            .art_registry
                            .resolve_metadata_entry(&object.id, &object.image)
                            .is_some_and(|entry| entry.refinery_use_normal_active_anim),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if refinery_normal.values().any(|plays| *plays) {
            b"phobos-refinery-normal-active-anim-v2".hash(hasher);
            refinery_normal.hash(hasher);
        }
        drop(refinery_normal);
        for (name, object) in buildings {
            name.hash(hasher);
            object.powered.hash(hasher);
            object.powered_special.hash(hasher);
            if self.phobos() && object.phobos_powered_kill_spawns {
                b"phobos-powered-kill-spawns-v1".hash(hasher);
                true.hash(hasher);
            }
            let entry = self
                .art_registry
                .resolve_metadata_entry(&object.id, &object.image);
            entry
                .map(|e| e.building_anim_power)
                .unwrap_or([Default::default(); 21])
                .hash(hasher);
            entry.is_some_and(|e| e.is_anim_delayed_fire).hash(hasher);
            entry.is_some_and(|e| e.silo_damage).hash(hasher);
            let mut slots = self
                .art_registry
                .resolve_metadata_entry(&object.id, &object.image)
                .map(|entry| {
                    entry
                        .building_anims
                        .iter()
                        //0..2 are immutable asset declarations here. The
                        // consumed PowerUp records live on BuildingUpgradeRules
                        // and are hashed once with that retained Type state.
                        .filter(|config| config.native_slot >= 3)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            slots.sort_by_key(|config| config.native_slot);
            slots.hash(hasher);
        }
        // Phobos `AircraftExt::GetLandingDir` changes every dock landing, even
        // with no `LandingDir`/`AircraftDockingDir` authored: a building link
        // defaults to PoseDir instead of the stock contact facing. Keep the
        // resolved per-type overrides next to that switch; source text alone
        // does not distinguish a game where Phobos is off.
        if self.phobos() {
            b"phobos-landing-direction-v1".hash(hasher);
            for object in &self.object_list {
                if object.phobos_landing_dir.is_some()
                    || !object.phobos_aircraft_docking_dirs.is_empty()
                {
                    object.id.to_ascii_uppercase().hash(hasher);
                    object.phobos_landing_dir.hash(hasher);
                    object.phobos_aircraft_docking_dirs.hash(hasher);
                }
            }
            let docking_default = self.general.aircraft_docking_dir_default_to_pose_dir;
            let docking_default_changed = !docking_default
                || self.object_list.iter().any(|object| {
                    object.category == ObjectCategory::Building
                        && object
                            .phobos_aircraft_docking_dir_default_to_pose_dir
                            .is_some_and(|value| value != docking_default)
                });
            if docking_default_changed {
                b"phobos-aircraft-docking-default-v1".hash(hasher);
                docking_default.hash(hasher);
                for object in &self.object_list {
                    if object.category != ObjectCategory::Building {
                        continue;
                    }
                    if let Some(value) = object.phobos_aircraft_docking_dir_default_to_pose_dir
                        && value != docking_default
                    {
                        object.id.to_ascii_uppercase().hash(hasher);
                        value.hash(hasher);
                    }
                }
            }
            b"phobos-barracks-exit-cell-v1".hash(hasher);
            for object in &self.object_list {
                if object.phobos_barracks_exit_cell.is_some() {
                    object.id.to_ascii_uppercase().hash(hasher);
                    object.phobos_barracks_exit_cell.hash(hasher);
                }
            }
            // Phobos `BuildingRadioLink.SyncOwner=` changes whether a building
            // takes its radio-linked units along. Hash only a non-stock
            // combination: a global true with no `false` type override keeps
            // the stock take-along and therefore the older digest.
            let radio_link_sync = self.general.phobos_building_radio_link_sync_owner;
            let type_disables = self
                .object_list
                .iter()
                .any(|object| object.phobos_building_radio_link_sync_owner == Some(false));
            if !radio_link_sync || type_disables {
                b"phobos-building-radio-link-sync-owner-v1".hash(hasher);
                radio_link_sync.hash(hasher);
                for object in &self.object_list {
                    if let Some(value) = object.phobos_building_radio_link_sync_owner {
                        object.id.to_ascii_uppercase().hash(hasher);
                        value.hash(hasher);
                    }
                }
            }
            // Phobos custom unit repair buildings (`Units.RepairRate/Step/
            // Percent/UseRepairCost`): hash only when authored on at least one
            // building so stock and unused-Phobos digests stay unchanged.
            let custom_unit_repair: std::collections::BTreeMap<_, _> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == ObjectCategory::Building
                        && (object.phobos_units_repair_rate.is_some()
                            || object.phobos_units_repair_step.is_some()
                            || object.phobos_units_repair_percent.is_some()
                            || object.phobos_units_use_repair_cost.is_some())
                })
                .map(|object| {
                    (
                        object.id.to_ascii_uppercase(),
                        (
                            object.phobos_units_repair_rate.map(f64::to_bits),
                            object.phobos_units_repair_step,
                            object.phobos_units_repair_percent.map(f64::to_bits),
                            object.phobos_units_use_repair_cost,
                        ),
                    )
                })
                .collect();
            if !custom_unit_repair.is_empty() {
                b"phobos-custom-unit-repair-v1".hash(hasher);
                custom_unit_repair.hash(hasher);
            }
        }
    }

    /// Effective body inputs used by the receiver's native43EF90 frame guard.
    /// Parser provenance: tools/spatial_oracle/building_body_rules.json.
    pub(super) fn hash_building_body_config(&self, hasher: &mut impl Hasher) {
        b"building-body-config-v1".hash(hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                let art = self
                    .art_registry
                    .resolve_metadata_entry(&object.id, &object.image);
                (
                    object.id.to_ascii_uppercase(),
                    (
                        object.firestorm_wall,
                        art.map_or(9, |entry| entry.building_gate_stages),
                        art.map_or([[0, 1, 0]; 4], |entry| entry.building_body_ranges),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
    }
}
