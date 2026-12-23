//! `AircraftClass::Fire_At @ 0x00415EE0` (vt+0x3CC), an aircraft's shot.
//! Mission_Attack's strike states call it for each bomb, missile and burst
//! shot ([`super::attack_mission`]).
//!
//! - With a first passenger (`+0x118`) it drops one (`Drop_Payload @
//!   0x00415C60`) and returns NULL (`0x00415EEE..0x00415F05`), before
//!   anything else. Phobos `KickOutPassengers` (hook `0x415EEE`,
//!   `Ext/Aircraft/Hooks.cpp:455-473`) skips that branch when the weapon at
//!   Fire_At's weapon index sets `KickOutPassengers=no`: the shot then fires
//!   normally with the passenger aboard.
//! - Otherwise `TechnoClass::FireAt @ 0x006FDD50` fires. When it answers a
//!   bullet, Fire_At sets that bullet's course by its type's `ROT=`
//!   (`+0xAC`, `+0x2DC`; [`AircraftBulletCourse`]): ROT 0 flies level along
//!   SecondaryFacing (`+0x3A0`) at the Locomotor's Apparent_Speed, ROT 1 at
//!   the target at weapon 0's `Speed=` (`GetWeapon(0)`, whatever slot
//!   fired), any other ROT keeps FireAt's velocity. In retail rules the
//!   Black Eagle's, Harrier's and Boris MiG's missiles are ROT 100; the
//!   Hornet's bomb (`NormalBomb`) and the Osprey's depth charge
//!   (`DepthCharge`) are ROT 1, where FireAt alone would launch them at
//!   speed 1 and leave the bullet's ramp to accelerate them.
//! - Then, on each client whose `0x0050B6F0` admits the owner (the owner's
//!   own client, or in a campaign the player's for a `PlayerControl=`
//!   house too), it asks `MapClass::IsShrouded @ 0x00586360` of that
//!   client's map about its Location (`+0x9C`), the Location offset by
//!   (0x200, 0x200), (-0x200, -0x200) and (0x200, -0x200), that last one
//!   twice (the fourth corner is never asked), and the target's GetCoords.
//!   At the first shrouded one it reveals
//!   `[General] AttackingAircraftSightRange=` around its Location
//!   (`MapClass::RevealArea @ 0x005678E0` by height, final 0 then final 1),
//!   which maps those cells for good. RevealArea's house gate
//!   (`0x00567AB0..0x00567B12`) writes that client's map for the owner
//!   itself or, under `AllyReveal=`, an ally. VERA-only: a Wasm module
//!   seat's map is a client of its own house's shots; its questions leave
//!   the shared Dummy cell alone ([`shrouded_client`]).
//! - Last, with or without a bullet, an aircraft with `+0x6CA` is removed
//!   (UnInit, vt+0xF8 = `FootClass::UnInit @ 0x004DE5D0`). Only the kamikaze
//!   tracker's Push sets it (`crate::sim::kamikaze`), on a missile whose
//!   launcher lost it, and no `MissileSpawn=` type in retail rules has a
//!   weapon to fire.
//!
//! The strike states ignore the bullet Fire_At returns.
//!
//! RNG: none of its own (TechnoClass::FireAt's draws are its own). Timers:
//! none. Detach: UnInit's.
//!
//! This is Fire_At's order as plain data: [`drops_payload`], then
//! TechnoClass::FireAt, then [`fire_at_acts`]. The receiver runs it
//! (`combat::aircraft_release`).
//!
//! Evidence: `tools/spatial_oracle/aircraft_fire_at.py` runs the original
//! 0x00415EE0 with the trig, Vector3D and Apparent_Speed math native; its
//! tests replay every row through these, the bullet's velocity bit for bit.
//!
//! RESIDUAL: Apparent_Speed scales the type's speed by the Fly's
//! CurrentSpeed, a double natively whose 0.1 ramp rounds
//! (0.7999999999999999 on its eighth frame) where VERA's SimFixed ramp is
//! exact (`movement::air_movement`). On the ramp's eighth to tenth frames a
//! ROT 0 bullet can leave one lepton a frame faster (24 for 23 at `Speed=`
//! 30). The oracle's speeds are exact fractions; no retail aircraft fires a
//! ROT 0 bullet.
//!
//! [`AircraftBulletCourse`]: crate::sim::projectile::launch::AircraftBulletCourse

use crate::map::resolved_terrain::DetachedRun;
use crate::sim::projectile::ProjectileCoord;

#[cfg(all(test, tests_sim_a_b))]
#[path = "fire_at_tests.rs"]
mod tests;

/// The Location offsets the shroud test asks first (`0x00416332..0x004164FF`),
/// before the target's coordinate.
const SHROUD_PROBES: [(i32, i32); 5] = [
    (0, 0),
    (0x200, 0x200),
    (-0x200, -0x200),
    (0x200, -0x200),
    (0x200, -0x200),
];

/// Whether Fire_At drops its first passenger (`+0x118`; `Drop_Payload @
/// 0x00415C60`) instead of firing. Phobos `KickOutPassengers`
/// (`Ext/Aircraft/Hooks.cpp:455-473`, hook `0x415EEE`) asks an aircraft that
/// `carries` one whether the weapon at `weapon_index` `kicks` it out before
/// firing: the shot's own `SelectWeapon(Target)` weapon index (`Fire_At`'s
/// `wpIdx`, `None` when the selection resolved to no weapon), the one its
/// emission uses. The stock answer is yes; a weapon whose
/// `KickOutPassengers=` (or the global default) is `no` skips the drop and
/// fires with the passenger still aboard.
pub(crate) fn drops_payload(
    weapon_index: Option<i32>,
    carries: bool,
    kicks: impl FnOnce(Option<i32>) -> bool,
) -> bool {
    carries && kicks(weapon_index)
}

/// What Fire_At does after TechnoClass::FireAt, each where the original does
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FireAtAct {
    /// The bullet flies level (`AircraftBulletCourse::Level`): the
    /// Locomotor's (`+0x674`) Apparent_Speed (interface `+0x84`), then
    /// SecondaryFacing's (`+0x3A0`) Current (`0x004C93D0`).
    LevelCourse,
    /// The bullet flies at the target (`AircraftBulletCourse::AtTarget`):
    /// the aircraft's GetCoords (vt+0x48), the target's, then GetWeapon(0)'s
    /// `Speed=` (vt+0x3F8, `+0xA8`).
    TargetCourse,
    /// Each client on which `0x0050B6F0` admits the owner (`+0x21C`), with
    /// its own PlayerPtr, asks [`shrouded_client`] of its map and reveals
    /// where it answers.
    AskShroud,
    /// UnInit (vt+0xF8) of an aircraft with `+0x6CA`.
    Expire,
}

/// What follows a shot whose bullet has `rot`, its type's `ROT=` (`+0xAC`,
/// `+0x2DC`), or `None` when TechnoClass::FireAt answered no bullet.
pub(crate) fn fire_at_acts(rot: Option<i32>) -> &'static [FireAtAct] {
    use FireAtAct::{AskShroud, Expire, LevelCourse, TargetCourse};
    match rot {
        None => &[Expire],
        Some(0) => &[LevelCourse, AskShroud, Expire],
        Some(1) => &[TargetCourse, AskShroud, Expire],
        Some(_) => &[AskShroud, Expire],
    }
}

/// A client's map that found the shot shrouded, to be revealed around the
/// aircraft's Location before this drops.
#[must_use = "the client's map is still to be revealed"]
pub(crate) struct ShroudedClient {
    /// VERA-only: a Wasm module seat's lookups leave the shared Dummy cell
    /// alone (`crate::sim::world::seat_map_walk`), its reveal's included.
    _seat: Option<DetachedRun>,
}

impl ShroudedClient {
    /// `MapClass::RevealArea`'s final argument, pass by pass.
    pub(crate) const PASSES: [bool; 2] = [false, true];
}

/// One client's question: `MapClass::IsShrouded @ 0x00586360` (`is_shrouded`)
/// at the offsets around the Location (`+0x9C`), then at the target's
/// GetCoords (vt+0x48), up to the first shrouded one. `seat` is held across
/// the questions and the reveal of the answer.
pub(crate) fn shrouded_client(
    seat: Option<DetachedRun>,
    location: ProjectileCoord,
    target: impl FnOnce() -> ProjectileCoord,
    mut is_shrouded: impl FnMut(ProjectileCoord) -> bool,
) -> Option<ShroudedClient> {
    let shrouded = SHROUD_PROBES.iter().any(|&(dx, dy)| {
        is_shrouded(ProjectileCoord::new(
            location.x.wrapping_add(dx),
            location.y.wrapping_add(dy),
            location.z,
        ))
    }) || is_shrouded(target());
    shrouded.then_some(ShroudedClient { _seat: seat })
}
