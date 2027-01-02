//! State that `capture_manager` owns.

use crate::sim::anim_class::AnimId;
use crate::sim::intern::InternedId;
use serde::{Deserialize, Serialize};

/// The victim side: `TechnoClass+0x2C0` MindControlledBy, `+0x2C4` the
/// Psychic Dominator's permanent control and `+0x2C8` the ring anim.
/// Written only by this module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MindControlLink {
    controller: Option<u64>,
    ring_anim: Option<AnimId>,
    /// `+0x2C4`: set by `PsyDom::MindControlArea` (`0x0053B2A2`); nothing
    /// clears it.
    permanent: bool,
    /// Techno+2CC: the House controlling a trigger-transferred building.
    /// Constructor6F2E5D=null; House50D290 writes it after ChangeOwner.
    /// Independent of both the unit controller and the Dominator bit.
    #[serde(default)]
    house_controller: Option<InternedId>,
    /// Techno+2E0: its pre-transfer House. ChangeOwner7017A0 clears only
    /// this pointer, so a later ordinary capture can leave +2CC nonnull
    /// while GetOriginalOwner70F820 returns NULL. Do not merge the pair.
    #[serde(default)]
    house_original_owner: Option<InternedId>,
    /// Phobos `TechnoExt::BeControlledThreatFrame`: absolute frame until which
    /// the original owner's side ignores this victim's automatic targeting and
    /// retaliation; 0 when no delay is pending.
    #[serde(default)]
    controlled_threat_frame: i32,
    /// Phobos `TechnoClass+0x2C1` `MindControlledByAUnit`: set by a
    /// `ChangeOwner.SetAsMindControl=yes` warhead. Distinct from the native
    /// controller (`+0x2C0`) and Dominator permanent bit (`+0x2C4`).
    #[serde(default)]
    unit_mind_controlled: bool,
}

/// The world hash folds the controller and ring as it always has, and the
/// permanent byte only when it is set.
impl std::hash::Hash for MindControlLink {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.controller.hash(hasher);
        self.ring_anim.hash(hasher);
        if self.permanent {
            0x2c4_u32.hash(hasher);
        }
        if self.house_controller.is_some() || self.house_original_owner.is_some() {
            b"trigger-house-control-v1".hash(hasher);
            self.house_controller.hash(hasher);
            self.house_original_owner.hash(hasher);
        }
        if self.controlled_threat_frame != 0 {
            b"phobos-mind-control-threat-delay-v1".hash(hasher);
            self.controlled_threat_frame.hash(hasher);
        }
        if self.unit_mind_controlled {
            b"phobos-change-owner-mind-control-v1".hash(hasher);
        }
    }
}

impl MindControlLink {
    /// Marks a warhead `ChangeOwner.SetAsMindControl=yes` transfer.
    pub fn mark_unit_mind_controlled(&mut self) {
        self.unit_mind_controlled = true;
    }

    /// Phobos `TechnoClass+0x2C1` `MindControlledByAUnit`.
    pub fn unit_mind_controlled(&self) -> bool {
        self.unit_mind_controlled
    }

    /// The controller takes the object over (`+0x2E8`) and stamps the threat
    /// frame its capture reads.
    pub fn capture(&mut self, controller: u64, threat_frame: i32) {
        self.controller = Some(controller);
        self.controlled_threat_frame = threat_frame;
    }

    /// The controller lets go.
    pub fn release(&mut self) {
        self.controller = None;
        self.controlled_threat_frame = 0;
    }

    /// A house control walk records the original owner and the controlling
    /// house (both `None` on a restore).
    pub fn record_house_control(
        &mut self,
        original: Option<InternedId>,
        controller: Option<InternedId>,
    ) {
        self.house_original_owner = original;
        self.house_controller = controller;
    }

    /// The control becomes permanent (Psychic Dominator, a mastermind's
    /// overload), or stops being so.
    pub fn make_permanent(&mut self, permanent: bool) {
        self.permanent = permanent;
    }

    /// The ring animation leaves the object.
    pub fn take_ring_anim(&mut self) -> Option<AnimId> {
        self.ring_anim.take()
    }

    /// Retail gamemd.exe TechnoClass::Detach710435..71043D clears only the
    /// matching ring; the controller and permanent-control flag survive.
    pub fn anim_pointer_expired(&mut self, animation: AnimId) {
        if self.ring_anim == Some(animation) {
            self.ring_anim = None;
        }
    }

    /// `TechnoClass::IsMindControlled @ 0x007105E0`: a controller (`+0x2C0`)
    /// or the Dominator's permanent control (`+0x2C4`).
    pub fn is_mind_controlled(&self) -> bool {
        self.controller.is_some() || self.permanent
    }

    /// Whether a ring anim (`+0x2C8`) is attached, whose visibility the
    /// disguise update sets (`update_disguise_ring_visibility`).
    pub fn has_ring_anim(&self) -> bool {
        self.ring_anim.is_some()
    }

    /// The ring animation (`+0x2C8`) that follows a deploy or repack.
    pub fn ring_anim(&self) -> Option<AnimId> {
        self.ring_anim
    }

    /// Drops the ring animation when it cannot follow its victim.
    pub fn clear_ring_anim(&mut self) {
        self.ring_anim = None;
    }

    /// Attaches a preserved mind-control ring animation to a replacement object
    /// during Phobos deploy or repack control transfer.
    pub fn attach_ring_anim(&mut self, anim: AnimId) {
        self.ring_anim = Some(anim);
    }

    /// Tests: hold `anim` as the ring anim (`+0x2C8`) without spawning it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ring_anim_for_test(&mut self, anim: Option<AnimId>) {
        self.ring_anim = anim;
    }

    /// `+0x2C0` MindControlledBy alone, which the deploy and repack tests
    /// read (`0x00700ED0`, `0x00449C15`, `0x0044F614`, `0x00449D50`).
    pub fn controller(&self) -> Option<u64> {
        self.controller
    }

    /// `+0x2C4` alone, which All_To_Hunt's Dominator arm reads (`0x0050144B`).
    pub fn permanent(&self) -> bool {
        self.permanent
    }

    /// Phobos `TechnoExt::BeControlledThreatFrame`: the frame through which
    /// the victim's original side ignores it as an automatic target.
    pub fn controlled_threat_frame(&self) -> i32 {
        self.controlled_threat_frame
    }

    pub fn house_controller(&self) -> Option<InternedId> {
        self.house_controller
    }

    /// Installed Ares KillDriver10045892 clears Techno+2CC explicitly;
    /// ordinary ChangeOwner deliberately preserves this separate controller.
    pub fn clear_house_controller(&mut self) {
        self.house_controller = None;
    }

    pub fn house_original_owner(&self) -> Option<InternedId> {
        self.house_original_owner
    }

    /// The shared ChangeOwner7017A0 write, after Added_To_Game and before
    /// the mission tail. +2CC is deliberately preserved.
    pub fn clear_house_original_owner_on_owner_change(&mut self) {
        self.house_original_owner = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_for_test(controller: u64) -> Self {
        Self {
            controller: Some(controller),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_house_for_test(controller: InternedId, original: InternedId) -> Self {
        Self {
            house_controller: Some(controller),
            house_original_owner: Some(original),
            ..Self::default()
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl MindControlLink {
    pub fn set_controller_for_test(&mut self, controller: Option<u64>) {
        self.controller = controller;
    }
}

impl crate::util::sparse::SparseDefault for MindControlLink {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<MindControlLink> =
            std::sync::LazyLock::new(<MindControlLink>::default);
        &DEFAULT
    }
}

/// The manager constructor's overload check countdown (`+0x4C = 30`).
pub const OVERLOAD_FIRST_CHECK_FRAMES: i32 = 30;

/// One `ControlNode` (`operator new(0x14)`): the victim and the house it had
/// before the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ControlNode {
    /// `+0x0` the controlled Techno.
    victim: u64,
    /// `+0x4` its house before the capture; FreeUnit restores it.
    original_owner: InternedId,
    /// Node+8/+10: capture471E3A..471E57 starts the Rules+310 countdown.
    line_timer: crate::sim::timer::CdTimer,
}

impl ControlNode {
    /// A capture's node: `victim`, its house before the capture and the
    /// control line's countdown.
    pub fn new(
        victim: u64,
        original_owner: InternedId,
        line_timer: crate::sim::timer::CdTimer,
    ) -> Self {
        Self {
            victim,
            original_owner,
            line_timer,
        }
    }

    /// `+0x0` the controlled Techno.
    pub fn victim(&self) -> u64 {
        self.victim
    }

    /// `+0x4` its house before the capture.
    pub fn original_owner(&self) -> InternedId {
        self.original_owner
    }

    /// Node+8/+10: the control line's countdown.
    pub fn line_timer(&self) -> crate::sim::timer::CdTimer {
        self.line_timer
    }
}

/// Retained `CaptureManagerClass` fields; the owner (`+0x48`) is the entity
/// storing this value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaptureManagerState {
    /// `+0x3C` weapon 0's signed `Damage=`: the link limit.
    max_control: i32,
    /// `+0x40` `InfiniteMindControl=`: no capacity gate; only such a manager
    /// overloads.
    infinite: bool,
    /// `+0x24` the ControlNode vector, in native order.
    nodes: Vec<ControlNode>,
    /// `+0x41` the overload voice played this overload episode.
    overload_sound_played: bool,
    /// `+0x4C` frames until the next overload check.
    overload_countdown: i32,
    /// `+0x44` positive countdown selecting the active overload pip.
    /// Constructors `0x00471832` / `0x004718EA` initialize it to zero.
    /// This is distinct from TechnoClass's hull-flash countdown.
    overload_pip_countdown: i32,
}

impl CaptureManagerState {
    /// `overload_pip_countdown`.
    pub fn overload_pip_countdown(&self) -> i32 {
        self.overload_pip_countdown
    }

    /// `overload_sound_played`.
    pub fn overload_sound_played(&self) -> bool {
        self.overload_sound_played
    }

    /// `overload_countdown`.
    pub fn overload_countdown(&self) -> i32 {
        self.overload_countdown
    }

    /// `infinite`.
    pub fn infinite(&self) -> bool {
        self.infinite
    }

    /// `nodes`.
    pub fn nodes(&self) -> &Vec<ControlNode> {
        &self.nodes
    }

    /// A capture adds its node (`0x00471E3A`).
    pub fn enlist(&mut self, node: ControlNode) {
        self.nodes.push(node);
    }

    /// The node at `index` leaves, if it still controls `victim`.
    pub fn release_node_of(&mut self, index: usize, victim: u64) {
        if self
            .nodes
            .get(index)
            .is_some_and(|node| node.victim == victim)
        {
            self.nodes.remove(index);
        }
    }

    /// The node at `index` leaves, if there is one.
    pub fn release_node_at(&mut self, index: usize) {
        if index < self.nodes.len() {
            self.nodes.remove(index);
        }
    }

    /// The overload voice played this episode.
    pub fn play_overload_voice(&mut self) {
        self.overload_sound_played = true;
    }

    /// `CaptureManagerClass::Update @ 0x00471A50`'s overload check over the
    /// effective `OverloadCount=`, `OverloadFrames=` and `OverloadDamage=`
    /// tables: the countdowns step, and a due check answers the hit's damage,
    /// whether the voice already played and the table row. With
    /// `phobos_semantics` (the `CaptureManagerClass_Overload_AI` hook), the
    /// full `OverloadCount` loop yields the raw row used by the rock check and
    /// `FixIdx` clamps a missing Damage/Frames row to the last element; stock
    /// keeps the native first-crossing scan and zero for a missing row.
    pub fn overload_tick(
        &mut self,
        counts: &[i32],
        damages: &[i32],
        frames: &[i32],
        effective_count: Option<i32>,
        phobos_semantics: bool,
    ) -> Option<(i32, bool, usize)> {
        // `0x00471A64..0x00471A6C`: this precedes the overload-check
        // countdown's early return, so the pip also expires on quiet visits.
        if self.overload_pip_countdown > 0 {
            self.overload_pip_countdown -= 1;
        }
        if self.overload_countdown > 0 {
            self.overload_countdown -= 1;
            return None;
        }
        // `0x00471A82..0x00471AB1` reads `OverloadCount[0]` unguarded; stock
        // authors the table. Phobos' `OverloadCount.empty()` returns before
        // writing a countdown.
        counts.first()?;
        let count = effective_count.unwrap_or_else(|| self.count());
        let index = if phobos_semantics {
            let mut index = 0;
            for (row, &threshold) in counts.iter().enumerate() {
                if count > threshold {
                    index = row + 1;
                }
            }
            index
        } else {
            let mut index = 0;
            if count > counts[0] {
                while index + 1 < counts.len() {
                    index += 1;
                    if count <= counts[index] {
                        break;
                    }
                }
            }
            index
        };
        let row_value = |values: &[i32]| {
            let row = if phobos_semantics {
                index.min(values.len().saturating_sub(1))
            } else {
                index
            };
            values.get(row).copied().unwrap_or(0)
        };
        self.overload_countdown = row_value(frames);
        let damage = row_value(damages);
        if damage <= 0 {
            // `0x00471C83`: leaving overload re-arms the voice.
            self.overload_sound_played = false;
            return None;
        }
        // `0x00471ADF`: store ten before ReceiveDamage, including a fatal
        // receiver. Non-damaging rows leave the earlier decrement intact.
        self.overload_pip_countdown = 10;
        Some((damage, self.overload_sound_played, index))
    }

    /// CaptureManagerClass::Load 0x47282E..0x472841 restores the two node
    /// references and starts a zero-length line timer at the load frame.
    pub fn restart_timers_after_load(&mut self, frame: i32) {
        for node in &mut self.nodes {
            node.line_timer.start(frame, 0);
        }
    }

    pub fn constructed(max_control: i32, infinite: bool) -> Self {
        Self {
            max_control,
            infinite,
            nodes: Vec::new(),
            overload_sound_played: false,
            overload_countdown: OVERLOAD_FIRST_CHECK_FRAMES,
            overload_pip_countdown: 0,
        }
    }

    /// Phobos `FootExt::UpdateTypeData`: after a converted type keeps its
    /// manager, the new weapon's `Damage=` and `InfiniteMindControl=` become
    /// the manager's control limit. Excess nodes are released by the caller
    /// first so node order and decide-unit-fate callbacks keep native order.
    pub fn reconfigure_control_limit(&mut self, max_control: i32, infinite: bool) {
        self.max_control = max_control;
        self.infinite = infinite;
    }

    /// `IsFull @ 0x004722A0`: a finite manager at its limit. Gates
    /// `ShouldRetaliate` (`0x0070882F`) and `CanAcquireTarget` (`0x00709230`).
    /// Phobos replaces the native count with `GetControlledCount`: the sum of
    /// `MindControlSize=` when `MindControl.IgnoreSize=` is false.
    pub fn is_full(&self, effective_count: i32) -> bool {
        !self.infinite && effective_count >= self.max_control
    }

    /// `HasAny @ 0x004722C0`.
    pub fn has_any(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// The raw `ControlNodes` count. Phobos' `GetControlledCount` (`0x004722D0`)
    /// replacement lives in `Simulation::capture_effective_count`, which
    /// sums `MindControlSize=` when `MindControl.IgnoreSize=` is false.
    pub fn count(&self) -> i32 {
        i32::try_from(self.nodes.len()).unwrap_or(i32::MAX)
    }

    /// `+0x3C MaxControlNodes`, the native display maximum.
    pub fn max_control(&self) -> i32 {
        self.max_control
    }

    /// `IsOverloading @ 0x004726C0`: no extra pip unless an infinite
    /// manager exceeds its retained capacity. The returned bool is the
    /// native out-parameter (`+0x44 > 0`), which selects the active frame.
    /// The base strip's maximum comes from the current type's weapon;
    /// this method owns only the manager's overload decision. Phobos'
    /// `GetControlledCount` replacement supplies `effective_count`.
    pub fn overload_pip_state(&self, effective_count: i32) -> Option<bool> {
        (self.infinite && effective_count > self.max_control)
            .then_some(self.overload_pip_countdown > 0)
    }

    /// Phobos `GetControlledTotalSize`: the sum of the live nodes'
    /// `MindControlSize=`. A missing victim contributes 0, like a null node.
    pub fn controlled_total_size(&self, mut size_of: impl FnMut(u64) -> i32) -> i32 {
        self.nodes.iter().fold(0_i32, |total, node| {
            total.wrapping_add(size_of(node.victim))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn victims_for_test(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.victims()
    }

    /// The controlled objects, in node order.
    pub fn victims(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.nodes.iter().map(|node| node.victim)
    }

    /// `GetOriginalOwner @ 0x004722F0`: reverse node scan, `None` (native
    /// null) without a node. Read through `TechnoClass 0x0070F820` by the
    /// HouseClass defeat blow-up (`house_defeat`); FreeUnit reads its node
    /// directly.
    pub fn original_owner(&self, victim: u64) -> Option<InternedId> {
        self.nodes
            .iter()
            .rev()
            .find(|node| node.victim == victim)
            .map(|node| node.original_owner)
    }

    /// The rewrite half of `SetOriginalOwnerToCivilian @ 0x00472330`: every
    /// node controlling `victim` (reverse scan, all matches) now returns it
    /// to `house`. The caller found the Civilian-side house.
    pub fn set_original_owner(&mut self, victim: u64, house: InternedId) {
        for node in self.nodes.iter_mut().rev() {
            if node.victim == victim {
                node.original_owner = house;
            }
        }
    }

    /// Phobos `TransferMindControlOnDeploy` (`Hooks.DeploysInto.cpp:21..100`)
    /// moves the controller's link from the deploying Techno to the object it
    /// becomes. Keep the node's position, original owner and line timer: the
    /// deploy replacement is one continuous control, not a fresh capture.
    /// `saved` restores a node that Limbo's pointer-expiry sweep already
    /// dropped before the new object existed.
    pub fn retarget_victim(
        &mut self,
        from: u64,
        to: u64,
        saved: Option<(InternedId, crate::sim::timer::CdTimer)>,
    ) -> bool {
        let mut found = false;
        for node in self.nodes.iter_mut() {
            if node.victim == from {
                node.victim = to;
                found = true;
            }
        }
        if !found && let Some((original_owner, line_timer)) = saved {
            self.nodes.push(ControlNode {
                victim: to,
                original_owner,
                line_timer,
            });
            found = true;
        }
        found
    }

    /// The node `victim` holds, for a conversion that crosses Limbo.
    pub fn victim_node(&self, victim: u64) -> Option<(InternedId, crate::sim::timer::CdTimer)> {
        self.nodes
            .iter()
            .find(|node| node.victim == victim)
            .map(|node| (node.original_owner, node.line_timer))
    }

    /// `RemoveNode @ 0x00471F90`, the pointer-expiry listener: a dead
    /// victim's node goes silently. It compares the [`Self::victims`], which
    /// the pointer-expiry index reaches the owner by.
    pub fn pointer_expired(&mut self, stable_id: u64) {
        self.nodes.retain(|node| node.victim != stable_id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_victims_for_test(max_control: i32, infinite: bool, victims: &[u64]) -> Self {
        crate::sim::authority_tokens::NameNote::fixture();
        let mut state = Self::constructed(max_control, infinite);
        state.nodes = victims
            .iter()
            .map(|&victim| ControlNode {
                victim,
                original_owner: InternedId::default(),
                line_timer: Default::default(),
            })
            .collect();
        state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reverse_nodes_for_test(&mut self) {
        self.nodes.reverse();
    }

    /// A manager holding these `(victim, original owner)` nodes in order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_nodes_for_test(nodes: &[(u64, InternedId)]) -> Self {
        crate::sim::authority_tokens::NameNote::fixture();
        let mut state = Self::constructed(3, false);
        state.nodes = nodes
            .iter()
            .map(|&(victim, original_owner)| ControlNode {
                victim,
                original_owner,
                line_timer: Default::default(),
            })
            .collect();
        state
    }
}

#[cfg(any(test, feature = "test-support"))]
impl CaptureManagerState {
    /// Install a fixture's nodes.
    pub fn set_nodes_for_test(&mut self, nodes: Vec<ControlNode>) {
        self.nodes = nodes;
    }

    /// Install a fixture's overload countdown.
    pub fn set_overload_countdown_for_test(&mut self, countdown: i32) {
        self.overload_countdown = countdown;
    }

    /// Install a fixture's overload pip countdown.
    pub fn set_overload_pip_countdown_for_test(&mut self, countdown: i32) {
        self.overload_pip_countdown = countdown;
    }

    /// Install a fixture's voice latch.
    pub fn set_overload_sound_played_for_test(&mut self, played: bool) {
        self.overload_sound_played = played;
    }
}
