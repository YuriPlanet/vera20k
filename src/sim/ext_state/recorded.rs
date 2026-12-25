//! Spectator input for a bot seat. A tape contains successful host calls,
//! never instructions, executable paths, model data or writable world state.
//! Orders are issued during the module phase. They pass through the same
//! validation, queue, and next-frame receiver as a running bot's orders.

use super::{ExtModules, ModuleSource, PendingOrder};
use serde::{Deserialize, Serialize};
use std::hash::Hash;
use vera20k_wasm_ext_abi::ActionParams;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedBotInput {
    pub seat: u8,
    pub operation: BotOperation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum BotOperation {
    Order {
        house: i64,
        kind: i32,
        target: i64,
        value: i64,
        units: Vec<i64>,
    },
    Set {
        reference: i64,
        prop: i32,
        value: i64,
    },
    Action {
        kind: i32,
        target: i64,
        params: ActionParams,
        text: String,
    },
    /// The bot faulted here. The native AI plays its house from now on.
    Stop { reason: String },
}

/// Bounds of one frame's inputs, for the recorder and the reader alike.
const MAX_INPUTS: usize = 4096;
const MAX_TEXT: usize = 1024;

// Transient, outside both player saves and network state. Only a launcher
// constructed by the replay reader may reserve seats without loading Wasm.
#[derive(Default)]
pub struct RecordedBots {
    seats: Vec<u8>,
    stopped: Vec<u8>,
    capturing: bool,
    inputs: Vec<RecordedBotInput>,
    orders: Vec<PendingOrder>,
    error: Option<String>,
}

impl RecordedBots {
    pub fn playing(&self) -> bool {
        !self.seats.is_empty()
    }

    pub fn seats(&self) -> &[u8] {
        &self.seats
    }

    pub(crate) fn reserve(&mut self, roster: &[(u8, String)]) {
        self.seats = roster.iter().map(|r| r.0).collect();
    }

    /// Seats for a playback fixture outside this crate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reserve_for_test(&mut self, roster: &[(u8, String)]) {
        self.reserve(roster);
    }

    pub(crate) fn resume(&mut self, source: &Self, stopped: Vec<u8>, orders: Vec<PendingOrder>) {
        self.seats.clone_from(&source.seats);
        self.stopped = stopped;
        self.orders = orders;
    }

    pub(crate) fn capturing(&self) -> bool {
        self.capturing
    }

    /// The seats whose bot stopped earlier in the recording.
    pub fn stopped(&self) -> &[u8] {
        &self.stopped
    }

    /// A stopped seat's bot decides nothing more.
    pub fn stop(&mut self, seat: u8) {
        self.stopped.push(seat);
    }

    /// The orders of one seat, in the order its bot issued them.
    pub fn issue(&mut self, orders: &mut Vec<PendingOrder>) {
        self.orders.append(orders);
    }

    /// The orders issued before frame `now`, whose command step has come.
    pub fn take_due(&mut self, now: u32) -> Vec<PendingOrder> {
        let (due, waiting) = std::mem::take(&mut self.orders)
            .into_iter()
            .partition(|order| order.frame != now);
        self.orders = waiting;
        due
    }

    pub fn waiting_orders(&self) -> &[PendingOrder] {
        &self.orders
    }

    pub fn capture(&mut self, source: ModuleSource, op: impl FnOnce() -> BotOperation) {
        if self.capturing
            && let ModuleSource::Bot(seat) = source
        {
            self.inputs.push(RecordedBotInput {
                seat,
                operation: op(),
            });
        }
    }

    pub fn take_inputs(&mut self) -> Vec<RecordedBotInput> {
        std::mem::take(&mut self.inputs)
    }

    pub fn refuse(&mut self, reason: String) {
        self.error = Some(reason);
    }

    pub fn queue(&mut self, inputs: &[RecordedBotInput]) -> anyhow::Result<()> {
        self.check()?;
        anyhow::ensure!(self.playing() && !self.capturing, "no recorded bot seats");
        for input in inputs {
            anyhow::ensure!(
                self.seats.contains(&input.seat) && !self.stopped.contains(&input.seat),
                "unknown or stopped bot seat"
            );
        }
        Self::check_bounds(inputs)?;
        self.inputs.extend_from_slice(inputs);
        Ok(())
    }

    /// No guest is running to impose an instruction budget. Bound the number
    /// of calls and the variable-width operands before dispatch.
    pub(crate) fn check_bounds(inputs: &[RecordedBotInput]) -> anyhow::Result<()> {
        anyhow::ensure!(
            inputs.len() <= MAX_INPUTS,
            "too many bot inputs in one frame"
        );
        for input in inputs {
            match &input.operation {
                BotOperation::Order { units, .. } => {
                    anyhow::ensure!(
                        units.len() <= vera20k_wasm_ext_abi::Order::MAX_UNITS,
                        "bot order too large"
                    );
                }
                BotOperation::Action { text, .. } | BotOperation::Stop { reason: text } => {
                    anyhow::ensure!(text.len() <= MAX_TEXT, "bot action text too long");
                }
                BotOperation::Set { .. } => {}
            }
        }
        Ok(())
    }

    pub fn check(&self) -> anyhow::Result<()> {
        if let Some(error) = &self.error {
            anyhow::bail!("recorded bot input rejected: {error}");
        }
        anyhow::ensure!(self.inputs.is_empty(), "unconsumed bot inputs");
        Ok(())
    }
}

impl ExtModules {
    /// Bots can be recorded, since they act only through the host. A mod's or
    /// map's module also changes rules and answers inside the simulation, so
    /// a match with one cannot be played back without it.
    /// `resumed` is a match from a save, where a bot may have stopped before.
    pub(crate) fn begin_bot_capture(&mut self, resumed: bool) -> anyhow::Result<()> {
        let status = self.status();
        anyhow::ensure!(
            !self.recorded.playing(),
            "the bots of this world are already recorded"
        );
        anyhow::ensure!(
            status
                .iter()
                .all(|(source, stopped)| source.is_bot() && (resumed || stopped.is_none())),
            "the match runs a mod or map module, or a bot that did not start"
        );
        self.recorded.capturing = !status.is_empty();
        Ok(())
    }

    /// Hands over the live bots and leaves the seats a playback has instead.
    pub(crate) fn lend_bots(&mut self) -> (super::ExtRuntimeSlot, RecordedBots) {
        let mut stand_in = RecordedBots::default();
        for (source, stopped) in self.status() {
            if let ModuleSource::Bot(seat) = source {
                stand_in.seats.push(seat);
                if stopped.is_some() {
                    stand_in.stopped.push(seat);
                }
            }
        }
        if let Some(runtime) = self.runtime.get() {
            stand_in.orders = runtime.waiting_orders();
        }
        (
            std::mem::take(&mut self.runtime),
            std::mem::replace(&mut self.recorded, stand_in),
        )
    }

    /// Takes back what [`Self::lend_bots`] handed over.
    pub(crate) fn return_bots(&mut self, live: (super::ExtRuntimeSlot, RecordedBots)) {
        (self.runtime, self.recorded) = live;
    }

    /// Only for recordings without mod or map modules. Bot-private trigger
    /// subscriptions, text interning, memory, RNG and inference are external
    /// to this view. Keep every queued order and shared gameplay effect.
    pub(crate) fn hash_recorded_bots(&self, h: &mut impl std::hash::Hasher) {
        b"recorded-bot-controls-v1".hash(h);
        if self.recorded.playing() {
            self.recorded.orders.hash(h);
        } else if let Some(rt) = self.runtime.get() {
            rt.hash_bot_orders(h);
        }
        self.modifiers.hash(h);
        self.held.hash(h);
        self.claims.hash(h);
        self.projectiles.hash(h);
        self.motions.hash(h);
        self.automation_allowed.hash(h);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use crate::sim::ext_state::order_types::OrderCommand;
    use super::*;

    fn input(seat: u8, operation: BotOperation) -> RecordedBotInput {
        RecordedBotInput { seat, operation }
    }

    fn stop(seat: u8, letters: usize) -> RecordedBotInput {
        let reason = "x".repeat(letters);
        input(seat, BotOperation::Stop { reason })
    }

    #[test]
    fn a_stopped_or_unknown_seat_takes_no_more_inputs() {
        let mut bots = RecordedBots::default();
        assert!(bots.queue(&[stop(1, 1)]).is_err(), "no recorded seats");
        bots.reserve(&[(1, "a".to_owned()), (2, "b".to_owned())]);
        assert!(bots.queue(&[stop(3, 1)]).is_err(), "unknown seat");
        bots.queue(&[stop(1, 1), stop(2, 1)]).unwrap();
        assert!(bots.check().is_err(), "undelivered inputs");
        assert_eq!(bots.take_inputs().len(), 2);
        bots.check().unwrap();
        bots.stop(1);
        assert!(bots.queue(&[stop(1, 1)]).is_err(), "stopped seat");
        bots.queue(&[stop(2, 1)]).unwrap();
    }

    #[test]
    fn a_frame_of_bot_inputs_is_bounded() {
        let check = RecordedBots::check_bounds;
        check(&vec![stop(1, MAX_TEXT); MAX_INPUTS]).unwrap();
        assert!(check(&vec![stop(1, 1); MAX_INPUTS + 1]).is_err());
        assert!(check(&[stop(1, MAX_TEXT + 1)]).is_err());
        let order = |count| {
            let units = vec![0; count];
            let (house, kind, target, value) = (0, 0, 0, 0);
            [input(
                1,
                BotOperation::Order {
                    house,
                    kind,
                    target,
                    value,
                    units,
                },
            )]
        };
        check(&order(vera20k_wasm_ext_abi::Order::MAX_UNITS)).unwrap();
        assert!(check(&order(vera20k_wasm_ext_abi::Order::MAX_UNITS + 1)).is_err());
    }

    #[test]
    fn an_order_waits_for_the_frame_after_its_own() {
        let mut bots = RecordedBots::default();
        let mut orders = vec![PendingOrder {
            house: 0,
            frame: 7,
            command: OrderCommand::Move(1, 2),
            units: Vec::new(),
        }];
        bots.issue(&mut orders);
        assert!(bots.take_due(7).is_empty());
        assert_eq!(bots.waiting_orders().len(), 1);
        assert_eq!(bots.take_due(8).len(), 1);
        assert!(bots.waiting_orders().is_empty());
    }
}
