//! Classify the existing order, wave membership and live mission together.
//! A temporary diversion leaves the original wave as the resume point.
//! Re-evaluate it on release rather than replaying an obsolete waypoint.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Assignment {
    Fallback,
    Defense((u16, u16)),
    Assault,
    Fighting,
    Recovery,
}

pub(super) fn current(state: &ArmyState, u: &Own) -> Assignment {
    use Assignment::*;
    if u.docked || u.mission == Some(MissionType::Enter) {
        return Recovery;
    }
    if u.mission == Some(MissionType::Attack) {
        return Fighting;
    }
    if out_with_attack(state, u.id) {
        return Assault;
    }
    if let Some(o) = state.orders.get(&u.id) {
        if o.kind == INTERCEPT {
            return Defense(decode_cell_key(o.target));
        }
        if o.kind == WITHDRAW && u.mission == Some(MissionType::Move) {
            return Recovery;
        }
    }
    Fallback
}

impl Assignment {
    // Only routine rallying yields here. A selected attack, emergency,
    // or a new alarm still gets the entire available force.
    pub(super) fn keep_post(self, unit: &Own, view: &View, radius: i32) -> bool {
        match self {
            Self::Defense(post) => {
                let radius = radius.max(1).saturating_pow(2);
                (unit.mission == Some(MissionType::Move) || distance_sq(unit.cell, post) <= radius)
                    && (view
                        .own
                        .iter()
                        .any(|u| u.kind.building() && distance_sq(post, u.cell) <= radius)
                        || view
                            .contacts()
                            .any(|e| e.kind.fights() && distance_sq(post, e.cell) <= radius))
            }
            Self::Fighting | Self::Recovery | Self::Assault => true,
            Self::Fallback => false,
        }
    }

    pub(super) fn defer_prediction(self, unit: &Own, cell: (u16, u16)) -> bool {
        (match self {
            Self::Defense(post) => distance_sq(post, cell) > 64,
            Self::Fighting | Self::Assault | Self::Recovery => true,
            Self::Fallback => false,
        }) && distance_sq(unit.cell, cell) > 64
    }
}

/// Return to the current wave only if it is still active after treatment.
pub(super) fn resume(state: &ArmyState, view: &View, resting: &BTreeSet<u64>, id: u64) -> bool {
    state.mode == Mode::Advance
        && resting.contains(&id)
        && view.unit(id).is_some_and(|u| {
            matches!(u.kind, Kind::Vehicle | Kind::Infantry) && !u.in_team && u.hp > 0
        })
}

/// On this engine Stop preserves AreaGuard. Clear a stale patrol destination
/// and anchor it here once, without cancelling a live repair or a dock trip.
pub(super) fn settle(sim: &Simulation, state: &mut ArmyState, orders: &mut Orders<'_>, u: &Own) {
    if u.mission != Some(MissionType::AreaGuard)
        || u.docked
        || orders.held(u.id)
        || sim.entities().attack_target_of(u.id).is_some()
        || !sim
            .entities()
            .get(u.id)
            .is_some_and(|e| e.navigation.nav_com().is_some())
        || state
            .orders
            .get(&u.id)
            .is_some_and(|o| o.kind == GUARD_AREA)
    {
        return;
    }
    orders.guard_area(state, u, u.cell);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn guards_stay_local_until_the_asset_is_lost_or_the_wave_launches() {
    use super::tests::{engineer_at, huts_view};
    let mut u = Own {
        kind: Kind::Vehicle,
        ..engineer_at(1, (30, 30))
    };
    let mut v = huts_view(
        500,
        vec![
            u.clone(),
            Own {
                kind: Kind::Building,
                ..engineer_at(2, (31, 34))
            },
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    state.orders.insert(
        1,
        LastOrder {
            kind: INTERCEPT,
            target: cell_key((30, 32)),
            frame: 0,
        },
    );
    assert!(current(&state, &u).keep_post(&u, &v, 10));
    assert!(current(&state, &u).defer_prediction(&u, (70, 70)));
    assert!(!current(&state, &u).defer_prediction(&u, (31, 32)));
    v.own.pop();
    assert!(!current(&state, &u).keep_post(&u, &v, 10));
    state.mode = Mode::Advance;
    state.wave.push(1);
    assert_eq!(current(&state, &u), Assignment::Assault);
    u.mission = Some(MissionType::Attack);
    assert_eq!(current(&state, &u), Assignment::Fighting);
    let resting = BTreeSet::from([1]);
    assert!(resume(&state, &v, &resting, 1));
    state.mode = Mode::Retreat;
    assert!(!resume(&state, &v, &resting, 1));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_repair_pair_moves_one_endpoint_and_yields_when_the_job_ends() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    let rules=RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=SERVICE\n1=CLIENT\n[SERVICE]\nStrength=300\nSpeed=6\nPrimary=Tools\n[CLIENT]\nStrength=300\nSpeed=4\nArmor=heavy\n[Tools]\nDamage=-50\nRange=1.8\nProjectile=Ray\nROF=60\nWarhead=Fix\n[Ray]\nAG=yes\n[Warheads]\n0=Fix\n[Fix]\nVerses=0%,0%,0%,100%,100%,100%,0%,0%,0%,0%,0%\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 11, 64);
    sim.intern_rule_type_ids(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let mut v = huts_view(
        500,
        vec![
            Own {
                kind: Kind::Vehicle,
                type_id: sim.interner().get("SERVICE").unwrap(),
                hp: 300,
                mission: Some(MissionType::Attack),
                ..engineer_at(1, (15, 20))
            },
            Own {
                kind: Kind::Vehicle,
                type_id: sim.interner().get("CLIENT").unwrap(),
                hp: 120,
                ..engineer_at(2, (24, 20))
            },
        ],
        vec![],
    );
    let mut state = ArmyState::default();
    state.orders.insert(
        1,
        LastOrder {
            kind: ATTACK,
            target: 2,
            frame: 470,
        },
    );
    let mut orders = Orders::new(v.owner, 500, 500);
    let resting = recovery::pull_back(&sim, &rules, &v, &profiles, &mut state, &mut orders);
    assert_eq!(resting, BTreeSet::from([1, 2]));
    assert_eq!(state.orders[&2].kind, WITHDRAW);
    assert!(
        orders
            .groups()
            .iter()
            .flatten()
            .any(|e| matches!(e.payload, Command::Stop { entity_id: 1 }))
    );
    assert!(orders.held(1) && orders.held(2));
    v.own[1].cell = (16, 20);
    v.own[0].mission = Some(MissionType::Guard);
    let mut orders = Orders::new(v.owner, 530, 530);
    recovery::pull_back(&sim, &rules, &v, &profiles, &mut state, &mut orders);
    assert_eq!(
        (state.orders[&1].kind, state.orders[&1].target),
        (ATTACK, 2)
    );
    v.own[1].hp = 300;
    let mut orders = Orders::new(v.owner, 560, 560);
    assert!(recovery::pull_back(&sim, &rules, &v, &profiles, &mut state, &mut orders).is_empty());
    v.own[1].hp = 299;
    let mut retry = Orders::new(v.owner, 590, 590);
    assert!(recovery::pull_back(&sim, &rules, &v, &profiles, &mut state, &mut retry).is_empty());
}

/// Preserve a live shot, including a short pursuit of the same moving enemy.
/// Do not rely on a stale commander order when the engine lost its target.
pub(super) fn engaged(
    sim: &Simulation,
    state: &ArmyState,
    profiles: &Profiles,
    u: &Own,
    e: &Seen,
    now: u32,
) -> bool {
    let (Some(gun), Some(target)) = (fighting_profile(profiles, u), profiles.get(e.type_id)) else {
        return false;
    };
    if !matches!(
        u.mission,
        Some(MissionType::Attack | MissionType::AreaGuard | MissionType::Guard | MissionType::Move)
    ) {
        return false;
    }
    let distance = distance_sq(u.cell, e.cell);
    if objective::damage_in_reach(sim, u, gun, e, target, distance) > 0 {
        // Keep the attack's original age. Emergency defense must be able
        // to recruit an attacker even if its target stays in range.
        return true;
    }
    let reach = gun.ground_range.clamp(0, 32);
    u.mission == Some(MissionType::Attack)
        && !e.kind.building()
        && !target.flies
        && reach > 0
        && distance > reach * reach
        && distance <= (reach + 2).pow(2)
        && state.orders.get(&u.id).is_some_and(|o| {
            o.kind == ATTACK && o.target == e.id && now.saturating_sub(o.frame) <= 90
        })
        && e.hp > 0
        && !e.invulnerable
        && gun.rate_vs(target) > 0
        && !deck_between(sim, (u.cell, u.on_bridge), (e.cell, e.on_bridge))
}
