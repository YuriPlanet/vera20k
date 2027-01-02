//! State that the `entity_store::voxel_recoil` column owns.

use crate::rules::recoil::{RecoilConfig, RecoilControl};

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Recoil {
    control: RecoilControl,
    step: f32,
    travel: f32,
    state: i32,
    left: i32,
}

impl Recoil {
    /// `step`.
    pub fn step(&self) -> f32 {
        self.step
    }

    /// `control`.
    pub fn control(&self) -> RecoilControl {
        self.control
    }

    /// `left`.
    pub fn left(&self) -> i32 {
        self.left
    }

    /// `state`.
    pub fn state(&self) -> i32 {
        self.state
    }

    /// The part's displacement.
    pub fn travel(&self) -> f32 {
        self.travel
    }

    /// The part is recoiling (state other than 0).
    pub fn is_moving(&self) -> bool {
        self.state != 0
    }

    /// Phobos `UnitExt::RecordRecoilData`: zero the travel, then arm.
    pub fn record_phobos(&mut self) {
        self.travel = 0.0;
        self.fire();
    }

    pub fn new(control: RecoilControl) -> Self {
        Self {
            control,
            step: 0.0,
            travel: 0.0,
            state: 0,
            left: 0,
        }
    }

    /// RecoilData70ECE0; FireAt6FF0DD..6FF15B inlines the same state change.
    /// A repeated shot preserves current displacement, even during recovery.
    pub fn fire(&mut self) {
        let [travel, compress, _, _] = self.control.parameters();
        if travel != 0 {
            self.state = 1;
            self.left = compress.max(1);
            self.step = (f64::from(travel) / f64::from(self.left)) as f32;
        }
    }

    /// RecoilData70ED10. A one-frame hold transitions to recovery immediately.
    pub fn update(&mut self) {
        if self.state == 0 {
            return;
        }
        self.left = self.left.wrapping_sub(1);
        self.travel += self.step;
        if self.left > 0 {
            return;
        }
        let [travel, _, recover, hold] = self.control.parameters();
        match self.state {
            1 => {
                self.state = 2;
                self.left = hold;
                self.step = 0.0;
                if hold > 1 {
                    return;
                }
            }
            2 => {}
            3 => {
                self.state = 0;
                self.travel = 0.0;
                return;
            }
            _ => return,
        }
        self.state = 3;
        self.left = recover.max(1);
        self.step = (-f64::from(travel) / f64::from(self.left)) as f32;
    }
}

/// Stored out of line only for types enabling TurretRecoil. The two native
/// components have one entity-owned lifetime; despawning the entity drops them
/// together.
///
/// Kept at 64 bytes exactly: Phobos extra turret/barrel recoil components
/// live in the separate `voxel_recoil_extras` column so the old wire encoding
/// and boxed ceiling stay unchanged.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VoxelRecoil {
    parts: [Recoil; 2],
}

/// Phobos `UnitExt::ExtraTurretRecoil` / `ExtraBarrelRecoil`: one recoil
/// component per extra turret and per barrel slot (`Ext/Unit/Body.cpp:372`).
/// Presentation-only like the native pair; the wire does not carry it, so a
/// save made mid-recoil resumes these extras at rest.
#[derive(Debug, Clone)]
pub struct VoxelRecoilExtrasState {
    extra_turrets: Vec<Recoil>,
    extra_barrels: Vec<Recoil>,
}

/// Frozen travels for the Phobos extra turret/barrel recoil components,
/// captured beside the primary pair for one presentation frame.
#[derive(Debug, Clone, Default)]
pub struct VoxelRecoilExtras {
    pub turrets: Vec<f32>,
    pub barrels: Vec<f32>,
}

/// Which extra component a Phobos shot arms: `Some(index)` for the extra
/// turret/barrel array, `None` for the native primary component.
pub fn phobos_extra_selection(
    burst_index: i32,
    burst_per_turret: i32,
    extra_turret_count: usize,
    extra_barrel_count: usize,
) -> (Option<usize>, Option<usize>) {
    let burst = i64::from(burst_index.max(0));
    let per_turret = i64::from(burst_per_turret.max(0));
    let turret_count = extra_turret_count as i64;
    let barrel_count = extra_barrel_count as i64;
    let turret_index = if per_turret > 0 {
        (burst / per_turret) % (turret_count + 1)
    } else {
        0
    };
    let turret = (turret_index > 0).then(|| (turret_index - 1) as usize);
    let barrel_index = if turret_count > 0 || barrel_count > 0 {
        burst % ((barrel_count + 1) * (turret_count + 1))
    } else {
        0
    };
    let barrel = (barrel_index > 0).then(|| (barrel_index - 1) as usize);
    (turret, barrel)
}

impl VoxelRecoilExtrasState {
    pub fn new(
        config: RecoilConfig,
        extra_turret_count: usize,
        extra_barrel_count: usize,
    ) -> Option<Box<Self>> {
        if !config.enabled() {
            return None;
        }
        let [turret, barrel] = config.controls();
        let extra_barrel_slots = (extra_barrel_count + 1)
            .saturating_mul(extra_turret_count + 1)
            .saturating_sub(1);
        Some(Box::new(Self {
            extra_turrets: vec![Recoil::new(turret); extra_turret_count],
            extra_barrels: vec![Recoil::new(barrel); extra_barrel_slots],
        }))
    }

    pub fn extra_turrets(&self) -> &[Recoil] {
        &self.extra_turrets
    }

    pub fn extra_barrels(&self) -> &[Recoil] {
        &self.extra_barrels
    }

    pub fn is_moving(&self) -> bool {
        self.extra_turrets.iter().any(Recoil::is_moving)
            || self.extra_barrels.iter().any(Recoil::is_moving)
    }

    /// Arm the selected extra components; the primary components are armed by
    /// the `VoxelRecoil` row from the same selection.
    pub fn record_phobos_selected(
        &mut self,
        burst_index: i32,
        burst_per_turret: i32,
        extra_turret_count: usize,
        extra_barrel_count: usize,
    ) {
        let (turret, barrel) = phobos_extra_selection(
            burst_index,
            burst_per_turret,
            extra_turret_count,
            extra_barrel_count,
        );
        if let Some(index) = turret
            && let Some(part) = self.extra_turrets.get_mut(index)
        {
            part.record_phobos();
        }
        if let Some(index) = barrel
            && let Some(part) = self.extra_barrels.get_mut(index)
        {
            part.record_phobos();
        }
    }

    /// Every extra component advances one frame.
    pub fn update(&mut self) {
        for part in &mut self.extra_turrets {
            part.update();
        }
        for part in &mut self.extra_barrels {
            part.update();
        }
    }
}

impl VoxelRecoil {
    /// The turret and barrel parts.
    pub fn new(parts: [Recoil; 2]) -> Self {
        Self { parts }
    }

    /// The recoil a new object starts with: both parts at rest for a type
    /// enabling `TurretRecoil`, nothing for any other.
    pub fn for_type(config: RecoilConfig) -> Option<Box<Self>> {
        config
            .enabled()
            .then(|| Box::new(Self::new(config.controls().map(Recoil::new))))
    }

    /// The turret and barrel parts.
    pub fn parts(&self) -> &[Recoil; 2] {
        &self.parts
    }

    /// Whether either primary part is moving.
    pub fn is_moving(&self) -> bool {
        self.parts.iter().any(Recoil::is_moving)
    }

    /// A shot arms both parts.
    pub fn fire(&mut self) {
        for part in &mut self.parts {
            part.fire();
        }
    }

    /// Phobos' shot zeroes both parts' travel before arming them.
    pub fn record_phobos(&mut self) {
        for part in &mut self.parts {
            part.record_phobos();
        }
    }

    /// Phobos `UnitExt::RecordRecoilData` primary arm: arm the turret and/or
    /// barrel only when the burst selection chose the primary component.
    pub fn record_phobos_selected(
        &mut self,
        burst_index: i32,
        burst_per_turret: i32,
        extra_turret_count: usize,
        extra_barrel_count: usize,
    ) {
        let (turret, barrel) = phobos_extra_selection(
            burst_index,
            burst_per_turret,
            extra_turret_count,
            extra_barrel_count,
        );
        if turret.is_none() {
            self.parts[0].record_phobos();
        }
        if barrel.is_none() {
            self.parts[1].record_phobos();
        }
    }

    /// Both parts advance one frame.
    pub fn update(&mut self) {
        for part in &mut self.parts {
            part.update();
        }
    }
}
