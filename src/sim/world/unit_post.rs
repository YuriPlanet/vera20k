//! Hull and turret turns after firing. Both immediate and parallel
//! updates evaluate one copy and commit only the fields that changed.

use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;

/// Immediate turns use the same facing write as a group of workers.
pub(crate) fn apply_unit_facing(
    entities: &mut EntityStore,
    updates: &[crate::sim::combat::UnitFacingUpdate],
    rules: &RuleSet,
    interner: &StringInterner,
    binary_frame: u32,
) {
    for update in updates {
        let id = update.entity_id;
        let Some((slot, entity)) = entities.get_in_hot_slot(id) else {
            continue;
        };
        let object = interner.object_type(entity.type_ref(), rules);
        let fixed_vehicle = object.is_some_and(|obj| rules.fixed_vehicle_for(obj));
        let rot = object.map(|obj| obj.turret_rot).unwrap_or(5);
        if let Some(write) = compute_pure_unit_facing(
            entity,
            entities.body_facing_at(slot),
            entities.turret_rotation_latch_at(slot),
            None,
            update,
            rot,
            binary_frame,
            rules.ra2(),
            fixed_vehicle,
        ) {
            entities.apply_pure_unit_facing_at_slot(slot, id, write);
        }
    }
}

/// Computed facing delta for a pure Unit post-movement turn, applied in one
/// direct-slot write without repeating facing math.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PureFacingWrite {
    hull: crate::sim::movement::FacingClass,
    barrel: Option<crate::sim::movement::FacingClass>,
    facing_changed: bool,
    latch: bool,
    latch_changed: bool,
}

impl PureFacingWrite {
    pub(crate) const fn hull(self) -> crate::sim::movement::FacingClass {
        self.hull
    }

    pub(crate) const fn barrel(self) -> Option<crate::sim::movement::FacingClass> {
        self.barrel
    }

    pub(crate) const fn facing_changed(self) -> bool {
        self.facing_changed
    }

    pub(crate) const fn latch(self) -> bool {
        self.latch
    }

    pub(crate) const fn latch_changed(self) -> bool {
        self.latch_changed
    }
}

/// Pure computation of [`apply_unit_facing`] for a single Unit, optionally
/// preceded by `UnitClass::Fire_At_Target` case 2's direct turret `Set_Desired`
/// (`0x00736FAC`, which retains the barrel's ROT and `+0x6AF` latch).
/// Returns `None` when the facing slot writes nothing.
pub(crate) fn compute_pure_unit_facing(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    initial_latch: TurretRotationLatch,
    pre_barrel_destination: Option<u16>,
    update: &crate::sim::combat::UnitFacingUpdate,
    rot: i32,
    binary_frame: u32,
    ra2: bool,
    fixed_vehicle: bool,
) -> Option<PureFacingWrite> {
    let mut hull = body_facing;
    let mut barrel = entity.barrel_facing;
    if let Some(desired) = pre_barrel_destination
        && let Some(turret) = barrel.as_mut()
    {
        turret.set(desired, binary_frame);
    }
    let latch = apply_steps(
        &mut hull,
        barrel.as_mut(),
        update,
        initial_latch.is_set(),
        rot,
        binary_frame,
        ra2,
        fixed_vehicle,
    );
    let facing_changed = body_facing != hull || entity.barrel_facing != barrel;
    let latch_changed = initial_latch.is_set() != latch;
    (facing_changed || latch_changed).then_some(PureFacingWrite {
        hull,
        barrel,
        facing_changed,
        latch,
        latch_changed,
    })
}

/// Whether the Facing slot leaves a Unit with no target and no NavCom, whose
/// turret does not spin (`TurretSpins=`), as it is at `binary_frame` and at
/// every later frame while its state stays: hull and turret stand still, the
/// latch is clear, and the turret already faces the hull at the type's
/// `rot`, so arm B's idle return `Set`s nothing whether or not its dwell has
/// run out, and the latch store writes the clear latch again.
pub(crate) fn facing_rests(
    entity: &GameEntity,
    body_facing: crate::sim::movement::FacingClass,
    latch: TurretRotationLatch,
    rot: i32,
    binary_frame: u32,
    ra2: bool,
) -> bool {
    if latch.is_set()
        || body_facing.is_rotating(binary_frame)
        || entity
            .barrel_facing
            .is_some_and(|turret| turret.is_rotating(binary_frame))
    {
        return false;
    }
    compute_pure_unit_facing(
        entity,
        body_facing,
        latch,
        None,
        &crate::sim::combat::UnitFacingUpdate {
            entity_id: 0,
            turret_destination: Some(body_facing.current(binary_frame)),
            turret_spins: false,
            hull_destination: None,
            turret_destination_is_idle_return: true,
        },
        rot,
        binary_frame,
        ra2,
        false,
        // This predicate only covers an already-aligned, non-spinning turret
        // with no target, where Set and Snap are both no-ops. `ra2` is still
        // threaded through so a future change to `apply_steps` cannot silently
        // make RA2 and YR disagree here.
    )
    .is_none()
}

/// The turret rotation latch, `UnitClass+0x6AF`, written only by
/// `UnitClass::Facing_Update @ 0x00736990` (cleared at `0x00736AD5`, re-set
/// from `FacingClass::Is_Rotating` at `0x00736B16`): the Facing slot's store
/// below. Its readers include the transport unload (`0x0073D892`), the radio
/// receivers and Scatter's coordinate arm (`0x00743CFD`), besides
/// `UnitClass::GetFireError @ 0x00741233`. While set, the aim block is
/// skipped so the turret finishes the arc it started instead of
/// re-snapshotting every frame, and — unless the projectile homes — the fire
/// gate answers FIRE_ROTATING(4) at `0x00741250`, refusing the shot until the
/// arc completes.
///
/// Not folded into `world_hash`: it is last tick's `barrel_facing`
/// `Is_Rotating`, which the hash already folds, so a divergence surfaces one
/// tick later through the interpolator itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct TurretRotationLatch {
    rotating: bool,
}

impl TurretRotationLatch {
    /// Set: the turret is finishing the arc it started.
    pub(crate) const fn is_set(self) -> bool {
        self.rotating
    }

    /// Record the post-aim `+0x6AF` arc latch (`0x00736B16`).
    pub(crate) fn record_arc_latch(&mut self, rotating: bool) {
        self.rotating = rotating;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, rotating: bool) {
        self.rotating = rotating;
    }
}

/// Apply the hull first, then aim. A spinning turret keeps the old
/// latch. Otherwise sample rotation before any idle return so the
/// turret can aim at a fresh target during that return.
fn apply_steps(
    hull: &mut crate::sim::movement::FacingClass,
    mut barrel: Option<&mut crate::sim::movement::FacingClass>,
    update: &crate::sim::combat::UnitFacingUpdate,
    initial_latch: bool,
    rot: i32,
    binary_frame: u32,
    ra2: bool,
    fixed_vehicle: bool,
) -> bool {
    // 1. `Fire_At_Target` case 2's hull turn, which native completes before
    //    `Facing_Update` is entered at all (`0x007365E1`/`0x007365E8`).
    //    Phobos `UnitClass_RotationAI_DisallowMoving @ 0x00736B60`: a fixed
    //    Vehicle answers no hull turn; its turret still aims in step 2.
    if !fixed_vehicle && let Some(desired) = update.hull_destination {
        hull.set(desired, binary_frame);
        let raw_destination = hull.destination();
        if let Some(barrel) = barrel.as_deref_mut() {
            barrel.set_rot(rot);
            barrel.set(raw_destination, binary_frame);
        }
    }
    // 2. arm A's aim `Set` (`0x00736A89`) — before the latch store.
    if let Some(desired) = update.turret_destination
        && !update.turret_destination_is_idle_return
        && let Some(barrel) = barrel.as_deref_mut()
    {
        barrel.set_rot(rot);
        barrel.set(desired, binary_frame);
    }
    // 3. The native `TurretSpins` arm follows arm A and bypasses both ordinary
    //    latch writes (`0x00736AD5`, `0x00736B16`) and idle return. `Current`
    //    is sampled after arm A's Set, then the same shared FacingClass::Set
    //    is called at `0x00736BDD`.
    if update.turret_spins {
        if let Some(barrel) = barrel.as_deref_mut() {
            let current = barrel.current(binary_frame);
            let destination = crate::sim::movement::turret::turret_spin_destination(current);
            if ra2 {
                // RA2 0x006FB9D0 calls 0x004B8B10 (FacingClass::Snap, which is
                // YR's 0x004C9300) instead of Set: the spin step lands
                // instantly, with no ROT-paced arc. YR calls Set at
                // 0x00736BDD and interpolates over ROT.
                barrel.snap(destination, binary_frame);
            } else {
                barrel.set_rot(rot);
                barrel.set(destination, binary_frame);
            }
        }
        return initial_latch;
    }
    // 4. the `+0x6AF` store (`0x00736B16`), evaluated on the barrel as it
    //    stands after the writes above. `is_some_and` reproduces the
    //    `0x00736AD5` clear for a turretless unit, which native leaves at 0
    //    because the `Type+0xCA1` test at `0x00736ADC` sends it past both
    //    `Is_Rotating` calls.
    let latch = barrel
        .as_deref()
        .is_some_and(|barrel| barrel.is_rotating(binary_frame));
    // 5. arm B's idle-return `Set` (`0x00736BDD`) — after the latch store,
    //    so the swing-back arc does not arm it.
    if let Some(desired) = update.turret_destination
        && update.turret_destination_is_idle_return
        && let Some(barrel) = barrel
    {
        barrel.set_rot(rot);
        barrel.set(desired, binary_frame);
    }
    latch
}
