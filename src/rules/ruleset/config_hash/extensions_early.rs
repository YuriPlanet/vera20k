//! Early Kratos/Phobos extension domains and Phobos shield rules.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::object_type::ObjectCategory;
use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_early_extension_rules(&self, hasher: &mut StateHasher) {
        if self.kratos {
            if !self.kratos_attach_effect_types.types().is_empty()
                || self
                    .object_list
                    .iter()
                    .any(|object| object.kratos_attach_effect().has_non_default_config())
                || self
                    .weapon_types
                    .iter()
                    .any(|weapon| weapon.kratos_attach_effect.has_non_default_config())
                || self
                    .warhead_types
                    .iter()
                    .any(|warhead| warhead.kratos_attach_effect.has_non_default_config())
            {
                b"kratos-attach-effect-v1".hash(hasher);
                let state = (
                    &self.kratos_attach_effect_types,
                    Self::by_upper_id(
                        self.object_list
                            .iter()
                            .map(|object| (&object.id, object.kratos_attach_effect())),
                    ),
                    Self::by_upper_id(
                        self.weapon_types
                            .iter()
                            .map(|weapon| (&weapon.id, &weapon.kratos_attach_effect)),
                    ),
                    Self::by_upper_id(
                        self.warhead_types
                            .iter()
                            .map(|warhead| (&warhead.id, &warhead.kratos_attach_effect)),
                    ),
                );
                match serde_json::to_vec(&state) {
                    Ok(bytes) => bytes.hash(hasher),
                    Err(error) => {
                        log::warn!("Kratos AttachEffect rules do not serialize: {error}");
                        b"unserializable".hash(hasher);
                    }
                }
            }
            b"kratos-anim-damage-globals-v1".hash(hasher);
            self.combat_damage
                .allow_anim_damage_take_over_by_kratos
                .hash(hasher);
            self.combat_damage
                .allow_damage_if_debris_hit_water
                .hash(hasher);

            b"kratos-infantry-flh-v1".hash(hasher);
            Self::by_upper_id(
                self.object_list
                    .iter()
                    .filter(|object| {
                        object.category == ObjectCategory::Infantry && !object.fearless
                    })
                    .map(|object| (&object.id, object.kratos_crawling().arrays())),
            )
            .hash(hasher);
            // Mobile BaseNormal providers change build-area admission. Tag the
            // domain only when Kratos data actually enables one so Kratos games
            // without these keys keep their previous digest.
            let mobile_base_normal = self.object_list.iter().any(|object| {
                object.category != ObjectCategory::Building
                    && (object.base_normal || object.eligibile_for_ally_building)
            });
            if self.kratos_base_normal.any_enabled() || mobile_base_normal {
                b"kratos-base-normal-v1".hash(hasher);
                self.kratos_base_normal.hash(hasher);
                Self::by_upper_id(
                    self.object_list
                        .iter()
                        .filter(|object| {
                            object.category != ObjectCategory::Building
                                && (object.base_normal || object.eligibile_for_ally_building)
                        })
                        .map(|object| {
                            (
                                &object.id,
                                (object.base_normal, object.eligibile_for_ally_building),
                            )
                        }),
                )
                .hash(hasher);
            }
        }
        if self.phobos {
            self.parallel_ai_queues.hash_into(hasher);
            // Phobos gained-self-heal: the caps and sharing switches change
            // how much a building heals; the pips are presentation only and
            // `SelfHealGainType` selects the arm. Tagged so stock data adds
            // nothing to the digest.
            b"phobos-self-heal-v1".hash(hasher);
            self.general.infantry_gain_self_heal_cap.hash(hasher);
            self.general.units_gain_self_heal_cap.hash(hasher);
            self.general
                .gain_self_heal_allow_multiplay_passive
                .hash(hasher);
            self.general.gain_self_heal_from_player_control.hash(hasher);
            self.general.gain_self_heal_from_allies.hash(hasher);
            Self::by_upper_id(
                self.object_list
                    .iter()
                    .map(|object| (&object.id, object.self_heal_gain_type)),
            )
            .hash(hasher);
        }
        if self.phobos()
            && (self.combat_damage.anim_damage_dealt_by_invoker
                || self.combat_damage.anim_damage_apply_firepower_mult)
        {
            // Phobos anim damage attribution/firepower globals change how every
            // animation's damage is resolved. Tagged only when enabled so a
            // Phobos game not using them keeps its earlier digest.
            b"phobos-anim-damage-globals-v1".hash(hasher);
            self.combat_damage.anim_damage_dealt_by_invoker.hash(hasher);
            self.combat_damage
                .anim_damage_apply_firepower_mult
                .hash(hasher);
        }
        if self.phobos {
            // `InfantryAutoDeploy` changes whether a computer infantryman
            // leaves the Foot body for the deploy arm. Keep stock data out of
            // the digest by tagging the domain only when a key resolves it.
            if self.general.infantry_auto_deploy
                || self
                    .object_list
                    .iter()
                    .any(|object| object.infantry_auto_deploy.is_some())
            {
                b"phobos-infantry-auto-deploy-v1".hash(hasher);
                self.general.infantry_auto_deploy.hash(hasher);
                Self::by_upper_id(
                    self.object_list
                        .iter()
                        .filter(|object| object.category == ObjectCategory::Infantry)
                        .map(|object| (&object.id, object.infantry_auto_deploy)),
                )
                .hash(hasher);
            }
        }
        if self.phobos {
            // `SecondaryFireSequenceLandOnly` picks `WetAttack` over
            // `SecondaryFire`/`SecondaryProne` for a swimming infantryman, and
            // those sequences gate the secondary shot on different frames. The
            // stock resolution is true, so only a key that changes it enters
            // the digest.
            if !self.general.secondary_fire_sequence_land_only
                || self
                    .object_list
                    .iter()
                    .any(|object| object.secondary_fire_sequence_land_only.is_some())
            {
                b"phobos-secondary-fire-sequence-land-only-v1".hash(hasher);
                self.general.secondary_fire_sequence_land_only.hash(hasher);
                Self::by_upper_id(
                    self.object_list
                        .iter()
                        .filter(|object| object.category == ObjectCategory::Infantry)
                        .map(|object| (&object.id, object.secondary_fire_sequence_land_only)),
                )
                .hash(hasher);
            }
        }
        if self.phobos {
            if !self.combat_damage.phobos_missile_spawn_attack_cell {
                b"phobos-missile-spawn-attack-cell-off-v1".hash(hasher);
                false.hash(hasher);
            }
            // AdjacentWallDamage decides how much damage a destroyed wall
            // passes to its four linked neighbours, so two matches that
            // differ in it play differently.
            b"phobos-adjacent-wall-damage-v1".hash(hasher);
            self.adjacent_wall_damage().hash(hasher);
            // Custom falling damage changes what a bridge or paradrop landing
            // does to a surviving/damaged unit. The ratios are binary64, so
            // hash their bits rather than the platform-formatted float.
            b"phobos-falling-down-damage-v1".hash(hasher);
            self.combat_damage
                .phobos_falling_down_damage
                .to_bits()
                .hash(hasher);
            self.combat_damage
                .phobos_falling_down_damage_water
                .map(f64::to_bits)
                .hash(hasher);
            self.combat_damage
                .phobos_falling_down_allow_emp
                .hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.phobos_falling_down_damage.map(f64::to_bits),
                            object.phobos_falling_down_damage_water.map(f64::to_bits),
                            object.phobos_falling_down_allow_emp,
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
        }
        if self.phobos {
            // Phobos custom explosion behaviour changes whether a death kills a
            // transport's passengers or fires a building's death weapon while
            // it is being built or sold. Fold it only when a game sets one of
            // the defaults to false, so an unused game keeps its old hash.
            let kill_passengers_changed = !self.general.explodes_kill_passengers
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_explodes_kill_passengers == Some(false));
            let during_buildup_changed = !self.general.explodes_during_buildup
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_explodes_during_buildup == Some(false));
            if kill_passengers_changed || during_buildup_changed {
                b"phobos-explodes-customization-v1".hash(hasher);
                self.general.explodes_kill_passengers.hash(hasher);
                self.general.explodes_during_buildup.hash(hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.phobos_explodes_kill_passengers,
                                object.phobos_explodes_during_buildup,
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(hasher);
            }
            // Phobos `SellBuildupLength` changes when an archive-less
            // `UndeploysInto=` sale becomes ready. Fold it only when a type
            // authors a non-default length, so an unused game keeps its old
            // hash.
            let sell_buildup_length_changed = self.object_list.iter().any(|object| {
                object
                    .phobos_sell_buildup_length
                    .is_some_and(|length| length != 23)
            });
            if sell_buildup_length_changed {
                b"phobos-sell-buildup-length-v1".hash(hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.phobos_sell_buildup_length,
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(hasher);
            }
            // Phobos factory restrictions change production cost, refunds and
            // the MultipleFactory count. Fold them only when a type authors one,
            // so an unused game keeps its old hash.
            let factory_restrictions_changed = self.object_list.iter().any(|object| {
                object.exclude_from_multiple_factory_bonus()
                    || !object.factory_plant_allow_types().is_empty()
                    || !object.factory_plant_disallow_types().is_empty()
                    || object.factory_plant_max_count() != -1
            });
            if factory_restrictions_changed {
                b"phobos-factory-plant-restrictions-v1".hash(hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.exclude_from_multiple_factory_bonus(),
                                object.factory_plant_allow_types().to_vec(),
                                object.factory_plant_disallow_types().to_vec(),
                                object.factory_plant_max_count(),
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(hasher);
            }
            // Phobos `Parasite.AllowWaterExit` changes whether a parasite
            // released over water can exit. Fold it only when a game sets the
            // global or a type's key, so an unused game keeps its old hash.
            let parasite_water_exit_changed = self.general.parasite_allow_water_exit.is_some()
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_parasite_allow_water_exit.is_some());
            if parasite_water_exit_changed {
                b"phobos-parasite-water-exit-v1".hash(hasher);
                self.general.parasite_allow_water_exit.hash(hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.phobos_parasite_allow_water_exit,
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(hasher);
            }
            // Phobos crush tilt and slowdown keys change vehicle motion and
            // the crush speed cap. Fold them only when a game authors a global
            // or type key, so a stock game keeps its old digest.
            let crush_tilt_changed = self.general.crush_slowdown_multiplier.is_some()
                || self.general.skip_crush_slowdown.is_some()
                || self.object_list.iter().any(|object| {
                    object.phobos_tilts_when_crushes_vehicles.is_some()
                        || object.phobos_tilts_when_crushes_overlays.is_some()
                        || object.phobos_crush_forward_tilt_per_frame.is_some()
                        || object.phobos_crush_overlay_extra_forward_tilt.is_some()
                        || object.phobos_crush_slowdown_multiplier.is_some()
                        || object.phobos_skip_crush_slowdown.is_some()
                });
            if crush_tilt_changed {
                b"phobos-crush-tilt-v1".hash(hasher);
                (
                    self.general.crush_slowdown_multiplier.map(f64::to_bits),
                    self.general.skip_crush_slowdown,
                )
                    .hash(hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.phobos_tilts_when_crushes_vehicles,
                                object.phobos_tilts_when_crushes_overlays,
                                object.phobos_crush_forward_tilt_per_frame.map(f64::to_bits),
                                object
                                    .phobos_crush_overlay_extra_forward_tilt
                                    .map(f64::to_bits),
                                object.phobos_crush_slowdown_multiplier.map(f64::to_bits),
                                object.phobos_skip_crush_slowdown,
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(hasher);
            }
        }
        if self.ares {
            b"ares-side-defaults-v1".hash(hasher);
            b"ares-super-availability-v1".hash(hasher);
            self.ares_super_weapon_metadata.hash(hasher);
            b"ares-weapon-ammo-v1".hash(hasher);
            Self::by_upper_id(
                self.weapon_entries()
                    .map(|(id, weapon)| (id, weapon.ammo_cost())),
            )
            .hash(hasher);
            self.object_list
                .iter()
                .filter(|object| !object.additional_super_weapons().is_empty())
                .map(|object| (&object.id, object.additional_super_weapons()))
                .collect::<Vec<_>>()
                .hash(hasher);
            self.side_ids.hash(hasher);
            self.side_extensions.hash(hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-sidebar-gdi-positions-v1".hash(hasher);
            self.side_gdi_positions.hash(hasher);
        }
        if self.phobos {
            b"phobos-sidebar-weeds-counter-v1".hash(hasher);
            self.side_weeds_counter.hash(hasher);
            b"phobos-radiation-types-v1".hash(hasher);
            self.radiation.radiation_types.hash(hasher);
            // The remaining global radiation values have no catalog entry of
            // their own but change the site, its decay, its light and its
            // damage. Hash them together so a room that only edits one of
            // them still refuses the start.
            b"phobos-radiation-globals-v1".hash(hasher);
            self.radiation.use_global_rad_application_delay.hash(hasher);
            self.radiation.duration_multiple.hash(hasher);
            self.radiation.application_delay.hash(hasher);
            self.radiation.application_delay_building.hash(hasher);
            self.radiation.level_max.hash(hasher);
            self.radiation.level_delay.hash(hasher);
            self.radiation.light_delay.hash(hasher);
            self.radiation.level_factor.to_bits().hash(hasher);
            self.radiation.light_factor.to_bits().hash(hasher);
            self.radiation.tint_factor.to_bits().hash(hasher);
            self.radiation.color.hash(hasher);
            self.radiation.site_warhead_detonate.hash(hasher);
            self.radiation.site_warhead_detonate_full.hash(hasher);
            self.radiation.has_owner.hash(hasher);
            self.radiation.has_invoker.hash(hasher);
            // Bound weapon `RadType=` names and `RadLevel=` values, by weapon
            // ID: the map's iteration order differs between targets.
            let mut rad_types: Vec<_> = self
                .weapon_entries()
                .map(|(id, weapon)| (id, &weapon.rad_type, weapon.rad_level))
                .collect();
            rad_types.sort_unstable_by_key(|&(id, _, _)| id);
            rad_types.hash(hasher);
        }
        if self.phobos {
            // AttachEffects, their duration factors and critical hits change a
            // match's stats, damage and animations. Hash the whole authored
            // slice by its owning rules so two peers that differ in any field
            // refuse the start. The catalogs carry floats whose text form is
            // platform-stable (`serde_json`), and the per-type maps are sorted
            // by identity so load order does not enter the digest.
            b"phobos-attach-effect-and-crit-v1".hash(hasher);
            b"phobos-duration-firepower-globals-v1".hash(hasher);
            self.garrison_rules
                .open_transport_damage_multiplier
                .to_bits()
                .hash(hasher);
            let objects: BTreeMap<(ObjectCategory, String), _> = self
                .object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.attach_effect_attach_types(),
                            object.attach_effect_duration_overrides(),
                            object.attach_effect_delays(),
                            object.attach_effect_initial_delays(),
                            object.attach_effect_recreation_delays(),
                            object.open_topped_use_transport_range_modifiers(),
                            object.open_topped_check_transport_disable_weapons(),
                            object.occupy_damage_multiplier(),
                            object.bunker_damage_multiplier(),
                            object.open_topped_damage_multiplier(),
                            object.open_transport_damage_multiplier(),
                            object.immune_to_crit(),
                            object.veteran_crit_chance(),
                            object.phobos_abilities(),
                        ),
                    )
                })
                .collect();
            // Keep the existing object tuple and digest for Phobos saves
            // that do not override the reload divisors.
            let reloads: BTreeMap<_, _> = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let occupy = object.occupy_rof_multiplier().map(f32::to_bits);
                    let bunker = object.bunker_rof_multiplier().map(f32::to_bits);
                    (occupy.is_some() || bunker.is_some()).then(|| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (occupy, bunker),
                        )
                    })
                })
                .collect();
            if !reloads.is_empty() {
                b"phobos-building-reload-v1".hash(hasher);
                reloads.hash(hasher);
            }
            let weapons: BTreeMap<String, _> = self
                .weapon_entries()
                .map(|(id, weapon)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &weapon.attach_effect_required_types,
                            &weapon.attach_effect_disallowed_types,
                            &weapon.attach_effect_required_groups,
                            &weapon.attach_effect_disallowed_groups,
                            &weapon.attach_effect_required_min_counts,
                            &weapon.attach_effect_required_max_counts,
                            &weapon.attach_effect_disallowed_min_counts,
                            &weapon.attach_effect_disallowed_max_counts,
                            weapon.attach_effect_check_on_firer,
                            weapon.attach_effect_ignore_from_same_source,
                            weapon.attach_effect_required_any,
                            weapon.attach_effect_disallowed_any,
                            weapon.attach_effect_required_houses,
                            weapon.attach_effect_disallowed_houses,
                            weapon.attach_effect_same_source_only,
                            &weapon.attach_effect,
                        ),
                    )
                })
                .collect();
            let warheads: BTreeMap<String, _> = self
                .warhead_entries()
                .map(|(id, warhead)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &warhead.crit,
                            &warhead.attach_effect,
                            warhead.affects_ground,
                            warhead.affects_air,
                            warhead.effects_require_verses,
                            warhead.apply_per_target_effects_on_detonate,
                        ),
                    )
                })
                .collect();
            let countries: BTreeMap<String, _> = self
                .countries
                .iter()
                .map(|(id, country)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &country.attach_effect_attach_types,
                            &country.attach_effect_duration_overrides,
                            &country.attach_effect_delays,
                            &country.attach_effect_initial_delays,
                            &country.attach_effect_recreation_delays,
                            country.attach_effect_attach_on_owner_change,
                            country.disguise_blinking_visibility,
                        ),
                    )
                })
                .collect();
            let state = (
                &self.attach_effect_types,
                self.attach_effect_globals,
                &self.crit_globals,
                objects,
                weapons,
                warheads,
                countries,
            );
            match serde_json::to_vec(&state) {
                Ok(bytes) => bytes.hash(hasher),
                Err(error) => {
                    log::warn!("Phobos AttachEffect rules do not serialize: {error}");
                    b"unserializable".hash(hasher);
                }
            }
        }
        // Shield keys change what a match plays, so a game that authored one
        // hashes them. A stock game keeps the original digest.
        let shield_used = !self.shield_types.is_empty()
            || self.shield_globals != crate::rules::phobos_shields::ShieldGlobals::default()
            || self
                .object_list
                .iter()
                .any(|object| object.shield_type().is_some());
        if shield_used {
            b"phobos-shield-types-v1".hash(hasher);
            self.shield_types.hash(hasher);
            self.shield_globals.apply_armor_mult.hash(hasher);
            self.shield_globals.condition_yellow.to_bits().hash(hasher);
            self.shield_globals.condition_red.to_bits().hash(hasher);
            self.shield_globals.pips.hash(hasher);
            self.shield_globals.pips_building.hash(hasher);
            self.shield_globals.pips_background.hash(hasher);
            self.shield_globals.pips_building_empty.hash(hasher);
            // Bound techno `ShieldType=` names, in registry order.
            self.object_list
                .iter()
                .map(|object| (&object.id, object.shield_type()))
                .collect::<Vec<_>>()
                .hash(hasher);
        }
    }
}
