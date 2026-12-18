//! State that `vehicle_theft` owns.

/// Installed Ares TechnoExt+68/+6C/+70; +338 remains the existing captor
/// type owner. Copy only the accumulator, never a donor's rank cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CapturedDriver {
    owner: Option<crate::sim::intern::InternedId>,
    health: i32,
    experience: crate::util::native_x87::NativeF32Bits,
}

impl Default for CapturedDriver {
    fn default() -> Self {
        // Techno ctor hook6F3260 ->10046F70 ->10042CA0; stores
        // 10042DB5/10042DC8/10042DCF initialize experience0, health-1, NULL.
        Self {
            owner: None,
            health: -1,
            experience: crate::util::native_x87::NativeF32Bits::from_bits(0),
        }
    }
}

/// TechnoExt constructor10042CA0 and capture10045D21..10045D55. The fatal
/// receiver1004650F marks the survivor pass once before its refusal gates.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct VehicleDriverState {
    captured: CapturedDriver,
    killed: bool,
    survivors_handled: bool,
    /// TechnoExt+B0 selects the Script67 variant of Foot's vt+34C seek.
    #[serde(default)]
    vehicle_seek: bool,
}

impl VehicleDriverState {
    pub fn killed(&self) -> bool {
        self.killed
    }

    /// Ares100456E8..100456F5 copies the new HouseType's MultiplayPassive,
    /// before even testing whether the owner itself changes.
    pub fn set_killed_from_owner(&mut self, passive: bool) {
        self.killed = passive;
    }

    pub fn set_vehicle_seek(&mut self, value: bool) {
        self.vehicle_seek = value;
    }

    pub fn vehicle_seek(&self) -> bool {
        self.vehicle_seek
    }
    pub fn record_captor(
        &mut self,
        owner: crate::sim::intern::InternedId,
        health: i32,
        experience: crate::util::native_x87::NativeF32Bits,
    ) {
        self.captured = CapturedDriver {
            owner: Some(owner),
            health,
            experience,
        };
    }

    pub fn restore_driver(&mut self) {
        self.killed = false;
    }

    pub fn begin_survivor_release(&mut self, ignore_defenses: bool) -> bool {
        let handled = self.survivors_handled;
        self.survivors_handled = true;
        !handled && !self.killed && !ignore_defenses
    }

    pub fn captured(&self) -> CapturedDriver {
        self.captured
    }
}

impl CapturedDriver {
    pub fn owner(self) -> Option<crate::sim::intern::InternedId> {
        self.owner
    }
    pub fn health(self) -> i32 {
        self.health
    }
    pub fn experience(self) -> crate::util::native_x87::NativeF32Bits {
        self.experience
    }
}
