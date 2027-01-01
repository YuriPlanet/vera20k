//! Whom the Stop and Guard keys order besides the units a player selected:
//! their companions (Kratos Stands).

use crate::rules::ruleset::RuleSet;
use crate::sim::kratos_attach_effect::kratos_stand_hook_techno_alive;
use crate::sim::world::Simulation;

impl Simulation {
    /// The Stands the Stop or Guard key also orders for `master_id`: its
    /// living Stands of the same house, then theirs in turn. One in
    /// `selected` gets its order from the key itself.
    ///
    /// As in Kratos, the game of the player who pressed the key asks this and
    /// sends each Stand an order of its own. The other players' games do not
    /// know `selected`, so nothing that carries out an order may ask it.
    pub fn stands_ordered_with(
        &self,
        master_id: u64,
        selected: &[u64],
        rules: &RuleSet,
    ) -> Vec<u64> {
        if !rules.kratos() {
            return Vec::new();
        }
        let entities = &self.substrate.entities;
        let mut stands: Vec<u64> = Vec::new();
        let mut walked = 0;
        let mut next = Some(master_id);
        while let Some(master_id) = next {
            if let Some(master) = entities.get(master_id) {
                for instance in &master.kratos_attach_effects().instances {
                    let Some(stand_id) = instance.stand_id else {
                        continue;
                    };
                    let follows = entities.get(stand_id).is_some_and(|stand| {
                        let link = stand.kratos_attach_effects().stand_link.as_ref();
                        stand.owner() == master.owner()
                            && link.is_some_and(|link| link.master == master_id)
                    });
                    if follows
                        && !selected.contains(&stand_id)
                        && !stands.contains(&stand_id)
                        && kratos_stand_hook_techno_alive(entities, &self.interner, rules, stand_id)
                    {
                        stands.push(stand_id);
                    }
                }
            }
            next = stands.get(walked).copied();
            walked += 1;
        }
        stands
    }
}
