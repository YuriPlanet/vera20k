//! State that `world::techno_ai::ares_prism_forwarding` owns.

/// One building's `cPrismForwarding` (BuildingExt `+0x10`; save order
/// `10018C70`: Senders, SupportTarget, PrismChargeDelay, DamageReserve,
/// ModifierReserve). Every link is a building's stable id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresPrismForwarding {
    /// `Senders` (`+0x4`): the towers feeding this one, in the order they
    /// were attached.
    senders: Vec<u64>,
    /// `SupportTarget` (`+0x1C`): the tower this one feeds.
    support_target: Option<u64>,
    /// `PrismChargeDelay` (`+0x20`): frames before the countdown starts.
    charge_delay: i32,
    /// `DamageReserve` (`+0x24`): flat damage the feeding towers added.
    damage_reserve: i32,
    /// `ModifierReserve` (`+0x28`, a double): the support percent the
    /// feeding towers added. Every addend is an int, so the double sum is
    /// exact and an i64 holds it bit for bit within +-2^53.
    modifier_reserve: i64,
}

impl AresPrismForwarding {
    /// The modifier reserve passed down the chain.
    pub fn modifier_reserve(&self) -> i64 {
        self.modifier_reserve
    }

    /// The damage reserve passed down the chain.
    pub fn damage_reserve(&self) -> i32 {
        self.damage_reserve
    }

    /// `DynamicVectorClass::Remove`: `sender` leaves the Senders (the first
    /// match).
    pub fn leave_sender(&mut self, sender: u64) {
        if let Some(index) = self.senders.iter().position(|&id| id == sender) {
            self.senders.remove(index);
        }
    }

    /// `sender` joins the Senders unless already listed.
    pub fn admit_sender(&mut self, sender: u64) {
        if !self.senders.contains(&sender) {
            self.senders.push(sender);
        }
    }

    /// `cPrismForwarding::RemoveAllSenders` empties the Senders.
    pub fn clear_senders(&mut self) {
        self.senders.clear();
    }

    /// `cPrismForwarding::SetSupportTarget`'s target.
    pub fn aim_support(&mut self, target: Option<u64>) {
        self.support_target = target;
    }

    /// The tower charges for `delay` frames before it fires.
    pub fn delay_charge(&mut self, delay: i32) {
        self.charge_delay = delay;
    }

    /// One frame of a pending charge: None without one, otherwise whether
    /// the charge just ended.
    pub fn tick_charge(&mut self) -> Option<bool> {
        if self.charge_delay < 1 {
            return None;
        }
        self.charge_delay -= 1;
        Some(self.charge_delay < 1)
    }

    /// Both reserves are spent.
    pub fn clear_reserves(&mut self) {
        self.modifier_reserve = 0;
        self.damage_reserve = 0;
    }

    /// The tower goes idle: no charge and no reserves.
    pub fn go_idle(&mut self) {
        self.charge_delay = 0;
        self.clear_reserves();
    }

    /// A support beam adds `modifier` and `damage` to this tower's
    /// reserves.
    pub fn take_reserve(&mut self, modifier: i64, damage: i32) {
        self.modifier_reserve = modifier.wrapping_add(self.modifier_reserve);
        self.damage_reserve = self.damage_reserve.wrapping_add(damage);
    }

    /// Folded only while the building is part of a network or holds a
    /// reserve.
    pub fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if *self != Self::default() {
            std::hash::Hash::hash(b"ares-prism-forwarding-v1", hasher);
            std::hash::Hash::hash(self, hasher);
        }
    }

    /// The towers feeding this one.
    pub fn senders(&self) -> &[u64] {
        &self.senders
    }

    /// The tower this one feeds.
    pub fn support_target(&self) -> Option<u64> {
        self.support_target
    }

    /// `PrismChargeDelay`.
    pub fn charge_delay(&self) -> i32 {
        self.charge_delay
    }
}
