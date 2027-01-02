//! `TechnoClass::GetROF @ 0x006FCFA0` (vtable `+0x318` in every Techno-family
//! vtable; no class overrides it): the rearm FireAt stores after a shot. The
//! C4 plant, the gunner hand-over and `UnitClass::PerCellProcess` ask it too.
//!
//! Native execution: `tools/spatial_oracle/techno_rearm.py` runs the original
//! body under Unicorn over every arm, and [`tests`] replays those rows,
//! including the Scenario RNG state after each call.

use crate::rules::weapon_type::WeaponType;
use crate::sim::rng::SimRng;
use crate::util::native_x87::{
    MaskedX87Chop53 as X, MaskedX87Ordering, NativeF32Bits, NativeF64Bits,
};

/// The rearm countdown, `TechnoClass+0x2EC` (a CDTimerClass whose duration is
/// `+0x2F4`). It belongs to the object, not to its target: `Assign_Target @
/// 0x006FCDB0` never touches it, so a new target does not reload the weapon.
///
/// Writers, from a scan of every `+0x2EC..+0x2F4` operand in the image:
/// - The constructor starts it at the current frame with no duration
///   (`0x006F2E81`, [`Self::new`]).
/// - `TechnoClass::FireAt`, every launched shot, with GetROF's value (the
///   drawn gap mid-burst, the full reload after the burst's last shot),
///   halved for a berserk firer (`0x006FF274..0x006FF2CB`). Its DiskLaser
///   path stores the value unhalved, fires the disk laser and returns
///   (`0x006FE4A4..0x006FE4EF`). Ported (`world_fire::emit_admitted_fire`,
///   through `GameEntity::rearm_after_fire`); DiskLaser returns before the
///   ordinary Bullet and report/muzzle/reveal tails.
/// - `AircraftClass::Drop_Payload` restarts it with no duration
///   (`0x00415E88`). Ported (the paradrop success arm).
/// - A Prism support beam starts the supporter's downtime,
///   {Frame, `PrismSupportDelay=`} (`0x0044ACD0..0x0044ACDC`). Ported
///   (`building_missions::process_delayed_fire`).
/// - A C4 plant arms the planter with `GetROF(1)`
///   (`InfantryClass::Per_Cell_Process 0x0051A564`/`0x0051A624`). Ported
///   (`sim::c4_plant`).
/// - `UnitClass::ReceiveGunner`/`RemoveGunner` read the donor's active rearm
///   (`0x0074643A`, `0x00746502`), increment the receiving owner's burst,
///   and restart its timer with its own GetROF7/0 (`0x00746499`,
///   `0x00746574`; `passenger::rearm_transferred_gunner`). No charge-delay
///   write or burst remainder accompanies these callers.
/// - RESIDUAL, with its mechanism:
///   - `UnitClass::PerCellProcess` arms a unit that stops with no NavCom
///     and no path with `GetROF(1) / 4` when its type has
///     `MobileFire=no` (`0x0073ADCA..0x0073AE18`). Dormant: no retail
///     type sets it (the constructor's default is yes, `0x00711150`).
///
/// Readers: GetFireError answers Rearm while it runs (`0x006FC94F`);
/// `CanAutoCloak @ 0x006FBDC0` waits for it; `FootClass::Mission_Guard`
/// returns its remaining frames as the next delay and draws nothing
/// (`0x004D52A9`); the Prism walk skips a tower while it runs
/// (`0x0044B3AE`); `TechnoClass::Compute_CRC` folds it (`0x0070C362`).
/// RESIDUAL:
/// - `AircraftClass::Mission_Guard` falls into the same Foot body
///   (`0x0041A92B`), but VERA's aircraft Guard is not a port of it.
/// - `CanDeploySlashUnload @ 0x00700D50` reads it only for a type with
///   `UndeployDelay > -1` (`0x00700DF9..0x00700E23`); that type refuses
///   deployment while it runs. Stock GI/GGI keep the reader default-1.
///
/// The charge-turret model index reads this with the saved +2F8 duration
/// (6FA540); `game_entity::gunner` owns that presentation state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RearmTimer {
    timer: crate::sim::timer::CdTimer,
}

impl RearmTimer {
    /// The constructor's start: the current frame, no duration (`0x006F2E81`).
    pub const fn new(frame: i32) -> Self {
        Self {
            timer: crate::sim::timer::CdTimer::started(frame, 0),
        }
    }

    /// The countdown as a timer.
    pub const fn timer(self) -> crate::sim::timer::CdTimer {
        self.timer
    }

    /// The frame it was last started.
    pub const fn start_frame(self) -> i32 {
        self.timer.start_frame()
    }

    /// Its duration (`+0x2F4`).
    pub const fn duration(self) -> i32 {
        self.timer.duration()
    }

    /// The frames left at `current_frame`.
    pub fn remaining(self, current_frame: i32) -> i32 {
        self.timer.remaining(current_frame)
    }

    /// Start it: the writers listed on [`RearmTimer`].
    pub fn start(&mut self, current_frame: i32, duration: i32) {
        self.timer.start(current_frame, duration);
    }

    /// Install a fixture's countdown.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.timer = timer;
    }
}

/// The firer's live particle systems GetROF tests against the weapon's flags.
/// FireAt creates the fired weapon's systems (`0x006FF15B..0x006FF26E`) before
/// it calls GetROF, so inside FireAt a flagged weapon always has its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiveParticles {
    /// `+0x308`, tested with `UseSparkParticles=` (WeaponType `+0x12A`).
    pub spark: bool,
    /// `+0x304`, tested with `UseFireParticles=` (`+0x129`).
    pub fire: bool,
    /// `+0x314`, tested with `IsRailgun=` (`+0x12D`).
    pub railgun: bool,
}

/// Everything GetROF reads besides the Scenario RNG.
#[derive(Debug, Clone, Copy)]
pub struct RofQuery<'a> {
    /// [`RuleSet::npatch`](crate::rules::ruleset::RuleSet::npatch).
    pub npatch: bool,
    /// A building's `Ammo` (`+0x2FC`); `None` for every other class.
    pub building_ammo: Option<i32>,
    /// GetWeapon (vt+0x3F8) at the asked index; `None` for an empty slot.
    pub weapon: Option<&'a WeaponType>,
    pub live: LiveParticles,
    /// The burst index (`+0x3B8`) as the caller left it.
    pub burst_index: i32,
    /// Phobos `ForceFullRearmDelay` (`TechnoExt`): `GetROF` skips the
    /// mid-burst branch (`0x6FD054` jumps to `0x6FD09E`) and pays the full
    /// rearm interval instead.
    pub force_full_rearm: bool,
    /// A Unit's `BurstDelay0..3=`; `None` for every other class.
    pub unit_burst_delays: Option<[i32; 4]>,
    /// The owner's ROF bias (`House+0x1A8`).
    pub house_rof: NativeF64Bits,
    /// Phobos `TechnoClass_RearmDelay_ROF` (`0x006FD0B5`, 6 bytes replaced):
    /// the active AttachEffect `ROFMultiplier` product, a C++ double multiply
    /// on `ROF=` before the house fold and jitter. The direct sonic/particle
    /// and mid-burst returns never reach it.
    pub ae_rof: f64,
    /// Installed Ares GetROF hooks10047A40/10047A60. None describes the
    /// unpatched retail kernel, which is what a game without Ares gets; an
    /// Ares game supplies Some even at identity, including the building-ammo
    /// shortcut bypass.
    pub attached_rof: Option<NativeF64Bits>,
    /// Phobos `ROF.RandomDelay` as `0x006FD0B5` resolves it (the weapon's,
    /// else `[CombatDamage]`). None describes the unpatched kernel for native
    /// controls; Phobos gameplay always supplies Some.
    pub rof_random_delay: Option<crate::rules::ini_value::PartialIntPair>,
    /// The rank holds the ROF ability: a veteran with the type's veteran byte
    /// (`+0x2A0`), or an elite with either byte (`+0x2A0`, `+0x2B2`).
    pub rof_ability: bool,
    /// `[General] VeteranROF=` (`Rules+0x690`).
    pub veteran_rof: f64,
    /// An occupied building that can fire (vt+0x400), with its occupant count
    /// (vt+0x408).
    pub occupants: Option<i32>,
    /// A non-building inside a tank bunker (`+0x2E4`).
    pub bunkered: bool,
    /// `[CombatDamage] OccupyROFMultiplier=` (`Rules+0xF44`).
    pub occupy_rof_multiplier: f32,
    /// `[CombatDamage] BunkerROFMultiplier=` (`Rules+0xF50`).
    pub bunker_rof_multiplier: f32,
}

/// `TechnoClass::GetROF @ 0x006FCFA0`, arm by arm:
/// - a building with more than one Ammo returns 1 (`0x006FCFA9..0x006FCFBE`),
///   and so does an empty weapon slot (`0x006FCFD4`), with no draw;
/// - `IsSonic=`, or a weapon whose spark, fire or railgun system is live,
///   returns the raw `ROF=` (`0x006FCFE0..0x006FD036` → `0x006FD1FA`);
/// - mid-burst (burst index below `Burst=`, signed, `0x006FD05A`) a Unit's
///   `BurstDelay{index-1}=` for index 1..=4 when it is not -1, else
///   `RandomRanged(3, 5)` (`0x006FD084..0x006FD094`); with Phobos index 0
///   answers 0;
/// - otherwise `RandomRanged(0, 2)` first, then `ftol(ROF * house + r)`
///   (`FILD; FMUL qword; FIADD`, `0x006FD09E..0x006FD0CF`), then
///   `ftol(rof * VeteranROF)` for the ROF ability (`0x006FD0E2..0x006FD14C`),
///   then an occupied building divides by its occupants (signed IDIV) and by
///   `OccupyROFMultiplier=` when that is above zero (`0x006FD150..0x006FD1AD`),
///   and a bunkered unit divides by `BunkerROFMultiplier=` when that is not
///   zero or NaN (`0x006FD1B1..0x006FD1EF`). No clamp follows.
///
/// Every draw is Scenario `RandomRanged`; all x87 steps run under the
/// process control word (53-bit, chop).
pub fn get_rof(query: &RofQuery<'_>, rng: &mut SimRng) -> i32 {
    let stock_building_shortcut =
        query.building_ammo.is_some_and(|ammo| ammo > 1) && query.attached_rof.is_none();
    if stock_building_shortcut {
        return 1;
    }
    let Some(weapon) = query.weapon else {
        return 1;
    };
    if weapon.is_sonic
        || (weapon.use_spark_particles && query.live.spark)
        || (weapon.use_fire_particles && query.live.fire)
        || (weapon.is_railgun && query.live.railgun)
    {
        // NPatch (NPExt bug-fix changelog item 59, issue #2946): the early
        // return also takes the veteran/elite ROF-ability reduction
        // (`0x006FD0E2..0x006FD14C`) instead of handing back the raw `ROF=`.
        // The jitter, House bias and occupant arms stay out of this return,
        // as native keeps them.
        if query.npatch && query.rof_ability {
            return X::ftol_i32_low_masked(X::mul(
                X::load_i32(weapon.rof),
                X::load_f64(NativeF64Bits::from_bits(query.veteran_rof.to_bits())),
            ));
        }
        return weapon.rof;
    }
    if !query.force_full_rearm && query.burst_index < weapon.burst {
        // Phobos `TechnoClass_RearmDelay_BurstDelays` (`0x006FD05E`): index 0
        // has no burst delay to wait out, so it answers 0 without a draw;
        // later indices read `WeaponTypeExt::GetBurstDelay`, which answers
        // `Burst.Delays=` and falls back to the native Unit `BurstDelayN=`
        // path and `RandomRanged(3, 5)` when the list yields -1.
        if query.rof_random_delay.is_some() {
            let burst_delay = weapon.burst_delay(query.burst_index);
            if burst_delay >= 0 {
                return burst_delay;
            }
        }
        if let Some(delays) = query.unit_burst_delays
            && (1..=4).contains(&query.burst_index)
        {
            let delay = delays[(query.burst_index - 1) as usize];
            if delay != -1 {
                return delay;
            }
        }
        return rng.next_range_u32_inclusive(3, 5) as i32;
    }
    let stock_jitter = rng.next_range_u32_inclusive(0, 2) as i32;
    // Phobos `TechnoClass_RearmDelay_ROF` (`0x006FD0B5`) runs after that draw
    // (`0x006FD0B0` still spends it) and replaces the jitter (EAX, stored at
    // `0x006FD0BB`) with `GetRangedRandomOrSingleValue(ROF.RandomDelay)`.
    let jitter = match query.rof_random_delay {
        Some(range) if range.is_single() => range.low,
        Some(range) => rng.next_range_i32_inclusive(range.low, range.high),
        None => stock_jitter,
    };
    // Phobos 0x006FD0B5 loads `ROF * AE` (C++ double) in place of the stock
    // int `ROF`. An identity factor loads the same exact value.
    let phobos_rof = f64::from(weapon.rof) * query.ae_rof;
    let weapon_rof = X::load_f64(NativeF64Bits::from_bits(phobos_rof.to_bits()));
    // Installed Ares TechnoClass_GetROF_AttachEffect10047A40 hooks6FD0BF,
    // after FILD weaponROF, before House FMUL6FD0C5 and jitter FIADD6FD0CB.
    // Direct particle/sonic and mid-burst returns never reach that hook.
    let weapon_rof = query
        .attached_rof
        .map_or(weapon_rof, |factor| X::mul(weapon_rof, X::load_f64(factor)));
    let mut rof = X::ftol_i32_low_masked(X::add(
        X::mul(weapon_rof, X::load_f64(query.house_rof)),
        X::load_i32(jitter),
    ));
    if query.rof_ability {
        rof = X::ftol_i32_low_masked(X::mul(
            X::load_i32(rof),
            X::load_f64(NativeF64Bits::from_bits(query.veteran_rof.to_bits())),
        ));
    }
    let zero = X::load_i32(0);
    if let Some(occupants) = query.occupants {
        if occupants > 0 {
            rof = rof.wrapping_div(occupants);
        }
        let multiplier = X::load_f32(NativeF32Bits::from_bits(
            query.occupy_rof_multiplier.to_bits(),
        ));
        if X::compare(multiplier, zero) == MaskedX87Ordering::Greater {
            rof = X::ftol_i32_low_masked(X::div(X::load_i32(rof), multiplier));
        }
    }
    if query.bunkered {
        let multiplier = X::load_f32(NativeF32Bits::from_bits(
            query.bunker_rof_multiplier.to_bits(),
        ));
        if !matches!(
            X::compare(multiplier, zero),
            MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
        ) {
            rof = X::ftol_i32_low_masked(X::div(X::load_i32(rof), multiplier));
        }
    }
    rof
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    /// `tools/spatial_oracle/techno_rearm.py` runs the original GetROF over
    /// every arm (supplied class, weapon slot, garrison and occupant queries;
    /// the original RNG, veterancy predicates and ftol execute) and records the
    /// value and the Scenario RNG state before and after. Every row replays
    /// through [`get_rof`] from the same seed. No row reaches the veteran arm
    /// NPatch (#2946) adds to the early return, so it holds in both builds.
    #[test]
    fn get_rof_matches_the_original() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/techno_rearm.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 535);
        for row in &rows {
            let input = &row["input"];
            let int = |key: &str, default: i64| input[key].as_i64().unwrap_or(default) as i32;
            let hex = |key: &str, default: &str| {
                u64::from_str_radix(input[key].as_str().unwrap_or(default), 16).unwrap()
            };
            let pair = |key: &str| {
                input[key]
                    .as_array()
                    .map_or((false, false), |pair| (pair[0] != 0, pair[1] != 0))
            };
            let class = int("class", 15);
            let (spark, spark_live) = pair("spark");
            let (fire, fire_live) = pair("fire");
            let (railgun, railgun_live) = pair("railgun");
            let ini = IniFile::from_str(&format!(
                "[W]\nROF={}\nBurst={}\nIsSonic={}\nUseSparkParticles={}\n\
                 UseFireParticles={}\nIsRailgun={}\n",
                int("rof", 50),
                int("burst", 1),
                if int("direct", 0) != 0 { "yes" } else { "no" },
                if spark { "yes" } else { "no" },
                if fire { "yes" } else { "no" },
                if railgun { "yes" } else { "no" },
            ));
            let weapon = WeaponType::from_ini_section("W", ini.section("W").unwrap());
            let veterancy = input["veterancy"].as_f64().unwrap_or(0.0) as f32;
            let veteran = (1.0..2.0).contains(&veterancy);
            let elite = veterancy >= 2.0;
            let veteran_byte = int("veteran_ability", 0) != 0;
            let elite_byte = int("elite_ability", 0) != 0;
            let delays = input["unit_delays"].as_array().map_or([-1; 4], |delays| {
                std::array::from_fn(|index| delays[index].as_i64().unwrap() as i32)
            });
            let query = RofQuery {
                npatch: false,
                building_ammo: (class == 6).then(|| int("building_ammo", 0)),
                weapon: (!input["no_weapon"].as_bool().unwrap_or(false)).then_some(&weapon),
                live: LiveParticles {
                    spark: spark_live,
                    fire: fire_live,
                    railgun: railgun_live,
                },
                burst_index: int("burst_index", 1),
                force_full_rearm: false,
                unit_burst_delays: (class == 1).then_some(delays),
                house_rof: NativeF64Bits::from_bits(hex("house_bits", "3ff0000000000000")),
                ae_rof: 1.0,
                attached_rof: None,
                rof_random_delay: None,
                rof_ability: (veteran && veteran_byte) || (elite && (veteran_byte || elite_byte)),
                veteran_rof: f64::from_bits(hex("veteran_bits", "3fe3333340000000")),
                occupants: (int("garrison", 0) != 0).then(|| int("occupants", 0)),
                bunkered: int("bunker", 0) != 0 && class != 6,
                occupy_rof_multiplier: f32::from_bits(hex("occupy_bits", "3f800000") as u32),
                bunker_rof_multiplier: f32::from_bits(hex("bunker_bits", "3f800000") as u32),
            };
            let mut rng = SimRng::new(input["seed"].as_u64().unwrap_or(31));
            assert_eq!(
                rng.native_state_hex(),
                row["rng_before"].as_str().unwrap(),
                "{input}"
            );
            assert_eq!(
                i64::from(get_rof(&query, &mut rng)),
                row["output"].as_i64().unwrap(),
                "{input}"
            );
            assert_eq!(
                rng.native_state_hex(),
                row["rng_after"].as_str().unwrap(),
                "{input}"
            );
        }
    }
}

#[cfg(all(test, tests_sim_world))]
mod npatch_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    /// NPatch (NPExt bug-fix changelog item 59, issue #2946): a sonic weapon
    /// and a weapon with a live spark system take the ROF-ability reduction
    /// in the early return; without the ability the raw ROF= stays.
    #[test]
    fn npatch_sonic_and_particle_weapons_take_the_veteran_rof_bonus() {
        let ini = IniFile::from_str("[GUN]\nROF=45\nBurst=1\nIsSonic=yes\n");
        let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());
        let query = |ability: bool| RofQuery {
            npatch: true,
            building_ammo: None,
            weapon: Some(&weapon),
            live: LiveParticles::default(),
            burst_index: 1,
            force_full_rearm: false,
            unit_burst_delays: None,
            house_rof: NativeF64Bits::ONE,
            ae_rof: 1.0,
            attached_rof: None,
            rof_random_delay: None,
            rof_ability: ability,
            veteran_rof: 0.8,
            occupants: None,
            bunkered: false,
            occupy_rof_multiplier: 1.0,
            bunker_rof_multiplier: 1.0,
        };
        let mut rng = SimRng::new(31);
        assert_eq!(
            get_rof(&query(true), &mut rng),
            36,
            "ftol(45 x 0.8) — the veteran reduction applies"
        );
        assert_eq!(get_rof(&query(false), &mut rng), 45, "no ability, raw ROF");
    }
}

#[cfg(all(test, tests_sim_world))]
mod phobos_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ini_value::PartialIntPair;

    /// Phobos `TechnoClass_RearmDelay_BurstDelays` (`0x006FD05E`): only burst
    /// index 0 answers 0 without a draw; a later index keeps `RandomRanged(3, 5)`.
    #[test]
    fn phobos_an_unstarted_burst_has_no_delay() {
        let ini = IniFile::from_str("[GUN]\nROF=100\nBurst=2\n");
        let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());
        for (phobos, burst_index, waits) in [
            (false, 0, true),
            (true, 0, false),
            (false, 1, true),
            (true, 1, true),
        ] {
            let query = RofQuery {
                npatch: false,
                building_ammo: None,
                weapon: Some(&weapon),
                live: LiveParticles::default(),
                burst_index,
                force_full_rearm: false,
                unit_burst_delays: None,
                house_rof: NativeF64Bits::ONE,
                ae_rof: 1.0,
                attached_rof: None,
                rof_random_delay: phobos.then(|| PartialIntPair::single(0)),
                rof_ability: false,
                veteran_rof: 0.8,
                occupants: None,
                bunkered: false,
                occupy_rof_multiplier: 1.0,
                bunker_rof_multiplier: 1.0,
            };
            let mut rng = SimRng::new(31);
            let mut expected = SimRng::new(31);
            let delay = if waits {
                expected.next_range_u32_inclusive(3, 5) as i32
            } else {
                0
            };
            assert_eq!(get_rof(&query, &mut rng), delay, "{phobos} {burst_index}");
            assert_eq!(rng.native_state_hex(), expected.native_state_hex());
        }
    }

    /// Phobos `TechnoClass_RearmDelay_ROF` (`0x006FD0B5`): the stock
    /// `RandomRanged(0, 2)` at `0x006FD0B0` still runs, then a single value
    /// replaces the jitter, a range draws `RandomRanged(low, high)` instead,
    /// and without the hook only the stock draw happens.
    #[test]
    fn phobos_rof_random_delay_replaces_the_stock_jitter_after_its_draw() {
        let ini = IniFile::from_str("[GUN]\nROF=100\nBurst=1\n");
        let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());
        let query = |delay| RofQuery {
            npatch: false,
            building_ammo: None,
            weapon: Some(&weapon),
            live: LiveParticles::default(),
            burst_index: 1,
            force_full_rearm: false,
            unit_burst_delays: None,
            house_rof: NativeF64Bits::ONE,
            ae_rof: 1.0,
            attached_rof: None,
            rof_random_delay: delay,
            rof_ability: false,
            veteran_rof: 0.8,
            occupants: None,
            bunkered: false,
            occupy_rof_multiplier: 1.0,
            bunker_rof_multiplier: 1.0,
        };

        let mut stock_rng = SimRng::new(31);
        let stock_jitter = stock_rng.next_range_u32_inclusive(0, 2) as i32;
        let mut none_rng = SimRng::new(31);
        assert_eq!(get_rof(&query(None), &mut none_rng), 100 + stock_jitter);
        assert_eq!(none_rng.native_state_hex(), stock_rng.native_state_hex());

        let mut single_rng = SimRng::new(31);
        assert_eq!(
            get_rof(&query(Some(PartialIntPair::single(5))), &mut single_rng),
            105
        );
        assert_eq!(
            single_rng.native_state_hex(),
            stock_rng.native_state_hex(),
            "a single value spends only the stock draw"
        );

        let mut range_rng = SimRng::new(31);
        let rof = get_rof(
            &query(Some(PartialIntPair {
                low: 1,
                high: 5,
                values: 2,
            })),
            &mut range_rng,
        );
        let mut expected_rng = SimRng::new(31);
        expected_rng.next_range_u32_inclusive(0, 2);
        let expected_jitter = expected_rng.next_range_i32_inclusive(1, 5);
        assert_eq!(rof, 100 + expected_jitter);
        assert_eq!(
            range_rng.native_state_hex(),
            expected_rng.native_state_hex(),
            "a range draws once more after the stock draw"
        );
    }

    /// Phobos `TechnoClass_RearmDelay_BurstDelays` (`0x006FD05E`): a
    /// `Burst.Delays=` entry answers mid-burst and spends no RNG; the full
    /// rearm path (`ForceFullRearmDelay`) skips it and draws the stock jitter.
    #[test]
    fn phobos_burst_delays_and_forced_full_rearm() {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=VEH\n[VEH]\nStrength=100\nPrimary=GUN\n\
             [WeaponTypes]\n0=GUN\n[GUN]\nDamage=1\nRange=3\nROF=100\nSpeed=100\n\
             Burst=4\nProjectile=P\nWarhead=W\nBurst.Delays=4, 7\nBurst.FireWithinSequence=yes\n\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=W\n[W]\nVerses=100%\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("rules");
        let weapon = rules.weapon("GUN").expect("GUN weapon");
        let query = |burst_index, force_full_rearm| RofQuery {
            npatch: false,
            building_ammo: None,
            weapon: Some(weapon),
            live: LiveParticles::default(),
            burst_index,
            force_full_rearm,
            unit_burst_delays: None,
            house_rof: NativeF64Bits::ONE,
            ae_rof: 1.0,
            attached_rof: None,
            rof_random_delay: Some(PartialIntPair::single(0)),
            rof_ability: false,
            veteran_rof: 0.8,
            occupants: None,
            bunkered: false,
            occupy_rof_multiplier: 1.0,
            bunker_rof_multiplier: 1.0,
        };
        let mut rng = SimRng::new(31);
        let before = rng.native_state_hex();
        assert_eq!(get_rof(&query(1, false), &mut rng), 4);
        assert_eq!(rng.native_state_hex(), before, "configured delay spends no RNG");
        assert_eq!(get_rof(&query(2, false), &mut rng), 7);
        assert_eq!(get_rof(&query(3, false), &mut rng), 7, "last entry repeats");
        assert_eq!(rng.native_state_hex(), before);

        let mut expected_rng = SimRng::new(31);
        expected_rng.next_range_u32_inclusive(0, 2);
        let mut full_rng = SimRng::new(31);
        assert_eq!(get_rof(&query(1, true), &mut full_rng), 100);
        assert_eq!(full_rng.native_state_hex(), expected_rng.native_state_hex());
    }
}
