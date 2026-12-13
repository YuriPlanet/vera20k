//! MegaMission group-destination adjustment.
//!
//! Active `gamemd.exe` does not spread a selected group in radial rings.  For
//! each consecutive equal-action/equal-target run, `0x0064CDA0` resolves the
//! FootClass members, chooses the member nearest the group's 3D centroid as an
//! anchor, sorts by 3D distance from that anchor, gives the first the clicked
//! cell, and probes six cells along each other member's anchor-relative
//! direction. Members in an assigned member's source cell, the first's
//! included, take its destination unprobed.

use std::collections::{BTreeMap, BTreeSet};

use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, X87Chop53, distance_3d_leptons, sqrt_approx_f32,
};

#[path = "formation_flow.rs"]
mod formation_flow;

const MAX_CANDIDATE_PROBES: usize = 6;

fn spread_reach(source_cells: usize) -> i32 {
    source_cells.isqrt().max(MAX_CANDIDATE_PROBES) as i32
}

/// One resolved FootClass member in its original staged-command order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupDestinationMember {
    /// Offset of this command within the staged run.
    pub command_index: usize,
    pub entity_id: u64,
    /// Native object coordinates in leptons.
    pub coord: [i32; 3],
    /// Cell returned by the member's source-cell virtual.
    pub source_cell: (i16, i16),
    /// Cell of the member's navigation coordinate (vt+0x4C at `0x0064D27A`:
    /// the active locomotor's head, else its Location). Its probe ray starts
    /// here, which is one cell ahead of `coord` for a member on the move.
    pub navigation_cell: (i32, i32),
}

/// Read-only results of the native candidate gates.
///
/// The caller computes these in native order: playfield, zone, then
/// `Can_Enter_Cell`.  The distributor deliberately interprets the return code
/// only after the temporary-reservation and height gates.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupDestinationAssignment {
    pub command_index: usize,
    pub destination: (i16, i16),
}

/// Reproduce active retail `0x0064CDA0` for one already-filtered MegaMission run.
///
/// `members` must preserve staged-event order.  The callback is invoked at most
/// six times per independently assigned member and supplies the map/world gates
/// that this pure mechanism cannot own.
pub fn distribute_group_destinations<F>(
    clicked_target: (i16, i16),
    members: &[GroupDestinationMember],
    candidate_facts: F,
) -> Vec<GroupDestinationAssignment>
where
    F: FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
{
    distribute_with_overflow(clicked_target, members, |_| false, candidate_facts)
}

/// Run the usual spread first. A ground vehicle sharing its last choice
/// with an earlier driver may then take a free place in the translated
/// formation. Existing assignments always have first claim.
pub fn distribute_with_overflow(
    clicked_target: (i16, i16),
    members: &[GroupDestinationMember],
    can_spread: impl Fn(&GroupDestinationMember) -> bool,
    candidate_facts: impl FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
) -> Vec<GroupDestinationAssignment> {
    distribute_on_terrain(clicked_target, members, None, can_spread, candidate_facts)
}

/// Apply the normal spread and validate any proposed bridge landing
/// against the same individual movement checks before exchanging slots.
pub fn distribute_on_terrain(
    clicked_target: (i16, i16),
    members: &[GroupDestinationMember],
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    can_spread: impl Fn(&GroupDestinationMember) -> bool,
    mut candidate_facts: impl FnMut(&GroupDestinationMember, (i16, i16)) -> CandidateFacts,
) -> Vec<GroupDestinationAssignment> {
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

    let mut sorted_indices = (0..members.len()).collect::<Vec<_>>();
    sorted_indices.sort_unstable_by_key(|&index| {
        (
            distance_3d_leptons(members[index].coord, anchor_coord),
            index,
        )
    });
    // The native 256-entry stage could pack index after distance*1000.
    // VERA's larger stage keeps the same ordering as a tuple and indexes the
    // unchanged same-source-cell rule instead of rescanning every later unit.
    let mut source_members = BTreeMap::<_, Vec<_>>::new();
    for (index, member) in members.iter().enumerate() {
        source_members
            .entry(member.source_cell)
            .or_default()
            .push(index);
    }

    let mut destinations = vec![clicked_target; members.len()];
    let mut assigned = vec![false; members.len()];
    let mut reserved_cells = BTreeSet::new();
    let mut overflow = Vec::new();

    // The first member keeps the clicked cell unprobed and reserves it
    // (`0x0064D229` falls through for n == 0), then jumps (`0x0064D251`) into
    // the same-cell scan every member's assignment ends with.
    let first_index = sorted_indices[0];
    assigned[first_index] = true;
    reserved_cells.insert(clicked_target);
    assign_cell_mates(
        &source_members[&members[first_index].source_cell],
        clicked_target,
        &mut destinations,
        &mut assigned,
    );

    for sorted_position in 1..sorted_indices.len() {
        let member_index = sorted_indices[sorted_position];
        if assigned[member_index] {
            continue;
        }
        let member = &members[member_index];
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
        assigned[member_index] = true;
        if !reserved_cells.insert(chosen)
            && source_members[&member.source_cell].len() == 1
            && can_spread(member)
        {
            overflow.push(member_index);
        }
        assign_cell_mates(
            &source_members[&member.source_cell],
            chosen,
            &mut destinations,
            &mut assigned,
        );
    }

    // Keep an outlying vehicle from moving the destination far away
    // from the click. For a compact group this covers its full footprint.
    // Probe each driver's translated cell first. Only the remaining
    // conflicts need to try neighbouring cells.
    if !overflow.is_empty() {
        let reach = spread_reach(source_members.len());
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

    if members.len() >= 3 && source_members.len() == members.len() && members.iter().all(can_spread)
    {
        formation_flow::align(
            clicked_target,
            &members[anchor_index],
            members,
            &mut destinations,
            &source_members,
            reserved_cells.len() < members.len(),
            &mut candidate_facts,
        );
        if reserved_cells.len() == members.len()
            && let Some(terrain) = terrain
            && let Some(slots) = crate::sim::pathfinding::Passage::landing_slots(
                terrain,
                (anchor_source_cell.0 as u16, anchor_source_cell.1 as u16),
                (clicked_target.0 as u16, clicked_target.1 as u16),
                members.iter().map(|m| m.source_cell),
                &destinations,
            )
            && members
                .iter()
                .zip(&slots)
                .all(|(m, &s)| formation_flow::clear(candidate_facts(m, s)))
        {
            destinations = slots;
        }
    }

    members
        .iter()
        .enumerate()
        .map(|(index, member)| GroupDestinationAssignment {
            command_index: member.command_index,
            destination: destinations[index],
        })
        .collect()
}

/// The same-cell scan that ends every member's assignment, the first's
/// included (`0x0064D76B..0x0064D889`, comparing the source-cell virtual
/// `vt+0x1B8` at `0x0064D7B9..0x0064D7CA`): each member not yet assigned
/// whose source cell is this member's takes the same destination unprobed.
/// This is the native reason grouped infantry can share a cell; there is no
/// category-based "three infantry" rule here.
fn assign_cell_mates(
    cell_mates: &[usize],
    destination: (i16, i16),
    destinations: &mut [(i16, i16)],
    assigned: &mut [bool],
) {
    for &index in cell_mates {
        if !assigned[index] {
            destinations[index] = destination;
            assigned[index] = true;
        }
    }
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

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;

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
    fn vehicles_keep_the_first_assignments_and_fill_the_rest_of_a_large_formation() {
        let group: Vec<_> = (0..1024)
            .map(|i| member(i, i as u64, (20 + (i / 32) as i16, 20 + (i % 32) as i16)))
            .collect();
        let original = distribute_group_destinations((100, 100), &group, |_, _| CLEAR);
        let occupied = |rows: &[GroupDestinationAssignment]| {
            rows.iter().map(|m| m.destination).collect::<BTreeSet<_>>()
        };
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
        assert_eq!(next[15].destination, next[16].destination);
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
            assert_eq!(slot.destination, (y, 40 - x));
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
            let (x, y) = slot.destination;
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
        let used: BTreeSet<_> = routes.iter().map(|slot| slot.destination).collect();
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
        assert_eq!(assigned[19_999].destination, (460, 460));
        assert!(
            assigned[..19_999]
                .iter()
                .all(|entry| entry.destination == (461, 461))
        );
    }

    #[test]
    fn normal_group_uses_centroid_anchor_distance_order_and_directional_probes() {
        let members = [
            member(0, 10, (10, 10)),
            member(1, 11, (12, 10)),
            member(2, 12, (10, 12)),
        ];

        let assignments = distribute_group_destinations((20, 20), &members, |_, _| CLEAR);

        assert_eq!(
            assignments,
            vec![
                GroupDestinationAssignment {
                    command_index: 0,
                    destination: (20, 20),
                },
                GroupDestinationAssignment {
                    command_index: 1,
                    destination: (21, 20),
                },
                GroupDestinationAssignment {
                    command_index: 2,
                    destination: (20, 21),
                },
            ]
        );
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
        assert_eq!(
            assignments,
            vec![
                GroupDestinationAssignment {
                    command_index: 0,
                    destination: (20, 20),
                },
                GroupDestinationAssignment {
                    command_index: 1,
                    destination: (20, 20),
                },
            ]
        );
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
        assert_eq!(assignments[0].destination, (20, 20));
        assert_eq!(assignments[1].destination, (20, 20));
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

        assert_eq!(assignments[1].destination, (21, 20));
        assert_eq!(assignments[2].destination, (21, 20));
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

        assert_eq!(assignments[1].destination, (20, 20));
        assert_eq!(assignments[2].destination, (21, 20));
        assert_eq!(evaluated_ids, [12]);
    }
}
