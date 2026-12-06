//! The player's NPatch extension setting for a launch, `[VERA] NPatch=` in
//! VERA.INI and the Options screen's Extensions page.
//!
//! NPatch needs no build feature and no archive of its own: every build
//! carries it, and the game's data decides (`rules::npatch_switch`). This
//! setting overrides that answer for a whole launch, as the Ares and Kratos
//! settings do for theirs: On plays every NPatch feature and every NPExt fix,
//! its default values included, and Off plays none. Auto, the default, leaves
//! the answer to the game's rules and map. `[General] NPatch=` stays the data
//! master switch; the launch setting is the stronger, outer answer.
//!
//! The setting is read before the game's files open and holds until the next
//! start (`AssetManager::npatch_setting`); the processed rules carry it, so a
//! save, a replay and every peer reach the same answer.

/// The player's NPatch extension setting for a launch
/// ([`ExtensionSetting`](crate::util::extension_setting::ExtensionSetting), the
/// type every extension setting but Ares' shares).
pub type NpatchSetting = crate::util::extension_setting::ExtensionSetting;
