//! Sort a movement run by distance from the actor nearest its centroid.
//! The closest keeps the click. Others probe along their relative ray,
//! sharing a destination with anyone who started in the same cell.

use std::collections::{BTreeMap, BTreeSet};

use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53, distance_3d_leptons, sqrt_approx_f32,
};

#[path = "formation_flow.rs"]
mod formation_flow;

type Cell = (i16, i16);

const MAX_CANDIDATE_PROBES: usize = 6;

fn spread_reach(source_cells: usize) -> i32 {
    source_cells.isqrt().max(MAX_CANDIDATE_PROBES) as i32
}

/// One mobile actor in its original command order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupDestinationMember {
    /// Offset of this command within the staged run.
    pub command_index: usize,
    pub entity_id: u64,
    /// Native object coordinates in leptons.
    pub coord: [i32; 3],
    /// Cell returned by the member's source-cell virtual.
    pub source_cell: (i16, i16),
    /// A moving unit probes from its next navigation cell.
    pub navigation_cell: (i32, i32),
}

/// Probe results in evaluation order. The distributor interprets entry
/// only after temporary reservations and height have been checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CandidateFacts {
    pub in_playfield: bool,
    pub same_zone: bool,
    pub height_band_ok: bool,
    pub can_enter_code: u8,
}

impl CandidateFacts {
    pub const fn outside_playfield() -> Self {
        Self {
            in_playfield: false,
            same_zone: false,
            height_band_ok: false,
            can_enter_code: 7,
        }
    }
}

#[derive(Clone, Copy)]
struct SourceCell {
    first: usize,
    shared: bool,
}

/// Return one destination per member in command order. Earlier assignments
/// have first claim. Only a vehicle starting alone may seek an overflow slot.
/// Check proposed bridge landings with the same movement rules.
pub fn distribute(
    clicked_target: (i16, i16),
    members: &[GroupDestinationMember],
    landing_slots: impl FnOnce(Cell, &[Cell]) -> Option<Vec<Cell>>,
    can_spread: impl Fn(&GroupDestinationMember) -> bool,
    mut candidate_facts: impl FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
) -> Vec<(i16, i16)> {
    if members.is_empty() {
        return Vec::new();
    }

    let centroid = centroid_3d(members);
    let mut anchor_index = members.len() - 1;
    let mut anchor_distance = distance_3d_leptons(members[anchor_index].coord, centroid);
    for index in (0..anchor_index).rev() {
        let distance = distance_3d_leptons(members[index].coord, centroid);
        if distance < anchor_distance {
            anchor_index = index;
            anchor_distance = distance;
        }
    }
    let anchor_coord = members[anchor_index].coord;
    let anchor_source_cell = members[anchor_index].source_cell;

    // Evaluate the geometric distance once. Original order breaks ties.
    let mut order: Vec<_> = members
        .iter()
        .enumerate()
        .map(|(i, m)| (distance_3d_leptons(m.coord, anchor_coord), i))
        .collect();
    order.sort_unstable();

    // Members that started together follow the first in probe order.
    // Keep only its index, even for a cell holding several infantrymen.
    let mut sources = BTreeMap::<_, SourceCell>::new();
    for &(_, first) in &order {
        sources
            .entry(members[first].source_cell)
            .and_modify(|cell| cell.shared = true)
            .or_insert(SourceCell {
                first,
                shared: false,
            });
    }

    let mut destinations = vec![clicked_target; members.len()];
    let mut reserved_cells = BTreeSet::from([clicked_target]);
    let mut overflow = Vec::new();
    for &(_, member_index) in &order[1..] {
        let member = &members[member_index];
        let source = sources[&member.source_cell];
        if source.first != member_index {
            destinations[member_index] = destinations[source.first];
            continue;
        }
        let direction = (
            member
                .navigation_cell
                .0
                .wrapping_sub(i32::from(anchor_source_cell.0)),
            member
                .navigation_cell
                .1
                .wrapping_sub(i32::from(anchor_source_cell.1)),
        );
        let step = normalized_step(direction);
        let mut candidate_x = cell_center_f32(clicked_target.0);
        let mut candidate_y = cell_center_f32(clicked_target.1);
        let mut chosen = clicked_target;
        let mut saw_bad_candidate = false;

        for _ in 0..MAX_CANDIDATE_PROBES {
            candidate_x = add_stored_f32(candidate_x, step.0);
            candidate_y = add_stored_f32(candidate_y, step.1);
            let candidate = (
                stored_f32_to_i16(candidate_x),
                stored_f32_to_i16(candidate_y),
            );
            let facts = candidate_facts(member, candidate);

            if !facts.in_playfield {
                break;
            }
            if !facts.same_zone {
                saw_bad_candidate = true;
                continue;
            }
            if reserved_cells.contains(&candidate) {
                // Native keeps the most recent reserved cell as its fallback.
                chosen = candidate;
                continue;
            }
            if !facts.height_band_ok {
                break;
            }
            if facts.can_enter_code >= 4 && facts.can_enter_code != 6 {
                saw_bad_candidate = true;
                continue;
            }
            if saw_bad_candidate {
                // gamemd calls EstimateZoneCost here, ignores its return value,
                // and immediately takes the saved fallback. Rust path searches
                // carry no equivalent mutable PathfinderClass scratch state.
                break;
            }

            chosen = candidate;
            break;
        }

        destinations[member_index] = chosen;
        if !reserved_cells.insert(chosen) && !source.shared && can_spread(member) {
            overflow.push(member_index);
        }
    }

    if !overflow.is_empty() {
        let reach = spread_reach(sources.len());
        let mut try_place = |index: usize, dx: i32, dy: i32| {
            let member = &members[index];
            let axis = |clicked: i16, from: i16, anchor: i16, step: i32| {
                let offset = (i32::from(from) - i32::from(anchor)).clamp(-reach, reach);
                i16::try_from(i32::from(clicked) + offset + step).ok()
            };
            let Some(x) = axis(
                clicked_target.0,
                member.source_cell.0,
                anchor_source_cell.0,
                dx,
            ) else {
                return false;
            };
            let Some(y) = axis(
                clicked_target.1,
                member.source_cell.1,
                anchor_source_cell.1,
                dy,
            ) else {
                return false;
            };
            let pos = (x, y);
            if reserved_cells.contains(&pos) {
                return false;
            }
            let facts = candidate_facts(member, pos);
            if !facts.in_playfield
                || !facts.same_zone
                || !facts.height_band_ok
                || facts.can_enter_code != 0
            {
                return false;
            }
            destinations[index] = pos;
            reserved_cells.insert(pos);
            true
        };
        overflow.retain(|&i| !try_place(i, 0, 0));
        for index in overflow {
            for &(dx, dy) in &crate::util::direction::DIRECTION_DELTAS {
                if try_place(index, dx, dy) {
                    break;
                }
            }
        }
    }

    if members.len() >= 3 && sources.len() == members.len() && members.iter().all(can_spread) {
        formation_flow::align(
            clicked_target,
            &members[anchor_index],
            members,
            &mut destinations,
            |cell| sources.contains_key(&cell),
            reserved_cells.len() < members.len(),
            &mut candidate_facts,
        );
        if reserved_cells.len() == members.len()
            && let Some(slots) = landing_slots(anchor_source_cell, &destinations)
            && slots.len() == members.len()
            && members
                .iter()
                .zip(&slots)
                .all(|(m, &s)| formation_flow::clear(candidate_facts(m, s)))
        {
            destinations = slots;
        }
    }

    destinations
}

fn centroid_3d(members: &[GroupDestinationMember]) -> [i32; 3] {
    let mut sum = [0i64; 3];
    for member in members {
        for (axis, coordinate) in member.coord.into_iter().enumerate() {
            sum[axis] += i64::from(coordinate);
        }
    }
    let count = i64::try_from(members.len()).expect("an allocated group count fits i64");
    // Division still truncates toward zero. The mean remains in the original
    // i32 coordinate range even when a 20,000-member sum exceeds it.
    sum.map(|value| i32::try_from(value / count).expect("coordinate mean fits i32"))
}

fn normalized_step(direction: (i32, i32)) -> (NativeF32Bits, NativeF32Bits) {
    let dx =
        X87Chop53::store_f32(X87Chop53::load_i32(direction.0)).expect("cell delta fits finite f32");
    let dy =
        X87Chop53::store_f32(X87Chop53::load_i32(direction.1)).expect("cell delta fits finite f32");
    if direction == (0, 0) {
        return (dx, dy);
    }

    let dx_value = X87Chop53::load_f32(dx).expect("stored cell delta is finite");
    let dy_value = X87Chop53::load_f32(dy).expect("stored cell delta is finite");
    let squared = X87Chop53::add(
        X87Chop53::mul(dx_value, dx_value),
        X87Chop53::mul(dy_value, dy_value),
    );
    let magnitude_bits =
        sqrt_approx_f32(squared).expect("map-space direction stays in finite f32 range");
    let magnitude = X87Chop53::load_f32(magnitude_bits).expect("Sqrt_Approx direction is finite");

    (
        X87Chop53::store_f32(
            X87Chop53::div(dx_value, magnitude).expect("nonzero direction has nonzero magnitude"),
        )
        .expect("normalized X fits finite f32"),
        X87Chop53::store_f32(
            X87Chop53::div(dy_value, magnitude).expect("nonzero direction has nonzero magnitude"),
        )
        .expect("normalized Y fits finite f32"),
    )
}

fn cell_center_f32(cell: i16) -> NativeF32Bits {
    let half = X87Chop53::load_f64(NativeF64Bits::HALF).expect("0.5 is finite");
    X87Chop53::store_f32(X87Chop53::add(X87Chop53::load_i32(i32::from(cell)), half))
        .expect("map cell center fits finite f32")
}

fn add_stored_f32(lhs: NativeF32Bits, rhs: NativeF32Bits) -> NativeF32Bits {
    let lhs = X87Chop53::load_f32(lhs).expect("stored candidate is finite");
    let rhs = X87Chop53::load_f32(rhs).expect("stored normalized step is finite");
    X87Chop53::store_f32(X87Chop53::add(lhs, rhs)).expect("candidate probe fits finite f32")
}

fn stored_f32_to_i16(value: NativeF32Bits) -> i16 {
    let value = X87Chop53::load_f32(value).expect("stored candidate is finite");
    X87Chop53::ftol_i64(value).expect("candidate probe fits a signed integer") as i16
}

#[cfg(all(test, tests_sim_formations))]
mod tests {
    use super::*;

    fn distribute_group_destinations(
        target: (i16, i16),
        members: &[GroupDestinationMember],
        facts: impl FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
    ) -> Vec<(i16, i16)> {
        distribute(target, members, |_, _| None, |_| false, facts)
    }

    fn distribute_with_overflow(
        target: (i16, i16),
        members: &[GroupDestinationMember],
        can_spread: impl Fn(&GroupDestinationMember) -> bool,
        facts: impl FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
    ) -> Vec<(i16, i16)> {
        distribute(target, members, |_, _| None, can_spread, facts)
    }

    fn member(command_index: usize, entity_id: u64, cell: (i16, i16)) -> GroupDestinationMember {
        GroupDestinationMember {
            command_index,
            entity_id,
            coord: [
                i32::from(cell.0) * 256 + 128,
                i32::from(cell.1) * 256 + 128,
                0,
            ],
            source_cell: cell,
            navigation_cell: (i32::from(cell.0), i32::from(cell.1)),
        }
    }

    const CLEAR: CandidateFacts = CandidateFacts {
        in_playfield: true,
        same_zone: true,
        height_band_ok: true,
        can_enter_code: 0,
    };

    #[test]
    fn only_a_complete_and_clear_bridge_landing_replaces_the_spread() {
        let group = [
            member(3, 10, (4, 4)),
            member(8, 11, (5, 4)),
            member(12, 12, (6, 4)),
        ];
        let target = (30, 4);
        let original = distribute_group_destinations(target, &group, |_, _| CLEAR);
        let landing = [(29, 6), (30, 6), (31, 6)];
        let assign = |slots: &[Cell], blocked: Option<u64>| {
            distribute(
                target,
                &group,
                |anchor, current| {
                    assert_eq!(anchor, (5, 4));
                    assert_eq!(current, &original);
                    Some(slots.to_vec())
                },
                |_| true,
                |m, cell| CandidateFacts {
                    can_enter_code: if Some(m.entity_id) == blocked && cell.1 == 6 {
                        7
                    } else {
                        0
                    },
                    ..CLEAR
                },
            )
        };
        assert_eq!(assign(&landing[..2], None), original);
        assert_eq!(assign(&landing, Some(11)), original);
        assert_eq!(assign(&landing, None), landing);
    }

    #[test]
    fn vehicles_keep_the_first_assignments_and_fill_the_rest_of_a_large_formation() {
        let group: Vec<_> = (0..1024)
            .map(|i| member(i, i as u64, (20 + (i / 32) as i16, 20 + (i % 32) as i16)))
            .collect();
        let original = distribute_group_destinations((100, 100), &group, |_, _| CLEAR);
        let occupied = |rows: &[(i16, i16)]| rows.iter().copied().collect::<BTreeSet<_>>();
        let reserved = occupied(&original);
        assert!(reserved.len() < original.len());
        let next = distribute_with_overflow((100, 100), &group, |_| true, |_, _| CLEAR);
        assert!(reserved.is_subset(&occupied(&next)));
        assert_eq!(occupied(&next).len(), group.len());
        let disabled = distribute_with_overflow((100, 100), &group, |_| false, |_, _| CLEAR);
        assert_eq!(disabled, original);
    }

    #[test]
    fn overflow_cannot_use_an_illegal_cell_or_separate_members_of_one_cell() {
        let mut group: Vec<_> = (0..16)
            .map(|i| member(i, i as u64, (10 + i as i16, 10)))
            .collect();
        group.push(member(16, 16, (25, 10)));
        let original = distribute_group_destinations((70, 70), &group, |_, _| CLEAR);
        for refusal in [
            CandidateFacts::outside_playfield(),
            CandidateFacts {
                same_zone: false,
                ..CLEAR
            },
            CandidateFacts {
                height_band_ok: false,
                ..CLEAR
            },
            CandidateFacts {
                can_enter_code: 6,
                ..CLEAR
            },
        ] {
            let next = distribute_with_overflow(
                (70, 70),
                &group,
                |_| true,
                |_, (x, y)| {
                    if y == 70 && x.abs_diff(70) <= 6 {
                        CLEAR
                    } else {
                        refusal
                    }
                },
            );
            assert_eq!(original, next);
        }
        let next = distribute_with_overflow((70, 70), &group, |_| true, |_, _| CLEAR);
        assert_eq!(next[15], next[16]);
    }

    #[test]
    fn corner_exit_keeps_the_inner_file_inside_and_the_front_row_ahead() {
        let group: Vec<_> = (0..9)
            .map(|i| member(i, i as u64, (19 + (i / 3) as i16, 39 + (i % 3) as i16)))
            .collect();
        let order = |width: i16| {
            distribute_with_overflow(
                (40, 20),
                &group,
                |_| true,
                |_, (x, y)| CandidateFacts {
                    same_zone: x > 35 || y > 35,
                    can_enter_code: if x == 22 && (y - 40).abs() <= width {
                        4
                    } else {
                        0
                    },
                    ..CLEAR
                },
            )
        };
        let routes = order(0);
        for (driver, slot) in group.iter().zip(routes) {
            let (x, y) = driver.source_cell;
            assert_eq!(slot, (y, 40 - x));
        }
        // No continuous exit left. Keep the ordinary assignments.
        let original = distribute_group_destinations((40, 20), &group, |_, _| CLEAR);
        assert_eq!(order(1), original);
    }

    #[test]
    fn a_corner_keeps_scattered_units_close_to_the_click() {
        let group = [20, 40, 60]
            .into_iter()
            .enumerate()
            .map(|(i, x)| member(i, i as u64, (x, 60)))
            .collect::<Vec<_>>();
        let target = (70, 30);
        let routes = distribute_with_overflow(
            target,
            &group,
            |_| true,
            |_, (x, y)| CandidateFacts {
                same_zone: x >= 66 || y >= 56,
                ..CLEAR
            },
        );
        let usual = distribute_group_destinations(target, &group, |_, _| CLEAR);
        assert_eq!(routes, usual);
        assert!(routes.iter().all(|slot| {
            let &(x, y) = slot;
            x.abs_diff(target.0) <= 1 && y.abs_diff(target.1) <= 1
        }));
    }

    #[test]
    fn a_shallow_detour_does_not_rotate_the_destination() {
        let group: Vec<_> = (0..9)
            .map(|i| member(i, i as u64, (19 + (i / 3) as i16, 39 + (i % 3) as i16)))
            .collect();
        let target = (72, 30);
        let routes = distribute_with_overflow(
            target,
            &group,
            |_| true,
            |_, (x, y)| CandidateFacts {
                same_zone: x > 60 || y > 37,
                ..CLEAR
            },
        );
        let original = distribute_group_destinations(target, &group, |_, _| CLEAR);
        assert_eq!(routes, original);
    }

    #[test]
    fn a_tight_destination_uses_reachable_slots_along_the_road() {
        let group: Vec<_> = (0..28)
            .map(|i| member(i, i as u64, (13 + (i / 4) as i16, 29 + (i % 4) as i16)))
            .collect();
        let routes = distribute_with_overflow(
            (40, 30),
            &group,
            |_| true,
            |_, (x, _)| CandidateFacts {
                same_zone: (40..=41).contains(&x),
                ..CLEAR
            },
        );
        let used: BTreeSet<_> = routes.into_iter().collect();
        assert_eq!(used.len(), group.len());
        assert!(
            used.iter()
                .all(|&(x, y)| (40..=41).contains(&x) && y.abs_diff(30) <= 8)
        );
    }

    #[test]
    fn large_group_keeps_centroid_and_distance_priority_past_the_native_stage() {
        let mut members = (0..20_000)
            .map(|index| GroupDestinationMember {
                command_index: index,
                entity_id: index as u64,
                coord: [115_200, 115_200, 0],
                source_cell: (450, 450),
                navigation_cell: (450, 450),
            })
            .collect::<Vec<_>>();
        // The anchor stands alone in its cell, so the next member in distance
        // order probes rather than sharing the anchor's clicked cell.
        let anchor = members.last_mut().unwrap();
        anchor.coord = [115_199, 115_199, 0];
        anchor.source_cell = (449, 449);
        anchor.navigation_cell = (449, 449);
        assert_eq!(centroid_3d(&members), [115_199, 115_199, 0]);
        let mut first_probe = None;
        let assigned = distribute_group_destinations((460, 460), &members, |member, _| {
            first_probe.get_or_insert(member.command_index);
            CLEAR
        });
        // The final member is the anchor; its index must not outweigh a
        // smaller distance, as a distance*1000+index key would allow.
        assert_eq!(first_probe, Some(0));
        assert_eq!(assigned.len(), members.len());
        assert_eq!(assigned[19_999], (460, 460));
        assert!(assigned[..19_999].iter().all(|entry| *entry == (461, 461)));
    }

    #[test]
    fn normal_group_uses_centroid_anchor_distance_order_and_directional_probes() {
        let members = [
            member(0, 10, (10, 10)),
            member(1, 11, (12, 10)),
            member(2, 12, (10, 12)),
        ];

        let assignments = distribute_group_destinations((20, 20), &members, |_, _| CLEAR);

        assert_eq!(assignments, vec![(20, 20), (21, 20), (20, 21),]);
    }

    #[test]
    fn congested_ray_keeps_fallback_after_an_earlier_bad_probe() {
        let members = [member(0, 10, (10, 10)), member(1, 11, (12, 10))];
        let mut probes = Vec::new();

        let assignments = distribute_group_destinations((20, 20), &members, |_, candidate| {
            probes.push(candidate);
            CandidateFacts {
                can_enter_code: if candidate == (19, 20) { 5 } else { 0 },
                ..CLEAR
            }
        });

        assert_eq!(probes, vec![(19, 20), (18, 20)]);
        assert_eq!(assignments, vec![(20, 20), (20, 20),]);
    }

    #[test]
    fn playfield_boundary_aborts_the_ray_on_its_first_outside_probe() {
        let members = [member(0, 10, (10, 10)), member(1, 11, (12, 10))];
        let mut probes = Vec::new();

        let assignments = distribute_group_destinations((20, 20), &members, |_, candidate| {
            probes.push(candidate);
            CandidateFacts::outside_playfield()
        });

        assert_eq!(probes, vec![(19, 20)]);
        assert_eq!(assignments[0], (20, 20));
        assert_eq!(assignments[1], (20, 20));
    }

    #[test]
    fn later_members_from_the_same_source_cell_share_one_assignment() {
        let members = [
            member(0, 10, (10, 10)),
            member(1, 11, (14, 10)),
            member(2, 12, (14, 10)),
            member(3, 13, (6, 10)),
        ];
        let mut evaluated_ids = Vec::new();

        let assignments = distribute_group_destinations((20, 20), &members, |member, _| {
            evaluated_ids.push(member.entity_id);
            CLEAR
        });

        assert_eq!(assignments[1], (21, 20));
        assert_eq!(assignments[2], (21, 20));
        assert!(!evaluated_ids.contains(&12));
    }

    /// The first sorted member takes the clicked cell and jumps (`0x0064D251`)
    /// into the same-cell scan every member runs (`0x0064D76B..0x0064D889`):
    /// a cell-mate already heading east shares that cell without probing, so
    /// the next member's ray is not pushed a cell further out.
    #[test]
    fn the_first_members_cell_mates_take_the_clicked_cell_unprobed() {
        let mut heading_east = member(1, 11, (10, 10));
        heading_east.coord[0] -= 64;
        heading_east.navigation_cell = (11, 10);
        let members = [
            member(0, 10, (10, 10)),
            heading_east,
            member(2, 12, (12, 10)),
        ];
        let mut evaluated_ids = Vec::new();

        let assignments = distribute_group_destinations((20, 20), &members, |member, _| {
            evaluated_ids.push(member.entity_id);
            CLEAR
        });

        assert_eq!(assignments[1], (20, 20));
        assert_eq!(assignments[2], (21, 20));
        assert_eq!(evaluated_ids, [12]);
    }
}
