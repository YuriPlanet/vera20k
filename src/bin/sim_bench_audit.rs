//! Confirm the live battle roster before timing. Optionally audit every frame.
//! Only the seated houses count. Track survivors by ID so reinforcements
//! never count as movement.

use super::{AiDifficulty, AiProfile, BATTLE_WARMUP, InternedId, SimRuntime, computer_house_name};

use vera20k_core::sim::entity_store::HotRow;
use vera20k_core::sim::game_entity::GameEntity;

/// Count the same mobile units in the progress samples and the full audit.
/// A dying actor can retain a position while its death animation plays.
pub(super) fn live_mobile(
    runtime: &SimRuntime,
) -> impl Iterator<Item = (u64, &GameEntity, HotRow)> {
    runtime
        .simulation
        .entities()
        .iter_with_hot()
        .filter(|(_, actor, hot)| {
            actor.category().is_foot()
                && actor.locomotor.is_some()
                && hot.status().reachable_in_cell_list(hot.is_alive())
        })
}

/// Map and mode rules can override a requested profile. Read the loaded
/// houses by seat, excluding the neutral and special system houses.
pub(super) fn roster(
    runtime: &SimRuntime,
    computers: usize,
    requested: &[AiDifficulty],
) -> Result<Vec<InternedId>, String> {
    let sim = &runtime.simulation;
    let human = sim
        .session()
        .current_house()
        .filter(|id| {
            sim.houses()
                .get(id)
                .is_some_and(|h| h.is_human() && !h.multiplay_passive())
        })
        .ok_or("battle needs a playing human seat")?;
    let mut players = vec![human];
    let (mut original, mut vera, mut adaptive, mut commanders) = (0, 0, 0, 0);
    for seat in 0..computers {
        let name = computer_house_name(seat);
        let id = sim
            .interner()
            .get(&name)
            .ok_or_else(|| format!("missing {name}"))?;
        let house = sim
            .houses()
            .get(&id)
            .filter(|h| !h.is_human() && !h.multiplay_passive() && !h.bot_seat())
            .ok_or_else(|| format!("battle needs an active computer at {name}"))?;
        let profile = house.ai_profile();
        if requested.get(seat).or(requested.first()) == Some(&AiDifficulty::Vera)
            && (profile != AiProfile::Adaptive || !house.plays_commander())
        {
            return Err(format!(
                "{name} did not load an adaptive commander (profile {profile:?})"
            ));
        }
        match profile {
            AiProfile::Original => original += 1,
            AiProfile::Vera => vera += 1,
            AiProfile::Adaptive => adaptive += 1,
        }
        commanders += usize::from(house.plays_commander());
        players.push(id);
    }
    println!(
        "battle_roster human=1 computers={computers} original={original} vera={vera} adaptive={adaptive} commanders={commanders}"
    );
    Ok(players)
}

#[derive(Clone, Copy, Default)]
struct Turns {
    last: Option<i64>,
    count: u64,
}
impl Turns {
    // At the warm-up boundary a clock contributes its initial reading only.
    fn observe(&mut self, clock: impl Into<i64>) {
        let now = clock.into();
        self.count += u64::from(self.last.replace(now).is_some_and(|before| now > before));
    }
}

#[derive(Clone, Copy, Default)]
struct Computer {
    strategy: Turns,
    teams: Turns,
    commander: Turns,
}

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
    computers: Vec<Computer>,
}

impl BattleAudit {
    pub(super) fn new(players: Vec<InternedId>) -> Self {
        Self {
            computers: vec![Computer::default(); players.len().saturating_sub(1)],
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
        // Both sorts of computer run house strategy. Team creation and
        // commander decisions have their own clocks and independent periods.
        for (seat, activity) in self.players.iter().skip(1).zip(&mut self.computers) {
            if let Some(house) = sim.houses().get(seat) {
                activity
                    .strategy
                    .observe(house.strategy_timer().start_frame());
                activity
                    .teams
                    .observe(house.team_creation().timer().start_frame());
                if let Some(ai) = house.vera_commander() {
                    activity.commander.observe(ai.next_think);
                }
            }
        }
        let mut present = vec![false; self.players.len()];
        let mut targeting = 0;
        self.current.clear();
        let mut previous = self.previous.iter().peekable();
        for (id, unit, hot) in live_mobile(runtime) {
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
        let totals = |read: fn(&Computer) -> Turns| {
            let counts = self
                .computers
                .iter()
                .map(|ai| read(ai).count)
                .filter(|&n| n > 0);
            (
                counts.clone().count(),
                counts.clone().sum::<u64>(),
                counts.min().unwrap_or(0),
            )
        };
        let (thinking, thinks, min_thinks) = totals(|ai| ai.commander);
        println!("battle_ai thinking={thinking} thinks={thinks} min_thinks={min_thinks}");
        let (strategy_houses, strategy_turns, _) = totals(|ai| ai.strategy);
        let (team_houses, team_checks, _) = totals(|ai| ai.teams);
        println!(
            "battle_houses strategy_houses={strategy_houses} strategy_turns={strategy_turns} team_houses={team_houses} team_checks={team_checks}"
        );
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

#[test]
fn the_audit_counts_advancing_clocks_after_the_warmup_reading() {
    let mut counter = Turns::default();
    for frame in [105, 105, 212, 212, 212, 318] {
        counter.observe(frame);
    }
    assert_eq!(counter.count, 2);
}
