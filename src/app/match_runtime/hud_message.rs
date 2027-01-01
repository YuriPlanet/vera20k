//! Plain-data HUD message tags emitted by match simulation/audio/beacon/network
//! paths and formatted for display by `app::input::messages`.

/// Admission/shortfall guard belongs to House, not to this presentation enum.
/// Native caller arguments: tools/spatial_oracle/house_power_consumers.py;
/// shared MessageDelay controls: trigger_action_values.json/localized_message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudMessage {
    LowPower,
    SuperWeapon(&'static str),
    /// The configured label/style is resolved from its type at presentation.
    AresSuperWeaponRefused(crate::sim::intern::InternedId),
    /// SWTypeExt::PrintMessage10033BD0 of one `Message.*` label, with the
    /// House its Message.FirerColor would use (None: Gold).
    AresSuperWeaponMessage {
        sw_type: crate::sim::intern::InternedId,
        message: crate::rules::superweapon_type::AresSuperWeaponMessage,
        firer: Option<crate::sim::intern::InternedId>,
    },
    /// A captured tech building's `Message.Lost`/`Message.Capture` label
    /// (Ares `BuildingClass_ChangeOwnership_Tech @ 10013E40`'s PrintMessage
    /// lambda): PlayerPtr's colour, MessageDelay through the CRT `_ftol2`
    /// (`100772B0`), silent 0.
    AresTechCaptureLabel(crate::sim::intern::InternedId),
    /// MPlayer_Defeated's line for a non-observer House (`0x004FC271`,
    /// `0x004FC34F`).
    PlayerDefeated(crate::sim::intern::InternedId),
    /// GAMESPEED's `TXT_PLAYER_CHANGED_SPEED` for a House other than
    /// PlayerPtr: its UI name in its scheme `+0x16054`, style 4046,
    /// MessageDelay buckets (`0x004C79A1..0x004C79EF`).
    PlayerChangedSpeed(crate::sim::intern::InternedId),
    /// MakeAlly's `TXT_HAS_ALLIED` or MakeEnemy's `TXT_AT_WAR` (owner,
    /// other) in the owner's HouseType colour (`0x004F9D4E..0x004F9DFC`,
    /// `0x004FA0E4..0x004FA175`).
    Alliance {
        owner: crate::sim::intern::InternedId,
        other: crate::sim::intern::InternedId,
        formed: bool,
    },
    /// PlaceBeacon's `TXT_BEACON_HELP1`/`2` for the local House's beacon
    /// (`0x00430CF9..0x00430D69`): PlayerPtr's scheme `+0x16054`, style
    /// 4046, `0xE1` buckets, silent 0.
    BeaconHelp(&'static str),
    /// VERA's optional detailed EVA text (`[VERA] DetailedEvaText=`, default
    /// off): one line naming the object an EVA voice spoke about without
    /// naming it. The audio dispatch arm that admitted the voice collects it,
    /// so text and voice share every gate. `label` selects the VERA template;
    /// `type_id` is the sim's own type, never a lookup or a guess.
    EvaObjectLine {
        label: &'static str,
        type_id: crate::sim::intern::InternedId,
    },
    /// VERA's optional detailed EVA text for an alert with no single subject
    /// object (base/harvester under attack, infiltration, new construction).
    /// Unlike [`Self::EvaObjectLine`] it names no type, so the sim event need
    /// not carry an id. `label` selects the VERA template, resolved verbatim.
    EvaTextLine {
        label: &'static str,
    },
    /// Phobos `Message.Activated.*`: the local client's relation picks the
    /// Owner/Allies/Enemies label.
    PhobosSuperWeaponMessage {
        owner: crate::sim::intern::InternedId,
        sw_type: crate::sim::intern::InternedId,
        audience: crate::rules::phobos_superweapon::PhobosActivatedAudience,
    },
    /// Phobos `Message.LinkedSWAcquired`, shown to the firing house.
    PhobosSuperWeaponLinkedAcquired {
        owner: crate::sim::intern::InternedId,
        sw_type: crate::sim::intern::InternedId,
    },
}
