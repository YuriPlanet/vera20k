//! Deterministic generation of a fresh non-human House BasePlan.
//!
//! This is the bounded `AI_RecalcBuildOptions` transaction only. Runtime plan
//! insertion, selection, placement, takeover, and Recenter remain separate.

use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::AiProfile;
use crate::sim::ai_buildable::{
    CountryBuildMasks, candidate_allowed, first_buildable_from_array,
    first_owner_compatible_harvester,
};
use crate::sim::base_plan::BasePlanState;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::rng::SimRng;
use crate::sim::world::TypeTechLevels;

/// VERA's bound on the nodes one count inserts into a base plan: the extra
/// refineries (`AIExtraRefineries=`/`AISlaveMinerNumber=`), Ares'
/// `AIBuildCounts=`/`AIExtraCounts=` copies and the base defenses
/// (`*BaseDefenseCounts=`). Each insertion draws once and shifts the list, so
/// a count near `i32::MAX` hangs the AI's base planning; the bound applies
/// only to these loops, and retail counts are far below it (every count
/// below it draws as before).
const BASE_PLAN_INSERT_LIMIT: i32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecalcPreflightError {
    UnknownCountry,
    MissingRefineryDifficulty,
    MissingDefenseDifficulty,
    NoBuildablePower,
}

/// VERA improvement: VERA AI's own base-defense counts for a house that
/// plays it (docs/en/vera-ai.md), ahead of its side's Ares
/// `AI.BaseDefenseCounts=` and the side-index list. `None` for Original AI.
fn defense_counts_override(rules: &RuleSet, profile: AiProfile, side_index: i32) -> Option<&[i32]> {
    rules.ai_rules(profile).vera_base_defense_counts(side_index)
}

/// Validate the directly indexed malformed-vector branches and the lookup
/// Recalc dereferences unchecked, before an MCV can be destructively removed.
/// This is a VERA-internal safety boundary: the native code performs
/// unchecked DynamicVector indexing, and pushes the null result of an empty
/// or unbuildable `[AI] BuildPower=` list into the plan and reads its type
/// index. (A null `BuildRefinery=` result is only compared, never read.)
pub(crate) fn preflight_recalc(
    rules: &RuleSet,
    country_name: &str,
    side_index: i32,
    difficulty: HouseDifficulty,
    profile: AiProfile,
    super_weapons: bool,
) -> Result<(), RecalcPreflightError> {
    rules
        .country_index(country_name)
        .ok_or(RecalcPreflightError::UnknownCountry)?;
    let bit = rules.country_owner_mask(country_name);
    let has_harvester = first_owner_compatible_harvester(rules, bit).is_some();
    let refinery_counts = if has_harvester {
        &rules.ai_extra_refineries
    } else {
        &rules.ai_slave_miner_number
    };
    // game.exe reads no refinery count (`ra2_extra_refineries`).
    if !rules.ra2() {
        refinery_counts
            .get(difficulty.table_index())
            .ok_or(RecalcPreflightError::MissingRefineryDifficulty)?;
    }

    let defense_counts = if rules.ra2() {
        Some(ra2_base_defense_counts(rules, profile, side_index))
    } else {
        defense_counts_override(rules, profile, side_index)
            .or_else(|| rules.side_base_defense_counts(side_index))
            .or(match side_index {
                0 => Some(&rules.allied_base_defense_counts[..]),
                1 => Some(&rules.soviet_base_defense_counts[..]),
                2 => Some(&rules.third_base_defense_counts[..]),
                _ => None,
            })
    };
    if defense_counts.is_some_and(|counts| counts.get(difficulty.table_index()).is_none()) {
        return Err(RecalcPreflightError::MissingDefenseDifficulty);
    }
    first_buildable_from_array(
        rules,
        &rules.build_power_types,
        country_name,
        side_index,
        super_weapons,
    )
    .ok_or(RecalcPreflightError::NoBuildablePower)?;
    Ok(())
}

/// Replace one empty House plan with native Recalc output.
///
/// gamemd-derived: `HouseClass__AI_RecalcBuildOptions @ 0x005054B0` and its
/// prerequisite helper `FUN_00505360 @ 0x00505360`. Refinery and defense
/// insertions consume the shared `ScenarioClass+0x218` ranged RNG in the
/// exact current-vector ranges described by the native body.
pub(crate) fn recalc_base_plan(
    plan: &mut BasePlanState,
    rules: &RuleSet,
    type_tech_levels: &TypeTechLevels,
    country_name: &str,
    side_index: i32,
    difficulty: HouseDifficulty,
    profile: AiProfile,
    commander: bool,
    tech_level: i32,
    super_weapons: bool,
    scenario_rng: &mut SimRng,
) {
    debug_assert!(
        preflight_recalc(
            rules,
            country_name,
            side_index,
            difficulty,
            profile,
            super_weapons
        )
        .is_ok()
    );
    let ares = rules.ares_form();

    let country = CountryBuildMasks::for_country(rules, country_name);
    let mut eligible: Vec<&ObjectType> = rules
        .building_ids
        .iter()
        .filter_map(|type_id| rules.object_in_category(ObjectCategory::Building, type_id))
        .filter(|candidate| {
            recalc_candidate_allowed(
                candidate,
                type_tech_levels,
                country,
                side_index,
                tech_level,
                super_weapons,
                rules,
            )
        })
        // NPSE AI_RecalcBuildOptions5056C1 -> C2C331 repeats the
        // eligible append, before seed selection505714 and prerequisites.
        .flat_map(|candidate| std::iter::repeat_n(candidate, planning_repeats(candidate, rules)))
        .collect();
    let mut selected = vec![false; eligible.len()];
    let mut priority: Vec<&ObjectType> = Vec::new();

    if let Some(build_const) = first_buildable_from_array(
        rules,
        rules.build_const_types(),
        country_name,
        side_index,
        super_weapons,
    ) && let Some(index) = eligible
        .iter()
        .position(|candidate| candidate.base_plan_type_index == build_const.base_plan_type_index)
    {
        selected[index] = true;
        priority.push(build_const);
    }

    let build_power = first_buildable_from_array(
        rules,
        &rules.build_power_types,
        country_name,
        side_index,
        super_weapons,
    )
    .expect("active Recalc BuildPower list resolves a buildable type");
    priority.push(build_power);

    move_eligible_seed(
        &mut eligible,
        &mut selected,
        first_buildable_from_array(
            rules,
            &rules.build_barracks_types,
            country_name,
            side_index,
            super_weapons,
        ),
        0,
    );
    move_eligible_seed(
        &mut eligible,
        &mut selected,
        first_buildable_from_array(
            rules,
            &rules.build_weapons_types,
            country_name,
            side_index,
            super_weapons,
        ),
        1,
    );

    let mut remaining = (eligible.len() as i32).wrapping_sub(1);
    while remaining > 0 {
        let pass_start_len = priority.len();
        let mut progressed = false;
        // Only an unselected GAPLUG is the stuck pass's fallback: the index
        // resets each pass (0x00505890) and only the GAPLUG name match writes
        // it (0x005058C1..0x005058CD). With none, the loop ends
        // (0x00505951..0x00505954) and buildings whose prerequisites never
        // come are left out of the plan. The pass runs to the list's end even
        // past remaining 0 (0x00505935..0x00505947); 0x005059B7 then ends it.
        let mut gaplug_fallback = None;
        for index in 0..eligible.len() {
            if selected[index] {
                continue;
            }
            let candidate = eligible[index];
            if candidate.id.eq_ignore_ascii_case("GAPLUG") {
                gaplug_fallback = Some(index);
            } else if prerequisites_satisfied(candidate, &priority[..pass_start_len], rules) {
                priority.push(candidate);
                selected[index] = true;
                remaining = remaining.wrapping_sub(1);
                progressed = true;
            }
        }
        if !progressed {
            let Some(index) = gaplug_fallback else {
                break;
            };
            priority.push(eligible[index]);
            selected[index] = true;
            remaining = remaining.wrapping_sub(1);
        }
    }

    let refinery = first_buildable_from_array(
        rules,
        &rules.build_refinery_types,
        country_name,
        side_index,
        super_weapons,
    );
    let has_harvester = first_owner_compatible_harvester(rules, country.owner_bit()).is_some();
    let duplicate_count = if rules.ra2() {
        ra2_extra_refineries(difficulty)
    } else if has_harvester {
        rules.ai_extra_refineries[difficulty.table_index()]
    } else {
        rules.ai_slave_miner_number[difficulty.table_index()].wrapping_sub(1)
    };
    // 0x005054B0 only compares the BuildRefinery result with each list
    // entry: a null one (an empty or unbuildable list) matches nothing and
    // inserts no extra refinery.
    if let Some(refinery) = refinery
        && let Some(refinery_index) = priority
            .iter()
            .take(priority.len().saturating_sub(1))
            .position(|candidate| candidate.base_plan_type_index == refinery.base_plan_type_index)
    {
        for _ in 0..duplicate_count.clamp(0, BASE_PLAN_INSERT_LIMIT) {
            let insert_after = scenario_rng.next_range_u32_inclusive(
                refinery_index as u32,
                priority.len().wrapping_sub(1) as u32,
            ) as usize;
            priority.insert(insert_after + 1, refinery);
        }
    }

    // Ares 3.0 HouseClass_GenerateAIBuildList_CountExtra 10023940 (hook
    // 0x00505C95) runs on the copied list, which still matches `priority`
    // node for node: past the yard at 0, each type's first node takes its
    // AIBuildCounts/AIExtraCounts copies for the House difficulty (+0x184),
    // each inserted at RandomRanged(i + 1, Count). The count is re-read as
    // the list grows, so inserted copies are visited (and skipped) too.
    if ares {
        let mut index = 1;
        while index < priority.len() {
            let candidate = priority[index];
            if !priority[..index]
                .iter()
                .any(|seen| seen.base_plan_type_index == candidate.base_plan_type_index)
            {
                let copies = candidate
                    .building_type_ext()
                    .ai_extra_copies(difficulty.table_index(), |low, high| {
                        scenario_rng.next_range_i32_inclusive(low, high)
                    });
                for _ in 0..copies.min(BASE_PLAN_INSERT_LIMIT) {
                    let at = scenario_rng
                        .next_range_i32_inclusive(index as i32 + 1, priority.len() as i32)
                        as usize;
                    priority.insert(at, candidate);
                }
            }
            index += 1;
        }
    }

    // Ares 3.0 HouseClass_GenerateAIBuildList_SkipManualCopy 10023BD0 (hook
    // 0x00505B58) and _FullAutoCopy 10023B10 (hook 0x00505C34, EDI = 0 into
    // `cmp ecx,edi` at 0x00505C39) copy the whole list from index 0, so a
    // list shorter than the three hand-copied seeds no longer reads past it.
    // VERA-only without Ares: native hand-copies three seeds and reads past
    // a shorter list (a country with fewer than three plannable buildings);
    // VERA copies what the list holds.
    let mut final_values = Vec::with_capacity(priority.len());
    let seeds = priority.len().min(3);
    final_values.extend(
        priority[..seeds]
            .iter()
            .map(|candidate| candidate.base_plan_type_index),
    );
    final_values.extend(
        priority[seeds..]
            .iter()
            .map(|candidate| candidate.base_plan_type_index),
    );

    // Campaign SuperWeapon buildings: Ares 3.0
    // HouseClass_GenerateAIBuildList_SWAllowed 10023B90 (hook 0x005055D8)
    // admits them in a campaign whatever the SuperWeapons option says. VERA's
    // campaign GameOptions never turn SuperWeapons off (`match_bootstrap`
    // copies only GameSpeed and BuildOffAlly), so `super_weapons` is already
    // true there.
    let mut defense_count = if rules.ra2() {
        ra2_base_defense_counts(rules, profile, side_index)[difficulty.table_index()]
    } else {
        yr_base_defense_count(rules, profile, side_index, difficulty)
    };
    // Ares 3.0 HouseClass_GenerateAIBuildList_PadWithN1 10023B30 (hook
    // 0x00505CF1, reached only past the `jle` at 0x00505CEB, so only with a
    // positive count): a list of fewer than four entries takes base defense
    // nodes (-1) at its end until it holds four, each counting as one of the
    // defenses and drawing no RNG; the count can go negative. The rest are
    // inserted as below.
    if ares && defense_count > 0 {
        while final_values.len() < 4 {
            final_values.push(-1);
            defense_count = defense_count.wrapping_sub(1);
        }
    }
    // VERA improvement: a house VERA AI's commander plays (docs/en/vera-ai.md)
    // plans its defenses after its first war factory, so its army comes
    // first; the draws stay as they are.
    let first_defense_slot = if commander {
        final_values
            .iter()
            .position(|&index| {
                rules.building_type_at(index).is_some_and(|ty| {
                    rules
                        .build_weapons_types
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&ty.id))
                })
            })
            .map_or(3, |index| index.max(3))
    } else {
        3
    };
    for _ in 0..defense_count.clamp(0, BASE_PLAN_INSERT_LIMIT) {
        let insert_after = scenario_rng
            .next_range_u32_inclusive(3, final_values.len().wrapping_sub(1) as u32)
            as usize;
        // The draw over the plan past the first war factory, spread as the
        // draw spreads over the plan past its third node.
        let last = final_values.len().saturating_sub(1);
        let insert_after = if commander && first_defense_slot > 3 && last > 3 {
            first_defense_slot
                + insert_after.saturating_sub(3) * last.saturating_sub(first_defense_slot)
                    / (last - 3)
        } else {
            insert_after
        };
        // The draw's bounds swap for a list of three or fewer, where native
        // inserts past the vector's end; VERA appends there.
        final_values.insert((insert_after + 1).min(final_values.len()), -1);
    }

    plan.rebuild(final_values);
}

/// The NPSE per-type `[BuildingTypes] AIPlanningCount=` count of collection
/// nodes the candidate contributes, `1` for the stock single node. The
/// extension constructor zeroes the field (`0xC3039B`) and the reader stores
/// the `ReadInt` result through `al` (`0xC2E223..0xC2E237`). The loop's
/// byte CMP/JL (`0xC2C35A..0xC2C361`) is signed, so 0 and high-bit counts
/// keep one entry. Source: author-linked NPSE 2.0 #359 release.
fn planning_repeats(candidate: &ObjectType, rules: &RuleSet) -> usize {
    if rules.npatch() {
        (candidate.ai_planning_count as i8).max(1) as usize
    } else {
        1
    }
}

/// gamemd's base defense count, Ares' side list first.
fn yr_base_defense_count(
    rules: &RuleSet,
    profile: AiProfile,
    side_index: i32,
    difficulty: HouseDifficulty,
) -> i32 {
    match defense_counts_override(rules, profile, side_index)
        .or_else(|| rules.side_base_defense_counts(side_index))
    {
        Some(counts) => counts.get(difficulty.table_index()).copied().unwrap_or(0),
        None => match side_index {
            0 => rules.allied_base_defense_counts[difficulty.table_index()],
            1 => rules.soviet_base_defense_counts[difficulty.table_index()],
            2 => rules.third_base_defense_counts[difficulty.table_index()],
            _ => 0,
        },
    }
}

/// game.exe's base defense counts (`0x004EF8B5`, `0x004EFFDD..0x004EFFF3`):
/// `SovietBaseDefenseCounts=` for side 1, `AlliedBaseDefenseCounts=` for
/// every other side. A house that plays VERA AI takes VERA AI's list for
/// the side game.exe reads, never the third side's (docs/en/vera-ai.md).
fn ra2_base_defense_counts(rules: &RuleSet, profile: AiProfile, side_index: i32) -> &[i32] {
    let side = if side_index == 1 { 1 } else { 0 };
    defense_counts_override(rules, profile, side).unwrap_or(if side == 1 {
        &rules.soviet_base_defense_counts
    } else {
        &rules.allied_base_defense_counts
    })
}

/// game.exe's extra refineries (`0x004EFD7A..0x004EFD88`): `2 - difficulty`,
/// read from no key, harvester or not.
fn ra2_extra_refineries(difficulty: HouseDifficulty) -> i32 {
    2 - difficulty.table_index() as i32
}

fn recalc_candidate_allowed(
    candidate: &ObjectType,
    type_tech_levels: &TypeTechLevels,
    country: CountryBuildMasks,
    side_index: i32,
    tech_level: i32,
    super_weapons: bool,
    rules: &RuleSet,
) -> bool {
    candidate_allowed(candidate, country, side_index, super_weapons, rules)
        && candidate.ai_build_this
        && type_tech_levels.get(candidate) <= tech_level
}

fn move_eligible_seed<'a>(
    eligible: &mut Vec<&'a ObjectType>,
    selected: &mut [bool],
    seed: Option<&'a ObjectType>,
    target: usize,
) {
    let Some(seed) = seed else {
        return;
    };
    let Some(source) = eligible
        .iter()
        .position(|candidate| candidate.base_plan_type_index == seed.base_plan_type_index)
    else {
        return;
    };
    if target >= eligible.len() {
        return;
    }
    eligible.swap(source, target);
    let target_selected = selected[target];
    selected[source] = target_selected;
    selected[target] = false;
}

/// `HouseClass @ 0x00505360`: every `Prerequisite=` of `candidate` is among
/// `present`, a group through any type of its `[AI]` list (`POWER` BuildPower
/// `Rules+0x8C8`, `FACTORY` BuildWeapons `+0x938`, `BARRACKS` BuildBarracks
/// `+0x900`, `RADAR` BuildRadar `+0xA34`, `TECH` BuildTech `+0x91C`, `PROC`
/// BuildRefinery `+0x8E4`; jump table `0x0050548C`). Recalc passes the types
/// it has planned; the base defense choice the house's own building types.
/// Ares 3.0 replaces the body (hook 0x505360 -> 10024520) with
/// `PrerequisitesListed @ 10021C50`: any one of the type's prerequisite lists
/// (`ObjectType::ares_prerequisite_lists`) fully among `present`.
pub(crate) fn prerequisites_satisfied(
    candidate: &ObjectType,
    present: &[&ObjectType],
    rules: &RuleSet,
) -> bool {
    let ares = rules.ares_form();
    let listed = |entry: &Prerequisite| {
        if ares && let Some(group) = rules.ares_prerequisite_group(*entry) {
            // Ares3.0 hook505360 -> ListContainsAll10008370 inspects only
            // immediate building members. Runtime alternates are unread;
            // a negative member code cannot match a BuildingType index.
            return group.members().iter().any(|member| match *member {
                Prerequisite::Building(index) => {
                    present.iter().any(|ty| ty.base_plan_type_index == index)
                }
                Prerequisite::Group(_) | Prerequisite::GenericGroup(_) => false,
            });
        }
        match *entry {
            Prerequisite::Building(index) => {
                present.iter().any(|ty| ty.base_plan_type_index == index)
            }
            Prerequisite::Group(group) => {
                let family = match group {
                    PrerequisiteGroup::Power => &rules.build_power_types,
                    PrerequisiteGroup::Factory => &rules.build_weapons_types,
                    PrerequisiteGroup::Barracks => &rules.build_barracks_types,
                    PrerequisiteGroup::Radar => &rules.build_radar_types,
                    PrerequisiteGroup::Tech => &rules.build_tech_types,
                    PrerequisiteGroup::Proc => &rules.build_refinery_types,
                };
                present.iter().any(|ty| {
                    family
                        .iter()
                        .any(|type_id| type_id.eq_ignore_ascii_case(&ty.id))
                })
            }
            Prerequisite::GenericGroup(_) => false,
        }
    };
    if ares {
        candidate
            .ares_prerequisite_lists()
            .any(|list| list.iter().all(&listed))
    } else {
        candidate.prerequisite.iter().all(&listed)
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "base_plan_generation_ares_tests.rs"]
mod ares_tests;

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::base_plan::BasePlanNode;

    fn planner_rules(
        harvester_list: &str,
        harvester_owner: &str,
        extra_refineries: &str,
        slave_miners: &str,
        allied_defenses: &str,
        soviet_defenses: &str,
        third_defenses: &str,
        extra_registry: &str,
        extra_sections: &str,
    ) -> RuleSet {
        let text = format!(
            "[General]\n\
             HarvesterUnit={harvester_list}\n\
             AIExtraRefineries={extra_refineries}\n\
             AISlaveMinerNumber={slave_miners}\n\
             AlliedBaseDefenseCounts={allied_defenses}\n\
             SovietBaseDefenseCounts={soviet_defenses}\n\
             ThirdBaseDefenseCounts={third_defenses}\n\
             [AI]\n\
             BuildConst=CON\nBuildPower=POW\nBuildRefinery=REF\n\
             BuildBarracks=BAR\nBuildWeapons=WEAP\nBuildRadar=RAD\nBuildTech=TECH\n\
             [Countries]\n0=Americans\n1=Russians\n2=YuriCountry\n\
             [Sides]\nAllied=Americans\nSoviet=Russians\nThird=YuriCountry\n\
             [Americans]\nSide=Allied\n[Russians]\nSide=Soviet\n[YuriCountry]\nSide=Third\n\
             [VehicleTypes]\n0=HARV\n[HARV]\nOwner={harvester_owner}\nStrength=1\n\
             [BuildingTypes]\n0=CON\n1=POW\n2=REF\n3=BAR\n4=WEAP\n5=RAD\n6=TECH\n{extra_registry}\n\
             [CON]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=yes\nTechLevel=1\nFoundation=1x1\n\
             [POW]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=yes\nTechLevel=1\nFoundation=1x1\n\
             [REF]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=yes\nTechLevel=1\nFoundation=1x1\n\
             [BAR]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=yes\nTechLevel=1\nFoundation=1x1\n\
             [WEAP]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=yes\nTechLevel=1\nFoundation=1x1\n\
             [RAD]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=no\nFoundation=1x1\n\
             [TECH]\nOwner=Americans,Russians,YuriCountry\nAIBuildThis=no\nFoundation=1x1"
        );
        let mut ini = IniFile::from_str(&text);
        ini.merge(&IniFile::from_str(extra_sections));
        RuleSet::from_ini(&ini).expect("planner fixture")
    }

    fn basic_rules(extra_registry: &str, extra_sections: &str) -> RuleSet {
        planner_rules(
            "HARV",
            "Americans,Russians,YuriCountry",
            "0,0,0",
            "1,1,1",
            "0,0,0",
            "0,0,0",
            "0,0,0",
            extra_registry,
            extra_sections,
        )
    }

    fn generated_values(
        rules: &RuleSet,
        country: &str,
        side: i32,
        difficulty: HouseDifficulty,
        seed: u64,
    ) -> (BasePlanState, SimRng) {
        generated_values_for(rules, country, side, difficulty, AiProfile::Original, seed)
    }

    fn generated_values_for(
        rules: &RuleSet,
        country: &str,
        side: i32,
        difficulty: HouseDifficulty,
        profile: AiProfile,
        seed: u64,
    ) -> (BasePlanState, SimRng) {
        let mut plan = BasePlanState::default();
        plan.set_percent_built_for_test(37);
        plan.set_nodes_for_test(vec![BasePlanNode {
            type_or_control: 99,
            packed_cell: 4,
            filled: true,
            retry_count: 8,
        }]);
        let mut rng = SimRng::new(seed);
        recalc_base_plan(
            &mut plan,
            rules,
            &TypeTechLevels::default(),
            country,
            side,
            difficulty,
            profile,
            false,
            10,
            true,
            &mut rng,
        );
        (plan, rng)
    }

    fn values(plan: &BasePlanState) -> Vec<i32> {
        plan.nodes()
            .iter()
            .map(|node| node.type_or_control)
            .collect()
    }

    /// game.exe's plan (`0x004EF890`) inserts `2 - difficulty` extra
    /// refineries whatever `AIExtraRefineries=` says (`0x004EFD7A..
    /// 0x004EFD88`) and counts a side other than 1 as Allied
    /// (`0x004EFFDD..0x004EFFF3`): no `ThirdBaseDefenseCounts=`.
    #[test]
    fn ra2_plans_two_minus_difficulty_refineries_and_allied_defenses_for_side_two() {
        let mut rules = planner_rules(
            "HARV",
            "Americans,Russians,YuriCountry",
            "0,0,0",
            "1,1,1",
            "0,0,0",
            "0,0,0",
            "3,3,3",
            "",
            "",
        );
        let reference = rules.object("REF").unwrap().base_plan_type_index;
        let counts = |rules: &RuleSet, difficulty| {
            let (plan, _) = generated_values(rules, "YuriCountry", 2, difficulty, 7);
            let values = values(&plan);
            let count = |value| values.iter().filter(|&&node| node == value).count();
            (count(reference), count(-1))
        };
        assert_eq!(counts(&rules, HouseDifficulty::Hard), (1, 3));
        rules.set_ra2_for_test(true);
        assert_eq!(counts(&rules, HouseDifficulty::Hard), (3, 0));
        assert_eq!(counts(&rules, HouseDifficulty::Easy), (1, 0));
    }

    /// In RA2 Mode a house that plays VERA AI takes VERA AI's defense count
    /// for the side game.exe reads: Allied for side 2, never the third
    /// side's.
    #[test]
    fn ra2_vera_ai_counts_defenses_for_game_exes_sides() {
        let mut rules = planner_rules(
            "HARV",
            "Americans,Russians,YuriCountry",
            "0,0,0",
            "1,1,1",
            "0,0,0",
            "0,0,0",
            "3,3,3",
            "",
            "",
        );
        rules.set_ra2_for_test(true);
        let vera = rules.ai_rules(AiProfile::Vera);
        let normal = HouseDifficulty::Normal.table_index();
        let allied = vera.vera_base_defense_counts(0).unwrap()[normal];
        assert_ne!(allied, vera.vera_base_defense_counts(2).unwrap()[normal]);
        let defenses = |profile| {
            let (plan, _) = generated_values_for(
                &rules,
                "YuriCountry",
                2,
                HouseDifficulty::Normal,
                profile,
                7,
            );
            values(&plan).iter().filter(|&&node| node == -1).count()
        };
        assert_eq!(defenses(AiProfile::Original), 0);
        assert_eq!(defenses(AiProfile::Vera), allied as usize);
    }

    /// In YR a house that plays VERA AI takes VERA AI's defense count ahead
    /// of its side's Ares `AI.BaseDefenseCounts=`; Original AI takes the Ares
    /// list, and retail's own `*BaseDefenseCounts=` is not consulted for
    /// either.
    #[test]
    fn yr_vera_ai_counts_defenses_ahead_of_ares_side_counts() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = planner_rules(
            "HARV",
            "Americans,Russians,YuriCountry",
            "0,0,0",
            "1,1,1",
            "1,1,1",
            "4,4,4",
            "7,7,7",
            "",
            "[Allied]\nAI.BaseDefenseCounts=2,2,2\n\
             [Soviet]\nAI.BaseDefenseCounts=5,5,5\n\
             [Third]\nAI.BaseDefenseCounts=8,8,8\n",
        );
        assert_eq!(
            rules.side_base_defense_counts(0),
            Some(&[2, 2, 2][..]),
            "the fixture must read Ares' side counts"
        );
        let normal = HouseDifficulty::Normal;
        for (side, original, vera) in [(0, 2, 22), (1, 5, 24), (2, 8, 24)] {
            assert_eq!(
                yr_base_defense_count(&rules, AiProfile::Original, side, normal),
                original,
                "side {side} Original AI"
            );
            assert_eq!(
                yr_base_defense_count(&rules, AiProfile::Vera, side, normal),
                vera,
                "side {side} VERA AI"
            );
        }
        let defenses = |profile| {
            let (plan, _) = generated_values_for(&rules, "Americans", 0, normal, profile, 7);
            values(&plan).iter().filter(|&&node| node == -1).count()
        };
        assert_eq!(defenses(AiProfile::Original), 2);
        assert_eq!(defenses(AiProfile::Vera), 22);
    }

    /// game.exe's FirstBuildableFromArray (`0x004EF600`) refuses a type
    /// whose super weapon the shell turned off even when it is `[AI]
    /// BuildTech=`, which gamemd lets through.
    #[test]
    fn ra2_lets_no_build_tech_super_weapon_through_with_super_weapons_off() {
        let mut rules = basic_rules(
            "",
            "[TECH]\nSuperWeapon=SW\n[SuperWeaponTypes]\n0=SW\n[SW]\nDisableableFromShell=yes\n",
        );
        let tech = rules.object("TECH").unwrap().clone();
        let country = CountryBuildMasks::for_country(&rules, "Americans");
        assert!(candidate_allowed(&tech, country, 0, false, &rules));
        rules.set_ra2_for_test(true);
        assert!(!candidate_allowed(&tech, country, 0, false, &rules));
        assert!(candidate_allowed(&tech, country, 0, true, &rules));
    }

    /// A defense count past VERA's bound inserts only the bound: one more
    /// than the bound plans the same nodes as the bound itself.
    #[test]
    fn a_huge_base_defense_count_inserts_only_the_bound() {
        let defenses = |count: i32| {
            let counts = format!("{count},{count},{count}");
            let rules = planner_rules(
                "HARV",
                "Americans,Russians,YuriCountry",
                "0,0,0",
                "1,1,1",
                &counts,
                "0,0,0",
                "0,0,0",
                "",
                "",
            );
            let (plan, _) = generated_values(&rules, "Americans", 0, HouseDifficulty::Normal, 7);
            values(&plan).iter().filter(|&&value| value == -1).count()
        };
        let limit = BASE_PLAN_INSERT_LIMIT;
        assert_eq!(defenses(limit + 1), limit as usize);
    }

    /// Ares 10023B30 (hook 0x505CF1): a three-node list takes its first base
    /// defense as a fourth node without a draw; the second then has the one
    /// slot `RandomRanged(3, 3)`, which draws nothing either. Stock draws
    /// `RandomRanged(3, 2)` for the first.
    #[test]
    fn ares_short_plan_pads_defense_nodes_without_drawing() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nHarvesterUnit=HARV\nAIExtraRefineries=0,0,0\n\
             AISlaveMinerNumber=1,1,1\nAlliedBaseDefenseCounts=2,2,2\n\
             SovietBaseDefenseCounts=0,0,0\nThirdBaseDefenseCounts=0,0,0\n\
             [AI]\nBuildConst=CON\nBuildPower=POW\nBuildRefinery=REF\n\
             BuildBarracks=REF\nBuildWeapons=REF\nBuildRadar=REF\nBuildTech=REF\n\
             [Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n\
             [VehicleTypes]\n0=HARV\n[HARV]\nOwner=Americans\nStrength=1\n\
             [BuildingTypes]\n0=CON\n1=POW\n2=REF\n\
             [CON]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\n\
             [POW]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\n\
             [REF]\nOwner=Americans\nAIBuildThis=no\nTechLevel=1\n",
        ))
        .unwrap();
        let (plan, rng) =
            generated_values(&rules, "Americans", 0, HouseDifficulty::Normal, 0x505CF1);
        let con = rules.object("CON").unwrap().base_plan_type_index;
        let pow = rules.object("POW").unwrap().base_plan_type_index;
        assert_eq!(values(&plan), [con, pow, pow, -1, -1]);
        assert_eq!(rng.logical_state(), SimRng::new(0x505CF1).logical_state());
    }

    /// NPSE C2C331..C2C367 repeats the eligible vector before the
    /// construction-yard seed marks its first entry selected (505714).
    #[test]
    fn ai_planning_count_keeps_counted_seed_candidates() {
        let rules = basic_rules(
            "7=COUNTED\n",
            "[COUNTED]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nAIPlanningCount=2\n[AI]\nBuildConst=COUNTED\n",
        );
        assert!(rules.npatch(), "the authored key turns NPatch on");
        assert_eq!(rules.object("COUNTED").unwrap().ai_planning_count, 2);
        let (plan, _) = generated_values(&rules, "Americans", 0, HouseDifficulty::Normal, 17);
        let index = rules.object("COUNTED").unwrap().base_plan_type_index;
        assert_eq!(
            values(&plan)
                .iter()
                .filter(|value| **value == index)
                .count(),
            2
        );
    }

    /// ReadInt stores AL at C2E237, but the loop's byte CMP/JL at
    /// C2C35A..C2C361 is signed: a high-bit count does not repeat.
    #[test]
    fn ai_planning_count_uses_the_native_signed_byte_boundary() {
        let rules = basic_rules(
            "7=TEST\n",
            "[TEST]\nOwner=Americans\nAIBuildThis=yes\nTechLevel=1\nAIPlanningCount=128\n",
        );
        let (plan, _) = generated_values(&rules, "Americans", 0, HouseDifficulty::Normal, 17);
        let index = rules.object("TEST").unwrap().base_plan_type_index;
        assert_eq!(
            values(&plan)
                .iter()
                .filter(|value| **value == index)
                .count(),
            1
        );
    }

    #[test]
    fn recalc_seeds_and_selected_byte_moves_match_native_order() {
        let rules = basic_rules("", "");
        let (plan, rng) = generated_values(&rules, "Americans", 0, HouseDifficulty::Hard, 9);
        assert_eq!(values(&plan), [0, 1, 3, 4, 2, 1]);
        assert_eq!(plan.percent_built(), 37);
        assert!(
            plan.nodes()
                .iter()
                .all(|node| { node.packed_cell == 0 && !node.filled && node.retry_count == 0 })
        );
        assert_eq!(rng.logical_state(), SimRng::new(9).logical_state());
    }

    #[test]
    fn recalc_prerequisites_cover_families_explicit_identity_and_pass_boundary() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPrerequisitePower=POW\nPrerequisiteFactory=WEAP\n\
             PrerequisiteBarracks=BAR\nPrerequisiteRadar=RAD\nPrerequisiteTech=TECH\nPrerequisiteProc=REF\n\
             [AI]\nBuildPower=POW\nBuildWeapons=WEAP\nBuildBarracks=BAR\n\
             BuildRadar=RAD\nBuildTech=TECH\nBuildRefinery=REF\n\
             [BuildingTypes]\n0=CON\n1=POW\n2=REF\n3=BAR\n4=WEAP\n5=RAD\n6=TECH\n\
             7=EXPLICIT\n8=ALLREQ\n9=A\n10=B\n\
             [EXPLICIT]\nOwner=Americans\nFoundation=1x1\n\
             [ALLREQ]\nOwner=Americans\nPrerequisite=POWER,FACTORY,BARRACKS,RADAR,TECH,PROC,EXPLICIT\nFoundation=1x1\n\
             [A]\nOwner=Americans\nFoundation=1x1\n\
             [B]\nOwner=Americans\nPrerequisite=A\nFoundation=1x1\n",
        )).unwrap();
        let get = |id| {
            rules
                .object_in_category(ObjectCategory::Building, id)
                .unwrap()
        };
        let present = ["POW", "WEAP", "BAR", "RAD", "TECH", "REF", "EXPLICIT"].map(get);
        assert!(prerequisites_satisfied(get("ALLREQ"), &present, &rules));

        let mut priority = vec![get("CON"), get("POW")];
        let pass_start_len = priority.len();
        priority.push(get("A"));
        assert!(
            !prerequisites_satisfied(get("B"), &priority[..pass_start_len], &rules),
            "an earlier same-pass append is invisible"
        );
        assert!(prerequisites_satisfied(get("B"), &priority, &rules));
    }

    /// No building passes the House TechLevel, so the list is the power plant
    /// alone: shorter than the three seeds, with base defenses to insert.
    /// (Ares pads such a list to four with defense nodes instead.)
    #[test]
    fn recalc_survives_a_list_shorter_than_its_three_seeds() {
        let rules = planner_rules(
            "HARV",
            "Americans,Russians,YuriCountry",
            "0,0,0",
            "1,1,1",
            "2,2,2",
            "2,2,2",
            "2,2,2",
            "",
            "",
        );
        let mut plan = BasePlanState::default();
        let mut rng = SimRng::new(7);
        recalc_base_plan(
            &mut plan,
            &rules,
            &TypeTechLevels::default(),
            "Americans",
            0,
            HouseDifficulty::Hard,
            AiProfile::Original,
            false,
            i32::MIN,
            true,
            &mut rng,
        );
        let values = values(&plan);
        assert_eq!(values.len(), 3, "{values:?}");
        assert_eq!(values.iter().filter(|value| **value == -1).count(), 2);
    }
}
