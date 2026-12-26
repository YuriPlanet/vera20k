//! Orders for directional radar arrays. The unit panel reads the operator's
//! settings and sends these orders without owning any scanning state.
use super::RadarCoverage;
use super::steering::{MAX_TILT, Mode, Order, Tracker};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::app::presentation) struct Controls {
    pub selection: Vec<u64>,
    pub current: Option<u64>,
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::presentation) enum Key {
    Pin,
    Width,
    Raise,
    Level,
    Lower,
    Order(Order),
}

impl Controls {
    /// Follow actual selection order. Screen draw order changes as the
    /// trucks move past one another, so it must never pick a new leader.
    pub fn resolve(&mut self, order: &[u64], arrays: &mut BTreeMap<u64, Tracker>) {
        self.selection.sort_unstable();
        let lead = match self.selection.as_slice() {
            [] => None,
            [id] => Some(*id),
            group => {
                let member = |id: &u64| group.binary_search(id).is_ok();
                order
                    .iter()
                    .copied()
                    .find(member)
                    .or_else(|| self.current.filter(member))
                    .or(Some(group[0]))
            }
        };
        self.current = lead;
        let Some(lead_id) = lead.filter(|_| self.selection.len() > 1) else {
            return;
        };
        let Some(lead) = arrays.get(&lead_id) else {
            return;
        };
        let (direction, width, tilt) = (lead.steering_order(), lead.width, lead.tilt);
        for &id in &self.selection {
            if id == lead_id {
                continue;
            }
            let Some(truck) = arrays.get_mut(&id) else {
                continue;
            };
            // Do not restart the steering timer, copy a transient sweep, or
            // synchronise the live bearings of independently searching units.
            if truck.steering_order() != direction {
                truck.order(direction);
            }
            if truck.width != width {
                truck.order(Order::Width(width));
            }
            if truck.tilt != tilt {
                truck.order(Order::Tilt(tilt));
            }
        }
    }

    fn group(&self, arrays: &BTreeMap<u64, Tracker>) -> Group {
        let mut group = Group::default();
        for member in self.selection.iter().filter_map(|id| arrays.get(id)) {
            group.count += 1;
            group.air |= member.following_air();
            group.online += usize::from(member.linked());
            group.ready += usize::from(member.linked() && !member.scanning());
        }
        group
    }
}

#[derive(Default)]
pub(in crate::app::presentation) struct Group {
    pub online: usize,
    pub air: bool,
    pub ready: usize,
    pub count: usize,
}

impl Group {
    pub fn status(&self, lead: &Tracker) -> &'static str {
        if self.count == 1 {
            lead.status()
        } else if self.online == 0 {
            "NO LINK"
        } else if self.online < self.count {
            "PARTIAL"
        } else if self.air {
            "AIR TRACK"
        } else if lead.mode == Mode::AirTrack {
            "Air search"
        } else if self.ready == 0 {
            "SWEEP"
        } else {
            "LINKED"
        }
    }
}

pub(in crate::app::presentation) struct Readout<'a> {
    pub tracker: &'a Tracker,
    pub group: Group,
    pub pinned: bool,
    pub returns: Option<(f32, usize)>,
}

impl RadarCoverage {
    pub(in crate::app::presentation) fn readout(&self, expanded: bool) -> Option<Readout<'_>> {
        let (id, tracker) = self.display_array(self.controls.current?)?;
        let returns = self.radars.get(&id).filter(|_| expanded).map(|radar| {
            let reach = if tracker.air_only() {
                tracker.air_reach()
            } else {
                radar.source.reach()
            };
            let count = self
                .contacts
                .iter()
                .filter(|&(&contact_id, mark)| {
                    let [x, y, _] = mark.at;
                    mark.goes.is_none()
                        && (!tracker.air_only() || mark.airborne)
                        && radar.source.emitter.distance([x, y]) <= reach
                        && (radar.cover.sees([x, y])
                            || (mark.airborne
                                && tracker.receives_air(
                                    radar.source.emitter,
                                    &self.relief,
                                    contact_id,
                                    mark.at,
                                )))
                })
                .count();
            (reach, count)
        });
        Some(Readout {
            tracker,
            group: self.controls.group(&self.arrays),
            pinned: self.controls.pinned,
            returns,
        })
    }

    /// One operator action defines one group order, including a common
    /// fixed bearing when Hold is pressed during a turn.
    fn command(&mut self, hit: Key) {
        let Some((_, shown)) = self.controls.current.and_then(|id| self.display_array(id)) else {
            return;
        };
        let order = match hit {
            Key::Width => Order::Width(shown.next_width()),
            Key::Raise => Order::Tilt(Some(
                shown
                    .tilt
                    .unwrap_or(shown.elevation)
                    .saturating_add(12)
                    .min(MAX_TILT),
            )),
            Key::Lower => Order::Tilt(Some(
                shown.tilt.unwrap_or(shown.elevation).saturating_sub(12),
            )),
            Key::Level => Order::Tilt(None),
            Key::Order(Order::Mode(Mode::Hold)) => Order::Point(shown.bearing),
            Key::Order(order) => order,
            Key::Pin => return,
        };
        for id in &self.controls.selection {
            if let Some(member) = self.arrays.get_mut(id) {
                if matches!(order, Order::Mode(Mode::Auto | Mode::AirTrack)) {
                    member.order(Order::Tilt(None));
                }
                member.order(order);
            }
        }
    }

    pub(in crate::app::presentation) fn operate(&mut self, key: Key) {
        if self.controls.current.is_none() {
            return;
        }
        if key == Key::Pin {
            self.controls.pinned = !self.controls.pinned;
        } else {
            self.command(key);
        }
        self.picture = self.picture.wrapping_add(1);
        self.moved = true;
    }
}

#[cfg(all(test, tests_app_presentation))]
impl RadarCoverage {
    pub(in crate::app::presentation) fn panel_fixture_axis(bearing: u16) -> [f32; 2] {
        super::Sector {
            bearing,
            degrees: 120,
        }
        .axis()
    }

    pub(in crate::app::presentation) fn update_panel_fixture(
        &mut self,
        frame: u32,
        second_online: bool,
    ) {
        use super::{Emitter, steering::Situation};
        for (&id, t) in &mut self.arrays {
            t.steer(
                Situation {
                    frame,
                    now: f64::from(frame) * 0.02,
                    online: id != 9 || second_online,
                    route: None,
                    base: None,
                    emitter: Emitter {
                        center: [24.5, 24.5],
                    },
                    neighbours: &[],
                    terrain: None,
                    relief: None,
                    altitude: 0.,
                    air: &[],
                },
                std::iter::empty(),
            );
            t.seen += 1;
        }
    }
}
