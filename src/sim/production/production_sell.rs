//! Building sale: the Selling mission's visits and the refund. The garrison's
//! ejection is `sim::passenger::garrison_eject`'s. The computer's low-credit
//! sale is `BuildingClass::UpdateRepairAndPower`'s (`production_repair`); its
//! captured-building sale is `BuildingClass::ChangeOwner`'s tail
//! ([`sell_after_owner_change`], 0x004492D7..0x00449368).
//!
//! A sale starts at `BuildingClass::Sell_Back @ 0x00447110` ([`sell_back`];
//! a Slave Miner refinery's relocation queues the mission itself,
//! [`begin_selling`]): the building takes the Selling mission, and each
//! later frame the building's LogicVector visit
//! (`Simulation::visit_building_down`) runs `BuildingClass::Mission_Selling @
//! 0x00449C30` ([`BuildingDown`], `sim::building_construction`):
//! - stage 0 ([`sell_stage_zero`]): an undeploy's voice then `DeploySound=`, the bunker
//!   release, then either the last installed upgrade refunded and removed
//!   (remaining on stage 0) or RUN_AWAY to every contact and the damage fires
//!   put out;
//! - stage 1 ([`sell_stage_one`]): OVER_OUT to every contact, then (unless a
//!   dock still tethers the building) its absorbed passengers, garrison and
//!   crew leave (`sim::crew_survival`), the owner's player hears the sale,
//!   and the build-up starts playing in reverse;
//! - stage 2 ([`sell_complete`]), on the animation's last frame: an
//!   `UndeploysInto=` building converts (`Simulation::finish_undeploy`);
//!   any other suppresses its building loss, runs RecordKill's live Tag
//!   callbacks, then refunds its current owner and is removed.
//!
//! Evidence: `tools/spatial_oracle/building_sale.json` (Sell_Back and the
//! visits' timing in `route` rows, stage 1 in `crew` rows, the refund in
//! `refund` rows, the computer's low-credit sale in `ai_sale` rows), replayed
//! by `sim::building_construction`'s and `building_sale_oracle_tests`'s tests.
//! The capture tail's gates and immediate upgrade refunds are covered by
//! `tools/spatial_oracle/captured_building_sale.json` and
//! `captured_building_sale_tests`.
//! `tools/spatial_oracle/building_sale_triggers.json` covers completion's
//! live Tag callbacks, loss suppression and post-callback refund ownership.
//!
//! RESIDUALS:
//! - RecordKill's radar refresh remains a presentation residual.
//! - Presentation: stage 1 re-selects a building selected at its entry
//!   (`vt+0x14C`, `0x0044A8C9`; VERA's selection never lapses, and this path
//!   does not dispatch tag event 0x21), the `PackupSound=` handle (`+0x6A0`, stopped
//!   at a conversion `0x0044A1C8`) and stage 2's looping sound update
//!   (`0x00750D40`).
//! - A malformed upgrade stack whose last type is absent would be
//!   dereferenced at `0x0044AAD4`. VERA safely leaves its count/types and
//!   stage unchanged, with no refund; it does not compact sparse slots.
//! - Dormant in retail data: stage 0's Artillary/TickTank arm, the LaserFencePost
//!   recalc (`0x004533A0`), the sale's CloakGenerator arm (`Type+0x16C7`,
//!   `0x0044A292`) and `BuildingClass::SetTarget`'s computer sale of a
//!   `TickTank=`/`Artillary=` building (`Type+0x16C4`/`+0x16CA`, which
//!   queues and commences Selling itself at `0x00443C42`; no retail
//!   building sets either key).
//! - Stage 2's ore payout (`0x0044A232..0x0044A285`: the building's
//!   StorageClass `+0x33C`, through `HouseClass::GiveTiberium 0x004F9610`)
//!   has no payout for the selected fresh-building control: its store starts
//!   empty (`0x006C95E0`), and the inspected storage writers do not fill it.
//!   `Full=` admits Foot team members, not Buildings (`0x0065DE7B`). Native
//!   saved games can retain nonempty stores; their sale payout remains open.
//! - A unit's sale on a repair depot (the SELL event's unit arm,
//!   `0x004C6F5A..0x004C6F96`, `foot_can_be_sold`, [`foot_on_sold`]) runs
//!   only with Ares, whose SellUnit cursor reaches it; stock DetermineAction
//!   answers NoSell for every Foot, so a game without Ares keeps the
//!   receiver building-only.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tiberium_storage::ares_sale_storage_payout;
use crate::sim::ares_transports::ares_kick_out_hospital_armory;
use crate::sim::bomb::bomb_detonates_on_sell;
use crate::sim::building_upgrades::power_down_building_upgrade;
use crate::sim::combat::gattling::gattling_stop_sale_loop;
use crate::sim::combat::{KillCallback, KillSource};
use crate::sim::components::BuildingDown;
use crate::sim::crew_survival::building_survivor_count;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::construction_yard_redeploy_core_gate;
use crate::sim::world::deploy_voice_request;
use crate::sim::world::house_is_human_player;
use crate::sim::world::owner_is_human;
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};

#[cfg(all(test, tests_sim_production))]
#[path = "pack_voice_tests.rs"]
mod pack_voice_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "building_upgrade_sale_tests.rs"]
mod building_upgrade_sale_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "captured_building_sale_tests.rs"]
mod captured_building_sale_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "building_sale_trigger_tests.rs"]
mod building_sale_trigger_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "unit_sale_tests.rs"]
mod unit_sale_tests;

/// `TechnoTypeClass::GetRefund @ 0x00711F60` (type vtable `+0xB8`) for a live
/// house (`RET 8`), in its x87 order under the chop control word:
///
/// ```text
/// pct = (float)RefundPercent            ; FLD double, FSTP float
/// if (full) pct = 1.0f
/// m1 = country Cost*Mult (0x0050BDF0); m2 = FactoryPlant product (0x0050BEB0)
/// if (Soylent) return ftol(Soylent * m1)
/// v = ftol(GetCost() * m2 * m1)         ; vt+0xAC, RuleSet::type_cost
/// if (human (0x0050B730)) v = ftol(v * pct)
/// ```
///
/// A sale credits it with `full` clear (`TechnoClass vt+0x2BC` =
/// `0x0070ADA0`, `0x0044A215`); a refinery's unplaceable free unit with `full`
/// set (`0x00446E82`, `0x00446ED0`). `factors` are the House's
/// ([`Simulation::house_cost_factors`]), already resolved for `object`'s
/// restricted-plant factor. A bot seat's house (RFC 0001 6j) takes the human
/// arm.
pub(crate) fn type_refund(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    house: &crate::sim::house_state::HouseState,
    factors: &crate::rules::ruleset::HouseCostFactors,
    policy: RulePolicy,
    full: bool,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};

    let pct = if full {
        NativeF32Bits::ONE
    } else {
        X87::store_f32_masked_chop(X87::load_f64(rules.general.refund_percent))
    };
    let slot = object.factor_slot();
    let m1 = factors.country[slot];
    // Ares HouseClass_GetCostMult10041780 replaces 0x0050BEB0 here too.
    // Phobos' 0x711FDF hook multiplies this FactoryPlant factor by the
    // restricted-plant factor before the native refund formula reads it.
    let m2 = if rules.ares_form() {
        factors.apply_restricted(
            factors.ares_factory_plant(slot, object.ares_production().factory_plant_multiplier()),
        )
    } else {
        factors.apply_restricted(factors.factory_plant[slot])
    };
    if object.soylent != 0 {
        return X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(object.soylent),
            X87::load_f32(m1),
        ));
    }
    let value = X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_i32(rules.type_cost(object)), X87::load_f32(m2)),
        X87::load_f32(m1),
    ));
    if house.uses_player_rules(policy) || house.bot_uses_player_economy(policy) {
        X87::ftol_i32_low_masked(X87::mul(X87::load_i32(value), X87::load_f32(pct)))
    } else {
        value
    }
}

/// Expected grinder payment before the object exists.
pub fn prospective_refund(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    house: &crate::sim::house_state::HouseState,
    policy: RulePolicy,
) -> i32 {
    type_refund(
        rules,
        object,
        house,
        &house.cost_factors_for(object),
        policy,
        false,
    )
}

/// `TechnoClass::GetRefund @ 0x0070ADA0` (vt+0x2BC) for object `id`: its
/// type's [`type_refund`] to its owner (`+0x21C`), `full` clear. None when
/// the object, its type or its house is gone.
pub fn techno_refund(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) -> Option<i32> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let owner = entity.owner();
    let house = houses.get(&owner)?;
    // A free copy has no paid principal. This also covers the native
    // grinder/repair sale receiver, even after an ownership change.
    if rules.match_cheat().is_some_and(|p| p.any_mobile_clones())
        && entities.is_match_free_clone(id)
    {
        return Some(0);
    }
    Some(prospective_refund(
        rules,
        object,
        house,
        session.rule_policy(),
    ))
}

/// Emit the exact StandardPlayer sale facts at the native refund credit:
/// `Sold` (lifecycle) and `SaleRefund` (money) carry the same own object
/// serial, owner house index, TechnoType type-ref ID, exact refund and reason
/// (0 building sale, 1 repair-depot unit sale). The caller passes only the
/// house/type/refund it captured at the actual Add_Credits site.
fn raise_sale_events(
    sim: &mut Simulation,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
    subject: u64,
    house: u32,
    product_type: i32,
    refund: i32,
    reason: i64,
) {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext_abi::triggers::{EVENT_SALE_REFUND, EVENT_SOLD};
    for kind in [EVENT_SOLD, EVENT_SALE_REFUND] {
        sim.raise_module_event(
            rules,
            frame_effects,
            ModuleEvent {
                house: Some(house),
                value: i64::from(refund),
                value2: reason,
                id: product_type,
                ..ModuleEvent::new(kind, subject)
            },
        );
    }
}

/// `FootClass::On_Sold @ 0x004D9F70`'s computer-owned branch, called by
/// `BuildingClass::MissionRepairAndProduce @ 0x0044B780` after its
/// `RepairTick` response. The depot checks the contacted Techno+3D0 latch at
/// `0x0044C4BC` and the contact's current House through
/// `HouseClass::IsControlledByHuman @ 0x0050B730`; only an AI owner reaches
/// [`foot_on_sold`], which the caller runs when this answers true. Its
/// human-player lines cannot speak here: in mode 0 `IsHumanPlayer` is this
/// same predicate, and otherwise only the player's own house, which is
/// controlled by a human.
#[must_use = "sell the contact when true (foot_on_sold)"]
pub(crate) fn sells_useless_repair_contact(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
) -> bool {
    let Some((owner, useless)) = entities
        .get(id)
        .map(|entity| (entity.owner(), entity.is_useless()))
    else {
        return false;
    };
    useless
        && houses
            .get(&owner)
            .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
}

/// `FootClass::On_Sold @ 0x004D9F70` (vt+0x1A0) with a nonzero control, as
/// the depot's computer sale (`building_dock::mission_repair`, when
/// [`sells_useless_repair_contact`] answers true) and, with
/// Ares, the SELL event's unit arm (`EventClass::Execute 0x004C6F5A..
/// 0x004C6F96`) call it: for the owner's player (`IsHumanPlayer @
/// 0x0050B6F0`, `0x004D9F81..0x004D9FB0`) `EVA_UnitSold` and the global
/// `[AudioVisual] SellSound=`, then GetRefund (`0x0070ADA0`) to the owner
/// (Add_Credits `0x004F9950`), Foot Stun (`0x004D5660`), Limbo
/// (`0x007440B0`) and Foot UnInit (`0x004DE5D0`). Answers whether the
/// sale ran (false when the object, its type or its house is gone).
pub(crate) fn foot_on_sold(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mut context: UninitContext<'_>,
) -> bool {
    // Ares FootClass_Sell_Detonate (hook 0x4D9F7B), On_Sold's first step.
    // RESIDUAL: a blast that destroys the unit ends the sale here; native
    // runs the rest of On_Sold on the destroyed unit. Only Ares sells a
    // Foot, so this whole function runs only while Ares plays.
    if rules.ares_form() {
        if bomb_detonates_on_sell(&sim.bombs, &sim.interner, id, rules) {
            sim.bomb_detonate(id, rules, context.registry(), context.effects());
        }
        if !sim.substrate.entities.is_object_alive(id) {
            return true;
        }
    }
    let Some(owner) = sim.substrate.entities.get(id).map(|entity| entity.owner()) else {
        return false;
    };
    if house_is_human_player(&sim.session, &sim.houses, owner) {
        // Phobos `FootClass_Sell` hook 0x4D9F7B
        // (`Ext/Building/Hooks.Selling.cpp:18-21`) replaces the stock
        // `EVA_UnitSold` with the type's `EVA.Sold` when set and plays the
        // type's `SellSound` (falling back to `[AudioVisual] SellSound=`)
        // with `PlayAt` at the unit's location instead of the stock
        // `PlayGlobal`.
        let sold = sim.substrate.entities.get(id).and_then(|entity| {
            let position = entity.position;
            let object = crate::sim::world::entity_object_type(&sim.interner, entity, rules)?;
            Some((
                object.phobos_eva_sold().map(|cue| cue.map(str::to_owned)),
                object.phobos_sell_sound().map(|cue| cue.map(str::to_owned)),
                position,
            ))
        });
        let sold_eva = sold.as_ref().and_then(|(eva, _, _)| eva.clone());
        match sold_eva {
            Some(Some(cue)) => sim
                .sound_events
                .emit(SimSoundEvent::HouseEvaNamed { owner, event: cue }),
            Some(None) => {}
            None => sim.sound_events.emit(SimSoundEvent::HouseEva {
                owner,
                event: "EVA_UnitSold",
            }),
        }
        if rules.phobos() {
            let sell_sound = match sold.as_ref().and_then(|(_, sound, _)| sound.clone()) {
                Some(Some(cue)) => Some(cue),
                Some(None) => None,
                None => rules.general.sell_sound.clone(),
            };
            if let (Some(sound), Some((_, _, position))) = (sell_sound, sold) {
                sim.sound_events.emit(SimSoundEvent::voc_at_for(
                    rules.sound_name(&sound),
                    Some([owner, owner]),
                    &position,
                ));
            }
        } else if rules.general.sell_sound.is_some() {
            // VocClass::PlayGlobal(SellSound) for that player: the same
            // global cue a wall sale plays.
            sim.sound_events
                .emit(SimSoundEvent::WallSold { receiver: owner });
        }
    }
    let Some(refund) = techno_refund(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) else {
        return false;
    };
    let sale_witness = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| crate::sim::world::entity_object_type(&sim.interner, entity, rules))
        .and_then(|object| rules.type_handle(&object.id))
        .and_then(|handle| i32::try_from(handle.0).ok())
        .and_then(|product_type| {
            sim.houses
                .index_of(owner)
                .and_then(|index| u32::try_from(index).ok())
                .map(|house| (house, product_type))
        });
    crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
    if let Some((house, product_type)) = sale_witness {
        raise_sale_events(
            sim,
            rules,
            context.effects(),
            id,
            house,
            product_type,
            refund,
            1,
        );
    }
    sim.stun(id, context.reborrow());
    sim.techno_limbo_with_context(id, context.reborrow());
    sim.uninit_with_context(id, context);
    true
}

/// `FootClass::CanBeSold @ 0x004D9E70` (vt+0x98), which the sell cursor asks
/// of the player's object (`DisplayClass::DetermineAction 0x006929F2`): a
/// Unit or Aircraft whose first radio contact is a Building that sells units
/// and which stands within 0x80 leptons of it (Sqrt_Approx, ftol), else
/// `ObjectClass::CanBeSold @ 0x005F42C0`, false. Ares 3.0 replaces the stock
/// `UnitRepair=` test with `UnitSell.Get(UnitRepair)` and the type's
/// `Unsellable.Get([General] UnitsUnsellable)` (FootClass_CanBeSold_SellUnit
/// 10048FD0, hook 0x4D9EBD), and measures to the building's dock coordinate
/// for this object (GetDockCoords vt+0xA8) in place of its centre
/// (FootClass_CanBeSold_Dock 1005CA30, hook 0x4D9EE1). Only Ares asks it:
/// stock DetermineAction answers NoSell for every Foot (`0x00692AFE`), so
/// its callers ask it only while Ares plays.
pub fn foot_can_be_sold(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return false;
    };
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Aircraft
    ) {
        return false;
    }
    let Some(depot_id) = entity.seldom.radio_contacts.slot(0) else {
        return false;
    };
    if !player_unit_sale_type_admits(entities, interner, rules, id, depot_id) {
        return false;
    }
    let terrain = resolved_terrain;
    let Some(dock) = crate::sim::movement::building_dock_coordinate(
        entities,
        depot_id,
        Some(id),
        terrain,
        rules,
        interner,
    ) else {
        return false;
    };
    let at =
        crate::sim::movement::ground_pose::object_get_coords(entity, status.on_bridge(), terrain);
    crate::util::native_x87::distance_3d_leptons([at.x, at.y, at.z], [dock.x, dock.y, dock.z])
        < 0x80
}

/// The SellUnit cursor's type test ([`foot_can_be_sold`] of its radio
/// contact), which VERA also asks at the SELL receiver's unit arm of the
/// Building in the object's cell: that building is a Building
/// (`0x004D9EA4..0x004D9EAE`) whose type sells units, and the object's type
/// is not Unsellable (Ares 3.0 FootClass_CanBeSold_SellUnit 10048FD0, hook
/// 0x4D9EBD, resuming at `0x004D9EC9`: `UnitSell.Get(UnitRepair)` and
/// `Unsellable.Get([General] UnitsUnsellable)`). The native receiver
/// (`EventClass::Execute 0x004C6F5A..0x004C6F96`) sells an alive own Unit or
/// Aircraft whose coordinate's cell holds any Building (Map `0x00565730`,
/// `CellClass::Cell_Building 0x0047C520`) and asks neither type, so a SELL
/// that skipped the cursor (a replayed or synchronized record, a delegated
/// FullControl command) could sell an `Unsellable` unit (retail `SMIN`, the
/// Slave Miner), or a harvester or aircraft on a building that sells no
/// units. The receiver does not ask the radio contact and the distance to
/// the dock again: they can change between the click and the event.
pub fn player_unit_sale_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    building_id: u64,
) -> bool {
    let (Some(object), Some(building_type)) = (
        entities
            .get(id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
        entities
            .get(building_id)
            .filter(|building| building.category().is_structure())
            .and_then(|building| interner.object_type(building.type_ref(), rules)),
    ) else {
        return false;
    };
    building_type
        .building_type_ext()
        .unit_sell(building_type.unit_repair)
        && !object
            .techno_combat()
            .unsellable(rules.ares_general().units_unsellable())
}

/// Who orders a sale; `BuildingClass::Sell_Back @ 0x00447110` reads its
/// control argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellOrder {
    /// The SELL event's control -1 (`EventClass::Execute 0x004C6F9C`): the
    /// player's sell cursor.
    Player,
    /// The player's undeploy order: VERA's stand-in for the retail undeploy
    /// click (`BuildingClass::Active_Click_With 0x004436F0`), whose SELL event
    /// follows the event that sets the building's ArchiveTarget.
    Undeploy,
    /// VERA authorizes this player's order on an AI House through FullControl.
    DelegatedRedeploy { explicit: bool },
    /// Control 1: the computer's low-credit sale
    /// (`BuildingClass::UpdateRepairAndPower 0x0045080D`) or captured-building
    /// sale (`BuildingClass::ChangeOwner 0x00449368`).
    Computer,
}

/// Building ChangeOwner's capture-sale tail (4492D7..449368), after its
/// factory callbacks. Outside campaign, a computer owner sells a building
/// constructed for another non-passive House. Recapture by its constructor
/// House and capture of neutral tech structures leave the building in place.
pub(crate) fn sell_after_owner_change(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !sim.session.rule_policy().uses_ai_economy() {
        return;
    }
    let Some(building) = sim
        .substrate
        .entities
        .get(id)
        .filter(|entity| entity.category().is_structure())
    else {
        return;
    };
    let owner = building.owner();
    let initial_owner = building.initial_owner();
    if owner == initial_owner
        || sim.houses.get(&owner).is_none_or(|house| {
            house.uses_player_economy_or_combat_rules(sim.session.rule_policy())
        })
        || sim
            .houses
            .get(&initial_owner)
            .is_none_or(|house| house.multiplay_passive())
    {
        return;
    }

    loop {
        let Some(building) = sim.substrate.entities.get(id) else {
            return;
        };
        let upgrades = building.building_upgrades();
        //44930C/44935E test the signed byte: only positive levels loop.
        if upgrades.count() <= 0 {
            break;
        }
        let upgrade = usize::try_from(i32::from(upgrades.count()) - 1)
            .ok()
            .and_then(|slot| upgrades.types().get(slot))
            .copied()
            .flatten()
            .and_then(|kind| sim.object_type(kind, rules));
        let (Some(upgrade), Some(house), Some(factors)) = (
            upgrade,
            sim.houses.get(&owner),
            upgrade.map(|upgrade| sim.houses[&owner].cost_factors_for(upgrade)),
        ) else {
            // Native dereferences a malformed top slot. Keep it intact,
            // without refunding it or starting the host's sale.
            return;
        };
        // 449310..44935D: type GetRefund(owner,1), GiveMoney, then
        // RemoveLastUpgrade451690 and the owner's power/radar dirty bytes.
        // Unlike Selling stage0, this constructs no temporary upgrade object.
        let refund = type_refund(
            rules,
            upgrade,
            house,
            &factors,
            sim.session.rule_policy(),
            true,
        );
        crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
        let _ = power_down_building_upgrade(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.expiry_listeners,
            &mut sim.alpha_shapes,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, owner, true);
    }
    // Literal1 keeps Sell_Back's existing Selling/C4 and Buildup gates.
    let _ = sell_back(sim, rules, id, SellOrder::Computer, registry, frame_effects);
}

/// What [`sell_back`] reads before any of its effects
/// (`0x00447110..0x004471C5`): the building's owner, its bound Buildup
/// (`+0x6E9`), `FirestormWall=` (`Type+0x16C0`), whether it is Selling
/// (Get_Mission, `vt+0x184`: the current mission, else the queued one) and
/// its planted C4 (`+0x6DF`). `None` for an object that is not a building.
#[derive(Debug, Clone, Copy)]
struct SellBackGates {
    owner: InternedId,
    buildup: bool,
    firestorm_wall: bool,
    selling: bool,
    c4: bool,
}

impl SellBackGates {
    fn read(
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        id: u64,
    ) -> Option<Self> {
        let (entity, hot) = entities.get_with_hot(id)?;
        if !entity.category().is_structure() {
            return None;
        }
        let type_id = interner.resolve(entity.type_ref());
        Some(Self {
            owner: entity.owner(),
            buildup: rules.has_buildup(type_id),
            firestorm_wall: rules
                .object(type_id)
                .is_some_and(|object| object.firestorm_wall),
            selling: hot.mission().effective().known() == Some(MissionType::Selling),
            c4: entity.building.pending_c4_detonation.pending().is_some(),
        })
    }

    /// Whether [`sell_back`] takes `order`: its answer, decided by these
    /// reads alone and only here ([`leave_sell_back`] answers with it
    /// before the call). Without a Buildup only a `FirestormWall=` type
    /// takes it (also when Ares's sale bomb destroys it first); the
    /// computer's order stands down while Selling or carrying C4.
    fn takes(self, order: SellOrder) -> bool {
        if !self.buildup {
            return self.firestorm_wall;
        }
        !(order == SellOrder::Computer && (self.c4 || self.selling))
    }
}

/// Answer `Sell_Back` with `order` on the building `id` now and leave the
/// call itself for the world caller
/// ([`crate::sim::world::CallFollowUp::SellBack`]), which makes it right
/// after this caller returns: its answer comes from the reads it makes
/// before any effect ([`SellBackGates::takes`]). The call is left even when
/// the answer is no: under Ares the Hospital/Armory kick-out and the Prism
/// removal come first. `then_repair`: the caller's repair step follows the
/// sale (`UpdateRepairAndPower`, `0x0045080D` -> `0x00450813`). Nothing is
/// left for an object that is not a building, which Sell_Back refuses
/// before its effects.
pub(crate) fn leave_sell_back(
    entities: &EntityStore,
    call_follow_ups: &mut crate::sim::world::CallFollowUps,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    order: SellOrder,
    registry: bool,
    then_repair: bool,
) -> Option<bool> {
    let gates = SellBackGates::read(entities, interner, rules, id)?;
    call_follow_ups.push(crate::sim::world::CallFollowUp::SellBack {
        id,
        order,
        registry,
        then_repair,
    });
    Some(gates.takes(order))
}

/// `BuildingClass::Sell_Back @ 0x00447110` (vt+0x1A0). A building whose
/// Buildup SHP is bound (`+0x6E9`) sells: a player's order starts the
/// Selling mission unless the building is already on it; the computer's
/// order also stands down while the building is Selling or carries planted
/// C4 (`+0x6DF`). Each accepted order clicks for the owner's player
/// (`VocClass::PlayAtPos 0x00750920` with `[AudioVisual] GenericClick=`,
/// behind `HouseClass::IsHumanPlayer @ 0x0050B6F0`; the app applies that
/// gate). Without a Buildup only a `FirestormWall=` type (`Type+0x16C0`)
/// takes the order (`0x004471C5`): it leaves the map (`vt+0xD4`) and is
/// uninitialised (`vt+0xF8`) at once, with no click or refund (the branch
/// computes Cost_Of `Type vt+0x84` and asks `0x0050B730`, and discards
/// both). Returns whether the order was taken.
pub fn sell_back(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    order: SellOrder,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(gates) = SellBackGates::read(&sim.substrate.entities, &sim.interner, rules, id) else {
        return false;
    };
    let takes = gates.takes(order);
    // Ares BuildingClass_Sell_PrismForward (10016970, hook 0x447113) first
    // kicks out a Hospital's or Armory's first passenger
    // (BuildingExt::KickOutHospitalArmory 10012920), then takes the
    // building out of its Prism network, on every order.
    if rules.ares_form() {
        ares_kick_out_hospital_armory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        sim.substrate.ares_prism_remove_from_network(id, true);
    }
    if !gates.buildup {
        // Ares BuildingClass_Sell_DetonateNoBuildup (hook 0x4471D5) before
        // the wall's removal; a wall its blast destroys is not removed twice.
        let mut destroyed = false;
        if rules.ares_form() && gates.firestorm_wall {
            if bomb_detonates_on_sell(&sim.bombs, &sim.interner, id, rules) {
                sim.bomb_detonate(id, rules, registry, frame_effects);
            }
            destroyed = !sim.substrate.entities.is_object_alive(id);
        }
        if gates.firestorm_wall && !destroyed {
            let mut context = UninitContext::new(rules).with_effects(frame_effects);
            let _ = sim.techno_limbo_with_context(id, context.reborrow());
            sim.uninit_with_context(id, context);
        }
        return takes;
    }
    // The computer's order stands down while Selling or carrying C4.
    if !takes {
        return false;
    }
    if !gates.selling {
        let explicit = matches!(
            order,
            SellOrder::Undeploy | SellOrder::DelegatedRedeploy { explicit: true }
        );
        let mut route = BuildingDown::commenced(sim.session.binary_frame() as i32, explicit);
        if matches!(order, SellOrder::DelegatedRedeploy { .. }) {
            route = route.with_delegated_owner(gates.owner);
        }
        begin_selling(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            rules,
            id,
            route,
        );
    }
    sim.sound_events
        .emit(SimSoundEvent::SellClick { owner: gates.owner });
    true
}

/// `Queue_Mission(Selling, 0)` then Commence (Sell_Back,
/// `0x0044717D..0x00447185`, with literal mission `0x13`): the
/// building leaves its mission for Selling, whose visits start the next
/// frame. The route records the admitted order for later Selling visits.
/// A building already Selling keeps its sale (Queue_Mission refuses
/// while Selling). A repair runs on until the first visit stops it
/// (`ToggleRepair(0)`, `0x00449C41`): the computer's order at `0x0045080D`
/// falls through to that frame's repair step (`0x00450813`).
pub(crate) fn begin_selling(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    route: BuildingDown,
) {
    let now = binary_frame;
    let selling = MissionId::from_known(MissionType::Selling);
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
    if mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        selling,
        0,
        now,
        &readiness,
    )
    .is_err()
        || substrate.mission_commence_exact(id, now).is_err()
    {
        return;
    }
    let Some(type_id) = substrate
        .entities
        .get(id)
        .map(|entity| interner.resolve(entity.type_ref()))
    else {
        return;
    };
    let control = rules.buildup_control(type_id);
    let sell_rate = rules.ares_form().then(|| rules.buildup_sell_rate(type_id));
    let Some((entity, mission)) = substrate.entities.get_mut_with_mission(id) else {
        return;
    };
    if mission.current() != selling {
        return;
    }
    entity.bind_building_construction_control(control);
    if let Some(sell_rate) = sell_rate {
        entity.bind_building_sell_rate(sell_rate);
    }
    entity.install_building_down(route);
    // VERA improvement (`[General] StopSoldGattlingSound=`, default true) and
    // NPatch (NPExt item 73, #2970): the sale takes the Selling mission now,
    // so release the gattling report loop immediately instead of waiting for
    // stage 2's limbo.
    if rules.npatch_fixes() || rules.general.stop_sold_gattling_sound {
        gattling_stop_sale_loop(&mut substrate.entities, sounds, id);
    }
}

/// VERA checks at the SELL receiver the types the player's two SELL producers
/// send SELL for, which the native receiver (`EventClass::Execute
/// 0x004C6F12`) never rechecks: a SELL event that skipped them (a replayed
/// native record, a synchronized record, a delegated FullControl command, a
/// captured object) cannot sell an `Unsellable=yes` building. The sell cursor
/// refuses an `Unsellable=` type ([`can_sell_building`], type `+0x1579`); a
/// ground click sends SELL for any `UndeploysInto=` type with no such test
/// (`BuildingClass::Active_Click_With_Cell`, `0x004437AD..0x004437F0`), which
/// is how a deployed Slave Miner (retail `YAREFN`, `Unsellable=yes`) packs up.
/// Such a building converts instead of being sold, except a Construction Yard
/// the redeploy gates refuse (`qualifying_undeploy`): a mod's `Unsellable=yes`
/// yard still sells on a SELL that skipped the producers, as in gamemd.
pub fn player_sell_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.category().is_structure()
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| !object.unsellable || undeploys(rules, object))
    })
}

/// `BuildingClass::CanSell @ 0x004494C0` (vt+0x98), which the sell cursor
/// asks of the local player's building (`DisplayClass::DetermineAction
/// 0x006929F2`): never while drained (`+0x1D0`) or for an `Unsellable=`
/// type (`+0x1579`); otherwise a building with a Buildup SHP (`+0x6E9`), out
/// of BState 0 (`+0x534`) and on neither Selling nor Construction (VERA's
/// build-up, `building_up`), or else any `FirestormWall=` type
/// (`0x00449512`; its owner test, House `+0x1FA`, reads a flag only the
/// House constructor writes, 0).
pub fn can_sell_building(
    entities: &EntityStore,
    interner: &StringInterner,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let mission = hot.mission();
    let buildup_sale = rules.has_buildup(&object.id)
        && !entity.in_construction_bstate()
        && !entity.building_up(mission)
        && !matches!(
            mission.effective().known(),
            Some(MissionType::Selling | MissionType::Construction)
        );
    let ares = rules.ares_form();
    // Ares 3.0 10017200 (hook 0x4494D2): a raided building cannot be sold.
    if ares && entity.seldom.ares.ares_raid.raided() {
        return false;
    }
    // Ares 3.0 BuildingClass_IsSellable_FirestormWall (10014A20, hook
    // 0x449518) tests `Firestorm.Wall` in place of `FirestormWall=`, then
    // the stock owner test (`0x00449522`): only while its House's firestorm
    // is down.
    let wall_sale = if ares {
        object.building_type_ext().firestorm_wall && !ares_firestorm.is_active(entity.owner())
    } else {
        object.firestorm_wall
    };
    entity.category().is_structure()
        && entity.drain.draining_me().is_none()
        && !object.unsellable
        && (buildup_sale || wall_sale)
}

impl crate::sim::world::Simulation {
    /// Owner delegate for callers outside the simulation crate.
    pub fn can_sell_building(&self, rules: &RuleSet, id: u64) -> bool {
        can_sell_building(
            &self.substrate.entities,
            &self.interner,
            &self.ares_firestorm,
            rules,
            id,
        )
    }
}

/// A building type's `UndeploysInto=` unit type (`Type+0x408`), resolved as
/// the type pointer is: a name no type answers undeploys into nothing.
pub(crate) fn undeploy_target<'r>(rules: &'r RuleSet, type_id: &str) -> Option<&'r str> {
    let target = rules.object(type_id)?.undeploys_into.as_deref()?;
    rules.object(target).map(|_| target)
}

pub(super) fn undeploys(rules: &RuleSet, object: &crate::rules::object_type::ObjectType) -> bool {
    undeploy_target(rules, &object.id).is_some()
}

/// UpdateAnimation's archive-less sale (`0x00451186..0x004511DF`): an
/// `UndeploysInto=` building with no ArchiveTarget completes its pack-up at
/// stage `0x17` only while its effective mission is Selling (4511C7..4511DD).
/// Phobos' `BuildingClass_AnimationAI_SellBuildup` at `0x4511D6` replaces the
/// stock `cmp [esi+F8], 0x17` with a BuildingType's `SellBuildupLength`
/// (default 23); its Continue `0x4511DF` sets the ready latch and its Skip
/// `0x4511E6` takes the ordinary path. The returned length is the stage value
/// at which the sale becomes ready; `None` marks a sale that uses the ordinary
/// end-of-sequence test.
pub(crate) fn archive_less_sale_length(
    rules: &RuleSet,
    type_id: &str,
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
) -> Option<i32> {
    (entity.building_down(mission)
        && undeploy_target(rules, type_id).is_some()
        && !sale_archive(entity, mission))
    .then(|| {
        rules
            .object(type_id)
            .map_or(23, |object| object.sell_buildup_length(rules))
    })
}

/// The building's ArchiveTarget (`+0x218`); the player's undeploy order
/// stands for the click that sets one.
fn sale_archive(
    entity: &crate::sim::game_entity::GameEntity,
    mission: crate::sim::mission::MissionCom,
) -> bool {
    entity.archive_target().is_some() || entity.sale_is_undeploy_order(mission)
}

/// Sell's undeploy test (`0x0044A8DF`, `0x0044A7CF`, `0x00449CEA`): an
/// `UndeploysInto=` building converts instead of being sold, except that a
/// Construction Yard (`+0x16B9`) converts only in a multiplayer game
/// (`0x00A8B238`) with an ArchiveTarget, a human owner
/// (`HouseClass::IsControlledByHuman @ 0x0050B730`), `MCVRedeploy`
/// (`0x00A8B320`) and no mind controller (`+0x2C0`).
fn qualifying_undeploy(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let mission = hot.mission();
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !undeploys(rules, object) {
        return false;
    }
    if !object.construction_yard {
        return true;
    }
    session.rule_policy().allows_construction_yard_redeploy()
        && sale_archive(entity, mission)
        && construction_yard_redeploy_core_gate(
            session,
            entity,
            owner_is_human(session, houses, entity.owner())
                || entity.sale_admitted_delegated_redeploy(mission),
            rules,
        )
}

/// Sell's stage-0 visit (`0x0044A8DF..0x0044ABAC`): an undeploy's
/// `DeploySound=` (`+0x56C`) at the building's Location (after its undeploy
/// voice `vt+0x36C`, Building459C20/common708E00), a Tank
/// Bunker's vehicle released (`+0x2E4`, `0x004593A0`), RUN_AWAY to every
/// contact (`0x0044AB68`) and the damage-fire anims released (`+0x5C8`,
/// `0x0044AB87..0x0044ABAA`). With upgrades, refund and scalar-delete a
/// temporary instance of the last type, then PowerDown and leave stage 0.
pub fn sell_stage_zero(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    if qualifying_undeploy(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) {
        // MissionSelling44A9DF: QueueVoice only latches. Techno6F9EBB was
        // already reached in this visit, so playback waits for its next head.
        // Select before native44AA3D HandleReturnedSlaves.
        if let Some(sound_id) = deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            id,
            true,
        ) {
            let sound_id = rules.sound_name(sound_id);
            sim.sound_events.emit(SimSoundEvent::UnitVoiceRequested {
                owner: id,
                sound_id,
            });
        }
        // `0x0044A9F9..0x0044AA38`: at the building's Location, its
        // north-west cell centre (not the foundation centre).
        let sound = sim
            .substrate
            .entities
            .get_with_status(id)
            .and_then(|(entity, status)| {
                let sound = sim
                    .object_type(entity.type_ref(), rules)?
                    .deploy_sound
                    .clone()?;
                Some((
                    sound,
                    crate::sim::movement::ground_pose::object_location(
                        entity,
                        status.on_bridge(),
                        sim.map.resolved_terrain.as_ref(),
                    ),
                ))
            });
        if let Some((sound, location)) = sound {
            let deploy_sound_id = sim.interner.intern(&sound);
            sim.sound_events.emit(SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world: location.into(),
            });
        }
        //44AA3D..44AA9F: only a different archived Cell with LandType5
        //and a SlaveManager enters the building arm. Blank goals stay literal.
        let recall = sim.entities().get(id).is_some_and(|building| {
            if sim.substrate.slave_managers.get(id).is_none() {
                return false;
            }
            let Some(crate::sim::combat::TargetKind::Cell(x, y)) = building.archive_target() else {
                return false;
            };
            let own = crate::sim::slave_manager::owner_cell(building);
            (x as i16, y as i16) != own
                && sim.map.resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    cells.land_type(cells.lookup((x as i16, y as i16))) == 5
                })
        });
        if recall {
            sim.handle_returned_slaves(id, rules, frame_effects);
        }
    }
    if sim
        .substrate
        .entities
        .get(id)
        .and_then(|building| building.bunker.occupant())
        .is_some()
    {
        crate::sim::docking::bunker_link::release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            sim.map.zone_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if let Some((owner, upgrade_type, type_id)) =
        sim.substrate.entities.get(id).and_then(|building| {
            let upgrades = building.building_upgrades();
            (upgrades.count() != 0).then(|| {
                let upgrade_type = usize::try_from(i32::from(upgrades.count()) - 1)
                    .ok()
                    .and_then(|slot| upgrades.types().get(slot))
                    .copied()
                    .flatten();
                (building.owner(), upgrade_type, building.type_ref())
            })
        })
    {
        // Steam gamemd:44AAC3..44AB03 constructs the last type, refunds it through70ADA0,
        // scalar-deletes it, then calls PowerDown451690. Reuse the shared
        // constructor/destructor transaction: ID/RNG remain spent, tracking
        // is undone synchronously, and no UnInit/loss bookkeeping runs.
        let Some(upgrade_type) = upgrade_type else {
            // Native dereferences malformed sparse/out-of-range top slots.
            // Safe residual: keep the stack and sale stage without a refund.
            return;
        };
        let Some(temporary) = sim.construct_object_limbo_at_height(
            upgrade_type,
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            return;
        };
        let refund = techno_refund(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            rules,
            temporary,
        );
        if let Some(refund) = refund {
            crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
        }
        sim.discard_constructed_limbo(temporary, rules, frame_effects);
        if refund.is_none() {
            return;
        }
        power_down_building_upgrade(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.expiry_listeners,
            &mut sim.alpha_shapes,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        //44AB0E/44AB1B: only the upgrade arm sets both dirty bytes here.
        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, owner, true);
        //44AB22..44AB36: stock calls VoxClass::PlayEVA(EVA_StructureSold)
        //for the local owner. Phobos `BuildingClass_Mi_Selling_EVASold_Plug`
        //(`Ext/Building/Hooks.Selling.cpp:104-120`) unconditionally jumps
        //past that call to SkipVoxPlay; its replacement cue is compiled out,
        //so Phobos plays no EVA line on upgrade-refund visits.
        if !rules.phobos() {
            sim.sound_events
                .emit(SimSoundEvent::StructureSold { owner, type_id });
        }
        //44AB44 calls the real Queue5B35E0, whose Selling guard rejects
        // Guard5,0. Preserve that shared decision: no forced Assign/Commence.
        // The early return bypasses44ABAC's status=1, so another visit pops
        // another upgrade until the ordinary host-sale path is reached.
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Guard),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return;
    }
    crate::sim::radio::broadcast(
        sim,
        id,
        crate::sim::radio::RadioMessage::RunAway,
        rules,
        frame_effects,
    );
    sim.clear_building_damage_fire_slots(id, rules);
}

/// Sell's stage-1 visit (`0x0044A2EE..0x0044A8DE`): OVER_OUT to every
/// contact (`vt+0x280(3)`); a building a dock still tethers after it
/// (`+0x418`) visits stage 1 again next frame. Otherwise, unless it is an
/// archive-bearing undeploy, its absorbed passengers, garrison and crew
/// leave ([`sale_survivors`]); the owner's player hears the sale
/// ([`sale_sounds`]); and stage 2 begins (`Begin_Mode(0)`). Returns whether
/// an object entered the map.
pub(crate) fn sell_stage_one(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    crate::sim::radio::broadcast_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    if sim
        .substrate
        .entities
        .get(id)
        .is_none_or(|building| building.seldom.tether.partner().is_some())
    {
        return false;
    }
    let spawned = {
        let spawned = sale_survivors(sim, rules, registry, id, frame_effects);
        sale_sounds(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            rules,
            id,
        );
        spawned
    };
    let now = sim.session.binary_frame() as i32;
    if let Some((building, mut hot)) = sim.substrate.entities.hot_slot_mut(id) {
        let mission = hot.mission();
        let mut status = mission.handler_state();
        if building.building_down(mission) {
            // Ares 3.0 BuildingClass_Mi_Selling_Crew (1005C530, hook
            // 0x44A8A2): the building remembers that its survivors are out
            // (NoSurvivor), so its death during the pack-up spawns none.
            if rules.marks_sold_building_survivors_out() {
                building.building.no_survivor.mark();
            }
            building.begin_building_pack_up_stage_two(hot.stage_mut(), mission, &mut status, now);
        }
        hot.mission_mut().set_handler_state(status);
    }
    spawned
}

/// Stage 1's survivors (`0x0044A309..0x0044A7A3`), which an
/// `UndeploysInto=` building with an ArchiveTarget skips: the survivor count
/// (`vt+0x2D0`, How_Many_Survivors) taken first, then the absorbed
/// passengers over the occupy list (`vt+0x108`), the garrison (SellBuilding
/// `0x00457DE0` when occupied) and the crew (`sim::crew_survival`). The
/// building is alive, so NoSurvivor (`+0x6E0`, written by DestructionEffects
/// and, with Ares, after these survivors by [`sell_stage_one`]) is clear.
fn sale_survivors(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((skip, cells)) = sim
        .substrate
        .entities
        .get_with_hot(id)
        .and_then(|(entity, hot)| {
            let object = sim.object_type(entity.type_ref(), rules)?;
            Some((
                sale_archive(entity, hot.mission()) && undeploys(rules, object),
                crate::sim::crew_survival::foundation_cells(
                    entity.position.rx(),
                    entity.position.ry(),
                    &object.foundation,
                )
                .collect::<Vec<_>>(),
            ))
        })
    else {
        return false;
    };
    if skip {
        return false;
    }
    // Both read NoSurvivor (`0x0044A4CA`, How_Many_Survivors), clear on a
    // building alive to sell.
    let count = building_survivor_count(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    );
    // Ares 3.0 100173E0 (hook 0x44A37F), before the absorbed passengers: a
    // sold last tunnel entrance puts its owner's network out
    // (`sim::ares_tunnel`).
    if rules.ares_form() {
        sim.ares_sell_tunnel(id, rules, registry, frame_effects);
    }
    let passengers = sim.eject_absorbed_passengers(rules, registry, id, None, frame_effects);
    let garrison = crate::sim::passenger::garrison_eject::sell_building_occupants(
        sim,
        rules,
        id,
        crate::sim::passenger::garrison_eject::GarrisonEjectMode::PlayerSell,
        frame_effects,
    );
    let crew = sim.spawn_sale_crew(rules, registry, id, count, &cells, frame_effects);
    passengers > 0 || garrison > 0 || crew
}

/// Stage 1's sounds (`0x0044A7A9..0x0044A899`) for the owner's player (the
/// app applies `HouseClass::IsHumanPlayer @ 0x0050B6F0`): `[AudioVisual]
/// SellSound=` unless the building converts, then the type's
/// `PackupSound=`, both at its Location (`VocClass::PlayAt @ 0x007509E0`). An
/// `UndeploysInto=` type on a 1x1 foundation plays neither (`vt+0x80`,
/// `0x00465D40`); Phobos `ConsideredVehicle=` replaces that answer, so the
/// gate reads [`crate::rules::object_type::ObjectType::is_1x1_with_undeploy`].
/// Phobos `BuildingClass_Mi_Selling_PlaySellSound` (hook `0x44A7CF`,
/// `Ext/Building/Hooks.Selling.cpp:81-94`) replaces the sell cue with the
/// type's `SellSound` (falling back to the global, explicit `none` as `-1`)
/// at the same Location.
fn sale_sounds(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some((owner, position, one_cell_undeploy, sell_sound, packup)) =
        entities.get(id).and_then(|entity| {
            let object = interner.object_type(entity.type_ref(), rules)?;
            let sell_sound = if rules.phobos() {
                match object.phobos_sell_sound() {
                    Some(Some(name)) => Some(name.to_owned()),
                    Some(None) => None,
                    None => rules.general.sell_sound.clone(),
                }
            } else {
                rules.general.sell_sound.clone()
            };
            Some((
                entity.owner(),
                entity.position,
                object.is_1x1_with_undeploy(),
                sell_sound,
                object.packup_sound.as_deref(),
            ))
        })
    else {
        return;
    };
    if one_cell_undeploy {
        return;
    }
    let audible_to = Some([owner, owner]);
    if !qualifying_undeploy(entities, interner, session, houses, rules, id)
        && let Some(sound) = sell_sound.as_deref()
    {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &position,
        ));
    }
    if let Some(sound) = packup {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &position,
        ));
    }
}

/// The stage-2 visit that finds `+0x6DD` (`0x00449CA7`): the building's
/// target cleared (`vt+0x3C8(0)`, `0x00443B90` on Selling), `EVA_StructureSold`
/// for the owner's player unless it undeploys (`+0x41A`, `0x00449CE5`; Phobos
/// `BuildingClass_Mi_Selling_EVASold_UndeploysInto` plays the type's
/// `EVA.Sold` when `!ArchiveTarget || !UndeploysInto`, which also covers a
/// conyard sold instead of redeployed), then the conversion into its
/// `UndeploysInto=` unit ([`Simulation::finish_undeploy`]) or the sale
/// (`0x0044A1E8`): suppress the building loss and call RecordKill(NULL), then
/// light off (`+0x614`), the refund credited to the post-callback owner
/// ([`type_refund`], `full` clear, before Limbo), then Limbo and UnInit.
/// Returns whether a unit entered the map.
pub(crate) fn sell_complete(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((owner, undeploys, archive_target_empty, type_id)) =
        sim.substrate.entities.get(id).and_then(|entity| {
            let object = sim.object_type(entity.type_ref(), rules)?;
            Some((
                entity.owner(),
                undeploys(rules, object),
                entity.archive_target().is_none(),
                entity.type_ref(),
            ))
        })
    else {
        return false;
    };
    //449CB1 requests the House strip recheck before target/audio/conversion.
    sim.houses.request_house_tech_tree_recheck(owner);
    let _ = sim.assign_target_represented(id, None, rules, frame_effects);
    if !undeploys || (rules.phobos() && archive_target_empty) {
        sim.sound_events
            .emit(SimSoundEvent::StructureSold { owner, type_id });
    }
    if qualifying_undeploy(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) {
        sim.finish_undeploy(id, rules, registry, frame_effects);
        return true;
    }
    let mut context = UninitContext::new(rules).with_effects(frame_effects);
    let Some(building) = sim.substrate.entities.get_mut(id) else {
        return false;
    };
    //44A1EF precedes virtual E0(NULL) at44A1F9. Synchronous Tag callbacks
    // may change the owner, detach the Tag or remove the receiver. The
    // retained sentinel also applies to their nested accounting callbacks.
    building.suppress_building_sale_loss();
    // A sale is no death: no Wasm module `FatalDamage`.
    sim.record_the_kill(
        id,
        KillSource::Techno(None),
        KillCallback::Settled { warhead: -1 },
        context.reborrow(),
    );
    // Ares BuildingClass_Mi_Selling_DetonatePostBuildup (hook 0x44A1FF),
    // after vt+0xE0. RESIDUAL: a blast that destroys the building ends the
    // sale with no refund; native runs the refund and UnInit on it.
    if rules.ares_form() {
        if bomb_detonates_on_sell(&sim.bombs, &sim.interner, id, rules) {
            sim.bomb_detonate(id, rules, registry, context.effects());
        }
        if !sim.substrate.entities.is_object_alive(id) {
            return false;
        }
    }
    sim.lighting_sources.set_building_light_active(id, false);
    //44A215 queries the live receiver's refund;44A21B re-reads its owner.
    // Pending removal is not an Alive/health gate: the retained receiver's
    // current payload remains readable until its store removal commits.
    if let Some(refund) = techno_refund(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) && let Some(owner) = sim.substrate.entities.get(id).map(|entity| entity.owner())
    {
        // Add_Credits (`0x0044A222`).
        crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
        let product_type = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| crate::sim::world::entity_object_type(&sim.interner, entity, rules))
            .and_then(|object| rules.type_handle(&object.id))
            .and_then(|handle| i32::try_from(handle.0).ok());
        let house = sim
            .houses
            .index_of(owner)
            .and_then(|index| u32::try_from(index).ok());
        if let (Some(house), Some(product_type)) = (house, product_type) {
            // The StandardPlayer `Sold`/`SaleRefund` facts are published at
            // the exact Add_Credits site, while the sold receiver is still
            // the live building; later limbo/uninit cannot re-time them.
            raise_sale_events(
                sim,
                rules,
                context.effects(),
                id,
                house,
                product_type,
                refund,
                0,
            );
        }
    }
    //44A22C explicitly enters BuildingLimbo before44A28C UnInit. Its
    // Detach/HouseAbandon and post-Limbo queue callback must observe this
    // phase, before UnInit's earlier PointerExpired/Alive cleanup.
    sim.techno_limbo_with_context(id, context.reborrow());
    // When the money takes its Ares form (`RuleSet::ares_form`): the store
    // payout `0x0044A232..0x0044A285` through Ares' GiveTiberium
    // (`10024290`, `sim::ares_tiberium_storage`).
    if rules.ares_form() {
        ares_sale_storage_payout(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            id,
            rules,
        );
    }
    sim.uninit_with_context(id, context);
    false
}

/// A player's sale ([`sell_back`]) run to its end at once, for fixtures
/// without frames: the next frame's operational visit and its dispatcher
/// (`Simulation::visit_building_operational_for_test`: a Psychic Tower frees
/// its captives), then the stage-0, stage-1 and completing visits. As in play,
/// only a type with a Buildup control sells. Returns whether the sale
/// completed.
#[cfg(any(test, feature = "test-support"))]
pub fn sell_building_now_for_test(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    if !sell_back(
        sim,
        rules,
        id,
        SellOrder::Player,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ) || sim
        .substrate
        .entities
        .get_with_hot(id)
        .is_none_or(|(building, hot)| !building.building_down(hot.mission()))
    {
        return false;
    }
    // This test-only immediate sale fixture has no resident overlay table.
    sim.visit_building_operational_for_test(
        id,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    // This fixture deliberately has no frame scheduler. Visit stage zero
    // through its real owner until upgrades are drained, then once for the
    // host. Calling the live visitor here would wait for its next-frame timer
    // instead of providing this fixture's documented immediate sale.
    loop {
        let Some(before) = sim
            .substrate
            .entities
            .get(id)
            .map(|building| building.building_upgrades().count())
        else {
            return false;
        };
        sell_stage_zero(
            sim,
            rules,
            id,
            &mut crate::sim::world::FrameEffects::default(),
        );
        if before == 0 {
            break;
        }
        if sim
            .substrate
            .entities
            .get(id)
            .is_none_or(|building| building.building_upgrades().count() >= before)
        {
            return false;
        }
    }
    sell_stage_one(
        sim,
        rules,
        None,
        id,
        &mut crate::sim::world::FrameEffects::default(),
    );
    if sim
        .substrate
        .entities
        .mission(id)
        .is_none_or(|mission| mission.handler_state() < 2)
    {
        return false;
    }
    sell_complete(
        sim,
        rules,
        None,
        id,
        &mut crate::sim::world::FrameEffects::default(),
    );
    true
}

#[cfg(all(test, tests_sim_production))]
mod considered_vehicle_sale_sound_tests {
    use super::sale_sounds;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::Simulation;

    fn rules() -> RuleSet {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nSellSound=SELL\n\
             [BuildingTypes]\n0=YESBLD\n1=NOBLD\n2=TYPECUE\n3=SILENCE\n4=PLAINBLD\n\
             [VehicleTypes]\n0=TANK\n\
             [YESBLD]\nStrength=750\nPackupSound=PACK\n\
             ConsideredVehicle=yes\n\
             [NOBLD]\nStrength=750\nPackupSound=PACK\n\
             UndeploysInto=TANK\nConsideredVehicle=no\n\
             [TYPECUE]\nStrength=750\nSellSound=TYPE_SELL\n\
             [SILENCE]\nStrength=750\nSellSound=none\n\
             [PLAINBLD]\nStrength=750\n\
             [TANK]\nStrength=100\n",
        );
        let art = IniFile::from_str(
            "[YESBLD]\nFoundation=2x2\n[NOBLD]\nFoundation=1x1\n\
             [TYPECUE]\nFoundation=1x1\n[SILENCE]\nFoundation=1x1\n\
             [PLAINBLD]\nFoundation=1x1\n",
        );
        RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
            &ini,
            &art,
            &["SELL", "PACK", "TYPE_SELL"],
        )
        .expect("rules read")
    }

    fn insert(sim: &mut Simulation, id: u64, type_id: &str) {
        let owner = sim.intern("me");
        let mut entity = GameEntity::test_default_of_category(
            id,
            type_id,
            "me",
            10,
            10,
            EntityCategory::Structure,
        );
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(sim.intern(type_id));
        sim.substrate.entities.insert(entity);
    }

    /// Sell's stage-1 sound block (`0x0044A7A9..0x0044A899`) reads
    /// `0x00465D40`: a considered vehicle plays neither sound, and
    /// `ConsideredVehicle=no` restores the stock non-vehicle path.
    #[test]
    fn considered_vehicle_controls_sale_sounds() {
        let rules = rules();
        let mut yes = Simulation::new();
        insert(&mut yes, 1, "YESBLD");
        sale_sounds(
            &yes.substrate.entities,
            &yes.interner,
            &yes.session,
            &mut yes.sound_events,
            &yes.houses,
            &rules,
            1,
        );
        assert_eq!(yes.sound_events.iter().count(), 0);

        let mut no = Simulation::new();
        insert(&mut no, 1, "NOBLD");
        sale_sounds(
            &no.substrate.entities,
            &no.interner,
            &no.session,
            &mut no.sound_events,
            &no.houses,
            &rules,
            1,
        );
        assert_eq!(
            no.sound_events.iter().count(),
            1,
            "the pack-up sound plays once, without the sell sound"
        );
    }

    /// Phobos `BuildingClass_Mi_Selling_PlaySellSound` (hook `0x44A7CF`,
    /// `Ext/Building/Hooks.Selling.cpp:81-94`): the building plays its type's
    /// `SellSound` at its Location, an explicit `none` is silent, and an
    /// unset key keeps `[AudioVisual] SellSound=`.
    #[test]
    fn phobos_sell_sound_overrides_building_cue_and_none_silences() {
        let rules = rules();
        for (type_id, expected) in [
            ("TYPECUE", Some("TYPE_SELL")),
            ("SILENCE", None),
            ("PLAINBLD", Some("SELL")),
        ] {
            let mut sim = Simulation::new();
            insert(&mut sim, 1, type_id);
            let owner = sim.intern("me");
            sale_sounds(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &mut sim.sound_events,
                &sim.houses,
                &rules,
                1,
            );
            let events: Vec<_> = sim.sound_events.iter().collect();
            match expected {
                Some(name) => assert!(
                    events.len() == 1
                        && matches!(
                            events[0],
                            super::SimSoundEvent::VocAt {
                                sound_id,
                                audible_to: Some([first, second]),
                                ..
                            } if sound_id.name_in(&rules) == name
                                && *first == owner
                                && *second == owner
                        ),
                    "{type_id} wants {name}: {events:?}"
                ),
                None => assert!(
                    events.is_empty(),
                    "{type_id} is silenced by none: {events:?}"
                ),
            }
        }
    }
}
