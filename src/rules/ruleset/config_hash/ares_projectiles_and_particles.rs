//! Ares projectile/weapon extensions, hunters, superweapon money, and particles.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_ares_projectiles_and_particles(&self, hasher: &mut StateHasher) {
        // Ares BulletTypeExt keys: solidity, trenches and launch scatter.
        if self.ares {
            let bullet_type_ext = self
                .projectile_entries()
                .filter(|(_, projectile)| {
                    projectile.bullet_type_ext
                        != crate::rules::ares_bullet_type::BulletTypeExtRules::default()
                })
                .map(|(id, projectile)| (id.to_ascii_uppercase(), &projectile.bullet_type_ext))
                .collect::<std::collections::BTreeMap<_, _>>();
            if !bullet_type_ext.is_empty() {
                b"ares-bullet-type-ext-v1".hash(hasher);
                bullet_type_ext.hash(hasher);
            }
        }
        // Phobos airburst/splits inputs. Defaults leave the stock hash
        // unchanged; any authored value must invalidate a save.
        {
            if self.phobos() {
                // The 0x4687F8 hook changes the Inviso flak placement's draws
                // even with default scatter bounds, so every Phobos game
                // needs a distinct digest from builds before this fix.
                b"phobos-inviso-flak-scatter-v1".hash(hasher);
            }
            let phobos_projectiles =
                Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                    let value = &projectile.phobos_airburst;
                    // With Phobos off, keep the pre-separation BulletTypeExt
                    // source so an Ares-only save or room digest does not
                    // change when the two parsers disagree on a token.
                    let (ballistic_min, ballistic_max) = if self.phobos() {
                        (
                            projectile.phobos_ballistic_scatter_min,
                            projectile.phobos_ballistic_scatter_max,
                        )
                    } else {
                        (
                            projectile.bullet_type_ext.ballistic_scatter_min,
                            projectile.bullet_type_ext.ballistic_scatter_max,
                        )
                    };
                    let authored = value
                        != &crate::rules::phobos_airburst::PhobosAirburstType::default()
                        || projectile.cluster_scatter_min != 0x100
                        || projectile.cluster_scatter_max != 0x200
                        || ballistic_min.is_some()
                        || ballistic_max.is_some()
                        || projectile.authored_gravity().is_some()
                        || projectile.shrapnel_affects_ground.is_some()
                        || projectile.shrapnel_affects_buildings.is_some()
                        || projectile.shrapnel_ignore_hit_buildings.is_some()
                        || projectile.shrapnel_use_weapon_targeting.is_some()
                        || projectile
                            .shrapnel_obey_warhead_trigger_conditions
                            .is_some();
                    authored.then(|| {
                        let fields = (
                            (
                                value.splits,
                                value.airburst_spread.to_bits(),
                                value.retarget_accuracy.to_bits(),
                                value.retarget_self,
                                value.retarget_self_probability.to_bits(),
                            ),
                            (
                                value.around_target,
                                value.airburst_use_cluster,
                                value.airburst_random_clusters,
                                value.airburst_target_as_source,
                                value.airburst_target_as_source_skip_height,
                            ),
                            (
                                value.splits_targeting_distance,
                                value.splits_targeting_distance_cylindrical,
                                value.splits_allow_repeat_targets,
                                value.splits_target_cell_range,
                                value.splits_use_weapon_targeting,
                                value.airburst_weapon_apply_firepower_mult,
                                value.airburst_weapon_source_scatter_min,
                                value.airburst_weapon_source_scatter_max,
                                value.airburst_weapon_use_firing_effects,
                                value.airburst_weapon_head_to_target,
                                value.airburst_weapon_radial_fire_segments,
                                value.aa_only,
                            ),
                            (
                                projectile.cluster_scatter_min,
                                projectile.cluster_scatter_max,
                                ballistic_min,
                                ballistic_max,
                                projectile.authored_gravity(),
                            ),
                            (
                                projectile.shrapnel_affects_ground,
                                projectile.shrapnel_affects_buildings,
                                projectile.shrapnel_ignore_hit_buildings,
                                projectile.shrapnel_use_weapon_targeting,
                                projectile.shrapnel_obey_warhead_trigger_conditions,
                            ),
                        );
                        (id, fields)
                    })
                }));
            if !phobos_projectiles.is_empty() {
                b"phobos-airburst-splits-v3".hash(hasher);
                phobos_projectiles.hash(hasher);
            }
            if self.phobos_airburst != Default::default() {
                b"phobos-airburst-globals-v1".hash(hasher);
                self.phobos_airburst.hash(hasher);
            }
            if !self.phobos_globals.rules_digest_default() {
                // `PhobosGlobals` carries the shrapnel, invoker and laser
                // defaults beside the beacon placement settings. The
                // per-mode IFV type-selection switch is a client input and
                // stays out of this digest; hash it off so a game without it
                // keeps the same digest for its other globals.
                b"phobos-globals-v3".hash(hasher);
                let mut gameplay = self.phobos_globals;
                gameplay.type_select_use_ifv_mode = false;
                gameplay.hash_legacy(hasher);
            }
            if self.phobos()
                && let Some(delay) = self.phobos_globals.building_guard_retry_delay
            {
                // A set-key block of its own: absent keeps `phobos-globals-v3`
                // unchanged for a game that never sets the key.
                b"phobos-building-guard-retry-delay-v1".hash(hasher);
                delay.hash(hasher);
            }
            if self.phobos() && self.phobos_globals.ambient_damage_ignore_target {
                // A set-key block of its own, like the guard retry delay.
                b"phobos-ambient-damage-ignore-target-v1".hash(hasher);
            }
            if self.phobos()
                && self.general.rof_random_delay
                    != (crate::rules::ini_value::PartialIntPair {
                        low: 0,
                        high: 2,
                        values: 2,
                    })
            {
                // `[CombatDamage] ROF.RandomDelay=`: a set-key block of its own
                // so a game that leaves it unset keeps the old digest.
                b"phobos-rof-random-delay-v1".hash(hasher);
                self.general.rof_random_delay.hash(hasher);
            }
            if self.phobos() && self.phobos_globals.firing_anim_update {
                // A set-key block of its own, like the guard retry delay:
                // `FiringAnim.Update` changes what a match plays, so it enters
                // the digest here. `LaserZAdjust` is visual only and stays out
                // of every digest.
                b"phobos-firing-anim-update-v1".hash(hasher);
                self.phobos_globals.firing_anim_update.hash(hasher);
            }
            if self.phobos() && self.phobos_globals.allow_berzerk_on_allies {
                // `AllowBerzerkOnAllies` changes whether an allied Psychedelic
                // target enters berserk, so it gets its own set-key block and
                // keeps the old digest while off.
                b"phobos-allow-berzerk-on-allies-v1".hash(hasher);
            }
            if self.phobos() {
                // Nonprovocative suppresses alerts, AI defense and retaliation
                // for a hit; keep it in the rules digest like the other
                // Phobos warhead behavior keys.
                let warheads = Self::by_upper_id(
                    self.warhead_entries()
                        .filter(|(_, warhead)| warhead.nonprovocative())
                        .map(|(id, _)| (id, ())),
                );
                if !warheads.is_empty() {
                    b"phobos-warhead-nonprovocative-v1".hash(hasher);
                    warheads.hash(hasher);
                }
                if self.mind_control.mind_control_threat_delay != 0 {
                    // `[General] MindControl.ThreatDelay=`: a set-key block so
                    // the default (0) leaves the existing digest unchanged.
                    b"phobos-mind-control-threat-delay-v1".hash(hasher);
                    self.mind_control.mind_control_threat_delay.hash(hasher);
                }
                let threat_delays =
                    Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                        warhead
                            .mind_control_threat_delay()
                            .map(|delay| (name, delay))
                    }));
                if !threat_delays.is_empty() {
                    b"phobos-warhead-mind-control-threat-delay-v1".hash(hasher);
                    threat_delays.hash(hasher);
                }
            }
            let trigger_warheads = Self::by_upper_id(
                self.warhead_entries()
                    .filter(|(_, warhead)| {
                        warhead.health_check()
                            || warhead.veterancy_check()
                            || warhead.affects_invoker_only
                    })
                    .map(|(id, warhead)| {
                        (
                            id,
                            (
                                warhead.affects_above_percent.to_bits(),
                                warhead.affects_below_percent.to_bits(),
                                warhead.affects_veterancy.bits(),
                                warhead.affects_invoker_only,
                                warhead.affects_invoker_only_reverse,
                                warhead.affects_invoker_only_ignore_invoker_state,
                            ),
                        )
                    }),
            );
            if !trigger_warheads.is_empty() {
                b"phobos-warhead-triggers-v1".hash(hasher);
                trigger_warheads.hash(hasher);
            }
            if self.phobos() {
                let neutral_warheads = Self::by_upper_id(
                    self.warhead_entries()
                        .filter(|(_, warhead)| !warhead.affects_neutral)
                        .map(|(id, warhead)| (id, warhead.affects_neutral)),
                );
                if !neutral_warheads.is_empty() {
                    b"phobos-warhead-affects-neutral-v1".hash(hasher);
                    neutral_warheads.hash(hasher);
                }
            }
            {
                let can_target_houses = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.can_target_houses()
                                != crate::rules::phobos_shields::AffectedHouse::ALL
                        })
                        .map(|(id, weapon)| (id, weapon.can_target_houses().bits())),
                );
                if !can_target_houses.is_empty() {
                    b"phobos-weapon-can-target-houses-v1".hash(hasher);
                    can_target_houses.hash(hasher);
                }
                let driver_killed = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| !weapon.can_target_driver_killed())
                        .map(|(id, weapon)| (id, weapon.can_target_driver_killed())),
                );
                if !driver_killed.is_empty() {
                    b"phobos-weapon-can-target-driver-killed-v1".hash(hasher);
                    driver_killed.hash(hasher);
                }
                let laser_position = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.phobos_laser_position_update
                                != crate::rules::weapon_type::PhobosLaserPositionUpdate::None
                                || weapon
                                    .phobos_laser_position_update_stop_on_firer_convert
                                    .is_some()
                        })
                        .map(|(id, weapon)| {
                            (
                                id,
                                (
                                    weapon.phobos_laser_position_update,
                                    weapon.phobos_laser_position_update_stop_on_firer_convert,
                                ),
                            )
                        }),
                );
                if !laser_position.is_empty() {
                    b"phobos-weapon-laser-position-v1".hash(hasher);
                    laser_position.hash(hasher);
                }
                let firing_anim = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| weapon.phobos_anim_update.is_some())
                        .map(|(id, weapon)| (id, weapon.phobos_anim_update)),
                );
                if !firing_anim.is_empty() {
                    b"phobos-weapon-anim-update-v1".hash(hasher);
                    firing_anim.hash(hasher);
                }
                let weapon_targeting = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.weapon_targeting()
                                != crate::rules::phobos_airburst::PhobosWeaponTargeting::default()
                        })
                        .map(|(id, weapon)| (id, weapon.weapon_targeting())),
                );
                if !weapon_targeting.is_empty() {
                    b"phobos-weapon-targeting-v1".hash(hasher);
                    weapon_targeting.len().hash(hasher);
                    for (id, targeting) in &weapon_targeting {
                        id.hash(hasher);
                        targeting.hash_state(hasher);
                    }
                }
                if self.phobos() {
                    let ambient_damage = Self::by_upper_id(
                        self.weapon_entries()
                            .filter(|(_, weapon)| {
                                weapon.rof_random_delay.is_some()
                                    || weapon.phobos_disk_laser_radius != 240.0
                                    || weapon.phobos_bolt_disable != [false; 3]
                                    || weapon.phobos_bolt_arcs != 8
                                    || weapon.phobos_ambient_damage_warhead.is_some()
                                    || weapon.phobos_ambient_damage_ignore_target.is_some()
                            })
                            .map(|(id, weapon)| {
                                (
                                    id,
                                    (
                                        weapon.rof_random_delay,
                                        weapon.phobos_disk_laser_radius.to_bits(),
                                        weapon.phobos_bolt_disable,
                                        weapon.phobos_bolt_arcs,
                                        weapon.phobos_ambient_damage_warhead.as_deref(),
                                        weapon.phobos_ambient_damage_ignore_target,
                                    ),
                                )
                            }),
                    );
                    if !ambient_damage.is_empty() {
                        b"phobos-weapon-combat-settings-v1".hash(hasher);
                        ambient_damage.hash(hasher);
                    }
                }
                // FireOnce.ResetSequence changes whether a FireOnce infantry
                // shot resets its firing sequence (Do_Action). Only a
                // FireOnce weapon that turns the default off changes play.
                let fire_once_reset = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.fire_once && !weapon.phobos_fire_once_reset_sequence
                        })
                        .map(|(id, weapon)| (id, weapon.fire_once_reset_sequence(true))),
                );
                if !fire_once_reset.is_empty() {
                    b"phobos-weapon-fireonce-reset-sequence-v1".hash(hasher);
                    fire_once_reset.hash(hasher);
                }
                // ChargeTurret.Delays only times the turret charge animation,
                // like TurretRecoil.Suppress and RadialIndicatorVisibility, so
                // it stays out of the multiplayer rules digest.
                // KickOutPassengers changes whether an aircraft drops its
                // passenger before firing. Unset inherits the global default
                // true, so only a non-default global or an authored effective
                // value adds a tag.
                let kick_out_values: BTreeMap<String, _> = self
                    .weapon_entries()
                    .filter(|(_, weapon)| weapon.phobos_kick_out_passengers.is_some())
                    .map(|(id, weapon)| {
                        (id.to_ascii_uppercase(), weapon.phobos_kick_out_passengers)
                    })
                    .collect();
                if !self.general.aircraft_weapon_kick_out_passengers
                    || kick_out_values.values().any(|value| *value == Some(false))
                {
                    b"phobos-aircraft-weapon-kick-out-passengers-v1".hash(hasher);
                    self.general
                        .aircraft_weapon_kick_out_passengers
                        .hash(hasher);
                    kick_out_values.hash(hasher);
                }
            }
        }
        Self::by_upper_id(self.super_weapons.iter().map(|(id, super_weapon)| {
            (id, (&super_weapon.weapon_type, &super_weapon.aux_building))
        }))
        .hash(hasher);
        // Keep stock rules hashes unchanged. Extension payload references are
        // resolved state too: a layered clear/rebind must invalidate a save.
        let generic_warheads = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.generic_warhead.as_ref().map(|settings| (id, settings))),
        );
        if !generic_warheads.is_empty() {
            generic_warheads.hash(hasher);
        }
        let hunters = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.hunter_seeker.as_ref().map(|settings| (id, settings))),
        );
        if !hunters.is_empty() {
            b"ares-hunter-seeker-v1".hash(hasher);
            hunters.hash(hasher);
            if self.ares {
                self.ares_global_controls
                    .hunter_seeker_buildings()
                    .hash(hasher);
            }
        }
        // No extension tags means no extra hash input: preserve stock hashes.
        let building_requirements =
            Self::by_upper_id(self.super_weapons.iter().filter_map(|(id, sw)| {
                sw.building_requirements
                    .as_ref()
                    .map(|requirements| (id, requirements))
            }));
        if !building_requirements.is_empty() {
            "Ares.SuperWeaponBuildingRequirements".hash(hasher);
            building_requirements.hash(hasher);
        }
        let superweapon_money = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter(|(_, sw)| sw.money_amount != 0)
                .map(|(id, sw)| (id, (sw.money_amount, &sw.insufficient_funds_eva))),
        );
        if !superweapon_money.is_empty() {
            "Ares.SuperWeaponMoney".hash(hasher);
            superweapon_money.hash(hasher);
        }
        if self.ares {
            let default = crate::rules::superweapon_type::AresSuperWeaponPresentation::default();
            let presentation = Self::by_upper_id(
                self.super_weapons
                    .iter()
                    .filter(|(_, sw)| sw.presentation != default)
                    .map(|(id, sw)| (id, &sw.presentation)),
            );
            if !presentation.is_empty() {
                "Ares.SuperWeaponPresentation".hash(hasher);
                presentation.hash(hasher);
            }
        }
        let deliveries = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.unit_delivery.as_ref().map(|delivery| (id, delivery))),
        );
        if !deliveries.is_empty() {
            "Ares.UnitDelivery".hash(hasher);
            deliveries.hash(hasher);
        }
        Self::by_upper_id(self.weapon_entries().map(|(id, weapon)| {
            (
                id,
                (
                    &weapon.anim,
                    &weapon.occupant_anim,
                    &weapon.open_topped_anim,
                    &weapon.attached_particle_system,
                ),
            )
        }))
        .hash(hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(id, warhead)| (id, &warhead.debris_types)),
        )
        .hash(hasher);
        // Phobos warhead `Jumpjet*` overrides change a lifted target's flight
        // only while Phobos is on; absent or default values keep the earlier
        // digest.
        if self.phobos() {
            let jumpjet_overrides = Self::by_upper_id(
                self.warhead_entries()
                    .filter(|(_, warhead)| !warhead.jumpjet_override.is_empty())
                    .map(|(id, warhead)| (id, warhead.jumpjet_override)),
            );
            if !jumpjet_overrides.is_empty() {
                b"phobos-warhead-jumpjet-override-v1".hash(hasher);
                jumpjet_overrides.len().hash(hasher);
                for (id, overrides) in &jumpjet_overrides {
                    id.hash(hasher);
                    overrides.hash_state(hasher);
                }
            }
        }
        // Phobos Temporal and Psychedelic keys change the Temporal chain
        // helper damage kernel and Psychedelic timer combination only while
        // Phobos is on; absent or default values keep the earlier digest.
        if self.phobos() {
            let global_versus = self.combat_damage.temporal_apply_versus;
            let globals = (
                global_versus,
                self.combat_damage.temporal_apply_multiplier,
                self.combat_damage.psychedelic_stacking_mode,
            );
            let globals_active = globals
                != (
                    false,
                    false,
                    crate::rules::phobos_psychedelic::PsychedelicStackingMode::Override,
                );
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let temporal_versus = warhead.temporal_apply_versus();
                let temporal_multiplier = warhead.temporal_apply_multiplier();
                let stacking_mode = warhead
                    .psychedelic
                    .then(|| warhead.psychedelic_stacking_mode())
                    .flatten();
                let deployed_bits = warhead.phobos_damage_deployed().to_bits();
                let effective_versus = temporal_versus.unwrap_or(global_versus);
                (temporal_versus.is_some()
                    || temporal_multiplier.is_some()
                    || stacking_mode.is_some()
                    || (effective_versus && deployed_bits != 1.0_f64.to_bits()))
                .then_some((
                    id,
                    (
                        temporal_versus,
                        temporal_multiplier,
                        stacking_mode,
                        deployed_bits,
                    ),
                ))
            }));
            if globals_active || !warheads.is_empty() {
                b"phobos-temporal-psychedelic-v1".hash(hasher);
                globals.hash(hasher);
                warheads.hash(hasher);
            }
        }
        for particle in &self.particle_types {
            (&particle.name, &particle.warhead).hash(hasher);
        }
        // Phobos particle keys change Fire aim/spawn cadence and Gas drift.
        // A defaulted or absent key leaves the earlier digest unchanged.
        if self.phobos {
            let rotation: BTreeSet<&str> = self
                .particle_system_types
                .iter()
                .filter(|system| !system.adjust_target_coords_on_rotation)
                .map(|system| system.name.as_str())
                .collect();
            let gas: BTreeSet<(&str, i32)> = self
                .particle_types
                .iter()
                .filter(|particle| particle.gas_max_drift_speed != 2)
                .map(|particle| (particle.name.as_str(), particle.gas_max_drift_speed))
                .collect();
            if !rotation.is_empty() || !gas.is_empty() {
                b"phobos-particle-settings-v1".hash(hasher);
                rotation.hash(hasher);
                gas.hash(hasher);
            }
        }
    }
}
