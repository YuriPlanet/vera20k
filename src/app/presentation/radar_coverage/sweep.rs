//! The map pulse and rotating array are two ways a beam can cross a target.
//! Both produce a single reported position shared by the two projections.

use super::{BTreeMap, Radar, ground::REACH, steering::direction};

/// Every arc completes a pass in four seconds, including a short gap at the end.
pub(super) const PERIOD: f64 = 4.;
const SPAN: f32 = REACH + 2.;

#[derive(PartialEq, Eq, Debug)]
pub(super) enum Reading {
    Live,
    Sample,
    Wait,
}

#[derive(Clone, Copy)]
pub(super) struct Receiver<'a> {
    pub id: u64,
    pub radar: &'a Radar,
    /// Only an intentional survey advances this arc. Re-aiming an array
    /// cannot turn a pulse that has already passed into a fresh detection.
    pub swept: u32,
}

impl Receiver<'_> {
    fn crossed(self, at: [f32; 2]) -> bool {
        if self.swept == 0 {
            return false;
        }
        let Some(sector) = self.radar.source.sector else {
            return false;
        };
        let [x, y] = self.radar.source.emitter.center;
        let target = direction([at[0] - x, at[1] - y]);
        u32::from(sector.bearing.wrapping_sub(target)) < self.swept
    }
}

#[derive(Default)]
struct Gate {
    next: u64,
    observed: u64,
    /// Receivers that saw this target ahead of their pulse on the last
    /// update. No hidden positions are saved between observations.
    ahead: Vec<u64>,
}

#[derive(Default)]
pub(super) struct Sweep {
    pub radius: f32,
    previous: f32,
    pass: u64,
    gates: BTreeMap<u64, Gate>,
    scratch: Vec<u64>,
}

impl Sweep {
    pub fn advance(&mut self, now: f64) {
        let pass = (now / PERIOD) as u64;
        self.previous = if self.pass == pass { self.radius } else { 0. };
        self.pass = pass;
        self.radius = ((now % PERIOD) / PERIOD) as f32 * SPAN;
    }

    /// Preserve the four-second cadence as the aperture changes. The
    /// minimap reads the same front used to admit a new contact.
    pub fn radius_at(&self, reach: f32) -> f32 {
        self.radius * (reach / REACH)
    }

    /// A combined texture may interpolate corners supplied by different
    /// stations. Require one real receiver and constrain drift to its field.
    pub fn read<'a>(
        &mut self,
        id: u64,
        at: [f32; 2],
        receivers: &[Receiver<'a>],
        update: u64,
    ) -> Option<(Reading, &'a Radar)> {
        let mut conventional = None;
        let mut directional = None;
        let mut hit = None;
        self.scratch.clear();
        let previous = self.gates.get(&id);
        for &receiver in receivers {
            let radar = receiver.radar;
            if !radar.cover.sees(at) {
                continue;
            }
            if radar.source.sector.is_none() {
                conventional = Some(radar);
                continue;
            }
            directional = Some(radar);
            let distance = radar.source.emitter.distance(at);
            // The same station must have been waiting ahead of its wave
            // for a fast approach to count as a crossing between pictures.
            let reach = radar.source.reach();
            let behind = distance <= self.radius_at(reach);
            let radial = behind
                && (distance > self.previous * (reach / REACH)
                    || previous.is_some_and(|gate| gate.ahead.contains(&receiver.id)));
            if radial || receiver.crossed(at) {
                hit = Some(radar);
                break;
            }
            if !behind {
                self.scratch.push(receiver.id);
            }
        }
        let Some(beam) = directional else {
            return conventional.map(|r| (Reading::Live, r));
        };
        let gate = self.gates.entry(id).or_default();
        gate.observed = update;
        std::mem::swap(&mut gate.ahead, &mut self.scratch);
        if let Some(radar) = hit
            && gate.next <= self.pass
        {
            gate.next = self.pass + 1;
            return Some((Reading::Sample, radar));
        }
        Some((Reading::Wait, beam))
    }

    pub fn end_frame(&mut self, update: u64) {
        self.gates.retain(|_, gate| gate.observed == update);
    }
}
