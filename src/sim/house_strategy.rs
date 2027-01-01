//! A computer house's strategy tick (`HouseClass::AI_Building_Strategy @
//! 0x004FD500`), the IHouse `Fire_Sale @ 0x005013A0` and `All_To_Hunt @
//! 0x00501400` it calls, and the anger nodes it shares with the rest of the
//! house.
//!
//! Native owner: `HouseClass`. `HouseClass::Update` (`0x004F8FBE..0x004F9032`),
//! after the defeat gate and before the building choice, runs Strategy for a
//! house that is neither human-controlled nor `MultiplayPassive=` once its
//! timer (`+0x5634`/`+0x563C`) has expired, and restarts the timer with the
//! delay Strategy returns: `RandomRanged(1, 7) + 105` on the Scenario stream
//! (`0x004FD913..0x004FD928`), Strategy's only draw of its own. The
//! constructor leaves the timer expired, so every computer house draws at its
//! first update, and a defeated one keeps drawing.
//!
//! Strategy, in order:
//! 1. The enemy search (`0x004FD538..0x004FD71E`), in a nonzero game mode for
//!    a house without an enemy (`+0x5600 == -1`) that is not passive and has
//!    a base centre ([`HouseState::base_origin`]). It reads every candidate's
//!    centre from the searching house itself (`0x004FD635..0x004FD657`), so
//!    all distances are zero and the first house in HouseClass::Array that is
//!    not the house, not passive and not defeated takes one anger point,
//!    ally or not. The anger rescan ([`update_anger_nodes`]) picks the enemy.
//!    Original RA2 (game.exe `0x004E8990`) reads each candidate's own centre
//!    coordinate, so the strictly nearest one takes the point, ally or not
//!    ([`ra2_nearest_peer`]); a house without a centre has none (no
//!    alternate centre there).
//!    Fix Original Gameplay Bugs
//!    ([`RuleSet::fixes_original_ai_enemy_search`]), for every computer
//!    house: the three reads (`0x004FD63A`, `0x004FD649`, `0x004FD651`) take
//!    the candidate's centre, so the strictly nearest house takes the point
//!    ([`yr_nearest_peer`]), and in both modes the search passes the house's
//!    allies, which the rescan never takes as the enemy. When every
//!    candidate is an ally the original's choice stands. Ties and
//!    Computer_Paranoid stay as the original has them.
//!    Its own per-house timer (`+0x5640`/`+0x5648`) starts from
//!    `AIHateDelays[difficulty]` during non-campaign Post_Map_Init
//!    (`0x00686A12..0x00686A2B`); Strategy never restarts it.
//! 2. A defeated enemy's anger is cancelled and the enemy forgotten
//!    (`0x004FD723..0x004FD772`).
//! 3. AI_TryFireSW (`0x005098F0`, `superweapon::ai_fire`) in a nonzero game
//!    mode or from `[IQ] SuperWeapons=` (`0x004FD77C..0x004FD79B`): the
//!    house fires its charged superweapons.
//! 4. The emergency block
//!    ([`crate::sim::house_state::HouseStrategyEmergencyState::advance`]);
//!    state four sells everything and sends everyone hunting.
//! 5. In a nonzero game mode, a house outside state three with no live
//!    building whose type has `Factory=` sells everything and sends everyone
//!    hunting as well (`0x004FD879..0x004FD904`); in original RA2 only one
//!    with a tracked building (game.exe `0x004E8C53..0x004E8CD4`, `+0x230`);
//!    then a house that must
//!    rebuild its economy (Check_Build_Need, asked first) runs
//!    Manage_Build_Queue (`sim::ai_build_need`). Phobos
//!    `[General] AIFireSale=`/`AIAllToHunt=` gate only these two last-legs
//!    calls; `AIFireSaleDelay=` arms a per-house timer on the first reach.
//!    VERA: a computer that plays for a player who may come back
//!    ([`HouseState::player_may_return`]) doesn't give their base up: it
//!    neither sells everything nor sends everyone hunting, here or in step 4.
//!
//! Evidence: `tools/ai_strategy_oracle.py` runs the Update block, whole
//! Strategy with the original UpdateAngerNodes, Fire_Sale and All_To_Hunt;
//! `house_strategy_tests.rs` replays every row.
//!
//! All_To_Hunt draws nothing itself. The damage its Dominator arm deals
//! ([`all_to_hunt`]) goes through the shared ReceiveDamage receiver, where a
//! kill's random draws, anims and detach run as for any other damage.
//! The All-To-Hunt latch is consumed by the shared greatest_threat candidate
//! scoring (`TechnoClass::Evaluate_Candidate @ 0x006F8765`).
//!
//! RESIDUALS:
//! - The own-coordinate test against the empty coordinate
//!   (`0x004FD5B9..0x004FD5E5`) is dormant: no cell's coordinate is zero.

use crate::sim::world::FrameEffects;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::module_claims;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::{SellOrder, sell_back};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::Simulation;

/// `0x004FD918..0x004FD928`: `RandomRanged(1, 7) + 105`.
const RESCHEDULE_BASE_FRAMES: i32 = 105;
/// `HouseClass::Update @ 0x004F8FBE..0x004F9032`: a computer house whose
/// Strategy timer has expired runs [`building_strategy`], and the timer
/// restarts at this frame with the delay it returns.
pub(crate) fn update_strategy(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session.binary_frame() as i32;
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    let phobos_delay = phobos_ai_super_weapon_delay(rules);
    if house.strategy_timer().expired(frame) {
        if house.is_controlled_by_human(sim.session.rule_policy()) {
            // Ares4F9004 hook10034CD0 calls AI_TryFireSW for humans, after
            // the existing strategy timer gate, without restarting that timer.
            if rules.ares_form() {
                crate::sim::superweapon::ai_fire::try_fire(
                    sim,
                    rules,
                    owner,
                    registry,
                    frame_effects,
                );
            }
        } else if !house.multiplay_passive() {
            let delay = building_strategy(sim, rules, owner, registry, frame_effects);
            if let Some(house) = sim.houses.get_mut(&owner) {
                house.restart_strategy_timer(frame, delay);
            }
        }
    }
    if let Some(delay) = phobos_delay {
        phobos_ai_super_weapon_update(sim, rules, owner, registry, frame_effects, delay);
    }
}

/// Phobos `[General] AISuperWeaponDelay=`: `Some` replaces the stock
/// 106..112 frame Strategy cadence for computer superweapon checks.
pub(crate) fn phobos_ai_super_weapon_delay(rules: &RuleSet) -> Option<i32> {
    rules
        .phobos()
        .then_some(rules.general.phobos_ai_super_weapon_delay)
        .flatten()
}

/// Phobos `HouseClass_AI_Superweapons @ 0x4F9038`: with the key set, every
/// non-human, non-neutral house gets a per-house delay timer; when it has
/// time left the frame is skipped, otherwise it restarts and calls
/// `AI_TryFireSW` (subject to the campaign/IQ gate). A delay of zero or less
/// never blocks the frame.
fn phobos_ai_super_weapon_update(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    delay: i32,
) {
    let frame = sim.session.binary_frame() as i32;
    let Some(house) = sim.houses.get_mut(&owner) else {
        return;
    };
    if house.is_controlled_by_human(sim.session.rule_policy()) || house.multiplay_passive() {
        return;
    }
    if delay > 0 {
        if house.phobos_ai_super_weapon_timer().has_time_left(frame) {
            return;
        }
        house.start_phobos_ai_super_weapon_timer(frame, delay);
    }
    if !sim.session.uses_campaign_world()
        || sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.current_iq() >= rules.general.iq_super_weapons)
    {
        crate::sim::superweapon::ai_fire::try_fire(sim, rules, owner, registry, frame_effects);
    }
}

/// Phobos `HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`:
/// `AIBiasSpawnCell=yes` re-centres the base on the living Construction Yard
/// nearest the house's spawn waypoint when it has more than one, outside a
/// campaign. Distances compare squared against native's `131072.0` start, so a
/// yard farther than that leaves the centre alone.
fn bias_base_center_to_spawn(sim: &mut Simulation, rules: &RuleSet, owner: InternedId) {
    // `SessionClass::IsCampaign` never biases: a campaign world keeps the
    // authored centre. A multiplayer or skirmish admission does not.
    if !rules.phobos() || !rules.general.ai_bias_spawn_cell || sim.session.uses_campaign_world() {
        return;
    }
    // `0x4FD530` jumps to `0x4FD723` while the enemy-search timer runs, so the
    // centre check at `0x4FD538` is reached only once it expires.
    let frame = sim.session.binary_frame() as i32;
    if !sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.enemy_search_timer().expired(frame))
    {
        return;
    }
    // `HouseClass::GetSpawnPosition`: the start-slot table the launch built
    // (``SessionClass`` state, saved and hashed); a house without a start
    // answers the native -1.
    let Some(waypoint) = sim
        .session
        .start_slot_houses()
        .iter()
        .find_map(|(&slot, &house)| (house == owner).then_some(slot))
    else {
        return;
    };
    let Ok(waypoint) = i32::try_from(waypoint) else {
        return;
    };
    let Some((cx, cy)) = sim.session.waypoint_cell(waypoint) else {
        return;
    };
    let (Ok(cx), Ok(cy)) = (u16::try_from(cx), u16::try_from(cy)) else {
        return;
    };
    let mut yards = 0usize;
    let mut nearest: Option<(u16, u16)> = None;
    let mut nearest_distance = 131_072_i64;
    for &id in sim
        .substrate
        .entities
        .owned_ids(owner, EntityCategory::Structure)
    {
        let Some((entity, core)) = sim.substrate.entities.get_with_core(id) else {
            continue;
        };
        let status = core.status();
        // `ConYards` holds `BuildingClass` objects; a unit whose type carries
        // `ConstructionYard=` is not one of them.
        if !status.is_object_alive() || status.in_limbo() {
            continue;
        }
        let Some(ty) = sim.interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if !ty.construction_yard {
            continue;
        }
        yards += 1;
        // Native's nearest pick repeats `Health > 0` on top of the vector's
        // alive, non-limbo entries.
        if !core.is_alive() {
            continue;
        }
        let (rx, ry) = (entity.position.rx(), entity.position.ry());
        let dx = i64::from(rx) - i64::from(cx);
        let dy = i64::from(ry) - i64::from(cy);
        let distance = dx * dx + dy * dy;
        if distance < nearest_distance {
            nearest_distance = distance;
            nearest = Some((rx, ry));
        }
    }
    if yards <= 1 {
        return;
    }
    // Native keeps the spawn cell itself when the nearest yard is farther than
    // the 131072-squared start or stands on it.
    if let Some(cell) = nearest
        && cell != (cx, cy)
        && let Some(house) = sim.houses.get_mut(&owner)
    {
        house.set_base_center(cell);
        house.anchor_base_plan(cell);
    }
}

/// `HouseClass::AI_Building_Strategy @ 0x004FD500` for an existing house:
/// the module doc's steps; returns the timer's next delay.
fn building_strategy(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let policy = sim.session.rule_policy();
    // Phobos `HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`, ahead
    // of the enemy search.
    bias_base_center_to_spawn(sim, rules, owner);
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        rules.ares_form(),
        NearestEnemy::of(rules, sim.map.resolved_terrain.as_ref()),
        rules.ra2(),
        NearestEnemy::fixed_search(rules, sim.map.resolved_terrain.as_ref()),
    );
    forget_defeated_enemy(
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        policy,
        rules.ares_form(),
        NearestEnemy::of(rules, sim.map.resolved_terrain.as_ref()),
    );
    // `0x004FD77C..0x004FD79B`: a signed IQ (`+0x24C`) compare.
    // Phobos 0x4FD77C skips this stock superweapon process entirely when
    // `[General] AISuperWeaponDelay=` is set; the per-frame hook above owns it.
    if phobos_ai_super_weapon_delay(rules).is_none()
        && (policy.runs_ai_strategy()
            || sim
                .houses
                .get(&owner)
                .is_some_and(|house| house.current_iq() >= rules.general.iq_super_weapons))
    {
        crate::sim::superweapon::ai_fire::try_fire(sim, rules, owner, registry, frame_effects);
    }

    // Available_Money (IHouse vt+0x18) is a pure read; the block's second
    // query sees the same value.
    let money = crate::sim::credit_income::available_money(&sim.houses, owner);
    let frame = sim.session.binary_frame() as i32;
    let emergency = sim
        .houses
        .get_mut(&owner)
        .is_some_and(|house| house.strategy_emergency_mut().advance(frame, || money));
    // Let the commander weigh recovery and sell in stages. The standard
    // emergency action cancels even productive queues and disbands the army.
    let directs_collapse = sim.houses.get(&owner).is_some_and(|house| {
        house.plays_commander()
            && house
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|t| t.next_gen)
    }) && [
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    ]
    .into_iter()
    .all(|domain| !module_claims(&sim.houses, &sim.ext_modules, owner, domain));
    // VERA: a base its player may come back to is not the computer's to give up.
    let holds_out = directs_collapse
        || sim
            .houses
            .get(&owner)
            .is_some_and(HouseState::player_may_return);
    if emergency && !holds_out {
        sell_off_and_hunt(sim, rules, owner, "state four", registry, frame_effects);
    }

    // `0x004FD848..0x004FD911`: urgency slot 0 is the missing factory (4),
    // slot 1 Check_Build_Need's answer (0 or 1), both asked before either
    // acts; from level 4 down, slot 0's sells off and hunts and slot 1's
    // runs Manage_Build_Queue. Original RA2 (game.exe `0x004E8C53..0x004E8CD4`)
    // sets slot 0 only for a house with a tracked building (`+0x230`, the
    // `+0x2F0` here), and asks the same again before it sells and hunts.
    let no_factory = !holds_out
        && policy.runs_ai_strategy()
        && sim.houses.get(&owner).is_some_and(|house| {
            house.strategy_emergency().mode() != 3
                && (!rules.ra2() || house.tracking().buildings() >= 1)
        })
        && !has_live_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        )
        && !commander_has_live_mcv(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        );
    let build_need = policy.runs_ai_strategy()
        && !sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.commander_last_stand())
        && crate::sim::ai_build_need::check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            rules,
            owner,
        );
    if no_factory {
        last_legs_actions(sim, rules, owner, registry, frame_effects);
    }
    // VERA: a Wasm module that claimed `Production` manages the build
    // queue instead (RFC 0001 6i, `sim::ext_modules::claims`).
    if build_need
        && !module_claims(
            &sim.houses,
            &sim.ext_modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
        )
    {
        crate::sim::ai_build_need::manage_build_queue(sim, rules, owner, registry, frame_effects);
    }

    sim.scenario_rng
        .next_range_i32_inclusive(1, 7)
        .wrapping_add(RESCHEDULE_BASE_FRAMES)
}

/// IHouse Fire_Sale (vt+0x34) then All_To_Hunt (vt+0x38).
fn sell_off_and_hunt(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    why: &str,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    log::debug!(
        "{} sells off and hunts ({why})",
        sim.house_display_name(owner)
    );
    // VERA: a Wasm module's claims take the sale (`Production`) and the
    // hunt (`Forces`) from the native AI (RFC 0001 6i).
    if !module_claims(
        &sim.houses,
        &sim.ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    ) {
        fire_sale(sim, rules, owner, registry, frame_effects);
    }
    if !module_claims(
        &sim.houses,
        &sim.ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) {
        all_to_hunt(sim, rules, owner, registry, frame_effects);
    }
}

/// `0x004FD8F7..0x004FD907`, the no-factory block's calls, as Phobos
/// `[General] AIFireSale=`, `AIFireSaleDelay=` and `AIAllToHunt=` gate them
/// (`src/Ext/House/Hooks.cpp`) when Phobos plays (`RuleSet::phobos`).
/// All_To_Hunt still runs while the delayed sale waits, and the timer is armed
/// once and then only read.
fn last_legs_actions(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if rules.phobos() {
        phobos_last_legs_actions(sim, rules, owner, registry, frame_effects);
    } else {
        sell_off_and_hunt(sim, rules, owner, "no factory", registry, frame_effects);
    }
}

fn phobos_last_legs_actions(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if rules.general.ai_fire_sale {
        let frame = sim.session.binary_frame() as i32;
        let delay = rules.general.ai_fire_sale_delay;
        let sale_due = if delay <= 0 {
            true
        } else {
            match sim
                .houses
                .get(&owner)
                .map(|house| house.strategy_emergency().ai_fire_sale_delay_timer())
            {
                Some(Some(timer)) => timer.expired(frame),
                Some(None) => {
                    if let Some(house) = sim.houses.get_mut(&owner) {
                        house
                            .strategy_emergency_mut()
                            .start_ai_fire_sale_delay(frame, delay);
                    }
                    false
                }
                None => false,
            }
        };
        if sale_due
            && !module_claims(
                &sim.houses,
                &sim.ext_modules,
                owner,
                vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
            )
        {
            log::debug!(
                "{} sells off on its last legs",
                sim.house_display_name(owner)
            );
            fire_sale(sim, rules, owner, registry, frame_effects);
        }
    }
    if rules.general.ai_all_to_hunt
        && !module_claims(
            &sim.houses,
            &sim.ext_modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_FORCES,
        )
    {
        all_to_hunt(sim, rules, owner, registry, frame_effects);
    }
}

/// `0x004FD538..0x004FD71E`: see the module doc.
fn pick_enemy(
    interner: &StringInterner,
    session: &ScenarioSession,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    owner: InternedId,
    ares: bool,
    nearest_enemy: Option<NearestEnemy<'_>>,
    ra2: bool,
    fixed_search: Option<NearestEnemy<'_>>,
) {
    let policy = session.rule_policy();
    if !policy.runs_ai_strategy() {
        return;
    }
    let Some(house) = houses.get(&owner) else {
        return;
    };
    // RA2 tests its own centre coordinate against the empty one
    // (`0x004E89F1..0x004E8A25`); it has no alternate centre.
    let no_center = if ra2 {
        house.base_center().is_none()
    } else {
        house.base_origin() == (0, 0)
    };
    if !house
        .enemy_search_timer()
        .expired(session.binary_frame() as i32)
        || house.enemy_house().is_some()
        || house.multiplay_passive()
        || no_center
    {
        return;
    }
    // VERA `[General] AINearestEnemy=` (off by default; the original's
    // distances are all zero, see the module doc): the candidate that is no
    // ally and whose base centre is nearest ([`NearestEnemy::distance`]),
    // the earlier house on a tie.
    let nearest = nearest_enemy.and_then(|nearest| {
        let origin = nearest.centre(house);
        houses
            .order()
            .iter()
            .copied()
            .filter(|&peer| {
                peer != owner
                    && houses
                        .get(&peer)
                        .is_some_and(|peer| !peer.multiplay_passive() && !peer.is_defeated())
                    && !house_alliances.is_allied(interner, owner, peer)
            })
            .min_by_key(|peer| nearest.distance(origin, &houses[peer]))
    });
    let allied = |peer: InternedId| house_alliances.is_allied(interner, owner, peer);
    // Fix Original Gameplay Bugs: the search as it means to run, which also
    // passes the house's allies. The search runs only while the house has no
    // enemy, to give it one, and the anger rescan never takes an ally
    // ([`update_anger_nodes`]; game.exe `0x004EEC0D..0x004EEC2E`): an ally's
    // point leaves the house without an enemy, and the next search angers
    // the same ally again. When every candidate is an ally, the mode's
    // normal search below decides, as without the fix. With
    // `AINearestEnemy=` set, its own search decides and its fallback is the
    // normal search too.
    let fixed = fixed_search
        .filter(|_| nearest_enemy.is_none())
        .and_then(|measure| {
            if ra2 {
                ra2_nearest_peer(houses, owner, allied)
            } else {
                yr_nearest_peer(houses, owner, measure, allied)
            }
        });
    // Without either, this mode's normal search.
    let pick = nearest.or(fixed).or_else(|| {
        if ra2 {
            // VERA's RA2 Mode lobby teams (game.exe's lobby has none): any
            // computer slot on a team keeps Computer_Paranoid off, and the
            // search passes the computer's allies, which would take the anger
            // and leave it no enemy.
            let teams = session.computer_slot_has_team();
            ra2_nearest_peer(houses, owner, |peer| teams && allied(peer))
        } else {
            houses.order().iter().copied().find(|&peer| {
                peer != owner
                    && houses
                        .get(&peer)
                        .is_some_and(|peer| !peer.multiplay_passive() && !peer.is_defeated())
            })
        }
    });
    if let Some(peer) = pick {
        update_anger_nodes(
            houses,
            house_alliances,
            interner,
            owner,
            peer,
            1,
            policy,
            ares,
            nearest_enemy,
        );
        // The seed is the only place a house's first enemy appears, and a
        // spectator match has no human to be angry at: without this line a
        // dashboard showing two idle armies gives no clue whom they picked.
        if let Some(enemy) = houses.get(&owner).and_then(|house| house.enemy_house()) {
            log::info!(
                "Enemy seed: {} takes {} as its enemy",
                houses.display_name(owner, interner),
                houses.display_name(enemy, interner)
            );
        }
    }
}

/// gamemd's enemy search (`0x004FD5EB..0x004FD715`) as it means to run,
/// under Fix Original Gameplay Bugs
/// ([`RuleSet::fixes_original_ai_enemy_search`]): the three reads at
/// `0x004FD63A`, `0x004FD649` and `0x004FD651` take the candidate's centre
/// (`ESI`) where the original takes the searching house's (`EBX`). The
/// intent shows in the search itself, which measures each distance
/// (`0x004FD6A5..0x004FD6F1`) and keeps the least (`0x004FD6F6..0x004FD6FC`),
/// and in game.exe's same search (`0x004E8990`), which reads the candidate.
/// The rest is the original's: of the houses in HouseClass::Array order that
/// are not `owner`, not passive and not defeated, the first whose centre
/// ([`NearestEnemy::centre`]) lies strictly nearest `owner`'s; none past
/// `i32::MAX`. A house `passed` answers true for is no candidate.
fn yr_nearest_peer(
    houses: &Houses,
    owner: InternedId,
    measure: NearestEnemy<'_>,
    passed: impl Fn(InternedId) -> bool,
) -> Option<InternedId> {
    let origin = measure.centre(houses.get(&owner)?);
    let mut nearest = None;
    let mut least = i32::MAX;
    for &peer in houses.order() {
        let Some(house) = houses.get(&peer) else {
            continue;
        };
        if peer == owner || house.multiplay_passive() || house.is_defeated() || passed(peer) {
            continue;
        }
        let distance = measure.distance(origin, house);
        if distance < least {
            least = distance;
            nearest = Some(peer);
        }
    }
    nearest
}

/// game.exe's enemy search (`0x004E8A2B..0x004E8AF7`): of the houses in
/// HouseClass::Array order that are not `owner`, not passive and not
/// defeated (allies included), the first whose centre lies strictly nearest
/// `owner`'s ([`ra2_center_distance`]); none past `i32::MAX`. A house
/// `passed` answers true for is no candidate.
fn ra2_nearest_peer(
    houses: &Houses,
    owner: InternedId,
    passed: impl Fn(InternedId) -> bool,
) -> Option<InternedId> {
    let origin = houses.get(&owner)?.ra2_center_coord();
    let mut nearest = None;
    let mut least = i32::MAX;
    for &peer in houses.order() {
        let Some(house) = houses.get(&peer) else {
            continue;
        };
        if peer == owner || house.multiplay_passive() || house.is_defeated() || passed(peer) {
            continue;
        }
        let distance = ra2_center_distance(origin, house.ra2_center_coord());
        if distance < least {
            least = distance;
            nearest = Some(peer);
        }
    }
    nearest
}

/// `0x004E8A6E..0x004E8ACA`: the three deltas squared and summed on the
/// x87 stack, through `Sqrt_Approx` (`0x004BA410`) and `ftol`
/// (`0x0077F110`).
fn ra2_center_distance(origin: [i32; 3], peer: [i32; 3]) -> i32 {
    crate::util::native_x87::distance_3d_leptons(peer, origin)
}

/// `0x004FD723..0x004FD772`: a defeated enemy's anger node is cancelled
/// (the anger rescan runs) and the enemy forgotten.
fn forget_defeated_enemy(
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    owner: InternedId,
    policy: RulePolicy,
    ares: bool,
    nearest_enemy: Option<NearestEnemy<'_>>,
) {
    let Some(enemy) = houses.get(&owner).and_then(|house| house.enemy_house()) else {
        return;
    };
    if !houses.get(&enemy).is_some_and(|house| house.is_defeated()) {
        return;
    }
    let anger = houses[&owner]
        .grudge_scores()
        .get(&enemy)
        .copied()
        .unwrap_or(0);
    update_anger_nodes(
        houses,
        house_alliances,
        interner,
        owner,
        enemy,
        anger.wrapping_neg(),
        policy,
        ares,
        nearest_enemy,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.forget_enemy();
    }
}

/// `0x004FD879..0x004FD8C3`: a building in the house's list (House+0x68)
/// that is alive (`+0x90`), not in limbo (`+0x81`) and whose type has
/// `Factory=` (`+0xEB8`).
fn has_live_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    houses.get(&owner).is_some_and(|house| {
        house.base_projection().buildings().iter().any(|&id| {
            entities.get_with_core(id).is_some_and(|(building, core)| {
                building.is_ai_alive_with(core.status(), core.health())
                    && !core.status().in_limbo()
                    && interner
                        .object_type(building.type_ref(), rules)
                        .is_some_and(|ty| ty.has_factory())
            })
        })
    })
}

/// For VERA commander houses (`ExpandBases=yes`), a live MCV driving to deploy
/// a Construction Yard (such as a frame-0 coastal start or a relocated yard)
/// should not trigger last-legs `All_To_Hunt` / `Fire_Sale`.
fn commander_has_live_mcv(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if !house.commander_expands_bases(rules) {
        return false;
    }
    entities
        .owned_ids(owner, EntityCategory::Unit)
        .iter()
        .any(|&id| {
            entities.get_with_core(id).is_some_and(|(entity, core)| {
                entity.is_ai_alive_with(core.status(), core.health())
                    && !core.status().in_limbo()
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .and_then(|ty| ty.deploys_into.as_deref())
                        .and_then(|name| {
                            rules.object_in_category(
                                crate::rules::object_type::ObjectCategory::Building,
                                name,
                            )
                        })
                        .is_some_and(|yard| yard.build_const_eligible())
            })
        })
}

/// The adaptive commander's emergency sales leave its occupied Battle
/// Bunkers and their crews in place. Civilian garrisons still change hands.
pub(crate) fn keeps_manned_bunker(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    type_tech_levels: &crate::sim::world::TypeTechLevels,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(building) = entities.get(id) else {
        return false;
    };
    if building.passenger_role().occupants().is_empty() {
        return false;
    }
    let Some(house) = houses.get(&building.owner()) else {
        return false;
    };
    house.plays_commander()
        && house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|tuning| tuning.keep_manned_bunkers)
        && interner
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| {
                object.can_be_occupied
                    && !crate::sim::passenger::uses_civilian_garrison_ownership(
                        type_tech_levels,
                        building,
                        object,
                    )
            })
}

/// IHouse `Fire_Sale @ 0x005013A0`: with any building counted (`+0x2F0`),
/// the computer sale (`Sell_Back(1)`, vt+0x1A0) of every building in the
/// house's list that is not in limbo and has Health above zero, in list
/// order. The list's length is read once; only a `FirestormWall=` sale
/// leaves it at once, and no retail type sets that key.
pub(crate) fn fire_sale(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    if house.tracking().buildings() <= 0 {
        return;
    }
    for slot in 0..house.base_projection().buildings().len() {
        let Some(id) = sim
            .houses
            .get(&owner)
            .and_then(|house| house.base_projection().buildings().get(slot).copied())
        else {
            break;
        };
        // VERA: a Battle Bunker keeps its crew (`KeepMannedBunkers=`).
        let sells = sim
            .substrate
            .entities
            .core_of(id)
            .is_some_and(|core| !core.status().in_limbo() && core.is_alive())
            && !keeps_manned_bunker(
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                &sim.type_tech_levels,
                rules,
                id,
            );
        if sells {
            sell_back(sim, rules, id, SellOrder::Computer, registry, frame_effects);
        }
    }
}

/// IHouse `All_To_Hunt @ 0x00501400`: from the last Techno to the first
/// (TechnoClass::Array, stable-id order, its length read once), each of the
/// house's objects that is on the map (`+0x74`) and not in limbo, read at
/// its turn:
/// - one the Psychic Dominator holds (`+0x2C4`) whose type is
///   `Insignificant=` (`+0x232`) takes its type's `Strength=` as
///   `C4Warhead=` damage, with no attacker, ignoring defences and keeping
///   its passengers in (`ReceiveDamage`, vt+0x16C, `0x0050144B..0x005014AA`),
///   unless the house's IsHuman byte (`+0x1EC`) is set (on retail rules:
///   the civilians, their vehicles and the animals the computer's Dominator
///   took);
/// - otherwise a Foot (`+0x14 & 4`) leaves its team (`0x005014C5..
///   0x005014D4`, with its idle order) and queues Hunt (vt+0x1E8,
///   `Queue_Mission(Hunt, 0)`).
///
/// An occupied building calls the shared SellBuilding457DE0(1,0) owner;
/// its occupants Scatter, leave their teams and queue Hunt in that order.
/// Then the All-To-Hunt latch (`+0x249`) is set.
pub(crate) fn all_to_hunt(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    // Steam gamemd:501400 captures count once;50141D/501423
    // re-read the array and its indexed object after callbacks. Storage
    // snapshots hide intervening removals from this existing registry.
    let count = sim.substrate.entities.techno_registry_len();
    let human = sim.houses.get(&owner).is_some_and(|house| house.is_human());
    let hunt = MissionId::from_known(MissionType::Hunt);
    for index in (0..count).rev() {
        let Some(id) = sim.substrate.entities.techno_registry_at(index) else {
            continue;
        };
        let Some((techno, status)) = sim.substrate.entities.get_with_status(id) else {
            continue;
        };
        if techno.owner() != owner || !status.cell_marked() || status.in_limbo() {
            continue;
        }
        let dominated_strength = (techno.seldom.mind_control.permanent() && !human)
            .then(|| sim.interner.object_type(techno.type_ref(), rules))
            .flatten()
            .filter(|object| object.insignificant)
            .map(|object| object.strength);
        if let Some(strength) = dominated_strength {
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                sim.rule_handles().c4,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            );
            sim.commit_direct_damage_receiver(rules, registry, event, frame_effects);
            continue;
        }
        if techno.category().is_structure() {
            // VERA: a Battle Bunker keeps its crew (`KeepMannedBunkers=`).
            if keeps_manned_bunker(
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                &sim.type_tech_levels,
                rules,
                id,
            ) {
                continue;
            }
            // RESIDUAL (invisible): native sells only a building with
            // occupants (0x005014F9); this also clears an empty building's
            // CurrentFireIdx.
            crate::sim::passenger::garrison_eject::sell_building_occupants(
                sim,
                rules,
                id,
                crate::sim::passenger::garrison_eject::GarrisonEjectMode::Hunt,
                frame_effects,
            );
            continue;
        }
        let placement_scope_depth = sim.object_placement_scope_depth();
        crate::sim::teams::leave_team(
            placement_scope_depth,
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut *sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            id,
            false,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        let _ = sim.mission_queue_exact(
            id,
            hunt,
            0,
            sim.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
    }
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.strategy_emergency_mut().set_all_to_hunt_bias();
    }
}

/// Apply one signed anger delta and recompute the designated enemy.
///
/// gamemd-derived: `HouseClass__UpdateAngerNodes @ 0x00504790`. Native updates
/// only a constructor-registered peer node, then forward-scans every peer with
/// a strict-positive/strict-greater winner rule. Rust's sparse map represents
/// untouched constructor-zero nodes without materializing serialized state.
/// With no winner the enemy is cleared (`0x0050484F`).
///
/// Ares 3.0 HouseClass_AddAnger_MultiplayPassive 10023FB0 (hook
/// `0x00504796`): the stock multiplayer policy skips the node update
/// for a `MultiplayPassive` peer; the enemy rescan
/// still runs. `ares` is the caller's `rules.ares_form()`.
///
/// VERA `[General] AINearestEnemy=` (`nearest_enemy`, off by default): among
/// peers of equal anger the one whose base centre is strictly nearer
/// ([`NearestEnemy::distance`]) wins, instead of the earlier house; a house
/// without a centre of its own finds every peer equally far.
pub(crate) fn update_anger_nodes(
    houses: &mut crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    owner: InternedId,
    peer: InternedId,
    delta: i32,
    policy: RulePolicy,
    ares: bool,
    nearest_enemy: Option<NearestEnemy<'_>>,
) {
    let passive_peer = ares
        && policy.runs_ai_strategy()
        && houses.get(&peer).is_some_and(HouseState::multiplay_passive);
    let peer_is_registered = peer != owner && houses.contains_key(&peer);
    if peer_is_registered
        && !passive_peer
        && let Some(house) = houses.get_mut(&owner)
    {
        house.add_anger(peer, delta);
    }

    let Some(house) = houses.get(&owner) else {
        return;
    };
    let origin = nearest_enemy
        .filter(|nearest| nearest.has_centre(house))
        .map(|nearest| (nearest, nearest.centre(house)));
    let mut best_score = 0;
    let mut best_distance = i32::MAX;
    let mut best_house: Option<InternedId> = None;
    let mut fast_decided = false;
    if origin.is_none() {
        // Untouched peers are absent from the sparse grudge map and have
        // score 0, which cannot beat `best_score = 0`. Scan the map once
        // (sequential BTreeMap order is cheaper than one lookup per house in
        // registration order). A unique positive maximum that passes the same
        // gates picks the winner; ties and rejected maxima fall through to
        // the registration-order scan.
        let mut max_score = 0;
        let mut max_id = owner;
        let mut multiple_maxima = false;
        for (&candidate_id, &score) in house.grudge_scores() {
            if candidate_id == owner || score <= 0 {
                continue;
            }
            if score > max_score {
                max_score = score;
                max_id = candidate_id;
                multiple_maxima = false;
            } else if score == max_score {
                multiple_maxima = true;
            }
        }
        if max_score <= 0 {
            fast_decided = true;
        } else if !multiple_maxima
            && houses.order().contains(&max_id)
            && let Some(candidate) = houses.get(&max_id)
            && !candidate.is_defeated()
            && !alliances.is_allied(interner, owner, max_id)
        {
            best_house = Some(max_id);
            fast_decided = true;
        }
    }
    if !fast_decided {
        for &candidate_id in houses.order() {
            if candidate_id == owner {
                continue;
            }
            let score = house
                .grudge_scores()
                .get(&candidate_id)
                .copied()
                .unwrap_or(0);
            // A peer wins with more anger than the best, or with as much from
            // strictly nearer. Without a centre to measure from every distance
            // is 0, so only more anger wins: a peer without it is passed before
            // its lookup.
            let may_tie = best_house.is_some() && score == best_score;
            if origin.is_none() && score <= best_score {
                continue;
            }
            let Some(candidate) = houses.get(&candidate_id) else {
                continue;
            };
            let distance = match origin {
                Some((nearest, origin)) => {
                    // Every peer's centre is read, in order: its cell lookup may
                    // stamp the shared Dummy. Only the root of one that cannot
                    // win is skipped.
                    let centre = nearest.centre(candidate);
                    if score <= best_score && !may_tie {
                        continue;
                    }
                    NearestEnemy::distance_to(centre, origin)
                }
                None => 0,
            };
            let nearer_tie = may_tie && distance < best_distance;
            if (score > best_score || nearer_tie)
                && !candidate.is_defeated()
                && !alliances.is_allied(interner, owner, candidate_id)
            {
                best_score = score;
                best_distance = distance;
                best_house = Some(candidate_id);
            }
        }
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.assign_enemy(best_house);
    }
}

/// VERA `[General] AINearestEnemy=`, when set: the distances its search
/// and its equal-anger rule compare, what gamemd's search
/// (`0x004FD538..0x004FD71E`) means to measure. In RA2 mode they are
/// game.exe's own ([`HouseState::ra2_center_coord`], [`ra2_center_distance`]).
#[derive(Clone, Copy)]
pub(crate) struct NearestEnemy<'t> {
    /// The map's cells, for their ground height; a map-less fixture reads
    /// each centre at height 0.
    terrain: Option<&'t ResolvedTerrainGrid>,
    /// RA2 mode: game.exe's centre coordinates.
    ra2: bool,
}

impl<'t> NearestEnemy<'t> {
    /// The option as `rules` sets it, on the map of `terrain`.
    pub(crate) fn of(rules: &RuleSet, terrain: Option<&'t ResolvedTerrainGrid>) -> Option<Self> {
        rules.general.ai_nearest_enemy.then_some(Self {
            terrain,
            ra2: rules.ra2(),
        })
    }

    /// The enemy search as it means to run, under Fix Original Gameplay Bugs
    /// ([`RuleSet::fixes_original_ai_enemy_search`]); `None` without it.
    /// Outside RA2 mode its distances are the ones gamemd's search means to
    /// measure ([`yr_nearest_peer`]); in RA2 mode game.exe's, whose search
    /// already reads each candidate ([`ra2_nearest_peer`]). Both pass the
    /// house's allies.
    pub(crate) fn fixed_search(
        rules: &RuleSet,
        terrain: Option<&'t ResolvedTerrainGrid>,
    ) -> Option<Self> {
        rules.fixes_original_ai_enemy_search().then_some(Self {
            terrain,
            ra2: rules.ra2(),
        })
    }

    /// Whether `house` has a centre to measure from: in RA2 mode its base
    /// centre (`0x004E89F1..0x004E8A25`), else its base cell
    /// ([`HouseState::base_origin`]).
    fn has_centre(self, house: &HouseState) -> bool {
        if self.ra2 {
            house.base_center().is_some()
        } else {
            house.base_origin() != (0, 0)
        }
    }

    /// A house's centre: its base cell ([`HouseState::base_origin`], the
    /// alternate unless empty, `0x0050E470`) through CellClass `vt+0x48`,
    /// ground height included (`0x004FD680..0x004FD6A2`); the empty
    /// coordinate (`0x00A8EFF8`, zero) without one (`0x004FD66D`). In RA2
    /// mode, game.exe's centre coordinate ([`HouseState::ra2_center_coord`]).
    fn centre(self, house: &HouseState) -> [i32; 3] {
        if self.ra2 {
            return house.ra2_center_coord();
        }
        let (x, y) = house.base_origin();
        if (x, y) == (0, 0) {
            return [0; 3];
        }
        let cells = self
            .terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let coord = crate::sim::movement::target_cell_coord(x, y, cells.as_ref());
        [coord.x, coord.y, coord.z]
    }

    /// `ftol(Sqrt_Approx(dx² + dy² + dz²))` from `origin` to `peer`'s centre
    /// (`0x004FD6A5..0x004FD6F1`: `0x004CAC40`, `0x007C5F00`).
    fn distance(self, origin: [i32; 3], peer: &HouseState) -> i32 {
        Self::distance_to(self.centre(peer), origin)
    }

    /// [`Self::distance`] to a centre already read.
    fn distance_to(centre: [i32; 3], origin: [i32; 3]) -> i32 {
        crate::util::native_x87::distance_3d_leptons(centre, origin)
    }
}

/// Exact `House+0x249` decision consumed by native
/// `TechnoClass__Evaluate_Candidate @ 0x006F875F..0x006F878B`: under the
/// All-To-Hunt bias, a candidate the house's current enemy does not own
/// scores 1 ([`crate::sim::combat::greatest_threat`]).
pub(crate) fn all_to_hunt_score_override(
    attacker_house: &HouseState,
    candidate_owner: InternedId,
) -> Option<i32> {
    if attacker_house.strategy_emergency().all_to_hunt_bias()
        && attacker_house
            .enemy_house()
            .is_some_and(|enemy| candidate_owner != enemy)
    {
        Some(1)
    } else {
        None
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_strategy_tests.rs"]
mod tests;
