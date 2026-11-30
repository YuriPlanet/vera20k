//! Saved, owner-scoped one-use selections for money-bearing two-click powers.
//! Free retail SPECIAL_PLACE retains its native, unticketed path. Ares's
//! ChronoSphere NoMoney/source-settings substitution defines settlement; the
//! sequence guard is VERA's deterministic command/replay safety, not a native ABI.

use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

impl super::SuperWeaponInstance {
    pub(crate) fn hash_paid_selection(&self, hasher: &mut impl Hasher) {
        if self.paid_sequence != 0 || self.paid_selection.is_some() {
            b"paid-super-selection-v1".hash(hasher);
            self.paid_sequence.hash(hasher);
            self.paid_selection.hash(hasher);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaidSuperWeaponSelection {
    pub source: InternedId,
    pub destination: InternedId,
    pub sequence: u64,
}

pub(super) fn destination_for_source(
    sim: &Simulation,
    rules: &RuleSet,
    source: InternedId,
    sw: &SuperWeaponType,
) -> Option<InternedId> {
    if !sw.pre_click || sw.post_click || sw.use_charge_drain {
        return None;
    }
    let source = sim.interner.resolve(source);
    if !source.eq_ignore_ascii_case(&sw.id) {
        return None;
    }
    rules.super_weapon_order.iter().find_map(|name| {
        let destination = rules.super_weapon(name)?;
        (super::paid_pair_matches(rules, sw, destination)
            && !destination.pre_click
            && !destination.use_charge_drain)
            .then(|| sim.interner.get(name))
            .flatten()
    })
}

impl SuperWeapons {
    /// `owner`'s paid selection sequence, if one of its supers holds one.
    pub(crate) fn paid_selection(&self, owner: InternedId) -> Option<PaidSuperWeaponSelection> {
        self.get(&owner)?
            .values()
            .find_map(|instance| instance.paid_selection)
    }
}

impl Simulation {
    pub(crate) fn validate_paid_super_weapon_selections(&self) -> Result<(), &'static str> {
        for (owner, weapons) in self.super_weapons.iter() {
            let mut pending = false;
            for (source, instance) in weapons {
                let Some(ticket) = instance.paid_selection else {
                    continue;
                };
                if pending {
                    return Err("more than one pending selection for one House");
                }
                pending = true;
                if !self.houses.contains_key(owner)
                    || instance.owner != *owner
                    || instance.type_id != *source
                    || ticket.source != *source
                {
                    return Err("selection is not stored on its source and owner");
                }
                if ticket.sequence == 0 || ticket.sequence > instance.paid_sequence {
                    return Err("selection sequence is outside its saved source history");
                }
                if ticket.destination == *source || !weapons.contains_key(&ticket.destination) {
                    return Err("selection destination is not a distinct retained Super");
                }
            }
        }
        Ok(())
    }

    /// A source with saved ticket history must still have an enabled paid
    /// pair. A pending ticket must name that pair's destination.
    pub(crate) fn validate_paid_super_weapon_selections_for_load(
        &self,
        rules: &RuleSet,
    ) -> Result<(), &'static str> {
        for (_, weapons) in self.super_weapons.iter() {
            for (source, instance) in weapons {
                if instance.paid_sequence == 0 && instance.paid_selection.is_none() {
                    continue;
                }
                let destination = self
                    .interner
                    .try_resolve(*source)
                    .and_then(|name| rules.super_weapon(name))
                    .and_then(|sw| destination_for_source(self, rules, *source, sw));
                if destination.is_none()
                    || instance
                        .paid_selection
                        .is_some_and(|ticket| destination != Some(ticket.destination))
                {
                    return Err("paid selection history requires its enabled superweapon pair");
                }
            }
        }
        Ok(())
    }

    /// Read projection for command producers. No money or local cursor state is
    /// owned here. A completed/cancelled sequence is never reused after reload.
    /// Only an enabled paid pair stores a selection.
    pub fn paid_super_weapon_selection(
        &self,
        owner: InternedId,
    ) -> Option<PaidSuperWeaponSelection> {
        self.super_weapons.paid_selection(owner)
    }

    pub fn next_paid_super_weapon_selection(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        source: InternedId,
    ) -> Option<PaidSuperWeaponSelection> {
        let sw = rules.super_weapon(self.interner.resolve(source))?;
        Some(PaidSuperWeaponSelection {
            source,
            destination: destination_for_source(self, rules, source, sw)?,
            sequence: self
                .super_weapons
                .get(&owner)?
                .get(&source)?
                .paid_sequence
                .checked_add(1)?,
        })
    }

    /// Cancellation travels through Command like final activation. A stale
    /// cancellation cannot tear down a newer selection, even for the same SW.
    pub(crate) fn cancel_paid_super_weapon_selection(
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        super_weapons: &mut SuperWeapons,
        rules: &RuleSet,
        owner: InternedId,
        selection: PaidSuperWeaponSelection,
    ) -> bool {
        if !rules.has_super_weapon_extension_rules() {
            return false;
        }
        let Some(instance) = super_weapons.instance_mut(&owner, &selection.source) else {
            return false;
        };
        if instance.paid_selection != Some(selection) {
            return false;
        }
        instance.paid_selection = None;
        if instance.is_active && !instance.is_suspended {
            instance.is_ready = true;
        }
        Self::release_super_anim(substrate, super_weapons, owner, selection.source);
        sound_events.emit(SimSoundEvent::SuperWeaponStatusChanged {
            owner,
            sw_type: selection.destination,
        });
        // The recharge was not consumed by source selection. A later final
        // activation, rather than cancellation, owns restart/one-time loss.
        true
    }

    pub(super) fn retire_paid_selections(
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        super_weapons: &mut SuperWeapons,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        if let Some(selection) = super_weapons.paid_selection(owner) {
            Self::cancel_paid_super_weapon_selection(
                substrate,
                sound_events,
                super_weapons,
                rules,
                owner,
                selection,
            );
        }
    }
}

/// Whether a paid pair's source still holds its selection: active, not held,
/// and kept so by the House hold pass ([`super::super_hold`]) as it stands now.
pub(super) fn source_available(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    source: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    let (Some(house), Some(instance)) = (
        sim.houses.get(&owner),
        sim.super_weapons
            .get(&owner)
            .and_then(|supers| supers.get(&source)),
    ) else {
        return false;
    };
    if !instance.is_active || instance.is_suspended {
        return false;
    }
    let providers = super::provider_supers(sim, rules, owner);
    let extended = providers.uses_extended_status(source, sw.uses_extension_rules(rules));
    let low_power = sim
        .power_states
        .get(&owner)
        .is_some_and(|power| power.low_power());
    matches!(
        super::super_hold(
            instance,
            sw,
            house.is_defeated(),
            sim.session.game_options().super_weapons || !sw.disableable_from_shell,
            providers.provided.contains(&source),
            !low_power && providers.is_online(source, extended),
            providers.charging.contains(&source),
            extended,
        ),
        super::SuperHold::Unchanged | super::SuperHold::Suspend(false)
    )
}
