//! State that `radar_jammer` owns.

/// TechnoExt+18 JammerClass: LastScan and Registered ("jammed anything").
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct RadarJammer {
    last_scan: i32,
    registered: bool,
}

impl RadarJammer {
    /// The frame of the last scan.
    pub fn last_scan(&self) -> i32 {
        self.last_scan
    }

    /// A scan at `frame`.
    pub fn stamp_scan(&mut self, frame: i32) {
        self.last_scan = frame;
    }

    /// The jammer registered with a building.
    pub fn mark_registered(&mut self) {
        self.registered = true;
    }

    /// JammerClass::UnjamAll10068460: a jammer that registered anything
    /// stops; whether it had.
    pub fn release(&mut self) -> bool {
        std::mem::replace(&mut self.registered, false)
    }
}

/// One object's radar-jam state: its own JammerClass and, for a Building,
/// BuildingExt+40 RegisteredJammers in registration order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RadarJamState {
    jammer: Option<RadarJammer>,
    registered_jammers: Vec<u64>,
}

impl RadarJamState {
    /// The object's own JammerClass, made on its first scan.
    pub fn install_jammer(&mut self) -> &mut RadarJammer {
        self.jammer.get_or_insert_default()
    }

    /// The object's own JammerClass, if it has one.
    pub fn jammer_mut(&mut self) -> Option<&mut RadarJammer> {
        self.jammer.as_mut()
    }

    /// TechnoClass_Remove1004B140 frees the JammerClass.
    pub fn remove_jammer(&mut self) {
        self.jammer = None;
    }

    /// JammerClass::Jam registers `jammer` with this building. None when it
    /// already was; otherwise whether it is the first registration.
    pub fn register(&mut self, jammer: u64) -> Option<bool> {
        if self.registered_jammers.contains(&jammer) {
            return None;
        }
        self.registered_jammers.push(jammer);
        Some(self.registered_jammers.len() == 1)
    }

    /// JammerClass::Unjam100683F0 removes `jammer`'s registration. Whether
    /// that was the last one.
    pub fn unregister(&mut self, jammer: u64) -> bool {
        let Some(index) = self
            .registered_jammers
            .iter()
            .position(|&registered| registered == jammer)
        else {
            return false;
        };
        self.registered_jammers.remove(index);
        self.registered_jammers.is_empty()
    }

    /// Building ChangeOwner100163B0 forgets the registered jammers.
    pub fn forget_registered(&mut self) {
        self.registered_jammers.clear();
    }

    /// A Radar/SpySat building some jammer has registered with.
    pub fn is_jammed(&self) -> bool {
        !self.registered_jammers.is_empty()
    }

    /// Whether this entity currently holds an active jammer record.
    pub fn has_active_jammer(&self) -> bool {
        self.jammer.is_some()
    }

    pub fn is_default(&self) -> bool {
        self.jammer.is_none() && self.registered_jammers.is_empty()
    }

    /// The jammers registered with this building, in order.
    pub fn registered_jammers(&self) -> &[u64] {
        &self.registered_jammers
    }
}
