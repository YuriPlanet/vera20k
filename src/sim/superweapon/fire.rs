//! Firing a superweapon: `HouseClass::Fire_SW @ 0x004FAE50`, which the
//! SPECIAL_PLACE event (`EventClass::Execute 0x004C78D6`) calls for a
//! player's click and the computer's launchers call directly;
//! `SuperClass::ClickFire @ 0x006CB920`; the dispatch of
//! `SuperClass::Launch @ 0x006CC390`; and the computer houses' alert
//! (`HouseClass__Super_Defense_Alert @ 0x004FAF00`).
//!
//! Fire_SW clicks the Super, then hands it and the cell to every house in
//! reverse HouseClass::Array order, whether or not the click launched. The
//! Super index Fire_SW takes is the type's `[SuperWeaponTypes]` index, the
//! command's type.
//!
//! A `PostClick=` type (retail ChronoWarpSpecial) pairs with the Super at its
//! `PreDependent=` index: Fire_SW copies that Super's map cell before the
//! click (`0x004FAE7F..0x004FAE82`) and afterwards clears its charge
//! (`SuperClass::SetReadiness @ 0x006CB820`) and releases its anim
//! (`SuperClass::StopPreclickAnim @ 0x006CB830`), which restarts its
//! recharge. Every house holds one Super per `[SuperWeaponTypes]` entry from
//! its constructor (`0x004F620E..0x004F6290`); the scenario bootstrap owns
//! that construction. A click never constructs missing instance state.
//!
//! RESIDUALS:
//! - A `PostClick=` type whose `PreDependent=` is unset or past the list
//!   (constructor -1) reads outside the Supers vector natively; VERA pairs
//!   nothing. Dormant in retail.
//! - Authored charge-drain uses the native state/timer branch. Fresh House
//!   construction clears FirestormActive+1FA; imported nonzero native House
//!   states have no represented producer. Installed stock types do not enable
//!   UseChargeDrain. Ordinary one-time consumption uses the retained instance.

#[cfg(all(test, tests_sim_superweapon))]
#[path = "fire_tests.rs"]
mod tests;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::ext_modules::raise_module_super_weapon_launched;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::superweapon::two_stage::next_paid_super_weapon_selection;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::{SimSoundEvent, Simulation};

impl Simulation {
    /// Ares SPECIAL_PLACE hook10038E90: UseAITargeting replaces the event
    /// cell with the shared automatic selector. Script producers still call
    /// Fire_SW directly and retain their explicit location.
    pub(crate) fn place_super_weapon(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        preferred_building: Option<u64>,
        cell: (u16, u16),
        overlays: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        // SPECIAL_PLACE follows the cameo's manual policy. Script Fire_SW
        // also supplies a "Manual" cell, but is not a player click.
        if rules.ares_form()
            && let Some(sw) = rules.super_weapon(self.interner.resolve(sw_type_id))
            && sw.kind == SuperWeaponKind::Battery
            && sw.money_amount != 0
            && super::ai_fire::manual_fire_disabled(rules, sw)
        {
            return false;
        }
        // The building chosen on the left support powers bar may be lost or
        // have fired by the time its launch runs (another launch inside the
        // command delay): the order runs as a stock SPECIAL_PLACE, which
        // launches the next charged shot. With none charged that is the stock
        // click on an uncharged Super, refusal and defense alerts included.
        let preferred_building = preferred_building.filter(|&bid| {
            super_instance(&mut self.super_weapons, owner, sw_type_id)
                .is_some_and(|instance| instance.is_building_ready(bid))
        });
        if rules.ares_form()
            && rules.super_weapon_uses_ai_targeting(self.interner.resolve(sw_type_id))
        {
            let launched = super::ai_fire::fire_extension_automatic(
                self,
                rules,
                owner,
                sw_type_id,
                preferred_building,
                overlays,
                effects,
                true,
            );
            if !launched {
                // Ares SPECIAL_PLACE10038ECA..10038EE0 prints CannotFire
                // after selector failure. The client owns the PlayerPtr gate.
                self.sound_events
                    .emit(SimSoundEvent::AresSuperWeaponRefused {
                        owner,
                        sw_type: sw_type_id,
                    });
            }
            return launched;
        }
        self.fire_super_weapon_selected(
            rules,
            owner,
            sw_type_id,
            preferred_building,
            cell,
            overlays,
            effects,
            super::SuperWeaponTargetSource::Manual,
            None,
        )
    }

    /// `HouseClass::Fire_SW @ 0x004FAE50` for `owner`'s Super of type
    /// `sw_type_id` at `cell`. Returns whether ClickFire called Launch or
    /// accepted a paid Battery stop. Native Fire_SW returns 1 either way.
    /// Manual commands and AI share this transaction; `automatic` selects
    /// the extension target requirements before any charge is consumed.
    pub fn fire_super_weapon(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        cell: (u16, u16),
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        automatic: bool,
    ) -> bool {
        self.fire_super_weapon_selected(
            rules,
            owner,
            sw_type_id,
            None,
            cell,
            overlay_registry,
            frame_effects,
            if automatic {
                super::SuperWeaponTargetSource::Automatic
            } else {
                super::SuperWeaponTargetSource::Manual
            },
            None,
        )
    }

    pub fn fire_super_weapon_selected(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        sw_type_id: InternedId,
        preferred_building: Option<u64>,
        cell: (u16, u16),
        overlay_registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
        target_source: super::SuperWeaponTargetSource,
        selection: Option<super::PaidSuperWeaponSelection>,
    ) -> bool {
        // Whether Ares plays in this game, read once: without it only the
        // stock Fire_SW statements below run, in the stock order.
        let ares = rules.ares_form();
        let automatic = target_source != super::SuperWeaponTargetSource::Manual;
        #[cfg(any(test, feature = "test-support"))]
        super::ai_fire::observe(super::ai_fire::AiFireEvent::Fire(sw_type_id, cell));
        let Some(sw) = rules.super_weapon(self.interner.resolve(sw_type_id)) else {
            return false;
        };
        let Some(inst) = super_instance(&mut self.super_weapons, owner, sw_type_id) else {
            return false;
        };
        if let Some(bid) = preferred_building
            && !inst.is_building_ready(bid)
        {
            return false;
        }
        // Without Ares, refuse extension identities before any paired-state,
        // charge, wallet, RNG or presentation writes, including manually
        // forged rule records.
        if !ares && (selection.is_some() || sw.kind.is_extension()) {
            return false;
        }
        // All Fire_SW producers can stop a drain without selecting a new
        // target, spending a shot or settling Money.Amount again.
        if ares && inst.draining_paid_battery(sw) {
            if selection.is_some()
                || !inst.can_stop_paid_battery(rules, sw)
                || !self.houses.contains_key(&owner)
            {
                return false;
            }
            // State 2 converts the timer and deactivates without Launch.
            click_fire(
                self,
                rules,
                owner,
                sw_type_id,
                None,
                sw,
                cell,
                overlay_registry,
                frame_effects,
                None,
                false,
            );
            return true;
        }
        // Burn a well-formed explicit source request's ID even if admission
        // later refuses (e.g. funds changed while queued). Otherwise an old
        // cancel/final for that refused request could match a future retry.
        // This is sequence metadata only: no wallet, charge or pair is touched.
        let requested_source = selection.filter(|_| ares && sw.pre_click && !sw.post_click);
        if let Some(request) = requested_source {
            let Some(next) = next_paid_super_weapon_selection(
                &self.interner,
                &self.super_weapons,
                rules,
                owner,
                sw_type_id,
            ) else {
                return false;
            };
            if request.source != next.source
                || request.destination != next.destination
                || request.sequence < next.sequence
            {
                return false;
            }
            super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained source")
                .paid_sequence = request.sequence;
        }
        // Optional extension preflight precedes paired-Super writes, effects,
        // defense alerts and charge consumption. Stock-only commands retain
        // their native behavior, including native refused-click side effects.
        let trainer_allowed = crate::sim::cheats::trainer_allows_superweapon(
            &self.session,
            &self.debug_tools,
            &self.houses,
            owner,
            sw_type_id,
        ) || (sw.post_click
            && super::paired_pre_click_source(
                &self.interner,
                &self.houses,
                &self.super_weapons,
                rules,
                owner,
                sw,
            )
            .is_some_and(|pre_id| {
                crate::sim::cheats::trainer_allows_superweapon(
                    &self.session,
                    &self.debug_tools,
                    &self.houses,
                    owner,
                    pre_id,
                )
            }));
        if (ares || cfg!(feature = "phobos"))
            && !trainer_allowed
            && !super::super_weapon_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.super_weapons,
                rules,
                owner,
                &sw.id,
            )
        {
            return false;
        }
        if ares
            && target_source != super::SuperWeaponTargetSource::SelectedAutomatic
            && super::targeting::check(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                sw,
                cell,
                automatic,
            )
            .is_err()
        {
            return false;
        }
        if ares
            && sw.kind == SuperWeaponKind::UnitDelivery
            && !super::unit_delivery::admits(
                self.playfield_bounds(),
                &self.interner,
                &self.houses,
                self.map.resolved_terrain.as_ref(),
                rules,
                owner,
                sw,
                cell,
            )
        {
            return false;
        }
        // Ares hook 4FAE72 (10034C90) pairs a handler's PostClick type with
        // the House's last Super instead of its PreDependent.
        let post_click_source = |sim: &Self| {
            if ares && sw.kind.has_ares_handler() {
                super::ares_post_click_source(&sim.houses, rules, owner)
            } else {
                super::pre_dependent(rules, sw)
            }
        };
        let paired = sw
            .post_click
            .then(|| post_click_source(self))
            .flatten()
            .and_then(|(name, pre)| Some((self.interner.get(name)?, pre)));
        // Losing the last provider cancels a pending destination. A map's
        // one-use grant is already off the sidebar after its first click,
        // but still owns exactly one destination.
        let mut one_time_warp = false;
        if rules.fixes_original_bugs()
            && sw.kind == SuperWeaponKind::ChronoWarp
            && let Some((source, pre)) = paired
            && pre.kind == SuperWeaponKind::ChronoSphere
            && let Some(sphere) = super_instance(&mut self.super_weapons, owner, source)
            && !sphere.is_active()
        {
            if !sphere.is_one_time() {
                return false;
            }
            one_time_warp = true;
        }
        // NPATCH (NPExt bug-fix changelog item 11, issue #2936): Fire_SW
        // 0x004FAE50 launches a PostClick= warp through ClickFire's PostClick
        // exemption (0x006CB933..0x006CB95F) even while its paired Sphere is
        // held, then clears that Sphere's readiness and restarts its countdown
        // (0x004FAEA6..0x004FAEC1) whatever ClickFire returned. The hold is
        // the Sphere's IsSuspended, which CanFire 0x006CC360 refuses and
        // Update_Owned_Supers 0x0050AF10 sets on an IsPowered Super for low
        // power or no online provider. Under NPatch a held Sphere refuses the
        // warp click before any write: no launch, pairing, timer or alert.
        if rules.refuses_warp_of_held_chronosphere()
            && let Some((pre_type, _)) = paired
            && super_instance(&mut self.super_weapons, owner, pre_type)
                .is_some_and(|pre| pre.is_suspended())
        {
            return false;
        }
        // The paid two-stage bindings are Ares': without it they hold their
        // neutral values and every test on them below falls through.
        let paid_source = if ares {
            super::two_stage::destination_for_source(&self.interner, rules, sw_type_id, sw)
        } else {
            None
        };
        let paid_final = paired.filter(|_| ares && super::paid_pair_source(rules, sw).is_some());
        if ares
            && paid_source.is_none()
            && paid_final.is_none()
            && !super::money::configuration_supported(sw)
        {
            return false;
        }
        // Without Ares `paid_final` is `None` and a `selection` was refused
        // above, so neither arm runs.
        if let Some((source, source_sw)) = paid_final {
            let Some(ticket) = selection else {
                return false;
            };
            if ticket.source != source
                || ticket.destination != sw_type_id
                || self.paid_super_weapon_selection(owner) != Some(ticket)
                || !source_sw.pre_click
                || source_sw.post_click
            {
                return false;
            }
            if !super::two_stage::source_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                source,
                source_sw,
            ) {
                Self::cancel_paid_super_weapon_selection(
                    &mut self.substrate,
                    &mut self.sound_events,
                    &mut self.super_weapons,
                    rules,
                    owner,
                    ticket,
                );
                return false;
            }
        } else if selection.is_some() && paid_source.is_none() {
            return false;
        }
        let source_ticket = if paid_source.is_some() {
            if !super::two_stage::source_available(
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &self.houses,
                &self.power_states,
                &self.super_weapons,
                rules,
                owner,
                sw_type_id,
                sw,
            ) {
                return false;
            }
            let ticket = requested_source.or_else(|| {
                next_paid_super_weapon_selection(
                    &self.interner,
                    &self.super_weapons,
                    rules,
                    owner,
                    sw_type_id,
                )
            });
            let Some(ticket) = ticket else {
                return false;
            };
            Some(ticket)
        } else {
            None
        };
        // PostClick takes SOURCE settings (Ares SWTypeExt::Launch), even when
        // the destination has a different fee or grant. No second wallet exists.
        let payment = paid_final.unwrap_or((sw_type_id, sw));
        let guarded = (ares || rules.phobos())
            && (paid_source.is_some() || paid_final.is_some() || sw.money_amount != 0);
        // Explicit extension only: all admission precedes paired-Super writes.
        // Stock zero-cost Fire_SW retains its native refused-click tail.
        if guarded
            && (!(if paid_source.is_some() || paid_final.is_some() {
                super::targeting::on_map(
                    self.playfield_bounds(),
                    self.map.resolved_terrain.as_ref(),
                    cell,
                )
            } else {
                super::money::valid_target(
                    self.playfield_bounds(),
                    self.map.resolved_terrain.as_ref(),
                    sw,
                    cell,
                )
            }) || !click_fire_admission(
                &mut self.sound_events,
                &mut self.super_weapons,
                &self.lightning_storm,
                &self.psychic_dominator,
                owner,
                sw_type_id,
                sw,
                ares,
                rules.general.lightning_storm_max_concurrent,
            ) || !super::money::admit(
                &mut self.sound_events,
                &self.houses,
                owner,
                payment.0,
                payment.1,
            ))
        {
            return false;
        }
        if paid_source.is_some() {
            Self::retire_paid_selections(
                &mut self.substrate,
                &mut self.sound_events,
                &mut self.super_weapons,
                rules,
                owner,
            );
        }
        if let Some((pre_type, _)) = paired {
            let Some(pre) = super_instance(&mut self.super_weapons, owner, pre_type) else {
                return false;
            };
            let cell = pre.chrono_cell();
            super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained fired Super")
                .chrono_cell = cell;
        }
        let click_payment = ((ares || rules.phobos()) && paid_source.is_none()).then_some(payment);
        let selecting_paid_source = paid_source.is_some();
        let called_launch = click_fire(
            self,
            rules,
            owner,
            sw_type_id,
            preferred_building,
            sw,
            cell,
            overlay_registry,
            frame_effects,
            click_payment,
            selecting_paid_source,
        );
        if !called_launch && guarded {
            return false;
        }
        if let Some(ticket) = source_ticket {
            let instance = super_instance(&mut self.super_weapons, owner, sw_type_id)
                .expect("retained source");
            instance.paid_sequence = ticket.sequence;
            instance.paid_selection = Some(ticket);
        }
        if let Some((pre_type, pre_sw)) = paired {
            if paid_final.is_some() || (one_time_warp && called_launch) {
                let frame = self.session.binary_frame();
                let source = super_instance(&mut self.super_weapons, owner, pre_type)
                    .expect("retained paired source");
                source.paid_selection = None;
                source.finish_click_fire(pre_sw, frame);
            }
            // `0x004FAEA6..0x004FAEC1`.
            super_instance(&mut self.super_weapons, owner, pre_type)
                .expect("retained paired Super")
                .is_ready = false;
            Self::release_super_anim(
                &mut self.substrate,
                &mut self.super_weapons,
                owner,
                pre_type,
            );
            let frame = self.session.binary_frame();
            super_instance(&mut self.super_weapons, owner, pre_type)
                .expect("retained paired Super")
                .stop_preclick(pre_sw, frame);
        }
        if ares && called_launch && paid_source.is_none() && paid_final.is_none() {
            Self::retire_paid_selections(
                &mut self.substrate,
                &mut self.sound_events,
                &mut self.super_weapons,
                rules,
                owner,
            );
        }
        // `0x004FAEC6..0x004FAEF2`: every house, last to first.
        let houses: Vec<InternedId> = self.houses.order().iter().rev().copied().collect();
        // Ares 3.0 HouseClass_SWDefendAgainst_Aborted 10034C70 (hook
        // 0x004FAF2A): a Super still charged (`+0x6F`) did not fire, and no
        // house is alerted (no draw).
        let houses = if ares
            && self
                .super_weapons
                .get(&owner)
                .and_then(|supers| supers.get(&sw_type_id))
                .is_some_and(|instance| instance.is_ready())
        {
            Vec::new()
        } else {
            houses
        };
        for house in houses {
            alert_super_weapon_defense(
                &self.session,
                &mut self.scenario_rng,
                &self.substrate,
                &mut self.houses,
                &self.map.resolved_terrain,
                rules,
                house,
                sw,
                cell,
            );
        }
        called_launch
    }
}

/// `SuperClass::ClickFire @ 0x006CB920` without charge drain: an admitted
/// Super launches unless a Lightning Storm finds one raging or counting
/// down (`0x006CBAA7`) or a Psychic Dominator finds one active
/// (`0x006CBAD6`), refusals that keep the charge and tell the owner's
/// player ([`SimSoundEvent::LightningStormRefused`],
/// [`SimSoundEvent::PsychicDominatorRefused`]); then readiness and
/// recharge as [`super::SuperWeaponInstance::finish_click_fire`]. Returns
/// whether it called Launch, whatever the case then did: VERA's answer, as
/// native returns 0 after Launch outside its one-time arm (`0x006CBB5A`).
fn click_fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    preferred_building: Option<u64>,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    payment: Option<(InternedId, &SuperWeaponType)>,
    selecting_paid_source: bool,
) -> bool {
    let ares = rules.ares_form();
    if sw.use_charge_drain {
        // ClickFire6CB934..6CBA7A precedes ordinary ready/running/one-time
        // admission. House control is independent of local launch output.
        let Some(house) = sim.houses.get(&owner) else {
            return false;
        };
        let human = house.is_controlled_by_human(sim.session.rule_policy());
        // Ares ClickFire10035130 drops the computer's FirestormActive branch:
        // every House toggles with the type's GetChargeToDrainRatio.
        let toggles = ares || human;
        let was_draining = ares
            && super_instance(&mut sim.super_weapons, owner, sw_type_id)
                .is_some_and(|instance| instance.charge_drain_state() == 2);
        let called_launch = if toggles {
            let frame = sim.session.binary_frame();
            let ratio = super::charge_to_drain_ratio(rules, sw);
            let Some(instance) = super_instance(&mut sim.super_weapons, owner, sw_type_id) else {
                return false;
            };
            instance.click_charge_drain(sw, frame, ratio, rules.ares_form())
        } else {
            // HouseCtor4F573A clears +1FA; no enabled fresh writer has been
            // established. Native6CBA52 tests that byte, without human timer
            // conversion. Do not manufacture a Firestorm effect/toggle here.
            let _ = human;
            true
        };
        // 10035130's draining arm calls SWTypeExt::Deactivate after the timer.
        if was_draining && !called_launch {
            super::deactivate_ares_handler(
                &mut sim.substrate.call_follow_ups,
                &mut sim.power_states,
                rules,
                owner,
                sw_type_id,
                sw,
                human,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
        }
        if called_launch {
            // Settle Money.Amount only after successful activation, just as
            // for ordinary Ares launches. Turning off never pays a second fee.
            dispatch_launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                cell,
                overlay_registry,
                frame_effects,
                payment,
                false,
                0,
            );
        }
        return called_launch;
    }
    // Paid launches passed this same owner before the outer transaction writes.
    let needs_native_admission = !ares || sw.money_amount == 0;
    if needs_native_admission
        && !click_fire_admission(
            &mut sim.sound_events,
            &mut sim.super_weapons,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            owner,
            sw_type_id,
            sw,
            ares,
            rules.general.lightning_storm_max_concurrent,
        )
    {
        return false;
    }
    if ares
        && sw.kind == SuperWeaponKind::GenericWarhead
        && !super::generic_warhead::can_launch(sim.map.resolved_terrain.as_ref(), rules, sw, cell)
    {
        return false;
    }
    // Without Ares no type has a handler, and Fire_SW passes no `payment`
    // and never selects a paid source.
    let extension_effect = ares && sw.kind.has_ares_handler();
    if let Some((money_type, money_sw)) = payment
        && !extension_effect
        && money_sw.money_amount != 0
        && !super::money::transact(
            &mut sim.sound_events,
            &mut sim.houses,
            owner,
            money_type,
            money_sw,
        )
    {
        return false;
    }
    if let Some(bid) = preferred_building {
        let frame = sim.session.binary_frame() as i32;
        if !sim
            .super_weapons
            .instance_mut(&owner, &sw_type_id)
            .is_some_and(|instance| instance.focus_ready_building_for_fire(bid, frame))
        {
            return false;
        }
    }
    dispatch_launch(
        sim,
        rules,
        owner,
        sw_type_id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
        payment,
        false,
        0,
    );
    // `0x006CBBDE..0x006CBC34`: a type that is neither pairs no anim.
    let one_time = super_instance(&mut sim.super_weapons, owner, sw_type_id)
        .is_some_and(|instance| instance.one_time);
    //6CBB1B returns before placement-Anim retirement/recharge for one-time.
    if !one_time && !sw.manual_control && !sw.pre_click && !sw.post_click {
        Simulation::release_super_anim(
            &mut sim.substrate,
            &mut sim.super_weapons,
            owner,
            sw_type_id,
        );
    }
    let frame = sim.session.binary_frame();
    if let Some(instance) = sim.super_weapons.instance_mut(&owner, &sw_type_id) {
        if selecting_paid_source {
            // Selection neither consumes a one-time grant nor starts recharge.
            instance.is_ready = false;
            return true;
        }
        if one_time
            && rules.fixes_original_bugs()
            && sw.pre_click
            && sw.kind == SuperWeaponKind::ChronoSphere
        {
            // End the source grant now. Keep its one-time flag until the
            // paired destination finishes the click and consumes it.
            instance.deactivate();
        } else {
            instance.finish_click_fire(sw, frame);
        }
    }
    true
}

/// Phobos `TActionExt::RunSuperWeaponAt`: the house's Super, granted or not,
/// is made ready, launched at `cell` without the checks or the player tail of
/// a click, and reset. Its recharge then goes on where it was. Only that is
/// put back, so a Super that was ready has to wait for its timer to be read
/// again.
pub(crate) fn launch_from_trigger(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    launch_from_trigger_impl(
        sim,
        rules,
        owner,
        index,
        cell,
        overlay_registry,
        frame_effects,
        false,
        true,
    );
}

/// Phobos `SpyEffect.VictimSuperWeapon=` / `InfiltratorSuperWeapon=`: the
/// house's Super exists even when its grant was never earned, so create the
/// dormant instance the native `Supers.Items` array always holds before the
/// same readiness/launch/reset/recharge sequence as action 506. This is a
/// direct `SuperClass::Launch`, not action 506, so it does not set the
/// trigger-launch marker.
pub(crate) fn launch_named_from_trigger(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    name: &str,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(index) = rules
        .super_weapon_order
        .iter()
        .position(|candidate| candidate.eq_ignore_ascii_case(name))
    else {
        return;
    };
    launch_from_trigger_impl(
        sim,
        rules,
        owner,
        index,
        cell,
        overlay_registry,
        frame_effects,
        true,
        false,
    );
}

fn launch_from_trigger_impl(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    ensure_instance: bool,
    mark_trigger: bool,
) {
    let Some(name) = rules.super_weapon_order.get(index) else {
        return;
    };
    let (Some(id), Some(sw)) = (sim.interner.get(name), rules.super_weapon(name)) else {
        return;
    };
    if ensure_instance && sim.super_weapons.instance_mut(&owner, &id).is_none() {
        let frame = sim.session.binary_frame() as i32;
        sim.super_weapons.ensure_house_instance(owner, id, frame);
    }
    let Some(instance) = sim.super_weapons.instance_mut(&owner, &id) else {
        return;
    };
    let before = instance.clone();
    // `SuperClass::SetReadiness @ 0x006CB820` writes `+0x6F` alone and does
    // not ask for the grant.
    instance.is_ready = true;
    // What the launch hits can spring another such trigger.
    let outer = mark_trigger.then(|| sim.super_weapons.trigger_launch.replace((owner, id)));
    dispatch_launch(
        sim,
        rules,
        owner,
        id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
        Some((id, sw)),
        true,
        0,
    );
    if let Some(outer) = outer {
        sim.super_weapons.trigger_launch = outer;
    }
    super::reset_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &mut sim.super_weapons,
        rules,
        owner,
        name,
    );
    if let Some(instance) = sim.super_weapons.instance_mut(&owner, &id) {
        instance.restore_recharge(before);
    }
}

/// Keep launch callbacks and settlement in the same order for both timer paths.
/// `trigger_launch` marks Phobos action 506, whose direct Ares `Launch`
/// bypasses ClickFire's full-fee admission at settlement.
#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    payment: Option<(InternedId, &SuperWeaponType)>,
    trigger_launch: bool,
    launch_depth: u32,
) {
    let launched_by = launch(
        sim,
        rules,
        owner,
        sw_type_id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
        launch_depth,
    );
    // Installed Ares SWTypeExt::Launch10032ED0 calls Activate first and only
    // reaches money10032FDF after success. In particular a HunterSeeker with
    // no usable launch building still spends its charge, but never its fee.
    // Keep one wallet/settlement owner shared with the other extension kinds.
    if launched_by == Some(LaunchRoute::Ares)
        && let Some((money_type, money_sw)) = payment
        && money_sw.money_amount != 0
        && !sw
            .kind
            .ares_flags()
            .has(crate::rules::superweapon_type::AresSuperWeaponFlags::NO_MONEY)
    {
        if trigger_launch {
            super::money::transact_trigger_launch(&mut sim.houses, owner, money_sw);
        } else {
            super::money::transact(
                &mut sim.sound_events,
                &mut sim.houses,
                owner,
                money_type,
                money_sw,
            );
        }
    }
    // An immediate module action can change the wallet. Notify listeners
    // after settling the accepted launch so they cannot invalidate its fee.
    // Wasm module `SuperWeaponLaunched` (RFC 0001 appendix 4.3), after
    // SuperClass::Launch (`0x006CC390`).
    if launched_by.is_some() {
        let launch_claims = sim.ext_modules().claims().clone();
        raise_module_super_weapon_launched(
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.houses,
            &sim.trigger_runtime,
            &launch_claims,
            rules,
            owner,
            sw_type_id,
            cell,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if launched_by == Some(LaunchRoute::Ares) {
        // Common Launch10032FDF..10033242 settles first, then constructs
        // animation/sound and finally removes the queued Ready announcement.
        super::ares_presentation::on_launch(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.super_weapons,
            &mut sim.alpha_shapes,
            rules,
            owner,
            sw_type_id,
            cell,
        );
        // Activate10032020 raises its trigger events once Launch returned.
        super::raise_ares_activation_events(
            &mut sim.substrate.call_follow_ups,
            owner,
            sw_type_id,
            cell,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
}

/// Pure admission apart from existing type-specific refusal feedback. Reused
/// before paid paired-Super writes; successful checks neither charge nor pay.
fn click_fire_admission(
    sounds: &mut FrameChannel<SimSoundEvent>,
    super_weapons: &mut SuperWeapons,
    lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    ares: bool,
    lightning_capacity: i32,
) -> bool {
    let Some(instance) = super_instance(&mut *super_weapons, owner, sw_type_id) else {
        return false;
    };
    if sw.use_charge_drain {
        // Paid Battery powers enter here before ClickFire mutates the timer.
        // Reset clears IsReady but leaves state 1 clickable. ClickFire
        // converts the elapsed recharge into the new drain duration.
        return ares
            && sw.kind == SuperWeaponKind::Battery
            && instance.is_active()
            && !instance.is_suspended()
            && instance.charge_drain_state() == 1;
    }
    if !instance.click_fire_admits() && !sw.post_click {
        return false;
    }
    // Installed Ares asks the handler's AbortFire (10072AB0) instead.
    if ares && sw.kind == SuperWeaponKind::LightningStorm {
        return !super::lightning_storm::ares_abort_fire(
            sounds,
            lightning_storm,
            owner,
            sw_type_id,
            lightning_capacity,
        );
    }
    // `LightningStorm::HasDeferment @ 0x0053A0E0`: refused while a storm
    // rages or counts down; under VERA's `LightningStormMaxConcurrent=`, once
    // that many do.
    if sw.kind == SuperWeaponKind::LightningStorm
        && lightning_storm.count_occupied() >= lightning_capacity
    {
        sounds.emit(SimSoundEvent::LightningStormRefused { owner });
        return false;
    }
    // Installed Ares asks the handler's AbortFire (10070780) instead.
    if ares && sw.kind == SuperWeaponKind::PsychicDominator {
        return !super::psychic_dominator::ares_abort_fire(
            &mut *sounds,
            psychic_dominator,
            owner,
            sw_type_id,
        );
    }
    if sw.kind == SuperWeaponKind::PsychicDominator
        && super::psychic_dominator::active(psychic_dominator)
    {
        sounds.emit(SimSoundEvent::PsychicDominatorRefused { owner });
        return false;
    }
    true
}

/// A refused Ares redirect resumes the stock switch (hook 6CC390,
/// Ares.dll 100355F1..100355FE). Either route can fire the weapon. Only
/// an accepted Ares handler reaches its fee and activation callbacks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LaunchRoute {
    Engine,
    Ares,
}

/// `SuperClass::Launch @ 0x006CC390`: the case of the type's `Type=`
/// (`+0xB4`, jump table `0x006CDE44`). Stock Launch returns nothing; the
/// returned route distinguishes an effect that fired from an accepted
/// ClickFire order and from a successful Ares handler's settlement.
#[allow(clippy::too_many_arguments)]
pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    launch_depth: u32,
) -> Option<LaunchRoute> {
    let route = launch_inner(
        sim,
        rules,
        owner,
        sw_type_id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
    )?;
    super::phobos_launch::fire_super_weapon_ext(
        sim,
        rules,
        owner,
        sw_type_id,
        sw,
        cell,
        overlay_registry,
        frame_effects,
        route,
        launch_depth,
    );
    Some(route)
}

fn launch_inner(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    (rx, ry): (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<LaunchRoute> {
    use super::paradrop::ParaDropKind;
    let ares = rules.ares_form();
    let launch_kind = if ares {
        sw.kind.ares_handler_kind()
    } else {
        sw.kind
    };
    // Hook 6CC390 (100355C0) -> SWTypeExt::Activate (10032020): a
    // redirected Type's handler Activate runs first; an accepted one ends
    // Launch through the common tail, a refused one falls through to the
    // stock case, which then reports no Ares activation.
    let redirect_refused = if ares && launch_kind.is_ares_redirect() {
        let activated = match launch_kind {
            SuperWeaponKind::ChronoSphere => {
                super::chronosphere::ares_launch_source(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.houses,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.super_weapons,
                    &mut sim.alpha_shapes,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::ChronoWarp => super::chronosphere::ares_launch_warp(
                sim,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
                overlay_registry,
                frame_effects,
            ),
            SuperWeaponKind::MultiMissile => {
                if let Some(launch) = super::nuke::begin_ares_launch(
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.object_placement_scope,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &sim.super_weapons,
                    &mut sim.alpha_shapes,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                ) {
                    if launch.needs_drain {
                        sim.apply_call_follow_ups(rules, frame_effects);
                    }
                    super::nuke::finish_ares_launch(
                        &mut sim.sound_events,
                        &mut sim.houses,
                        rules,
                        owner,
                        sw,
                        (rx, ry),
                        launch,
                    );
                    true
                } else {
                    false
                }
            }
            SuperWeaponKind::PsychicReveal => {
                super::psychic_reveal::ares_launch(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &mut sim.substrate.discovery_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.houses,
                    &sim.reveal_viewers,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.map.native_allocated_cell_cursor,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.super_weapons,
                    &sim.trigger_runtime,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::PsychicDominator => {
                super::psychic_dominator::ares_launch(
                    &sim.session,
                    &mut sim.lighting_sources,
                    &sim.super_weapons,
                    &sim.lightning_storm,
                    &mut sim.psychic_dominator,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                true
            }
            SuperWeaponKind::SpyPlane => {
                super::spy_plane::ares_launch(
                    &mut sim.substrate.call_follow_ups,
                    &sim.super_weapons,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                sim.apply_call_follow_ups(rules, frame_effects);
                true
            }
            SuperWeaponKind::LightningStorm => super::lightning_storm::ares_launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &sim.super_weapons,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
            ),
            SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop => {
                let activated = super::paradrop::ares_launch(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.houses,
                    &sim.map,
                    &sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                );
                sim.apply_call_follow_ups(rules, frame_effects);
                activated
            }
            SuperWeaponKind::GeneticConverter => {
                super::genetic_converter::ares_launch(
                    sim,
                    rules,
                    owner,
                    sw_type_id,
                    sw,
                    (rx, ry),
                    overlay_registry,
                    frame_effects,
                );
                true
            }
            _ => false,
        };
        if activated {
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        true
    } else {
        false
    };
    // Every native stock case except ChronoWarp begins with rawReady+6F
    // (ForceShield6CD072..6CD077; case4 starts6CC4B2 with radar production).
    // Drain ClickFire can reach Launch after Reset retained state1 but cleared
    // rawReady. Keep the earlier timer transition while skipping case effects.
    let native_kind = launch_kind.native_index();
    if (0..12).contains(&native_kind)
        && native_kind != 4
        && !super::is_charged(&sim.super_weapons, owner, sw_type_id)
    {
        return None;
    }
    match launch_kind {
        // Launch6CC3A3..6CC3AC: the constructor's -1 exits without case
        // effects. ClickFire's ordinary/one-time finish still runs afterwards.
        SuperWeaponKind::NoEffect | SuperWeaponKind::PsychicGas => {}
        // DeeZire's PsychicGas has no native gamemd handler; the explicit
        // parser maps it to this deterministic no-effect launch.
        // Stock Launch has no case for an Ares type: without Ares these do
        // nothing, and Fire_SW has refused them before the click.
        SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::HunterSeeker
        | SuperWeaponKind::Protect
        | SuperWeaponKind::Battery
        | SuperWeaponKind::SonarPulse
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::Firestorm
        | SuperWeaponKind::DropPod
            if !ares => {}
        SuperWeaponKind::HunterSeeker => {
            let activated = super::hunter_seeker::launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        // SW_DropPod::Activate (10070E40) refuses only an empty type list.
        SuperWeaponKind::DropPod => {
            let activated = super::drop_pod::launch(
                sim,
                rules,
                owner,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        SuperWeaponKind::UnitDelivery => {
            let activated = super::unit_delivery::launch(
                sim,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
            if activated {
                super::finish_ares_launch(
                    &sim.interner,
                    &mut sim.sound_events,
                    &mut sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.super_weapons,
                    sim.session.binary_frame(),
                    rules,
                    owner,
                    sw_type_id,
                    (rx, ry),
                );
            }
            return activated.then_some(LaunchRoute::Ares);
        }
        SuperWeaponKind::MultiMissile => {
            // 6CDD44 reaches local cleanup without launching a missile.
            let trainer_bypass_silo = crate::sim::cheats::trainer_allows_superweapon(
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                owner,
                sw_type_id,
            );
            let launched = super::nuke::launch(
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.houses,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
                trainer_bypass_silo,
            );
            // The one-time payload's Fire (`0x006CDA72..0x006CDC85`).
            sim.apply_call_follow_ups(rules, &mut FrameEffects::empty());
            return launched.then_some(LaunchRoute::Engine);
        }
        SuperWeaponKind::LightningStorm => {
            super::lightning_storm::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.interner,
                &mut sim.session,
                &mut sim.scenario_rng,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.power_states,
                &sim.super_weapons,
                &mut sim.lightning_storm,
                &sim.psychic_dominator,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::IronCurtain => {
            // Test composite: `superweapon::iron_curtain::launch`.
            if let Some(mut walk) = super::iron_curtain::begin_launch(
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
            ) {
                while super::iron_curtain::step_launch(
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.map,
                    sim.session.binary_frame(),
                    &mut walk,
                    rules,
                ) {
                    sim.apply_call_follow_ups(rules, frame_effects);
                }
                super::iron_curtain::finish_curtain(&sim.interner, &sim.houses, walk);
            }
        }
        SuperWeaponKind::ForceShield => {
            super::force_shield::launch(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &sim.houses,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &mut sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
                frame_effects,
            );
        }
        SuperWeaponKind::GeneticConverter => {
            super::genetic_converter::launch(
                sim,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
                overlay_registry,
                frame_effects,
            );
        }
        SuperWeaponKind::PsychicReveal => {
            super::psychic_reveal::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.discovery_follow_ups,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.sound_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.super_weapons,
                &sim.trigger_runtime,
                rules,
                owner,
                rx,
                ry,
                sw_type_id,
            );
        }
        SuperWeaponKind::ParaDrop => {
            super::paradrop::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.terrain_objects,
                &mut sim.sound_events,
                &sim.houses,
                &sim.map,
                &sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                rx,
                ry,
                ParaDropKind::Generic,
                sw_type_id,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
        }
        SuperWeaponKind::AmerParaDrop => {
            super::paradrop::launch(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.terrain_objects,
                &mut sim.sound_events,
                &sim.houses,
                &sim.map,
                &sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                rx,
                ry,
                ParaDropKind::American,
                sw_type_id,
            );
            sim.apply_call_follow_ups(rules, frame_effects);
        }
        SuperWeaponKind::ChronoSphere => {
            super::chronosphere::launch_source(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.super_weapons,
                &mut sim.alpha_shapes,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::ChronoWarp => {
            super::chronosphere::launch_warp(
                sim,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
                overlay_registry,
                frame_effects,
            );
        }
        SuperWeaponKind::PsychicDominator => {
            super::psychic_dominator::launch(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &mut sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.projectiles,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.super_weapons,
                &sim.lightning_storm,
                &mut sim.psychic_dominator,
                &mut sim.alpha_shapes,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::SpyPlane => {
            super::spy_plane::launch(
                &mut sim.substrate.call_follow_ups,
                &mut sim.sound_events,
                &sim.map,
                &sim.super_weapons,
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            sim.apply_call_follow_ups(rules, frame_effects);
        }
        // VERA's Tiberian Sun type: Firestorm 2.0 SuperClass::Place case 3
        // (0x60BE21), in every game, Ares or not.
        SuperWeaponKind::IonCannon => {
            super::ion_cannon::launch(
                &mut sim.sound_events,
                sim.map.resolved_terrain.as_ref(),
                &sim.super_weapons,
                &mut sim.ion_blasts,
                owner,
                sw_type_id,
                (rx, ry),
            );
        }
        SuperWeaponKind::GenericWarhead => {
            // GenericWarhead.cpp::Activate: the aim, its DamageArea, then the
            // detonation; a refused aim reports no Ares activation.
            let Some(blast) = super::generic_warhead::aim(
                &sim.substrate.entities,
                &mut sim.interner,
                &sim.session,
                &sim.houses,
                &sim.map,
                &sim.power_states,
                &sim.super_weapons,
                rules,
                owner,
                sw,
                (rx, ry),
            ) else {
                return None;
            };
            let receipt = crate::sim::combat::world_receiver::apply_area_damage(
                sim,
                rules,
                overlay_registry,
                blast.impact,
                blast.damage,
                blast.warhead,
                true,
                (blast.source, Some(owner), blast.warhead_ref),
                frame_effects,
            );
            super::generic_warhead::detonate(
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &sim.object_placement_scope,
                &mut sim.scenario_rng,
                &mut sim.main_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.combat_light_requests,
                &mut sim.projectiles,
                &mut sim.houses,
                &sim.effect_anims,
                &mut sim.map,
                &mut sim.dirty_cells,
                &sim.lightning_storm,
                &mut sim.alpha_shapes,
                rules,
                &blast,
                receipt.crit_active,
            );
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Protect => {
            if let Some(launch) = super::protect::begin_launch(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                &mut sim.sound_events,
                &sim.houses,
                &sim.map,
                &mut sim.power_states,
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
            ) {
                for &id in launch.targets() {
                    if super::protect::step_target(
                        &mut sim.substrate,
                        &mut sim.interner,
                        &sim.house_alliances,
                        &sim.map,
                        sim.session.binary_frame(),
                        &launch,
                        id,
                        rules,
                    ) {
                        sim.apply_call_follow_ups(rules, frame_effects);
                    }
                }
            }
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::SonarPulse => {
            super::sonar_pulse::launch(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.sound_events,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                rules,
                owner,
                sw,
                (rx, ry),
            );
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Battery => {
            super::battery::activate(&mut sim.power_states, rules, owner, sw);
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::Firestorm => {
            // ClickFire's isPlayer (Fire_SW passes `this == PlayerPtr`),
            // projected as a human-controlled House.
            let is_player = sim
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
            super::firewall::activate(
                &mut sim.substrate.call_follow_ups,
                owner,
                is_player,
                overlay_registry.is_some(),
            );
            sim.apply_call_follow_ups(rules, frame_effects);
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
        SuperWeaponKind::EMPulse => {
            if let Some(mut walk) = super::emp_pulse::begin_launch(
                &mut sim.houses,
                &sim.map,
                rules,
                owner,
                sw_type_id,
                sw,
                (rx, ry),
                overlay_registry.is_some(),
            ) {
                while super::emp_pulse::step_launch(
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.session,
                    &sim.houses,
                    &sim.map,
                    &sim.power_states,
                    &sim.super_weapons,
                    &mut walk,
                    rules,
                    sw,
                ) {
                    sim.apply_call_follow_ups(rules, frame_effects);
                }
            }
            super::finish_ares_launch(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.super_weapons,
                sim.session.binary_frame(),
                rules,
                owner,
                sw_type_id,
                (rx, ry),
            );
            return Some(LaunchRoute::Ares);
        }
    }
    (!redirect_refused).then_some(LaunchRoute::Engine)
}

/// The retained Super constructed by the scenario House owner. Native valid
/// scenarios hold every type; incomplete external fixtures can safely miss it.
fn super_instance(
    super_weapons: &mut SuperWeapons,
    owner: InternedId,
    sw_type: InternedId,
) -> Option<&mut super::SuperWeaponInstance> {
    super_weapons.instance_mut(&owner, &sw_type)
}

/// `HouseClass @ 0x004FAF00` for `house`, given the fired Super's type and
/// its cell: a computer house (not human, `+0x1EC`, nor MultiplayPassive,
/// HouseType `+0x1A6`) facing a type with `AIDefendAgainst=` (`+0xEC`)
/// measures from its base to the cell; within `AISuperDefenseDistance=`
/// (`Rules+0xEE4`) one Scenario draw `RandomRanged(0, 99)` (`0x0065C7E0`,
/// `0x004FB03D`) at most its difficulty's `AISuperDefenseProbability=`
/// (`Rules+0xEC8`, indexed by `+0x184`) alerts it: the cell it defends
/// (`+0x54F4`) becomes its first construction yard's (`+0x54`, the yard's
/// GetCoords `0x00447AC0` over 256, toward zero), else its base cell, and
/// the frame is stored (`+0x54FC`).
///
/// The base is the alternate centre (`+0x5494`) unless empty, else the
/// primary (`+0x5490`); both points are a cell's GetCoords (vt+0x48,
/// `0x00486840`) through the never-null map lookup (`0x005657A0`), an empty
/// base the origin (the zeroed static `0x00A8EFF8`), and the distance is
/// `CoordStruct::Distance3D @ 0x0041C380` of base minus cell.
fn alert_super_weapon_defense(
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    houses: &mut Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    rules: &RuleSet,
    house_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) {
    let Some(house) = houses.get(&house_id) else {
        return;
    };
    if house.multiplay_passive() || house.is_human() || !sw.ai_defend_against {
        return;
    }
    let base = house.base_origin();
    // VERA improvement: VERA AI's own chance (docs/en/vera-ai.md).
    let probability = house.difficulty_value(house.ai_rules(rules).ai_super_defense_probability());
    let first_yard = house.build_const_order().first().copied();
    let terrain = resolved_terrain.as_ref();
    let cell_coords = |(x, y): (u16, u16)| {
        let coord = crate::sim::projectile::cell_ground_coord(terrain, x, y);
        [coord.x, coord.y, coord.z]
    };
    let base_coords = if base == (0, 0) {
        [0, 0, 0]
    } else {
        cell_coords(base)
    };
    let distance = crate::util::native_x87::distance_3d_leptons(base_coords, cell_coords(cell));
    if distance > rules.general.ai_super_defense_distance {
        return;
    }
    if scenario_rng.next_range_i32_inclusive(0, 99) > probability {
        return;
    }
    let defended = first_yard
        .and_then(|yard| substrate.entities.get_with_status(yard))
        .map(|(yard, status)| {
            let coords = crate::sim::movement::ground_pose::object_get_coords(
                yard,
                status.on_bridge(),
                resolved_terrain.as_ref(),
            );
            ((coords.x / 256) as u16, (coords.y / 256) as u16)
        })
        .unwrap_or(base);
    let frame = session.binary_frame() as i32;
    if let Some(house) = houses.get_mut(&house_id) {
        house.alert_super_weapon_defense(defended, frame);
    }
}
