//! Shared Foot speed inputs and the exact retained native fraction.
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

/// `HouseClass::GetSpeedBonus @ 0x0050C050` as the getter calls it: for the
/// Foot's owner (`Foot+0x21C`) and its type. 1.0 without a type or a House
/// (fixtures), like a constructor-default HouseType.
pub fn owner_speed_bonus(
    houses: &crate::sim::houses::Houses,
    entity: &GameEntity,
    object: Option<&ObjectType>,
) -> NativeF32Bits {
    object
        .zip(houses.get(&entity.owner()))
        .map_or(NativeF32Bits::ONE, |(object, house)| {
            house.speed_bonus(object.category)
        })
}

/// Phobos `TechnoExt::GetCurrentSpeedMultiplier`: the Foot's own multiplier
/// (speed crates), the House's for the type, the attached effects' and
/// `VeteranSpeed=` with `FASTER`. Its hooks put it on a Fly's paid speed
/// (`0x4CDA78`), on a level bomb's (`0x415F5C`) and on `JumpjetSpeed=`
/// (`0x54D138`). Unlike `GetCurrentSpeed`, one product that the caller
/// truncates once. A Wasm module's modifier is not part of it: the caller
/// applies [`GameEntity::module_speed_factor`].
pub fn phobos_speed_factor(
    houses: &crate::sim::houses::Houses,
    entity: &GameEntity,
    object: Option<&ObjectType>,
    rules: &RuleSet,
) -> f64 {
    let house = owner_speed_bonus(houses, entity, object);
    let faster = object.is_some_and(|object| {
        crate::sim::combat::veterancy::has_weapon_ability(
            entity.veterancy.rank_kind(),
            object,
            crate::rules::object_type::Ability::Faster,
        )
    });
    f64::from(f32::from_bits(house.bits()))
        * f64::from_bits(entity.speed_multiplier().bits())
        * entity.phobos_speed_multiplier()
        * if faster {
            rules.general.veteran_speed
        } else {
            1.0
        }
}

/// The adjusted type speed of `FootClass::GetCurrentSpeed @ 0x004DB1A0`
/// (stages 1 and 2), in leptons/second, read live: native keeps no order
/// speed and re-queries the getter each Process frame. Like the getter,
/// nothing about the other units ordered with this one enters it.
///
/// No minimum: none of the getter's truncations (`0x004DB1DB`, `0x004DB200`,
/// `0x004DB213`) clamp, so a `Speed=0` type moves at 0. Every retail mover
/// that authors `Speed=` reads at least 1. A fixture whose type the rules
/// lack moves as `Speed=4`.
pub(super) fn adjusted_speed(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> SimFixed {
    crate::sim::combat::veterancy::entity_mover_speed_leptons_per_second(
        entity,
        object,
        object.map_or(4, |object| object.speed),
        veteran_speed,
        owner_speed_bonus(houses, entity, object),
    )
}

/// Foot4DB1A0: truncate adjusted type speed, then apply Foot+578 and truncate.
/// Rust's adjusted input is in leptons/second (house, crate and FASTER already
/// in); native consumes a 15 Hz integer, then multiplies by the complete
/// Foot+578 double before its second truncation.
///
/// UNREACHABLE in skirmish: the getter's last step halves a Unit carrying a
/// CTF flag (`Unit+0x6CC != -1`, `0x004DB21E..0x004DB237`, truncating). Only
/// `UnitClass::AttachFlag @ 0x00740DF0` sets it, through `Flag_Attach_Unit
/// @ 0x004FC060` from `Generate_Random_Units @ 0x00688C02`, gated on
/// Scenario special-flag bit 0x10 (`0x00688BF8`). `SpecialClass::Init @
/// 0x006B8AE0` clears that bit at startup; network setup (`PregameSetup`
/// `0x005E74D4`) keeps it and the map's `[SpecialFlags]` reader
/// (`0x006B8CB0`) never writes it. Only modem setup (`0x005B8B22`, from
/// `CaptureTheFlag=`) or a peer's options event (`0x004C6E59`) set it. Not
/// ported.
pub(crate) fn owner_current_speed_from_native_fraction(
    adjusted_speed_per_second: SimFixed,
    current_speed_fraction: NativeF64Bits,
    ae_speed_multiplier: f64,
) -> i32 {
    let adjusted_type_speed = (adjusted_speed_per_second / SimFixed::from_num(15)).to_num::<i32>();
    let speed = X::ftol_i32_low_masked(X::mul(
        X::load_i32(adjusted_type_speed),
        X::load_f64(current_speed_fraction),
    ));
    // Phobos FootClass_GetMovementSpeed_SpeedMultiplier (0x4DB218, 6 bytes
    // replaced): the final int times the active effects' product, cast by C++.
    crate::sim::attach_effect::scale_i32(speed, ae_speed_multiplier)
}

/// Fixed-input adapter for older component fixtures; production reads the
/// authoritative double through `owner_current_speed_from_native_fraction`.
#[cfg(any(test, feature = "test-support"))]
pub fn owner_current_speed_from_fraction(
    adjusted_speed_per_second: SimFixed,
    current_speed_fraction: SimFixed,
) -> i32 {
    owner_current_speed_from_native_fraction(
        adjusted_speed_per_second,
        NativeF64Bits::from_bits(current_speed_fraction.to_num::<f64>().to_bits()),
        1.0,
    )
}

/// What the live GetCurrentSpeed reads beyond the owner: its type, through
/// the interner's bound handles, and `VeteranSpeed`. A query that runs every
/// frame for every Foot must not resolve the type by name.
#[derive(Clone, Copy)]
pub struct SpeedRules<'a> {
    rules: &'a RuleSet,
    interner: &'a StringInterner,
    houses: &'a crate::sim::houses::Houses,
}

impl<'a> SpeedRules<'a> {
    pub fn new(
        rules: &'a RuleSet,
        interner: &'a StringInterner,
        houses: &'a crate::sim::houses::Houses,
    ) -> Self {
        Self {
            rules,
            interner,
            houses,
        }
    }

    /// Foot4DB1A0 for `entity`, live.
    pub fn owner_current_speed(self, entity: &GameEntity) -> i32 {
        owner_current_speed(
            entity,
            self.interner.object_type(entity.type_ref(), self.rules),
            self.rules.general.veteran_speed,
            self.houses,
        )
    }
}

/// Foot4DB1A0 as the moving-target lead calls it (`0x0070BD4C`): the virtual
/// getter itself, whatever locomotor the target has. Fly, Jumpjet and Rocket
/// do not move by this speed, so [`owner_current_speed`] leaves the House,
/// crate and FASTER stages out for them; the getter does not.
pub fn target_lead_speed(
    target: &GameEntity,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> i32 {
    let adjusted = crate::sim::combat::veterancy::mover_speed_leptons_per_second(
        object.map_or(4, |object| object.speed),
        None, // no locomotor exemption
        target.veterancy.rank_kind(),
        object,
        veteran_speed,
        owner_speed_bonus(houses, target, object),
        target.speed_multiplier(),
        |type_speed| crate::sim::limpet::max_speed(target, type_speed),
    );
    owner_current_speed_from_native_fraction(
        adjusted,
        target.foot_speed.native_applied_fraction(),
        target.effect_speed_multiplier(),
    )
}

/// Foot4DB1A0 for the live owner outside a locomotor's own step: its adjusted
/// type speed and its applied fraction (Foot+578), through the same shared
/// projection the movers use.
pub fn owner_current_speed(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> i32 {
    owner_current_speed_from_native_fraction(
        adjusted_speed(entity, object, veteran_speed, houses),
        entity.foot_speed.native_applied_fraction(),
        entity.effect_speed_multiplier(),
    )
}

/// `FootClass::GetCurrentSpeed` for a native whole-lepton type speed, with the
/// `Foot+578` fraction forced to 1.0. Phobos' Tunnel speed hook
/// (`TunnelLocomotionClass_ProcessDigging_SlowdownDistance @ 0x72958E`) writes
/// `SubterraneanSpeed` into Type+678, sets `SpeedPercentage=1.0`, calls the
/// getter and restores Type+678. This entry reproduces that one query without
/// mutating the shared type.
pub(crate) fn owner_current_speed_from_type_leptons(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    type_speed_leptons: i32,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> i32 {
    owner_current_speed_from_native_fraction(
        crate::sim::combat::veterancy::entity_mover_speed_leptons_per_second_from_type_leptons(
            entity,
            object,
            type_speed_leptons,
            veteran_speed,
            owner_speed_bonus(houses, entity, object),
        ),
        NativeF64Bits::ONE,
        entity.effect_speed_multiplier(),
    )
}

#[cfg(any(test, feature = "test-support"))]
/// An entity's live GetCurrentSpeed, for tests that observe a step's
/// speed budget.
pub fn current_speed_for_test(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let entity = entities.get(id).expect("live entity");
    owner_current_speed(
        entity,
        interner.object_type(entity.type_ref(), rules),
        rules.general.veteran_speed,
        houses,
    )
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    /// Phobos `FootClass_GetMovementSpeed_SpeedMultiplier` (`0x4DB218`): the
    /// final getter int times the active effects' product, with C++
    /// truncation toward zero.
    #[test]
    fn attach_effect_speed_multiplier_scales_the_final_getter() {
        let adjusted = SimFixed::from_num(30 * 15);
        let fraction = NativeF64Bits::ONE;
        let speed =
            |multiplier| owner_current_speed_from_native_fraction(adjusted, fraction, multiplier);
        assert_eq!(speed(1.0), 30, "identity");
        assert_eq!(speed(1.5), 45);
        assert_eq!(speed(0.55), 16, "16.5 truncates toward zero");
        assert_eq!(speed(0.0), 0);
        assert_eq!(speed(-1.0), -30);
        assert_eq!(speed(f64::NAN), i32::MIN, "C++'s out-of-range/NaN int cast");
    }

    /// Physical Battle rules in authored legal ground/water arenas. Actual
    /// construction, Move and full frames supply the complete braking history.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_track_moves_preserve_native_braking_and_paid_budget() {
        use crate::sim::command::Command;
        use crate::sim::movement::track_process::TrackFamily;
        use crate::util::native_x87::NativeF64Bits;
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = retail.rules;
        'scenario: for (kind, family) in [("APOC", TrackFamily::Drive), ("SUB", TrackFamily::Ship)]
        {
            let object = rules.object(kind).unwrap();
            assert_eq!(object.speed, 4);
            assert_eq!(object.decel_factor.bits(), 0x3f60_624d_d2f1_a9fc);
            assert_eq!(object.slowdown_distance, 500);
            let mut sim = if family == TrackFamily::Ship {
                crate::sim::arena_fixture::rival_water_arena(&rules, 43710, 64)
            } else {
                crate::sim::arena_fixture::rival_arena_with_size(&rules, 43710, 64)
            };
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            sim.session.game_options_mut_for_test().short_game = false;
            let owner = sim.interner.get("Americans").unwrap();
            sim.session.set_current_house_for_test(Some(owner));
            let actor = sim
                .spawn_object(kind, "Americans", 12, 12, 0, &rules)
                .unwrap();
            assert!(sim.apply_command(
                "Americans",
                &Command::Move {
                    entity_id: actor,
                    target_rx: 40,
                    target_ry: 12,
                },
                Some(&rules)
            ));
            let mut full_speed = false;
            let mut brakes = 0;
            for _ in 0..1500 {
                let entity = sim.entities().get(actor).unwrap();
                let before = entity.foot_speed.applied_fraction().to_bits();
                let prior = entity.locomotor.as_ref().unwrap().track_progress(family);
                let head = entity.locomotor.as_ref().unwrap().track_head(family);
                let commands = sim.take_due_commands();
                sim.advance_app_frame(
                    &commands,
                    &rules,
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut Default::default(),
                )
                .unwrap();
                let entity = sim.entities().get(actor).unwrap();
                let applied = entity.foot_speed.applied_fraction().to_bits();
                let loco = entity.locomotor.as_ref().unwrap();
                let target = loco.track_target_fraction_native(family).unwrap();
                if before == 65536 {
                    full_speed = true;
                }
                // This range only identifies the five uninterrupted visits in
                // both the old fixed code and the exact native implementation.
                if full_speed
                    && target == NativeF64Bits::ONE
                    && (1308..=1312).contains(&(before - applied))
                {
                    assert!(loco.track_progress(family).unwrap().turn_index() < 64);
                    brakes += 1;
                } else if brakes > 0 && before != applied {
                    brakes = 0;
                    full_speed = applied == 65536;
                }
                if brakes == 5 {
                    assert_eq!(
                        entity.foot_speed.native_applied_fraction().bits(),
                        0x3fec_cccc_cccc_cccc,
                        "{kind} exact fifth brake"
                    );
                    assert_eq!(
                        super::SpeedRules::new(&rules, &sim.interner, &sim.houses)
                            .owner_current_speed(entity),
                        8,
                        "{kind} getter"
                    );
                    let before = prior.unwrap();
                    let after = loco.track_progress(family).unwrap();
                    assert_eq!(loco.track_head(family), head, "{kind} paid segment");
                    assert_eq!(after.turn_index(), before.turn_index());
                    assert_eq!(after.reversed(), before.reversed());
                    assert_eq!(
                        7 * (after.cursor() - before.cursor()) + after.residual()
                            - before.residual(),
                        8,
                        "{kind} native budget must reach the paid track cursor"
                    );
                    continue 'scenario;
                }
            }
            panic!("ordinary {kind} Move never produced the full-speed braking history");
        }
    }
    /// The retail movers `adjusted_speed`'s missing minimum can reach: every
    /// registered infantry, vehicle and aircraft type whose `Speed=` reads
    /// below 1 through the production reader. They are exactly the five
    /// registry entries that author no `Speed=` (the Visceroids come from
    /// `[General]`; `[DeathDummy]` authors only a weapon), so no authored
    /// retail mover saw the former 25-lepton floor or `.max(1)` clamps.
    #[test]
    fn retail_movers_below_speed_one_author_no_speed() {
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let rules =
            crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rulesmd.ini");
        let slow: Vec<&str> = rules
            .infantry_ids
            .iter()
            .chain(&rules.vehicle_ids)
            .chain(&rules.aircraft_ids)
            .filter(|id| rules.object(id).is_none_or(|object| object.speed < 1))
            .map(String::as_str)
            .collect();
        assert_eq!(
            slow,
            ["DeathDummy", "YDUM", "VISC_LRG", "VISC_SML", "APACHE"]
        );
        assert!(slow.iter().all(|id| {
            ini.section(id)
                .is_none_or(|section| !section.is_present("Speed"))
        }));
    }

    /// `HouseClass::GetSpeedBonus` reaches the live getter through the
    /// owner's House: `SpeedUnitsMult=1.5` turns MTNK's type speed 17 into
    /// ftol(25.5) = 25, and `SpeedInfantryMult=3` turns E1's 10 into 30; each
    /// key applies only to its WhatAmI (`0x0050C050`).
    #[test]
    fn owner_house_speed_bonus_reaches_the_live_getter() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::HouseState;
        use crate::sim::intern::{test_intern, test_interner};
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n[Americans]\nSpeedUnitsMult=1.5\nSpeedInfantryMult=3\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=7\n\
             [InfantryTypes]\n0=E1\n[E1]\nSpeed=4\n",
        ))
        .unwrap();
        let mut mtnk =
            crate::sim::game_entity::GameEntity::test_default(1, "MTNK", "Americans", 0, 0);
        mtnk.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
        let americans = test_intern("Americans");
        let mut house = HouseState::new(americans, 0, None, false, 0, 10);
        house.project_country_mults(&rules, &test_interner());
        let houses = [house].into_iter().collect::<crate::sim::houses::Houses>();
        let speed = |houses| super::owner_current_speed(&mtnk, rules.object("MTNK"), 1.0, houses);
        let no_houses = crate::sim::houses::Houses::default();
        assert_eq!(speed(&no_houses), 17);
        assert_eq!(speed(&houses), 25);
        let mut e1 = crate::sim::game_entity::GameEntity::test_default(2, "E1", "Americans", 0, 0);
        e1.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
        assert_eq!(
            super::owner_current_speed(&e1, rules.object("E1"), 1.0, &houses),
            30
        );
    }

    /// The lead's getter call (`0x0070BD4C`) has no locomotor exemption:
    /// House, crate and FASTER count for a Jumpjet or Fly target although its
    /// own flight ignores them. The Foot+578 fraction still applies, and a
    /// track-driven target reads what its mover reads.
    #[test]
    fn target_lead_speed_counts_every_stage_for_airborne_vehicles() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::combat::veterancy::RANK_VETERAN_U16;
        use crate::sim::house_state::HouseState;
        use crate::sim::houses::Houses;
        use crate::sim::intern::{test_intern, test_interner};
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::util::fixed_math::SIM_ONE;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n[Americans]\nSpeedUnitsMult=1.5\n\
             [VehicleTypes]\n0=BLIMP\n[BLIMP]\nSpeed=5\nVeteranAbilities=FASTER\n",
        ))
        .unwrap();
        let object = rules.object("BLIMP");
        let mut house = HouseState::new(test_intern("Americans"), 0, None, false, 0, 10);
        house.project_country_mults(&rules, &test_interner());
        let bonus = [house].into_iter().collect::<Houses>();
        let plain = Houses::default();
        // (the lead's speed, the locomotor-aware speed)
        let speeds = |target: &GameEntity, houses: &Houses| {
            (
                target_lead_speed(target, object, 1.2, houses),
                owner_current_speed(target, object, 1.2, houses),
            )
        };
        for (kind, flies) in [
            (LocomotorKind::Jumpjet, true),
            (LocomotorKind::Fly, true),
            (LocomotorKind::Drive, false),
            (LocomotorKind::Ship, false),
            (LocomotorKind::Hover, false),
        ] {
            let mut target = GameEntity::test_default(1, "BLIMP", "Americans", 0, 0);
            target.locomotor = Some(LocomotorState::for_test_kind(kind));
            target.foot_speed.set_speed_fraction(SIM_ONE);
            let expect = |lead: i32| (lead, if flies { 12 } else { lead });
            assert_eq!(speeds(&target, &plain), (12, 12), "{kind:?} rookie");
            assert_eq!(speeds(&target, &bonus), expect(18), "{kind:?} House");
            target.veterancy.set_rank_for_test(RANK_VETERAN_U16);
            assert_eq!(speeds(&target, &plain), expect(14), "{kind:?} FASTER");
            target
                .foot_speed
                .accept_speed_crate(NativeF64Bits::from_bits(1.5f64.to_bits()));
            // ftol(12 * 1.5) = 18, then ftol(18 * 1.2) = 21.
            assert_eq!(speeds(&target, &plain), expect(21), "{kind:?} crate");
            target
                .foot_speed
                .set_speed_fraction(SIM_ONE / SimFixed::from_num(2));
            assert_eq!(speeds(&target, &plain).0, 10, "{kind:?} half speed");
            target.foot_speed.set_speed_fraction(SimFixed::ZERO);
            assert_eq!(speeds(&target, &plain), (0, 0), "{kind:?} stopped");
        }
    }

    /// Phobos multiplies the House, crate, effect and FASTER stages in one
    /// product; the caller truncates the type's speed times it once.
    #[test]
    fn phobos_speed_factor_multiplies_every_stage() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::combat::veterancy::RANK_VETERAN_U16;
        use crate::sim::house_state::HouseState;
        use crate::sim::houses::Houses;
        use crate::sim::intern::{test_intern, test_interner};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nVeteranSpeed=1.25\n\
             [Countries]\n0=Americans\n[Americans]\nSpeedUnitsMult=1.5\nSpeedInfantryMult=3\n\
             [VehicleTypes]\n0=BLIMP\n[BLIMP]\nSpeed=5\nVeteranAbilities=FASTER\n",
        ))
        .unwrap();
        let object = rules.object("BLIMP");
        let mut house = HouseState::new(test_intern("Americans"), 0, None, false, 0, 10);
        house.project_country_mults(&rules, &test_interner());
        let bonus = [house].into_iter().collect::<Houses>();
        let plain = Houses::default();
        let factor = |foot: &GameEntity, houses: &Houses| {
            phobos_speed_factor(houses, foot, object, &rules)
        };
        let mut foot = GameEntity::test_default(1, "BLIMP", "Americans", 0, 0);
        assert_eq!(factor(&foot, &plain), 1.0, "rookie");
        assert_eq!(factor(&foot, &bonus), 1.5, "House, by its own category");
        foot.veterancy.set_rank_for_test(RANK_VETERAN_U16);
        assert_eq!(factor(&foot, &plain), 1.25, "FASTER");
        foot.foot_speed
            .accept_speed_crate(NativeF64Bits::from_bits(2.0f64.to_bits()));
        assert_eq!(factor(&foot, &plain), 2.5, "crate");
        assert_eq!(factor(&foot, &bonus), 2.0 * 1.5 * 1.25, "all");
    }

    /// The getter rows of `tools/spatial_oracle/track_speed_native.json`
    /// (Foot `0x004DB1A0` executed with House `0x0050C050`) through the
    /// production stages: [`current_type_speed`] for house, crate and FASTER,
    /// the Foot+578 store, then [`owner_current_speed_from_native_fraction`].
    ///
    /// Not compared: a type speed outside 0..=255, which TechnoType's reader
    /// never stores (`0x0071465F..0x0071469F` clamps), and a fraction the
    /// setter `0x004D3710` never stores (negative). A CTF flag carrier's row
    /// takes the native halving here: production does not port it (dormant,
    /// see [`owner_current_speed_from_native_fraction`]). All admitted rows
    /// compare exactly, including the former 0.2 projection disagreements.
    ///
    /// [`current_type_speed`]: crate::sim::combat::veterancy::current_type_speed
    #[test]
    fn getter_matches_original_rows_exactly() {
        use super::{SimFixed, owner_current_speed_from_native_fraction};
        use crate::sim::components::FootSpeedState;
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/track_speed_native.json",
        ))
        .unwrap();
        let bits64 = |value: &serde_json::Value| {
            NativeF64Bits::from_bits(u64::from_str_radix(value.as_str().unwrap(), 16).unwrap())
        };
        let mut compared = 0;
        for case in corpus["getters"].as_array().unwrap() {
            let input = &case["input"];
            let raw = input["raw"].as_i64().unwrap() as i32;
            let applied = bits64(&input["applied_bits"]);
            if !(0..=255).contains(&raw)
                || FootSpeedState::stored_speed_fraction(applied) != applied
            {
                continue;
            }
            let type_speed = crate::sim::combat::veterancy::current_type_speed(
                raw,
                NativeF32Bits::from_bits(
                    u32::from_str_radix(input["house_bits"].as_str().unwrap(), 16).unwrap(),
                ),
                bits64(&input["crate_bits"]),
                input["faster"]
                    .as_bool()
                    .unwrap()
                    .then(|| f64::from_bits(bits64(&input["veteran_bits"]).bits())),
            );
            let mut owner = FootSpeedState::default();
            owner.set_speed_fraction_native_bits(applied.bits());
            let mut speed = owner_current_speed_from_native_fraction(
                SimFixed::from_num(type_speed * 15),
                owner.native_applied_fraction(),
                1.0,
            );
            if input["flag_owner"].as_i64().unwrap() != -1 {
                speed /= 2;
            }
            let native = case["output"].as_i64().unwrap() as i32;
            assert_eq!(speed, native, "getter {input}");
            compared += 1;
        }
        assert_eq!(compared, 61);
    }
}
