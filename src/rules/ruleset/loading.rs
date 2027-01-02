//! Building a `RuleSet`: projecting processed rules layers (and INI test
//! fixtures) into the typed registries, binding type sound and EVA
//! references, and projecting the country and side registry.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::rules::combat_damage::CombatDamageDefaults;
use crate::rules::crate_rules::CrateRules;
use crate::rules::error::RulesError;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::NPATCH_ACTION_NAMES;
use crate::rules::mission_data::MissionControl;
use crate::rules::native_processing::{
    CountryProjection, ProcessedRulesLayers, RulesLayerStack, SideProjection,
};
use crate::rules::object_type::{HouseMasks, ObjectCategory, ObjectType};
use crate::rules::particle_system_type::{ParticleSystemType, ParticleSystemTypeId};
use crate::rules::projectile_type::ProjectileType;
use crate::rules::radar_event_config::RadarEventConfig;
use crate::rules::smudge_type::SmudgeTypeRegistry;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::terrain_rules::TerrainRules;
use crate::rules::tiberium_type::TiberiumTypeRegistry;
use crate::rules::voxel_anim_type::{VoxelAnimType, VoxelAnimTypeId};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::util::lookup_hash::{LookupMap, LookupSet};

use super::{
    AI_BASE_SPACING_LIMIT, BridgeRules, CategoryIndex, CountryIdx, CountryRules, ElevationModel,
    GarrisonRules, GeneralRules, ProductionRules, ProjectileHandle, RadiationRules, RuleSet,
    SideIdx, SoundReferenceSource, TYPE_REGISTRIES, TypeHandle, WarheadHandle, WeaponHandle,
    ambient_change_terms, next_rule_set_serial,
};

impl RuleSet {
    /// Build from the active ordered rules sources.
    pub fn from_rules_layers(layers: &RulesLayerStack) -> Result<Self, RulesError> {
        Self::from_processed_rules(&layers.process()?)
    }

    /// Project processed Rules into the game's rules, the Ares way when their
    /// registry reads that way (`ares_switch::ares_way`). The projection's
    /// reader lookups are recorded, so the per-game Ares, Phobos, Kratos and
    /// NPatch switches it stores ([`Self::ares`], [`Self::phobos`],
    /// [`Self::kratos`], [`Self::npatch`]) also count the keys only these
    /// readers read.
    pub fn from_processed_rules(processed: &ProcessedRulesLayers) -> Result<Self, RulesError> {
        Self::boxed_from_processed_rules(processed).map(|rules| *rules)
    }

    /// [`Self::from_processed_rules`], boxed as soon as the rules are put
    /// together, for loads with deep frames of their own. Unoptimized, each step
    /// that hands them up by value keeps several whole copies in its frame.
    pub(crate) fn boxed_from_processed_rules(
        processed: &ProcessedRulesLayers,
    ) -> Result<Box<Self>, RulesError> {
        let _ares_way = crate::rules::ares_switch::read_ares_way(
            processed.native_registry_state().reads_ares_way(),
        );
        let (rules, reads) = crate::rules::ares_switch::record(|| Self::project(processed));
        let mut rules = rules?;
        rules.bind_phobos_type_lists();
        // A save from before this PR's master switches has an empty
        // `phobos_inputs` and no marker. It must keep the answer it was saved
        // with: its keys still decide, but the new `[General] Ares/Kratos/
        // Phobos` keys must not turn an extension on behind its back.
        let has_master_switches = processed.phobos_inputs().saved_with_switches();
        let ares_global = has_master_switches
            .then_some(rules.general.ares_enabled)
            .flatten();
        let kratos_global = has_master_switches
            .then_some(rules.general.kratos_enabled)
            .flatten();
        let phobos_global = has_master_switches
            .then_some(rules.general.phobos_enabled)
            .flatten();
        rules.ares = processed.ares_inputs().decide(ares_global, &reads);
        rules.ares_kept_off = processed.ares_inputs().kept_off(ares_global, &reads);
        rules.phobos = processed.phobos_inputs().decide(phobos_global, &reads);
        if crate::rules::ares_switch::ares_way() || rules.phobos {
            for (name, supers) in processed.additional_super_weapon_states() {
                if let Some(handle) = rules.type_handle_in_category(ObjectCategory::Building, name)
                {
                    let building = &mut rules.object_list[handle.0 as usize];
                    building.project_additional_super_weapons(supers);
                }
            }
        }
        if !rules.phobos {
            rules.phobos_visuals = Default::default();
            rules.phobos_globals.build_limit_group_content_if_any_match = false;
            rules
                .phobos_globals
                .build_limit_group_not_buildable_if_queue_match = false;
            rules.phobos_globals.is_voice_created_global = false;
            rules.anim_remap_default_color_scheme = crate::rules::house_colors::HouseColorIndex(0);
            rules.anim_remap_use_invoker_fallback = false;
            for terrain in rules.terrain_object_types.values_mut() {
                terrain.minimap_color = None;
            }
        }
        if rules.phobos
            && !rules
                .warheads
                .contains_key(crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID)
        {
            let id = crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID;
            let mut warhead = WarheadType::from_ini_section(id, IniSection::empty());
            warhead.kratos_damage_text = rules.kratos_damage_text_default.clone();
            warhead.bind_ares_rules(Some(
                &crate::rules::ares_warhead::AresWarheadRules::default(),
            ));
            rules.warhead_types.push(warhead);
            rules.warheads.insert(
                id.to_owned(),
                WarheadHandle(rules.warhead_types.len() as u32 - 1),
            );
        }
        rules.kratos = processed.kratos_inputs().decide(kratos_global, &reads);
        rules.kratos_auto_from_art = processed.kratos_inputs().art_keys_can_enable(kratos_global);
        let npatch_inputs = processed.npatch_inputs();
        let npatch_global = rules.general.npatch_enabled;
        rules.npatch = npatch_inputs.decide(npatch_global, &reads);
        rules.npatch_fixes = npatch_inputs.fixes(npatch_global);
        rules.clear_npatch_superweapon_actions();
        if rules.phobos {
            rules.apply_phobos_global_defaults(processed);
        } else {
            rules.clear_phobos_locomotor_aliases();
            // Phobos re-enables `[JumpjetControls]` as the TechnoType
            // constructor seed. With the switch off, gamemd keeps its own
            // constructor seeds; restore them after the switch is known.
            for object in &mut rules.object_list {
                object.jumpjet_params = object.jumpjet_params_stock.clone();
                // The type `CrashROT=` is a Phobos-only field. With the
                // switch off, keep the constructor/absence value so no
                // saved or partially read type can retain a Phobos rate.
                object.jumpjet_crash_rot = -1;
                // `AreaGuardRange=` and `MaxGuardRange=` are Phobos keys too.
                // Their readers keep the parsed values so the switch decision
                // can see them (`rules/phobos_switch.rs`); with the switch
                // off, `GetGuardRange` keeps the original body's shape: no
                // Area Guard override and the native 0x1000 lepton cap.
                object.area_guard_range = None;
                object.max_guard_range = crate::rules::object_type::DEFAULT_MAX_GUARD_RANGE_LEPTONS;
                // `ConsideredVehicle=` is a Phobos-only BuildingType override.
                // With the switch off, `is_1x1_with_undeploy` must answer the
                // stock `UndeploysInto`/Foundation question.
                object.phobos_considered_vehicle = None;
                // `SubterraneanHeight=` and `SubterraneanSpeed=` are Phobos
                // keys too; the Tunnel locomotor keeps its -256 / 19 lepton
                // shape unless the switch plays.
                object.subterranean_height = None;
                object.subterranean_speed = None;
                object.build_limit_group = Default::default();
                // Phobos `EVA.Sold=` only replaces a sale line while Phobos
                // plays; with the switch off the stock line stays.
                object.phobos_eva_sold = None;
                object.phobos_techno_extras = Default::default();
                object.phobos_tiberium_eater = None;
            }
            // `Jumpjet*=` warhead overrides and `SuppressRevengeWeapons*`
            // only apply while Phobos is on; with the switch off the target's
            // own Jumpjet block stands and no warhead suppresses revenge fire.
            for warhead in &mut rules.warhead_types {
                warhead.jumpjet_override = Default::default();
                warhead.suppress_revenge_weapons = false;
                warhead.suppress_revenge_weapon_types.clear();
            }
        }
        rules.reads_ares_way = processed.native_registry_state().reads_ares_way();
        rules.apply_ra2(crate::util::ra2_launch::enabled());
        Ok(rules)
    }

    /// Phobos gives three per-object keys a global fallback. `[AudioVisual]
    /// LeptonMindControlOffset=`/`MindControlRingOffset=` seed every
    /// TechnoType constructor (`DEFINE_HOOK(0x711835, TechnoTypeClass_CTOR,
    /// 0x5)`, `src/Ext/TechnoType/Body.cpp:1945`): the type's own reads
    /// (`0x00714145` for the Ares key, `0x00714350` for the gamemd ring
    /// offset) then override them. `[CombatDamage] Warhead.PreventScatter=`
    /// backs Ares' nullable `[Warhead] PreventScatter=`
    /// (`AresPreventScatter_Override`, `src/Misc/Hooks.Ares.cpp:417`). The
    /// type's own read then supplies the value, with whatever its reader
    /// makes of the text. Only this branch runs, so with the switch off each
    /// object keeps its constructor/default value (70, 140, false).
    fn apply_phobos_global_defaults(&mut self, processed: &ProcessedRulesLayers) {
        let ini = processed.ini();
        let lepton_offset = self.general.phobos_lepton_mind_control_offset;
        let ring_offset = self.general.phobos_mind_control_ring_offset;
        let default_to_guard_area = self.general.phobos_default_to_guard_area;
        let prevent_scatter = self.combat_damage.phobos_warhead_prevent_scatter;
        // `LeptonMindControlOffset=` is an Ares type key: only an INI read the
        // Ares way reaches it, so otherwise the global seed stands for every
        // type. `MindControlRingOffset=` is a gamemd key (`0x00714350`), read
        // either way.
        let ares_read = processed.native_registry_state().reads_ares_way();
        for object in &mut self.object_list {
            // Each field is the constructor seed, then the type's own read: an
            // absent key keeps the seed, while text the reader cannot use is
            // the reader's own answer (`ReadInt`'s atoi gives zero).
            let section = ini.section_or_empty(&object.id);
            object.mind_control_ring_offset =
                section.read_int("MindControlRingOffset", ring_offset);
            object.default_to_guard_area =
                section.read_bool("DefaultToGuardArea", default_to_guard_area);
            object.lepton_mind_control_offset = if ares_read {
                section.read_int("LeptonMindControlOffset", lepton_offset)
            } else {
                lepton_offset
            };
        }
        for warhead in &mut self.warhead_types {
            let synthetic =
                warhead.id == crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID;
            let section = ini.section_or_empty(&warhead.id);
            if let Some(ares_rules) = warhead.ares_rules_mut() {
                if synthetic {
                    ares_rules.seed_synthetic_prevent_scatter(prevent_scatter);
                } else {
                    ares_rules.seed_prevent_scatter(section, prevent_scatter);
                }
            }
        }
    }

    /// A Phobos semantic `Locomotor=` alias is parsed in every build so the
    /// switch can see it. If the setting, `[General] Phobos=no` or the absence
    /// of any other Phobos input keeps Phobos off, the alias has no effect:
    /// restore the type constructor's Teleport seed. Braced CLSIDs never carry
    /// the flag and keep their value.
    fn clear_phobos_locomotor_aliases(&mut self) {
        for object in &mut self.object_list {
            if object.locomotor_alias {
                object.locomotor = crate::rules::locomotor_type::DEFAULT_INSTALLED_KIND;
                object.locomotor_alias = false;
            }
        }
        for warhead in &mut self.warhead_types {
            if warhead.locomotor_alias {
                warhead.locomotor = crate::rules::locomotor_type::DEFAULT_INSTALLED_KIND;
                warhead.locomotor_alias = false;
            }
        }
    }

    /// A patch action name that survives in a game where NPatch does not play
    /// would make a stock `Action=` launch where gamemd keeps None. The parser
    /// keeps the name verbatim for the switch decision; only this owner may
    /// drop it.
    fn clear_npatch_superweapon_actions(&mut self) {
        if self.npatch {
            return;
        }
        for super_weapon in self.super_weapons.values_mut() {
            if super_weapon.action.as_deref().is_some_and(|action| {
                NPATCH_ACTION_NAMES
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(action))
            }) {
                super_weapon.action = None;
            }
        }
    }

    /// Record whether this game plays RA2 Mode, with what each type keeps of
    /// that answer ([`ObjectType::occupants_fire`]). The answer's one writer.
    fn apply_ra2(&mut self, ra2: bool) {
        self.ra2 = ra2;
        for object in &mut self.object_list {
            object.ra2_occupy_fire = ra2;
        }
    }

    /// Test-only: play this game in RA2 Mode, or not, as a load would decide.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ra2_for_test(&mut self, ra2: bool) {
        self.apply_ra2(ra2);
    }

    /// The handle of the object of `category` whose stored ID is exactly `id`.
    ///
    /// Registry construction keeps one slot per category and ASCII
    /// case-insensitive ID. Projection binds exact-case state only when its
    /// spelling matches the object stored in that slot.
    fn object_handle_by_id(&self, category: ObjectCategory, id: &str) -> Option<TypeHandle> {
        self.type_handle_in_category(category, id)
            .filter(|&handle| self.object_by_handle(handle).id == id)
    }

    fn project(processed: &ProcessedRulesLayers) -> Result<Box<Self>, RulesError> {
        processed.validate_saved_state()?;
        let mut rules = Self::from_projected_ini(
            processed,
            project_country_side_registry(
                processed.country_projection(),
                processed.side_projection(),
            ),
        )?;
        rules.project_techno_identity_and_weapons(processed);
        rules.project_general_and_combat_globals(processed);
        rules.project_techno_combat_and_ares_states(processed);
        rules.project_weapons_warheads_and_unit_states(processed);
        rules.project_building_projectile_and_superweapon_states(processed);
        rules.project_house_masks();
        rules
            .general
            .ice
            .prepare_ship_routes(&mut rules.object_list, &mut rules.terrain_rules);
        rules.rebuild_animation_sequences();
        rules.resolve_handles();
        rules.rebuild_sound_names();
        Ok(rules)
    }

    fn project_techno_identity_and_weapons(&mut self, processed: &ProcessedRulesLayers) {
        let mut native_identity_counts = HashMap::new();
        for (category, id, _) in processed.techno_type_states() {
            *native_identity_counts
                .entry((category, id.to_ascii_uppercase()))
                .or_insert(0usize) += 1;
        }
        for (category, id, tech_level) in processed.techno_type_states() {
            let key = (category, id.to_ascii_uppercase());
            let object = self.object_handle_by_id(category, id);
            if let Some(object) = object {
                // TechnoType+634 is retained typed state, not a merged INI
                // default: reached ReadINI714570 and outgoing106 handoff.
                // Equal truncated stored IDs share one projected object, which
                // the last such member's body built; its value is written last.
                self.object_list[object.0 as usize].tech_level = tech_level;
            }
            let handle = object.filter(|_| native_identity_counts[&key] == 1);
            self.native_techno_type_order
                .push((category, id.to_owned(), handle));
        }
        for (slot, (_, id, _)) in self.native_techno_type_order.iter().enumerate() {
            self.ares_techno_type_first
                .entry(id.to_ascii_uppercase())
                .or_insert(slot);
        }
        for (category, id, coefficients) in processed.techno_threat_coefficients() {
            if let Some(handle) = self.object_handle_by_id(category, id) {
                self.object_list[handle.0 as usize].project_threat_coefficients(coefficients);
            }
        }
        for (category, name, slots) in processed.weapon_slot_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let select_at_front = slots.select_at_front(self);
                let object = &mut self.object_list[handle.0 as usize];
                object.turret_count = slots.turret_count();
                object.select_at_front = select_at_front;
                object.weapon_count = slots.weapon_count();
                object.multi_weapon = slots.multi_weapon();
                object.multi_weapon_select_count = slots.multi_weapon_select_count();
                object.multi_weapon_is_secondary = slots.multi_weapon_is_secondary().to_vec();
                object.phobos_weapon_selection = slots.phobos_weapon_selection().clone();
                object.set_phobos_voice_weapon_states(
                    slots.phobos_voice_weapon_attacks().to_vec(),
                    slots.phobos_voice_elite_weapon_attacks().to_vec(),
                );
                object.weapon_list = slots.base();
                object.elite_weapon_list = slots.elite();
                object.bind_weapon_offsets(slots.offsets());
            }
        }
        // Original RA2 reads no `Anti*Value=` key: each BuildingType holds
        // what `0x0045EAA0` derived over the Rules passes (0 for every type
        // it never reached).
        if crate::util::ra2_launch::enabled() {
            for (name, values) in processed.ra2_base_defense_states() {
                if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                    let object = &mut self.object_list[handle.0 as usize];
                    [
                        object.anti_air_value,
                        object.anti_armor_value,
                        object.anti_infantry_value,
                    ] = values;
                }
            }
        }
        // Phobos TechnoTypeExt reads insignia keys on every reached pass, so
        // the processor's accumulated state is the owner, not a projection of
        // the final merged section.
        for (category, name, insignia) in processed.techno_insignia_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.phobos_insignia = insignia.clone();
            }
        }
        for (category, name, insignia) in processed.techno_ares_insignia_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.ares_insignia = insignia.clone();
            }
        }
    }

    fn project_general_and_combat_globals(&mut self, processed: &ProcessedRulesLayers) {
        self.crate_rules = processed.crate_rules().clone();
        self.powerups = processed.powerups().clone();
        self.general.metallic_debris = processed.metallic_debris().to_vec();
        self.general.weather_con_clouds = processed.weather_con_clouds().to_vec();
        self.general.weather_con_bolts = processed.weather_con_bolts().to_vec();
        let [amer, ally, sov, yuri] = processed.paradrop_infantry().clone();
        self.general.amer_paradrop.infantry = amer;
        self.general.ally_paradrop.infantry = ally;
        self.general.sov_paradrop.infantry = sov;
        self.general.yuri_paradrop.infantry = yuri;
        self.general.anim_to_infantry = processed.anim_to_infantry().to_vec();
        self.general.secret_lab_choices = processed.secret_lab_choices().clone();
        self.general.default_mirage_disguises = processed.default_mirage_disguises().to_vec();
        self.general.infantry_disguises = processed.infantry_disguises().clone();
        self.bridge_rules.explosions = processed.bridge_explosions().to_vec();
        self.general.gravity = processed.gravity();
        self.general.wind_direction = processed.wind_direction();
        self.general.difficulty_rows = *processed.difficulty_rows();
        self.general.detail = processed.detail();
        self.general.talk_bubble_time = processed.talk_bubble_time();
        self.general.spotlight = processed.spotlight();
        let (damage, blast, beam, ion_cannon) = processed.ion_blast_inputs();
        self.bridge_warheads.ion_cannon_name = ion_cannon.to_owned();
        self.general.ion_cannon_damage = damage;
        self.general.ion_blast_anim = blast.to_string();
        self.general.ion_beam_anim = beam.to_string();
        let (ambient_rate, ambient_step) = processed.ambient_change_inputs();
        (
            self.general.ambient_change_rate_nonzero,
            self.general.ambient_change_interval_frames,
            self.general.ambient_change_step,
        ) = ambient_change_terms(
            f64::from_bits(ambient_rate.bits()),
            f64::from_bits(ambient_step.bits()),
        );
        self.general.prism_support = processed.prism_support();
        self.general.patrol_scan_minutes = processed.patrol_scan_minutes();
        self.general.ai_hate_delays = processed.ai_hate_delays().to_vec();
        (self.general.shroud_grow, self.general.shroud_rate) = processed.shroud_growth_inputs();
        self.general.fog_rate = processed.fog_rate();
        self.general.prism_type = processed.prism_type().map(str::to_owned);
        self.general.timer_blink_color_scheme = processed.timer_blink_color_scheme();
        self.general.missing_cameo = processed.missing_cameo().to_owned();
        let (drop_zone_anim, drop_zone_radius) = processed.drop_zone_controls();
        self.general.drop_zone_anim = drop_zone_anim.map(str::to_owned);
        self.general.drop_zone_radius = drop_zone_radius;
        self.general.behind = processed.behind().map(str::to_owned);
        self.general.prerequisite_proc_alternate =
            processed.prerequisite_proc_alternate().map(str::to_owned);
        self.prerequisite_lists = processed.prerequisite_lists().clone();
        self.ares_prerequisites = processed.ares_prerequisites().cloned();
        self.ares_prerequisite_alternates = self
            .ares_prerequisites
            .as_ref()
            .into_iter()
            .flat_map(|catalog| catalog.groups())
            .flat_map(|group| group.alternates())
            .filter_map(|alternate| {
                self.object_category_index
                    .get(alternate.category(), alternate.id())
            })
            .collect();
        self.general.building_types = processed.building_types().clone();
        let (lightning, weather_anim, nullify_anim, splash) = processed.select_anim_rules();
        self.general.lightning_warhead = lightning.to_owned();
        self.general.weather_con_bolt_explosion = weather_anim.to_owned();
        self.general.weapon_nullify_anim = nullify_anim.to_owned();
        self.combat_damage.splash_list = splash.to_vec();
        self.combat_damage.ammo_crate_damage = processed.ammo_crate_damage();
        self.combat_damage.tiberium_explosion_damage = processed.tiberium_explosion_damage();
        self.combat_damage.death_weapon = processed.combat_damage_death_weapon().map(str::to_owned);
        for (
            name,
            conventional,
            em_effect,
            sparky,
            anim_list,
            debris_types,
            verses,
            ares_verses,
            web,
        ) in processed.warhead_read_states()
        {
            if let Some(warhead) = self.warhead_mut(name) {
                warhead.conventional = conventional;
                warhead.em_effect = em_effect;
                warhead.web = web;
                warhead.sparky = sparky;
                warhead.anim_list = anim_list.to_vec();
                warhead.debris_types = debris_types.to_vec();
                warhead.verses_f64 = verses.map(|value| f64::from_bits(value.bits()));
                warhead.install_ares_verses(ares_verses);
            }
        }
        for (name, particle_system) in processed.warhead_particle_states() {
            if let Some(warhead) = self.warhead_mut(name) {
                warhead.particle_system = particle_system.map(str::to_owned);
            }
        }
        for (
            category,
            name,
            emp,
            abilities,
            attachment,
            cloak_allowed,
            turret_rot,
            aircraft_crashable,
            curtain_modifiers,
        ) in processed.ares_techno_states()
        {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.bind_ares_techno_rules(
                    emp,
                    abilities,
                    attachment,
                    cloak_allowed,
                    turret_rot,
                    aircraft_crashable,
                    curtain_modifiers,
                );
            }
        }
    }

    fn project_techno_combat_and_ares_states(&mut self, processed: &ProcessedRulesLayers) {
        // The retained canopy key can enable Ares in a stock-way game too.
        for (category, name, drop_pod) in processed.techno_phobos_drop_pod_states() {
            if let Some(handle) = self.object_category_index.get(category, name) {
                self.object_list[handle.0 as usize].project_phobos_drop_pod(drop_pod.clone());
            }
        }
        for (category, name, state) in processed.techno_phobos_initial_strength_states() {
            if !state.reached_section() {
                continue;
            }
            if let Some(handle) = self.object_category_index.get(category, name) {
                self.object_list[handle.0 as usize].initial_strength = state.initial_strength();
            }
        }
        for (category, name, state) in processed.techno_phobos_tiberium_eater_states() {
            if let Some(handle) = self.object_category_index.get(category, name) {
                self.object_list[handle.0 as usize].phobos_tiberium_eater =
                    state.current().cloned();
            }
        }
        for (category, name, targets) in processed.techno_phobos_convert_targets_states() {
            if let Some(handle) = self.object_category_index.get(category, name) {
                let convert = &mut self.object_list[handle.0 as usize].phobos_convert;
                convert
                    .human_to_computer
                    .clone_from(&targets.human_to_computer);
                convert
                    .computer_to_human
                    .clone_from(&targets.computer_to_human);
                convert.health.clone_from(&targets.health);
                convert.ammo_target.clone_from(&targets.ammo_target);
            }
        }
        for (category, name, retained) in processed.techno_combat_states() {
            if let Some(handle) = self.object_category_index.get(category, name) {
                self.object_list[handle.0 as usize].bind_techno_combat_rules(retained);
            }
        }
        for (category, name, retained) in processed.super_weapon_techno_states() {
            if let Some(handle) = self.object_category_index.get(category, name) {
                self.object_list[handle.0 as usize].bind_super_weapon_techno_rules(retained);
            }
        }
        if crate::rules::ares_switch::ares_way() {
            for (category, name, enabled, options) in processed.ares_spotlight_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_ares_spotlight(enabled, options);
                }
            }
            for (category, name, group) in processed.selection_group_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_selection_group(group);
                }
            }
            for (category, name, driver) in processed.driver_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_driver_rules(driver);
                }
            }
            for (category, name, bounty) in processed.bounty_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_bounty_rules(bounty);
                }
            }
            for (category, name, crew) in processed.crew_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_crew_rules(crew);
                }
            }
            for (name, infiltration) in processed.infiltration_states() {
                if let Some(handle) = self
                    .object_category_index
                    .get(ObjectCategory::Building, name)
                {
                    self.object_list[handle.0 as usize].bind_infiltration_rules(infiltration);
                }
            }
            for (category, name, veterancy) in processed.veterancy_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_ares_veterancy(veterancy);
                }
            }
            for (category, name, production) in processed.production_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_ares_production(production);
                }
            }
            for (category, name, cursors) in processed.ares_cursor_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_ares_cursors(cursors);
                }
            }
            // Ares ValidateThings100677B0 (hook687C16), after every INI
            // read: a Factory= building cannot be a ClonedAt source nor a
            // CloningFacility.
            let factories: HashSet<String> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == ObjectCategory::Building && object.factory_type().is_some()
                })
                .map(|object| object.id.to_ascii_uppercase())
                .collect();
            for object in &mut self.object_list {
                let factory =
                    object.category == ObjectCategory::Building && object.factory_type().is_some();
                object.ares_production_mut().validate(factory, |source| {
                    factories.contains(&source.to_ascii_uppercase())
                });
            }
            for (name, academy) in processed.academy_states() {
                if let Some(handle) = self
                    .object_category_index
                    .get(ObjectCategory::Building, name)
                {
                    self.object_list[handle.0 as usize].bind_academy(academy);
                }
            }
            for (category, name, retained) in processed.cloak_power_states() {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_cloak_power_rules(retained);
                }
            }
            // Ares ValidateThings100677B0 (hook687C16), after every INI read:
            // PoweredBy replaces PoweredUnit, and a PowersUnit naming a
            // PoweredBy type is cleared. Both write the live Type.
            let powered_by_types: HashSet<String> = self
                .object_list
                .iter()
                .filter(|object| !object.cloak_power().powered_by().is_empty())
                .map(|object| object.id.to_ascii_uppercase())
                .collect();
            for object in &mut self.object_list {
                if !object.cloak_power().powered_by().is_empty() {
                    object.powered_unit = false;
                }
                if object
                    .powers_unit
                    .as_deref()
                    .is_some_and(|unit| powered_by_types.contains(&unit.to_ascii_uppercase()))
                {
                    object.powers_unit = None;
                }
            }
        }
        for (name, ares) in processed.ares_warhead_states() {
            if let Some(warhead) = self.warhead_mut(name) {
                warhead.bind_ares_rules(ares);
            }
        }
        for (category, name, armor) in processed.object_armor_states() {
            if let Some(category) = category {
                if let Some(handle) = self.object_category_index.get(category, name) {
                    self.object_list[handle.0 as usize].bind_armor(armor);
                }
            } else if let Some(terrain) = self
                .terrain_object_types
                .get_mut(&name.to_ascii_uppercase())
            {
                terrain.bind_armor(armor);
            }
        }
        (
            self.general.missile_rot_var,
            self.general.safety_altitude,
            self.general.line_trail_color_override,
        ) = processed.projectile_rule_controls();
        self.general.chrono_beam_color = processed.chrono_beam_color();
        (
            self.general.parachute_max_fall_rate,
            self.general.no_parachute_max_fall_rate,
        ) = processed.fall_rate_controls();
        [
            self.general.allied_survivor_divisor,
            self.general.soviet_survivor_divisor,
            self.general.third_survivor_divisor,
        ] = processed.survivor_divisors();
        self.general.maximum_cheer_rate = processed.maximum_cheer_rate();
        self.general.comp_easy_bonus = processed.comp_easy_bonus();
        (
            self.general.infantry_repair_step,
            self.general.unit_repair_rate,
            self.general.infantry_repair_rate,
        ) = processed.repair_service_inputs();
        [
            self.general.extra_unit_light,
            self.general.extra_infantry_light,
            self.general.extra_aircraft_light,
        ] = processed.class_extra_lights();
        self.general.charge_to_drain_ratio = processed.charge_to_drain_ratio();
    }

    fn project_weapons_warheads_and_unit_states(&mut self, processed: &ProcessedRulesLayers) {
        let mut weapon_name_counts = HashMap::<String, usize>::new();
        for weapon in processed.weapon_states() {
            *weapon_name_counts
                .entry(weapon.id.to_ascii_uppercase())
                .or_default() += 1;
        }
        let mut warhead_name_counts = HashMap::<String, usize>::new();
        for (name, ..) in processed.warhead_read_states() {
            *warhead_name_counts
                .entry(name.to_ascii_uppercase())
                .or_default() += 1;
        }
        for weapon in processed.weapon_states() {
            // Abstract410800 truncates stored IDs to24 bytes, but native
            // FindOrAllocate compares the full incoming name. Do not alias two
            // such Types through Action42's ordinal lookup. The wider existing
            // name-projection limitation remains issue1784, without rejecting
            // unrelated custom scenarios at load.
            let unambiguous = weapon_name_counts[&weapon.id.to_ascii_uppercase()] == 1
                && weapon.warhead.is_none_or(|name| {
                    warhead_name_counts.get(&name.to_ascii_uppercase()) == Some(&1)
                });
            self.weapon_array.push((weapon.id.to_owned(), unambiguous));
        }
        for (name, speed_type) in processed.unit_speed_type_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Vehicle, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.speed_type = speed_type;
            }
        }
        for (category, name, airstrike) in processed.airstrike_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.airstrike = airstrike.clone();
            }
        }
        for (category, name, recoil) in processed.recoil_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.recoil = recoil;
            }
        }
        for (category, name, segments) in processed.radial_fire_segments_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.radial_fire_segments = segments;
            }
        }
        for (category, name, offset) in processed.lepton_mind_control_offset_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.lepton_mind_control_offset = offset;
            }
        }
        for (category, name, prerequisite, prerequisite_override) in processed.prerequisite_states()
        {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.prerequisite = prerequisite.to_vec();
                object.prerequisite_override = prerequisite_override.to_vec();
            }
        }
        for (category, name, gunner_turrets, body, weapon_count) in processed.gunner_turret_states()
        {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.gunner = gunner_turrets.is_gunner();
                let mut retained = gunner_turrets.clone();
                // `WeaponGroupAsN` is read from the saved merged body: the
                // labels are selection inputs, not simulation state.
                retained.read_weapon_group_as(body, weapon_count);
                object.gunner_turrets = retained;
            }
        }
        for (category, name, is_gattling, stages) in processed.gattling_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.is_gattling = is_gattling;
                object.gattling_stages = *stages;
            }
        }
        if crate::rules::ares_switch::ares_way() {
            for (category, name, state) in processed.factory_owner_states() {
                if let Some(handle) = self.object_handle_by_id(category, name) {
                    let object = &mut self.object_list[handle.0 as usize];
                    object.project_factory_owners(state);
                }
            }
            for (name, state) in processed.explicit_factory_states() {
                if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                    let object = &mut self.object_list[handle.0 as usize];
                    object.project_explicit_factory(state);
                }
            }
        }
        for (category, name, references, image, crush_sound) in processed.techno_reference_states()
        {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_image_state(image);
                object.crush_sound = crush_sound.map(str::to_owned);
                references.apply_to(object);
            }
        }
        for (name, trailer) in processed.aircraft_trailer_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Aircraft, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_aircraft_trailer(trailer);
            }
        }
        for (category, name, shadow_index) in processed.voxel_shadow_states() {
            if let Some(handle) = self.object_handle_by_id(category, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.set_voxel_shadow_index(shadow_index);
            }
        }
        for (name, pips) in processed.infantry_pip_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_infantry_pips(pips);
            }
        }
        for (name, civilian) in processed.infantry_civilian_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.civilian = civilian;
            }
        }
        for (name, sparks) in processed.infantry_damage_spark_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.damage_sparks = sparks;
            }
        }
        for (name, art) in processed.infantry_art_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_infantry_art(art);
            }
        }
        for (name, bank) in processed.infantry_sequence_banks() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_infantry_sequence_bank(bank);
            }
        }
        for (name, flags) in processed.infantry_infiltration_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Infantry, name) {
                let object = &mut self.object_list[handle.0 as usize];
                object.project_infantry_infiltration(flags);
            }
        }
        self.anim_type_art_read_states = processed
            .anim_type_art_read_states()
            .map(|(name, read)| (name.to_owned(), read))
            .collect();
        self.anim_type_names.extend(
            crate::rules::native_processing::anim_type_runtime_keys(
                self.anim_type_art_read_states
                    .iter()
                    .map(|(name, _)| name.as_str()),
            )
            .map(|key| key.to_ascii_uppercase()),
        );
        self.anim_type_images = processed
            .anim_type_image_states()
            .map(|(name, image)| (name.to_owned(), image.clone()))
            .collect();
        self.anim_type_references = processed
            .anim_type_reference_states()
            .map(|(name, references)| (name.to_owned(), references.clone()))
            .collect();
        self.unit_shp_read_states = processed
            .unit_shp_read_states()
            .map(|(name, state)| (name.to_owned(), *state))
            .collect();
    }

    fn project_building_projectile_and_superweapon_states(
        &mut self,
        processed: &ProcessedRulesLayers,
    ) {
        // Building ctor45DF13 / ReadINI461225..46125D: the process-resident
        // owner retained +EF0 across reached rules passes and exact ART reads.
        // Projection receives its result; RULES Foundation is not an input.
        for (name, config) in processed.secret_lab_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.set_secret_lab(config.clone());
            }
        }
        for (name, foundation_id) in processed.building_foundation_geometries() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.foundation = foundation_id.clone();
                building.base_reservation_spacing = building
                    .base_reservation_writer_eligible()
                    .then_some(self.ai_base_spacing);
            }
        }
        if crate::rules::ares_switch::ares_way() {
            for (name, ext) in processed.building_type_ext_states() {
                if let Some(handle) = self
                    .object_category_index
                    .get(ObjectCategory::Building, name)
                {
                    let building = &mut self.object_list[handle.0 as usize];
                    building.bind_building_type_ext(ext);
                    // AIBaseNormal joins the base-reservation gate above.
                    building.base_reservation_spacing = building
                        .base_reservation_writer_eligible()
                        .then_some(self.ai_base_spacing);
                }
            }
            // Ares CompleteInitialization 1000D380 (hook 0x679CAF), once the
            // foundations above are final: a rubble pair shares one foundation.
            let foundations: HashMap<String, crate::rules::foundation::Foundation> = self
                .object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .map(|object| (object.id.to_ascii_uppercase(), object.foundation.clone()))
                .collect();
            for object in self
                .object_list
                .iter_mut()
                .filter(|object| object.category == ObjectCategory::Building)
            {
                object
                    .complete_building_type_ext(|name| foundations.get(&name.to_ascii_uppercase()));
            }
        }
        for (name, flag) in processed.building_spotlight_flags() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.has_spotlight = flag;
            }
        }
        for (name, light) in processed.building_light_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.project_building_light(light);
            }
        }
        for (name, upgrade) in processed.building_upgrade_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.project_building_upgrade(upgrade.clone());
            }
        }
        for (name, extra_power) in processed.building_extra_power_states() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.extra_power = extra_power;
            }
        }
        for (name, offset) in processed.building_target_coord_offsets() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.set_target_coord_offset(offset);
            }
        }
        for (name, location1, location2) in processed.building_half_damage_smoke_locations() {
            if let Some(handle) = self.object_handle_by_id(ObjectCategory::Building, name) {
                let building = &mut self.object_list[handle.0 as usize];
                building.set_half_damage_smoke_locations(location1, location2);
            }
        }
        // The registry processor owns native read timing and retained values;
        // the runtime definition receives that result, not another ART read.
        for (name, art, image) in processed.projectile_art_states() {
            if let Some(projectile) = self.projectile_mut(name) {
                art.apply_to(image, projectile);
            }
        }
        for (name, (airburst, shrapnel)) in processed.projectile_weapon_states() {
            if let Some(projectile) = self.projectile_mut(name) {
                projectile.airburst_weapon = airburst.map(str::to_owned);
                projectile.shrapnel_weapon = shrapnel.map(str::to_owned);
            }
        }
        for (name, (weapon, aux_building)) in processed.super_weapon_reference_states() {
            if let Some(super_weapon) = self
                .super_weapons
                .values_mut()
                .find(|super_weapon| super_weapon.id.eq_ignore_ascii_case(name))
            {
                super_weapon.weapon_type = weapon.map(str::to_owned);
                super_weapon.aux_building = aux_building.map(str::to_owned);
            }
        }
        for (name, requirements) in processed.super_weapon_building_requirements() {
            if let Some(super_weapon) = self
                .super_weapons
                .values_mut()
                .find(|super_weapon| super_weapon.id.eq_ignore_ascii_case(name))
            {
                super_weapon.building_requirements = requirements.cloned();
            }
        }
        self.phobos_super_weapon_metadata.clear();
        for (name, metadata) in processed.phobos_super_weapon_states() {
            self.phobos_super_weapon_metadata
                .insert(name.to_ascii_uppercase(), metadata);
        }
        for (name, gathering) in processed.ore_gathering_states() {
            if let Some(handle) = self.type_handle_in_category(ObjectCategory::Vehicle, name) {
                let unit = &mut self.object_list[handle.0 as usize];
                unit.project_ore_gathering(gathering);
            }
        }
        if crate::rules::ares_switch::ares_way() {
            for (name, presentation) in processed.super_weapon_presentation_states() {
                if let Some(sw) = self
                    .super_weapons
                    .values_mut()
                    .find(|sw| sw.id.eq_ignore_ascii_case(name))
                {
                    sw.presentation = presentation.clone();
                }
            }
        }
        for (name, settings) in processed.hunter_seeker_states() {
            if let Some(sw) = self
                .super_weapons
                .values_mut()
                .find(|sw| sw.id.eq_ignore_ascii_case(name))
            {
                sw.hunter_seeker = settings.cloned();
            }
        }
        for (name, delivery) in processed.unit_delivery_states() {
            if let Some(sw) = self
                .super_weapons
                .values_mut()
                .find(|sw| sw.id.eq_ignore_ascii_case(name))
            {
                sw.unit_delivery = delivery.cloned();
            }
        }
        // Equal truncated stored IDs share one projected type, which the last
        // such member's state is written to last.
        for (name, warhead) in processed.generic_super_weapon_warhead_states() {
            if let Some(settings) = self
                .super_weapons
                .values_mut()
                .find(|super_weapon| super_weapon.id.eq_ignore_ascii_case(name))
                .and_then(|super_weapon| super_weapon.generic_warhead.as_mut())
            {
                settings.warhead = warhead.map(str::to_owned);
            }
        }
        for (name, references, damage) in processed.voxel_anim_reference_states() {
            if let Some(voxel_anim) = self
                .voxel_anim_types
                .iter_mut()
                .find(|voxel_anim| voxel_anim.name.eq_ignore_ascii_case(name))
            {
                references.apply_to(voxel_anim);
                voxel_anim.damage = damage;
            }
        }
        processed.rules_type_references().apply_to(self);
        // Ares 3.0 InfantryClass_ReceiveDamage_ElectricDeath (1002C930, hook
        // 0x518744) replaces the InfDeath=5 anim, AnimTypes[1]: the RulesExt
        // InfantryElectrocuted, else Find("ELECTRO") over the live registry,
        // else AnimTypes[1]. The first death caches it; no later read
        // changes the registry, so it is resolved here.
        if crate::rules::ares_switch::ares_way() {
            let anims = processed
                .anim_type_art_read_states()
                .map(|(id, _)| id)
                .collect::<Vec<_>>();
            let key = |index| {
                crate::rules::native_processing::anim_type_runtime_key(anims.iter().copied(), index)
                    .map(|key| key.into_owned())
            };
            let electric = self
                .ares_general()
                .infantry_electrocuted()
                .map(str::to_owned)
                .or_else(|| {
                    anims
                        .iter()
                        .position(|id| id.eq_ignore_ascii_case("ELECTRO"))
                        .and_then(key)
                })
                .or_else(|| key(1));
            if electric.is_some() {
                self.general.infantry_death_anims[5] = electric;
            }
        }
    }

    /// Derive every type's [`HouseMasks`] against the current Country
    /// registry. The Rules build and [`Self::refresh_country_side_projection`]
    /// are the registry's only writers, and both end here.
    fn project_house_masks(&mut self) {
        let masks: Vec<HouseMasks> = self
            .object_list
            .iter()
            .map(|object| HouseMasks::derive(object, self))
            .collect();
        for (object, masks) in self.object_list.iter_mut().zip(masks) {
            object.project_house_masks(masks);
        }
    }

    /// The `ids` whose Type has an object of `category`. The ordered Rules
    /// processor allocates a Type for each token its factory misses, and
    /// native keeps it in the list; VERA's projection builds no object for
    /// some of them (a token with surrounding spaces) and drops them here, an
    /// approved exclusion that retail never reaches.
    pub(crate) fn ids_with_objects(&self, ids: &[String], category: ObjectCategory) -> Vec<String> {
        ids.iter()
            .filter(|id| self.object_category_index.contains(category, id))
            .cloned()
            .collect()
    }

    /// Resolved construction-yard types in the order read from `[AI] BuildConst=`.
    pub fn build_const_types(&self) -> &[String] {
        &self.build_const_types
    }

    /// Set the ordered list and its per-building membership together.
    pub fn set_build_const_types(&mut self, ids: &[String]) {
        self.build_const_types = self.ids_with_objects(ids, ObjectCategory::Building);
        for object in &mut self.object_list {
            object.build_const_eligible = false;
        }
        for id in &self.build_const_types {
            // `ids_with_objects` kept only ids this index holds.
            if let Some(handle) = self.object_category_index.get(ObjectCategory::Building, id) {
                self.object_list[handle.0 as usize].build_const_eligible = true;
            }
        }
    }

    /// Resolve Phobos' `ValueableVector<TechnoTypeClass*>` fields
    /// (`Grinding.AllowTypes`/`.DisallowTypes` and `DeployForbidTypes`) after
    /// the complete type list exists. The native parser trims each
    /// comma-separated token, skips blank/`none` and keeps only names `Find`
    /// resolves; storing raw strings would turn a typo into an empty allow
    /// list that rejects every victim or a forbid entry that never matches.
    fn bind_phobos_type_lists(&mut self) {
        let known: Vec<(String, String)> = self
            .object_list
            .iter()
            .map(|object| (object.id.to_ascii_uppercase(), object.id.clone()))
            .collect();
        let resolve = |names: &[String]| {
            let mut resolved = Vec::with_capacity(names.len());
            for name in names {
                let name = crate::rules::ini_value::strtrim_ascii(name);
                if name.is_empty() || crate::rules::ini_parser::is_native_none_type_name(name) {
                    continue;
                }
                if let Some((_, stored)) =
                    known.iter().find(|(id, _)| id.eq_ignore_ascii_case(name))
                {
                    resolved.push(stored.clone());
                }
            }
            resolved
        };
        for object in &mut self.object_list {
            if object.category == ObjectCategory::Building {
                object.grinding_allow_types = resolve(&object.grinding_allow_types);
                object.grinding_disallow_types = resolve(&object.grinding_disallow_types);
            }
            if !object.phobos_deploy_forbid_types.is_empty() {
                object.phobos_deploy_forbid_types = resolve(&object.phobos_deploy_forbid_types);
            }
        }
    }

    /// Resolve type sound readers against the startup-selected
    /// SOUNDMD registry. The processed projection retains only passes where
    /// each type existed, including the native current-ID retention order.
    /// Type defaults and Rules+208 start at -1; [AudioVisual] owns the latter.
    pub fn bind_type_sound_references<'a>(
        &mut self,
        source: impl Into<SoundReferenceSource<'a>>,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        let source = source.into();
        let ini = source.ini();
        // Original669423..6694B6, in native open/close read order. The
        // processed section already owns the reached Rules pass history.
        self.general.gui_open_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GUIOpenSound", None));
        self.general.gui_close_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GUICloseSound", None));
        self.general.disk_laser_charge_up = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "DiskLaserChargeUp", None));
        self.general.create_unit_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "CreateUnitSound", None));
        self.general.create_infantry_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "CreateInfantrySound", None));
        self.general.create_aircraft_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "CreateAircraftSound", None));
        // ReadAudioVisual 0x66b550..0x66b596 clears Rules+0x648, then reads
        // IceCrackSounds with ReadSoundList525430 over the emptied list.
        // Residual: the processed section keeps the last pass that set the
        // key, where a later pass without it empties gamemd's list.
        self.general.ice.crack_sounds =
            ini.section("AudioVisual").map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "IceCrackSounds")
            });
        // Original66A763..66A973, in native read order for these bound fields. Use the same fixed
        // registry and history-aware reader as every other bound Voc ID.
        self.general.game_closed_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GameClosed", None));
        self.general.incoming_message_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "IncomingMessage", None));
        self.general.message_char_typed_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "MessageCharTyped", None));
        self.general.system_error_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "SystemError", None));
        self.general.options_changed_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "OptionsChanged", None));
        self.general.game_forming_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GameForming", None));
        self.general.player_left_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "PlayerLeft", None));
        self.general.player_joined_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "PlayerJoined", None));
        self.general.airstrike_abort_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "AirstrikeAbortSound", None));
        self.general.airstrike_attack_voice = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "AirstrikeAttackVoice", None));
        if crate::rules::ares_switch::ares_way() {
            self.general.gate_sounds = ["GateDown", "GateUp"].map(|key| {
                ini.section("AudioVisual")
                    .and_then(|section| sounds.read_rules_reference(section, key, None))
            });
        }
        self.general.leave_bio_reactor_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "LeaveBioReactorSound", None));
        self.general.enter_bio_reactor_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "EnterBioReactorSound", None));
        self.general.enter_grinder_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "EnterGrinderSound", None));
        self.general.psychic_dominator_activate_sound =
            ini.section("AudioVisual").and_then(|section| {
                sounds.read_rules_reference(section, "PsychicDominatorActivateSound", None)
            });
        self.general.genetic_mutator_activate_sound =
            ini.section("AudioVisual").and_then(|section| {
                sounds.read_rules_reference(section, "GeneticMutatorActivateSound", None)
            });
        self.general.slaves_free_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "SlavesFreeSound", None));
        self.general.sinking_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "SinkingSound", None));
        self.general.score_anim_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "ScoreAnimSound", None));
        self.general.construction_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "Construction", None));
        self.general.building_abandoned_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "BuildingAbandonedSound", None)
        });
        if self.ra2() {
            self.general.building_drop = match source {
                SoundReferenceSource::Processed(processed) => processed.building_drop(sounds),
                #[cfg(any(test, feature = "test-support"))]
                SoundReferenceSource::Fixture(ini) => ini
                    .section("AudioVisual")
                    .and_then(|section| sounds.read_rules_reference(section, "BuildingDrop", None)),
            };
        }
        self.general.building_damage_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "BuildingDamageSound", None));
        self.general.building_repaired_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "BuildingRepairedSound", None)
        });
        self.general.spy_plane_camera = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "SpyPlaneCamera", None));
        if crate::rules::ares_switch::ares_way() {
            self.general.ares_decloak_sound = ini
                .section("AudioVisual")
                .and_then(|section| sounds.read_ares_reference(section, "DecloakSound"));
        }
        self.general.stop_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "StopSound", None));
        self.general.guard_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GuardSound", None));
        // Original66AAC0..66AB53: fixed process catalog, exact keys and
        // current-ID retention across the existing processed read history.
        self.general.radar_on = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "RadarOn", None));
        self.general.radar_off = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "RadarOff", None));
        self.general.movie_on = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "MovieOn", None));
        self.general.movie_off = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "MovieOff", None));
        // Original66A4EF..66A582 shares the retained fixed-catalog reader.
        self.general.spy_sat_activation_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "SpySatActivationSound", None)
        });
        self.general.spy_sat_deactivation_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "SpySatDeactivationSound", None)
        });
        self.general.voice_ifv_repair = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "VoiceIFVRepair", None));
        // Original ReadAudioVisual order: Start6696C0, End66970A, Add669B25.
        // The processed section owns pass history; the fixed catalog owns IDs.
        self.general.start_planning_mode_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "StartPlanningModeSound", None)
        });
        self.general.end_planning_mode_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "EndPlanningModeSound", None));
        self.general.add_planning_mode_command_sound =
            ini.section("AudioVisual").and_then(|section| {
                sounds.read_rules_reference(section, "AddPlanningModeCommandSound", None)
            });
        // Original669BA8, after Add669B25 in the same AudioVisual pass.
        self.general.place_beacon_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "PlaceBeaconSound", None));
        self.general.time_warp_out_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "LetsDoTheTimeWarpOutAgain", None)
        });
        self.general.time_warp_in_sound = ini.section("AudioVisual").and_then(|section| {
            sounds.read_rules_reference(section, "LetsDoTheTimeWarpInAgain", None)
        });
        self.general.cheer_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "CheerSound", None));
        self.general.scatter_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "ScatterSound", None));
        self.general.scold_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "ScoldSound", None));
        // RulesClass::ReadAudioVisual66AD24..66AD56: ReadString128 then
        // VocFind7514D0; unknown later passes retain the previous resolved ID.
        self.general.generic_click_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "GenericClick", None));
        // Original RulesClass::ReadAudioVisual669CE2..669D68 resolves
        // +228/+22C through ReadString128/VocFind7514D0, independently of
        // ReadGeneral. Reuse the fixed-catalog/pass-history owner, including
        // invalid later reads retaining their previous IDs (ctor66596A/70=-1).
        self.general.upgrade_veteran_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "UpgradeVeteranSound", None));
        self.general.upgrade_elite_sound = ini
            .section("AudioVisual")
            .and_then(|section| sounds.read_rules_reference(section, "UpgradeEliteSound", None));
        // WeaponTypeClass::ReadINI @ `0x00772080` calls
        // CCINIClass::ReadSoundList @ `0x00525430` for Report/DownReport at
        // `0x00772394`/`0x0077241A`; use its shared catalog/list owner.
        for weapon in &mut self.weapon_types {
            let section = ini.section(&weapon.id);
            weapon.report = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "Report")
            });
            weapon.down_report = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "DownReport")
            });
            // WeaponTypeExt LoadFromINIFile10055520: NullableIdx<Voc>
            // 1000E9D0 reads of the custom Ivan bomb's two cues.
            if crate::rules::ares_switch::ares_way() {
                weapon.ares_ivan_bomb.ticking_sound = section.and_then(|section| {
                    sounds.read_ares_reference(section, "IvanBomb.TickingSound")
                });
                weapon.ares_ivan_bomb.attach_sound = section.and_then(|section| {
                    sounds.read_ares_reference(section, "IvanBomb.AttachSound")
                });
            }
        }
        for sw in self.super_weapons.values_mut() {
            let section = ini.section(&sw.id);
            if crate::rules::ares_switch::ares_way() {
                // SWTypeExt::LoadFromINI10033522 -> NullableIdx<Voc>
                // 1000E9D0: successful names/none set presence; unknown
                // retains. Read against fixed SOUNDMD, in rules-pass order.
                sw.presentation.sound =
                    section.and_then(|section| sounds.read_ares_reference(section, "SW.Sound"));
                // 10033538: SW.ActivationSound, the same NullableIdx<Voc> read.
                sw.presentation.activation_sound = section
                    .and_then(|section| sounds.read_ares_reference(section, "SW.ActivationSound"));
            }
            // Original6CEB74..6CEBD8 keeps each current Voc ID when
            // ReadString128 or FindIndex7514D0 finds no replacement.
            sw.special_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "SpecialSound", None));
            sw.start_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "StartSound", None));
            if crate::rules::ares_switch::ares_way()
                && let Some(delivery) = sw.unit_delivery.as_mut()
            {
                // Ares NullableIdx<VocClass>: unknown retains the previous
                // resolved cue; an explicit none sentinel clears it. The
                // retained type INI owns the ordered read history.
                delivery.activation_sound = section
                    .and_then(|section| sounds.read_ares_reference(section, "SW.ActivationSound"))
                    .flatten();
            }
        }
        // WarheadTypeExt ReadINI10051D80: DieSound.Override/VoiceDie.Override
        // are NullableIdx<Voc> 1000E9D0 reads against the fixed SOUNDMD.
        for warhead in &mut self.warhead_types {
            let section = ini.section(&warhead.id);
            if let Some(ares) = warhead.ares_rules_mut() {
                ares.combat_mut().bind_sound_overrides(section, sounds);
            }
        }
        let phobos = self.phobos();
        let type_array_indices = &self.type_array_indices;
        for object in &mut self.object_list {
            let section = match source {
                SoundReferenceSource::Processed(processed) => type_array_indices
                    .get(object.category, &object.id)
                    .and_then(|index| processed.techno_type_read_section(object.category, index)),
                #[cfg(any(test, feature = "test-support"))]
                SoundReferenceSource::Fixture(ini) => ini.section(&object.id),
            };
            object.bind_scalar_sound_references(section, sounds);
            object.bind_deploy_voice_references(section, sounds);
            object.bind_order_voice_references(section, sounds, phobos);
            object.voice_select = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "VoiceSelect")
            });
            object.voice_select_enslaved = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "VoiceSelectEnslaved")
            });
            object.voice_select_deactivated = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "VoiceSelectDeactivated")
            });
            object.move_sound = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "MoveSound")
            });
            object.voice_special_attack = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "VoiceSpecialAttack")
            });
            object.voice_feedback = section.map_or_else(Vec::new, |section| {
                sounds.read_rules_sound_list(section, "VoiceFeedback")
            });
            if object.category == crate::rules::object_type::ObjectCategory::Building {
                // Phobos `Grinding.Sound` is a ValueableIdx<VocClass>: bind it
                // through the sound registry so an unknown name keeps the
                // previous valid value. The native parser drops `Key=` with
                // an empty value before rules see it, so blank cannot reset.
                object.grinding_sound = section.and_then(|section| {
                    sounds.read_rules_reference(section, "Grinding.Sound", None)
                });
                object.buildup_sound = section
                    .and_then(|section| sounds.read_rules_reference(section, "BuildupSound", None));
                // BuildingType46088F/4608DD read WorkingSound (+0xE80) and
                // NotWorkingSound (+0xE84) the same way.
                object.working_sound = section
                    .and_then(|section| sounds.read_rules_reference(section, "WorkingSound", None));
                object.not_working_sound = section.and_then(|section| {
                    sounds.read_rules_reference(section, "NotWorkingSound", None)
                });
            }
            object.sinking_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "SinkingSound", None));
            object.voice_sinking = section
                .and_then(|section| sounds.read_rules_reference(section, "VoiceSinking", None));
            // TechnoType712FEC reads VoiceFalling (+0x54C) the same way.
            object.voice_falling = section
                .and_then(|section| sounds.read_rules_reference(section, "VoiceFalling", None));
            // InfantryType524193 reads VoiceComment (+0xE88) through
            // ReadSoundList525430; no other type class reads the key.
            if object.category == crate::rules::object_type::ObjectCategory::Infantry {
                object.voice_comment = section.map_or_else(Vec::new, |section| {
                    sounds.read_rules_sound_list(section, "VoiceComment")
                });
            }
            // TechnoType7133BA reads TurretRotateSound (+0x560) through
            // ReadString128 and Voc7514D0 for every techno type; the key is not
            // category-gated even though only buildings consume it.
            object.turret_rotate_sound = section.and_then(|section| {
                sounds.read_rules_reference(section, "TurretRotateSound", None)
            });
            // TechnoType7138D1/71390D read ActivateSound (+0x5A8) and
            // DeactivateSound (+0x5AC) the same way, for every techno type.
            object.activate_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "ActivateSound", None));
            object.deactivate_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "DeactivateSound", None));
            // ObjectType5F93C1 reads AmbientSound (+0x1F4) the same way, for
            // every object type.
            object.ambient_sound = section
                .and_then(|section| sounds.read_rules_reference(section, "AmbientSound", None));
            if object.category == crate::rules::object_type::ObjectCategory::Infantry {
                // Infantry52440B then524447: missing/empty/unregistered names
                // keep the prior signed ID across the existing processed passes.
                object.enter_water_sound = section.and_then(|section| {
                    sounds.read_rules_reference(section, "EnterWaterSound", None)
                });
                object.leave_water_sound = section.and_then(|section| {
                    sounds.read_rules_reference(section, "LeaveWaterSound", None)
                });
                // ReadSequenceData (`0x0052403F`) resolves each pair through
                // VocClass::FindByName (`0x007514D0`, first _strcmpi match).
                object.bind_sequence_sounds(sounds);
            }
            if phobos {
                // Phobos `TechnoTypeExt::SellSound` (`Ext/TechnoType/Body.cpp:846`)
                // and `VoiceCreated` (`:853`): nullable `VocClass` indices
                // resolved against SOUNDMD after the type readers ran,
                // replaying every projected rules pass.
                object.phobos_techno_extras.sell_sound =
                    sounds.read_phobos_nullable_reference(section, "SellSound");
                object.phobos_techno_extras.voice_created =
                    sounds.read_phobos_nullable_reference(section, "VoiceCreated");
            }
        }
        self.rebuild_sound_names();
    }

    pub(crate) fn bind_terrain_type_sound_references(
        &mut self,
        processed: &ProcessedRulesLayers,
        sounds: &crate::rules::sound_ini::SoundRegistry,
    ) {
        for (name, section) in processed.terrain_type_read_sections() {
            if let Some(terrain) = self
                .terrain_object_types
                .get_mut(&name.to_ascii_uppercase())
            {
                terrain.bind_sound_references(section, sounds);
            }
        }
    }

    /// Resolve Ares refusal cues through the same fixed EVAMD catalog that
    /// owns process playback. The retained INI body supplies each read pass.
    /// Only Rules read the Ares way (`ares_switch::ares_way`) have them.
    pub fn bind_type_eva_references(
        &mut self,
        ini: &IniFile,
        eva: &crate::rules::sound_ini::EvaRegistry,
    ) {
        if crate::rules::ares_switch::ares_way() {
            for sw in self.super_weapons.values_mut() {
                // LoadFromINI10033370 reads these ValueableIdx<VoxClass> in this
                // order after Ready/Activated/Detected; neither has a handler
                // Initialize write. Ctor10031460: Impatient -1, SelectTarget
                // and InsufficientFunds FindIndex of their literal names.
                sw.impatient_eva =
                    eva.read_rules_reference(ini.section(&sw.id), "EVA.Impatient", "");
                sw.insufficient_funds_eva = eva.read_rules_reference(
                    ini.section(&sw.id),
                    "EVA.InsufficientFunds",
                    "EVA_InsufficientFunds",
                );
                sw.select_target_eva = eva.read_rules_reference(
                    ini.section(&sw.id),
                    "EVA.SelectTarget",
                    "EVA_SelectTarget",
                );
            }
            for object in &mut self.object_list {
                // TypeExt LoadFromINI1003DFB0 reads both ValueableIdx<VoxClass>
                // after the promotion sounds; Initialize1003DEC0 seeds each with
                // FindIndex("EVA_UnitPromoted").
                let section = ini.section(&object.id);
                object.bind_promotion_eva([
                    eva.read_rules_reference(section, "EVA.VeteranPromoted", "EVA_UnitPromoted"),
                    eva.read_rules_reference(section, "EVA.ElitePromoted", "EVA_UnitPromoted"),
                ]);
                // EVA.Lost, read before those; Initialize1003DEC0 seeds
                // FindIndex("EVA_UnitLost") for every type but a building.
                let building =
                    object.category == crate::rules::object_type::ObjectCategory::Building;
                object.bind_unit_lost_eva(eva.read_rules_reference(
                    section,
                    "EVA.Lost",
                    if building { "" } else { "EVA_UnitLost" },
                ));
                // BuildingTypeExt LoadFromINIFile 1000DD40 reads LostEvaEvent;
                // the Initialize of 1000DCF0 seeds FindIndex("EVA_TechBuildingLost").
                if object.category == crate::rules::object_type::ObjectCategory::Building {
                    object.bind_lost_eva(eva.read_rules_reference(
                        section,
                        "LostEvaEvent",
                        "EVA_TechBuildingLost",
                    ));
                }
            }
        }
        if self.phobos() {
            for object in &mut self.object_list {
                // Phobos `TechnoTypeExt::EVA.Sold` (`Ext/TechnoType/Body.cpp:844`):
                // a nullable `[DialogList]` index resolved against the fixed
                // catalog after the type readers ran.
                let resolved =
                    eva.read_phobos_nullable_reference(ini.section(&object.id), "EVA.Sold");
                object.bind_phobos_eva_sold(resolved);
            }
        }
    }

    /// Parse a complete RuleSet from a rules.ini IniFile.
    ///
    /// Loads all type registries, individual object sections, and any
    /// weapons/warheads referenced by those objects. Missing sections
    /// are logged as warnings but don't cause errors — RA2's rules.ini
    /// sometimes references sections that don't exist.
    pub fn from_ini(ini: &IniFile) -> Result<Self, RulesError> {
        Self::from_rules_layers(&RulesLayerStack::new(ini.clone()))
    }

    /// The rules an empty `RULESMD.INI` reads to: every key at its reader
    /// default and no types. Fixtures that exercise no rules data pass it
    /// where the game passes the scenario's rules.
    #[cfg(any(test, feature = "test-support"))]
    pub fn empty_for_test() -> &'static RuleSet {
        // One for each Rules-reading mode (`ares_switch::ares_way`).
        static EMPTY: [std::sync::OnceLock<RuleSet>; 2] =
            [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
        EMPTY[usize::from(crate::rules::ares_switch::ares_way())].get_or_init(|| {
            RuleSet::from_ini(&IniFile::from_str("")).expect("an empty rules INI reads")
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini_with_fixed_art_and_sounds_for_test(
        ini: &IniFile,
        art: &IniFile,
        sound_names: &[&str],
    ) -> Result<Self, RulesError> {
        let mut catalog = String::from("[SoundList]\n");
        for (index, name) in sound_names.iter().enumerate() {
            catalog.push_str(&format!("{index}={name}\n"));
        }
        let mut owner =
            crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
                ini.clone(),
                None,
                art.clone(),
                std::sync::Arc::new(crate::rules::sound_ini::SoundRegistry::from_ini(
                    &IniFile::from_str(&catalog),
                )),
                std::sync::Arc::default(),
            )?;
        owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::Campaign(None),
                &IniFile::empty(),
            )
            .map(|loaded| loaded.into_parts().0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini_with_fixed_art_for_test(
        ini: &IniFile,
        art: &IniFile,
    ) -> Result<Self, RulesError> {
        Self::from_processed_rules(&RulesLayerStack::new(ini.clone()).process_with_fixed_art(art)?)
    }

    /// [`Self::from_ini`] with the type sounds bound, as production binds
    /// them, against a SOUNDMD `[SoundList]` of `sound_names`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini_with_sounds_for_test(
        ini: &IniFile,
        sound_names: &[&str],
    ) -> Result<Self, RulesError> {
        Self::from_ini_with_fixed_art_and_sounds_for_test(ini, &IniFile::empty(), sound_names)
    }

    fn from_projected_ini(
        processed: &ProcessedRulesLayers,
        country_side_registry: ProjectedCountrySideRegistry,
    ) -> Result<Box<Self>, RulesError> {
        let ini = processed.ini();
        let production: ProductionRules = ProductionRules::from_ini(ini);
        let mut general: GeneralRules = GeneralRules::from_ini(ini);
        (general.drain_money_frame_delay, general.drain_money_amount) =
            processed.drain_money_controls();
        general.attack_cursor_on_disguise = processed.attack_cursor_on_disguise();
        general.allow_shrouded_subterannean_moves = processed.allow_shrouded_subterannean_moves();
        general.tree_strength = processed.tree_strength();
        general.threat_coefficient_defaults = processed.threat_coefficient_defaults();
        general.bomb_ticking_sound = processed.bomb_ticking_sound().map(str::to_owned);
        general.bomb_attach_sound = processed.bomb_attach_sound().map(str::to_owned);
        general.psychic_reveal_activate_sound =
            processed.psychic_reveal_activate_sound().map(str::to_owned);
        let [gui_build, gui_tab, building_slam, building_drop] = processed.ui_sounds();
        general.gui_build_sound = gui_build.map(str::to_owned);
        general.gui_tab_sound = gui_tab.map(str::to_owned);
        general.building_slam = building_slam.map(str::to_owned);
        general.building_drop = building_drop.map(str::to_owned);
        let (_, color_indexes) = processed.color_add_state();
        general.laser_target_color = color_indexes.laser_target_color();
        general.iron_curtain_color = color_indexes.iron_curtain_color();
        general.berserk_color = color_indexes.berserk_color();
        general.force_shield_color = color_indexes.force_shield_color();
        // `RulesClass::ReadAI`'s ReadInt (`0x00673D7E`, Rules+0x1460), within
        // VERA's bound.
        let ai_base_spacing = ini
            .section_or_empty("AI")
            .read_int("AIBaseSpacing", 1)
            .clamp(-AI_BASE_SPACING_LIMIT, AI_BASE_SPACING_LIMIT);
        // Original-RA2 `[AI]` ore-scan radii (game.exe 0x0064D005/0x0064D025,
        // ReadLepton 0x00469AE0 into RulesClass+0x13E0/+0x13E4 over the
        // constructor's 0x600/0x2000). Only RA2 Mode reads them.
        let tiberium_near_scan = ini
            .section_or_empty("AI")
            .read_range("TiberiumNearScan", 0x600);
        let tiberium_far_scan = ini
            .section_or_empty("AI")
            .read_range("TiberiumFarScan", 0x2000);
        // Original-RA2 `[General] HarvestersPerRefinery=`: game.exe's
        // ReadGeneral reads one int (`0x0064B08D..0x0064B0A6`) into
        // RulesClass+0x1414 (constructor 2), where gamemd reads a difficulty
        // list. Read in RA2 Mode only.
        let ra2_harvesters_per_refinery = if crate::util::ra2_launch::enabled() {
            ini.section_or_empty("General")
                .read_int("HarvestersPerRefinery", 2)
        } else {
            2
        };
        // `DifficultyClass::ReadINI_IntVector @ 0x00475D70`, reached by
        // `RulesClass::ReadGeneral` for AISlaveMinerNumber
        // `0x00670585..0x006705B7`, AIExtraRefineries `0x006705F9..0x0067062A`
        // and the three BaseDefenseCounts vectors `0x00670013..0x006700BE`.
        let parse_difficulty_vector = |key: &str| {
            ini.section_or_empty("General")
                .read_int_list(key)
                .unwrap_or_default()
        };
        let ai_slave_miner_number = parse_difficulty_vector("AISlaveMinerNumber");
        let ai_extra_refineries = parse_difficulty_vector("AIExtraRefineries");
        let allied_base_defense_counts = parse_difficulty_vector("AlliedBaseDefenseCounts");
        let soviet_base_defense_counts = parse_difficulty_vector("SovietBaseDefenseCounts");
        let third_base_defense_counts = parse_difficulty_vector("ThirdBaseDefenseCounts");
        // Original RA2 hardcodes these three difficulty vectors in game.exe and
        // does not print them into rules.ini (YR moved them to rulesmd.ini with
        // the "formerly hardcoded" comment). With no INI value VERA would build
        // empty vectors -> BasePlan preflight fails -> MCV deploy is refused and
        // the AI never leaves its opening lull. Only the RA2 launch profile
        // substitutes the native hardcoded values; YR data always carries the
        // keys, so the YR path is untouched.
        let (ai_slave_miner_number, ai_extra_refineries, third_base_defense_counts) =
            if crate::util::ra2_launch::enabled() {
                (
                    if ai_slave_miner_number.is_empty() {
                        vec![4, 3, 2]
                    } else {
                        ai_slave_miner_number
                    },
                    if ai_extra_refineries.is_empty() {
                        vec![2, 1, 0]
                    } else {
                        ai_extra_refineries
                    },
                    if third_base_defense_counts.is_empty() {
                        vec![25, 22, 6]
                    } else {
                        third_base_defense_counts
                    },
                )
            } else {
                (
                    ai_slave_miner_number,
                    ai_extra_refineries,
                    third_base_defense_counts,
                )
            };
        // gamemd-derived: `RulesClass::Constructor @ 0x00666922` stores 20 at
        // +0xE0C; `RulesClass::ReadGeneral @ 0x006701D9..0x006701FE` reads the
        // signed `AINavalYardAdjacency=` override.
        let ai_naval_yard_adjacency = ini
            .section_or_empty("General")
            .read_int("AINavalYardAdjacency", 20);
        let initial_veteran = ini
            .section_or_empty("SpecialFlags")
            .read_bool("InitialVeteran", false);
        let terrain_rules: TerrainRules = processed.terrain_rules().clone();
        let tiberium_types = TiberiumTypeRegistry::from_processed_rules(processed);
        let bridge_rules: BridgeRules = BridgeRules::from_ini(ini);
        let crate_rules = CrateRules::default();
        // Overwritten from the processed layers by the two callers above; the
        // projection path has no `[Powerups]` accumulator of its own.
        let powerups = crate::rules::powerups::PowerupTable::default();
        let garrison_rules: GarrisonRules = GarrisonRules::from_ini(ini);
        // `RulesClass::ReadWallModel` 0x0066D1F0 (body 0x0066D1F0-0x0066D262)
        // leaves the constructor value (0, from 0x00667825) in place when
        // `[WallModel]` is absent: 0x0066D20E passes the current
        // `[ESI+0x1850]` as the default and 0x0066D22E stores the answer back.
        let allied_wall_transparency: bool = ini
            .section_or_empty("WallModel")
            .read_bool("AlliedWallTransparency", false);
        let elevation_model = ElevationModel::from_ini(ini);
        let radiation: RadiationRules = RadiationRules::from_ini(ini);
        let insignia_types = processed.insignia_types().cloned().unwrap_or_default();
        let phobos_draw_globals = crate::rules::insignia_type::PhobosDrawGlobals::from_ini(ini);
        let (shield_types, shield_globals) = {
            let shield_types = processed.shield_types().cloned().unwrap_or_default();
            log::info!(
                "Phobos shield types: [{}]",
                shield_types.names().collect::<Vec<_>>().join(", ")
            );
            (
                shield_types,
                crate::rules::phobos_shields::ShieldGlobals::from_ini(ini),
            )
        };
        let (digital_display_types, digital_display_globals) = {
            let digital_display_types = processed
                .digital_display_types()
                .cloned()
                .unwrap_or_default();
            log::info!(
                "Phobos digital display types: [{}]",
                digital_display_types.names().collect::<Vec<_>>().join(", ")
            );
            (
                digital_display_types,
                crate::rules::digital_display::DigitalDisplayGlobals::from_ini(ini),
            )
        };
        let kratos_health_text_globals =
            crate::rules::kratos_health_text::KratosHealthTextGlobals::from_ini(ini);
        let kratos_damage_text_globals =
            crate::rules::kratos_damage_text::KratosDamageTextGlobals::from_ini(ini);
        let kratos_damage_text_disabled = kratos_damage_text_globals.disabled();
        let kratos_damage_text_default = kratos_damage_text_globals.default_warhead().clone();
        let kratos_building_range_globals =
            crate::rules::kratos_building_range::KratosBuildingRangeGlobals::from_ini(ini);
        let kratos_aircraft_attitude_globals =
            crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeGlobals::from_ini(ini);
        let (attach_effect_types, attach_effect_globals) = {
            let attach_effect_types = processed.attach_effect_types().cloned().unwrap_or_default();
            log::info!(
                "Phobos attach effect types: [{}]",
                attach_effect_types.names().collect::<Vec<_>>().join(", ")
            );
            (
                attach_effect_types,
                crate::rules::attach_effect::AttachEffectGlobals::from_ini(ini),
            )
        };
        let placement_preview_globals =
            crate::rules::phobos_placement_preview::PlacementPreviewGlobals::from_ini(ini);
        let kratos_attach_effect_types = processed
            .kratos_attach_effect_types()
            .cloned()
            .unwrap_or_default();
        if !kratos_attach_effect_types.types().is_empty() {
            log::info!(
                "Kratos attach effect types: [{}]",
                kratos_attach_effect_types
                    .types()
                    .iter()
                    .map(|entry| entry.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let radiation = {
            let mut radiation = radiation;
            radiation.radiation_types = processed.radiation_types().cloned().unwrap_or_default();
            // The catalog is the only rules state a mod names by list, so
            // report it once per load: a missing entry then shows up here
            // instead of as an unchanged radiation field.
            log::info!(
                "Phobos radiation types: [{}]",
                radiation
                    .radiation_types
                    .names()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            radiation
        };
        let radar_event_config: RadarEventConfig = RadarEventConfig::from_ini(ini);
        let countries = country_side_registry.rules;
        #[cfg(feature = "phobos")]
        let side_gdi_positions: Vec<bool> = country_side_registry
            .side_ids
            .iter()
            .enumerate()
            .map(|(index, name)| {
                ini.section(name).map_or(index == 0, |section| {
                    section.read_bool("Sidebar.GDIPositions", index == 0)
                })
            })
            .collect();
        let side_weeds_counter: Vec<crate::rules::phobos_weeds_counter::WeedsCounterSideSettings> =
            country_side_registry
                .side_ids
                .iter()
                .map(|name| {
                    ini.section(name)
                    .map(
                        crate::rules::phobos_weeds_counter::WeedsCounterSideSettings::from_section,
                    )
                    .unwrap_or_default()
                })
                .collect();
        let sw_sidebar = crate::rules::phobos_sw_sidebar::SuperWeaponSidebarGlobals::from_ini(ini);
        #[cfg(feature = "phobos")]
        let selection_flash =
            crate::rules::phobos_selection_flash::SelectionFlashGlobals::from_ini(ini);
        let fly_no_wobbles = crate::rules::phobos_switch::phobos_read(|| {
            ini.section("AudioVisual")
                .and_then(|section| section.read_phobos_nullable_bool("FlyNoWobbles", None))
        });
        let aircraft_firing_force_scatter = crate::rules::phobos_switch::phobos_read(|| {
            ini.section("General").map_or(true, |section| {
                section.read_bool("AircraftFiringForceScatter", true)
            })
        });
        let power_plant_enhancer =
            crate::rules::phobos_power_plant_enhancer::PowerPlantEnhancerGlobals::from_ini(ini);
        let phobos_airburst = crate::rules::phobos_airburst::PhobosAirburstGlobals::from_ini(ini);
        let phobos_globals = crate::rules::phobos_globals::PhobosGlobals::from_ini(ini);
        let phobos_visuals = crate::rules::phobos_globals::PhobosVisuals::from_ini(ini);
        let phobos_promote_globals =
            crate::rules::phobos_promote::PhobosPromoteGlobals::from_ini(ini);
        let side_sw_sidebar_art: Vec<
            crate::rules::phobos_sw_sidebar::SuperWeaponSidebarSideArt,
        > = country_side_registry
            .side_ids
            .iter()
            .map(|name| {
                ini.section(name)
                    .map(|section| {
                        crate::rules::phobos_switch::phobos_read(|| {
                            crate::rules::phobos_sw_sidebar::SuperWeaponSidebarSideArt::from_section(
                                section,
                            )
                        })
                    })
                    .unwrap_or_default()
            })
            .collect();
        let mut color_schemes = crate::rules::color_scheme::parse_color_schemes(ini);
        // Product extension: the lobby's colours beyond YR's eight. The mode
        // appends the built-in ones `[Colors]` leaves out, so the ramps below
        // and every other scheme consumer hold them.
        let skirmish_color_mode =
            crate::rules::skirmish_colors::SkirmishColorMode::from_ini(ini, &mut color_schemes);
        let (anim_remap_default_color_scheme, anim_remap_use_invoker_fallback) =
            crate::rules::phobos_switch::phobos_read(|| {
                let audio_visual = ini.section_or_empty("AudioVisual");
                let scheme = audio_visual
                    .read_name("AnimRemapDefaultColorScheme", 2048)
                    .and_then(|name| {
                        crate::rules::color_scheme::scheme_entry_by_name(&color_schemes, name)
                    })
                    .filter(|&index| index < usize::from(crate::rules::house_colors::NO_REMAP.0))
                    .map_or(crate::rules::house_colors::HouseColorIndex(0), |index| {
                        crate::rules::house_colors::HouseColorIndex(index as u8)
                    });
                let fallback = audio_visual.read_phobos_bool("AnimRemapUseInvokerFallback", false);
                (scheme, fallback)
            });
        let house_color_ramps =
            crate::rules::house_colors::HouseColorRamps::from_schemes(&color_schemes);
        // VERA's team-colour view (Alt+T) draws enemies by team; the palette
        // comes from the same lobby colours, so a mod's [Colors] decides it.
        let enemy_team_palette = crate::rules::team_colors::EnemyTeamPalette::from_rules(
            skirmish_color_mode,
            &color_schemes,
        );
        log::info!(
            "VERA team colours: {} warm colour(s) for enemy teams",
            enemy_team_palette.entries().len()
        );
        let color_add = processed.color_add_state().0.clone();

        let ParsedObjectRegistries {
            object_list,
            object_index,
            object_category_index,
            type_array_indices,
            infantry_ids,
            vehicle_ids,
            aircraft_ids,
            building_ids,
        } = parse_object_type_registries(
            ini,
            &general.jumpjet_defaults,
            &kratos_health_text_globals,
            &kratos_building_range_globals,
            &kratos_aircraft_attitude_globals,
            ai_base_spacing,
        );
        let (weapons, weapon_types) = parse_weapon_types(processed, ini);
        let (warheads, mut warhead_types) = parse_warhead_types(ini, &kratos_damage_text_globals);
        let (projectiles, projectile_types, default_projectile, default_projectile_fallback) =
            parse_projectile_types(ini, &weapon_types);
        let (ares_super_weapon_metadata, super_weapons, super_weapon_order) =
            parse_superweapon_types(ini, processed, general.psychic_reveal_radius);
        // Parse [CombatDamage] defaults (particle-system fallbacks).
        let mut combat_damage: CombatDamageDefaults = ini
            .section("CombatDamage")
            .map(CombatDamageDefaults::from_ini_section)
            .unwrap_or_default();
        let kratos_ai_attack_friendlies = ini
            .section("CombatDamage")
            .map(crate::rules::kratos_ai_attack_friendlies::KratosAiAttackFriendlies::read)
            .unwrap_or_default();
        let kratos_debris = crate::rules::kratos_debris::KratosDebrisRules::read(ini);
        let kratos_base_normal = ini
            .section("CombatDamage")
            .map(crate::rules::kratos_base_normal::KratosBaseNormal::read)
            .unwrap_or_default();

        // [CombatDamage] IonCannonWarhead, C4Warhead and CrushWarhead: the
        // ordered Process owner's, published by from_processed_rules.
        let bridge_warheads = crate::rules::bridge_warheads::BridgeWarheads::default();

        let mut mind_control = crate::rules::mind_control_rules::MindControlRules::from_ini(
            ini,
            processed.mind_control_attack_line_frames(),
        );
        let [capture, release, overload] = processed.mind_control_sounds();
        mind_control.mind_control_sound = capture.map(str::to_owned);
        mind_control.mind_cleared_sound = release.map(str::to_owned);
        mind_control.overload_sound = overload.map(str::to_owned);

        // [General] rocket blocks + [CombatDamage] missile warheads, retained
        // pass by pass by the ordered Process owner.
        let missile_spawn = processed.missile_spawn().clone();

        let c4_delay = ini
            .section_or_empty("CombatDamage")
            .read_double("C4Delay", 0.03);

        // Per-mission behaviour table from the [<MissionName>] sections.
        let mission_control = MissionControl::from_ini(ini);

        // Parse [TerrainTypes] registry → per-type sections (TIBTRE01, TREE01, etc.).
        let terrain_object_types: HashMap<String, TerrainObjectType> = processed
            .terrain_type_projections()
            .map(|terrain| (terrain.name.to_ascii_uppercase(), terrain))
            .collect();
        log::info!(
            "TerrainTypes: {} loaded ({} with SpawnsTiberium=yes)",
            terrain_object_types.len(),
            terrain_object_types
                .values()
                .filter(|t| t.spawns_tiberium)
                .count(),
        );

        // Preserve actual allocations and per-pass bindings, including
        // constructor-only particles reached through HoldsWhat/NextParticle.
        let particle_types = processed.particle_type_projections().collect::<Vec<_>>();
        let (particle_system_types, particle_system_types_by_name) =
            parse_particle_system_types(processed);
        let (voxel_anim_types, voxel_anim_types_by_name) = parse_voxel_anim_types(processed);

        log::info!(
            "RuleSet loaded: {} objects ({} inf, {} veh, {} air, {} bld), \
             {} weapons, {} warheads, {} projectiles, \
             {} particle types, {} particle system types",
            object_list.len(),
            infantry_ids.len(),
            vehicle_ids.len(),
            aircraft_ids.len(),
            building_ids.len(),
            weapons.len(),
            warheads.len(),
            projectiles.len(),
            particle_types.len(),
            particle_system_types.len()
        );

        // Lockstep invariant: `lookup_ci`'s case-insensitive scan is deterministic
        // only if no two stored type names are equal ignoring case. The original
        // engine's case-insensitive find-or-allocate merges case-duplicate names,
        // guaranteeing this for valid data; assert it in debug so a malformed INI
        // surfaces loudly instead of desyncing silently in lockstep. Compiled out
        // of release, so normal play pays nothing.
        #[cfg(debug_assertions)]
        {
            let check_unique_ci = |label: &str, keys: Vec<&String>| {
                let mut lowered: Vec<String> =
                    keys.iter().map(|k| k.to_ascii_lowercase()).collect();
                lowered.sort();
                for pair in lowered.windows(2) {
                    debug_assert_ne!(
                        pair[0], pair[1],
                        "{label}: type names collide ignoring case ({:?}) — breaks deterministic lookup",
                        pair[0]
                    );
                }
            };
            // Objects merge case-duplicates at insert (find-or-allocate), so the
            // uppercase-keyed index can't hold a case-collision by construction.
            check_unique_ci("weapons", weapons.keys().collect());
            check_unique_ci("warheads", warheads.keys().collect());
            check_unique_ci("projectiles", projectiles.keys().collect());
            check_unique_ci("super_weapons", super_weapons.keys().collect());
        }

        // Product extension: commander personalities ([AIPersonalities]). The
        // registry walk stays here so the stored-ID projection has one owner;
        // without the section the catalog is empty and nothing else changes.
        //
        // `Country=` is the only filter a personality is written with, at
        // `rules.ini`'s `Owner=` granularity: exact `[Countries]` keys, matched
        // against the house's own country name. Nothing here needs the country
        // or side tables, which is what lets a mod's own country take part
        // without registering anything.
        let personalities = crate::rules::personality::parse_personalities(
            ini,
            &parse_registry(ini, "AIPersonalities"),
        );

        // Phobos `RulesExt::Read` (`Ext/Rules/Body.cpp`): `[AITargetTypes]`
        // keys in INI order, each a comma-separated type-name list. A value
        // with no names contributes an empty list and admits no target.
        let ai_target_types = ini
            .section("AITargetTypes")
            .map(|section| {
                section
                    .raw_entries()
                    .map(|(_, value)| {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned)
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();

        let anim_type_names = project_warhead_post_reads(
            ini,
            processed,
            &mut general,
            &mut combat_damage,
            &mut warhead_types,
        );
        let mut rules = Box::new(RuleSet {
            object_list,
            object_index,
            serial: next_rule_set_serial(),
            sound_names: Default::default(),
            object_category_index,
            native_techno_type_order: Vec::new(),
            ares_techno_type_first: LookupMap::default(),
            type_array_indices,
            weapons,
            weapon_types,
            weapon_array: Vec::new(),
            warheads,
            warhead_types,
            projectiles,
            projectile_types,
            default_projectile,
            default_projectile_fallback,
            countries,
            country_ids: country_side_registry.country_ids,
            country_indices: country_side_registry.country_indices,
            country_name_indices: country_side_registry.country_name_indices,
            side_ids: country_side_registry.side_ids,
            personalities,
            commander_feedback: crate::rules::personality::parse_commander_feedback(ini),
            vera_ai: crate::rules::vera_ai::VeraAiRules::built_in(),
            end_game_screens: crate::rules::end_game::parse_end_game_screens(
                ini,
                &parse_registry(ini, "EndGameScreens"),
            ),
            #[cfg(feature = "phobos")]
            side_gdi_positions,
            side_weeds_counter,
            sw_sidebar,
            #[cfg(feature = "phobos")]
            selection_flash,
            fly_no_wobbles,
            aircraft_firing_force_scatter,
            power_plant_enhancer,
            phobos_airburst,
            phobos_globals,
            phobos_visuals,
            phobos_promote_globals,
            side_sw_sidebar_art,
            side_extensions: country_side_registry.side_extensions,
            side_indices: country_side_registry.side_indices,
            country_sides: country_side_registry.country_sides,
            ai_target_types,
            color_schemes,
            anim_remap_default_color_scheme,
            anim_remap_use_invoker_fallback,
            enemy_team_palette,
            house_color_ramps,
            color_add,
            production,
            general,
            reveal_trigger_radius: ini
                .section_or_empty("General")
                .read_int("RevealTriggerRadius", 5),
            ai_base_spacing,
            // The ordered Rules processor publishes these lists
            // (`rules_type_references`).
            shipyard_types: Vec::new(),
            repair_bay_types: Vec::new(),
            build_const_types: Vec::new(),
            build_power_types: Vec::new(),
            build_refinery_types: Vec::new(),
            build_barracks_types: Vec::new(),
            build_tech_types: Vec::new(),
            build_weapons_types: Vec::new(),
            build_radar_types: Vec::new(),
            allied_base_defense_types: Vec::new(),
            soviet_base_defense_types: Vec::new(),
            third_base_defense_types: Vec::new(),
            concrete_wall_types: Vec::new(),
            ns_gate_types: Vec::new(),
            ew_gate_types: Vec::new(),
            harvester_unit_types: Vec::new(),
            ai_slave_miner_number,
            ai_extra_refineries,
            allied_base_defense_counts,
            soviet_base_defense_counts,
            third_base_defense_counts,
            tiberium_near_scan,
            tiberium_far_scan,
            ra2_harvesters_per_refinery,
            ai_naval_yard_adjacency,
            initial_veteran,
            infantry_ids,
            vehicle_ids,
            aircraft_ids,
            building_ids,
            prerequisite_lists: Default::default(),
            ares_prerequisites: None,
            ares_armors: processed.ares_armors().cloned(),
            emp_sparkles: None,
            // Decided by `from_processed_rules` once its readers ran.
            ares: false,
            ares_kept_off: false,
            phobos: false,
            kratos: false,
            kratos_auto_from_art: false,
            kratos_damage_text_disabled,
            kratos_damage_text_default,
            npatch: false,
            npatch_fixes: false,
            ra2: false,
            reads_ares_way: false,
            ares_global_controls: processed.ares_global_controls().clone(),
            ares_mouse_cursors: processed.ares_mouse_cursors().clone(),
            ares_super_weapon_cursors: processed
                .ares_super_weapon_cursor_states()
                .map(|(name, cursors)| (name.to_ascii_uppercase(), cursors))
                .collect(),
            ares_super_weapon_metadata,
            phobos_super_weapon_metadata: BTreeMap::new(),
            parallel_ai_queues:
                crate::rules::phobos_parallel_ai_queues::ParallelAiQueueRules::from_ini(ini),
            dropship_loadout: crate::rules::phobos_dropship_loadout::DropshipLoadoutRules::from_ini(
                ini,
            ),
            ares_prerequisite_alternates: HashSet::new(),
            terrain_rules,
            tiberium_types,
            terrain_object_types,
            overlay_registry: std::sync::Arc::new(
                crate::rules::overlay_types::OverlayTypeRegistry::from_processed_rules(processed),
            ),
            bridge_rules,
            crate_rules,
            powerups,
            garrison_rules,
            allied_wall_transparency,
            elevation_model,
            radiation,
            radiation_site_warhead: None,
            shield_types,
            insignia_types,
            phobos_draw_globals,
            shield_globals,
            crit_globals: crate::rules::phobos_crit::CritGlobals::from_ini(ini),
            invulnerability_globals: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::invulnerability_rules::InvulnerabilityGlobals::from_ini(ini)
            }),
            phobos_warhead_anim:
                crate::rules::phobos_warhead_anim::PhobosWarheadAnimGlobals::from_ini(ini),
            digital_display_types,
            digital_display_globals,
            attach_effect_types,
            attach_effect_globals,
            kratos_attach_effect_types,
            placement_preview_globals,
            skirmish_color_mode,
            radar_event_config,
            super_weapons,
            super_weapon_order,
            combat_damage,
            kratos_ai_attack_friendlies,
            kratos_debris,
            kratos_base_normal,
            bridge_warheads,
            mind_control,
            missile_spawn,
            c4_delay,
            particle_types,
            particle_system_types,
            particle_system_types_by_name,
            voxel_anim_types,
            voxel_anim_types_by_name,
            smudge_types: SmudgeTypeRegistry::from_type_sections(
                processed.smudge_type_read_sections(),
            ),
            art_registry: crate::rules::art_data::ArtRegistry::empty(),
            anim_type_art_read_states: Vec::new(),
            anim_type_images: Vec::new(),
            anim_type_references: Vec::new(),
            anim_type_names,
            effect_assets: crate::rules::effect_asset_catalog::EffectAssetCatalog::default(),
            voxel_assets: crate::rules::voxel_asset_catalog::VoxelAssetCatalog::default(),
            voxel_model_plan: processed.voxel_model_plan().clone(),
            buildup_assets: crate::rules::buildup_asset_catalog::BuildupAssetCatalog::default(),
            rubble_assets: crate::rules::building_rubble::RubbleAssetCatalog::default(),
            terrain_assets: crate::rules::terrain_asset_catalog::TerrainAssetCatalog::default(),
            alpha_images: crate::rules::alpha_image_assets::AlphaImageCatalog::default(),
            animation_sequences: BTreeMap::new(),
            animation_sequence_by_handle: Vec::new(),
            unit_shp_read_states: BTreeMap::new(),
            mission_control,
            // The boundary-sensitive RulesLayerStack hash.
            source_ini_hash: processed.content_hash(),
            match_cheat: None,
        });
        rules.rebuild_animation_sequences();
        rules.bind_dropship_sides();
        Ok(rules)
    }
}

struct ParsedObjectRegistries {
    object_list: Vec<ObjectType>,
    object_index: LookupMap<String, TypeHandle>,
    object_category_index: CategoryIndex<TypeHandle>,
    type_array_indices: CategoryIndex<i32>,
    infantry_ids: Vec<String>,
    vehicle_ids: Vec<String>,
    aircraft_ids: Vec<String>,
    building_ids: Vec<String>,
}

fn parse_object_type_registries(
    ini: &IniFile,
    jumpjet_defaults: &crate::rules::jumpjet_params::JumpjetDefaults,
    kratos_health_text_globals: &crate::rules::kratos_health_text::KratosHealthTextGlobals,
    kratos_building_range_globals: &crate::rules::kratos_building_range::KratosBuildingRangeGlobals,
    kratos_aircraft_attitude_globals: &crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeGlobals,
    ai_base_spacing: i32,
) -> ParsedObjectRegistries {
    let mut object_list: Vec<ObjectType> = Vec::new();
    let mut object_index: LookupMap<String, TypeHandle> = LookupMap::default();
    let mut object_category_index: CategoryIndex<TypeHandle> = CategoryIndex::default();
    let mut type_array_indices: CategoryIndex<i32> = CategoryIndex::default();
    let mut infantry_ids: Vec<String> = Vec::new();
    let mut vehicle_ids: Vec<String> = Vec::new();
    let mut aircraft_ids: Vec<String> = Vec::new();
    let mut building_ids: Vec<String> = Vec::new();
    // Step 1: Parse each type registry and load object sections.
    for &(registry_name, category) in TYPE_REGISTRIES {
        let ids: Vec<String> = parse_registry(ini, registry_name);
        log::info!("Registry [{}]: {} entries", registry_name, ids.len());

        for (registry_index, id) in ids.iter().enumerate() {
            let array_index = type_array_indices.get_or_insert(category, id, registry_index as i32);
            if let Some(section) = ini.section(id) {
                let mut obj: ObjectType = ObjectType::from_ini_section_with_kratos_defaults(
                    id,
                    section,
                    category,
                    jumpjet_defaults,
                    kratos_health_text_globals,
                    kratos_building_range_globals,
                    kratos_aircraft_attitude_globals,
                );
                if category == ObjectCategory::Building {
                    obj.base_plan_type_index = array_index;
                }
                if obj.base_reservation_writer_eligible() {
                    obj.base_reservation_spacing = Some(ai_base_spacing);
                }
                let key = id.to_ascii_uppercase();
                // Find-or-allocate is per native type registry. A duplicate
                // within one registry reuses its slot; the same ID in a
                // different registry remains a distinct native type.
                let handle = match object_category_index.get(category, id) {
                    Some(TypeHandle(idx)) => {
                        log::warn!(
                            "Object '{}' merges onto an existing case-duplicate {:?} type",
                            id,
                            category,
                        );
                        object_list[idx as usize] = obj;
                        TypeHandle(idx)
                    }
                    None => {
                        let handle = TypeHandle(object_list.len() as u32);
                        object_list.push(obj);
                        object_category_index.insert(category, id, handle);
                        handle
                    }
                };
                if object_index.get(&key).is_some_and(|prior| *prior != handle) {
                    log::warn!(
                        "Object '{}' is registered in multiple native type categories",
                        id
                    );
                }
                // Preserve the pre-existing broad lookup's later-registry
                // winner for callers that do not own a category order.
                object_index.insert(key, handle);
            } else {
                log::trace!(
                    "Object '{}' listed in [{}] but has no section",
                    id,
                    registry_name
                );
            }
        }

        // Store ID lists per category.
        match category {
            ObjectCategory::Infantry => infantry_ids = ids,
            ObjectCategory::Vehicle => vehicle_ids = ids,
            ObjectCategory::Aircraft => aircraft_ids = ids,
            ObjectCategory::Building => building_ids = ids,
        }
    }

    ParsedObjectRegistries {
        object_list,
        object_index,
        object_category_index,
        type_array_indices,
        infantry_ids,
        vehicle_ids,
        aircraft_ids,
        building_ids,
    }
}

fn parse_weapon_types(
    processed: &ProcessedRulesLayers,
    ini: &IniFile,
) -> (LookupMap<String, WeaponHandle>, Vec<WeaponType>) {
    // Step 2: WeaponTypes. The ordered Rules processor allocated every
    // weapon a reached reader names (TechnoType slots, DeathWeapon,
    // OccupyWeapon, SuperWeapon WeaponType, [CombatDamage] DeathWeapon,
    // Projectile AirburstWeapon/ShrapnelWeapon, ...) and keeps each one
    // even when nothing current references it: Action42 indexes this
    // family directly (6E2390). Its retained Damage, Speed, Range,
    // Projectile, Warhead, Anim, OccupantAnim, OpenToppedAnim and
    // AttachedParticleSystem are retained here; AssaultAnim is retained by
    // this pass too, and Report lists bind below through the SOUNDMD catalog.
    let mut weapons: LookupMap<String, WeaponHandle> = LookupMap::default();
    let mut weapon_types: Vec<WeaponType> = Vec::new();
    for state in processed.weapon_states() {
        let Some(section) = ini.section(state.id) else {
            log::trace!("Weapon '{}' allocated but has no section", state.id);
            continue;
        };
        let mut weapon = WeaponType::from_ini_section(&section.name, section);
        weapon.speed = state.speed;
        weapon.range_leptons = state.range_leptons;
        weapon.projectile = state.projectile.map(str::to_owned);
        weapon.damage = state.damage;
        weapon.warhead = state.warhead.map(str::to_owned);
        weapon.anim = state.anim.to_vec();
        weapon.assault_anim = state.assault_anim.map(str::to_owned);
        weapon.occupant_anim = state.occupant_anim.map(str::to_owned);
        weapon.open_topped_anim = state.open_topped_anim.map(str::to_owned);
        weapon.attached_particle_system = state.attached_particle_system.map(str::to_owned);
        if crate::rules::ares_switch::ares_way() {
            weapon.ares_visuals.bolt_particle_system = state.ares_bolt_particle_system.clone();
            weapon.ares_ivan_bomb.warhead = state.ares_ivan_bomb_warhead.clone();
            weapon.ares_abductor.anim = state.ares_abductor_anim.map(str::to_owned);
            weapon.ares_cursors = state.ares_cursors;
        }
        // A repeated ID replaces the earlier weapon under its key. The
        // reserve is `insert`'s, so the keys iterate in the order they
        // did when the map held the weapons themselves.
        weapons.reserve(1);
        match weapons.entry(section.name.clone()) {
            std::collections::hash_map::Entry::Occupied(slot) => {
                weapon_types[slot.get().0 as usize] = weapon;
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(WeaponHandle(weapon_types.len() as u32));
                weapon_types.push(weapon);
            }
        }
    }
    (weapons, weapon_types)
}

fn parse_warhead_types(
    ini: &IniFile,
    kratos_damage_text_globals: &crate::rules::kratos_damage_text::KratosDamageTextGlobals,
) -> (LookupMap<String, WarheadHandle>, Vec<WarheadType>) {
    // Step 3: Parse warhead sections. The projected [Warheads] registry is
    // the processor's whole Warhead family: the [Warheads] values and
    // every reference-driven allocation, weapons' warheads and the
    // [Radiation] RadSiteWarhead included.
    // Assign handles in projected registry order. Iterating a RandomState
    // HashSet here could give two loads of the same rules different handles.
    let warhead_ids = parse_registry(ini, "Warheads");
    let mut warheads: LookupMap<String, WarheadHandle> = LookupMap::default();
    let mut warhead_types: Vec<WarheadType> = Vec::new();
    for warhead_id in &warhead_ids {
        if let Some(section) = ini.section(warhead_id) {
            // Find-or-allocate by the section's canonical header name, so
            // two references differing only in case resolve to one type
            // (the original engine matches case-insensitively).
            let canonical = section.name.clone();
            warheads.entry(canonical.clone()).or_insert_with(|| {
                warhead_types.push(WarheadType::from_ini_section_with_kratos_damage_text(
                    &canonical,
                    section,
                    kratos_damage_text_globals,
                    ini.section("AudioVisual"),
                ));
                WarheadHandle(warhead_types.len() as u32 - 1)
            });
        } else {
            log::trace!("Warhead '{}' referenced but has no section", warhead_id);
        }
    }
    // Phobos' `Nullable<WarheadTypeClass*>::Read<true>` turns an unknown
    // `RadSiteWarhead=` into a constructor-default WarheadType. The
    // switch-on path registers one reserved entry after deciding
    // `rules.phobos`, so stock rules keep their exact warhead registry.

    (warheads, warhead_types)
}

fn parse_projectile_types(
    ini: &IniFile,
    weapon_types: &[WeaponType],
) -> (
    LookupMap<String, ProjectileHandle>,
    Vec<ProjectileType>,
    Option<ProjectileHandle>,
    ProjectileType,
) {
    // Step 4: Collect projectile IDs referenced by weapons and parse them.
    let mut projectiles: LookupMap<String, ProjectileHandle> = LookupMap::default();
    let mut projectile_types: Vec<ProjectileType> = Vec::new();
    // Assign handles in first weapon-reference order. The set only drops
    // repeated references and never determines the iteration order.
    let mut projectile_ids = Vec::new();
    let mut seen_projectile_ids = LookupSet::default();
    for weapon in weapon_types {
        if let Some(proj_id) = weapon.projectile.as_deref()
            && seen_projectile_ids.insert(proj_id)
        {
            projectile_ids.push(proj_id);
        }
    }
    for proj_id in projectile_ids {
        if let Some(section) = ini.section(proj_id) {
            // Find-or-allocate by canonical section name (see warheads above).
            // Stock rulesmd references [InvisibleLow] as both "InvisibleLow"
            // and "Invisiblelow"; this collapses them to one entry, as the
            // original engine does.
            let canonical = section.name.clone();
            projectiles.entry(canonical.clone()).or_insert_with(|| {
                projectile_types.push(ProjectileType::from_ini_section(&canonical, section, None));
                ProjectileHandle(projectile_types.len() as u32 - 1)
            });
        } else {
            log::trace!("Projectile '{}' referenced but has no section", proj_id);
        }
    }

    // Phobos `BulletTypeExt::GetDefaultBulletType`: only the registered
    // `<none>` bullet type carries its INI section; otherwise the fresh
    // constructor-default type is used without reading any section.
    let default_projectile = projectile_types
        .iter()
        .position(|projectile| projectile.id.eq_ignore_ascii_case("<none>"))
        .map(|index| ProjectileHandle(index as u32));
    let default_projectile_fallback = ProjectileType::constructor_default("<none>");

    (
        projectiles,
        projectile_types,
        default_projectile,
        default_projectile_fallback,
    )
}

fn parse_superweapon_types(
    ini: &IniFile,
    processed: &ProcessedRulesLayers,
    psychic_reveal_radius: i32,
) -> (
    BTreeMap<String, crate::rules::superweapon_type::AresSuperWeaponMetadata>,
    HashMap<String, SuperWeaponType>,
    Vec<String>,
) {
    // Step 5: Parse superweapon type registry.
    let ares_super_weapon_metadata: BTreeMap<_, _> = if crate::rules::ares_switch::ares_way() {
        processed
            .super_weapon_availability_states()
            .map(|(name, metadata)| (name.to_ascii_uppercase(), metadata))
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut super_weapons: HashMap<String, SuperWeaponType> = HashMap::new();
    let sw_ids: Vec<String> = parse_registry(ini, "SuperWeaponTypes");
    let super_weapon_order: Vec<String> = sw_ids.clone();
    for sw_id in &sw_ids {
        if let Some(section) = ini.section(sw_id) {
            let sw = SuperWeaponType::from_ini_section_with_range(
                sw_id,
                section,
                ares_super_weapon_metadata
                    .get(&sw_id.to_ascii_uppercase())
                    .map(|ext| ext.launch().range()),
                psychic_reveal_radius,
            );
            super_weapons.insert(sw_id.clone(), sw);
        } else {
            log::trace!(
                "SuperWeapon '{}' listed in [SuperWeaponTypes] but has no section",
                sw_id
            );
        }
    }
    log::info!("SuperWeaponTypes: {} loaded", super_weapons.len());

    (
        ares_super_weapon_metadata,
        super_weapons,
        super_weapon_order,
    )
}

fn project_warhead_post_reads(
    ini: &IniFile,
    processed: &ProcessedRulesLayers,
    general: &mut GeneralRules,
    combat_damage: &mut CombatDamageDefaults,
    warhead_types: &mut [WarheadType],
) -> std::collections::BTreeSet<String> {
    // Phobos `TemplateDef.h` `parse_values` resolves each `SplashList`
    // token through `AnimTypeClass::Find` and drops unknown names. The
    // final animation registry is projected here, after every rules layer
    // has merged, so resolve and canonicalize the per-warhead lists once.
    // A present list that resolves to nothing stays `Some(Vec::new())` and
    // does not fall back to `[CombatDamage] SplashList`.
    let anim_type_names: std::collections::BTreeSet<String> = ini
        .section("Animations")
        .into_iter()
        .flat_map(|section| section.registry_ids())
        .map(|name| name.to_ascii_uppercase())
        .filter(|name| !name.is_empty())
        .collect();
    for warhead in warhead_types.iter_mut() {
        if let Some(list) = warhead.phobos_anim.splash_list.as_mut() {
            *list = list
                .iter()
                .filter_map(|name| {
                    anim_type_names
                        .iter()
                        .find(|valid| valid.eq_ignore_ascii_case(name))
                        .cloned()
                })
                .collect();
        }
    }

    // Phobos `WarheadTypeExt::Parasite.*` and the globals
    // `[AudioVisual] Parasite.GrappleAnim` / `[CombatDamage]
    // Parasite.DisableParticleSystem` are retained by the ordered
    // RulesPassProcessor passes; project those live values instead of
    // re-reading the merged INI (which would lose earlier-layer values
    // when a later layer writes an invalid or default token).
    general.parasite_grapple_anim = processed.parasite_grapple_anim().clone();
    combat_damage.parasite_disable_particle_system = processed.parasite_disable_particle_system();
    for (name, particle_system, disable_particle_system, culling_target, grapple_anim) in
        processed.warhead_parasite_states()
    {
        if let Some(warhead) = warhead_types
            .iter_mut()
            .find(|warhead| warhead.id.eq_ignore_ascii_case(name))
        {
            warhead.project_parasite_state(
                particle_system.map(str::to_owned),
                disable_particle_system,
                culling_target,
                grapple_anim.map(|name| name.map(str::to_owned)),
            );
        }
    }
    // Phobos `WarheadTypeExt::Jumpjet*` is likewise retained across the
    // ordered passes; project its final state over the merged-INI read.
    for (name, overrides) in processed.warhead_jumpjet_states() {
        if let Some(warhead) = warhead_types
            .iter_mut()
            .find(|warhead| warhead.id.eq_ignore_ascii_case(name))
        {
            warhead.jumpjet_override = *overrides;
        }
    }

    anim_type_names
}

/// Parse a type registry section (e.g., [InfantryTypes]) into a list of IDs.
///
/// Registry sections use numbered keys: `0=E1`, `1=E2`, ...
/// Returns empty Vec if the section doesn't exist.
fn parse_registry(ini: &IniFile, section_name: &str) -> Vec<String> {
    match ini.section(section_name) {
        Some(section) => {
            // Every caller consumes NativeRulesRegistryState::finish's
            // projected stored IDs. The original registry ReadString32 and
            // constructor410800 truncation already ran there. Re-reading
            // them would trim valid list-created IDs such as " TWO" and lose
            // the Type pointer identity retained by Country veteran lists.
            let raw: Vec<String> = section
                .registry_ids()
                .into_iter()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect();
            // TypeClass identity is case-insensitive find-or-allocate. Preserve
            // declaration order while keeping the first spelling of an identity.
            let mut seen: std::collections::HashSet<String> =
                std::collections::HashSet::with_capacity(raw.len());
            let before = raw.len();
            let deduped: Vec<String> = raw
                .into_iter()
                .filter(|id| seen.insert(id.to_ascii_uppercase()))
                .collect();
            let removed = before - deduped.len();
            if removed > 0 {
                log::info!(
                    "Registry [{}]: removed {} duplicate entries",
                    section_name,
                    removed,
                );
            }
            deduped
        }
        None => {
            log::warn!("Registry section [{}] not found in rules.ini", section_name);
            Vec::new()
        }
    }
}

struct ProjectedCountrySideRegistry {
    pub rules: HashMap<String, CountryRules>,
    country_ids: Vec<String>,
    country_indices: LookupMap<String, CountryIdx>,
    country_name_indices: LookupMap<String, CountryIdx>,
    side_ids: Vec<String>,
    side_extensions: Vec<crate::rules::ares_side_extension::AresSideExtension>,
    side_indices: HashMap<String, SideIdx>,
    country_sides: Vec<Option<SideIdx>>,
}

/// A gameplay projection of the one live native registry. ReadSides672440
/// and Country511850 already made every allocation and side assignment in
/// reached-pass order; reconstructing those decisions from merged text would
/// invent Countries, lose prior Side vectors and change allocation chronology.
fn project_country_side_registry<'a>(
    countries: impl Iterator<Item = CountryProjection<'a>>,
    sides: impl Iterator<Item = SideProjection<'a>>,
) -> ProjectedCountrySideRegistry {
    let sides = sides.collect::<Vec<_>>();
    let side_ids: Vec<String> = sides.iter().map(|(id, _)| (*id).to_owned()).collect();
    // Every allocated Side owns its Ares extension when the Rules were read
    // the Ares way. A game read the stock way still needs an extra Side's
    // initialized defaults, so sides 3 and later get one here; the first
    // three stay empty so their stock getters are unchanged. A stock
    // three-side game keeps the vector empty, as before.
    let side_extensions =
        if sides.iter().any(|(_, extension)| extension.is_some()) || sides.len() > 3 {
            sides
                .iter()
                .enumerate()
                .map(|(index, (_, extension))| {
                    extension.cloned().unwrap_or_else(|| {
                    if index >= 3 {
                        crate::rules::ares_side_extension::AresSideExtension::extra_side_defaults(
                            index,
                        )
                    } else {
                        crate::rules::ares_side_extension::AresSideExtension::default()
                    }
                })
                })
                .collect()
        } else {
            Vec::new()
        };
    let mut side_indices = HashMap::with_capacity(side_ids.len());
    for (index, id) in side_ids.iter().enumerate() {
        side_indices
            .entry(id.to_ascii_uppercase())
            .or_insert_with(|| {
                SideIdx(u8::try_from(index).expect("SIDE_LIMIT keeps the Side registry within u8"))
            });
    }
    let mut country_ids = Vec::new();
    let mut country_indices = LookupMap::default();
    let mut country_name_indices = LookupMap::default();
    let mut country_sides = Vec::new();
    let mut rules = HashMap::new();
    for (id, section, color, side, parent, veteran) in countries {
        let index = CountryIdx(
            u16::try_from(country_ids.len())
                .expect("COUNTRY_LIMIT keeps the Country registry within u16"),
        );
        // A full name can allocate a new country even when its first 24
        // characters are already stored. The first slot owns name lookup.
        // A house constructed with a later slot keeps that slot's defaults.
        let key = if country_indices.contains_key(&id.to_ascii_uppercase()) {
            format!("{id}\0{}", index.0)
        } else {
            id.to_owned()
        };
        country_indices.insert(key.to_ascii_uppercase(), index);
        country_ids.push(key.clone());
        country_sides.push((side >= 0).then(|| {
            let index = usize::try_from(side).expect("nonnegative Side index");
            assert!(index < side_ids.len(), "retained Country Side exists");
            SideIdx(u8::try_from(side).expect("SIDE_LIMIT keeps the Side registry within u8"))
        }));
        let fields = rules.entry(key.clone()).or_insert_with(|| {
            let mut fields = CountryRules::from_ini_section(section);
            fields.color_scheme = color;
            fields.parent_country = parent.to_owned();
            fields.veteran_types = veteran.clone();
            if crate::rules::ares_switch::ares_way() {
                fields.presentation = veteran.presentation().clone();
                fields.paradrop = veteran.paradrop().clone();
                fields.power_plants = veteran.power_plants().to_vec();
            }
            fields
        });
        // FindIndexOfName's scan stops at the first Country whose alias or
        // identity matches, so an earlier Country keeps a name a later one
        // repeats. The alias is the one the scan reads for this identity
        // (`RuleSet::country_lookup_members`).
        for name in fields.name.as_deref().into_iter().chain([key.as_str()]) {
            country_name_indices
                .entry(name.to_ascii_uppercase())
                .or_insert(index);
        }
    }
    ProjectedCountrySideRegistry {
        rules,
        country_ids,
        country_indices,
        country_name_indices,
        side_ids,
        side_extensions,
        side_indices,
        country_sides,
    }
}

/// `[VoxelAnims]` registry: the flying-debris types a death throws.
///
/// Registry order is the id order, exactly as for particles and particle
/// systems, because `DebrisTypes=` and `Spawns=` resolve by name and the ids
/// are hashed.
///
/// Native ReadVoxelAnims672920 allocates every listed identity, including
/// constructor-only entries; the retained processor supplies that exact order.
fn parse_voxel_anim_types(
    processed: &ProcessedRulesLayers,
) -> (Vec<VoxelAnimType>, HashMap<String, VoxelAnimTypeId>) {
    let types: Vec<_> = processed.voxel_anim_type_projections().collect();
    let mut by_name = HashMap::new();
    for (index, kind) in types.iter().enumerate() {
        by_name
            .entry(kind.name.to_ascii_uppercase())
            .or_insert(VoxelAnimTypeId(index as u32));
    }
    (types, by_name)
}

/// System allocations retain their own body and direct HoldsWhat index.
fn parse_particle_system_types(
    processed: &ProcessedRulesLayers,
) -> (
    Vec<ParticleSystemType>,
    HashMap<String, ParticleSystemTypeId>,
) {
    let types: Vec<_> = processed.particle_system_type_projections().collect();
    let mut by_name = HashMap::with_capacity(types.len());
    for (index, system) in types.iter().enumerate() {
        by_name
            .entry(system.name.to_ascii_uppercase())
            .or_insert(ParticleSystemTypeId(index as u32));
    }
    (types, by_name)
}

impl RuleSet {
    /// HouseType Multiplay eligibility from the same retained Country body
    /// as gameplay.4E3A00 also requires a supported index and nonempty
    /// localized UIName; the app catalog owns that presentation check.
    pub(crate) fn refresh_country_side_projection<'a>(
        &mut self,
        countries: impl Iterator<Item = CountryProjection<'a>>,
        sides: impl Iterator<Item = SideProjection<'a>>,
    ) {
        let projection = project_country_side_registry(countries, sides);
        self.countries = projection.rules;
        self.country_ids = projection.country_ids;
        self.country_indices = projection.country_indices;
        self.country_name_indices = projection.country_name_indices;
        self.side_ids = projection.side_ids;
        self.side_extensions = projection.side_extensions;
        self.side_indices = projection.side_indices;
        self.country_sides = projection.country_sides;
        self.project_house_masks();
        self.bind_dropship_sides();
    }

    /// The loadout's side sections follow [`Self::country_side_index`], as
    /// the sidebar does.
    fn bind_dropship_sides(&mut self) {
        let sides: Vec<(String, String)> = self
            .country_ids
            .iter()
            .filter_map(|country| {
                let side = self.country_side_index(country)?;
                Some((country.clone(), self.side_name(side)?.to_owned()))
            })
            .collect();
        self.dropship_loadout.bind_country_sides(sides);
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::foundation::Foundation;

    /// game.exe derives the values after each Rules pass and writes only the
    /// arms it reaches (`0x0045EAA0`): a later layer that turns
    /// `IsBaseDefense=` or `AG=` off keeps the earlier pass's values, and a
    /// new AA-only Primary rewrites only AntiAir
    /// (`tools/ra2_ai_oracle/base_defense_values.json`, `passes`).
    #[test]
    fn ra2_base_defense_values_keep_what_earlier_passes_wrote() {
        let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("rules.ini")
        else {
            return;
        };
        let oracle = crate::test_fixture::json("tools/ra2_ai_oracle/base_defense_values.json");
        let mut layers =
            RulesLayerStack::new(IniFile::from_bytes(&bytes).expect("RA2 rules.ini parses"));
        layers.push(
            crate::rules::native_processing::RulesLayerKind::Scenario,
            IniFile::from_str(oracle["layer"].as_str().unwrap()),
        );
        crate::util::ra2_launch::set_override(true);
        let rules = RuleSet::from_rules_layers(&layers);
        crate::util::ra2_launch::clear_override();
        let rules = rules.expect("the rules read");
        let passes = oracle["passes"].as_array().unwrap();
        assert_eq!(passes.len(), 3);
        for row in passes {
            let id = row[0].as_str().unwrap();
            let ty = rules
                .object_in_category(ObjectCategory::Building, id)
                .unwrap_or_else(|| panic!("{id} reads"));
            assert_eq!(
                [
                    ty.anti_air_value,
                    ty.anti_armor_value,
                    ty.anti_infantry_value
                ]
                .to_vec(),
                row[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_i64().unwrap() as i32)
                    .collect::<Vec<_>>(),
                "{id}"
            );
        }
    }

    #[test]
    fn disabling_phobos_keeps_the_stock_voxel_light_and_shadow_scale() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n[AudioVisual]\nAirShadowBaseScale=0.25\n\
             HeightShadowScaling=yes\nUseFixedVoxelLighting=yes\nVoxelLightSource=1,2,3\n",
        ))
        .unwrap();
        assert!(!rules.phobos());
        assert_eq!(rules.phobos_visuals, Default::default());
    }

    #[test]
    fn anim_remap_default_color_scheme_resolves_and_falls_back() {
        let parse = |phobos: &str, audio: &str| {
            let text = format!(
                "[General]\nPhobos={phobos}\n\
                 [Colors]\nGold=40,200,255\nDarkRed=0,230,255\n\
                 [AudioVisual]\n{audio}"
            );
            RuleSet::from_ini(&IniFile::from_str(&text)).expect("the rules read")
        };
        let default = parse("yes", "");
        assert_eq!(default.anim_remap_default_color_scheme.0, 0);
        assert!(!default.anim_remap_use_invoker_fallback);

        let named = parse(
            "yes",
            "AnimRemapDefaultColorScheme= darkred \nAnimRemapUseInvokerFallback=yes\n",
        );
        assert_eq!(named.anim_remap_default_color_scheme.0, 1);
        assert!(named.anim_remap_use_invoker_fallback);

        for bad in ["Missing", "", "none"] {
            let rules = parse("yes", &format!("AnimRemapDefaultColorScheme={bad}\n"));
            assert_eq!(
                rules.anim_remap_default_color_scheme.0, 0,
                "unknown/blank scheme {bad:?} falls back to the first [Colors] entry"
            );
        }

        let off = parse(
            "no",
            "AnimRemapDefaultColorScheme=darkred\nAnimRemapUseInvokerFallback=yes\n",
        );
        assert!(!off.phobos());
        assert_eq!(off.anim_remap_default_color_scheme.0, 0);
        assert!(!off.anim_remap_use_invoker_fallback);
    }

    #[test]
    fn phobos_non_ares_reads_ares_superweapons_list() {
        let parse = |switch: &str| {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nPhobos={switch}\n\
                 [SuperWeaponTypes]\n0=SW1\n[SW1]\nType=MultiMissile\n\
                 [BuildingTypes]\n0=TEST\n[TEST]\nStrength=1000\nSuperWeapons=SW1\n"
            )))
            .expect("the rules read")
        };
        let rules = parse("yes");
        assert!(!rules.ares_form(), "Ares is not switched on by this read");
        let building = rules
            .object_in_category(ObjectCategory::Building, "TEST")
            .expect("the building reads");
        assert_eq!(building.additional_super_weapons(), ["SW1"]);
        let off = parse("no");
        let building = off
            .object_in_category(ObjectCategory::Building, "TEST")
            .expect("the building reads");
        assert!(
            building.additional_super_weapons().is_empty(),
            "Phobos off keeps the shared Ares key dormant"
        );
    }

    #[test]
    fn phobos_theater_palette_defaults_and_art_only_switch_end_to_end() {
        use crate::rules::art_data::ArtRegistry;
        use crate::rules::ini_parser::IniFile;

        let art = IniFile::from_str(
            "[YATEST]\nTheaterPalette=yes\n[YANOT]\nTheaterPalette=no\n[YADEF]\nLoopEnd=2\n",
        );
        let registry = ArtRegistry::from_ini(&art);
        let read = |name: &str| {
            registry
                .anim_runtime_config(name)
                .expect("the ART animation reads")
                .phobos_theater_palette
        };
        assert_eq!(read("YATEST"), Some(true));
        assert_eq!(read("YANOT"), Some(false));
        assert_eq!(
            read("YADEF"),
            None,
            "unset leaves the runtime drawer choice"
        );

        let rules_with_art = |general: &str| {
            RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(&format!("{general}[Animations]\n0=YATEST\n")),
                &art,
            )
            .expect("the rules and fixed ART read")
        };
        assert!(
            rules_with_art("").phobos(),
            "an ART-only TheaterPalette key turns Phobos on"
        );
        assert!(
            !rules_with_art("[General]\nPhobos=no\n").phobos(),
            "an explicit Phobos=no keeps the ART key dormant"
        );
        assert!(
            RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n"))
                .expect("the rules read")
                .phobos()
        );
        assert!(
            !RuleSet::from_ini(&IniFile::empty())
                .expect("the empty rules read")
                .phobos()
        );
    }

    /// Phobos re-enables `[JumpjetControls]` as the TechnoType seed. With the
    /// extension off, an authored `[JumpjetControls] Speed=` must not change
    /// a type's constructor defaults.
    #[test]
    fn jumpjet_controls_seed_types_only_with_phobos() {
        let ini = |phobos: &str| {
            IniFile::from_str(&format!(
                "[General]\nPhobos={phobos}\n\
                 [JumpjetControls]\nSpeed=20\n\
                 [VehicleTypes]\n0=ZEP\n\
                 [ZEP]\nJumpJet=yes\nCrashROT=256\n"
            ))
        };
        let on = RuleSet::from_rules_layers(&RulesLayerStack::new(ini("yes")))
            .expect("the Phobos rules read");
        let zep = on.object("ZEP").expect("ZEP reads");
        assert_eq!(
            zep.jumpjet_params.speed,
            crate::util::fixed_math::SimFixed::from_num(20)
        );
        assert_eq!(zep.jumpjet_crash_rot, 256);

        let off = RuleSet::from_rules_layers(&RulesLayerStack::new(ini("no")))
            .expect("the stock rules read");
        let zep = off.object("ZEP").expect("ZEP reads");
        assert_eq!(
            zep.jumpjet_params.speed,
            crate::util::fixed_math::SimFixed::from_num(14),
            "gamemd keeps its constructor seed when Phobos is off"
        );
        assert_eq!(
            zep.jumpjet_crash_rot, -1,
            "a Phobos-off type keeps the absence value for CrashROT"
        );
    }

    /// game.exe's `0x0045EAA0` executed under its own x87 mode (53-bit chop,
    /// which `_ftol @ 0x0077F110` leaves set;
    /// `tools/ra2_ai_oracle/base_defense_values.json`, `synthetic`):
    /// `ftol(50 / (40 * 0.025))` is 49, so 60% gives 29 where nearest
    /// rounding gives 30; a negative damage stays negative; an
    /// `IsBaseDefense=no` type keeps 0 and its `AntiAirValue=`, a key
    /// game.exe never reads.
    #[test]
    fn ra2_base_defense_values_match_native_execution() {
        let oracle = crate::test_fixture::json("tools/ra2_ai_oracle/base_defense_values.json");
        let rows = oracle["synthetic"].as_array().unwrap();
        assert_eq!(rows.len(), 16);
        for row in rows {
            let id = row["id"].as_str().unwrap();
            let yes_no = |key: &str| {
                if row[key].as_bool().unwrap() {
                    "yes"
                } else {
                    "no"
                }
            };
            let text = format!(
                "[AI]\nMaximumBaseDefenseValue={cap}\n[BuildingTypes]\n0={id}\n\
                 [{id}]\nIsBaseDefense={base_defense}\nAntiAirValue=40\nPrimary={id}W\n\
                 [{id}W]\nDamage={damage}\nROF={rof}\nProjectile={id}P\nWarhead={id}H\n\
                 [{id}P]\nAA={aa}\nAG={ag}\n[{id}H]\nVerses={verses}\n",
                cap = row["cap"],
                base_defense = yes_no("base_defense"),
                damage = row["damage"],
                rof = row["rof"],
                aa = yes_no("aa"),
                ag = yes_no("ag"),
                verses = row["verses"].as_str().unwrap(),
            );
            crate::util::ra2_launch::set_override(true);
            let rules = RuleSet::from_ini(&IniFile::from_str(&text));
            crate::util::ra2_launch::clear_override();
            let rules = rules.expect("the rules read");
            let ty = rules.object(id).unwrap_or_else(|| panic!("{id} reads"));
            let native: Vec<i32> = row["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_i64().unwrap() as i32)
                .collect();
            assert_eq!(
                vec![
                    ty.anti_air_value,
                    ty.anti_armor_value,
                    ty.anti_infantry_value
                ],
                native,
                "{id} at cap {}",
                row["cap"]
            );
        }
    }

    #[test]
    fn a_shared_name_keeps_building_foundation_in_its_own_category() {
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=Shared\n1=SHARED\n[BuildingTypes]\n0=Shared\n\
             [Shared]\nStrength=100\n",
        );
        let art = IniFile::from_str("[Shared]\nFoundation=2x2\n");
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("the rules read");
        let vehicle = rules
            .object_in_category(ObjectCategory::Vehicle, "Shared")
            .expect("the vehicle reads");
        let building = rules
            .object_in_category(ObjectCategory::Building, "Shared")
            .expect("the building reads");
        assert_eq!(rules.object_count(), 2);
        assert_eq!(vehicle.foundation, Foundation::default());
        assert_eq!(building.foundation, Foundation::from("2x2"));
    }

    /// game.exe reads `[AI] TiberiumNearScan=` and `TiberiumFarScan=` as
    /// leptons (ReadLepton at `0x0064D00D`, `0x0064D02D`), the radii its
    /// harvesters scan in place of the `[General]` keys, which retail RA2
    /// does not set: 6 and 48 cells.
    #[test]
    fn ra2_reads_the_ai_sections_ore_radii_in_leptons() {
        let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("rules.ini")
        else {
            return;
        };
        let ini = IniFile::from_bytes(&bytes).expect("RA2 rules.ini parses");
        crate::util::ra2_launch::set_override(true);
        let rules = RuleSet::from_ini(&ini);
        crate::util::ra2_launch::clear_override();
        let rules = rules.expect("the rules read");
        assert_eq!(
            (rules.tiberium_near_scan, rules.tiberium_far_scan),
            (6 * 256, 48 * 256)
        );
    }

    #[test]
    fn ra2_reads_moved_audiovisual_lists_under_stock_and_ares_readers() {
        struct Ra2OverrideGuard;
        impl Drop for Ra2OverrideGuard {
            fn drop(&mut self) {
                crate::util::ra2_launch::clear_override();
            }
        }

        let base = IniFile::from_str(
            "[Animations]\n\
             0=WCCLOUD1\n1=WCCLOUD2\n2=WCLBOLT1\n3=WCLBOLT3\n4=EXPLOLB\n5=TWLT026\n6=CUSTOMCLOUD\n\
             [Warheads]\n0=IonWH\n\
             [General]\nLightningWarhead=IonWH\n\
             [AudioVisual]\n\
             WeatherConClouds=WCCLOUD1,WCCLOUD2\n\
             WeatherConBolts=WCLBOLT1,WCLBOLT3\n\
             WeatherConBoltExplosion=EXPLOLB\n\
             BridgeExplosions=TWLT026\n",
        );
        let override_layer = IniFile::from_str(
            "[AudioVisual]\n\
             ShakeScreen=400\n\
             [General]\n\
             WeatherConClouds=CUSTOMCLOUD\n",
        );
        let av_only_override = IniFile::from_str(
            "[AudioVisual]\n\
             WeatherConClouds=CUSTOMCLOUD\n\
             WeatherConBolts=\n",
        );

        let _guard = Ra2OverrideGuard;
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);

            crate::util::ra2_launch::set_override(true);
            let rules = RuleSet::from_ini(&base).expect("RA2 rules read");
            assert_eq!(
                rules.general.weather_con_clouds,
                ["WCCLOUD1", "WCCLOUD2"],
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.general.weather_con_bolts,
                ["WCLBOLT1", "WCLBOLT3"],
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.general.weather_con_bolt_explosion, "EXPLOLB",
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.bridge_rules.explosions,
                ["TWLT026"],
                "ares_way={ares_way}"
            );

            // A later pass with an unrelated [AudioVisual] section still falls
            // back to [General] for a moved key absent from [AudioVisual].
            let mut layers = RulesLayerStack::new(base.clone());
            layers.push(
                crate::rules::native_processing::RulesLayerKind::Scenario,
                override_layer.clone(),
            );
            let overridden = RuleSet::from_rules_layers(&layers).expect("RA2 override reads");
            assert_eq!(
                overridden.general.weather_con_clouds,
                ["CUSTOMCLOUD"],
                "ares_way={ares_way}"
            );

            // A later pass with only [AudioVisual] (no [General]) still reads
            // moved lists and retains the prior list on an empty Key= value.
            let mut av_only_layers = RulesLayerStack::new(base.clone());
            av_only_layers.push(
                crate::rules::native_processing::RulesLayerKind::Scenario,
                av_only_override.clone(),
            );
            let av_only = RuleSet::from_rules_layers(&av_only_layers).expect("RA2 AV-only reads");
            assert_eq!(
                av_only.general.weather_con_clouds,
                ["CUSTOMCLOUD"],
                "ares_way={ares_way}"
            );
            assert_eq!(
                av_only.general.weather_con_bolts,
                ["WCLBOLT1", "WCLBOLT3"],
                "ares_way={ares_way}"
            );

            // YR mode never reads these moved keys from [AudioVisual].
            crate::util::ra2_launch::set_override(false);
            let yr_rules = RuleSet::from_ini(&base).expect("YR rules read");
            assert!(
                yr_rules.general.weather_con_clouds.is_empty(),
                "ares_way={ares_way}"
            );
            assert!(
                yr_rules.general.weather_con_bolts.is_empty(),
                "ares_way={ares_way}"
            );
            assert!(
                yr_rules.general.weather_con_bolt_explosion.is_empty(),
                "ares_way={ares_way}"
            );
            assert!(
                yr_rules.bridge_rules.explosions.is_empty(),
                "ares_way={ares_way}"
            );
        }
    }

    #[test]
    fn ra2_retail_rules_populate_lightning_storm_lists_under_stock_and_ares_readers() {
        let Some(bytes) = crate::rules::retail_ini_fixture::retail_archive_bytes("rules.ini")
        else {
            return;
        };
        struct Ra2OverrideGuard;
        impl Drop for Ra2OverrideGuard {
            fn drop(&mut self) {
                crate::util::ra2_launch::clear_override();
            }
        }
        let ini = IniFile::from_bytes(&bytes).expect("RA2 rules.ini parses");
        let _guard = Ra2OverrideGuard;
        crate::util::ra2_launch::set_override(true);
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let rules = RuleSet::from_ini(&ini).expect("RA2 retail rules read");
            assert_eq!(
                rules.general.weather_con_clouds,
                ["WCCLOUD1", "WCCLOUD2", "WCCLOUD3"],
                "ares_way={ares_way}"
            );
            // Retail RA2 [Animations] registers WCLBOLT1 and WCLBOLT3 (not
            // WCLBOLT2), so Ares's Find-only reader keeps those two while the
            // stock FindOrAllocate reader keeps all three.
            let expected_bolts: &[&str] = if ares_way {
                &["WCLBOLT1", "WCLBOLT3"]
            } else {
                &["WCLBOLT1", "WCLBOLT2", "WCLBOLT3"]
            };
            assert_eq!(
                rules.general.weather_con_bolts, expected_bolts,
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.general.weather_con_bolt_explosion, "EXPLOLB",
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.general.lightning_warhead, "IonWH",
                "ares_way={ares_way}"
            );
            assert!(
                !rules.general.metallic_debris.is_empty(),
                "ares_way={ares_way}"
            );
            assert_eq!(
                rules.bridge_rules.explosions,
                ["TWLT026", "TWLT036", "TWLT050", "TWLT070"],
                "ares_way={ares_way}"
            );
        }
    }

    /// A projectile allocates its `AirburstWeapon=` while the weapon sweep
    /// has already passed. The child weapon still reads its own fields
    /// (`Projectile=`, `Damage=`), as a Phobos airburst/splits child does.
    #[test]
    fn a_projectile_allocated_airburst_weapon_reads_its_fields() {
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nPrimary=PARENT\n\
             [PARENT]\nProjectile=PARENTP\nDamage=1\n\
             [PARENTP]\nAirburst=yes\nAirburstWeapon=CHILD\nCluster=1\n\
             [CHILD]\nProjectile=CHILDP\nDamage=8\nWarhead=HE\nRange=9\nSpeed=40\nROF=30\n\
             [WarheadTypes]\n0=HE\n[HE]\nVerses=100%\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("the rules read");
        let child = rules.weapon("CHILD").expect("the child weapon reads");
        assert_eq!(child.projectile.as_deref(), Some("CHILDP"));
        assert_eq!(child.damage, 8);
        assert_eq!(child.range_leptons, 9 * 256);
    }

    #[test]
    fn warhead_handles_follow_the_registry_order() {
        const COUNT: usize = 12;
        let mut text = String::from("[Warheads]\n");
        for index in 0..COUNT {
            text.push_str(&format!("{index}=Head{}\n", COUNT - index));
        }
        for number in 1..=COUNT {
            text.push_str(&format!("[Head{number}]\nVerses=100%\n"));
        }
        let ini = IniFile::from_str(&text);
        let first = RuleSet::from_ini(&ini).expect("the rules read");
        let second = RuleSet::from_ini(&ini).expect("the rules read");
        for index in 0..COUNT {
            let name = format!("Head{}", COUNT - index);
            let first_handle = first.warhead_handle(&name).expect("the warhead reads");
            let second_handle = second.warhead_handle(&name).expect("the warhead reads");
            assert_eq!(first_handle, second_handle, "{name} across loads");
            assert_eq!(first_handle.0 as usize, index, "{name} in registry order");
        }
    }

    /// game.exe's MovementZone reader (`0x0046A300`) knows no `CrusherAll`:
    /// its twelve names stop at WaterBeach, and an unknown name reads -1.
    #[test]
    fn ra2_reads_crusher_all_as_the_invalid_zone() {
        use crate::rules::locomotor_type::MovementZone;
        let ini = IniFile::from_str("[VehicleTypes]\n0=TANK\n[TANK]\nMovementZone=CrusherAll\n");
        let zone = |ra2| {
            crate::util::ra2_launch::set_override(ra2);
            let rules = RuleSet::from_ini(&ini);
            crate::util::ra2_launch::clear_override();
            rules
                .expect("the rules read")
                .object("TANK")
                .unwrap()
                .movement_zone
        };
        assert_eq!(zone(false), MovementZone::CrusherAll);
        assert_eq!(zone(true), MovementZone::Invalid);
    }

    #[test]
    fn projectile_handles_follow_the_weapons_that_name_them() {
        const COUNT: usize = 12;
        let mut text = String::from("[VehicleTypes]\n");
        for index in 0..=COUNT {
            text.push_str(&format!("{index}=Unit{index}\n"));
        }
        for index in 0..COUNT {
            let number = COUNT - index;
            text.push_str(&format!(
                "[Unit{index}]\nPrimary=Weapon{index}\n\
                 [Weapon{index}]\nDamage=10\nProjectile=Proj{number}\n\
                 [Proj{number}]\nAA=yes\n",
            ));
        }
        text.push_str(&format!(
            "[Unit{COUNT}]\nPrimary=Repeat\n[Repeat]\nDamage=10\nProjectile=Proj{COUNT}\n",
        ));
        let ini = IniFile::from_str(&text);
        let first = RuleSet::from_ini(&ini).expect("the rules read");
        let second = RuleSet::from_ini(&ini).expect("the rules read");
        for index in 0..COUNT {
            let name = format!("Proj{}", COUNT - index);
            let first_handle = first
                .projectile_handle(&name)
                .expect("the projectile reads");
            let second_handle = second
                .projectile_handle(&name)
                .expect("the projectile reads");
            assert_eq!(first_handle, second_handle, "{name} across loads");
            assert_eq!(first_handle.0 as usize, index, "{name} in weapon order");
        }
        assert_eq!(first.projectile_types.len(), COUNT);
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod deezire_compat {
    use super::*;

    #[test]
    fn deezire_compat_free_unit_prefers_registered_infantry_family() {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n0=MECHANIC\n[VehicleTypes]\n0=HARV\n[BuildingTypes]\n0=NADEPT\n\
             [MECHANIC]\nStrength=100\n[HARV]\nStrength=500\n\
             [NADEPT]\nStrength=1000\nFreeUnit=MECHANIC\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("the synthetic rules read");

        assert_eq!(
            rules.type_array_ids(ObjectCategory::Infantry),
            &["MECHANIC"]
        );
        assert_eq!(rules.type_array_ids(ObjectCategory::Vehicle), &["HARV"]);
        assert_eq!(
            rules.type_array_index(ObjectCategory::Infantry, "MECHANIC"),
            Some(0)
        );
        assert_eq!(
            rules.type_array_index(ObjectCategory::Vehicle, "MECHANIC"),
            None,
            "FreeUnit must not invent a duplicate VehicleTypes entry"
        );
        assert!(
            rules
                .object_in_category(ObjectCategory::Infantry, "MECHANIC")
                .is_some()
        );
        assert!(
            rules
                .object_in_category(ObjectCategory::Vehicle, "MECHANIC")
                .is_none()
        );
        let depot = rules
            .object_in_category(ObjectCategory::Building, "NADEPT")
            .expect("NADEPT reads");
        assert_eq!(depot.free_unit.as_deref(), Some("MECHANIC"));
        assert_eq!(rules.building_free_unit("NADEPT"), Some("MECHANIC"));
    }

    #[test]
    fn deezire_compat_free_unit_keeps_vehicle_resolution_for_vehicle_names() {
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=HARV\n[BuildingTypes]\n0=NAREFN\n\
             [HARV]\nStrength=500\n[NAREFN]\nStrength=1000\nFreeUnit=HARV\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("the synthetic rules read");
        let refinery = rules
            .object_in_category(ObjectCategory::Building, "NAREFN")
            .expect("NAREFN reads");
        assert_eq!(refinery.free_unit.as_deref(), Some("HARV"));
        assert_eq!(rules.building_free_unit("NAREFN"), Some("HARV"));
        assert_eq!(rules.type_array_ids(ObjectCategory::Vehicle), &["HARV"]);
    }

    #[test]
    fn deezire_compat_small_visceroid_without_section_loads_gracefully() {
        let ini = IniFile::from_str(
            "[General]\nSmallVisceroid=VISC_SML\n[VehicleTypes]\n0=HARV\n[HARV]\nStrength=500\n",
        );
        let rules =
            RuleSet::from_ini(&ini).expect("the synthetic rules read despite the missing section");
        let vehicles = rules.type_array_ids(ObjectCategory::Vehicle);
        assert!(
            vehicles.iter().any(|id| id == "VISC_SML"),
            "implicit allocation is retained: {vehicles:?}"
        );
        assert_eq!(
            rules.type_array_index(ObjectCategory::Vehicle, "VISC_SML"),
            Some(1)
        );
        assert!(
            rules
                .object_in_category(ObjectCategory::Vehicle, "VISC_SML")
                .is_some(),
            "the implicit allocation still projects a readable object body"
        );
    }

    #[test]
    fn deezire_compat_registered_building_and_vehicle_types_survive_arrays() {
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=TESTYARD\n1=TESTDEPOT\n[VehicleTypes]\n0=TESTHARV\n1=TESTTANK\n\
             [TESTYARD]\nStrength=1000\n[TESTDEPOT]\nStrength=800\n\
             [TESTHARV]\nStrength=500\n[TESTTANK]\nStrength=400\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("the synthetic rules read");
        assert_eq!(
            rules.type_array_ids(ObjectCategory::Building),
            &["TESTYARD", "TESTDEPOT"]
        );
        assert_eq!(
            rules.type_array_ids(ObjectCategory::Vehicle),
            &["TESTHARV", "TESTTANK"]
        );
        for (category, id) in [
            (ObjectCategory::Building, "TESTYARD"),
            (ObjectCategory::Building, "TESTDEPOT"),
            (ObjectCategory::Vehicle, "TESTHARV"),
            (ObjectCategory::Vehicle, "TESTTANK"),
        ] {
            assert!(
                rules.object_in_category(category, id).is_some(),
                "{id} object body"
            );
            assert!(
                rules.type_array_index(category, id).is_some(),
                "{id} array index"
            );
            assert!(rules.object(id).is_some(), "{id} build lookup");
        }
        assert_eq!(
            rules.object_count(),
            4,
            "no registered entry dropped or duplicated"
        );
    }

    #[test]
    fn default_projectile_reads_only_a_registered_none_bullet_type() {
        let ini =
            IniFile::from_str("[<none>]\nCluster=2\nClusterScatter.Min=0\nClusterScatter.Max=0\n");
        let weapon_ini = IniFile::from_str("[GUN]\nDamage=0\n");
        let mut weapon = WeaponType::from_ini_section("GUN", weapon_ini.section("GUN").unwrap());
        weapon.projectile = Some("<none>".to_string());
        let (projectiles, types, default, fallback) =
            parse_projectile_types(&ini, std::slice::from_ref(&weapon));
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].id, "<none>");
        assert_eq!(types[0].cluster, 2);
        assert_eq!(default, projectiles.get("<none>").copied());
        assert_eq!(fallback.cluster, 1);

        let ignored = IniFile::from_str("[NONE]\nCluster=3\n[<none>]\nCluster=4\n");
        let (_, types, default, fallback) = parse_projectile_types(&ignored, &[]);
        assert!(types.is_empty());
        assert!(default.is_none());
        assert_eq!(fallback.cluster, 1);
    }
}
