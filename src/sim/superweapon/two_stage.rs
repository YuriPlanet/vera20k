//! Saved, owner-scoped one-use selections for money-bearing two-click powers.
//! Free retail SPECIAL_PLACE retains its native, unticketed path. Ares's
//! ChronoSphere NoMoney/source-settings substitution defines settlement; the
//! sequence guard is VERA's deterministic command/replay safety, not a native ABI.

use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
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
    interner: &StringInterner,
    rules: &RuleSet,
    source: InternedId,
    sw: &SuperWeaponType,
) -> Option<InternedId> {
    if !sw.pre_click || sw.post_click || sw.use_charge_drain {
        return None;
    }
    let source = interner.resolve(source);
    rules.super_weapon_order.iter().find_map(|name| {
        let destination = rules.super_weapon(name)?;
        let (pre, _) = super::paid_pair_source(rules, destination)?;
        (pre == source && !destination.pre_click && !destination.use_charge_drain)
            .then(|| interner.get(name))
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

pub(crate) fn validate_paid_super_weapon_selections(
    houses: &Houses,
    super_weapons: &SuperWeapons,
) -> Result<(), &'static str> {
    for (owner, weapons) in super_weapons.iter() {
        let mut pending = false;
        for (source, instance) in weapons {
            let Some(ticket) = instance.paid_selection else {
                continue;
            };
            if pending {
                return Err("more than one pending selection for one House");
            }
            pending = true;
            if !houses.contains_key(owner)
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

/// Paid selections are Ares state: saved ones load only into a game Ares
/// plays in (`Simulation::validate_ares_state_for_load`).
pub(crate) fn validate_paid_super_weapon_selections_for_load(
    super_weapons: &SuperWeapons,
    ares: bool,
) -> Result<(), &'static str> {
    if ares {
        return Ok(());
    }
    for (_, weapons) in super_weapons.iter() {
        for (_, instance) in weapons {
            if instance.paid_sequence != 0 || instance.paid_selection.is_some() {
                return Err("paid selections require a game Ares plays in");
            }
        }
    }
    Ok(())
}

impl Simulation {
    /// Read projection for command producers. No money or local cursor state is
    /// owned here. A completed/cancelled sequence is never reused after reload.
    /// Only the Ares launch path stores one, so a game without Ares reads
    /// `None`.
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
        next_paid_super_weapon_selection(&self.interner, &self.super_weapons, rules, owner, source)
    }
}

pub fn next_paid_super_weapon_selection(
    interner: &StringInterner,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    source: InternedId,
) -> Option<PaidSuperWeaponSelection> {
    if !rules.ares_form() {
        return None;
    }
    let sw = rules.super_weapon(interner.resolve(source))?;
    Some(PaidSuperWeaponSelection {
        source,
        destination: destination_for_source(interner, rules, source, sw)?,
        sequence: super_weapons
            .get(&owner)?
            .get(&source)?
            .paid_sequence
            .checked_add(1)?,
    })
}

impl Simulation {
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
        if !rules.ares_form() {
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
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
    source: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    let (Some(house), Some(instance)) = (
        houses.get(&owner),
        super_weapons
            .get(&owner)
            .and_then(|supers| supers.get(&source)),
    ) else {
        return false;
    };
    if !instance.is_active || instance.is_suspended {
        return false;
    }
    let providers = super::provider_supers(
        entities,
        interner,
        session,
        houses,
        super_weapons,
        rules,
        owner,
    );
    let low_power = power_states
        .get(&owner)
        .is_some_and(|power| power.low_power());
    matches!(
        super::super_hold(
            instance,
            sw,
            house.is_defeated(),
            session.game_options().super_weapons || !sw.disableable_from_shell,
            providers.provided.contains(&source),
            !low_power && providers.online.contains(&source),
            providers.charging.contains(&source),
            rules.ares_form(),
        ),
        super::SuperHold::Unchanged | super::SuperHold::Suspend(false)
    )
}
