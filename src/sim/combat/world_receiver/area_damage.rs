//! `Apply_area_damage @ 0x00489280`: the area receivers around an impact,
//! the optional Ares detonation effects, then the area rocking and bridge
//! damage.
//!
//! Source: `docs/en/ares-generic-warhead.md`; `world_receiver` keeps the
//! receiver transaction and re-exports this entry.

use super::*;
use crate::sim::world::damage_consequences::DamageConsequences;

/// How an impact reaches the area receivers. A missing attacker alone
/// cannot distinguish a direct area-damage call from an explicit detonation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaDamageKind {
    /// A direct `MapClass::DamageArea` (`0x00489280`) caller that never enters
    /// Ares' `BulletClass_Detonate` (`0x0046920B`) hook: TAction 42's
    /// `DoExplosionAt` (0x006E250B), C4 cell blasts (0x0051A6C1/79E/7D3), gas
    /// crates (0x00481E33/89), napalm crates (0x00482836) and HunterSeeker
    /// (0x1004DDBD via 0x1000ABF0). `DamageArea_NullDamage` (0x004892BE)
    /// only gates entry; it does not run the detonation effects.
    Direct { affects_tiberium: bool },
    /// An explicit detonation or superweapon payload that runs Ares'
    /// `WarheadTypeExt::Detonate` boundary around the area damage.
    WithAresEffects { affects_tiberium: bool },
}

/// Existing callers only specify whether to damage ore.
impl From<bool> for AreaDamageKind {
    fn from(affects_tiberium: bool) -> Self {
        Self::WithAresEffects { affects_tiberium }
    }
}

/// `Apply_area_damage @ 0x00489280` outside a damage transaction (an
/// anim's landing at `0x00423EAB`, the Psychic Dominator at `0x0053B16B`, a
/// bomb's fuse at `0x006FA712`):
/// the area's receivers around `impact` committed in order, then area rocking
/// (`0x00489B49`) and bridge damage (`0x00489E87`). `origin` is the source object, the source
/// house and the warhead's id.
/// `affects_tiberium` gates only the per-cell Reduce_Tiberium call at
/// `0x00489648..0x00489665` (original gamemd.exe); all other area effects remain active.
pub fn apply_area_damage(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &WarheadType,
    kind: impl Into<AreaDamageKind>,
    origin: (u64, Option<InternedId>, InternedId),
    effects: &mut FrameEffects<'_>,
) -> AreaDamageApply {
    let (affects_tiberium, apply_ares_effects) = match kind.into() {
        AreaDamageKind::Direct { affects_tiberium } => (affects_tiberium, false),
        AreaDamageKind::WithAresEffects { affects_tiberium } => (affects_tiberium, true),
    };
    if apply_ares_effects {
        // Ares `WarheadTypeExt::Detonate` runs this boundary before
        // `MapClass::DamageArea`, so a warhead's own `AttachEffect` - an armour
        // multiplier included - reaches the target for that same strike.
        world.ares_apply_ripples([impact.x, impact.y, impact.z], warhead);
        world.apply_ares_attach_effect_detonation(impact, origin.1, warhead, rules);
    }
    let mut run = ReceiverRun::default().with_effects(effects);
    let mut pings = Vec::new();
    let (mut death, crit_active, area_result) = apply_area_damage_in_run(
        world,
        &mut run,
        rules,
        overlay_registry,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
        None,
        &mut pings,
    );
    if apply_ares_effects {
        // The curtain grant and EMP follow the receivers: neither changes the
        // damage this strike deals. Ares' curtain branch would deal it again, so
        // the grant passes zero and a curtain warhead bites once.
        world.apply_ares_iron_curtain_detonation(
            &mut run,
            impact,
            origin.1,
            warhead,
            0,
            rules,
            overlay_registry,
            &mut death,
        );
        world.apply_ares_emp_detonation(
            impact,
            Some(origin.0),
            origin.1,
            warhead,
            rules,
            run.effects(),
        );
    }
    let navigation = run.finish();
    let _ = DamageConsequences::immediate(death, pings, navigation).commit(world, rules, effects);
    AreaDamageApply {
        crit_active,
        area_result,
    }
}
