//! Optional fire support. An independent mission always takes precedence.
use super::*;

pub(super) struct Push {
    pub troops: Vec<u64>,
    pub center: (u16, u16),
    speed: i32,
    goal: (u16, u16),
}

impl Push {
    pub fn current(
        view: &View,
        state: &ArmyState,
        profiles: &Profiles,
        tuning: &BrainTuning,
    ) -> Option<Self> {
        if !tuning.next_gen
            || !tuning.multi_tactics
            || state.mode != Mode::Advance
            || state.target.is_none()
        {
            return None;
        }
        let column: Vec<_> = state
            .wave
            .iter()
            .filter_map(|&id| view.unit(id))
            .filter(|u| {
                !u.airborne && !u.docked && matches!(u.kind, Kind::Vehicle | Kind::Infantry)
            })
            .collect();
        if column.len() < 3 {
            return None;
        }
        let mut speeds: Vec<_> = column
            .iter()
            .filter_map(|u| profiles.get(u.type_id))
            .map(|p| p.speed.max(1))
            .collect();
        speeds.sort_unstable();
        Some(Self {
            troops: column.iter().map(|u| u.id).collect(),
            center: centroid(&column)?,
            speed: *speeds.get(speeds.len() / 4)?,
            goal: state.target_cell,
        })
    }

    // Compare expected contact times, not simultaneous order issue times.
    pub fn overlaps(&self, site: (u16, u16), eta: i64) -> bool {
        if distance_sq(site, self.goal) > 16 * 16 {
            return false;
        }
        let approach = (isqrt(distance_sq(self.center, site)) - 6).max(0);
        let land = i64::from(approach) * 128 / i64::from(self.speed);
        (land - eta).abs() <= 120
    }
}

pub(super) fn breach(gain: i64, loss: i64, flight: i64, lethal: bool) -> bool {
    // A modest shortfall may be justified by removing a gun for the
    // column. Never spend half the flight or accept a nonlethal hit.
    lethal && gain > 0 && gain * 5 >= loss * 4 && loss * 2 < flight
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn support_only_for_the_same_front_and_contact_window() {
    let p = Push {
        troops: vec![1, 2, 3],
        center: (10, 10),
        speed: 8,
        goal: (40, 10),
    };
    assert!(p.overlaps((40, 10), 390));
    assert!(!p.overlaps((40, 10), 0));
    assert!(!p.overlaps((40, 10), 600));
    assert!(!p.overlaps((10, 40), 390));
    assert!(breach(850, 1000, 3000, true));
    assert!(!breach(850, 1000, 3000, false));
    assert!(!breach(850, 1000, 2000, true));
    assert!(!breach(500, 1000, 3000, true));
}
