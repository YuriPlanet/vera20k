//! `RuleSet::simulation_config_hash`: the compatibility identity of the
//! loaded rules and the ART inputs bound to them.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::rules::object_type::ObjectCategory;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::util::native_x87::NativeF64Bits;

use super::{RuleSet, default_fog_rate, default_shroud_rate};

impl RuleSet {
    /// Compatibility identity for processed rules plus the resolved animation,
    /// effect-frame, terrain-spawner frame, smudge-selection, projectile
    /// launch and TechnoType `CanBeHidden=` and `Palette=` ART inputs bound to
    /// this ruleset.
    /// Other asset-derived simulation inputs are added by later ownership
    /// slices and are not claimed by this hash yet. Replays and saves compare
    /// it across platforms, so it folds with the portable
    /// [`StateHasher`](crate::util::state_hasher::StateHasher).
    pub fn simulation_config_hash(&self) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        // v34: Country starting-veterancy; optional extensions add domains below.
        b"rules-simulation-config-v34".hash(&mut hasher);
        self.source_ini_hash.hash(&mut hasher);
        // A previous scenario's list survives RulesClass's Type reset even
        // when the incoming source text omits AIHateDelays.
        if !self.general.ai_hate_delays.is_empty() {
            b"ai-hate-delays-v1".hash(&mut hasher);
            self.general.ai_hate_delays.hash(&mut hasher);
        }
        // Ares games already hash this retained flag with their building globals.
        if !self.ares && self.toggle_power_allowed() {
            b"manual-building-power-toggle-v1".hash(&mut hasher);
        }
        // Identical current text can inherit different CombatDamage values.
        b"drain-money-controls-v1".hash(&mut hasher);
        self.general.drain_money_frame_delay.hash(&mut hasher);
        self.general.drain_money_amount.hash(&mut hasher);
        // The separately saved global89EA40 table can differ for identical
        // current INI text after earlier Process passes or a load.
        self.terrain_rules.hash(&mut hasher);
        // ReadAudioVisual669A60/669A99/669FC3 can retain different fixed
        // sound references for identical current INI text after a reset/load.
        b"global-sound-references-v1".hash(&mut hasher);
        self.general.bomb_ticking_sound.hash(&mut hasher);
        self.general.bomb_attach_sound.hash(&mut hasher);
        self.general.psychic_reveal_activate_sound.hash(&mut hasher);
        [
            &self.general.gui_build_sound,
            &self.general.gui_tab_sound,
            &self.general.building_slam,
        ]
        .hash(&mut hasher);
        b"mind-control-sound-references-v1".hash(&mut hasher);
        (
            &self.mind_control.mind_control_sound,
            &self.mind_control.mind_cleared_sound,
            &self.mind_control.overload_sound,
        )
            .hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.mind_cleared_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"infantry-sequence-bank-v1".hash(&mut hasher);
        Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            object
                .infantry_sequence_bank()
                .map(|bank| (&object.id, bank))
        }))
        .hash(&mut hasher);

        b"powerups-v1".hash(&mut hasher);
        self.powerups.hash(&mut hasher);
        // ReadINI71551E..715720 can retain different weights for identical
        // current text. Include the projected bits and process-resident defaults.
        b"threat-coefficients-v1".hash(&mut hasher);
        self.general.threat_coefficient_defaults.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.threat_coefficients(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"attack-cursor-disguise-v1".hash(&mut hasher);
        self.general.attack_cursor_on_disguise.hash(&mut hasher);
        b"allow-shrouded-subterannean-moves-v1".hash(&mut hasher);
        self.general
            .allow_shrouded_subterannean_moves
            .hash(&mut hasher);
        // InfantryTypeRead52455F retains this byte across missing/invalid
        // reads; equal current source text may therefore evacuate differently.
        let mut civilian_types: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Infantry && object.civilian)
            .map(|object| object.id.to_ascii_uppercase())
            .collect();
        if !civilian_types.is_empty() {
            civilian_types.sort_unstable();
            b"infantry-civilian-v1".hash(&mut hasher);
            civilian_types.hash(&mut hasher);
        }
        let mut doggie_types: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| object.doggie)
            .map(|object| object.id.to_ascii_uppercase())
            .collect();
        if !doggie_types.is_empty() {
            doggie_types.sort_unstable();
            b"infantry-doggie-v1".hash(&mut hasher);
            doggie_types.hash(&mut hasher);
        }
        // InfantryType ReadINI5245B8..5245F5 retains both theft bytes across
        // invalid later reads. Flattened text alone cannot identify that state.
        let mut theft_flags: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| {
                object.category == ObjectCategory::Infantry
                    && (object.thief || object.vehicle_thief)
            })
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    object.thief,
                    object.vehicle_thief,
                )
            })
            .collect();
        if !theft_flags.is_empty() {
            theft_flags.sort_unstable();
            b"infantry-theft-flags-v1".hash(&mut hasher);
            theft_flags.hash(&mut hasher);
        }
        // OverlayRead5FE8BE / InitTheater5FE620 retain typed history that a
        // flattened Image key cannot recover; saved resource plans matter too.
        self.overlay_registry.hash_configuration(&mut hasher);
        // ObjectTypeRead5F93D5 can retain a different Voc ID for identical
        // current text. Keep concrete type identities distinct in the hash.
        b"object-crush-sounds-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.crush_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Fixed ART foundation state is not covered by the layered RULES
        // source hash. Include retained declared/list/outline geometry, also
        // when a later rules pass no longer authors the original custom key.
        b"building-foundation-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), &object.foundation))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // ReadOwners4750D0 retains an explicit zero RequiredHouses mask
        // through later absent/empty reads. Current-pass source text does
        // not encode this history; keep ordinary stock hashes unchanged.
        let mut empty_required_houses: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| {
                object.required_houses.is_empty() && object.required_houses_mask(self) == 0
            })
            .map(|object| (object.category, object.id.to_ascii_uppercase()))
            .collect();
        if !empty_required_houses.is_empty() {
            empty_required_houses.sort_unstable();
            b"required-houses-explicit-empty-v1".hash(&mut hasher);
            empty_required_houses.hash(&mut hasher);
        }
        // Bullet46BEE0 retains this byte even when a later raw value is
        // invalid. Equal flattened INIs can therefore have different flight
        // damage. Preserve the previous hash domain for all-false stock rules.
        let mut degenerating_projectiles: Vec<_> = self
            .projectiles_iter()
            .filter(|projectile| projectile.degenerates)
            .map(|projectile| projectile.id.to_ascii_uppercase())
            .collect();
        if !degenerating_projectiles.is_empty() {
            degenerating_projectiles.sort();
            b"projectile-degenerates-v1".hash(&mut hasher);
            degenerating_projectiles.hash(&mut hasher);
        }
        // Per-pass gates and overlapping writes can retain different tables
        // for identical current sources.
        b"gattling-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (object.is_gattling, object.gattling_stages),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"country-parent-v1".hash(&mut hasher);
        // The native parent lookup scans registration order and checks Name
        // aliases as well as IDs. These retained inputs can differ after an
        // identical later pass, even when source_ini_hash is the same.
        self.country_ids
            .iter()
            .map(|id| {
                let country = &self.countries[id];
                (id, &country.name, &country.parent_country)
            })
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        b"country-starting-veterancy-v1".hash(&mut hasher);
        Self::by_upper_id(
            self.countries
                .iter()
                .map(|(id, country)| (id, &country.veteran_types)),
        )
        .hash(&mut hasher);
        // Peers must list the same lobby colours and draw a priority alike.
        b"skirmish-colors-v1".hash(&mut hasher);
        self.skirmish_color_mode.hash(&mut hasher);
        // Which plant a computer house splices is simulation state.
        if self.ares {
            b"ares-country-powerplants-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.power_plants)),
            )
            .hash(&mut hasher);
        }
        // Which units a country's paradrop sends is simulation state, so the
        // Ares country overrides enter the state hash alongside it.
        if self.ares {
            b"ares-country-paradrop-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.paradrop)),
            )
            .hash(&mut hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-super-availability-v1".hash(&mut hasher);
            self.phobos_super_weapon_metadata.hash(&mut hasher);
        }
        if self.phobos {
            self.parallel_ai_queues.hash_into(&mut hasher);
        }
        if self.ares {
            b"ares-side-defaults-v1".hash(&mut hasher);
            b"ares-super-availability-v1".hash(&mut hasher);
            self.ares_super_weapon_metadata.hash(&mut hasher);
            b"ares-weapon-ammo-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.weapon_entries()
                    .map(|(id, weapon)| (id, weapon.ammo_cost())),
            )
            .hash(&mut hasher);
            self.object_list
                .iter()
                .filter(|object| !object.additional_super_weapons().is_empty())
                .map(|object| (&object.id, object.additional_super_weapons()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
            self.side_ids.hash(&mut hasher);
            self.side_extensions.hash(&mut hasher);
        } else if !self.ares_super_weapon_metadata.is_empty() {
            b"builtin-superweapon-types-v1".hash(&mut hasher);
            self.ares_super_weapon_metadata.hash(&mut hasher);
            self.side_ids.hash(&mut hasher);
            self.side_extensions.hash(&mut hasher);
            self.hash_superweapon_techno_state(&mut hasher);
            if self
                .super_weapons
                .values()
                .any(|sw| sw.kind == SuperWeaponKind::DropPod)
            {
                self.ares_drop_pod().hash(&mut hasher);
            }
            if self
                .super_weapons
                .values()
                .any(|sw| sw.kind == SuperWeaponKind::LightningStorm && sw.uses_ares_handler(self))
            {
                Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                    let rod = object.building_type_ext();
                    rod.lightning_rod
                        .then_some((&object.id, rod.lightning_rod_modifier))
                }))
                .hash(&mut hasher);
            }
            for object in &self.object_list {
                if !object.additional_super_weapons().is_empty() {
                    object.id.hash(&mut hasher);
                    object.additional_super_weapons().hash(&mut hasher);
                }
            }
        }
        if !self.ares {
            let tunnel_entrances =
                Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                    let index = object.building_type_ext().tunnel?;
                    let capacity = self.ares_building_globals().tunnel_max_cap(index)?;
                    Some((&object.id, (index, capacity, object.size_limit.to_bits())))
                }));
            if !tunnel_entrances.is_empty() {
                b"builtin-building-tunnels-v1".hash(&mut hasher);
                tunnel_entrances.hash(&mut hasher);
            }
        }
        if !self.ares && self.has_builtin_firestorm() {
            b"builtin-firestorm-wall-v1".hash(&mut hasher);
            self.ares_firestorm_globals().hash(&mut hasher);
            for object in &self.object_list {
                if object.ares_firestorm_wall() || object.ignores_firestorm {
                    (
                        object.category,
                        &object.id,
                        object.ares_firestorm_wall(),
                        object.ignores_firestorm,
                    )
                        .hash(&mut hasher);
                }
            }
            Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                projectile
                    .bullet_type_ext
                    .ignores_firestorm
                    .then_some((id, true))
            }))
            .hash(&mut hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-sidebar-gdi-positions-v1".hash(&mut hasher);
            self.side_gdi_positions.hash(&mut hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-radiation-types-v1".hash(&mut hasher);
            self.radiation.radiation_types.hash(&mut hasher);
            // Bound weapon `RadType=` names, by weapon ID: the map's
            // iteration order differs between targets.
            let mut rad_types: Vec<_> = self
                .weapon_entries()
                .map(|(id, weapon)| (id, &weapon.rad_type))
                .collect();
            rad_types.sort_unstable_by_key(|&(id, _)| id);
            rad_types.hash(&mut hasher);
            b"phobos-shield-types-v1".hash(&mut hasher);
            self.shield_types.hash(&mut hasher);
            self.shield_globals.apply_armor_mult.hash(&mut hasher);
            self.shield_globals
                .condition_yellow
                .to_bits()
                .hash(&mut hasher);
            self.shield_globals
                .condition_red
                .to_bits()
                .hash(&mut hasher);
            self.shield_globals.pips.hash(&mut hasher);
            self.shield_globals.pips_building.hash(&mut hasher);
            self.shield_globals.pips_background.hash(&mut hasher);
            self.shield_globals.pips_building_empty.hash(&mut hasher);
            // Bound techno `ShieldType=` names, in registry order.
            self.object_list
                .iter()
                .map(|object| (&object.id, object.shield_type()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
            b"phobos-digital-display-v1".hash(&mut hasher);
            self.digital_display_types.hash(&mut hasher);
            self.digital_display_globals.hash(&mut hasher);
            b"phobos-placement-preview-v1".hash(&mut hasher);
            self.placement_preview_globals.hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        &object.id,
                        object.digital_display_types(),
                        object.digital_display_disable(),
                        object.digital_display_health_fake_at_disguise(),
                        object.placement_preview(),
                        object.placement_preview_shape(),
                        object.placement_preview_shape_frame(),
                        object.placement_preview_offset(),
                        object.placement_preview_remap(),
                        object.placement_preview_palette(),
                        object.placement_preview_translucency(),
                    )
                })
                .collect::<Vec<_>>()
                .hash(&mut hasher);
        }
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object.building_upgrade()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // The process registry is admitted only when its retained capability
        // matches this binary. Include that immutable build identity even if
        // the selected INIs contain no extension keys. The `false` held the
        // retired `ares` build feature and keeps a released game's hash.
        b"rules-build-compatibility-v1".hash(&mut hasher);
        false.hash(&mut hasher);
        // The manual self-guard action also consumes this retained type bit
        // after a later Rules pass that omits the key.
        let no_self_guard_area = self.object_list.iter()
            .filter(|object| object.category == ObjectCategory::Infantry && object.no_self_guard_area())
            .map(|object| object.id.to_ascii_uppercase())
            .collect::<std::collections::BTreeSet<_>>();
        if !no_self_guard_area.is_empty() {
            b"infantry-self-guard-input-v1".hash(&mut hasher);
            no_self_guard_area.hash(&mut hasher);
        }
        // The game's Ares switch: two peers or a replay with the same layers
        // but another `ares.mix` answer play different games. Folded only
        // when Ares plays, so a stock game's hash stays as it was.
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
            b"ares-secondary-turn-rate-v1".hash(&mut hasher);
            turn_overrides.hash(&mut hasher);
        }
        let conversions = self
            .object_list
            .iter()
            .filter_map(|object| {
                use crate::rules::ares_veterancy::PromotedRank::{Elite, Veteran};

                let targets = (
                    object.techno_combat().convert_deploy(),
                    object.surface_conversion(true),
                    object.surface_conversion(false),
                    object.script_conversion(),
                );
                let veterancy = object.ares_veterancy();
                let promotion = [Veteran, Elite].map(|rank| {
                    veterancy
                        .promote_type(rank)
                        .map(|target| (target, veterancy.promote_experience(rank)))
                });
                (targets != (None, None, None, None) || promotion != [None, None]).then(|| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (targets, promotion),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        if !conversions.is_empty() {
            b"techno-type-conversion-v1".hash(&mut hasher);
            conversions.hash(&mut hasher);
        }
        if self.ares {
            b"ares-plays-v1".hash(&mut hasher);
        } else {
            // ART already enters the multiplayer file agreement. The
            // replay/snapshot hash also needs non-default built-in docks
            // in games where BuildingTypeExt is not hashed below.
            let defaults = crate::rules::ares_building_type::BuildingTypeExtRules::default();
            let docks = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let ext = object.building_type_ext();
                let settings = (ext.dock_unload_cell, ext.dock_unload_direction());
                (settings != (defaults.dock_unload_cell, defaults.dock_unload_direction()))
                    .then_some((&object.id, settings))
            }));
            if !docks.is_empty() {
                b"dock-unload-art-v1".hash(&mut hasher);
                docks.hash(&mut hasher);
            }
            let rubble = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let ext = object.building_type_ext();
                (ext.rubble_destroyed.applies() || ext.rubble_intact.applies()).then_some((
                    &object.id,
                    (
                        &ext.rubble_destroyed,
                        &ext.rubble_intact,
                        ext.engineer_repairable,
                    ),
                ))
            }));
            if !rubble.is_empty() {
                b"building-rubble-switches-v1".hash(&mut hasher);
                rubble.hash(&mut hasher);
            }
            let trenches = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let kind = object.building_type_ext().is_trench.as_deref()?;
                Some((&object.id, kind))
            }));
            if !trenches.is_empty() {
                b"builtin-trench-kind-v1".hash(&mut hasher);
                trenches.hash(&mut hasher);
            }
            // Earlier Rules passes may retain these controls even when the
            // current source stack leaves the flags absent or invalid.
            let controls = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let movement = object.techno_combat().movement();
                    let flags = (
                        object.no_manual_fire(),
                        movement.no_manual_enter(),
                        movement.no_manual_unload(),
                    );
                    (flags != (false, false, false))
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), flags))
                })
                .collect::<BTreeMap<_, _>>();
            if !controls.is_empty() {
                b"manual-techno-controls-v1".hash(&mut hasher);
                controls.hash(&mut hasher);
            }
            let psionics = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let tiers = object
                        .promotion_abilities()
                        .map(|abilities| abilities.psionics_immunity_tiers())
                        .unwrap_or_default();
                    let override_value =
                        object.techno_combat().combat().berserk_immunity_override();
                    (tiers != (false, false) || override_value.is_some()).then(|| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (tiers, override_value),
                        )
                    })
                })
                .collect::<BTreeMap<_, _>>();
            if !psionics.is_empty() {
                b"psionics-rank-immunity-v1".hash(&mut hasher);
                psionics.hash(&mut hasher);
            }
        }
        if !self.ares_form() && self.builtin_tiberium_storage {
            b"builtin-tiberium-storage-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .filter_map(|object| {
                    let storage = object.techno_combat().tiberium();
                    let settings = (storage.refinery_use_storage(), storage.tiberium_spill());
                    (settings != (false, false)).then(|| (object.id.to_ascii_uppercase(), settings))
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
        }
        if self.uses_keep_alive_events && !self.ares {
            b"builtin-keep-alive-events-v1".hash(&mut hasher);
            self.hash_keep_alive_types(&mut hasher);
        }
        let infiltration = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            let infiltration = object.infiltration_rules();
            infiltration.custom.then_some((&object.id, infiltration))
        }));
        if !infiltration.is_empty() {
            b"custom-building-infiltration-v1".hash(&mut hasher);
            infiltration.hash(&mut hasher);
        }
        if self.ares {
            b"ares-global-controls-v1".hash(&mut hasher);
            self.ares_global_controls.hash(&mut hasher);
            b"ares-factory-owners-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.factory_owners_hash_state(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            // A previous Process can retain this manual-action policy even
            // when the current source stack contains only invalid tokens.
            b"ares-no-manual-fire-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.no_manual_fire(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            // ObjectType IgnoresFirestorm=, which only the Ares firestorm
            // walls read; folded only once a type sets it.
            let ignores_firestorm = self
                .object_list
                .iter()
                .filter(|object| object.ignores_firestorm)
                .map(|object| (object.category, object.id.to_ascii_uppercase()))
                .collect::<std::collections::BTreeSet<_>>();
            if !ignores_firestorm.is_empty() {
                b"ares-ignores-firestorm-v1".hash(&mut hasher);
                ignores_firestorm.hash(&mut hasher);
            }
            b"ares-keep-alive-v1".hash(&mut hasher);
            self.hash_superweapon_techno_state(&mut hasher);
            self.hash_keep_alive_types(&mut hasher);
        }
        // Equal flattened INIs may have different retained group lists.
        self.ares_prerequisites.hash(&mut hasher);
        b"retained-armor-bindings-and-ares-versus-v1".hash(&mut hasher);
        self.ares_armors.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.armor_id(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        Self::by_upper_id(
            self.terrain_object_types
                .iter()
                .map(|(name, terrain)| (name, terrain.armor_id())),
        )
        .hash(&mut hasher);
        #[cfg(feature = "phobos")]
        {
            // TerrainTypeExt::LoadFromINI retains these across Process calls.
            // They change spawner placement, particle births and RNG draws.
            b"phobos-retained-ore-spawners-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.terrain_object_types
                    .iter()
                    .map(|(name, terrain)| (name, &terrain.spawns_tiberium_ext)),
            )
            .hash(&mut hasher);
        }
        // TerrainTypeReadINI71DEA0 retains post-read writes and ReadInt
        // defaults across Process calls. Equal current text can admit
        // different Strength, Logic members, targets or occupation, so identify
        // the effective fields as well as the current source layers.
        b"terrain-strength-logic-targeting-occupation-and-foundation-v6".hash(&mut hasher);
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
        .hash(&mut hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(name, warhead)| (name, warhead.ares_verses_hash_state())),
        )
        .hash(&mut hasher);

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
                b"ares-bounty-rules-v1".hash(&mut hasher);
                bounty.hash(&mut hasher);
            }
        }
        // Retained grinder and victim rules drive the built-in reverse-engineering events.
        let reverse_engineering = self
            .object_list
            .iter()
            .filter_map(|object| {
                let (reversible, as_type) = object.techno_combat().reverse_engineering();
                let grinder = object.building_type_ext().reverse_engineers_victims();
                (grinder || !reversible || as_type.is_some()).then(|| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (grinder, reversible, as_type),
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        if !reverse_engineering.is_empty() {
            b"reverse-engineering-rules-v1".hash(&mut hasher);
            reverse_engineering.hash(&mut hasher);
        }
        // Script67 uses TypeExt driver fields in either rules mode. Hash the
        // retained values even if the merged INI contains an invalid override.
        let drivers = self
            .object_list
            .iter()
            .filter(|object| {
                object.driver_rules() != &crate::rules::ares_driver::DriverTypeRules::default()
                    || (self.ares
                        && (object.vehicle_thief_sound(false).is_some()
                            || object.vehicle_thief_sound(true).is_some()))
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
            b"ares-driver-rules-v1".hash(&mut hasher);
            drivers.hash(&mut hasher);
        }
        if !self.ares {
            let protected_drivers = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let tiers = object.promotion_abilities()?.driver_protection_tiers();
                    (tiers != (false, false))
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), tiers))
                })
                .collect::<BTreeMap<_, _>>();
            if !protected_drivers.is_empty() {
                b"driver-rank-protection-v1".hash(&mut hasher);
                protected_drivers.hash(&mut hasher);
            }
        }
        if !self.ares {
            let weapon_costs =
                Self::by_upper_id(self.weapon_entries().filter_map(|(id, weapon)| {
                    let cost = weapon.ammo_cost();
                    (cost != 1).then_some((id, cost))
                }));
            if !weapon_costs.is_empty() {
                b"builtin-weapon-ammo-v1".hash(&mut hasher);
                weapon_costs.hash(&mut hasher);
            }
            let ammo_rules = self
                .object_list
                .iter()
                .filter(|object| object.ammo >= 0)
                .filter_map(|object| {
                    let ammo = object.techno_combat().ammo();
                    let rule = (ammo.no_ammo_weapon_rule(), ammo.reload_amount_override());
                    (rule != (None, None))
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), rule))
                })
                .collect::<BTreeMap<_, _>>();
            if !ammo_rules.is_empty() {
                b"builtin-techno-ammo-v1".hash(&mut hasher);
                ammo_rules.hash(&mut hasher);
            }
        }
        if !self.ares {
            // An earlier Process pass can retain these aircraft-specific
            // values when the current source leaves them out.
            let aircraft_death = self
                .object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .filter_map(|object| {
                    let crew = object.crew_rules();
                    let crew = crew.has_aircraft_survivor_overrides().then_some(crew);
                    let refuse_crash = object.aircraft_crashable_override() == Some(false);
                    let skip_spin = !object.techno_combat().movement().crash_spin();
                    (crew.is_some() || refuse_crash || skip_spin)
                        .then(|| (object.id.to_ascii_uppercase(), (crew, refuse_crash, skip_spin)))
                })
                .collect::<BTreeMap<_, _>>();
            if !aircraft_death.is_empty() {
                b"builtin-aircraft-death-v1".hash(&mut hasher);
                aircraft_death.hash(&mut hasher);
            }
        }
        if self.ares {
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
                b"ares-aircraft-crashable-v1".hash(&mut hasher);
                aircraft_crash_overrides.hash(&mut hasher);
            }
        }
        let abductors = self
            .weapons_iter()
            .filter(|weapon| weapon.ares_abductor.abductor)
            .map(|weapon| (weapon.id.to_ascii_uppercase(), &weapon.ares_abductor))
            .collect::<BTreeMap<_, _>>();
        if !abductors.is_empty() {
            b"abductor-weapon-rules-v1".hash(&mut hasher);
            abductors.hash(&mut hasher);
        }
        // TechnoClass::IronCurtain (hook 0x70E2B0) uses the corresponding
        // authored modifier for either protection kind.
        let curtain_modifiers = self
            .object_list
            .iter()
            .filter_map(|object| {
                let modifiers = object.ares_curtain_modifiers();
                (modifiers != [NativeF64Bits::ONE; 2])
                    .then(|| ((object.category, object.id.to_ascii_uppercase()), modifiers))
            })
            .collect::<BTreeMap<_, _>>();
        if !curtain_modifiers.is_empty() {
            b"ares-curtain-modifiers-v1".hash(&mut hasher);
            curtain_modifiers.hash(&mut hasher);
        }
        if self.ares {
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
                b"ares-cloak-power-rules-v1".hash(&mut hasher);
                cloak_power.hash(&mut hasher);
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
                b"ares-production-rules-v1".hash(&mut hasher);
                production.hash(&mut hasher);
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
                b"ares-veterancy-rules-v1".hash(&mut hasher);
                veterancy.hash(&mut hasher);
                self.ares_veterancy().hash(&mut hasher);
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
                b"ares-building-type-ext-rules-v1".hash(&mut hasher);
                building_type_ext.hash(&mut hasher);
                building_globals.hash(&mut hasher);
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
                b"ares-survivor-rules-v1".hash(&mut hasher);
                crews.hash(&mut hasher);
            }
            b"ares-emp-rules-v1".hash(&mut hasher);
            self.emp_sparkles.hash(&mut hasher);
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
                .hash(&mut hasher);
            Self::by_upper_id(
                self.warhead_entries()
                    .map(|(name, wh)| (name, wh.ares_rules())),
            )
            .hash(&mut hasher);
        }
        if self.builtin_attach_effects {
            b"builtin-temporal-attach-effects-v1".hash(&mut hasher);
        }
        if !self.ares && self.builtin_attach_effects {
            self.object_list
                .iter()
                .filter_map(|object| {
                    let settings = object
                        .self_attach_effect()
                        .filter(|s| s.is_enabled(false))?;
                    Some(((object.category, object.id.to_ascii_uppercase()), settings))
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                let ext = wh.ares_rules()?;
                ext.attach_effect().is_enabled(false).then_some((name, ext))
            }))
            .hash(&mut hasher);
        }
        if !self.ares && self.builtin_emp {
            b"builtin-emp-v2".hash(&mut hasher);
            Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                let settings = wh.ares_rules().filter(|ext| ext.duration() != 0)?;
                Some((name, settings))
            }))
            .hash(&mut hasher);
            self.emp_sparkles.hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (object.emp_rules(), object.promotion_abilities()),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
        }
        let builtin_nuke_impact =
            Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                wh.builtin_nuke_impact_settings()
                    .map(|settings| (name, settings))
            }));
        if !builtin_nuke_impact.is_empty() {
            b"builtin-nuclear-impact-v1".hash(&mut hasher);
            builtin_nuke_impact.hash(&mut hasher);
        }

        // UnitType747734 retains CarriesCrate across later absent/invalid
        // keys; equal current source text can still mean different cargo.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Vehicle)
            .map(|object| (object.id.to_ascii_uppercase(), object.carries_crate()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Global construction order changes which category106 mutates when
        // IDs coincide. Current TechLevels can also differ after retained
        // default reads even when the compatibility INI is identical.
        b"native-techno-type-order-and-tech-level-v1".hash(&mut hasher);
        self.native_techno_type_order.hash(&mut hasher);
        for (category, id, handle) in &self.native_techno_type_order {
            (category, id).hash(&mut hasher);
            handle
                .map(|handle| self.object_by_handle(handle).tech_level)
                .hash(&mut hasher);
        }
        // A continued Rules process can retain a different BuildingType+EBC
        // for the same current source stack. Hash the effective projection.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object.target_coord_offset()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Process-resident Gravity and Weapon postpass results can differ for
        // identical current source stacks because earlier passes retained them.
        self.general.gravity.hash(&mut hasher);
        self.general.tree_strength.hash(&mut hasher);
        self.general.infantry_repair_step.hash(&mut hasher);
        self.general.unit_repair_rate.to_bits().hash(&mut hasher);
        self.general.charge_to_drain_ratio.hash(&mut hasher);
        self.general
            .infantry_repair_rate
            .to_bits()
            .hash(&mut hasher);
        self.general.wind_direction.hash(&mut hasher);
        self.general.parachute_max_fall_rate.hash(&mut hasher);
        self.general.no_parachute_max_fall_rate.hash(&mut hasher);
        self.general.detail.hash(&mut hasher);
        [
            self.general.extra_unit_light,
            self.general.extra_infantry_light,
            self.general.extra_aircraft_light,
        ]
        .hash(&mut hasher);
        self.general.ambient_change_rate_nonzero.hash(&mut hasher);
        self.general
            .ambient_change_interval_frames
            .hash(&mut hasher);
        self.general.ambient_change_step.hash(&mut hasher);
        self.general.prism_support.hash(&mut hasher);
        if self.prism_forwarding_enabled() {
            if !self.ares {
                b"prism-forwarding-v1".hash(&mut hasher);
            }
            let mut support_weapons = Vec::new();
            for object in self
                .object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
            {
                let prism = object.building_type_ext().prism_forwarding();
                // The Ares domain already folds the type extension.
                if !self.ares && (prism.authored() || prism.can_attack() || prism.can_forward()) {
                    object.id.hash(&mut hasher);
                    prism.hash(&mut hasher);
                }
                if !prism.can_forward() {
                    continue;
                }
                for elite in [false, true] {
                    let weapon = usize::try_from(prism.support_weapon_index(elite))
                        .ok()
                        .and_then(|slot| object.weapon_at(slot))
                        .and_then(|id| self.weapon(id));
                    if let Some(weapon) = weapon {
                        // P1 0x10016D10..0x10016DAC: a bolt can draw Main RNG
                        // and create a live system; Report draws Scenario RNG.
                        // All modes take the retained weapon ROF for cooldown.
                        support_weapons.push((
                            &object.id,
                            elite,
                            &weapon.id,
                            weapon.rof,
                            &weapon.report,
                            weapon.is_electric_bolt,
                            weapon
                                .is_electric_bolt
                                .then_some(&weapon.ares_visuals.bolt_particle_system),
                        ));
                    }
                }
            }
            if !support_weapons.is_empty() {
                b"prism-support-weapons-v1".hash(&mut hasher);
                support_weapons.hash(&mut hasher);
            }
        }
        if let Some(width) = self.cloak_generator_mask_width() {
            b"building-cloak-field-config-v1".hash(&mut hasher);
            width.hash(&mut hasher);
            Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                (object.category == ObjectCategory::Building && object.cloak_generator)
                    .then_some((&object.id, object.cloak_radius_in_cells))
            })).hash(&mut hasher);
            self.ares_cloak_power().cloak_height(self.general.hover_height).hash(&mut hasher);
        }
        // These current-default inputs survive a process registry handoff.
        self.general.ion_cannon_damage.hash(&mut hasher);
        self.general.spotlight.hash(&mut hasher);
        let extensions: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| {
                (self.ares || object.category != ObjectCategory::Building)
                    && (object.has_spotlight || object.spotlight_rules() != Default::default())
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
            b"ares-spotlight-type-v1".hash(&mut hasher);
            extensions.hash(&mut hasher);
        }
        self.object_list
            .iter()
            .filter(|o| o.category == ObjectCategory::Building)
            .map(|o| (&o.id, o.has_spotlight))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        self.general.ion_blast_anim.hash(&mut hasher);
        self.general.ion_beam_anim.hash(&mut hasher);
        self.bridge_warheads.ion_cannon_name.hash(&mut hasher);
        // Earlier Rules passes retain these signed divisors even when the
        // current source stack omits them; sale crew and its RNG consumers
        // must not be presented as the same effective configuration.
        self.general.allied_survivor_divisor.hash(&mut hasher);
        self.general.soviet_survivor_divisor.hash(&mut hasher);
        self.general.third_survivor_divisor.hash(&mut hasher);
        self.general.maximum_cheer_rate.hash(&mut hasher);
        self.general.comp_easy_bonus.hash(&mut hasher);
        self.general.patrol_scan_minutes.hash(&mut hasher);
        if self.general.shroud_grow || self.general.shroud_rate != default_shroud_rate() {
            b"shroud-growth-controls-v1".hash(&mut hasher);
            self.general.shroud_grow.hash(&mut hasher);
            self.general.shroud_rate.hash(&mut hasher);
        }
        if self.general.fog_rate != default_fog_rate() {
            b"fog-regrowth-rate-v1".hash(&mut hasher);
            self.general.fog_rate.hash(&mut hasher);
        }
        // Earlier Process passes can retain these despite identical current text.
        if self.general.drop_zone_anim.is_some() || self.general.drop_zone_radius != 1024 {
            b"drop-zone-controls-v1".hash(&mut hasher);
            self.general.drop_zone_anim.hash(&mut hasher);
            self.general.drop_zone_radius.hash(&mut hasher);
        }
        // An earlier Process pass can retain Behind past an absent key.
        if self.general.behind.is_some() {
            b"behind-anim-v1".hash(&mut hasher);
            self.general.behind.hash(&mut hasher);
        }
        // CanBeHidden is read from ART (0x007121EB), outside the source INI
        // hash; it decides which objects construct the Behind anim.
        self.object_list
            .iter()
            .map(|o| (&o.id, o.can_be_hidden))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        // So is Palette= (0x0071582B); DestructionEffects gives a custom
        // palette type's DestroyAnim its scheme (0x00441D2F).
        self.object_list
            .iter()
            .filter(|o| o.custom_palette_name().is_some())
            .map(|o| (&o.id, o.custom_palette_name()))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        self.general.default_mirage_disguises.hash(&mut hasher);
        self.general.infantry_disguises.hash(&mut hasher);
        if self
            .general
            .secret_lab_choices
            .iter()
            .any(|list| !list.is_empty())
        {
            b"secret-production-choices-v1".hash(&mut hasher);
            self.general.secret_lab_choices.hash(&mut hasher);
        }
        for building in self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
        {
            if building.secret_lab() != &crate::rules::secret_lab::SecretLabRules::default() {
                b"secret-lab-type-v1".hash(&mut hasher);
                building.id.hash(&mut hasher);
                building.secret_lab().hash(&mut hasher);
            }
        }
        self.general.infantry_blink_disguise_time.hash(&mut hasher);
        let nominal_types = self
            .object_list
            .iter()
            .filter(|object| object.nominal())
            .map(|object| ((object.category, object.id.to_ascii_uppercase()), true))
            .collect::<BTreeMap<_, _>>();
        if !nominal_types.is_empty() {
            b"retained-type-nominal-v1".hash(&mut hasher);
            nominal_types.hash(&mut hasher);
        }
        // The native type reader retains these flags through missing keys
        // and later process passes. Equal current source text can therefore
        // yield different disguise admission, reveal and observer behavior.
        b"retained-type-disguise-v1".hash(&mut hasher);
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
            .hash(&mut hasher);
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
        b"aircraft-trailer-v1".hash(&mut hasher);
        Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .map(|object| (&object.id, object.aircraft_trailer())),
        )
        .hash(&mut hasher);
        b"retained-type-references-v3".hash(&mut hasher);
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
            .hash(&mut hasher);
        let death_anims = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            (!object.death_anims.is_empty()).then_some((&object.id, &object.death_anims))
        }));
        if !death_anims.is_empty() {
            b"infantry-type-death-anims".hash(&mut hasher);
            death_anims.hash(&mut hasher);
        }
        // Ares 3.0p1 0x1003FFEA retains a valid DeployDir across rejected
        // reads. Its effective Hover override can differ under equal
        // current source text.
        let hover_deploy_facing = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            if !object.uses_hover_deploy_facing() {
                return None;
            }
            object
                .techno_combat()
                .movement()
                .deploy_dir()
                .map(|dir| (&object.id, dir))
        }));
        if !hover_deploy_facing.is_empty() {
            b"hover-deploy-facing-v1".hash(&mut hasher);
            hover_deploy_facing.hash(&mut hasher);
        }
        Self::by_upper_id(
            self.projectile_entries()
                .map(|(id, projectile)| (id, &projectile.shrapnel_weapon)),
        )
        .hash(&mut hasher);
        let airburst_weapons =
            Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                projectile
                    .airburst_weapon
                    .as_ref()
                    .map(|weapon| (id, weapon))
            }));
        if !airburst_weapons.is_empty() {
            b"airburst-weapons-v1".hash(&mut hasher);
            airburst_weapons.hash(&mut hasher);
        }
        let attached_systems =
            Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                projectile.attached_system.map(|system| (id, system))
            }));
        if !attached_systems.is_empty() {
            b"projectile-attached-system-v1".hash(&mut hasher);
            attached_systems.hash(&mut hasher);
        }
        let manual_bombs = Self::by_upper_id(self.weapon_entries().filter_map(|(id, weapon)| {
            let settings = &weapon.ares_ivan_bomb;
            settings
                .has_manual_detonation_policy()
                .then_some((id, settings.manual_detonation_policy()))
        }));
        if !manual_bombs.is_empty() {
            b"ivan-manual-detonation-weapons-v1".hash(&mut hasher);
            manual_bombs.hash(&mut hasher);
        }
        // A later invalid raw token retains BulletType+294. Equal flattened
        // INIs can therefore differ in the child-fan and parent-cluster gates.
        let airburst_flags = self
            .projectile_entries()
            .filter(|(_, projectile)| projectile.airburst)
            .map(|(id, _)| id.to_ascii_uppercase())
            .collect::<std::collections::BTreeSet<_>>();
        if !airburst_flags.is_empty() {
            b"airburst-retained-flag-v1".hash(&mut hasher);
            airburst_flags.hash(&mut hasher);
        }
        // Fold the built-in split options when they differ from defaults.
        // The full Ares domain below already folds them.
        if !self.ares {
            let defaults = crate::rules::ares_bullet_type::BulletTypeExtRules::default()
                .airburst_options();
            let options = Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                let options = projectile.bullet_type_ext.airburst_options();
                (options != defaults).then_some((id, options))
            }));
            if !options.is_empty() {
                b"builtin-airburst-options-v1".hash(&mut hasher);
                options.hash(&mut hasher);
            }
        }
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
                b"ares-bullet-type-ext-v1".hash(&mut hasher);
                bullet_type_ext.hash(&mut hasher);
            }
        }
        // Phobos airburst/splits inputs. Defaults leave the stock hash
        // unchanged; any authored value must invalidate a save.
        #[cfg(feature = "phobos")]
        {
            let phobos_projectiles =
                Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                    let value = &projectile.phobos_airburst;
                    (value != &crate::rules::phobos_airburst::PhobosAirburstType::default()).then(
                        || {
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
                            );
                            (id, fields)
                        },
                    )
                }));
            if !phobos_projectiles.is_empty() {
                b"phobos-airburst-splits-v1".hash(&mut hasher);
                phobos_projectiles.hash(&mut hasher);
            }
            if self.phobos_airburst != Default::default() {
                b"phobos-airburst-globals-v1".hash(&mut hasher);
                self.phobos_airburst.hash(&mut hasher);
            }
            let can_target_houses = Self::by_upper_id(
                self.weapon_entries()
                    .filter(|(_, weapon)| {
                        weapon.can_target_houses()
                            != crate::rules::phobos_shields::AffectedHouse::ALL
                    })
                    .map(|(id, weapon)| (id, weapon.can_target_houses().bits())),
            );
            if !can_target_houses.is_empty() {
                b"phobos-weapon-can-target-houses-v1".hash(&mut hasher);
                can_target_houses.hash(&mut hasher);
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
                b"phobos-weapon-targeting-v1".hash(&mut hasher);
                weapon_targeting.len().hash(&mut hasher);
                for (id, targeting) in &weapon_targeting {
                    id.hash(&mut hasher);
                    targeting.hash_state(&mut hasher);
                }
            }
        }
        Self::by_upper_id(self.super_weapons.iter().map(|(id, super_weapon)| {
            (id, (&super_weapon.weapon_type, &super_weapon.aux_building))
        }))
        .hash(&mut hasher);
        // Keep stock rules hashes unchanged. Extension payload references are
        // resolved state too: a layered clear/rebind must invalidate a save.
        let generic_warheads = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.generic_warhead.as_ref().map(|settings| (id, settings))),
        );
        if !generic_warheads.is_empty() {
            generic_warheads.hash(&mut hasher);
            if !self.ares {
                let effects = generic_warheads
                    .iter()
                    .filter_map(|(id, settings)| {
                        Some((
                            id,
                            self.warhead(settings.warhead.as_deref()?)?.ares_rules()?,
                        ))
                    })
                    .collect::<Vec<_>>();
                if !effects.is_empty() {
                    b"builtin-generic-warhead-effects-v1".hash(&mut hasher);
                    effects.hash(&mut hasher);
                }
            }
        }
        let hunters = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.hunter_seeker.as_ref().map(|settings| (id, settings))),
        );
        if !hunters.is_empty() {
            b"ares-hunter-seeker-v1".hash(&mut hasher);
            hunters.hash(&mut hasher);
            self.ares_global_controls
                .hunter_seeker_buildings()
                .hash(&mut hasher);
            if !self.ares_form() {
                b"builtin-hunter-seeker-flight-v1".hash(&mut hasher);
                self.ares_general().hunter_seeker_speeds().hash(&mut hasher);
                self.object_list
                    .iter()
                    .filter(|object| object.hunter_seeker)
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.techno_combat().hunter_seeker_overrides(),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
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
            "Ares.SuperWeaponBuildingRequirements".hash(&mut hasher);
            building_requirements.hash(&mut hasher);
        }
        let superweapon_money = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter(|(_, sw)| sw.money_amount != 0)
                .map(|(id, sw)| (id, (sw.money_amount, &sw.insufficient_funds_eva))),
        );
        if !superweapon_money.is_empty() {
            "Ares.SuperWeaponMoney".hash(&mut hasher);
            superweapon_money.hash(&mut hasher);
        }
        let redirected_iron_curtain = |sw: &SuperWeaponType| {
            sw.kind == SuperWeaponKind::IronCurtain
                && sw.launch_kind(self) == SuperWeaponKind::Protect
        };
        if self.super_weapons.values().any(redirected_iron_curtain) {
            // Older scenario saves can contain Iron Curtain records without
            // Protect's retained defaults or settings. Reject the old digest
            // before running their newly selected handler.
            b"iron-curtain-protect-v1".hash(&mut hasher);
        }
        let builtin_handlers =
            Self::by_upper_id(self.super_weapons.iter().filter_map(|(id, sw)| {
                (!self.ares && sw.uses_ares_handler(self))
                    .then_some((id, sw.launch_kind(self).native_index()))
            }));
        if !builtin_handlers.is_empty() {
            b"builtin-superweapon-handlers-v1".hash(&mut hasher);
            builtin_handlers.hash(&mut hasher);
        }
        if !self.ares
            && self
                .super_weapons
                .values()
                .any(|sw| sw.kind == SuperWeaponKind::ChronoWarp && sw.uses_ares_handler(self))
        {
            b"builtin-chrono-landing-v1".hash(&mut hasher);
            self.ares_chrono_infantry_crush().hash(&mut hasher);
        }
        let default = crate::rules::superweapon_type::AresSuperWeaponPresentation::default();
        let presentation = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter(|(_, sw)| {
                    sw.presentation != default && (self.ares || sw.uses_ares_handler(self))
                })
                .map(|(id, sw)| (id, &sw.presentation)),
        );
        if !presentation.is_empty() {
            "Ares.SuperWeaponPresentation".hash(&mut hasher);
            presentation.hash(&mut hasher);
        }
        let deliveries = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.unit_delivery.as_ref().map(|delivery| (id, delivery))),
        );
        if !deliveries.is_empty() {
            "Ares.UnitDelivery".hash(&mut hasher);
            deliveries.hash(&mut hasher);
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
        .hash(&mut hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(id, warhead)| (id, &warhead.debris_types)),
        )
        .hash(&mut hasher);
        #[cfg(feature = "phobos")]
        {
            let jumpjet_overrides = Self::by_upper_id(
                self.warhead_entries()
                    .filter(|(_, warhead)| !warhead.jumpjet_override.is_empty())
                    .map(|(id, warhead)| (id, warhead.jumpjet_override)),
            );
            if !jumpjet_overrides.is_empty() {
                b"phobos-warhead-jumpjet-override-v1".hash(&mut hasher);
                jumpjet_overrides.len().hash(&mut hasher);
                for (id, overrides) in &jumpjet_overrides {
                    id.hash(&mut hasher);
                    overrides.hash_state(&mut hasher);
                }
            }
        }
        // Older full-Ares saves could hold either particle AI for a named
        // AlphaImage, depending on the local SHP. Mark only systems for which
        // that choice matters. Built-in bullet attachments already have their
        // own compatibility domain above.
        if self.ares {
            for system in &self.particle_system_types {
                if let Some(particle) = system.holds_what.map(|id| self.particle_type(id))
                    && !particle.alpha_image.is_empty()
                    && system.supports_ares_records(particle)
                {
                    b"ares-particle-alpha-image-ai-v1".hash(&mut hasher);
                    system.name.hash(&mut hasher);
                }
            }
        }
        let damage_particles = self.object_list.iter().filter_map(|object| {
            let settings = object.techno_combat().damage().builtin_particle_settings()?;
            Some(((object.category, object.id.to_ascii_uppercase()), settings))
        }).collect::<std::collections::BTreeMap<_, _>>();
        if !damage_particles.is_empty() {
            b"damage-particle-settings-v1".hash(&mut hasher);
            damage_particles.hash(&mut hasher);
        }
        let terrain_culling = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
            (warhead.wood && warhead.culling)
                .then(|| (id, [0, 1, 2].map(|rank| warhead.culling_controls(rank))))
        }));
        if !terrain_culling.is_empty() {
            b"terrain-culling-warheads-v1".hash(&mut hasher);
            terrain_culling.hash(&mut hasher);
        }
        for particle in &self.particle_types {
            (&particle.name, &particle.warhead).hash(&mut hasher);
            if f64::from_bits(particle.ares_damage_range.bits()) > 0.0 {
                b"gas-particle-damage-range-v1".hash(&mut hasher);
                particle.ares_damage_range.hash(&mut hasher);
            }
            if particle.use_line_trail {
                b"particle-use-line-trail-v1".hash(&mut hasher);
            }
        }
        for voxel_anim in &self.voxel_anim_types {
            (
                &voxel_anim.name,
                &voxel_anim.spawns,
                &voxel_anim.bounce_anim,
                &voxel_anim.expire_anim,
                &voxel_anim.trailer_anim,
                &voxel_anim.warhead,
                &voxel_anim.attached_system,
            )
                .hash(&mut hasher);
        }
        self.anim_type_references.hash(&mut hasher);
        self.combat_damage.ammo_crate_damage.hash(&mut hasher);
        // Native retained defaults can differ with identical incoming INIs.
        self.combat_damage
            .tiberium_explosion_damage
            .hash(&mut hasher);
        for tiberium in self.tiberium_types.types() {
            (
                &tiberium.section,
                tiberium.color_scheme(),
                tiberium.debris(),
                tiberium.image(),
            )
                .hash(&mut hasher);
        }
        if self.ares_tiberium_globals().heal_enabled() {
            b"tiberium-healing-v1".hash(&mut hasher);
            (
                self.general.tiberium_heal_minutes.to_bits(),
                self.general.repair_step,
                self.general.infantry_repair_step,
            )
                .hash(&mut hasher);
            for tiberium in self.tiberium_types.types() {
                tiberium.ares().hash(&mut hasher);
            }
            self.object_list
                .iter()
                .filter(|object| object.tiberium_heal)
                .map(|object| (object.category, object.id.to_ascii_uppercase()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
        }
        // Ares TiberiumExt and the TechnoTypeExt tiberium/harvester keys keep
        // retained reads. Defaults leave the stock hash unchanged.
        if self.ares {
            let tiberium_ext = self
                .tiberium_types
                .types()
                .iter()
                .filter(|tiberium| tiberium.ares() != &Default::default())
                .map(|tiberium| (&tiberium.section, tiberium.ares()))
                .collect::<Vec<_>>();
            let techno_tiberium = self
                .object_list
                .iter()
                .filter(|object| object.techno_combat().tiberium() != &Default::default())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.techno_combat().tiberium(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !tiberium_ext.is_empty() || !techno_tiberium.is_empty() {
                b"ares-tiberium-rules-v1".hash(&mut hasher);
                tiberium_ext.hash(&mut hasher);
                techno_tiberium.hash(&mut hasher);
            }
        }
        self.general.barrel_explode.hash(&mut hasher);
        self.general.barrel_debris.hash(&mut hasher);
        for kind in &self.voxel_anim_types {
            kind.damage.hash(&mut hasher);
        }
        self.combat_damage.flame_damage().hash(&mut hasher);
        (
            self.combat_damage.flame_damage2(),
            &self.bridge_warheads.c4_name,
            &self.bridge_warheads.crush_name,
            &self.bridge_warheads.ion_cannon_name,
            &self.combat_damage.ivan_warhead,
            &self.combat_damage.drain_animation_type,
            &self.mind_control.controlled_anim,
            &self.mind_control.perma_controlled_anim,
            &self.radiation.site_warhead,
            &self.general.mutate_warhead,
            &self.general.mutate_explosion_warhead,
            &self.general.empulse_warhead,
        )
            .hash(&mut hasher);
        #[cfg(feature = "phobos")]
        {
            if !self.mind_control.mind_control_ignore_size
                || self.mind_control.mind_control_link_visible_to_house
                    != crate::rules::phobos_shields::AffectedHouse::ALL
                || self.mind_control.multi_mind_control_release_victim
            {
                b"phobos-mind-control-globals-v1".hash(&mut hasher);
                self.mind_control.mind_control_ignore_size.hash(&mut hasher);
                self.mind_control
                    .mind_control_link_visible_to_house
                    .bits()
                    .hash(&mut hasher);
                self.mind_control
                    .multi_mind_control_release_victim
                    .hash(&mut hasher);
            }
            let control_sizes = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (
                    object.mind_control_range_limit,
                    object.mind_control_ignore_size,
                    object.mind_control_size,
                    object
                        .mind_control_link_visible_to_house
                        .map(|house| house.bits()),
                    object.multi_mind_control_release_victim,
                );
                (value != (0, None, 1, None, None)).then_some((&object.id, value))
            }));
            if !control_sizes.is_empty() {
                b"phobos-mind-control-size-v1".hash(&mut hasher);
                control_sizes.hash(&mut hasher);
            }
        }
        let general = &self.general;
        if crate::rules::NPATCH_ENABLED {
            general.vehicle_parachute.hash(&mut hasher);
        }
        (
            (
                &general.ore_twinkle,
                &general.barrel_particle,
                &general.nuke_take_off,
                &general.wake.name,
                &general.warp_in.name,
                &general.warp_out.name,
                &general.warp_away.name,
                &general.chrono_sparkle1.name,
                &general.move_flash.name,
                &general.parachute_shp,
            ),
            (
                &general.dominator_warhead,
                &general.dominator_first_anim,
                &general.dominator_second_anim,
                &general.chrono_placement_anim,
                &general.chrono_blast_anim,
                &general.chrono_blast_dest_anim,
                &general.iron_curtain_invoke_anim,
                &general.force_shield_invoke_anim,
                &general.infantry_death_anims,
            ),
            (
                &general.engineer_infantry,
                &general.technician,
                &general.allied_crew,
                &general.soviet_crew,
                &general.third_crew,
            ),
        )
            .hash(&mut hasher);
        general
            .damage_fire_types
            .iter()
            .map(|anim| &anim.name)
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        general.on_fire.hash(&mut hasher);
        if general.small_fire.is_some() || general.large_fire.is_some() {
            b"anim-fire-spread-v1".hash(&mut hasher);
            general.small_fire.hash(&mut hasher);
            general.large_fire.hash(&mut hasher);
        }
        (
            &general.dead_bodies,
            &general.base_unit_types,
            &general.pad_aircraft_types,
            &self.shipyard_types,
            &self.repair_bay_types,
            &self.harvester_unit_types,
        )
            .hash(&mut hasher);
        (
            (
                &self.build_const_types,
                &self.build_power_types,
                &self.build_refinery_types,
                &self.build_barracks_types,
                &self.build_tech_types,
                &self.build_weapons_types,
            ),
            (
                &self.build_radar_types,
                &self.allied_base_defense_types,
                &self.soviet_base_defense_types,
                &self.third_base_defense_types,
                &self.concrete_wall_types,
                &self.ns_gate_types,
                &self.ew_gate_types,
            ),
        )
            .hash(&mut hasher);
        self.crate_rules.hash(&mut hasher);
        self.missile_spawn.hash(&mut hasher);
        let damage = &self.combat_damage;
        (
            &damage.default_large_grey_smoke_system,
            &damage.default_small_grey_smoke_system,
            &damage.default_spark_system,
            &damage.default_large_red_smoke_system,
            &damage.default_small_red_smoke_system,
            &damage.default_debris_smoke_system,
            &damage.default_fire_stream_system,
            &damage.default_test_particle_system,
            &damage.default_repair_particle_system,
        )
            .hash(&mut hasher);
        self.general.missile_rot_var.to_bits().hash(&mut hasher);
        self.general.safety_altitude.hash(&mut hasher);
        self.general.line_trail_color_override.hash(&mut hasher);
        self.general.chrono_beam_color.hash(&mut hasher);
        self.general.lightning_warhead.hash(&mut hasher);
        self.general.weather_con_bolt_explosion.hash(&mut hasher);
        self.general.weapon_nullify_anim.hash(&mut hasher);
        // Only while on, so a game without the queue hashes as before it.
        if self.general.building_production_queue {
            b"building-production-queue".hash(&mut hasher);
        }
        if self.phobos {
            b"phobos-ai-dehardcode-v1".hash(&mut hasher);
            self.general.ai_fire_sale.hash(&mut hasher);
            self.general.ai_fire_sale_delay.hash(&mut hasher);
            self.general.ai_all_to_hunt.hash(&mut hasher);
            self.general.gather_when_mcv_deploy.hash(&mut hasher);
            b"phobos-power-surplus-v1".hash(&mut hasher);
            self.general.enable_power_surplus.hash(&mut hasher);
            self.general.power_surplus.hash(&mut hasher);
            self.general
                .power_surplus_scale_to_drain_amount
                .hash(&mut hasher);
        }
        self.combat_damage.splash_list.hash(&mut hasher);
        self.combat_damage.death_weapon.hash(&mut hasher);
        // The live family order is independent of HashMap iteration and may
        // survive earlier passes absent from the current source stack.
        self.weapon_array.hash(&mut hasher);
        let bomb_weapons = Self::by_upper_id(self.weapon_entries().filter_map(|(id, weapon)| {
            let bomb = &weapon.ares_ivan_bomb;
            let settings = (bomb.delay, bomb.detonate_on_sell);
            (settings != (None, None)).then_some((id, settings))
        }));
        if !bomb_weapons.is_empty() {
            b"ivan-bomb-delay-sale-v1".hash(&mut hasher);
            bomb_weapons.hash(&mut hasher);
        }
        Self::by_upper_id(self.warhead_entries().map(|(name, wh)| {
            (
                name,
                (
                    wh.conventional,
                    wh.em_effect,
                    wh.sparky,
                    &wh.anim_list,
                    wh.verses_f64.map(f64::to_bits),
                ),
            )
        }))
        .hash(&mut hasher);
        #[cfg(feature = "phobos")]
        {
            let warhead_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    (warhead.phobos_anim
                        != crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules::default())
                    .then_some((name, &warhead.phobos_anim))
                }));
            if !warhead_anims.is_empty() {
                b"phobos-warhead-anim-v1".hash(&mut hasher);
                warhead_anims.hash(&mut hasher);
            }
            if self.phobos_warhead_anim != Default::default() {
                b"phobos-warhead-anim-globals-v1".hash(&mut hasher);
                self.phobos_warhead_anim.hash(&mut hasher);
            }
        }
        #[cfg(feature = "phobos")]
        {
            let control_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                    wh.mind_control_anim
                        .as_ref()
                        .map(|anim| (name, anim.to_ascii_uppercase()))
                }));
            if !control_anims.is_empty() {
                b"phobos-warhead-mind-control-anim-v1".hash(&mut hasher);
                control_anims.hash(&mut hasher);
            }
        }
        Self::by_upper_id(self.weapon_entries().map(|(id, weapon)| {
            (
                id,
                (
                    (
                        weapon.speed,
                        &weapon.projectile,
                        weapon.damage,
                        &weapon.warhead,
                        weapon.range_leptons,
                    ),
                    (
                        weapon.is_laser,
                        weapon.is_house_color,
                        weapon.is_big_laser,
                        weapon.laser_duration,
                        weapon.laser_inner_color,
                        weapon.laser_outer_color,
                        weapon.laser_outer_spread,
                    ),
                ),
            )
        }))
        .hash(&mut hasher);
        // Selection order and duplicate references affect the scenario RNG's
        // consumers, including the truncated retail pool's unread AnimType D.
        self.general.metallic_debris.hash(&mut hasher);
        self.general.weather_con_clouds.hash(&mut hasher);
        self.general.weather_con_bolts.hash(&mut hasher);
        self.bridge_rules.explosions.hash(&mut hasher);
        self.animation_sequences.hash(&mut hasher);
        self.unit_shp_read_states.hash(&mut hasher);
        self.effect_assets.hash(&mut hasher);
        self.voxel_assets.hash(&mut hasher);
        self.voxel_model_plan.hash(&mut hasher);
        self.buildup_assets.hash(&mut hasher);
        self.rubble_assets.hash(&mut hasher);
        self.terrain_assets.hash(&mut hasher);
        b"art-smudge-config-v2".hash(&mut hasher);
        let smudge_anim_inputs = self
            .art_registry
            .iter_entries()
            .filter(|(_, entry)| entry.scorch || entry.crater || entry.force_big_craters)
            .map(|(name, entry)| {
                (
                    name.to_string(),
                    (
                        entry.scorch,
                        entry.crater,
                        entry.force_big_craters,
                        entry.frame_width,
                        entry.frame_height,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        smudge_anim_inputs.hash(&mut hasher);
        let flamer_anims = self
            .art_registry
            .iter_entries()
            .filter_map(|(name, _)| {
                self.art_registry
                    .anim_runtime_config(name)
                    .is_some_and(|config| config.flamer)
                    .then_some(name)
            })
            .collect::<std::collections::BTreeSet<_>>();
        if !flamer_anims.is_empty() {
            b"art-flamer-anims-v1".hash(&mut hasher);
            flamer_anims.hash(&mut hasher);
        }
        // These effective Bullet values feed FireAt and drawing after load. Hash
        // consumed values in canonical type order, not ART insertion order,
        // authored-key presence, or unrelated presentation metadata.
        b"art-projectile-config-v4".hash(&mut hasher);
        Self::by_upper_id(self.projectile_entries().map(|(id, p)| {
            (
                id,
                (
                    (
                        &p.image,
                        &p.image_loads,
                        p.voxel_image_load(),
                        p.voxel,
                        p.theater,
                        p.new_theater,
                        p.inviso,
                    ),
                    (p.rotates, p.flat, p.anim_palette, p.color_scheme()),
                    (
                        p.use_line_trail,
                        p.line_trail_color,
                        p.line_trail_color_decrement,
                    ),
                    (
                        p.anim_low,
                        p.anim_high,
                        p.anim_rate,
                        p.spawn_delay,
                        &p.trailer,
                    ),
                ),
            )
        }))
        .hash(&mut hasher);
        // The fixed SOUNDMD registry changes which names resolve even when
        // Rules text is identical. Empty versus nonempty vectors gates Main
        // draws; list order/duplicates select the sound. Hash effective lists
        // in canonical type order, independently of registry insertion order.
        b"resolved-type-sound-lists-v4".hash(&mut hasher);
        if self.ares {
            let promotion_sounds = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let sounds = (
                        object.promotion_sound_override(false),
                        object.promotion_sound_override(true),
                    );
                    (sounds.0.is_some() || sounds.1.is_some())
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), sounds))
                })
                .collect::<BTreeMap<_, _>>();
            if !promotion_sounds.is_empty() {
                b"ares-type-promotion-sounds-v1".hash(&mut hasher);
                promotion_sounds.hash(&mut hasher);
            }
        }
        let repair_voices = self.object_list.iter().filter_map(|object| {
            object.voice_ifv_repair().map(|cue| ((object.category, object.id.as_str()), cue))
        }).collect::<BTreeMap<_, _>>();
        if !repair_voices.is_empty() {
            b"type-ifv-repair-voice-v1".hash(&mut hasher);
            repair_voices.hash(&mut hasher);
        }
        self.general.voice_ifv_repair().hash(&mut hasher);
        self.general.upgrade_veteran_sound.hash(&mut hasher);
        self.general.upgrade_elite_sound.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        &object.voice_select,
                        &object.voice_select_enslaved,
                        object.voice_move(),
                        object.voice_enter(),
                        object.voice_capture(),
                        object.voice_harvest(),
                        &object.move_sound,
                        &object.voice_special_attack,
                        &object.voice_feedback,
                        object.voice_attack(),
                        std::array::from_fn::<_, 4, _>(|slot| {
                            object.voice_attack_override((slot / 2) as i32, slot % 2 != 0)
                        }),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    self.building_launch_height(object),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Elite Airstrike fallbacks depend on reached pass boundaries, not
        // merely merged text; managers copy these values into gameplay state.
        b"airstrike-settings-v1".hash(&mut hasher);
        self.general.airstrike_abort_sound.hash(&mut hasher);
        self.general.airstrike_attack_voice.hash(&mut hasher);
        self.general.laser_target_color.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.airstrike,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Radial launch settings likewise survive earlier reached passes even
        // when the current source stack omits their key.
        b"radial-fire-segments-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.radial_fire_segments,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Reached-pass barrel resets are not derivable from final merged text.
        b"voxel-recoil-config-v1".hash(&mut hasher);
        for object in &self.object_list {
            object.recoil.hash(&mut hasher);
        }
        // The same current source stack can retain different FV mappings from
        // earlier Process calls. Gunner initialization and passenger entry use
        // these fields, so restore must compare the effective owner state.
        b"gunner-turret-config-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        object.gunner,
                        object.ifv_mode,
                        object.turret_count,
                        &object.gunner_turrets,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // GetFLH consumes the retained type records and the existing pivot.
        b"art-weapon-flh-v2".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                let art = self
                    .art_registry
                    .get(&object.image)
                    .or_else(|| self.art_registry.get(&object.id));
                let slots = (0..object.weapon_record_count())
                    .map(|index| {
                        let elite = object
                            .elite_weapon_list
                            .get(index)
                            .is_some_and(Option::is_some);
                        (
                            object.weapon_flh(index as i32, false),
                            object.weapon_flh(index as i32, elite),
                        )
                    })
                    .collect::<Vec<_>>();
                let ports = object.open_topped.then(|| {
                    (0..5)
                        .map(|port| object.alternate_fire_flh(port))
                        .collect::<Vec<_>>()
                });
                let consumed = (art.map_or(0, |art| art.turret_offset), slots, ports);
                (object.id.to_ascii_uppercase(), consumed)
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        self.hash_building_body_config(&mut hasher);
        self.hash_building_slot_config(&mut hasher);
        hasher.finish()
    }

    fn hash_keep_alive_types(&self, hasher: &mut impl Hasher) {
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
    }

    fn hash_superweapon_techno_state(&self, hasher: &mut impl Hasher) {
        let influence_types = self
            .object_list
            .iter()
            .filter_map(|object| {
                let influence = (
                    object.designator_range(),
                    object.inhibitor_range(),
                    object.hunter_seeker_ignored(),
                );
                (influence != (None, None, false))
                    .then(|| ((object.category, object.id.to_ascii_uppercase()), influence))
            })
            .collect::<BTreeMap<_, _>>();
        if !influence_types.is_empty() {
            b"ares-sw-influence-types-v2".hash(hasher);
            influence_types.hash(hasher);
        }
        let chronoshift = self
            .object_list
            .iter()
            .filter_map(|object| {
                let chronoshift = object.ares_chronoshift();
                (chronoshift != Default::default()).then(|| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        chronoshift,
                    )
                })
            })
            .collect::<BTreeMap<_, _>>();
        if !chronoshift.is_empty() {
            b"ares-chronoshift-types-v1".hash(hasher);
            chronoshift.hash(hasher);
        }
    }

    /// Slot constructors consume selected names, offsets and the common runtime
    /// metadata. Canonical ordering makes ART section insertion order irrelevant.
    fn hash_building_slot_config(&self, hasher: &mut impl Hasher) {
        b"building-slot-config-v1".hash(hasher);
        self.anim_type_names.hash(hasher);
        self.anim_type_art_read_states.hash(hasher);
        self.anim_type_images.hash(hasher);
        self.art_registry.scheduler_anim_types().hash(hasher);
        let mut types = self.anim_type_names.clone();
        types.extend(self.art_registry.scheduler_anim_types().iter().cloned());
        for name in types {
            name.hash(hasher);
            self.art_registry.anim_runtime_config(&name).hash(hasher);
        }
        let buildings = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object))
            .collect::<BTreeMap<_, _>>();
        for (name, object) in buildings {
            name.hash(hasher);
            object.powered.hash(hasher);
            object.powered_special.hash(hasher);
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
    }

    /// Effective body inputs used by the receiver's native43EF90 frame guard.
    /// Parser provenance: tools/spatial_oracle/building_body_rules.json.
    fn hash_building_body_config(&self, hasher: &mut impl Hasher) {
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
