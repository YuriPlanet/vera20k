//! Original RA2's base defense values, which game.exe derives after every
//! Rules pass instead of reading `AntiAirValue=`/`AntiArmorValue=`/
//! `AntiInfantryValue=` keys.

use super::{RulesPassProcessor, RulesTypeFamily};
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

/// `[0x0079D2E8]`, the binary64 0.025 the ROF is scaled by.
const ROF_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3F99_9999_9999_999A);

impl RulesPassProcessor {
    /// `0x0045EAA0`, which `0x00652270` runs over every BuildingType at the
    /// end of each `RulesClass::Process @ 0x006437F0` (`0x00643AF9`, after
    /// the type reads and `[AI]`): for an `IsBaseDefense=` type (`+0x138A`)
    /// with a Primary weapon (`0x006DF5C0(0)`), `base = ftol(Damage /
    /// (ROF * 0.025))`; an `AA=` projectile (`+0x274`) writes AntiAir (`+0x11D8`)
    /// from `Verses[3]`, an `AG=` one (`+0x275`) AntiArmor (`+0x11DC`) from
    /// `Verses[4]` and AntiInfantry (`+0x11E0`) from `Verses[0]`, each the
    /// product stored as a double, capped at the pass's `[AI]
    /// MaximumBaseDefenseValue=` (RulesClass+0x9CC, `FCOM`: the cap when
    /// below the product) and passed through `ftol`. The arithmetic runs in
    /// the mode game.exe's `_ftol @ 0x0077F110` leaves set (53-bit, chop); a
    /// negative product stays negative.
    ///
    /// Nothing clears the values: a type that is not a base defense, has no
    /// Primary, or whose projectile is not `AA=` (or `AG=`) keeps what an
    /// earlier pass wrote to that arm, from the constructor's 0
    /// (`0x00457C84..0x00457C92`) on.
    ///
    /// RESIDUAL: a Primary weapon without a projectile or warhead faults
    /// natively (null reads at `0x0045EAE3`/`0x0045EAF9`); VERA writes
    /// nothing for it.
    pub(super) fn derive_ra2_base_defense_values(&mut self) {
        let cap = self.ordinary.as_ref().map_or(60, |ini| {
            ini.section_or_empty("AI")
                .read_int("MaximumBaseDefenseValue", 60)
        });
        let writes: Vec<(usize, [Option<i32>; 3])> = self
            .families
            .get(&RulesTypeFamily::Building)
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, building)| {
                if !building.body.read_bool("IsBaseDefense", false) {
                    return None;
                }
                let weapon = building.weapon_slots.base[0].as_deref()?;
                let weapon = self.find_existing(RulesTypeFamily::Weapon, weapon)?;
                let weapon = &self.families[&RulesTypeFamily::Weapon][weapon];
                let projectile =
                    &self.families[&RulesTypeFamily::Projectile][weapon.weapon.projectile?];
                let verses = &self.families[&RulesTypeFamily::Warhead][weapon.weapon.warhead?]
                    .warhead_verses;
                let base = X87::ftol_i32_low_masked(X87::div(
                    X87::load_i32(weapon.weapon.damage),
                    X87::mul(
                        X87::load_i32(weapon.body.read_int("ROF", 0)),
                        X87::load_f64(ROF_SCALE),
                    ),
                ));
                let capped = |armor: usize| {
                    let product = X87::load_f64(X87::store_f64_masked_chop(X87::mul(
                        X87::load_i32(base),
                        X87::load_f64(verses[armor]),
                    )));
                    let limit = X87::load_i32(cap);
                    // `TEST AH,0x1` after `FCOM`: C0, set for less and for
                    // unordered, keeps the cap.
                    if matches!(
                        X87::compare(limit, product),
                        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
                    ) {
                        X87::ftol_i32_low_masked(limit)
                    } else {
                        X87::ftol_i32_low_masked(product)
                    }
                };
                let aa = projectile.body.read_bool("AA", false);
                let ag = projectile.body.read_bool("AG", true);
                Some((
                    index,
                    [
                        aa.then(|| capped(3)),
                        ag.then(|| capped(4)),
                        ag.then(|| capped(0)),
                    ],
                ))
            })
            .collect();
        let buildings = self.family_mut(RulesTypeFamily::Building);
        for (index, arms) in writes {
            for (value, arm) in buildings[index].ra2_base_defense.iter_mut().zip(arms) {
                if let Some(arm) = arm {
                    *value = arm;
                }
            }
        }
    }
}
