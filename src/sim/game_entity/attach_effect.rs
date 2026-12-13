//! Builtin Ares WarheadExt+88 effects, with one TechnoExt+20 instance owner.
//! Installed10058520/10058E00/100588E0/10042C30; see docs/en/ares-attach-effect.md.
use super::GameEntity;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::NativeF64Bits;
pub(crate) use receiver::apply_ares_attach_effect_detonation;
pub(crate) use receiver::destroy_ares_attach_effects;
pub(crate) use receiver::limbo_ares_attach_effects;
pub(crate) use receiver::reset_self_attach_effect_for_type_change;
pub(crate) use receiver::update_ares_attach_effects;
pub(crate) use receiver::validate_attached_stats_after_restore;
use std::hash::{Hash, Hasher};

/// Native instance+0 holds the shared descriptor pointer, belonging either
/// to a Warhead or to a concrete TechnoType (10058ED1 compares its owner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum EffectOrigin {
    Warhead(InternedId),
    TechnoType(crate::rules::object_type::ObjectCategory, InternedId),
}

impl EffectOrigin {
    fn settings<'a>(
        self,
        rules: &'a crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Option<&'a crate::rules::ares_warhead::AttachEffectRules> {
        match self {
            Self::Warhead(id) => rules
                .warhead(interner.try_resolve(id)?)
                .and_then(|wh| wh.ares_rules())
                .map(|ext| ext.attach_effect()),
            Self::TechnoType(category, id) => interner
                .object_type_in_category(id, category, rules)
                .and_then(|kind| kind.self_attach_effect()),
        }
    }

    fn for_type(entity: &GameEntity) -> Self {
        Self::TechnoType(entity.category().into(), entity.type_ref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum SelfEffectState {
    Pending(i32),
    // The native +2C counter survives while +31 is Applied/Disabled. A type
    // conversion clears only that flag, exposing the same counter again.
    Applied(i32),
    Disabled(i32),
}
impl Default for SelfEffectState {
    fn default() -> Self {
        // TechnoExt allocation10042CD7: +2C starts INT_MAX. Update10058F9D
        // substitutes the current descriptor's InitialDelay on first use.
        Self::Pending(i32::MAX)
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_speed_tests.rs"]
mod speed_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_firepower_tests.rs"]
mod firepower_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_decloak_tests.rs"]
mod decloak_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_self_cloak_tests.rs"]
mod self_cloak_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_armor_tests.rs"]
mod armor_tests;

#[cfg(all(test, tests_sim_c_g))]
#[path = "attach_rof_tests.rs"]
mod rof_tests;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct AttachedEffect {
    origin: EffectOrigin,
    animation: Option<u64>,
    remaining: i32,
    source_house: Option<InternedId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct AttachEffects {
    entries: Vec<AttachedEffect>,
    animations_hidden: bool,
    self_effect: SelfEffectState,
    rof_multiplier: NativeF64Bits,
}

impl AttachEffects {
    /// Whether this entity holds neither active Ares attach effects nor a
    /// pending self-effect whose type declares one, so `update_ares_attach_effects`
    /// is a no-op.
    #[inline]
    pub(crate) fn is_idle(&self, object: &crate::rules::object_type::ObjectType) -> bool {
        self.entries.is_empty()
            && !(matches!(self.self_effect, SelfEffectState::Pending(_))
                && object.self_attach_effect().is_some())
    }
}

impl Default for AttachEffects {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            animations_hidden: false,
            self_effect: SelfEffectState::default(),
            // Installed Ares TechnoExt constructor10042D98..10042DAC:
            // FLD1; FST qword[Ext+78], independent of crate baselines.
            rof_multiplier: NativeF64Bits::ONE,
        }
    }
}

struct AttachedStats {
    firepower: NativeF64Bits,
    speed: NativeF64Bits,
    armor: NativeF64Bits,
    cloak: bool,
    rof: NativeF64Bits,
}

impl GameEntity {
    fn attached_stats_from_entries(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> Result<AttachedStats, &'static str> {
        use crate::util::native_x87::MaskedX87Chop53 as X;
        //100460A0: Ext+80/+90 are permanent crate baselines. Firepower
        //10046176..180 spills binary64 after EACH ordered entry; Foot speed
        //1004618F remains on the x87 stack until the final580 store. Native
        //values: rules_oracle/ares_attach_firepower and ares_attach_speed.
        let mut firepower = self.seldom.crate_multipliers.crate_firepower();
        let mut speed = X::load_f64(self.foot_speed.crate_multiplier());
        let mut armor = self.seldom.crate_multipliers.crate_armor();
        let mut cloak = false;
        let mut rof = NativeF64Bits::ONE;
        for entry in &self.seldom.ares.attach_effects.entries {
            let settings = entry
                .origin
                .settings(rules, interner)
                .ok_or("attachment descriptor is absent from restored rules")?;
            firepower = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.firepower_multiplier()),
                X::load_f64(firepower),
            ));
            // Ares TechnoExt::RecalculateStats @10046192..10046199:
            // each ordered ArmorMultiplier multiplies Ext+88's aggregate,
            // spilling binary64 before the next entry; final Techno+158
            // is consumed by stock ReceiveDamage @701939 and EstimateDamage.
            armor = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.armor_multiplier()),
                X::load_f64(armor),
            ));
            // Installed Ares RecalculateStats10046184..1004618B:
            // descriptor+28, with a binary64 spill after each ordered factor.
            rof = X::store_f64_masked_chop(X::mul(
                X::load_f64(settings.rof_multiplier()),
                X::load_f64(rof),
            ));
            if self.category().is_foot() {
                speed = X::mul(speed, X::load_f64(settings.speed_multiplier()));
            }
            cloak |= settings.cloakable();
        }
        Ok(AttachedStats {
            firepower,
            speed: X::store_f64_masked_chop(speed),
            armor,
            cloak,
            rof,
        })
    }

    /// One100460A0 projection from the canonical attachment vector. Each
    /// scalar's existing owner holds its permanent and committed derived value.
    pub(crate) fn recompute_ares_attached_stats(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) {
        let stats = self
            .attached_stats_from_entries(rules, interner)
            .expect("live attachment belongs to the scenario rules");
        self.set_attached_firepower(stats.firepower);
        self.set_attached_armor(stats.armor);
        self.seldom.ares.attached_cloak = stats.cloak;
        // RecalculateStats10046130..10046134 commits Ext+78. The reload
        // consumer samples it on a later GetROF; existing timers stay intact.
        self.seldom.ares.attach_effects.rof_multiplier = stats.rof;
        if self.category().is_foot() {
            self.set_attached_speed(stats.speed);
        }
    }

    /// Effective `Techno+0x158`, the armor multiplier the receiver's damage
    /// build reads: Ares' derived value while attachments change it, else the
    /// permanent crate baseline.
    pub(crate) fn armor_multiplier(&self) -> NativeF64Bits {
        self.seldom
            .ares
            .attached_armor
            .unwrap_or(self.seldom.crate_multipliers.crate_armor())
    }

    /// Effective `Techno+0x160`, read by both FireAt and EstimateDamage.
    pub(crate) fn firepower_multiplier(&self) -> NativeF64Bits {
        self.seldom
            .ares
            .attached_firepower
            .unwrap_or(self.seldom.crate_multipliers.crate_firepower())
    }

    /// Live Foot+580, the multiplier GetCurrentSpeed reads. Crate eligibility
    /// reads the permanent baseline (`FootSpeedState::crate_multiplier`).
    pub(crate) fn speed_multiplier(&self) -> NativeF64Bits {
        if self.foot_speed.attached()
            && let Some(multiplier) = self.seldom.ares.attached_speed
        {
            return multiplier;
        }
        self.foot_speed.crate_multiplier()
    }

    pub(crate) fn set_attached_armor(&mut self, value: NativeF64Bits) {
        self.seldom.ares.attached_armor =
            (value != self.seldom.crate_multipliers.crate_armor()).then_some(value);
    }

    pub(crate) fn set_attached_firepower(&mut self, value: NativeF64Bits) {
        self.seldom.ares.attached_firepower =
            (value != self.seldom.crate_multipliers.crate_firepower()).then_some(value);
    }

    /// Whether an Ares attached effect grants the cloak capability.
    pub(crate) fn cloak_attached(&self) -> bool {
        self.seldom.ares.attached_cloak
    }

    /// The live cloak capability: an attached effect's, or the permanent one
    /// (the type's seed or a crate's grant).
    pub(crate) fn cloak_ability_active(&self, type_seed: bool) -> bool {
        self.seldom.ares.attached_cloak || self.stealth_ability.active(type_seed)
    }

    pub(crate) fn set_attached_speed(&mut self, value: NativeF64Bits) {
        let attached = value != self.foot_speed.crate_multiplier();
        self.foot_speed.set_attached(attached);
        self.seldom.ares.attached_speed = attached.then_some(value);
    }

    pub(crate) fn attached_rof_multiplier(&self) -> NativeF64Bits {
        self.seldom.ares.attach_effects.rof_multiplier
    }

    pub(crate) fn attached_effect_anims(&self) -> impl Iterator<Item = u64> + '_ {
        self.seldom
            .ares
            .attach_effects
            .entries
            .iter()
            .filter_map(|entry| entry.animation)
    }
    /// 10058737..10058745 publishes the replacement Anim on the effect at
    /// `index`, through
    /// [`EntityStore::hold_attached_effect_anim`](crate::sim::entity_store::EntityStore::hold_attached_effect_anim),
    /// returning the Anim it replaced.
    pub(in crate::sim) fn hold_attached_effect_anim(
        &mut self,
        index: usize,
        anim: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) -> Option<u64> {
        self.seldom
            .ares
            .attach_effects
            .entries
            .get_mut(index)
            .and_then(|entry| entry.animation.replace(anim))
    }
    pub(crate) fn attached_effect_anim_expired(&mut self, expired: u64) {
        //10058770 clears the held pointer, without restarting or erasing the effect.
        for entry in &mut self.seldom.ares.attach_effects.entries {
            if entry.animation == Some(expired) {
                entry.animation = None;
            }
        }
    }
    pub(crate) fn hash_attach_effects<H: Hasher>(&self, hasher: &mut H) {
        if !self.seldom.ares.attach_effects.entries.is_empty()
            || self.seldom.ares.attach_effects.animations_hidden
            || self.seldom.ares.attach_effects.self_effect != SelfEffectState::default()
            || self.seldom.ares.attach_effects.rof_multiplier != NativeF64Bits::ONE
        {
            b"ares-attach-effects-v1".hash(hasher);
            self.seldom.ares.attach_effects.hash(hasher);
        }
        if self.speed_multiplier() != self.foot_speed.crate_multiplier() {
            b"ares-foot-effective-speed-v1".hash(hasher);
            self.speed_multiplier().hash(hasher);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{
        projectile::ProjectileCoord,
        world::{FrameEffects, ObjectAiCtx, Simulation},
    };

    fn scene(discard: bool, reset: bool) -> (Simulation, RuleSet, u64, u64) {
        let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[VehicleTypes]\n0=EMITTER\n[BuildingTypes]\n0=TOWER\n[Warheads]\n0=AE_TEST\n[Animations]\n0=VISUAL\n\
             [EMITTER]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=PULSE\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
             [TOWER]\nStrength=1000\nArmor=steel\nCanPassiveAquire=no\n\
             [PULSE]\nDamage=0\nROF=1\nRange=9.5\nSpeed=100\nProjectile=INVIS\nWarhead=AE_TEST\n\
             [INVIS]\nAirburst=yes\nInviso=yes\nAG=yes\nAA=no\n\
             [AE_TEST]\nCellSpread=.7\nVerses=3%,3%,3%,3%,3%,3%,3%,3%,3%,3%,3%\nAffectsAllies=yes\nAttachEffect.Duration=5\nAttachEffect.Animation=VISUAL\nAttachEffect.DiscardOnEntry={}\nAttachEffect.AnimResetOnReapply={}\n",
            if discard { "yes" } else { "no" },
            if reset { "yes" } else { "no" }
        ));
        let art = IniFile::from_str("[TOWER]\nFoundation=1x1\n[VISUAL]\nRate=1\nEnd=4\n");
        let layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("VISUAL", 4);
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
        (sim, rules, target, source)
    }

    fn hit(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        alliances: &HouseAlliances,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        rules: &RuleSet,
        target: u64,
        source: Option<InternedId>,
    ) {
        let coord = crate::sim::movement::ground_pose::position_world_coord(
            &substrate.entities.get(target).unwrap().position,
        );
        apply_ares_attach_effect_detonation(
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
            alliances,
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
            ProjectileCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
            source,
            rules.warhead("AE_TEST").unwrap(),
            rules,
        );
    }

    #[test]
    fn attach_effect_native_histories_cover_reapply_pointer_limbo_and_retirement() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/rules_oracle/ares_attach_effect.json",
        ))
        .unwrap();
        for row in corpus["controls"].as_array().unwrap() {
            let (mut sim, rules, target, source) = scene(
                row["discard_on_entry"].as_bool().unwrap(),
                row["anim_reset_on_reapply"].as_bool().unwrap_or(false),
            );
            let source_house = sim.entities().get(source).unwrap().owner();
            sim.substrate
                .entities
                .status_mut_for_test(target)
                .unwrap()
                .deactivated_mut_for_test()
                .set_for_test(true);
            for step in row["steps"].as_array().unwrap() {
                match step["action"].as_str().unwrap() {
                    "prepared" => {}
                    "hit" => hit(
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
                        &sim.house_alliances,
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
                        &rules,
                        target,
                        Some(source_house),
                    ),
                    "reapply_other_source" => {
                        let other = sim.entities().get(target).unwrap().owner();
                        hit(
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
                            &sim.house_alliances,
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
                            &rules,
                            target,
                            Some(other),
                        );
                    }
                    "tick" => {
                        crate::sim::game_entity::attach_effect::receiver::update_ares_attach_effects(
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
                            &rules,
                        )
                    }
                    "limbo_on" | "limbo_off" => sim
                        .substrate
                        .entities
                        .status_mut_for_test(target)
                        .unwrap()
                        .lifecycle_mut_for_test()
                        .set_in_limbo_for_test(step["action"] == "limbo_on"),
                    "cloak_on" | "cloak_off" => {
                        sim.substrate
                            .entities
                            .get_mut(target)
                            .unwrap()
                            .cloak_or_insert_for_test(0)
                            .set_state_for_test(if step["action"] == "cloak_on" { 1 } else { 0 });
                    }
                    "pointer_expiry" => {
                        let held = sim
                            .entities()
                            .get(target)
                            .unwrap()
                            .seldom
                            .ares
                            .attach_effects
                            .entries[0]
                            .animation
                            .unwrap();
                        sim.notify_anim_pointer_expired(held);
                    }
                    // These are the exact native vector boundaries exercised by
                    // the corpus; production Limbo/DTOR call the same owners.
                    "remove" => super::receiver::limbo_ares_attach_effects(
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
                        &rules,
                    ),
                    "dtor" => sim.destroy_ares_attach_effects(target, &rules),
                    action => panic!("unknown native action {action}"),
                }
                let state = &sim
                    .entities()
                    .get(target)
                    .unwrap()
                    .seldom
                    .ares
                    .attach_effects;
                let label = format!("{} {}", row["name"], step["action"]);
                assert_eq!(
                    serde_json::json!(
                        state
                            .entries
                            .iter()
                            .map(|entry| entry.remaining)
                            .collect::<Vec<_>>()
                    ),
                    step["remaining"],
                    "{label}"
                );
                assert_eq!(
                    serde_json::json!(
                        state
                            .entries
                            .iter()
                            .map(|entry| entry.animation.is_some())
                            .collect::<Vec<_>>()
                    ),
                    step["animations"],
                    "{label}"
                );
                assert_eq!(
                    serde_json::json!(
                        state
                            .entries
                            .iter()
                            .map(|entry| entry.source_house == Some(source_house))
                            .collect::<Vec<_>>()
                    ),
                    step["owner_matches_source"],
                    "{label}"
                );
                assert_eq!(
                    serde_json::json!(
                        state
                            .entries
                            .iter()
                            .map(|entry| entry.animation.map(|id| sim
                                .anim(id)
                                .unwrap()
                                .runtime()
                                .loop_remaining))
                            .collect::<Vec<_>>()
                    ),
                    step["iterations"],
                    "{label}"
                );
                assert_eq!(
                    state.animations_hidden,
                    step["hidden"].as_bool().unwrap(),
                    "{label}"
                );
                let created: Vec<_> = sim.anims().map(|(&id, _)| id).collect();
                assert_eq!(
                    created.len() as u64,
                    step["ctor_count"].as_u64().unwrap(),
                    "{label}"
                );
                assert_eq!(
                    created
                        .iter()
                        .filter(|id| sim.pending_delete().contains_object(id))
                        .count() as u64,
                    step["uninit_count"].as_u64().unwrap(),
                    "{label}"
                );
            }
        }
    }

    #[test]
    fn temporal_hiding_preserves_the_building_effect_and_recreates_its_smoke() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=WARPER\n[BuildingTypes]\n0=TOWER\n\
             [Warheads]\n0=PULSE\n1=WARP\n2=VISIBLE\n[Animations]\n0=SMOKE\n\
             [TOWER]\nStrength=1000\nArmor=steel\nAttachEffect.Duration=-1\n\
             AttachEffect.InitialDelay=1\nAttachEffect.Animation=SMOKE\n\
             AttachEffect.TemporalHidesAnim=yes\nAttachEffect.FirepowerMultiplier=2\n\
             [PULSE]\nCellSpread=.7\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AffectsAllies=yes\nAttachEffect.Duration=5\nAttachEffect.Animation=SMOKE\n\
             AttachEffect.AnimResetOnReapply=yes\nAttachEffect.TemporalHidesAnim=yes\n\
             AttachEffect.ArmorMultiplier=2\n\
             [VISIBLE]\nCellSpread=.7\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AffectsAllies=yes\nAttachEffect.Duration=5\nAttachEffect.Animation=SMOKE\n\
             AttachEffect.TemporalHidesAnim=no\n\
             [WARPER]\nStrength=100\nPrimary=BEAM\n\
             [BEAM]\nDamage=1\nWarhead=WARP\n\
             [WARP]\nTemporal=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let art = IniFile::from_str("[TOWER]\nFoundation=1x1\n[SMOKE]\nRate=1\nEnd=4\n");
        let layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("SMOKE", 4);
        rules.install_art_data(registry);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        let target = sim
            .spawn_object("TOWER", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let source = sim
            .spawn_object("WARPER", "Americans", 12, 10, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let visit = |sim: &mut Simulation| {
            sim.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default())
        };
        let smoke = |sim: &Simulation| {
            sim.entities()
                .get(target)
                .unwrap()
                .attached_effect_anims()
                .collect::<Vec<_>>()
        };
        visit(&mut sim);
        assert!(smoke(&sim).is_empty());
        visit(&mut sim);
        let initial = smoke(&sim);
        assert_eq!(initial.len(), 1);
        let double = NativeF64Bits::from_bits(2.0_f64.to_bits());
        assert_eq!(
            sim.entities().get(target).unwrap().firepower_multiplier(),
            double
        );
        let coord = crate::sim::movement::ground_pose::position_world_coord(
            &sim.entities().get(target).unwrap().position,
        );
        let hit = |sim: &mut Simulation, warhead: &str| {
            sim.apply_ares_attach_effect_detonation(
                ProjectileCoord {
                    x: coord.x,
                    y: coord.y,
                    z: coord.z,
                },
                Some(sim.entities().get(source).unwrap().owner()),
                rules.warhead(warhead).unwrap(),
                &rules,
            );
        };
        hit(&mut sim, "PULSE");
        let both = smoke(&sim);
        assert_eq!(both.len(), 2);
        // A third effect uses the same art but stays visible during the attack.
        hit(&mut sim, "VISIBLE");
        let all = smoke(&sim);
        assert_eq!(all.len(), 3);
        let visible = *all.iter().find(|id| !both.contains(id)).unwrap();
        sim.temporal_initiate_warp(
            source,
            Some(target),
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        assert!(sim.entities().get(target).unwrap().temporal.is_warped());
        visit(&mut sim);
        assert_eq!(smoke(&sim), [visible]);
        assert!(both.iter().all(|&id| sim.object_is_pending_delete(id)));
        sim.process_pending_delete();
        assert!(both.iter().all(|&id| sim.anim(id).is_none()));
        // Even a forced reset must wait until the temporal attack ends.
        hit(&mut sim, "PULSE");
        assert_eq!(smoke(&sim), [visible]);
        let building = sim.entities().get(target).unwrap();
        assert_eq!(building.firepower_multiplier(), double);
        assert_eq!(building.armor_multiplier(), double);
        Simulation::temporal_let_go(
            &mut sim.substrate,
            &mut sim.houses,
            &mut sim.power_states,
            source,
            rules.ares_form(),
        );
        visit(&mut sim);
        let recreated = smoke(&sim);
        assert_eq!(recreated.len(), 3);
        assert!(recreated.iter().all(|id| !all.contains(id)));
    }

    #[test]
    fn attach_effect_parent_bullet_actual_ai_snapshot_and_limbo_use_one_owner() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::sim::combat::{TargetKind, world_fire::FireVisit};
        let (mut sim, rules, target, source) = scene(false, false);
        sim.commit_fire_visit(
            FireVisit::Direct {
                id: source,
                target: TargetKind::Entity(target),
                weapon_index: 0,
            },
            &rules,
            None,
            &mut FrameEffects::empty(),
        );
        let bullets: Vec<_> = sim.projectiles.iter().map(|(&id, _)| id).collect();
        assert_eq!(bullets.len(), 1);
        for id in bullets {
            sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default());
        }
        let victim = sim.entities().get(target).unwrap();
        assert_eq!(victim.seldom.ares.attach_effects.entries[0].remaining, 5);
        let anim = victim.seldom.ares.attach_effects.entries[0]
            .animation
            .unwrap();
        assert_eq!(
            sim.anim(anim).unwrap().owner_house(),
            Some(sim.entities().get(source).unwrap().owner())
        );
        let attachments_before = victim.seldom.ares.attach_effects.clone();
        let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "AE", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&saved)
            .unwrap()
            .sim;
        // Anim's Logic membership byte is deliberately not serialized. Use
        // the production post-read owner to reconstruct it from Logic's saved
        // order before hashing or resuming an actor (AnimObject::hash_state).
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored
                .entities()
                .get(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects,
            attachments_before
        );
        // Ordinary native load reseeds Scenario RNG and rebuilds navigation
        // (67E8CD ->581F50), so it is not a byte-for-byte rollback. Compare
        // the existing owner digests, excluding that deliberate navigation
        // transition, plus the complete held Anim hash below. Do not change
        // production hashing or manufacture a second snapshot restore path.
        for (loaded, before) in restored
            .hash_owner_diagnostics_for_test()
            .into_iter()
            .zip(sim.hash_owner_diagnostics_for_test())
        {
            if loaded.0 != "navigation_history" {
                assert_eq!(loaded, before, "restored owner {}", loaded.0);
            }
        }
        let anim_digest = |world: &Simulation| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            world.anim(anim).unwrap().hash(&mut hasher);
            hasher.finish()
        };
        assert_eq!(anim_digest(&restored), anim_digest(&sim));
        restored.object_ai_visit_one(target, Some(&rules), &mut ObjectAiCtx::default());
        assert_eq!(
            restored
                .entities()
                .get(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .entries[0]
                .remaining,
            4
        );
        restored.techno_limbo_with_rules(target, &rules);
        assert!(
            restored
                .entities()
                .get(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .entries[0]
                .animation
                .is_none()
        );
        assert!(restored.pending_delete().contains_object(&anim));
        crate::sim::game_entity::attach_effect::receiver::update_ares_attach_effects(
            restored.object_placement_scope_depth(),
            &mut restored.substrate,
            &mut restored.interner,
            &restored.building_upgrade_art_names,
            &mut restored.terrain_objects,
            &restored.ore_growth_config,
            &mut restored.ore_growth_state,
            &restored.session,
            &mut restored.scenario_rng,
            &mut restored.native_unique_ids,
            &mut restored.fog,
            &mut restored.lifecycle_test_events,
            &mut restored.sound_events,
            &mut restored.projectiles,
            &mut restored.waves,
            &mut restored.expiry_listeners,
            &mut restored.map.resolved_terrain,
            &restored.map.shared_cell_dummy,
            &mut restored.map.overlay_grid,
            &mut restored.map.smudge_grid,
            &mut restored.dirty_cells,
            &restored.power_states,
            &mut restored.alpha_shapes,
            target,
            &rules,
        );
        assert_eq!(
            restored
                .entities()
                .get(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .entries[0]
                .remaining,
            4
        );
        // Ordinary UnInit and its deferred drain reach the shared Techno DTOR.
        restored.uninit_with_rules(target, &rules);
        restored.process_pending_delete_with(&rules, &mut FrameEffects::empty(), 1, false);
        assert!(restored.entities().get(target).is_none());
    }
}

mod receiver {
    use super::*;
    use crate::rules::{ruleset::RuleSet, warhead_type::WarheadType};
    use crate::sim::{
        anim_class::AnimWorldCoord, components::AnimClassSpawnDescriptor, world::Simulation,
    };

    impl Simulation {
        /// The first temporal update hides only opted-in animations. The
        /// common update recreates them when the target resumes, using
        /// the same saved flag as cloak and transport entry.
        pub(crate) fn hide_temporal_attach_effect_anims(&mut self, target: u64, rules: &RuleSet) {
            let Some(victim) = self.substrate.entities.get_mut(target) else {
                return;
            };
            let state = &mut victim.seldom.ares.attach_effects;
            if state.animations_hidden {
                return;
            }
            state.animations_hidden = true;
            for index in 0..state.entries.len() {
                let Some(entry) =
                    self.substrate.entities.get_mut(target).and_then(|victim| {
                        victim.seldom.ares.attach_effects.entries.get_mut(index)
                    })
                else {
                    break;
                };
                if entry
                    .origin
                    .settings(rules, &self.interner)
                    .is_some_and(|settings| settings.temporal_hides_anim())
                    && let Some(anim) = entry.animation.take()
                {
                    self.destroy_anim_with_context(anim, rules);
                }
            }
        }

        /// Bullet46920B ->100536E0 calls AE10052700 after EMP. Source is the
        /// House captured from the live firer before either effect, not a Techno.
        /// Area damage calls it too (`world_receiver::apply_area_damage`): Ares
        /// `WarheadTypeExt::Detonate` applies the warhead's `AttachEffect` at
        /// the detonation point whatever delivered it.
        pub(crate) fn apply_ares_attach_effect_detonation(
            &mut self,
            impact: crate::sim::projectile::ProjectileCoord,
            source_house: Option<InternedId>,
            warhead: &WarheadType,
            rules: &RuleSet,
        ) {
            apply_ares_attach_effect_detonation(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                impact,
                source_house,
                warhead,
                rules,
            )
        }
    }

    /// Bullet46920B ->100536E0 calls AE10052700 after EMP. Source is the
    /// House captured from the live firer before either effect, not a Techno.
    pub(crate) fn apply_ares_attach_effect_detonation(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        alliances: &HouseAlliances,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        impact: crate::sim::projectile::ProjectileCoord,
        source_house: Option<InternedId>,
        warhead: &WarheadType,
        rules: &RuleSet,
    ) {
        let Some(extension) = warhead.ares_rules() else {
            return;
        };
        let settings = extension.attach_effect();
        if settings.duration() == 0 {
            return;
        }
        let targets = crate::sim::game_entity::emp::ares_cell_spread_items(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.voxel_anims,
            &*interner,
            &*terrain_objects,
            resolved_terrain.as_ref(),
            impact,
            warhead.cell_spread_f64,
            rules,
        );
        for target in targets {
            let Some((victim, core)) = substrate.entities.get_with_core(target) else {
                continue;
            };
            let status = core.status();
            let Some(kind) = interner.object_type(victim.type_ref(), rules) else {
                continue;
            };
            let allied = source_house.is_some_and(|source| {
                crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    &*interner,
                    source,
                    victim.owner(),
                )
            });
            if status.in_limbo()
                || !status.is_object_alive()
                || !core.is_alive()
                || !extension.can_affect_house(
                    source_house.is_some(),
                    source_house == Some(victim.owner()),
                    allied,
                    warhead.affects_allies,
                )
                || f64::from_bits(warhead.interaction(kind.armor_id()).multiplier().bits()).abs()
                    < 0.001
            {
                continue;
            }
            let wh = interner.intern(&warhead.id);
            attach_ares_effect(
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
                target,
                EffectOrigin::Warhead(wh),
                settings.duration(),
                source_house,
                rules,
            );
        }
    }

    /// AttachEffectTypeClass::Attach10058520 is shared by ground WH and
    /// self descriptors. It owns IC admission, refresh, animation creation,
    /// aggregate publication and forced-uncloak ordering for both callers.
    fn attach_ares_effect(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        origin: EffectOrigin,
        duration: i32,
        source_house: Option<InternedId>,
        rules: &RuleSet,
    ) -> bool {
        let Some(settings) = origin.settings(rules, &*interner) else {
            return false;
        };
        let Some(victim) = substrate.entities.get(target) else {
            return false;
        };
        if !settings.penetrates_iron_curtain()
            && crate::sim::superweapon::invulnerability::is_invulnerable(
                victim.invulnerability.as_ref(),
                session.binary_frame(),
            )
        {
            return false;
        }
        let repeated = (!settings.cumulative())
            .then(|| {
                substrate
                    .entities
                    .get(target)
                    .unwrap()
                    .seldom
                    .ares
                    .attach_effects
                    .entries
                    .iter()
                    .position(|entry| entry.origin == origin)
            })
            .flatten();
        if let Some(index) = repeated {
            let victim = substrate.entities.get_mut(target).unwrap();
            victim.seldom.ares.attach_effects.entries[index].remaining = settings.duration();
            //100585BB preserves the first source House on reapplication.
            if settings.animation().is_some() && settings.anim_reset_on_reapply() {
                create_attached_effect_anim(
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
                    target,
                    index,
                    rules,
                );
            }
        } else {
            let victim = substrate.entities.get_mut(target).unwrap();
            let index = victim.seldom.ares.attach_effects.entries.len();
            victim
                .seldom
                .ares
                .attach_effects
                .entries
                .push(AttachedEffect {
                    origin,
                    animation: None,
                    remaining: duration,
                    source_house,
                });
            create_attached_effect_anim(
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
                target,
                index,
                rules,
            );
            //1005869F follows animation creation; callbacks before
            //that call still see the previously committed stats.
            if let Some(victim) = substrate.entities.get_mut(target) {
                victim.recompute_ares_attached_stats(rules, &*interner);
            }
        }
        // Ares AttachEffectTypeClass::Attach @100586A4..100586C0:
        // new and refreshed entries share this tail, after animation
        // creation and any aggregate. Virtual +45C(true) is stock
        // StartUncloaking @7036C0; its owner rejects states 0/3 and
        // suppresses the sound without restarting an active transition.
        if settings.force_decloak() {
            let speed = substrate
                .entities
                .get(target)
                .and_then(|victim| interner.object_type(victim.type_ref(), rules))
                .map(|kind| {
                    (
                        kind.cloaking_speed,
                        kind.cloaking_stages(rules.general.cloaking_stages),
                    )
                });
            if let Some((speed, stages)) = speed {
                substrate.update_cloak(target, |cloak| {
                    cloak.start_uncloaking(session.binary_frame() as i32, speed, stages, true);
                });
            }
        }

        true
    }

    fn create_attached_effect_anim(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        index: usize,
        rules: &RuleSet,
    ) {
        let Some(victim) = substrate.entities.get(target) else {
            return;
        };
        if matches!(victim.cloak().map(|cloak| cloak.state()), Some(1 | 2)) {
            return;
        }
        let Some(entry) = victim.seldom.ares.attach_effects.entries.get(index) else {
            return;
        };
        let source = entry.source_house;
        let Some(settings) = entry.origin.settings(rules, interner) else {
            return;
        };
        if victim.temporal.is_warped() && settings.temporal_hides_anim() {
            return;
        }
        let Some(name) = settings.animation() else {
            return;
        };
        let coord = crate::sim::movement::ground_pose::position_world_coord(&victim.position);
        let world = AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        };
        let (rx, ry, sub_x, sub_y, z) = world.to_cell_sub_z();
        let name = interner.intern(name);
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
            //10058737..10058745 publishes the replacement before calling
            //old Anim.UnInit. Its pointer-expiry callback must compare
            //against the new reference, not erase it. Early gates above
            //leave the previous animation intact.
            let old = substrate
                .entities
                .hold_attached_effect_anim(target, index, anim);
            if let Some(old) = old {
                crate::sim::anim_class::destroy_anim_with_context(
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
                    old,
                    rules,
                );
            }
            crate::sim::anim_class::set_anim_owner_object(
                &mut *substrate,
                &*interner,
                &mut *terrain_objects,
                resolved_terrain.as_ref(),
                anim,
                Some(target),
                rules,
            );
            substrate.anims.get_mut(anim).unwrap().hold_loops();
            if let Some(source) = source {
                substrate.set_anim_owner_house(anim, source);
            }
        }
    }

    fn retire_attached_effect_anim(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        index: usize,
        rules: &RuleSet,
    ) {
        let anim = substrate
            .entities
            .get_mut(target)
            .and_then(|victim| victim.seldom.ares.attach_effects.entries.get_mut(index))
            .and_then(|entry| entry.animation.take());
        if let Some(anim) = anim {
            crate::sim::anim_class::destroy_anim_with_context(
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
                anim,
                rules,
            );
        }
    }

    /// Common head1004B434, before delayed EMP/power recovery1004B528.
    /// Actual actor visits own the clock; passenger/chrono/limbo skip it.
    pub(crate) fn update_ares_attach_effects(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        rules: &RuleSet,
    ) {
        let Some((victim, status)) = substrate.entities.get_with_status(target) else {
            return;
        };
        if status.in_limbo()
            || victim.chrono_warp_latch()
            || victim.passenger_role().inside_transport_id().is_some()
        {
            return;
        }
        if victim.seldom.ares.attach_effects.entries.is_empty()
            && !matches!(
                victim.seldom.ares.attach_effects.self_effect,
                SelfEffectState::Pending(_)
            )
        {
            return;
        }
        let own_origin = EffectOrigin::for_type(victim);
        let own_settings = own_origin.settings(rules, &*interner);
        let deactivated = status.is_offline();
        let hidden = matches!(victim.cloak().map(|cloak| cloak.state()), Some(1 | 2));
        if !victim.seldom.ares.attach_effects.entries.is_empty()
            && hidden != victim.seldom.ares.attach_effects.animations_hidden
        {
            let len = victim.seldom.ares.attach_effects.entries.len();
            for index in 0..len {
                if hidden {
                    retire_attached_effect_anim(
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
                        target,
                        index,
                        rules,
                    );
                } else {
                    create_attached_effect_anim(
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
                        target,
                        index,
                        rules,
                    );
                }
            }
            substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .animations_hidden = hidden;
        }
        // Update10058EC0..10058EEF decrements positive counters. Only
        // a descriptor owned by the actor's current Type has self-effect
        // deactivation/expiry semantics; ordinary WH effects are unchanged.
        let mut index = 0;
        let mut expired = false;
        loop {
            let Some(victim) = substrate.entities.get_mut(target) else {
                break;
            };
            let effects = &mut victim.seldom.ares.attach_effects;
            let Some(entry) = effects.entries.get_mut(index) else {
                break;
            };
            if entry.remaining > 0 {
                entry.remaining -= 1;
            }
            if entry.origin == own_origin {
                if deactivated {
                    entry.remaining = 0;
                }
                if entry.remaining == 0 {
                    effects.self_effect = SelfEffectState::Pending(
                        own_settings.expect("current self descriptor").delay(),
                    );
                }
            }
            if entry.remaining == 0 {
                expired = true;
                retire_attached_effect_anim(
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
                    target,
                    index,
                    rules,
                );
                substrate
                    .entities
                    .get_mut(target)
                    .unwrap()
                    .seldom
                    .ares
                    .attach_effects
                    .entries
                    .remove(index);
            } else {
                index += 1;
            }
        }
        //10058F70 compacts all expired entries before the single
        //10058F79 aggregate. Visibility-only work never recomputes it.
        if expired && let Some(victim) = substrate.entities.get_mut(target) {
            victim.recompute_ares_attached_stats(rules, &*interner);
        }
        //10058F82..10058FE7 runs after compaction/recompute. Positive
        // delays count even while deactivated; zero retries IC admission,
        // and a negative delay stays pending without attaching.
        let Some(SelfEffectState::Pending(saved_delay)) = substrate
            .entities
            .get(target)
            .map(|victim| victim.seldom.ares.attach_effects.self_effect)
        else {
            return;
        };
        let Some(settings) = own_settings else {
            return;
        };
        if settings.duration() == 0 {
            substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .self_effect = SelfEffectState::Disabled(saved_delay);
            return;
        }
        let delay = if saved_delay == i32::MAX {
            settings.initial_delay()
        } else {
            saved_delay
        };
        if delay > 0 {
            substrate
                .entities
                .get_mut(target)
                .unwrap()
                .seldom
                .ares
                .attach_effects
                .self_effect = SelfEffectState::Pending(delay - 1);
        } else if delay == 0 && !deactivated {
            let owner = substrate.entities.get(target).unwrap().owner();
            if attach_ares_effect(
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
                target,
                own_origin,
                settings.duration(),
                Some(owner),
                rules,
            ) {
                substrate
                    .entities
                    .get_mut(target)
                    .unwrap()
                    .seldom
                    .ares
                    .attach_effects
                    .self_effect = SelfEffectState::Applied(saved_delay);
            }
        }
    }

    /// Ares conversion10043792 -> vector RemoveType100589F0 clears the
    /// applied flag without resetting its counter, then erases the first
    /// descriptor owned by the old Type. Warhead-owned effects survive.
    pub(crate) fn reset_self_attach_effect_for_type_change(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        old_type: InternedId,
        rules: &RuleSet,
    ) {
        let Some(victim) = substrate.entities.get_mut(target) else {
            return;
        };
        let origin = EffectOrigin::TechnoType(victim.category().into(), old_type);
        let delay = match victim.seldom.ares.attach_effects.self_effect {
            SelfEffectState::Pending(delay)
            | SelfEffectState::Applied(delay)
            | SelfEffectState::Disabled(delay) => delay,
        };
        victim.seldom.ares.attach_effects.self_effect = SelfEffectState::Pending(delay);
        let animation = victim
            .seldom
            .ares
            .attach_effects
            .entries
            .iter()
            .position(|entry| entry.origin == origin)
            .and_then(|index| {
                victim
                    .seldom
                    .ares
                    .attach_effects
                    .entries
                    .remove(index)
                    .animation
            });
        if let Some(animation) = animation {
            crate::sim::anim_class::destroy_anim_with_context(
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
                animation,
                rules,
            );
        }
    }

    /// Remove6F6AC9 ->1004B140 ->100588E0. Ordinary attachments survive
    /// boarding with a paused duration; DiscardOnEntry removes the entry.
    pub(crate) fn limbo_ares_attach_effects(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        string_interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        rules: &RuleSet,
    ) {
        let Some(victim) = substrate.entities.get(target) else {
            return;
        };
        if victim.seldom.ares.attach_effects.entries.is_empty() {
            return;
        }
        let len = victim.seldom.ares.attach_effects.entries.len();
        substrate
            .entities
            .get_mut(target)
            .unwrap()
            .seldom
            .ares
            .attach_effects
            .animations_hidden = true;
        for index in 0..len {
            retire_attached_effect_anim(
                object_placement_scope_depth,
                substrate,
                string_interner,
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
                target,
                index,
                rules,
            );
        }
        let interner = &*string_interner;
        let victim = substrate.entities.get_mut(target).unwrap();
        victim.seldom.ares.attach_effects.entries.retain(|entry| {
            !entry
                .origin
                .settings(rules, interner)
                .is_some_and(|settings| settings.discard_on_entry())
        });
        //100588E0's removal result gates1004B197. Merely hiding held
        //animations leaves the previously committed stats untouched.
        if victim.seldom.ares.attach_effects.entries.len() != len {
            victim.recompute_ares_attached_stats(rules, interner);
        }
    }

    impl Simulation {
        /// [`destroy_ares_attach_effects`] on the world's owners, for callers that hold the world.
        #[cfg(test)]
        pub(crate) fn destroy_ares_attach_effects(&mut self, target: u64, rules: &RuleSet) {
            destroy_ares_attach_effects(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                target,
                rules,
            )
        }
    }

    /// TechnoDTOR6F4500 ->10046FA0 ->10042C30, before the stock voice tail.
    pub(crate) fn destroy_ares_attach_effects(
        object_placement_scope_depth: u32,
        substrate: &mut ObjectSubstrate,
        interner: &mut crate::sim::intern::StringInterner,
        building_upgrade_art_names: &BuildingUpgradeArtNames,
        terrain_objects: &mut TerrainObjectStore,
        ore_growth_config: &OreGrowthConfig,
        ore_growth_state: &mut OreGrowthState,
        session: &ScenarioSession,
        rng: &mut SimRng,
        native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
        fog: &mut FogState,
        lifecycle_test_events: &mut LifecycleTestEvents,
        sounds: &mut FrameChannel<SimSoundEvent>,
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
        target: u64,
        rules: &RuleSet,
    ) {
        let len = substrate
            .entities
            .get(target)
            .map_or(0, |victim| victim.seldom.ares.attach_effects.entries.len());
        for index in 0..len {
            retire_attached_effect_anim(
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
                target,
                index,
                rules,
            );
        }
        if let Some(victim) = substrate.entities.get_mut(target) {
            victim.seldom.ares.attach_effects.entries.clear();
        }
    }

    pub(crate) fn validate_attached_stats_after_restore(
        entities: &EntityStore,
        pending_delete: &DeferredDeleteQueue,
        interner: &crate::sim::intern::StringInterner,
        rules: &RuleSet,
    ) -> Result<(), (u64, &'static str)> {
        for (id, victim) in entities.iter_sorted() {
            // DTOR intentionally does not aggregate a retiring actor.
            if pending_delete.contains_object(&id) {
                continue;
            }
            let expected = victim
                .attached_stats_from_entries(rules, interner)
                .map_err(|reason| (id, reason))?;
            if victim.firepower_multiplier() != expected.firepower {
                return Err((
                    id,
                    "saved attached firepower differs from its baseline and effects",
                ));
            }
            if victim.speed_multiplier() != expected.speed {
                return Err((
                    id,
                    "saved attached speed differs from its baseline and effects",
                ));
            }
            if victim.armor_multiplier() != expected.armor {
                return Err((
                    id,
                    "saved attached armor differs from its baseline and effects",
                ));
            }
            if victim.cloak_attached() != expected.cloak {
                return Err((id, "saved attached cloak ability differs from its effects"));
            }
            if victim.attached_rof_multiplier() != expected.rof {
                return Err((id, "saved attached ROF differs from its effects"));
            }
        }
        Ok(())
    }
}
