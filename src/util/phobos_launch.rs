//! The player's Phobos extension setting for a launch, `[VERA] Phobos=` in
//! VERA.INI, `[Settings] Phobos=` in a `-SPAWN` launch file, and the Options
//! screen's Extensions page. A selected mod's `[Extensions] Phobos=yes` in
//! `mod.ini` upgrades Auto to On for that launch and refuses Off.
//!
//! Phobos needs no archive of its own and, unlike Ares, no `ares.mix`: every
//! build carries the switch, and the game's data decides (`rules::phobos_switch`).
//! This setting overrides that answer for a whole launch, as the NPatch setting
//! does for NPatch: On plays every Phobos piece the build has, its default
//! values included, and Off plays none, so a Phobos mod plays as the original
//! game reads it. Auto, the default, leaves the answer to the game's rules and
//! art. `[General] Phobos=` stays the data master switch; the launch setting is
//! the stronger, outer answer.
//!
//! On reaches only the pieces every build compiles: the ones still behind the
//! `phobos` build feature run without asking the switch (`rules::phobos_switch`).
//!
//! The setting is read before the game's files open and holds until the next
//! start (`AssetManager::phobos_setting`); the processed rules carry it, so a
//! save, a replay and every peer reach the same answer.

/// The player's Phobos extension setting for a launch
/// ([`ExtensionSetting`](crate::util::extension_setting::ExtensionSetting), the
/// type every extension setting but Ares' shares).
pub type PhobosSetting = crate::util::extension_setting::ExtensionSetting;
