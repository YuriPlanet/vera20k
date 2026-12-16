//! Veterancy accumulation, rank crossing, and the rank-gated ability effects.
//!
//! gamemd keeps a single running `float` per object and derives every rank from
//! it. `TechnoClass::Record_The_Kill @ 0x00702D40` computes the award and hands
//! it to the accumulator `VeterancyClass::Add @ 0x0074FF50`; the readers
//! (`IsRookie @ 0x0074FFF0`, `IsVeteran @ 0x0074FF90`, `IsElite @ 0x00750010`)
//! only sample it. Every rank EFFECT goes through one predicate,
//! `TechnoClass::HasWeaponAbility @ 0x0070D0D0`, and one arithmetic shape —
//! `FILD int; FMUL double [Rules+off]; ftol` — which this module owns so the
//! ROF, damage, speed and sight consumers reproduce the same truncation.
//!
//! Dependencies: `rules` for the `[General]` constants and the type ability
//! arrays, `util::native_x87` for the native float substrate. No `sim` state is
//! stored as a float — the accumulator lives as its `f32` bit pattern, so
//! hashing, snapshots and replay stay integer-exact.

use crate::rules::object_type::{Ability, ObjectType};
use crate::sim::game_entity::GameEntity;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

pub use vera20k_sim_world::sim::combat::veterancy_state::{
    LEVEL_ELITE, LEVEL_ROOKIE, LEVEL_UNSAMPLED, LEVEL_VETERAN, Promotion, RANK_ELITE_U16,
    RANK_ROOKIE_U16, RANK_VETERAN_U16, Veterancy, VeterancyRank, accumulate, current_type_speed,
    ftol_scale, has_weapon_ability, holds_c4, is_crusher, kill_award_points,
    locomotor_consults_current_speed, mover_speed_leptons_per_second,
    mover_speed_leptons_per_second_from_type_leptons, rank_from_u16, rank_of,
    rank_u16, raw_for_rank, raw_from_percent, raw_is_elite, raw_is_negative, raw_is_rookie,
    raw_is_veteran, self_heal_interval_frames, veterancy_level, veteran_sight_cells,
};

impl crate::sim::world::Simulation {
    /// A Wasm module's `AddExperience`: `VeterancyClass::Add` (`0x0074FF50`)
    /// as a kill worth `points` would add it to object `id`, at the object's
    /// own Cost. `false` when there is no such object or its type is not
    /// Trainable.
    pub fn award_experience(
        &mut self,
        id: u64,
        points: i32,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        let object = self.substrate.entities.get(id).and_then(|entity| {
            crate::sim::world::entity_object_type(&self.interner, entity, rules)
        });
        let Some(object) = object.filter(|object| object.trainable) else {
            return false;
        };
        let cost = rules.cost_of(object, None);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.veterancy.award_kill(
                cost,
                points,
                true,
                rules.general.veteran_ratio,
                rules.general.veteran_cap,
            );
        }
        true
    }

    /// Sets object `id`'s rank outright, as VeterancyStruct's SetRookie,
    /// SetVeteran and SetElite do; the next AI_Update sample announces a
    /// promotion as it does for a crate's. `false` when there is no such
    /// object.
    pub fn set_rank(&mut self, id: u64, rank: VeterancyRank) -> bool {
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        match rank {
            VeterancyRank::Rookie => entity.veterancy.set_rookie(),
            VeterancyRank::Veteran => entity.veterancy.set_veteran(),
            VeterancyRank::Elite => entity.veterancy.set_elite(),
        }
        true
    }
}



/// [`mover_speed_leptons_per_second`] with the rank and locomotor read off the
/// entity — the shape nearly every production speed resolver wants.
pub fn entity_mover_speed_leptons_per_second(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    raw_type_speed: i32,
    veteran_speed: f64,
    house_bonus: NativeF32Bits,
) -> SimFixed {
    mover_speed_leptons_per_second(
        raw_type_speed,
        entity.locomotor.as_ref().map(|loco| loco.active_kind()),
        entity.veterancy.rank_kind(),
        object,
        veteran_speed,
        house_bonus,
        entity.speed_multiplier(),
        |type_speed| crate::sim::limpet::max_speed(entity, type_speed),
    )
}

/// [`entity_mover_speed_leptons_per_second`] for a native whole-lepton type
/// speed, such as Phobos' `SubterraneanSpeed`.
pub fn entity_mover_speed_leptons_per_second_from_type_leptons(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    type_speed_leptons: i32,
    veteran_speed: f64,
    house_bonus: NativeF32Bits,
) -> SimFixed {
    mover_speed_leptons_per_second_from_type_leptons(
        type_speed_leptons,
        entity.locomotor.as_ref().map(|loco| loco.active_kind()),
        entity.veterancy.rank_kind(),
        object,
        veteran_speed,
        house_bonus,
        entity.speed_multiplier(),
        |type_speed| crate::sim::limpet::max_speed(entity, type_speed),
    )
}

/// Step 1 of [`self_heal_eligible`], the virtual's ability gate:
/// `Type->SelfHealing` (`+0xD14`), or a rank that holds `SELF_HEAL`.
pub fn holds_self_heal(entity: &GameEntity, object: &ObjectType) -> bool {
    object.self_healing
        || has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::SelfHeal)
}

/// The self-heal eligibility virtual, `TechnoClass` vtable slot `0x294` →
/// `FUN_0070BE80` (slot verified by `read_memory 0x007F4BF4`).
///
/// gamemd-derived, in this order:
/// 1. `Type->SelfHealing` (`+0xD14`) bypasses the ability gate; otherwise the
///    object must be veteran or elite AND hold `SELF_HEAL` (index 9) through
///    the same inheritance `HasWeaponAbility` uses.
/// 2. `Frame % ftol(RepairRate * 900) == 0` — a shared global cadence, not a
///    per-object timer, so every eligible object pulses on the same frame.
/// 3. `Health != Type->Strength` and `Health != 0`.
///
/// The native IDIV uses a signed frame and signed low32 period. gamemd traps
/// at `0x0070BF17` on a zero period (`RepairRate` below 1/900 minute) and on
/// MIN/-1 (tools/spatial_oracle/object_health records five such executions);
/// VERA carries on: such a period never pulses.
pub fn self_heal_eligible(
    entity: &GameEntity,
    health: super::Health,
    object: &ObjectType,
    frame: u32,
    interval_frames: i32,
) -> bool {
    self_heal_frame(frame, interval_frames) && needs_self_heal(entity, health, object)
}

/// All ordinary self-repair shares one signed global clock.
pub(crate) fn self_heal_frame(frame: u32, interval_frames: i32) -> bool {
    (frame as i32).checked_rem(interval_frames) == Some(0)
}

pub(crate) fn needs_self_heal(
    entity: &GameEntity,
    health: super::Health,
    object: &ObjectType,
) -> bool {
    let hp = health.current();
    hp != object.strength && hp != 0 && holds_self_heal(entity, object)
}

/// Ares 3.0 `TechnoExt::ExtData::GetSelfHealAmount` (Ares.dll 10044E80):
/// the points one pulse heals, which replaces [`self_heal_eligible`]
/// (hook 0x70BE80, 1004B2F0: `amount > 0`) and the `+1` of
/// `TechnoClass::AI_Update` (hook 0x6FA743, 1004B820), in this order:
/// 1. nothing while the `SelfHealing.CombatDelay` timer (TechnoExt+0x5C)
///    runs;
/// 2. the same `SelfHealing=`/`SELF_HEAL` gate;
/// 3. `Frame % max(ftol(rate * 900), 1) == 0`, the rate `SelfHealing.Rate`
///    or `RepairRate`;
/// 4. a nonzero Health below `clamp(ftol(Strength * SelfHealing.%sMax) + 1,
///    1, Strength)`, which takes `SelfHealing.%sAmount` (a negative amount
///    heals nothing), at most up to that cap.
///
/// Both conversions are the CRT `_ftol2` (100772B0), INT_MIN out of range.
pub fn ares_self_heal_amount(
    entity: &GameEntity,
    health: super::Health,
    object: &ObjectType,
    frame: i32,
    repair_rate_minutes: f64,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    let combat = entity.seldom.ares.ares_self_heal_combat;
    if combat.start_frame() != crate::sim::timer::PAUSED_START_FRAME && combat.remaining(frame) > 0
    {
        return 0;
    }
    let rank = entity.veterancy.rank_kind();
    if !holds_self_heal(entity, object) {
        return 0;
    }
    let ext = object.techno_combat().self_healing();
    let rate = ext.rate(repair_rate_minutes);
    let period = X::fistp_i32_masked(X::mul(X::load_f64(rate), X::load_i32(900))).max(1);
    if frame % period != 0 {
        return 0;
    }
    let (amount, max) = ext.amount_and_max(match rank {
        VeterancyRank::Rookie => 0,
        VeterancyRank::Veteran => 1,
        VeterancyRank::Elite => 2,
    });
    let strength = object.strength;
    let cap = X::fistp_i32_masked(X::mul(X::load_i32(strength), X::load_f64(max))).wrapping_add(1);
    let cap = if cap < 1 { 1 } else { cap.min(strength) };
    let health = health.current();
    if health == 0 || health >= cap || amount < 0 {
        return 0;
    }
    amount.min(cap.wrapping_sub(health))
}



#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::AbilityFlags;
    use crate::sim::combat::Health;
    use crate::sim::intern;

    /// Stock `[General] VeteranRatio=` and `VeteranCap=`.
    const RATIO: f64 = 3.0;
    const CAP: f64 = 2.0;

    fn object_with(veteran: &[Ability], elite: &[Ability]) -> ObjectType {
        let ini = crate::rules::ini_parser::IniFile::from_str("[X]\nStrength=300\n");
        let mut object = ObjectType::from_ini_section(
            "X",
            ini.section("X").expect("section"),
            crate::rules::object_type::ObjectCategory::Vehicle,
        );
        object.veteran_abilities = AbilityFlags::from_abilities(veteran);
        object.elite_abilities = AbilityFlags::from_abilities(elite);
        object
    }

    fn entity(veterancy: u16, health: i32, _strength: i32) -> GameEntity {
        GameEntity::new_at_frame_zero_for_test(
            1,
            5,
            5,
            0,
            0,
            intern::test_intern("Americans"),
            Health::new(health),
            intern::test_intern("MTNK"),
            EntityCategory::Unit,
            veterancy,
            5,
            true,
        )
        .0
    }

    /// Every `veterancy_add.json` row: the original `0x0074FF50` under the
    /// native control word.
    #[test]
    fn accumulate_matches_the_original() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/veterancy_add.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in &rows {
            let input = &row["input"];
            let points = input["points"].as_i64().unwrap() as i32;
            if points <= 0 {
                // The award callers never pass a non-positive award.
                continue;
            }
            let result = accumulate(
                NativeF32Bits::from_bits(input["start_bits"].as_u64().unwrap() as u32),
                input["cost"].as_i64().unwrap() as i32,
                points,
                input["ratio"].as_f64().unwrap(),
                input["cap"].as_f64().unwrap(),
            );
            assert_eq!(
                format!("{:08x}", result.bits()),
                row["result_bits"].as_str().unwrap(),
                "{input}"
            );
            compared += 1;
        }
        assert_eq!(compared, 217);
    }

    /// The victim's own rank multiplies the award before it is divided.
    #[test]
    fn gsi_08_12_victim_rank_multiplies_the_award() {
        assert_eq!(kill_award_points(900, VeterancyRank::Rookie, false), 900);
        assert_eq!(kill_award_points(900, VeterancyRank::Veteran, false), 1800);
        assert_eq!(kill_award_points(900, VeterancyRank::Elite, false), 2700);
        assert_eq!(kill_award_points(900, VeterancyRank::Elite, true), 0);
    }

    /// An award of zero — an allied kill, or a victim with no cost — leaves the
    /// accumulator untouched. A zero-cost RECIPIENT is a different case: native
    /// divides by zero, gets `+INF`, and the clamp stores `VeteranCap`.
    #[test]
    fn gsi_08_12_zero_award_does_not_move_the_accumulator() {
        let start = accumulate(NativeF32Bits::POSITIVE_ZERO, 700, 900, RATIO, CAP);
        assert_eq!(accumulate(start, 700, 0, RATIO, CAP).bits(), start.bits());
    }

    /// An infinite ratio makes the award zero and an infinite cap never
    /// clamps, as in native, instead of stopping the game.
    #[test]
    fn an_infinite_ratio_or_cap_plays_as_native() {
        let start = accumulate(NativeF32Bits::POSITIVE_ZERO, 700, 900, RATIO, CAP);
        assert_eq!(accumulate(start, 700, 900, f64::INFINITY, CAP), start);
        // Ten ranks' worth: the stock cap would stop it at 2.0.
        let uncapped = accumulate(start, 700, 21000, RATIO, f64::INFINITY);
        assert!(f32::from_bits(uncapped.bits()) > CAP as f32);
    }

    /// The elite Grizzly's `105mmE` (`ROF=50`) reloads in 50..=52 frames before
    /// `VeteranROF`. A binary64 `0.6` is not the stock input: under the startup
    /// chop53 control word (the model track_speed_native.json executes for the
    /// same FILD/FMUL/ftol shape) `50 * 0.6` chops below 30. The stock
    /// f32-widened `0.6000000238` gives 30, 30, 31 under either rounding model
    /// (ruleset.rs asserts it against the loaded rules).
    #[test]
    fn gsi_08_05_veteran_rof_truncates_the_jittered_reload() {
        assert_eq!(ftol_scale(50, 0.6), 29);
        assert_eq!(ftol_scale(50, f64::from(0.6f32)), 30);
        assert_eq!(ftol_scale(51, 0.6), 30);
        assert_eq!(ftol_scale(52, 0.6), 31);
    }

    #[test]
    fn live_crate_and_faster_speed_match_original_staged_truncation() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/track_speed_native.json",
        ))
        .unwrap();
        let object = object_with(&[Ability::Faster], &[]);
        let mut compared = 0;
        for case in corpus["getters"].as_array().unwrap() {
            let Some(ini_speed) = case["state"]["ini_speed"].as_i64() else {
                continue;
            };
            let mut actor = entity(100, 300, 300);
            actor
                .foot_speed
                .accept_speed_crate(crate::util::native_x87::NativeF64Bits::from_bits(
                    u64::from_str_radix(case["input"]["crate_bits"].as_str().unwrap(), 16).unwrap(),
                ));
            let house = crate::util::native_x87::NativeF32Bits::from_bits(
                u32::from_str_radix(case["input"]["house_bits"].as_str().unwrap(), 16).unwrap(),
            );
            assert_eq!(
                entity_mover_speed_leptons_per_second(
                    &actor,
                    Some(&object),
                    ini_speed as i32,
                    1.2,
                    house
                ),
                SimFixed::from_num(case["output"].as_i64().unwrap() * 15),
                "{}",
                case["state"]
            );
            compared += 1;
        }
        assert_eq!(compared, 6);
    }

    /// `VeteranSight`: multiplicative, gated on the ability AND on the value
    /// not being exactly `0.0` — stock `0.0` leaves the sight alone.
    #[test]
    fn gsi_08_12_veteran_sight_is_multiplicative_and_zero_gated() {
        assert_eq!(veteran_sight_cells(8, true, 0.0), 8);
        assert_eq!(veteran_sight_cells(8, false, 1.5), 8);
        assert_eq!(veteran_sight_cells(8, true, 1.5), 12);
        assert_eq!(veteran_sight_cells(7, true, 1.5), 10);
    }
}
