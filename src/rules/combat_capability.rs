//! Shared policy-facing interpretation of the *processed* native RuleSet.
//!
//! No INI re-read, retail object-name dispatch, or mutation of combat rules.
//! A direct-fire estimate is an estimate, not GetFireError or damage receipt.
//! Special effects and unknown mechanisms must not masquerade as ordinary DPS.
//! Consumers must still use native admission, the actual selected live weapon,
//! and current observed state; these are not permissions to issue an order.

use crate::rules::armor::ArmorId;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;

/// Structural use of a seat: an IFV changes its own weapon; an open topped
/// transport adds passenger fire; garrisons and tank bunkers are not transports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeatUse {
    None,
    Transport,
    Gunner,
    OpenTopped,
    InfantryGarrison,
    VehicleBunker,
}

/// Rule facts that callers can use without guessing a retail unit ID.
/// These are possibilities, not live occupancy or legal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitProfile {
    pub seat_use: SeatUse,
    pub seats: u32,
    pub capturable_building: bool,
    pub construction_yard: bool,
    pub base_builder: bool,
    pub packable_yard_type: bool,
    pub engineer: bool,
    pub occupier: bool,
    pub bunkerable: bool,
    pub detector: bool,
    pub naval: bool,
    pub underwater: bool,
    pub airborne_type: bool,
    pub psychic_immune_type: bool,
}

impl UnitProfile {
    pub fn of(ty: &ObjectType) -> Self {
        let (seat_use, seats) = if ty.category == ObjectCategory::Building {
            if ty.bunker {
                (SeatUse::VehicleBunker, 1)
            } else if ty.can_be_occupied && ty.max_number_occupants > 0 {
                (SeatUse::InfantryGarrison, ty.max_number_occupants)
            } else {
                (SeatUse::None, 0)
            }
        } else if ty.passengers > 0 {
            let kind = if ty.gunner { SeatUse::Gunner }
                else if ty.open_topped { SeatUse::OpenTopped }
                else { SeatUse::Transport };
            (kind, ty.passengers as u32)
        } else {
            (SeatUse::None, 0)
        };
        Self {
            seat_use, seats,
            construction_yard: ty.construction_yard,
            base_builder: ty.build_const_eligible(),
            capturable_building: ty.category == ObjectCategory::Building && ty.capturable,
            packable_yard_type: ty.construction_yard
                && ty.undeploys_into.as_deref().is_some_and(|name|!name.is_empty()),
            engineer: ty.engineer,
            occupier: ty.occupier,
            bunkerable: ty.bunkerable,
            detector: ty.sensors || ty.sensors_sight > 0,
            naval: ty.naval,
            underwater: ty.underwater,
            airborne_type: ty.category == ObjectCategory::Aircraft || ty.balloon_hover || ty.jumpjet,
            psychic_immune_type: ty.immune_to_psionics,
        }
    }
}

/// Keep non-damage effects out of the direct damage calculator. In particular,
/// Damage=1 on a controller is not evidence of a weak controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponEffect {
    Disabled,
    Direct,
    Repair,
    MindControl,
    Temporal,
    Locomotor,
    Parasite,
    Bomb,
    Indirect,
    Area,
    Sacrifice,
    Unknown,
}

pub fn weapon_effect(rules: &RuleSet, weapon: &WeaponType) -> WeaponEffect {
    use WeaponEffect::*;
    if weapon.never_use { return Disabled; }
    if weapon.suicide { return Sacrifice; }
    if weapon.spawner { return Indirect; }
    let Some(head) = rules.weapon_warhead(weapon) else { return Unknown; };
    if head.mind_control { MindControl }
    else if head.temporal { Temporal }
    else if head.is_locomotor { Locomotor }
    else if head.parasite { Parasite }
    else if head.ivan_bomb { Bomb }
    else if head.bomb_disarm { Repair }
    else if weapon.area_fire { Area }
    else if weapon.damage < 0 { Repair }
    else if weapon.damage > 0 { Direct }
    else { Unknown }
}

/// Thousandths of estimated HP per volley and per 90 simulation frames.
/// Keep small positive Verses distinct from zero. Wide bounded integers make
/// comparisons deterministic; no claim about actual hit chance or damage cap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirectFire {
    pub volley_milli: u64,
    pub output90_milli: u64,
    pub range_leptons: i32,
    pub minimum_range_leptons: i32,
}

impl DirectFire {
    pub fn output90(self) -> i32 {
        (self.output90_milli / 1000).min(i32::MAX as u64) as i32
    }
    pub fn range_cells(self) -> i32 {
        self.range_leptons.max(0).saturating_add(255) / 256
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponMatch {
    Direct(DirectFire),
    Incompatible,
    Unmodeled(WeaponEffect),
}

/// Shared ordinary-shot estimate against the target's actual armor ID,
/// including custom armor extensions. Airborne is supplied by the live caller
/// (or the prospective type for production). Native naval/terrain/target
/// eligibility is still authoritative; this function does not grant it.
pub fn weapon_match(
    rules: &RuleSet, weapon: &WeaponType, target: &ObjectType, airborne: bool,
) -> WeaponMatch {
    weapon_match_armor(rules, weapon, target.armor_id(), airborne, target.immune)
}

/// Same evaluator for prospective generic armor-class comparisons.
pub fn weapon_match_armor(
    rules: &RuleSet, weapon: &WeaponType, armor: ArmorId, airborne: bool, immune: bool,
) -> WeaponMatch {
    use WeaponEffect::*;
    let effect = weapon_effect(rules, weapon);
    if matches!(effect, Disabled | Repair) { return WeaponMatch::Incompatible; }
    let Some(projectile) = rules.weapon_projectile(weapon) else {
        return WeaponMatch::Unmodeled(Unknown);
    };
    if !(if airborne { projectile.aa } else { projectile.ag }) {
        return WeaponMatch::Incompatible;
    }
    // Direct-damage immunity is not a proof of immunity to every effect.
    if effect != Direct {
        return WeaponMatch::Unmodeled(effect);
    }
    if immune { return WeaponMatch::Incompatible; }
    let Some(head) = rules.weapon_warhead(weapon) else {
        return WeaponMatch::Unmodeled(Unknown);
    };
    let interaction = head.interaction(armor);
    let multiplier = f64::from_bits(interaction.multiplier().bits());
    if !multiplier.is_finite() { return WeaponMatch::Unmodeled(Unknown); }
    if !interaction.can_fire() || multiplier <= 0.0 {
        return WeaponMatch::Incompatible;
    }
    if weapon.range_leptons <= 0 || weapon.minimum_range_leptons >= weapon.range_leptons {
        return WeaponMatch::Unmodeled(Unknown);
    }
    WeaponMatch::Direct(estimate_direct(weapon.damage,weapon.burst,weapon.rof,
        weapon.range_leptons,weapon.minimum_range_leptons,multiplier))
}

// Caller has validated finite positive damage/Verses and a useful firing ring.
fn estimate_direct(damage:i32,burst:i32,rof:i32,range:i32,minimum:i32,multiplier:f64)->DirectFire {
    let volley = (f64::from(damage) * multiplier * f64::from(burst.max(1))
        * 1000.0).clamp(1.0, 1_000_000_000_000.0) as u64;
    let rate = volley.saturating_mul(90) / rof.max(1) as u64;
    DirectFire {
        volley_milli: volley, output90_milli: rate.max(1),
        range_leptons: range, minimum_range_leptons: minimum,
    }
}

/// An alternative weapon is not simultaneous fire. Keep separate maximum
/// volley and sustained output estimates; do not sum the chassis's slots.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FireEstimate {
    pub volley_milli: u64,
    pub output90_milli: u64,
    pub range_cells: i32,
    pub direct_reach_cells: i32,
    pub special_reach_cells: i32,
    pub uncertain: bool,
}

impl FireEstimate {
    pub fn add(&mut self, answer: WeaponMatch) {
        match answer {
            WeaponMatch::Direct(fire) => {
                self.volley_milli = self.volley_milli.max(fire.volley_milli);
                self.direct_reach_cells=self.direct_reach_cells.max(fire.range_cells());
                // The longest-range slot need not be the best damage slot.
                // Keep the range of the sustained-output choice with it.
                if (fire.output90_milli,fire.range_cells())>
                    (self.output90_milli,self.range_cells)
                {
                    self.output90_milli=fire.output90_milli;
                    self.range_cells=fire.range_cells();
                }
            }
            WeaponMatch::Unmodeled(_) => self.uncertain = true,
            WeaponMatch::Incompatible => {}
        }
    }

    /// A compatible but unmodeled effect remains a potential threat, not
    /// an ordinary firing solution. Keep the native authored range separate.
    pub fn add_weapon(&mut self, answer:WeaponMatch, weapon:&WeaponType) {
        if matches!(answer,WeaponMatch::Unmodeled(_)) {
            let reach=weapon.range_leptons.max(0).saturating_add(255)/256;
            self.special_reach_cells=self.special_reach_cells.max(reach);
        }
        self.add(answer);
    }

    pub fn shots_to_finish(self, hp: i32) -> u32 {
        if self.volley_milli == 0 || hp <= 0 || self.uncertain { return u32::MAX; }
        (u64::try_from(hp).unwrap_or(0) * 1000).div_ceil(self.volley_milli)
            .min(u32::MAX as u64) as u32
    }

    /// Conservative time-to-kill estimate in simulation frames.
    pub fn finish_ticks(self, hp: i32) -> Option<u64> {
        if self.uncertain || self.output90_milli == 0 || hp <= 0 { return None; }
        Some((hp as u64 * 90_000).div_ceil(self.output90_milli))
    }
}

/// Native NavalTargeting selector for a techno on water. A prospective
/// answer is not the full SelectWeapon/GetFireError sequence: native live
/// admission still decides the actual legal attack. -1 means no water slot.
pub(crate) fn naval_targeting_slot(obj:&ObjectType,target:&ObjectType,submerged:bool)->i32 {
    match obj.naval_targeting {
        // Default: anything surfaced is fair game; a submerged sub is not.
        0 => {
            if !target.underwater {
                0
            } else if submerged {
                -1
            } else {
                0
            }
        }
        // Destroyer: depth charge against subs, deck gun otherwise.
        1 => i32::from(target.underwater),
        // ASW: subs only.
        2 => {
            if target.underwater {
                0
            } else {
                -1
            }
        }
        // Squid: punch organics and unnaturals, grab the rest.
        3 => i32::from(target.organic || target.unnatural),
        // Tanya/Boris/Ghost: C4 unless hover-naval or organic. SpeedType 3 is
        // `Hover` per VERA's binary-ordered enum table (`0x0081DA58`).
        4 => i32::from(target.speed_type != crate::rules::locomotor_type::SpeedType::Hover && !target.organic),
        // Dogs / AEGIS / flak / SAM / Chaos drone / Terror drone: never.
        6 => -1,
        // 5 (`break`) and every unlisted value fall out to slot 0.
        _ => 0,
    }
}

/// Prospective maritime weapon contribution. In particular the Destroyer's
/// selected ASW spawner is a carrier of an actual spawned attack capability,
/// not the ordinary damage of its Special rangefinder. Follow one native
/// spawn type, never recurse through arbitrary weapon graphs.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct MaritimeFire {
    pub output90_milli:u64,
    pub reach_cells:i32,
    pub indirect:bool,
}

pub fn maritime_weapon(
    rules:&RuleSet,attacker:&ObjectType,weapon:&WeaponType,target:&ObjectType,submerged:bool,
)->MaritimeFire {
    if weapon.never_use {return MaritimeFire::default();}
    if weapon.spawner {
        let Some(child)=attacker.spawns.as_deref().and_then(|id|rules.object(id))
        else{return MaritimeFire::default();};
        // A missile family has its own actual explosion warhead. Do not
        // pretend this automatically supplies depth-charge capability.
        if let Some(family)=attacker.spawns.as_deref().and_then(|id|rules.missile_spawn.family_of(id)) {
            if submerged {return MaritimeFire::default();}
            let missile=rules.missile_spawn.params(family);
            let Some(wh)=rules.warhead(&missile.warhead) else{return MaritimeFire::default();};
            let interaction=wh.interaction(target.armor_id());
            let mult=f64::from_bits(interaction.multiplier().bits());
            if !mult.is_finite() || mult<=0.0 || !interaction.can_fire() || target.immune
                || missile.damage<=0 {return MaritimeFire::default();}
            let shot=estimate_direct(missile.damage,1,weapon.rof,weapon.range_leptons,0,mult);
            return MaritimeFire{output90_milli:shot.output90_milli,reach_cells:shot.range_cells(),indirect:true};
        }
        let slot=naval_targeting_slot(child,target,submerged);
        let Some(gun)=usize::try_from(slot).ok().and_then(|s|child.weapon_at(s))
            .and_then(|id|rules.weapon(id)) else{return MaritimeFire::default();};
        let WeaponMatch::Direct(fire)=weapon_match(rules,gun,target,false)
        else{return MaritimeFire::default();};
        // Spawn travel/docking/regen is not ordinary sustained gun fire.
        // Discount its output rather than assuming all spawn slots fire
        // continuously. One compatible child is enough to prove potential.
        return MaritimeFire{output90_milli:(fire.output90_milli/4).max(1),
            reach_cells:weapon.range_leptons.max(0).saturating_add(255)/256,indirect:true};
    }
    if let WeaponMatch::Direct(fire)=weapon_match(rules,weapon,target,false) {
        MaritimeFire{output90_milli:fire.output90_milli,reach_cells:fire.range_cells(),indirect:false}
    }else{MaritimeFire::default()}
}

/// A fresh hull only has the native selected slot available, not the sum
/// of every gun in its Rules records. A submerged target needs the explicit
/// native underwater answer even if the deck gun has positive Verses.
pub fn maritime_fire(rules:&RuleSet,attacker:&ObjectType,target:&ObjectType,submerged:bool)->MaritimeFire {
    let slot=naval_targeting_slot(attacker,target,submerged);
    if attacker.gunner && slot!=0 {return MaritimeFire::default();}
    let Some(weapon)=usize::try_from(slot).ok()
        .and_then(|s|attacker.weapon_at(s)).and_then(|id|rules.weapon(id))
    else{return MaritimeFire::default();};
    maritime_weapon(rules,attacker,weapon,target,submerged)
}

/// A fresh IFV only owns the empty mode. For a hypothetical boarding choice
/// use the passenger's specific native IFVMode (not every alternative).
pub fn gunner_weapon<'r>(
    rules: &'r RuleSet, carrier: &ObjectType, passenger: &ObjectType,
) -> Option<&'r WeaponType> {
    if UnitProfile::of(carrier).seat_use != SeatUse::Gunner { return None; }
    carrier.weapon_at(usize::try_from(passenger.ifv_mode).ok()?)
        .and_then(|id| rules.weapon(id))
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn armor_burst_and_rof_all_change_the_estimate() {
        let fire=estimate_direct(100,2,30,1024,0,0.5);
        assert_eq!(fire.volley_milli,100_000);
        assert_eq!(fire.output90_milli,300_000);
        assert_eq!(fire.range_cells(),4);
        let weak=estimate_direct(1,1,90,1024,0,0.01);
        assert_eq!(weak.volley_milli,10);
    }

    #[test]
    fn alternatives_are_not_summed_and_specials_are_not_dps() {
        let mut fire = FireEstimate::default();
        fire.add(WeaponMatch::Direct(DirectFire {
            volley_milli: 200_000, output90_milli: 300_000, range_leptons: 1280,
            minimum_range_leptons: 0,
        }));
        fire.add(WeaponMatch::Direct(DirectFire {
            volley_milli: 100_000, output90_milli: 500_000, range_leptons: 1536,
            minimum_range_leptons: 0,
        }));
        assert_eq!(fire.volley_milli, 200_000);
        assert_eq!(fire.output90_milli, 500_000);
        assert_eq!(fire.shots_to_finish(401), 3);
        assert_eq!(fire.finish_ticks(500), Some(90));
        fire.add(WeaponMatch::Unmodeled(WeaponEffect::MindControl));
        assert_eq!(fire.finish_ticks(500), None);
        assert_eq!(fire.shots_to_finish(401), u32::MAX);
    }

    #[test]
    fn longest_range_is_not_assigned_to_the_strongest_gun() {
        let mut fire=FireEstimate::default();
        fire.add(WeaponMatch::Direct(estimate_direct(100,1,30,1280,0,1.0)));
        fire.add(WeaponMatch::Direct(estimate_direct(10,1,90,3072,0,1.0)));
        assert_eq!(fire.range_cells,5);
        assert_eq!(fire.direct_reach_cells,12);
        assert_eq!(fire.special_reach_cells,0);
    }

    #[test]
    fn retail_rule_profiles_distinguish_passenger_modes_and_building_use() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let ifv = rules.object("FV").expect("IFV");
        let tesla = rules.object("SHK").expect("Tesla trooper");
        let engineer = rules.object("ENGINEER").expect("engineer");
        let fortress = rules.object("BFRT").expect("battle fortress");
        assert_eq!(UnitProfile::of(ifv).seat_use, SeatUse::Gunner);
        assert_eq!(UnitProfile::of(fortress).seat_use, SeatUse::OpenTopped);
        assert_eq!(weapon_effect(&rules, gunner_weapon(&rules, ifv, engineer).unwrap()),
            WeaponEffect::Repair);
        assert_eq!(weapon_effect(&rules, gunner_weapon(&rules, ifv, tesla).unwrap()),
            WeaponEffect::Direct);
        assert!(UnitProfile::of(engineer).engineer);
        if let Some(bunker) = rules.object("NATBNK") {
            assert_eq!(UnitProfile::of(bunker).seat_use, SeatUse::VehicleBunker);
        }
    }
}
