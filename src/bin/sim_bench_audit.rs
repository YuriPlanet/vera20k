//! Optional full-population check for a separate, untimed battle run.
//! Only the seated houses count. Track survivors by ID so reinforcements
//! never count as movement.

use super::{BATTLE_WARMUP, EntityCategory, InternedId, SimRuntime, computer_house_name};

#[derive(Default)]
pub(super) struct BattleAudit {
    players: Vec<InternedId>,
    previous: Vec<(u64, (u16, u16, i32, i32))>,
    current: Vec<(u64, (u16, u16, i32, i32))>,
    frames: u64,
    min_mobile: usize,
    min_houses: usize,
    moving: u64,
    targeting: u64,
    shots: u64,
}

impl BattleAudit {
    pub(super) fn new(runtime: &SimRuntime, computers: usize) -> Self {
        let sim = &runtime.simulation;
        let players = sim
            .houses()
            .order()
            .iter()
            .copied()
            .filter(|&id| {
                Some(id) == sim.session().current_house()
                    || (0..computers).any(|seat| computer_house_name(seat) == sim.resolve(id))
            })
            .collect();
        Self {
            players,
            min_mobile: usize::MAX,
            min_houses: usize::MAX,
            ..Self::default()
        }
    }

    pub(super) fn observe(&mut self, runtime: &SimRuntime, tick: u64) {
        if tick < BATTLE_WARMUP {
            return;
        }
        let sim = &runtime.simulation;
        let mut present = vec![false; self.players.len()];
        let mut targeting = 0;
        self.current.clear();
        let mut previous = self.previous.iter().peekable();
        for (id, unit, hot) in sim.entities().iter_with_hot() {
            if unit.category() == EntityCategory::Structure
                || !hot.is_alive()
                || hot.status().in_limbo()
            {
                continue;
            }
            let Some(seat) = self
                .players
                .iter()
                .position(|&player| player == unit.owner())
            else {
                continue;
            };
            present[seat] = true;
            targeting += u64::from(hot.attack_target().target().is_some());
            let p = unit.position;
            let xy = (p.rx(), p.ry(), p.sub_x().to_bits(), p.sub_y().to_bits());
            while previous.next_if(|(old, _)| *old < id).is_some() {}
            if let Some((_, old_xy)) = previous.next_if(|(old, _)| *old == id) {
                self.moving += u64::from(*old_xy != xy);
            }
            self.current.push((id, xy));
        }
        std::mem::swap(&mut self.previous, &mut self.current);
        if tick > BATTLE_WARMUP {
            self.frames += 1;
            self.min_mobile = self.min_mobile.min(self.previous.len());
            self.min_houses = self
                .min_houses
                .min(present.iter().filter(|&&live| live).count());
            self.targeting += targeting;
            self.shots += sim.projectiles().len() as u64;
        }
    }

    pub(super) fn report(&self, floor: usize, seats: usize) -> Result<(), String> {
        if self.frames == 0 {
            return Err("battle audit needs frames after warm-up".into());
        }
        let mean = |sum: u64| sum as f64 / self.frames as f64;
        println!(
            "battle_audit ticks={} min_mobile={} min_houses={} moving_mean={:.1} targeting_mean={:.1} shots_mean={:.1}",
            self.frames,
            self.min_mobile,
            self.min_houses,
            mean(self.moving),
            mean(self.targeting),
            mean(self.shots)
        );
        if self.min_houses < seats || self.min_mobile < floor {
            return Err(format!(
                "battle audit needs {floor} live mobile units across {seats} seats every measured frame"
            ));
        }
        Ok(())
    }
}
