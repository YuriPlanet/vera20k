//! Fixture construction and direct setup used only by tests and test tools.

use super::*;

impl GameEntity {
    /// Explicit zero-word constructor returning both cold entity and initial
    /// hot SoA row (for tests that need a non-zero initial facing).
    pub fn new_at_frame_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        Self::construct(ActorInit {
            identity: crate::sim::world::world_spawn_state::SpawnIdentity::for_test(stable_id),
            cell: (rx, ry),
            z,
            facing,
            owner,
            type_ref,
            category,
            health,
            veterancy,
            vision_range,
            is_voxel,
            frame: construction_frame,
        })
    }

    /// Explicit frame-zero constructor for tests that do not exercise
    /// construction-time Mission timer anchoring. Returns `(GameEntity, HotRow)`
    /// so custom health and facing are preserved in the dense SoA columns.
    pub fn new_at_frame_zero_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> (Self, crate::sim::entity_store::HotRow) {
        Self::new_at_frame_for_test(
            stable_id,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            0,
        )
    }

    /// Create a minimal test entity with the given owner and type_ref strings.
    /// Uses a shared test interner via `test_intern()` for consistent IDs.
    pub fn test_default(stable_id: u64, type_ref: &str, owner: &str, rx: u16, ry: u16) -> Self {
        Self::test_default_of_category(stable_id, type_ref, owner, rx, ry, EntityCategory::Unit)
    }

    /// Construct the requested class before its private class state is installed.
    /// Tests must not turn a Unit into a Building by changing only `category`.
    pub fn test_default_of_category(
        stable_id: u64,
        type_ref: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        category: EntityCategory,
    ) -> Self {
        Self::new_at_frame_zero_for_test(
            stable_id,
            rx,
            ry,
            0, // z = ground level
            0, // facing = north
            crate::sim::intern::test_intern(owner),
            Health::new(100),
            crate::sim::intern::test_intern(type_ref),
            category,
            0, // veterancy = rookie
            5, // vision_range = 5 cells
            true,
        )
        .0
    }

    /// Install a parked Phobos shield snapshot fixture.
    pub fn set_saved_shield_for_test(&mut self, type_name: &str, hp: i32, strength: i32) {
        self.seldom.saved_shield = Some(Box::new(crate::sim::shield_state::ShieldState::new(
            type_name.to_owned(),
            hp,
            strength,
        )));
    }

    pub fn saved_shield_for_test(&self) -> Option<&crate::sim::shield_state::ShieldState> {
        self.seldom.saved_shield.as_deref()
    }

    pub fn tracking_facts_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::house_tracking_state::TrackingFacts {
        &mut self.seldom.tracking_facts
    }

    pub fn disguise_mut_for_test(&mut self) -> &mut DisguiseRuntime {
        self.disguise_mut(0)
    }

    pub fn existing_disguise_for_test(&mut self) -> &mut DisguiseRuntime {
        self.existing_disguise_mut().expect("constructed disguise")
    }

    pub fn install_ammo_for_test(&mut self, ammo: Option<TechnoAmmo>) {
        let _ = self.note_names();
        self.seldom.ammo = ammo;
    }

    pub fn chrono_warp_delay_for_test(&self) -> i32 {
        self.chrono_warp_delay()
    }

    /// A fixture's delay.
    pub fn set_chrono_warp_delay(&mut self, frames: i32) {
        self.seldom.chrono_warp_delay.store(frames);
    }

    pub fn door_timer_fields(&self) -> (i32, i32, i32) {
        self.door.timer_fields()
    }

    pub fn advance_door_for_test(&mut self, frame: u32) {
        self.advance_door(frame)
    }

    /// A fixture's pending entry.
    pub fn set_pending_entry(&mut self, target: Option<u64>) {
        match target {
            Some(building) => {
                let note = self.note_names();
                self.install_pending_entry(building, note);
            }
            None => self.clear_pending_entry(),
        }
    }

    /// The frame this entity was constructed at, used by [`EntityStore::insert`]
    /// when seeding default SoA hot columns for fixture-constructed entities.
    pub fn construction_frame_hint(&self) -> u32 {
        self.seldom.radar_combat_flash.start_frame().max(0) as u32
    }

    pub fn set_building_upgrades_for_test(&mut self, count: i8, types: [Option<InternedId>; 3]) {
        self.building.building_upgrades =
            crate::sim::building_upgrades_state::BuildingUpgrades::fixture(count, types);
    }

    /// A fixture's spot: held, or released for `None`.
    pub fn set_sub_cell_for_test(&mut self, sub_cell: Option<u8>) {
        match sub_cell {
            Some(spot) => self.seldom.sub_cell.hold(spot),
            None => self.seldom.sub_cell.release(),
        }
    }

    pub fn warhead_anim_interval_allows_for_test(&mut self, interval: i32) -> bool {
        self.warhead_anim_interval_allows(interval)
    }

    pub fn warhead_anim_interval_remaining_for_test(&self) -> i32 {
        self.seldom.wh_anim_remaining_creation_interval.remaining()
    }

    /// Install a complete constructor or saved role supplied by a fixture.
    pub fn set_passenger_role_for_test(&mut self, role: PassengerRole) {
        let _ = self.note_names();
        *self.attachments_mut().passenger_role = role;
    }

    pub fn passenger_role_mut_for_test(&mut self) -> &mut PassengerRole {
        let _ = self.note_names();
        &mut self.attachments_mut().passenger_role
    }

    /// Fixtures install an old-layout bomb into the compatibility map the
    /// historical writer emits; the live world never calls this.
    pub fn seed_legacy_bomb_for_test(&self, bomb: crate::sim::bomb_state::Bomb) {
        legacy_bomb_wire::seed(self.stable_id, bomb);
    }

    /// Fixtures install an old-layout slave manager into the same compatibility
    /// map; the historical writer and the converter read it back.
    pub fn seed_legacy_slave_for_test(
        &self,
        manager: crate::sim::slave_manager_state::SlaveManager,
    ) {
        legacy_slave_wire::seed(self.stable_id, manager);
    }

    /// Fixtures install an old-layout miner into the compatibility map the
    /// historical writer emits; the live world never calls this.
    pub fn seed_legacy_miner_for_test(&self, miner: crate::sim::miner::miner_state::Miner) {
        legacy_miner_wire::seed(self.stable_id, miner);
    }

    pub fn set_capture_manager_for_test(
        &mut self,
        manager: Box<crate::sim::capture_manager_state::CaptureManagerState>,
    ) {
        self.install_capture_manager(manager);
    }

    /// Fixtures install an old-layout spawn manager into the same compatibility
    /// map; the historical writer and the converter read it back.
    pub fn seed_legacy_spawn_for_test(
        &self,
        manager: crate::sim::spawn_manager_state::SpawnManagerState,
    ) {
        legacy_spawn_wire::seed(self.stable_id, manager);
    }

    pub fn take_cloak_for_test(&mut self) -> Option<Box<CloakRuntime>> {
        let _ = self.note_names();
        self.attachments.as_mut()?.cloak.take()
    }

    pub fn set_cloak_for_test(&mut self, cloak: Option<Box<CloakRuntime>>) {
        self.install_cloak(cloak);
    }

    pub fn cloak_mut_for_test(&mut self) -> Option<&mut CloakRuntime> {
        let _ = self.note_names();
        self.attachments.as_mut()?.cloak.as_deref_mut()
    }

    pub fn cloak_or_insert_for_test(&mut self, current_frame: i32) -> &mut CloakRuntime {
        let _ = self.note_names();
        self.attachments_mut()
            .cloak
            .get_or_insert_with(|| Box::new(CloakRuntime::new(current_frame)))
    }

    /// Install a fixture's model kind.
    pub fn set_is_voxel_for_test(&mut self, is_voxel: bool) {
        self.is_voxel = is_voxel;
    }

    /// Install a fixture's barrel elevation.
    pub fn set_barrel_elevation_for_test(&mut self, facing: crate::sim::movement::FacingClass) {
        self.seldom.barrel_elevation = facing;
    }

    pub fn is_useless_for_test(&self) -> bool {
        self.is_useless()
    }

    /// Put a fixture into a fall where it is, with a FallRate of 0.
    pub fn set_falling_down_for_test(&mut self, falling: bool) {
        self.fall_mut().set_falling_for_test(falling);
    }

    pub fn set_fall_rate_for_test(&mut self, rate: i32) {
        self.fall_mut().set_rate_for_test(rate);
    }

    pub fn set_tether_for_test(&mut self, partner: Option<u64>) {
        self.seldom.tether.set_for_test(partner);
    }

    pub fn set_slave_for_test(&mut self, link: crate::sim::slave_manager_state::SlaveLink) {
        self.seldom.slave.set_link_for_test(link);
    }

    pub fn native_crush_immunity_for_test(&self) -> u8 {
        self.native_crush_immunity()
    }

    /// A fixture infantryman's raw crush-immunity byte.
    pub fn set_infantry_deploy_crush_immunity(&mut self, raw: u8) {
        assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.native_crush_immunity = crate::sim::deploy_state::CrushImmunity::from_raw(raw);
    }

    /// The building's construction body for tests.
    pub fn building_body_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::building_construction::BuildingBody> {
        self.building.building_body.as_mut()
    }

    pub fn set_object_group_for_test(&mut self, group: i32) {
        self.assign_object_group(group);
    }

    pub fn set_stable_id_for_test(&mut self, stable_id: u64) {
        self.stable_id = stable_id;
    }

    /// Supply the building crew producer's retained marker in a UI fixture.
    pub fn mark_nominal_survivor_for_test(&mut self) {
        self.mark_nominal_survivor();
    }

    pub fn set_native_unique_id_for_test(&mut self, native_unique_id: i32) {
        self.seldom.native_unique_id = native_unique_id;
    }

    pub fn set_techno_ctor_random_word_for_test(&mut self, word: u16) {
        self.seldom.techno_ctor_random_word = word;
    }

    /// Before insertion only: supply the constructor and current House
    /// together. A stored entity changes only its current owner through
    /// [`EntityStore::change_owner`](crate::sim::entity_store::EntityStore::change_owner),
    /// which keeps the store's owner column.
    pub fn set_owner_for_test(&mut self, owner: InternedId) {
        self.owner = owner;
        self.seldom.initial_owner = owner;
    }

    pub fn set_type_ref_for_test(&mut self, type_ref: InternedId) {
        self.type_ref = type_ref;
    }

    /// Changes only the class tag. A fixture that needs another class's
    /// private state (a Building's body, an Infantry's runtime) constructs it
    /// with [`Self::test_default_of_category`] instead.
    pub fn set_category_for_test(&mut self, category: EntityCategory) {
        self.category = category;
    }

    /// The infantry state (fear, prone) a fixture reads.
    pub fn infantry_for_test(&self) -> Option<crate::sim::infantry_state::InfantryRuntime> {
        self.infantry
    }

    /// The infantry state a fixture stages.
    pub fn infantry_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::infantry_state::InfantryRuntime> {
        self.infantry.as_mut()
    }

    /// The scenario line's two recruitment bytes, as the authored object's
    /// construction stores them.
    pub fn author_recruitable_for_test(&mut self, recruitable_a: bool, recruitable_b: bool) {
        self.seldom
            .base_defense_response
            .author_recruitable(recruitable_a, recruitable_b)
    }

    /// The spotlight this carrier keeps, if any.
    pub fn building_light_for_test(&self) -> Option<u64> {
        self.building.building_light.light()
    }

    /// [`Self::firepower_multiplier`] for a fixture's assertion.
    pub fn firepower_multiplier_for_test(&self) -> crate::util::native_x87::NativeF64Bits {
        self.firepower_multiplier()
    }

    pub fn weapon_burst_for_test(&self) -> crate::sim::combat::burst::WeaponBurst {
        self.seldom.weapon_burst
    }

    pub fn set_weapon_burst_for_test(&mut self, burst: crate::sim::combat::burst::WeaponBurst) {
        self.seldom.weapon_burst = burst;
    }

    pub fn tesla_charger_for_test(&self) -> crate::sim::tesla_charging_state::TeslaCharger {
        self.seldom.tesla_charger
    }

    /// The House credited with killing this object.
    pub fn killer_for_test(&self) -> Option<crate::sim::intern::InternedId> {
        self.seldom.kill_record.killer()
    }

    pub fn should_enter_occupiable_for_test(&self) -> bool {
        self.seldom.building_entry.should_enter_occupiable()
    }

    pub fn base_defense_cooldown_for_test(&self) -> crate::sim::timer::CdTimer {
        self.seldom.base_defense_response.cooldown()
    }

    pub fn set_base_defense_recruitable_for_test(&mut self, a: bool, b: bool) {
        self.seldom
            .base_defense_response
            .set_recruitable_a_for_test(a);
        self.seldom
            .base_defense_response
            .set_recruitable_b_for_test(b);
    }

    pub fn set_base_defense_cooldown_for_test(&mut self, cooldown: crate::sim::timer::CdTimer) {
        self.seldom
            .base_defense_response
            .set_cooldown_for_test(cooldown);
    }

    pub fn set_crushable_for_test(&mut self, crushable: bool) {
        self.seldom
            .crushable_facts
            .set_crushable_for_test(crushable);
    }

    /// The flight attitude's approach toward `angle` (`Fly4CE2E5`).
    pub fn approach_flight_attitude_for_test(
        &mut self,
        distance: i32,
        slowdown: i32,
        angle: crate::util::fixed_math::SimFixed,
    ) {
        self.flight_attitude_mut()
            .approach(distance, slowdown, angle);
    }

    pub fn install_infantry_for_test(
        &mut self,
        infantry: Option<crate::sim::infantry_state::InfantryRuntime>,
    ) {
        self.infantry = infantry;
    }
}

impl Seldom {
    pub fn drop_credit_for_test(&self) -> &crate::sim::locomotor_lift_state::DropCredit {
        &self.drop_credit
    }

    pub fn drop_credit_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::locomotor_lift_state::DropCredit {
        &mut self.drop_credit
    }

    pub fn sight_refresh_timers_for_test(
        &self,
    ) -> &crate::sim::vision::shroud_knowledge_state::SightRefreshTimers {
        &self.sight_refresh_timers
    }

    pub fn sight_refresh_timers_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::vision::shroud_knowledge_state::SightRefreshTimers {
        &mut self.sight_refresh_timers
    }

    pub fn ai_sell_repair_for_test(&self) -> &crate::sim::production::AiSellRepair {
        &self.ai_sell_repair
    }

    pub fn weapon_burst_for_test(&self) -> &crate::sim::combat::burst::WeaponBurst {
        &self.weapon_burst
    }

    pub fn weapon_burst_mut_for_test(&mut self) -> &mut crate::sim::combat::burst::WeaponBurst {
        &mut self.weapon_burst
    }

    pub fn sight_for_test(&self) -> &crate::sim::vision::shroud_knowledge_state::SightFacts {
        &self.sight
    }

    pub fn sight_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::vision::shroud_knowledge_state::SightFacts {
        &mut self.sight
    }
}

impl BuildingPart {
    pub fn pending_c4_detonation_for_test(&self) -> crate::sim::c4_plant_state::C4Detonation {
        self.pending_c4_detonation
    }

    pub fn building_powered_center_for_test(
        &self,
    ) -> crate::sim::powered_unit_state::PoweredCenter {
        self.building_powered_center
    }

    /// A closed gate, as a gate building's construction leaves it.
    pub fn install_gate_for_test(&mut self) {
        self.building_gate = Some(Default::default());
    }
}
