//! Original contribution by baixiong443, adapting the contributor-identified
//! ra2-mono cost/preflight code (donor source unavailable for independent
//! comparison). Public Ares contract and VERA-specific limits:
//! `docs/ares-superweapon-money.md`. The existing House wallet owns balances,
//! spending and score; there is no competing financial state here.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;

#[cfg(all(test, tests_sim_superweapon))]
#[path = "money_tests.rs"]
mod tests;

/// Single-stage admission. Paired powers instead require the saved one-use
/// selection owner in `two_stage`; malformed half-pairs remain rejected.
/// https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Ext/SWType/Body.cpp#L469
pub(super) fn configuration_supported(sw: &SuperWeaponType) -> bool {
    sw.money_amount == 0
        || (!sw.pre_click
            && !sw.post_click
            && !matches!(
                sw.kind,
                SuperWeaponKind::ChronoSphere | SuperWeaponKind::ChronoWarp
            ))
}

pub(super) fn can_afford(houses: &Houses, owner: InternedId, sw: &SuperWeaponType) -> bool {
    can_transact(houses, owner, sw.money_amount)
}

/// HouseClass::CanTransactMoney as Ares inlines it. Installed Ares
/// SelectAction10034E2F..10034E45, automatic launch100382F2..1003830A and
/// the drain hook100358A0 bypass the wallet only for a positive amount.
/// Zero still requires AvailableMoney>=0. Keep the documented i32::MIN cost
/// limit below rather than overflowing its checked settlement.
pub(super) fn can_transact(houses: &Houses, owner: InternedId, amount: i32) -> bool {
    houses.get(&owner).is_some_and(|house| {
        amount > 0 || i64::from(house.economy().available_money()) >= -i64::from(amount)
    })
}

/// HouseClass::TransactMoney: GiveMoney (Add_Credits) for a positive amount,
/// TakeMoney (Spend_Money) of its negation otherwise. Callers admit first.
pub(super) fn settle(houses: &mut Houses, owner: InternedId, amount: i32) {
    if amount < 0 {
        // Affordability proves the positive cost fits a signed wallet, so the
        // checked conversion cannot overflow even for an authored i32::MIN.
        let cost = amount.checked_neg().expect("admitted signed cost");
        crate::sim::credit_income::spend_money(houses, owner, cost);
    } else if amount > 0 {
        crate::sim::credit_income::add_credits(houses, owner, amount);
    }
}

pub(super) fn valid_target(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> bool {
    // Action=None (or the constructor's missing action) is the ordinary
    // direct-launch cameo path, whose event intentionally carries (0, 0).
    if sw
        .action
        .as_deref()
        .is_none_or(|action| action.eq_ignore_ascii_case("none"))
    {
        return true;
    }
    super::targeting::on_map(playfield_bounds, terrain, cell)
}

/// Read-only wallet decision, with an owner-scoped presentation fact on refusal.
/// Called before paired-Super mutation, and checked again at settlement.
pub(super) fn admit(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    if can_afford(houses, owner, sw) {
        return true;
    }
    if houses.contains_key(&owner) {
        sound_events.emit(SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type });
    }
    false
}

pub(super) fn transact(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    if !admit(sound_events, houses, owner, sw_type, sw) {
        return false;
    }
    settle(houses, owner, sw.money_amount);
    true
}
