//! A Unit's art `DeathFrames=` death.
//!
//! `UnitClass::ReceiveDamage @ 0x00737C90` (`0x00737DA7..0x00737DDD`): a
//! lethal hit on a UnitType whose `DeathFrames=` (`+0xE20`) is above zero
//! starts the Unit's death counter (`+0x6D8`, -1 to 0; only the hit that
//! starts it announces the loss, `0x00737DC9`), stores Health 1 and IsAlive,
//! and jumps past the ship sink, the bomb splash and `Death_Explosion` to
//! Mark(UP) (`0x00737F74`). The receiver then crashes a `Crashable=` Unit
//! (`Crash(0)` at Health 1 also runs Crash's live prefix: its Tag event and a
//! second RecordKill, with no attacker) and UnInits any other at once.
//!
//! A counting Unit's AI (`UnitClass::AI @ 0x007360C0`,
//! `0x0073635B..0x007363A3`) steps the count after its warp gates. Once the
//! count before the step has reached `MaxDeathCounter=` (`+0xE38`), it calls
//! `Death_Explosion` (`0x00738680`), Mark(UP) and UnInit. Meanwhile its SHP
//! body draws the death frames (`sim::animation::resolve_shp_vehicle_body_frame`)
//! and its vt+0x37C answers yes (`GameEntity::is_under_emp`).
//!
//! No retail ARTMD type sets `DeathFrames=`.
//!
//! RESIDUAL: gamemd steps the count before its tube test (`0x007363A4`);
//! VERA's object turn leaves a tube Unit before this step. A tube Unit is
//! below ground, so its Crash is refused and the receiver UnInits it: none
//! counts.

use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::shp_vehicle_sequence::UnitShpReadState;

use super::{FrameEffects, Simulation, UninitContext};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_mark::foot_mark_remove;

fn unit_death_art(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<UnitShpReadState> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Unit {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    rules.unit_shp_read_state(&object.id).copied()
}

/// `0x00737DA7..0x00737DDD`: `None` when the Unit's death is not deferred.
/// Otherwise the count starts (`Some(true)`, which announces the loss) or
/// keeps running (`Some(false)`), and the Unit takes Health 1 and IsAlive
/// back.
pub(crate) fn defer_unit_death(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    if unit_death_art(&*entities, interner, id, rules)?.death_frames() <= 0 {
        return None;
    }
    let started = entities.unit_death_counter_mut(id)?.start();
    let (_, mut hot) = entities.hot_slot_mut(id)?;
    let (status, health) = hot.status_and_health_mut();
    health.set(1);
    status.lifecycle_mut().restore_alive();
    Some(started)
}

impl Simulation {
    /// `0x0073635B..0x007363A3`. Returns true when the count ended the Unit,
    /// which returns from its AI.
    pub(crate) fn unit_death_count(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self
            .substrate
            .entities
            .unit_death_counter(id)
            .is_some_and(|counter| counter.running())
        {
            return false;
        }
        let max = unit_death_art(&self.substrate.entities, &self.interner, id, rules)
            .unwrap_or_default()
            .max_death_counter();
        let ended = self
            .substrate
            .entities
            .unit_death_counter_mut(id)
            .is_some_and(|counter| counter.advance(max));
        if !ended {
            return false;
        }
        self.unit_death_explosion(rules, id, &mut Vec::new(), registry, effects);
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            &mut self.map.overlay_grid,
            id,
            rules,
            registry,
        );
        self.uninit_with_context(id, UninitContext::new(rules).with_effects(effects));
        true
    }
}
