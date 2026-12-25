//! State that `attach_effect::stats` owns.

/// Phobos `AttachEffectTechnoProperties`'s cached stat fold
/// (`TechnoExt::RecalculateStatMultipliers`, Body.Update.cpp:1124). The
/// instance list stays the source of truth; this is recomputed from it when
/// the list changes at creation, owner change or an effect pass, and it
/// never enters the save or the state hash.
///
/// RESIDUALS: the shield pre-stage still divides with the unrestricted armor
/// product and the receiver's restricted roll runs before the receiver's rare
/// early returns (see the two methods); `disable_weapons` needs the
/// `GetFireError` hooks at `0x006FC0C5` (REARM, unless the firer's
/// `FootClass+0x6CC IsAttackedByLocomotor` is set) and `0x006FC5C7`
/// (open-topped `CheckTransportDisableWeapons` asks the transport's flag),
/// plus the gattling AI arms, and VERA keeps no `IsAttackedByLocomotor`
/// producer; and the charge-turret half of
/// `ROFMultiplier.ApplyOnCurrentTimer` needs the
/// `LastRearmWasFullDelay`/charge-timer state VERA does not keep.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PhobosStatMultipliers {
    pub firepower: f64,
    pub armor: f64,
    pub speed: f64,
    pub rof: f64,
    pub cloakable: bool,
    pub force_decloak: bool,
    pub disable_weapons: bool,
    pub unkillable: bool,
    pub has_restricted_armor: bool,
    pub has_range_modifier: bool,
    pub has_crit_modifiers: bool,
}

impl PhobosStatMultipliers {
    pub const DEFAULT: Self = Self {
        firepower: 1.0,
        armor: 1.0,
        speed: 1.0,
        rof: 1.0,
        cloakable: false,
        force_decloak: false,
        disable_weapons: false,
        unkillable: false,
        has_restricted_armor: false,
        has_range_modifier: false,
        has_crit_modifiers: false,
    };
}

impl Default for PhobosStatMultipliers {
    fn default() -> Self {
        Self::DEFAULT
    }
}
