//! Pure superweapon component and selection state types owned by
//! `vera20k-sim-world` and shared across commands, entities, and superweapons.

use crate::sim::intern::InternedId;
use crate::sim::sim_geo::DriveCoord;
use serde::{Deserialize, Serialize};

/// Saved, owner-scoped one-use selection for money-bearing two-click powers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaidSuperWeaponSelection {
    pub source: InternedId,
    pub destination: InternedId,
    pub sequence: u64,
}

/// Presentation/audio commands emitted by the chronosphere screen effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChronoScreenCommand {
    Start,
    Draw { step: i32, duration: i32 },
    White,
    Pause,
    CaptureDestination,
    Finish,
}

/// Saved chronosphere screen-effect progression state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChronoScreenState {
    phase: u8,
    remaining: i32,
    duration: i32,
    prior_input_locked: bool,
}

impl ChronoScreenState {
    pub const fn active(&self) -> bool {
        self.phase != 0
    }

    pub fn start(&mut self, duration: i32, prior_input_locked: bool) -> bool {
        if duration <= 0 {
            return false;
        }
        *self = Self {
            phase: 1,
            remaining: duration,
            duration,
            prior_input_locked,
        };
        true
    }

    pub fn step(&mut self) -> Vec<ChronoScreenCommand> {
        use ChronoScreenCommand::*;
        let mut commands = Vec::new();
        match self.phase {
            1 | 3 => {
                let step = if self.phase == 1 {
                    self.duration.wrapping_sub(self.remaining)
                } else {
                    self.remaining
                };
                commands.push(Draw {
                    step,
                    duration: self.duration,
                });
                self.remaining = self.remaining.wrapping_sub(1);
                if self.remaining == 0 {
                    if self.phase == 1 {
                        self.phase = 2;
                        self.remaining = 45;
                    } else {
                        self.phase = 0;
                        commands.push(Finish);
                    }
                }
            }
            2 => {
                commands.push(White);
                self.remaining = self.remaining.wrapping_sub(1);
                if self.remaining == 1 {
                    commands.push(Pause);
                }
                if self.remaining == 0 {
                    self.remaining = self.duration;
                    self.phase = 3;
                    commands.push(CaptureDestination);
                }
            }
            _ => {}
        }
        commands
    }

    pub const fn prior_input_locked(&self) -> bool {
        self.prior_input_locked
    }

    pub const fn phase(&self) -> u8 {
        self.phase
    }

    pub const fn remaining(&self) -> i32 {
        self.remaining
    }

    pub const fn duration(&self) -> i32 {
        self.duration
    }
}

/// Drop-pod locomotor flight state carried on a descending unit.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DropPodFlight {
    destination: Option<[i32; 3]>,
    out_of_map: bool,
    /// The frame the pod locomotor began carrying the Foot. Phobos's Process
    /// (`0x4B5B70`) counts from `ParalysisTimer.StartTime`; FootClass's
    /// constructor (`0x004D33F6`) writes that field from the current frame,
    /// and CreateWithDroppod constructs the Foot immediately before the first
    /// Move_To, so VERA records the construction frame here.
    #[serde(default)]
    start_frame: u32,
}

impl DropPodFlight {
    /// A pod that began carrying its Foot at `start_frame`.
    pub fn starting_at(start_frame: u32) -> Self {
        Self {
            start_frame,
            ..Self::default()
        }
    }

    /// The landing coordinate stored by Move_To, its Z the ground's.
    pub fn destination(&self) -> Option<DriveCoord> {
        self.destination.map(|[x, y, z]| DriveCoord { x, y, z })
    }

    /// Frames since the pod began carrying the Foot.
    pub fn elapsed(&self, frame: u32) -> u32 {
        frame.wrapping_sub(self.start_frame)
    }

    /// Whether the drop-pod entry point started outside the playfield.
    pub const fn out_of_map(&self) -> bool {
        self.out_of_map
    }

    /// Store the landing coordinate and out-of-map flag.
    pub fn assign_landing(&mut self, destination: DriveCoord, out_of_map: bool) {
        self.destination = Some([destination.x, destination.y, destination.z]);
        self.out_of_map = out_of_map;
    }
}
