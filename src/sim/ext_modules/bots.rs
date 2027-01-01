//! The `Bot*` house properties (appendix 7.5, RFC 0001 6j): what a module
//! reads of the bot module playing a house, through `get`, `get_many`,
//! `find` clauses and, for the two strings, `name_of(String, id)`.
//!
//! | Property | Owner |
//! | --- | --- |
//! | `BotSeat` | the claim store's seat of the house (`DomainClaims::bot_seat`), −1 for a house no bot plays |
//! | `BotStatus` | that seat's slot: [`BOT_WAITING`] before its first frame (`Slot::started`), [`BOT_STOPPED`] once it stopped (`Slot::disabled`), else [`BOT_PLAYING`]; [`BOT_NONE`] for a house no bot plays |
//! | `BotFile` | the slot's file name (`Slot::name`), as the launch names it |
//! | `BotDigest` | the slot's code digest (`Slot::code_digest`), 64 lowercase hex digits |
//! | `BotFrameOps` | the operations its last completed `on_frame` used (`Slot::last_frame_ops`), 0 before one and for a house no bot plays |
//!
//! Each reads simulation state every machine holds alike: the launch's
//! file and digest, the saved and hashed claims and start and stop state,
//! and the operation count of the load-time meter, which every runtime
//! counts alike and a save carries. The stop reason is left out: the state
//! hash covers only whether a module stopped, and the fault's words may
//! differ between runtimes.
//!
//! While a module call runs, its slot is out of the slot list
//! ([`super::SimExtRuntime::with_ext_module`]); a bot's facts then come
//! from [`CallingBot`], so a bot reads its own seat, and a decision its
//! call raises reads it, as any other.

use vera20k_wasm_ext::Status;

use super::{ModuleSource, Reader, Slot, ext_runtime};

/// `BotStatus` for a house no bot plays.
pub const BOT_NONE: i64 = 0;
/// `BotStatus`: the bot is seated and has not had its first frame.
pub const BOT_WAITING: i64 = 1;
/// `BotStatus`: the bot plays its seat.
pub const BOT_PLAYING: i64 = 2;
/// `BotStatus`: the bot stopped; the native AI plays its house (RFC 6j,
/// "A bot that stops").
pub const BOT_STOPPED: i64 = 3;

/// A bot's slot facts the `Bot*` properties read, kept while its call holds
/// the slot out of the slot list. Never saved or hashed: the list is empty
/// between calls.
pub(crate) struct CallingBot {
    source: ModuleSource,
    standard_player: bool,
    name: Option<std::sync::Arc<str>>,
    code_digest: Option<[u8; 32]>,
    started: bool,
    stopped: bool,
    last_frame_ops: u64,
}

impl CallingBot {
    pub(super) fn standard_for(&self, source: ModuleSource) -> bool {
        self.source == source && self.standard_player
    }

    /// The facts of `slot`, which leaves the slot list for a call; `None`
    /// for the mod's and the map's modules, which no property reads.
    pub(crate) fn of(slot: &Slot) -> Option<Self> {
        slot.source.is_bot().then(|| Self {
            source: slot.source,
            standard_player: slot.module.is_copilot(),
            name: slot.name.clone(),
            code_digest: slot.code_digest,
            started: slot.started,
            stopped: slot.disabled.is_some(),
            last_frame_ops: slot.last_frame_ops,
        })
    }
}

/// One bot's facts, from its slot or, during its call, its [`CallingBot`].
struct BotFacts<'a> {
    name: Option<&'a str>,
    code_digest: Option<[u8; 32]>,
    started: bool,
    stopped: bool,
    last_frame_ops: u64,
}

impl BotFacts<'_> {
    fn status(&self) -> i64 {
        match (self.stopped, self.started) {
            (true, _) => BOT_STOPPED,
            (false, false) => BOT_WAITING,
            (false, true) => BOT_PLAYING,
        }
    }
}

impl Reader<'_> {
    /// The facts of the bot of seat `seat`; `None` where no module runs
    /// for it (a copy without modules).
    fn bot_facts(&self, seat: u8) -> Option<BotFacts<'_>> {
        let runtime = ext_runtime(self.ext_modules)?;
        let source = ModuleSource::Bot(seat);
        if let Some(slot) = runtime.slots.iter().find(|slot| slot.source == source) {
            return Some(BotFacts {
                name: slot.name.as_deref(),
                code_digest: slot.code_digest,
                started: slot.started,
                stopped: slot.disabled.is_some(),
                last_frame_ops: slot.last_frame_ops,
            });
        }
        runtime
            .calling
            .iter()
            .rev()
            .find(|calling| calling.source == source)
            .map(|calling| BotFacts {
                name: calling.name.as_deref(),
                code_digest: calling.code_digest,
                started: calling.started,
                stopped: calling.stopped,
                last_frame_ops: calling.last_frame_ops,
            })
    }

    /// The integer `Bot*` property `name` of existing house `index`;
    /// `None` for any other property.
    pub(super) fn bot_property(&self, index: usize, name: &str) -> Option<(i64, Status)> {
        if !matches!(name, "BotSeat" | "BotStatus" | "BotFrameOps") {
            return None;
        }
        let Some(seat) = self.ext_modules.claims().bot_seat(index) else {
            return Some(match name {
                "BotSeat" => (-1, Status::Ok),
                "BotStatus" => (BOT_NONE, Status::Ok),
                _ => (0, Status::Ok),
            });
        };
        if name == "BotSeat" {
            return Some((i64::from(seat), Status::Ok));
        }
        let Some(facts) = self.bot_facts(seat) else {
            return Some((0, Status::Unsupported));
        };
        Some(match name {
            "BotStatus" => (facts.status(), Status::Ok),
            _ => (
                i64::try_from(facts.last_frame_ops).unwrap_or(i64::MAX),
                Status::Ok,
            ),
        })
    }

    /// The string `Bot*` property `name` (`BotFile`, `BotDigest`) of house
    /// `index`; `None` for any other property. `NotFound` for a house no
    /// bot plays, `Gone` for one that does not exist.
    pub(super) fn bot_text(&self, index: usize, name: &str) -> Option<Result<String, Status>> {
        if !matches!(name, "BotFile" | "BotDigest") {
            return None;
        }
        if self.houses.order().get(index).is_none() {
            return Some(Err(Status::Gone));
        }
        let Some(seat) = self.ext_modules.claims().bot_seat(index) else {
            return Some(Err(Status::NotFound));
        };
        let Some(facts) = self.bot_facts(seat) else {
            return Some(Err(Status::Unsupported));
        };
        let text = match name {
            "BotFile" => facts.name.map(str::to_owned),
            _ => facts.code_digest.map(crate::util::sha256::digest_hex),
        };
        Some(text.ok_or(Status::Unsupported))
    }
}

#[cfg(all(test, tests_sim_ext))]
#[test]
fn bot_file_and_last_completed_frame_cost_affect_the_state_hash() {
    use std::hash::{DefaultHasher, Hasher};

    use super::{BOT_FRAME_BUDGET, ExtModules, SimModule, ext_slots_mut, insert_ext_slot};

    let bytes = wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap();
    let source = ModuleSource::Bot(1);
    let mut modules = ExtModules::default();
    let slot = insert_ext_slot(
        1,
        &mut modules,
        source,
        Some("alpha.wasm".to_owned()),
        SimModule::load(&bytes, source.limits()).unwrap(),
        BOT_FRAME_BUDGET,
        0,
        0,
    );
    let hash = |modules: &ExtModules| {
        let mut hasher = DefaultHasher::new();
        modules.hash_state(&mut hasher);
        hasher.finish()
    };
    let initial = hash(&modules);
    ext_slots_mut(&mut modules)[slot].last_frame_ops = 42;
    assert_ne!(hash(&modules), initial);
    ext_slots_mut(&mut modules)[slot].last_frame_ops = 0;
    assert_eq!(hash(&modules), initial);
    ext_slots_mut(&mut modules)[slot].name = Some("beta.wasm".into());
    assert_ne!(hash(&modules), initial);
}
