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
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VoxelRecoil {
    parts: [Recoil; 2],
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

    /// Both parts advance one frame.
    pub fn update(&mut self) {
        for part in &mut self.parts {
            part.update();
        }
    }
}
