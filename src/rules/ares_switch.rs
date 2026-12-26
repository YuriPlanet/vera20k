//! Whether Ares plays in a game: the one per-game switch the run-time Ares
//! paths read, through [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
//!
//! An engine extension is in every build and switches on from the game's data
//! (AGENTS.md, "Stability, extensions and online play"), as a modder expects
//! from Ares.dll: adding Ares keys to an INI is all it takes. Ares plays in a
//! game when one of its Rules passes (RULESMD, LANGRULE, the mode INI, the
//! map, TMCJ4F) holds a key that an Ares reader finds and no stock reader
//! reads in that section, or when the selected mod mounts its own or the
//! installation's `ares.mix` (Ares mounts it from `Load_Bootstrap_AresMIX`, hook
//! `0x0053029E`). Retail data holds neither, so a retail game plays as
//! gamemd. The game's own `[General] Ares=` is the data master switch: `yes`
//! plays Ares with its default values whatever the keys say, `no` keeps them
//! off, and an absent key leaves the answer to them. The player's Ares setting
//! (`util::ares_launch::AresSetting`) can replace that answer for a whole
//! launch, as the NPatch setting does: On makes every game an Ares game, as a
//! mounted `ares.mix` does, and Off keeps every key from turning Ares on. A
//! mounted `ares.mix` still plays Ares under `Ares=no`: its INIs are already
//! read the Ares way. The game's asset manager holds the launch answers
//! (`AssetManager::ships_ares`, `AssetManager::ares_setting`), and its Rules
//! owner takes them from it (`RetailRulesSources::select`). Every build lets
//! the switch turn on, the release build too.
//!
//! Which keys count comes from the readers, not from a list. Every reader
//! lookup of a present key (`IniSection`'s reader path in `ini_parser.rs`)
//! is noted with who asked: an Ares reader, a Phobos reader the Phobos
//! switch counts (`phobos_switch`), a Kratos reader the Kratos switch counts
//! (`kratos_switch`), an NPatch reader the NPatch switch counts
//! (`npatch_switch`), or a stock reader. The `read_ares_*`
//! parsers always ask as Ares, and an Ares reader body opens [`ares_reads`]
//! for the stock readers it calls. A key a stock, Phobos, Kratos or NPatch
//! reader also read in the same section does not count, since Ares re-reads
//! stock keys such as `Prerequisite`, `Armor` or `Verses`, and a key two
//! extensions read turns neither on. Reads through Ares' parsers that are not
//! Ares keys open [`not_ares_reads`]: an Ares reader that replaces a stock read
//! or reads a key retail data already holds, and the Phobos and Kratos readers,
//! which parse with Ares' `Valueable<T>` readers, so a Phobos- or
//! Kratos-only mod keeps Ares off. That
//! holds in a build with the `phobos` feature: without those readers the
//! three keys both extensions read (`LaserThickness`, `Beam.IsHouseColor`,
//! `Passengers.BySize`) count as Ares'. The store's own merges and walks are
//! not reader lookups.
//!
//! One game, one answer. The processing passes keep their Ares-only keys
//! with the processed rules ([`AresInputs`], saved with them); the RuleSet
//! projection adds the keys its own readers find and stores the answer, so a
//! save, a replay and every peer reach it again from the same rules, mode and
//! map. The shell's and the map stage's projections answer for their own
//! layers.
//!
//! How a game is read follows the game too. Ares.dll replaces some stock
//! reads (list capacities, the `[WeaponTypes]` pre-allocation, the generic
//! prerequisites and armors), adds its own, and hooks every INI text load
//! (its `+` keys, `[Child]:[Base]` sections, later-wins keys and
//! `[#include]`); a game that ships `ares.mix` has its INIs loaded and its
//! Rules processed and projected the Ares way ([`ares_way`]), any other game
//! the stock way. With no mod selected, an installed `ares.mix` is ignored
//! unless the player's Ares setting is On; a selected mod can mount its own
//! or the installation's copy, and the setting Off mounts none
//! (`AssetManager::ships_ares`). The few Ares readers whose state only Ares
//! code uses run in both, so their keys still turn Ares on in
//! a stock-way game; the rest run only the Ares way. The mode belongs to the
//! retained Rules registry, and each Process call and projection opens it
//! ([`read_ares_way`]); the game's later readers (its fixed ART, the asset
//! closures, SOUNDMD and EVAMD) open it from the RuleSet
//! (`RuleSet::reads_ares_way`) or from whether the game ships `ares.mix`.
//! Outside every scope a thread reads by its launch, the game the launch
//! opened for play (`util::ares_launch`), as Ares.dll patches a whole
//! launch: the INI text loads of a game that ships `ares.mix` take Ares'
//! syntax wherever they run. A game turned on by its keys alone, without
//! `ares.mix`, still loads its INIs and reads its Rules the stock way.
//!
//! Why the reads are recorded on the reading thread, not handed down: the
//! stock readers (`IniSection::read_*`, thousands of call sites) take only
//! the section, and which keys count depends on who asked, an Ares, a Phobos
//! or a stock reader, so neither a scan of the INI data nor a context in the
//! readers' signatures can say it without rewriting every reader. One
//! thread-local `Recorder` keeps the open scopes and the record instead.
//! Its invariant: the reads a [`record`] run counts, and the reads a
//! [`read_ares_way`] scope governs, run on the thread that opened them. The
//! scope guards are `!Send`, so a scope cannot leave its thread, and
//! `ares_switch_tests` checks that the Rules code under `src/rules` spawns no
//! thread and uses no thread pool. Code outside it that a scope covers and
//! that starts threads (the random map generator's workers) hands them their
//! inputs already read and passes `ares` explicitly: a thread outside every
//! scope reads by the launch's answer (`util::ares_launch`), never by this
//! thread's. Two loads on two threads keep their own records; a load nested
//! in another keeps its reads to itself.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

/// Makes a scope guard `!Send`: the scope it closes lives in this thread's
/// [`Recorder`], so it must drop on the thread that opened it.
type OnThisThread = PhantomData<*const ()>;

/// Whether the game this launch opened for play ships `ares.mix`
/// (`util::ares_launch`): the answer for a thread outside every scope. A
/// process that opened no game for play (a test, a tool before its game
/// opens) reads the stock way there.
fn launch_ships_ares() -> bool {
    crate::util::ares_launch::game_ships_ares()
}

/// Whether the reads on this thread follow Ares.dll: its INI syntax, list
/// capacities, type pre-allocations and replacement readers. Each Process
/// call and RuleSet projection sets it from the retained Rules registry
/// ([`read_ares_way`]); outside every scope it is the launch's answer
/// ([`launch_ships_ares`]). Ares readers that only fill Ares state do not
/// ask. A Rules fixture built without saying (`RulesLayerStack::new`, a
/// cold-started owner) stands for a game that ships `ares.mix` exactly when
/// its thread reads the Ares way, so an Ares test opens [`read_ares_way`]
/// first.
pub fn ares_way() -> bool {
    RECORDER
        .with_borrow(|recorder| recorder.ares_way)
        .unwrap_or_else(launch_ships_ares)
}

/// Reads the Rules on this thread the Ares way (or not) while it lives, and
/// restores the outer mode when it drops.
#[must_use = "the scope ends when the guard drops"]
pub struct AresWay {
    /// The scope this one opened inside, or none.
    outer: Option<bool>,
    _thread: OnThisThread,
}

/// Open a Rules-reading scope in the given mode (see [`ares_way`]).
pub fn read_ares_way(on: bool) -> AresWay {
    AresWay {
        outer: RECORDER.with_borrow_mut(|recorder| recorder.ares_way.replace(on)),
        _thread: PhantomData,
    }
}

impl Drop for AresWay {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.ares_way = self.outer);
    }
}

/// Marks the reads made while it lives as an Ares reader's. Every Ares reader
/// body that reads through the stock readers opens one; the `read_ares_*`
/// parsers open their own.
#[must_use = "the scope ends when the guard drops"]
pub struct AresReads(OnThisThread);

/// Open an Ares reader scope (see [`AresReads`]).
pub fn ares_reads() -> AresReads {
    RECORDER.with_borrow_mut(|recorder| recorder.ares_depth += 1);
    AresReads(PhantomData)
}

/// One Ares read written inline in a stock reader (a struct field or a call
/// argument), marked as [`ares_reads`] marks a body.
pub(crate) fn ares_read<T>(read: impl FnOnce() -> T) -> T {
    let _ares = ares_reads();
    read()
}

impl Drop for AresReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.ares_depth -= 1);
    }
}

/// Marks the reads made while it lives as not Ares', even inside an Ares or
/// Phobos reader: a Phobos reader the Phobos switch does not count yet, a
/// stock key Ares re-parses in place of the stock reader (`Armor`,
/// `DebrisMaximums`), or an RA2 or TS key retail data already holds
/// (`TiberiumProof`, the IFV turret keys). They count as stock reads.
#[must_use = "the scope ends when the guard drops"]
pub(crate) struct NotAresReads(OnThisThread);

/// Open a not-Ares reader scope (see [`NotAresReads`]).
pub(crate) fn not_ares_reads() -> NotAresReads {
    RECORDER.with_borrow_mut(|recorder| recorder.not_ares_depth += 1);
    NotAresReads(PhantomData)
}

/// One read written inline, marked as [`not_ares_reads`] marks a body.
pub(crate) fn not_ares_read<T>(read: impl FnOnce() -> T) -> T {
    let _not_ares = not_ares_reads();
    read()
}

impl Drop for NotAresReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.not_ares_depth -= 1);
    }
}

/// Marks the reads made while it lives as a Kratos reader's
/// (`kratos_switch::kratos_read`).
#[must_use = "the scope ends when the guard drops"]
pub(crate) struct KratosReads(OnThisThread);

/// Open a Kratos reader scope (see [`KratosReads`]).
pub(crate) fn kratos_reads() -> KratosReads {
    RECORDER.with_borrow_mut(|recorder| recorder.kratos_depth += 1);
    KratosReads(PhantomData)
}

impl Drop for KratosReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.kratos_depth -= 1);
    }
}

/// Marks the reads made while it lives as a Phobos reader's
/// (`phobos_switch::phobos_read`).
#[must_use = "the scope ends when the guard drops"]
pub(crate) struct PhobosReads(OnThisThread);

/// Open a Phobos reader scope (see [`PhobosReads`]).
pub(crate) fn phobos_reads() -> PhobosReads {
    RECORDER.with_borrow_mut(|recorder| recorder.phobos_depth += 1);
    PhobosReads(PhantomData)
}

impl Drop for PhobosReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.phobos_depth -= 1);
    }
}

/// Marks the reads made while it lives as an NPatch reader's
/// (`npatch_switch::npatch_read`).
#[must_use = "the scope ends when the guard drops"]
pub(crate) struct NpatchReads(OnThisThread);

/// Open an NPatch reader scope (see [`NpatchReads`]).
pub(crate) fn npatch_reads() -> NpatchReads {
    RECORDER.with_borrow_mut(|recorder| recorder.npatch_depth += 1);
    NpatchReads(PhantomData)
}

impl Drop for NpatchReads {
    fn drop(&mut self) {
        RECORDER.with_borrow_mut(|recorder| recorder.npatch_depth -= 1);
    }
}

/// This thread's reading state: the open scopes and the [`record`] run they
/// note into (see the module notes for why it is per thread).
#[derive(Default)]
struct Recorder {
    /// The open [`read_ares_way`] scope's mode, or none outside every scope.
    ares_way: Option<bool>,
    ares_depth: u32,
    /// Open [`not_ares_reads`] scopes, which win over the other three.
    not_ares_depth: u32,
    /// Open [`kratos_reads`] scopes, which win over `phobos_depth`.
    kratos_depth: u32,
    /// Open [`phobos_reads`] scopes, which win over `npatch_depth`.
    phobos_depth: u32,
    /// Open [`npatch_reads`] scopes, which win over `ares_depth`.
    npatch_depth: u32,
    /// The innermost [`record`] run, if one is open on this thread.
    active: Option<KeyReads>,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::default();
}

/// Note a Phobos input that is not an INI key, such as a semantic `Locomotor=`
/// alias. It is recorded only inside a [`record`] run, under the Phobos reader
/// scope, exactly as an INI lookup would be.
pub(crate) fn note_phobos_key(section: &str, key: &str) {
    let _phobos = phobos_reads();
    note_found(section, key);
}

impl Recorder {
    /// Who asks for a key now. A not-Ares scope wins over the reader that
    /// opened it. Kratos readers parse with Ares' and Phobos' readers, so they
    /// win over both.
    fn reader(&self) -> Reader {
        if self.not_ares_depth > 0 {
            Reader::Stock
        } else if self.kratos_depth > 0 {
            Reader::Kratos
        } else if self.phobos_depth > 0 {
            Reader::Phobos
        } else if self.npatch_depth > 0 {
            Reader::Npatch
        } else if self.ares_depth > 0 {
            Reader::Ares
        } else {
            Reader::Stock
        }
    }
}

/// A reader found `key` in `section`. Called by the INI store's reader
/// lookups only.
pub(crate) fn note_found(section: &str, key: &str) {
    RECORDER.with_borrow_mut(|recorder| {
        let reader = recorder.reader();
        if let Some(reads) = recorder.active.as_mut() {
            reads.note(reader, section, key);
        }
    });
}

/// Test builds only: the keys an extension reader asked for, found or not,
/// as `(reader, section, key)`.
#[cfg(any(test, feature = "test-support"))]
pub type AskedKeys = BTreeSet<(&'static str, String, String)>;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The innermost [`record_asked`] run's keys, if one is open.
    static ASKED: RefCell<Option<AskedKeys>> = const { RefCell::new(None) };
}

/// Test builds only: run `run` with every key an Ares, Phobos, Kratos or
/// NPatch reader asks for on this thread recorded, whether the section holds
/// it or not, so a test can tell which keys the readers read.
#[cfg(any(test, feature = "test-support"))]
pub fn record_asked<T>(run: impl FnOnce() -> T) -> (T, AskedKeys) {
    let outer = ASKED.with_borrow_mut(|asked| asked.replace(AskedKeys::new()));
    let result = run();
    let asked = ASKED.with_borrow_mut(|asked| std::mem::replace(asked, outer));
    (result, asked.unwrap_or_default())
}

/// Test builds only: a reader asked for `key` in `section`. Called by the INI
/// store's reader lookups only; noted only inside a [`record_asked`] run.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn note_asked(section: &str, key: &str) {
    ASKED.with_borrow_mut(|asked| {
        let Some(asked) = asked else {
            return;
        };
        let reader = match RECORDER.with_borrow(Recorder::reader) {
            Reader::Stock => return,
            Reader::Ares => "ares",
            Reader::Phobos => "phobos",
            Reader::Kratos => "kratos",
            Reader::Npatch => "npatch",
        };
        asked.insert((reader, section.to_owned(), key.to_owned()));
    });
}

/// Who asked for a key [`note_found`] noted.
#[derive(Clone, Copy)]
enum Reader {
    Stock,
    Ares,
    Phobos,
    Kratos,
    Npatch,
}

/// The present keys one recorded run's readers found, split by who asked.
#[derive(Debug, Clone, Default)]
pub struct KeyReads {
    ares: SectionKeys,
    phobos: SectionKeys,
    kratos: SectionKeys,
    npatch: SectionKeys,
    stock: SectionKeys,
}

/// Found keys by section name.
type SectionKeys = BTreeMap<String, BTreeSet<String>>;

impl KeyReads {
    fn note(&mut self, reader: Reader, section: &str, key: &str) {
        let map = match reader {
            Reader::Stock => &mut self.stock,
            Reader::Ares => &mut self.ares,
            Reader::Phobos => &mut self.phobos,
            Reader::Kratos => &mut self.kratos,
            Reader::Npatch => &mut self.npatch,
        };
        let keys = match map.get_mut(section) {
            Some(keys) => keys,
            None => map.entry(section.to_owned()).or_default(),
        };
        if !keys.contains(key) {
            keys.insert(key.to_owned());
        }
    }

    /// Fold a later run (the next Rules pass) into these reads.
    pub fn absorb(&mut self, later: KeyReads) {
        for (map, later) in [
            (&mut self.ares, later.ares),
            (&mut self.phobos, later.phobos),
            (&mut self.kratos, later.kratos),
            (&mut self.npatch, later.npatch),
            (&mut self.stock, later.stock),
        ] {
            for (section, keys) in later {
                map.entry(section).or_default().extend(keys);
            }
        }
    }

    fn found(map: &SectionKeys, section: &str, key: &str) -> bool {
        map.get(section).is_some_and(|keys| keys.contains(key))
    }

    fn keys(map: &SectionKeys) -> impl Iterator<Item = (&str, &str)> {
        map.iter().flat_map(|(section, keys)| {
            keys.iter().map(move |key| (section.as_str(), key.as_str()))
        })
    }

    /// Whether a stock, Phobos, Kratos or NPatch reader of these reads saw the
    /// key.
    fn read_outside_ares(&self, section: &str, key: &str) -> bool {
        Self::found(&self.stock, section, key)
            || Self::found(&self.phobos, section, key)
            || Self::found(&self.kratos, section, key)
            || Self::found(&self.npatch, section, key)
    }

    /// The Ares readers' keys that no stock, Phobos, Kratos or NPatch reader of
    /// these reads saw.
    fn ares_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.ares).filter(|(section, key)| !self.read_outside_ares(section, key))
    }

    /// The Phobos readers' keys that no stock, Ares, Kratos or NPatch reader of
    /// these reads saw (`phobos_switch`).
    pub(super) fn phobos_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.phobos).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.kratos, section, key)
                && !Self::found(&self.npatch, section, key)
        })
    }

    /// The Kratos readers' keys that no stock, Ares, Phobos or NPatch reader of
    /// these reads saw (`kratos_switch`).
    pub(super) fn kratos_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.kratos).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.phobos, section, key)
                && !Self::found(&self.npatch, section, key)
        })
    }

    /// The NPatch readers' keys that no stock, Ares, Phobos or Kratos reader of
    /// these reads saw (`npatch_switch`).
    pub(super) fn npatch_only(&self) -> impl Iterator<Item = (&str, &str)> {
        Self::keys(&self.npatch).filter(|(section, key)| {
            !Self::found(&self.stock, section, key)
                && !Self::found(&self.ares, section, key)
                && !Self::found(&self.phobos, section, key)
                && !Self::found(&self.kratos, section, key)
        })
    }
}

/// Run `run` with its reader lookups recorded on this thread. A run inside
/// another keeps its reads to itself.
pub fn record<T>(run: impl FnOnce() -> T) -> (T, KeyReads) {
    let outer = RECORDER.with_borrow_mut(|recorder| recorder.active.replace(KeyReads::default()));
    let result = run();
    let reads = RECORDER.with_borrow_mut(|recorder| {
        std::mem::replace(&mut recorder.active, outer).unwrap_or_default()
    });
    (result, reads)
}

/// The Ares inputs a processed Rules result carries to its projections: the
/// Ares-only keys its passes found and whether the game ships `ares.mix`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresInputs {
    /// `(section, key)` pairs only an Ares reader of the passes found.
    keys: BTreeSet<(String, String)>,
    ships_ares: bool,
    /// VERA: the player's Ares setting was Off (`AssetManager::ares_setting`), so no
    /// key turns Ares on. Saved with the Rules, so a save plays as it was
    /// started.
    keys_off: bool,
}

impl AresInputs {
    pub fn from_passes(reads: &KeyReads, ships_ares: bool, keys_off: bool) -> Self {
        Self {
            // Kept under the setting Off too, which only stops them from
            // turning Ares on ([`Self::kept_off`]).
            keys: reads
                .ares_only()
                .map(|(section, key)| (section.to_owned(), key.to_owned()))
                .collect(),
            ships_ares,
            keys_off: keys_off && !ships_ares,
        }
    }

    /// The Ares key that turns Ares on once the projection's own reads are
    /// in: the first that only Ares readers found and that remains after the
    /// projection's stock and Phobos reads.
    fn deciding_key<'a>(&'a self, projection: &'a KeyReads) -> Option<(&'a str, &'a str)> {
        self.keys
            .iter()
            .map(|(section, key)| (section.as_str(), key.as_str()))
            .filter(|(section, key)| !projection.read_outside_ares(section, key))
            .chain(projection.ares_only())
            .min()
    }

    /// Whether Ares plays once the projection's own reads are in: `ares.mix`
    /// ships, or the player's setting says, or `[General] Ares=` says, or a key
    /// only Ares readers found remains ([`Self::deciding_key`]).
    ///
    /// The layers answer in NPatch's order (`npatch_switch`): the launch
    /// setting first, then a mounted `ares.mix`, then the data master switch,
    /// then the keys. `Ares=no` keeps the keys' answer off but cannot unmount
    /// a mix, whose INIs are already read the Ares way. The deciding input goes
    /// to the log, so a modder can see why.
    pub fn decide(&self, global: Option<bool>, projection: &KeyReads) -> bool {
        if self.ships_ares {
            log::info!("Ares plays in this game: ares.mix is installed or the Ares setting is On");
            return true;
        }
        if self.keys_off {
            if let Some((section, key)) = self.deciding_key(projection) {
                log::info!(
                    "Ares stays off in this game, as the Ares setting Off says: [{section}] {key} \
                     is an Ares key"
                );
            }
            return false;
        }
        match global {
            Some(true) => {
                log::info!("Ares plays in this game: [General] Ares=yes");
                true
            }
            Some(false) => {
                if let Some((section, key)) = self.deciding_key(projection) {
                    log::info!(
                        "Ares stays off in this game, as [General] Ares=no says: [{section}] {key} \
                         is an Ares key"
                    );
                }
                false
            }
            None => match self.deciding_key(projection) {
                Some((section, key)) => {
                    log::info!("Ares plays in this game: [{section}] {key} is an Ares key");
                    true
                }
                None => false,
            },
        }
    }

    /// VERA: whether the player's Ares setting Off is what keeps Ares from
    /// playing: no mounted mix plays it anyway, and either the data master
    /// switch says yes (Auto would play Ares) or no master switch decides and
    /// the game holds a key that turns Ares on under Auto. Such a game is
    /// another than the one a player set to Auto plays from the same files;
    /// with the master switch saying no, or with no key and no master yes,
    /// the two answers agree.
    pub(crate) fn kept_off(&self, global: Option<bool>, projection: &KeyReads) -> bool {
        if !self.keys_off || self.ships_ares {
            return false;
        }
        match global {
            Some(true) => true,
            Some(false) => false,
            None => self.deciding_key(projection).is_some(),
        }
    }
}
