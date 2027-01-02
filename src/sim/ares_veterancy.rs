//! Optional Ares rank changes: `TechnoExt::UpdateVeterancy` (`10046AF0`),
//! which replaces the stock promotion detector (`TechnoClass_Update_Veterancy`
//! `1004F2E0`, hook `0x006FA054..0x006FA14B`) and also promotes a gunner or
//! garrison occupant the moment it earns a kill (`1004F2C7`). The kill award
//! itself is `combat::record_kill`'s; the rules are `rules::ares_veterancy`.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ares_veterancy::PromotedRank;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::{LEVEL_ELITE, LEVEL_UNSAMPLED, LEVEL_VETERAN};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::world::FrameChannel;
use crate::sim::world::entity_object_type;
use crate::sim::world::object_placement_scope_active;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

impl Simulation {
    /// `TechnoExt::UpdateVeterancy(pThis, silent, flash)` (`10046AF0`).
    ///
    /// Nothing happens while the rank cache (`+0x13C`) already holds the
    /// accumulator's level; a never-sampled object only caches it. Otherwise,
    /// in this order:
    /// - `Promote.IncludePassengers` copies the accumulator onto every
    ///   trainable passenger (cargo head first) and updates each silently,
    ///   without flash (`10046B54..10046BA2`);
    /// - a veteran or elite rank picks its `Promote.*Sound` (else
    ///   `UpgradeVeteranSound`/`UpgradeEliteSound`), its `Promote.*Flash`
    ///   (else RulesExt `VeteranFlashTimer` / `EliteFlashTimer`), its
    ///   `EVA.*Promoted`, its `Promote.*Type` and its `Promote.*Experience`;
    ///   a demotion picks none of them;
    /// - a `Promote.*Type` converts in place (ConvertToType `10043650`); only
    ///   after a successful conversion is a nonzero experience added, the
    ///   rank re-read and the attached stats recalculated (`100460A0`);
    /// - unless silent, the owner's sound and EVA are queued (the app keeps
    ///   the human-player gate, `10046D03..10046D2D`) at the Transporter's
    ///   Location when it has one;
    /// - with `flash`, a positive duration seeds `+0xF0`;
    /// - the cache stores the final level.
    pub(crate) fn update_ares_veterancy(
        &mut self,
        id: u64,
        silent: bool,
        flash: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((mut level, cached)) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| (entity.veterancy.level(), entity.veterancy.rank_cache()))
        else {
            return;
        };
        if cached == level {
            return;
        }
        // Phobos `TechnoExt::ShowPromoteAnim`: Ares replaces the stock
        // promotion block the `0x6FA07A` hook sits in, so the Ares rank
        // update plays the same tier animation on a sampled crossing.
        if cached != LEVEL_UNSAMPLED
            && rules.phobos()
            && let Some(owner) = self.substrate.entities.get(id).map(|entity| entity.owner())
        {
            crate::sim::world::techno_ai::common_body::show_promote_anim(
                self, rules, id, owner, level,
            );
        }
        // The rank a promotion reached, for the Wasm module `Promoted`.
        let mut promoted = None;
        if cached != LEVEL_UNSAMPLED
            && let Some(object) = self
                .substrate
                .entities
                .get(id)
                .and_then(|entity| entity_object_type(&self.interner, entity, rules))
        {
            let ext = object.ares_veterancy();
            if ext.include_passengers()
                && let Some(entity) = self.substrate.entities.get(id)
            {
                let raw = entity.veterancy.raw();
                // A copy: each passenger's own rank update below runs through
                // `&mut self` (its promotion and its own passengers), so the
                // walk keeps the cargo this change saw.
                let passengers = entity
                    .passenger_role()
                    .cargo()
                    .map(|cargo| cargo.passengers().to_vec())
                    .unwrap_or_default();
                for passenger in passengers {
                    let trainable = self
                        .substrate
                        .entities
                        .get(passenger)
                        .and_then(|entity| entity_object_type(&self.interner, entity, rules))
                        .is_some_and(|object| object.trainable);
                    if !trainable {
                        continue;
                    }
                    if let Some(entity) = self.substrate.entities.get_mut(passenger) {
                        entity.veterancy.inherit_raw(raw);
                    }
                    self.update_ares_veterancy(passenger, true, false, rules, effects);
                }
            }
            let rank = match level {
                LEVEL_VETERAN => Some(PromotedRank::Veteran),
                LEVEL_ELITE => Some(PromotedRank::Elite),
                _ => None,
            };
            if let Some(rank) = rank {
                let elite = rank == PromotedRank::Elite;
                promoted = Some(if elite { 2 } else { 1 });
                let global_sound = if elite {
                    rules.general.upgrade_elite_sound.as_deref()
                } else {
                    rules.general.upgrade_veteran_sound.as_deref()
                };
                // Veteran10046BBA..10046BD6 and elite10046C12..10046C2D:
                // an unset NullableIdx<Voc> falls back to Rules+228/+22C,
                // an explicit -1 silences the cue but not the EVA.
                let sound = object
                    .promotion_sound_override(elite)
                    .unwrap_or(global_sound);
                let flash_frames = ext.flash(rank).unwrap_or(if elite {
                    rules.general.elite_flash_timer
                } else {
                    rules.ares_veterancy().veteran_flash_timer()
                });
                let eva = object.promotion_eva(elite);
                if let Some(target) = ext.promote_type(rank).cloned()
                    && self.convert_techno_type(id, &target, rules, effects)
                    && let Some(entity) = self.substrate.entities.get_mut(id)
                    && entity.veterancy.add_promotion_experience(
                        ext.promote_experience(rank),
                        rules.general.veteran_cap,
                    )
                {
                    level = entity.veterancy.level();
                    entity.recompute_ares_attached_stats(rules, &self.interner);
                }
                if !silent {
                    emit_ares_promotion(
                        &self.substrate.entities,
                        &mut self.interner,
                        &mut self.sound_events,
                        self.map.resolved_terrain.as_ref(),
                        id,
                        sound,
                        eva,
                    );
                }
                if flash
                    && flash_frames > 0
                    && let Some(flashing) = self.substrate.entities.flashing_mut(id)
                {
                    flashing.start(flash_frames);
                }
            }
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.veterancy.store_level(level);
        }
        // Wasm module `Promoted` (1 veteran, 2 elite), after the rank is
        // stored; a silent update (a passenger, a gunner) raises it too.
        if let Some(rank) = promoted {
            self.raise_module_event(rules, effects, ModuleEvent::promoted(id, rank));
        }
    }
}

/// UpdateVeterancy10046D2F..10046D54: VocClass::PlayAt at the
/// Transporter's (`+0x11C`) Location when it rides in one, else its own,
/// then VoxClass::PlayIndex. The app plays both only for a human player.
fn emit_ares_promotion(
    entities: &EntityStore,
    interner: &mut StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    sound: Option<&str>,
    eva: Option<&str>,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let owner = entity.owner();
    let type_id = entity.type_ref();
    let (source, source_status) = entity
        .passenger_role()
        .transporter()
        .and_then(|transporter| entities.get_with_status(transporter))
        .unwrap_or((entity, status));
    let world = crate::sim::movement::ground_pose::object_location(
        source,
        source_status.on_bridge(),
        terrain,
    )
    .into();
    let sound_id = sound.map(|name| interner.intern(name));
    let eva = eva.map(|name| interner.intern(name));
    sounds.emit(SimSoundEvent::UnitPromoted {
        owner,
        sound_id,
        type_id,
        world,
        eva,
    });
}

/// `HouseExt::UpdateAcademy` (`10022760`) at the four building hooks:
/// an `IsAcademy` building (BuildingTypeExt+138) joins (`added`) or
/// leaves its current owner's Academies. Placement (`0x00446366` ->
/// `10023750`) and the captor (`0x004491D5` -> `10023650`) add
/// unconditionally; Limbo (`0x00445905`) and the captured owner
/// (`0x00448AB2`) remove through `10023690`, only while the building is
/// marked (Object+74).
pub(crate) fn update_ares_academy_membership(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    added: bool,
    rules: &RuleSet,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    if !entity.category().is_structure()
        || (!added && !status.cell_marked())
        || !entity_object_type(interner, entity, rules)
            .is_some_and(|object| object.academy().is_academy())
    {
        return;
    }
    let owner = entity.owner();
    if let Some(house) = houses.get_mut(&owner) {
        house.update_ares_academy(id, added);
    }
}

/// `HouseExt::ApplyAcademy` (`10020750`) for a just-constructed `techno`
/// of type `object`, at the end of its InitFromType (hooks `0x00517D51`,
/// `0x00735678`/`0x0074689B`, `0x00413FD2`, `0x00442D1B`, after the spy
/// veterancy). Skipped inside the A8E7AC placement scope and for an
/// untrainable type. The class is the object's own, except that a Unit
/// counts as aircraft when `ConsideredAircraft=` and as infantry when
/// `Organic=`. The largest admitted bonus of the owner's academies raises
/// the accumulator, capped at `VeteranCap`.
pub(crate) fn apply_ares_academy(
    entities: &EntityStore,
    interner: &StringInterner,
    object_placement_scope_depth: u32,
    houses: &Houses,
    techno: &mut crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) {
    use crate::map::entities::EntityCategory;
    use crate::rules::ares_veterancy::AcademyClass;
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    if object_placement_scope_active(object_placement_scope_depth) || !object.trainable {
        return;
    }
    let Some(house) = houses.get(&techno.owner()) else {
        return;
    };
    let class = match techno.category() {
        EntityCategory::Infantry => AcademyClass::Infantry,
        EntityCategory::Aircraft => AcademyClass::Aircraft,
        EntityCategory::Structure => AcademyClass::Building,
        EntityCategory::Unit if object.considered_aircraft => AcademyClass::Aircraft,
        EntityCategory::Unit if object.organic => AcademyClass::Infantry,
        EntityCategory::Unit => AcademyClass::Vehicle,
    };
    let reference = crate::rules::superweapon_type::TechnoTypeReference {
        category: object.category,
        id: object.id.clone(),
    };
    let mut bonus = NativeF64Bits::POSITIVE_ZERO;
    for &academy in house.ares_academies() {
        let Some(candidate) = entities
            .get(academy)
            .and_then(|building| entity_object_type(interner, building, rules))
            .and_then(|building| building.academy().bonus_for(&reference, class))
        else {
            continue;
        };
        if X87::compare(X87::load_f64(candidate), X87::load_f64(bonus))
            == MaskedX87Ordering::Greater
        {
            bonus = candidate;
        }
    }
    techno
        .veterancy
        .apply_academy_bonus(bonus, rules.general.veteran_cap);
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_veterancy_tests.rs"]
mod tests;
