//! State that `building_power` owns.

/// Saves historically stored the online latch as a one-byte bool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u8", into = "u8")]
#[repr(u8)]
pub enum OnlineLatch {
    Offline = 0,
    Online = 1,
    Derelict = 2,
}

impl From<OnlineLatch> for u8 {
    fn from(value: OnlineLatch) -> Self {
        value as u8
    }
}

impl TryFrom<u8> for OnlineLatch {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Offline),
            1 => Ok(Self::Online),
            2 => Ok(Self::Derelict),
            _ => Err("invalid building online latch"),
        }
    }
}

/// Building43B882 initializes this latch to one. It is independent of
/// Techno+270/278: GoOnline can set it while a Temporal chain still exists.
/// Steam gamemd.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingOnline {
    online: OnlineLatch,
    /// Ares BuildingExt `TogglePower_HasPower` (`+0x51`, constructor true):
    /// the state the last GoOnline/GoOffline left, which a Temporal release
    /// restores instead of forcing the latch on.
    toggle_power_has_power: bool,
}

impl Default for BuildingOnline {
    fn default() -> Self {
        Self {
            online: OnlineLatch::Online,
            toggle_power_has_power: true,
        }
    }
}

impl BuildingOnline {
    /// `online`.
    pub fn online(&self) -> OnlineLatch {
        self.online
    }

    pub fn set_online(&mut self, online: bool) {
        if online {
            self.online = OnlineLatch::Online;
        } else if !self.is_derelict() {
            self.online = OnlineLatch::Offline;
        }
    }

    pub fn is_derelict(&self) -> bool {
        self.online == OnlineLatch::Derelict
    }

    pub fn mark_derelict_if_offline(&mut self) {
        if self.online == OnlineLatch::Offline {
            self.online = OnlineLatch::Derelict;
        }
    }

    /// GoOnline/GoOffline's admitted latch write (`0x00452287`,
    /// `0x00452393`). Ares 3.0 BuildingClass_GoOnline_TogglePower 10014090
    /// and _GoOffline_TogglePower 10014070 also record it when Ares plays
    /// (`ares`, the game's `RuleSet::ares_form`).
    pub fn toggle(&mut self, online: bool, ares: bool) {
        self.set_online(online);
        if ares {
            self.toggle_power_has_power = online;
        }
    }

    /// TemporalGoOffline `0x004521C0` / TemporalGoOnline `0x00452210`. Ares
    /// 3.0 BuildingClass_Enable_TogglePower 10013FB0 (hook `0x00452210`)
    /// restores the last toggle on release instead of storing one.
    pub fn temporal(&mut self, online: bool) {
        // Runs in every game: only `toggle` when Ares plays clears the
        // recorded toggle, so without Ares this stores `online` unchanged.
        let online = online && self.toggle_power_has_power;
        self.set_online(online);
    }

    /// Whether the last GoOffline is still in force (hashed with the latch).
    pub fn ares_toggled_off(&self) -> bool {
        !self.toggle_power_has_power
    }
}
