//! The player's Kratos extension setting for a launch, `[VERA] Kratos=` in
//! VERA.INI and the Options screen's Extensions page.
//!
//! Kratos needs no build feature and no archive of its own: every build
//! carries it, and the game's data decides (`rules::kratos_switch`). This
//! setting overrides that answer for a whole launch, as the Ares setting does
//! for Ares: On plays Kratos in every game, its default values included, and
//! Off plays none. Auto, the default, leaves the answer to the game's rules
//! and art. `[General] Kratos=` stays the data master switch; the launch
//! setting is the stronger, outer answer.
//!
//! The setting is read before the game's files open and holds until the next
//! start (`AssetManager::kratos_setting`); the processed rules carry it, so a
//! save, a replay and every peer reach the same answer.

/// The player's Kratos extension setting for a launch
/// ([`ExtensionSetting`](crate::util::extension_setting::ExtensionSetting), the
/// type every extension setting but Ares' shares).
pub type KratosSetting = crate::util::extension_setting::ExtensionSetting;
