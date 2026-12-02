//! Whether Phobos plays in a game: the one per-game switch the run-time
//! Phobos paths read, through
//! [`RuleSet::phobos`](crate::rules::ruleset::RuleSet::phobos).
//!
//! An engine extension is in every build and switches on from the game's data
//! (AGENTS.md, "Stability, extensions and online play"), as a modder expects
//! from Phobos.dll: adding Phobos keys to an INI is all it takes. Phobos plays
//! in a game when its Rules projection finds a key that a reader in
//! [`phobos_read`] asked for and no stock, Ares, Kratos or NPatch reader read in
//! that section, or when one of its Rules passes found such a key
//! ([`PhobosInputs`]). Only the readers of the Phobos pieces that run in every
//! build open that scope: the parallel AI queue limits
//! (`rules::phobos_parallel_ai_queues`), the last-legs sale, hunt and
//! regroup switches (`[General] AIFireSale`, `AIFireSaleDelay`, `AIAllToHunt`,
//! `GatherWhenMCVDeploy`), the AI's spare power (`[AI] EnablePowerSurplus`,
//! `PowerSurplus.ScaleToDrainAmount`), the target zone scan (a TechnoType's
//! `TargetZoneScanType`) and the image swap (`[General] ArtImageSwap`).
//! `AllowParallelAIQueues`, which Ares reads too, turns neither switch on.
//! Retail data holds none of these keys, so a retail game plays as gamemd.
//!
//! The game's own `[General] Phobos=` is the data master switch: `yes` plays
//! every Phobos path with its default values whatever the keys say, `no` keeps
//! them off, and an absent key leaves the answer to them. A plain read, not a
//! `phobos_read`: the key selects the extension, so its presence alone must not
//! turn it on. The player's Phobos setting
//! (`util::phobos_launch::PhobosSetting`, `[VERA] Phobos=` and the Options
//! screen) is the stronger, outer answer for a whole launch, as the NPatch
//! setting is for its extension.
//!
//! The answer comes from the recorded reads that also decide Ares
//! (`ares_switch::record`) and from the pass reads that travel with the
//! processed rules, and the RuleSet stores it, so a save, a replay and every
//! peer reach it again from the same rules, mode and map. The log names the
//! deciding input, so a modder can see why.
//!
//! The pieces still behind the `phobos` build feature do not answer to this
//! switch yet: their code is compiled only by that feature and runs without
//! asking (AGENTS.md: the wrapped code stays as it is until its PR adds the
//! switch). A release build therefore reads no mod's Phobos keys into them.
//! The feature also stays the launch identity (`rules::PHOBOS_ENABLED`) for
//! those pieces and for the build the launcher is told about.

use std::collections::BTreeSet;

use crate::rules::ares_switch::KeyReads;
use crate::util::phobos_launch::PhobosSetting;

/// One Phobos read written inline (a struct field), marked as a Phobos
/// reader's, so its key turns Phobos on (see the module notes). The scope is
/// noted by the reader recorder both switches share
/// (`ares_switch::phobos_reads`).
pub(crate) fn phobos_read<T>(read: impl FnOnce() -> T) -> T {
    let _phobos = crate::rules::ares_switch::phobos_reads();
    read()
}

/// The Phobos-only keys the processing passes found and the launch's setting.
/// The image swap is read per pass, before the projection whose reads
/// [`PhobosInputs::decide`] also counts, so those keys come with the processed
/// rules: saved with them, a loaded game decides the same answer from the same
/// files.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PhobosInputs {
    /// `(section, key)` pairs only a Phobos reader of the passes found.
    keys: BTreeSet<(String, String)>,
    /// The player's setting this game's rules were processed under
    /// (`AssetManager::phobos_setting`).
    #[serde(default)]
    setting: PhobosSetting,
}

impl PhobosInputs {
    pub(crate) fn from_passes(reads: &KeyReads, setting: PhobosSetting) -> Self {
        Self {
            keys: reads
                .phobos_only()
                .map(|(section, key)| (section.to_owned(), key.to_owned()))
                .collect(),
            setting,
        }
    }

    /// Whether Phobos plays in the game whose passes and projection made these
    /// reads: the launch's setting when it says, else `[General] Phobos=`, else
    /// a key only Phobos readers found in either. The deciding input goes to
    /// the log, so a modder can see why.
    pub(crate) fn decide(&self, global: Option<bool>, projection: &KeyReads) -> bool {
        let key = || {
            self.keys
                .iter()
                .map(|(section, key)| (section.as_str(), key.as_str()))
                .chain(projection.phobos_only())
                .min()
        };
        match self.setting {
            PhobosSetting::On => {
                log::info!("Phobos plays in this game: the Phobos setting is On");
                true
            }
            PhobosSetting::Off => {
                if let Some((section, key)) = key() {
                    log::info!(
                        "Phobos stays off in this game, as the Phobos setting Off says: \
                         [{section}] {key} is a Phobos key"
                    );
                }
                false
            }
            PhobosSetting::Auto => match global {
                Some(true) => {
                    log::info!("Phobos plays in this game: [General] Phobos=yes");
                    true
                }
                Some(false) => {
                    if let Some((section, key)) = key() {
                        log::info!(
                            "Phobos stays off in this game, as [General] Phobos=no says: \
                             [{section}] {key} is a Phobos key"
                        );
                    }
                    false
                }
                None => match key() {
                    Some((section, key)) => {
                        log::info!("Phobos plays in this game: [{section}] {key} is a Phobos key");
                        true
                    }
                    None => false,
                },
            },
        }
    }
}
