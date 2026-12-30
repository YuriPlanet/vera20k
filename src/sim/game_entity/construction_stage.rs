//! Entity-local access to the one native building body, StageClass and ready
//! byte. World scheduling/effects use these owner APIs without writable views.

use super::GameEntity;
use crate::sim::building_construction::{BuildingBodyMode, BuildingDown, PackUpFrame};
use crate::sim::game_options::GameOptions;
use crate::sim::mission::{MissionCom, MissionType};
use crate::sim::stage::StageClass;

impl GameEntity {
    pub fn bind_building_construction_control(&mut self, control: [i32; 3]) {
        self.building
            .building_body
            .as_mut()
            .expect("building body requires Structure")
            .bind_control(control);
    }
    /// Ares: the type's sale frame rate, bound beside its control.
    pub fn bind_building_sell_rate(&mut self, rate: i32) {
        self.building
            .building_body
            .as_mut()
            .expect("building body requires Structure")
            .bind_sell_rate(rate);
    }
    /// Construction is the effective mission, including a queued entry.
    pub fn building_up(&self, mission: MissionCom) -> bool {
        self.category.is_structure() && mission.is_construction()
    }
    /// Selling is the effective mission, including a queued entry.
    pub fn building_down(&self, mission: MissionCom) -> bool {
        self.category.is_structure() && mission.is_selling()
    }
    pub fn install_building_down(&mut self, route: BuildingDown) {
        self.building.building_sale = Some(route);
    }
    pub fn sale_is_undeploy_order(&self, mission: MissionCom) -> bool {
        self.building_down(mission)
            && self
                .building
                .building_sale
                .is_some_and(BuildingDown::undeploy_order)
    }
    pub fn sale_admitted_delegated_redeploy(&self, mission: MissionCom) -> bool {
        self.building_down(mission)
            && self
                .building
                .building_sale
                .and_then(BuildingDown::delegated_owner)
                == Some(self.owner())
    }
    /// `BuildingClass::Mission_Selling @ 0x00449C30`'s stage visit: its `+0x6DD`
    /// read (`0x00449C99`) and stage 0's clear (`0x0044AB61`).
    pub fn advance_building_down(&mut self, status: &mut u32) -> PackUpFrame {
        let ready = self.building_ready_latch() != 0;
        let has_upgrades = self.building_upgrades().count() != 0;
        let visit = self
            .building
            .building_sale
            .unwrap_or_else(|| BuildingDown::commenced(0, false))
            .visit(status, ready, has_upgrades);
        if visit == PackUpFrame::StageZero && !has_upgrades {
            self.mission_leaf.set_building_ready_latch(0);
        }
        visit
    }
    /// `Mission_Selling`'s stage-1 tail (`0x0044A8A2..0x0044A8B5`): status 2,
    /// `Begin_Mode(0)` (`0x00447780`), then `+0x6DD = 0`.
    pub fn begin_building_pack_up_stage_two(
        &mut self,
        stage: &mut StageClass,
        mission: MissionCom,
        status: &mut u32,
        now: i32,
    ) {
        *status = 2;
        self.begin_building_body(stage, mission, BuildingBodyMode::Construction, now);
        self.mission_leaf.set_building_ready_latch(0);
    }
    pub fn begin_building_body(
        &mut self,
        stage: &mut StageClass,
        mission: MissionCom,
        mode: BuildingBodyMode,
        now: i32,
    ) {
        let selling = mission.current().known() == Some(MissionType::Selling);
        self.building
            .building_body
            .as_mut()
            .expect("building body requires Structure")
            .begin(mode, stage, now, selling);
    }
    pub fn initialize_building_idle_body(&mut self, stage: &mut StageClass, now: i32) {
        self.building
            .building_body
            .as_mut()
            .expect("building body requires Structure")
            .initialize_idle(stage, now);
    }
    /// Building body animation stage step and ready-latch admission.
    pub fn advance_building_body(
        &mut self,
        stage: &mut StageClass,
        mission: MissionCom,
        now: i32,
        archive_less_sale_length: Option<i32>,
        has_turret: bool,
        options: &GameOptions,
    ) {
        let ready_allowed = self.building_ready_allowed(mission, has_turret);
        if self.building.building_body.as_ref().is_some_and(|body| {
            body.update(stage, now, archive_less_sale_length, ready_allowed, options)
        }) {
            self.mission_leaf.set_building_ready_latch(1);
        }
    }
    /// Whether [`Self::advance_building_body`] writes at `now`: the stage
    /// steps or clears its changed byte, or an unstepped body answers ready
    /// while the ready latch is still clear.
    pub fn building_body_advances(
        &self,
        stage: StageClass,
        mission: MissionCom,
        now: i32,
        has_turret: bool,
    ) -> bool {
        self.building.building_body.as_ref().is_some_and(|body| {
            stage.advances(now)
                || (self.building_ready_latch() != 1
                    && self.building_ready_allowed(mission, has_turret)
                    && body.ready_unstepped(&stage))
        })
    }
    /// Ready gate: no turret, or effective Construction/Selling.
    fn building_ready_allowed(&self, mission: MissionCom, has_turret: bool) -> bool {
        !has_turret || mission.is_constructing_or_selling()
    }
    /// Whether a body mode is queued, which
    /// [`Self::apply_queued_building_body`] applies or clears.
    pub fn building_body_queued(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.is_queued())
    }
    /// Drop a queued body mode, so the current one plays on.
    pub fn cancel_queued_building_body(&mut self) {
        if let Some(body) = self.building.building_body.as_mut() {
            body.cancel_queued();
        }
    }
    pub fn apply_queued_building_body(
        &mut self,
        stage: &mut StageClass,
        mission: MissionCom,
        now: i32,
        options: &GameOptions,
        keeps_rate: bool,
    ) {
        // `RuleSet::queued_building_modes_keep_their_rate`
        let selling = !keeps_rate && mission.current().known() == Some(MissionType::Selling);
        if let Some(body) = self.building.building_body.as_mut() {
            body.apply_queued(stage, now, options, selling);
        }
    }
    pub fn building_body_state(&self) -> Option<i32> {
        self.building
            .building_body
            .as_ref()
            .map(|body| body.state())
    }
    pub fn queued_building_body_state(&self) -> Option<i32> {
        self.building
            .building_body
            .as_ref()
            .map(|body| body.queued())
    }
    pub fn building_ready_latch(&self) -> u8 {
        self.mission_leaf
            .as_building()
            .map_or(0, |leaf| leaf.ready_latch())
    }
    pub fn building_construction_control(&self) -> [i32; 3] {
        self.built_construction_control()
            .expect("building control requires Structure")
    }

    /// [`Self::building_construction_control`], `None` for an object with no
    /// building body.
    pub fn built_construction_control(&self) -> Option<[i32; 3]> {
        self.building
            .building_body
            .as_ref()
            .map(|body| body.construction_control())
    }
    pub fn hash_building_body<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        self.building.building_body.hash(hasher);
        self.building.building_sale.hash(hasher);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_pack_up_for_test(&mut self, mission: &mut MissionCom) {
        self.mission_leaf.set_building_ready_latch(1);
        mission.set_handler_state(2);
    }
}
