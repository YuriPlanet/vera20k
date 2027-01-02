//! Interpret ordered simulation sound events for the local listener.
//!
//! Owns app-side cue selection, spatial projection and ordered event expansion.
//! Simulation admission predicates remain in sim; device playback remains in audio.
//! This boundary can be exercised without constructing an AppState or audio device.

use super::eva_producers;
use crate::audio::events::{GameSoundEvent, SoundEventQueue, SoundSource};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::{ClientWorld, SimSoundEvent, Simulation};

#[cfg(all(test, tests_app_match))]
#[path = "bridge_child_sound_tests.rs"]
mod bridge_child_sound_tests;

/// Adapt the Simulation-owned normal Select voice request to the existing
/// audio event queue. Its Main RNG admission and draw belong to Simulation;
/// device playback and pending voice replacement remain in audio.
pub fn selection_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {
    let sound_id = sim.selection_voice_request(rules, entity_id, voices_enabled)?;
    Some(GameSoundEvent::UnitSelected {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

/// QueueMegaMission6FFD42's default command acknowledgement. Simulation
/// owns the ordered-list Main draw and QueueVoice708D90 admission; the
/// existing unit voice queue owns pending replacement and eventual playback.
pub fn default_order_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {
    let sound_id = sim.order_voice_request(
        rules,
        entity_id,
        "VoiceSpecialAttack",
        target,
        voices_enabled,
    )?;
    Some(GameSoundEvent::UnitMoveOrder {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

/// ClickedMission's Unload arm (`0x006FFD3A`): VoiceDeploy through its one
/// owner (`TechnoClass::VoiceDeploy @ 0x00708E00`, the Building override
/// `0x00459C20` included). A Building's garrison or absorber self-unload
/// reaches it too (`BuildingClass::ClickedAction_Object @ 0x004434F2..
/// 0x00443562`); its factory arm queues an event instead and stays silent.
pub fn deploy_order_voice_event(
    sim: &mut Simulation,
    rules: &RuleSet,
    entity_id: u64,
    voices_enabled: bool,
) -> Option<GameSoundEvent> {
    // ClickedMission tests the selection-voice latch before it calls
    // VoiceDeploy, so muted voices leave Techno+0x4F8 alone.
    if !voices_enabled {
        return None;
    }
    let sound_id = sim.deploy_voice_request(rules, entity_id, true)?;
    Some(GameSoundEvent::UnitVoiceRequested {
        speaker_id: entity_id,
        sound_id: rules.sound_name(sound_id),
    })
}

/// Collect one VERA-only accessibility row on an arm whose EVA voice has
/// already been admitted. `label` selects the VERA i18n template; `type_id`
/// is the sim's resolved object type, never a lookup or a guess. A disabled
/// switch passes `None`, so no row and no name lookup follows.
fn collect_eva_object(
    hud_text: &mut Option<&mut Vec<crate::app::match_runtime::hud_message::HudMessage>>,
    label: &'static str,
    type_id: crate::sim::intern::InternedId,
) {
    if let Some(messages) = hud_text.as_deref_mut() {
        messages.push(
            crate::app::match_runtime::hud_message::HudMessage::EvaObjectLine { label, type_id },
        );
    }
}

/// The text-only counterpart of [`collect_eva_object`], for alerts whose sim
/// event carries no subject type (base/harvester under attack, ally under
/// attack, infiltration). Same gate: a disabled switch passes `None`, so no
/// row is collected at all.
fn collect_eva_text(
    hud_text: &mut Option<&mut Vec<crate::app::match_runtime::hud_message::HudMessage>>,
    label: &'static str,
) {
    if let Some(messages) = hud_text.as_deref_mut() {
        messages.push(crate::app::match_runtime::hud_message::HudMessage::EvaTextLine { label });
    }
}

/// Append each already-admitted event in producer order, including multi-cue
/// events. Simulation owns feedback admission and its Main draws at damage
/// time; this adapter never advances a random stream.
///
/// `admit_radar` is the local client's `CreateRadarEvent @ 0x0065FA70`. Caller
/// admission can already belong to the producer: `StructureAbandoned` carries
/// the simulation's `House50B6F0` admission. Other arms test the owner before
/// calling `admit_radar`: an arm whose native sites call
/// `HouseClass::IsHumanPlayer @ 0x0050B6F0` asks the sim's port
/// ([`Simulation::house_is_human_player`]), which in a campaign also accepts a
/// `PlayerControl=` house such as ALL01's Alliance; an arm whose sites compare
/// PlayerPtr asks [`owner_is_local`]. Each reached request calls `admit_radar`
/// at most once, in producer order; its result gates the caller's EVA line.
/// That ordering belongs to the caller, not to radar events.
///
/// RESIDUAL: four events are fed by both kinds of site and keep the PlayerPtr
/// test: CannotDeployHere (IsHumanPlayer in `UnitClass::Deploy` `0x007394E6`,
/// after the `DeploysInto=` building refuses the cell), UnderAttack (building
/// arm `0x004F9407`), HouseEva (Robot Tank, GoOnline / GoOffline, crate
/// upgrades) and Repairing (ToggleRepair `0x004470A4`). Trigger: a campaign
/// `PlayerControl=` house
/// that is not the player owns a building, a `DeploysInto=` unit or a Robot
/// Tank, or picks up a crate; effect: that line stays silent, except that
/// such a house's building that lists the player as an ally gives the ally
/// line where native gives the base line (`0x004F9411..0x004F9429`). No retail
/// campaign reaches it. Only ALL01 (Alliance: two ORCA teams; British:
/// nothing), ALL03 (Alliance: nothing) and SOV04 (Germans: RMNV infantry and a
/// SHAD transport with no `DeploysInto=`) have such a house; no map gives one
/// an object by placement, TeamType, Change House (actions 14 and 36) or
/// Create Building (125). Of these maps only ALL03 places crates (action 108).
///
/// `hud_text` collects VERA's optional detailed EVA text rows on the same
/// arms that admit the voice, so text and voice share every gate; `None`
/// (the switch off, tests, child bridges) builds no row.
pub fn dispatch_sim_sound_events(
    events: impl IntoIterator<Item = SimSoundEvent>,
    sim: ClientWorld<'_>,
    rules: &RuleSet,
    local_owner_name: Option<&str>,
    admit_radar: &mut dyn FnMut(crate::sim::radar::RadarEventRequest) -> bool,
    output: &mut SoundEventQueue,
    hud_text: Option<&mut Vec<crate::app::match_runtime::hud_message::HudMessage>>,
) {
    dispatch_sim_sound_events_gated(
        events,
        sim,
        rules,
        local_owner_name,
        admit_radar,
        output,
        hud_text,
        None,
    );
}

/// Whether EVA Notification Compensation lets this line play. Lines a player
/// must not miss never ask, so they neither wait nor use the budget: the match
/// verdict, superweapon launch, storm and detection warnings, and a map's
/// scripted speech.
fn eva_audio_admitted(
    eva_gate: &mut Option<(&mut crate::app::match_audio::EvaNotificationThrottle, u64)>,
) -> bool {
    match eva_gate {
        Some((throttle, now_ms)) => throttle.admit(*now_ms),
        None => true,
    }
}

pub fn dispatch_sim_sound_events_gated(
    events: impl IntoIterator<Item = SimSoundEvent>,
    sim: ClientWorld<'_>,
    rules: &RuleSet,
    local_owner_name: Option<&str>,
    admit_radar: &mut dyn FnMut(crate::sim::radar::RadarEventRequest) -> bool,
    output: &mut SoundEventQueue,
    mut hud_text: Option<&mut Vec<crate::app::match_runtime::hud_message::HudMessage>>,
    mut eva_gate: Option<(&mut crate::app::match_audio::EvaNotificationThrottle, u64)>,
) {
    // The superweapons' Ares arms and the slam sound follow how the Rules
    // were read.
    let ares = rules.ares_form();
    let observer_view = sim.session().is_observer_view();
    let is_watching = sim.session().is_watching();
    let local_owner_name = (!observer_view).then_some(local_owner_name).flatten();
    let owner_is_local_human = |owner| !observer_view && sim.house_is_human_player(owner);
    // Convert sim sound events to app-layer sound events for playback.
    for sim_event in events {
        let app_event: GameSoundEvent = match sim_event {
            SimSoundEvent::PlanningNodeAdded { owner } => {
                // PlanMgr638120 accepts the node before producing this cue.
                // Issuing bytes alone cannot play it: admission may reject them.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(sound_id) = rules.general.add_planning_mode_command_sound.as_deref()
                else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::TriggerAudio { reference, target } => {
                GameSoundEvent::TriggerAudio { reference, target }
            }
            SimSoundEvent::TriggerEva { index } => GameSoundEvent::TriggerEva { index },
            SimSoundEvent::VocCenteredIndex { index } => GameSoundEvent::VocIndex { index },
            SimSoundEvent::UnitVoiceVisit { owner } => GameSoundEvent::UnitVoiceVisit { owner },
            SimSoundEvent::UnitVoiceRequested { owner, sound_id } => {
                GameSoundEvent::UnitVoiceRequested {
                    speaker_id: owner,
                    sound_id,
                }
            }
            SimSoundEvent::UnitVoiceDestroyed { owner } => {
                GameSoundEvent::UnitVoiceDestroyed { owner }
            }
            SimSoundEvent::UnitVoiceMoved { from, to } => {
                GameSoundEvent::UnitVoiceMoved { from, to }
            }
            SimSoundEvent::ObjectSoundStarted {
                owner,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id: owner,
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id,
                world,
            } => GameSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id: stop_sound_id.map(|id| rules.sound_name(sim.interner().resolve(id))),
                source: Some(anim_world_sound_source(world)),
            },
            // The techno's `+0x4A4` handle: an owner loop, keyed apart from
            // every anim and object id (`combat::gattling`).
            SimSoundEvent::GattlingLoop {
                owner,
                sound_id,
                world,
            } => GameSoundEvent::AnimationStarted {
                anim_id: owner,
                sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::GattlingLoopStop { owner } => GameSoundEvent::AnimationStopped {
                anim_id: owner,
                stop_sound_id: None,
                source: None,
            },
            SimSoundEvent::GattlingLoopRelease { owner }
            | SimSoundEvent::ObjectSoundReleased { owner } => {
                GameSoundEvent::AnimationReleased { anim_id: owner }
            }
            SimSoundEvent::ObjectSoundDetached { owner } => {
                GameSoundEvent::AnimationDetached { anim_id: owner }
            }
            SimSoundEvent::AircraftPhase { sound_id, world } => GameSoundEvent::AircraftPhase {
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityDied {
                die_sound_id,
                world,
            } => GameSoundEvent::EntityDestroyed {
                sound_id: die_sound_id,
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityCrushed {
                crush_sound_id,
                world,
            } => GameSoundEvent::EntityCrushed {
                sound_id: rules.sound_name(sim.interner().resolve(crush_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world,
            } => GameSoundEvent::EntityDeployed {
                sound_id: rules.sound_name(sim.interner().resolve(deploy_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::EntityUndeployed {
                undeploy_sound_id,
                world,
            } => GameSoundEvent::EntityUndeployed {
                sound_id: rules.sound_name(sim.interner().resolve(undeploy_sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::ChronoTeleport { sound_id, world } => GameSoundEvent::ChronoTeleport {
                sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                source: Some(anim_world_sound_source(world)),
            },
            SimSoundEvent::UnitPromoted {
                owner,
                sound_id,
                type_id,
                world,
                eva,
            } => {
                // `HouseClass::IsHumanPlayer @ 0x0050B6F0` (`0x006FA089` /
                // `0x006FA0F6`): only a human player's promotion is audible.
                if !owner_is_local_human(owner) {
                    continue;
                }
                // Native order: the positional `VocClass::PlayAt` first
                // (`0x006FA0BC` elite / `0x006FA12A` veteran), then
                // `VoxClass::Play("EVA_UnitPromoted")` (`0x006FA0CB` /
                // `0x006FA139`). Both are queued here in that order,
                // so the arm pushes its own events and never falls
                // through to the shared push below.
                if let Some(sound_id) = sound_id {
                    output.push(GameSoundEvent::UnitPromoted {
                        sound_id: rules.sound_name(sim.interner().resolve(sound_id)),
                        source: Some(anim_world_sound_source(world)),
                    });
                }
                if rules.ares() {
                    // Ares UpdateVeterancy10046D4B..10046D54 queues the type's
                    // EVA.*Promoted index instead; -1 queues nothing.
                    if let Some(eva) = eva {
                        collect_eva_object(&mut hud_text, "VERA:EvaUnitPromoted", type_id);
                        if eva_audio_admitted(&mut eva_gate) {
                            output.push(GameSoundEvent::Eva {
                                event: sim.interner().resolve(eva).to_string(),
                                type_override: None,
                            });
                        }
                    }
                } else {
                    // `0x006FA0C6 MOV ECX,0x843138 ("EVA_UnitPromoted") ; OR
                    // EDX,-1 ; CALL VoxClass::PlayEVA`: the voice slot, with
                    // the entry's own type (STANDARD LOW on stock data).
                    collect_eva_object(&mut hud_text, "VERA:EvaUnitPromoted", type_id);
                    if eva_audio_admitted(&mut eva_gate) {
                        output.push(GameSoundEvent::Eva {
                            event: "EVA_UnitPromoted".to_string(),
                            type_override: None,
                        });
                    }
                }
                continue;
            }
            SimSoundEvent::CloakSound {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => cloak_sound_for_app(sound_id, rx, ry, sub_x, sub_y, world_z_leptons),
            SimSoundEvent::WallCrushed {
                sound_id,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z(
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                );
                GameSoundEvent::WallCrushed {
                    sound_id,
                    source: Some(SoundSource::new((sx, sy), (rx, ry))),
                }
            }
            SimSoundEvent::VocCentered { sound_id } => GameSoundEvent::VocAt {
                sound_id,
                // The existing Voc path resolves registered sounds only;
                // its absent source selects centre pan and full volume.
                source: None,
            },
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                // `HouseClass::IsHumanPlayer @ 0x0050B6F0` at every producer
                // (bomb `0x00438FE6`, airstrike abort `0x0041D5A5`, crate
                // `0x004822A2`, repair click `0x004470CF`, sale `0x0044A7AF`):
                // the sound plays only when a human player owns one of its
                // houses.
                if let Some(houses) = audible_to
                    && !houses.iter().any(|&house| owner_is_local_human(house))
                {
                    continue;
                }
                let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z(
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                );
                let source = SoundSource::new((sx, sy), (rx, ry));
                if audible_to.is_some() {
                    GameSoundEvent::OwnCue { sound_id, source }
                } else {
                    GameSoundEvent::VocAt {
                        sound_id,
                        source: Some(source),
                    }
                }
            }
            SimSoundEvent::TacticalVocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                // Capture `0x00469267` / NPatch release `0x004692FC`: plays
                // for involved human players, delegated tactical partners, and
                // observer/spectator views.
                if !tactical_voc_at_audible_to_listener(sim, local_owner_name, &audible_to) {
                    continue;
                }
                let (sx, sy) = crate::util::lepton::lepton_to_screen_exact_z(
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                    world_z_leptons,
                );
                GameSoundEvent::VocAt {
                    sound_id,
                    source: Some(SoundSource::new((sx, sy), (rx, ry))),
                }
            }
            SimSoundEvent::VocAtCoord {
                sound_id,
                coordinate,
                flags,
            } => {
                let coordinate = [coordinate.x, coordinate.y, coordinate.z];
                GameSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags,
                    source: SoundSource::from_coordinate(coordinate),
                }
            }
            SimSoundEvent::VocStopAtCoord { coordinate, flags } => GameSoundEvent::VocStopAtCoord {
                coordinate: [coordinate.x, coordinate.y, coordinate.z],
                flags,
            },
            SimSoundEvent::BuildingComplete { owner, type_id } => {
                // Only play EVA for the local player's production.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "VERA:EvaConstructionComplete", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                // `StripClass::AI 0x006A8E2F`: `PlayEVA` with type -1.
                GameSoundEvent::Eva {
                    event: "EVA_ConstructionComplete".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::SuperWeaponActivation { sw_type, world } => {
                let Some(sw) = rules.super_weapon(sim.interner().resolve(sw_type)) else {
                    continue;
                };
                // The stock nuclear arm emits this fact even if Ares resumed
                // the original switch after refusing its own payload.
                if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::MultiMissile {
                    let cue =
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref());
                    if let Some(event) =
                        superweapon_activation_eva(cue.eva_event, sim, local_owner_name)
                    {
                        output.push(event);
                    }
                    continue;
                }
                // Launch6CD176 uses PlayAt7509E0 before effect receivers.
                // No activation EVA belongs to the ForceShield case.
                if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
                    let cue =
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref());
                    if let Some(sound_id) = cue.sound_id {
                        output.push(GameSoundEvent::VocAt {
                            sound_id: rules.sound_name(sound_id),
                            source: Some(anim_world_sound_source(world)),
                        });
                    }
                }
                // Ares SW_Protect::Activate10074750: StartSound at the cell.
                if ares
                    && sw.kind.ares_handler_kind()
                        == crate::rules::superweapon_type::SuperWeaponKind::Protect
                    && let Some(sound_id) = sw.start_sound.as_deref()
                {
                    output.push(GameSoundEvent::VocAt {
                        sound_id: rules.sound_name(sound_id),
                        source: Some(anim_world_sound_source(world)),
                    });
                }
                continue;
            }
            SimSoundEvent::SuperWeaponLaunched { owner, sw_type, .. }
            | SimSoundEvent::SuperWeaponLaunchedByTrigger { owner, sw_type, .. }
            | SimSoundEvent::NuclearLaunchFinished { owner, sw_type } => {
                use crate::rules::superweapon_type::SuperWeaponKind;
                let Some(sw) = rules.super_weapon(sim.interner().resolve(sw_type)) else {
                    continue;
                };
                if let SimSoundEvent::SuperWeaponLaunched { world, .. }
                | SimSoundEvent::SuperWeaponLaunchedByTrigger { world, .. } = sim_event
                {
                    // The nuclear case emits its own stock activation and cleanup.
                    // An accepted Ares handler emits its SWTypeExt facts instead.
                    if sw.kind == SuperWeaponKind::MultiMissile || (ares && sw.ares_eva().is_some())
                    {
                        continue;
                    }
                    // ForceShield's earlier activation already played StartSound.
                    let cue = if sw.kind == SuperWeaponKind::ForceShield {
                        SuperWeaponLaunchCue::default()
                    } else {
                        superweapon_launch_cue(sw.kind, &rules.general, sw.start_sound.as_deref())
                    };
                    let line = eva_producers::resolved_superweapon_eva(
                        sw,
                        eva_producers::SuperWeaponEvaStage::Activated,
                        cue.eva_event,
                        ares,
                    );
                    if let Some(event) = superweapon_activation_eva(line, sim, local_owner_name) {
                        output.push(event);
                    }
                    // Cases 7, 9 and 11 retain the target coordinate with
                    // flags 0 (6CCE28, 6CD8D3, 6CD7BF).
                    if let Some(sound_id) = cue.sound_id.filter(|_| cue.positional) {
                        let coordinate = [world.x, world.y, world.z];
                        output.push(GameSoundEvent::VocAtCoord {
                            sound_id: rules.sound_name(sound_id),
                            coordinate,
                            flags: 0,
                            source: SoundSource::from_coordinate(coordinate),
                        });
                    }
                }
                if matches!(
                    sim_event,
                    SimSoundEvent::SuperWeaponLaunchedByTrigger { .. }
                ) {
                    continue;
                }
                let Some(ready) = launch_drops_ready_line(sw.kind)
                    .filter(|_| owner_is_local(sim.interner(), owner, local_owner_name))
                else {
                    continue;
                };
                GameSoundEvent::EvaRemove {
                    event: ready.to_owned(),
                }
            }
            SimSoundEvent::RadarEvent { radar } => {
                // A type-13 event from `SuperClass::Launch` case 1
                // (`0x006CCF2F`), case 4 (`0x006CC4BE`, `0x006CC4D2`: the
                // source cell, then the target's), case 7 (`0x006CCDD7`) and
                // case 9 (`0x006CD8E0`), a storm's start (`0x00539F89`) or a
                // `NUKE` warhead's impact (`0x00467EA7`), or a type-12 one
                // from a `RevealToAll=` building's opening (`0x004468A8`),
                // with no local-player test; it plays nothing.
                let _ = admit_radar(radar);
                continue;
            }
            SimSoundEvent::LightningStormBegan => {
                // The undeferred half of `LightningStorm::Start`, which a
                // launch's countdown defers: `[AudioVisual] StormSound=`
                // (`[Rules+0x730]`) through `VocClass::PlayAtPos @
                // 0x00750920` (`0x0053A044`) with pan `0x2000` and volume
                // 1.0, centred rather than at the storm cell. Its line
                // follows through `hud_messages`; the EVA line
                // was spoken at launch, the whole countdown earlier.
                let Some(sound_id) = rules.general.storm_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::SuperWeaponActivated {
                    sound_id: rules.sound_name(sound_id),
                    source: None,
                    eva_event: None,
                }
            }
            SimSoundEvent::LightningStormApproaching => {
                // `LightningStorm::Process @ 0x0053AB11`: `VoxClass::PlayEVA
                // @ 0x00752700` of `EVA_LightningStormCreated` on every
                // client; as for the launch's EVA, an app with no local
                // player plays none (the line follows through
                // `hud_messages`).
                if !observer_view && local_owner_name.is_none() {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_LightningStormCreated".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::UnitComplete {
                owner,
                radar,
                type_id,
            } => {
                if !owner_is_local_human(owner) {
                    continue;
                }
                if !admit_radar(radar) {
                    continue;
                }
                // `[AudioVisual] IsVoiceCreatedGlobal=yes` replaces the stock
                // `EVA_UnitReady` line unconditionally
                // (`Ext/House/Hooks.UnitFromFactory.cpp`, hook `0x4FB63A`
                // before the produced type's `VoiceCreated=` is consulted at
                // `0x4FB64B`). The radar accept above still ran.
                if rules.phobos() && rules.phobos_globals.is_voice_created_global {
                    continue;
                }
                collect_eva_object(&mut hud_text, "VERA:EvaUnitReady", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_UnitReady".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::MatchOutcome { owner, kind } => {
                if is_watching || !owner_is_local_human(owner) {
                    continue;
                }
                // Outcome verdict EVA stays outside the notification throttle
                // so victory/defeat lines always play.
                GameSoundEvent::Eva {
                    event: outcome_eva_event(kind, sim.session().uses_campaign_world()).to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::WallSold { receiver } => {
                let receiver_name = sim.interner().resolve(receiver);
                let Some(event) =
                    wall_sell_sound_for_local(receiver_name, local_owner_name, Some(rules))
                else {
                    continue;
                };
                event
            }
            SimSoundEvent::CannotDeployHere { owner } => {
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                // `UnitClass::Deploy 0x0073950A`: type -1.
                GameSoundEvent::Eva {
                    event: "EVA_CannotDeployHere".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::ProductionRefused { owner } => {
                if !owner_is_local_human(owner) {
                    continue;
                }
                let Some(sound_id) = rules.general.scold_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::BuildingPlaced {
                owner,
                building_type,
            } => {
                // `0x004FB2CC..0x004FB314`: BuildingSlam through `0x00750920`
                // (pan `0x2000`, volume `1.0f`) for the player's house.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let sound_id = rules.general.building_slam.as_deref();
                // Ares HouseClass_UnitFromFactory_BuildingSlam (10010290, hook
                // 0x4FB2FD): the placed type's SlamSound, else BuildingSlam.
                // SlamSound binds only for Rules read the Ares way.
                let sound_id = if ares {
                    sim.interner()
                        .object_type_in_category(
                            building_type,
                            crate::rules::object_type::ObjectCategory::Building,
                            rules,
                        )
                        .and_then(|object| object.slam_sound())
                        .unwrap_or(sound_id)
                } else {
                    sound_id
                };
                let Some(sound_id) = sound_id else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::StructureGarrisoned { owner, type_id } => {
                if !owner_is_local_human(owner) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "VERA:EvaStructureGarrisoned", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_StructureGarrisoned".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::StructureAbandoned { radar, type_id, .. } => {
                if observer_view || !admit_radar(radar) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "VERA:EvaStructureAbandoned", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_StructureAbandoned".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::BuildingGarrisonedSfx { owner, world } => {
                if !owner_is_local_human(owner) {
                    continue;
                }
                let sound_id = match Some(rules)
                    .and_then(|r| r.general.building_garrisoned_sound.as_deref())
                {
                    Some(s) if !s.is_empty() => rules.sound_name(s),
                    _ => continue,
                };
                GameSoundEvent::BuildingGarrisonedSfx {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::ChuteSound { world } => {
                let sound_id = match Some(rules).and_then(|r| r.general.chute_sound.as_deref()) {
                    Some(s) if !s.is_empty() => rules.sound_name(s),
                    _ => continue,
                };
                GameSoundEvent::ChuteSound {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BunkerWallsUp { world, sound } => {
                // Building-type cue wins; the type reader falls back to the
                // [AudioVisual] global before this event is built.
                let Some(sound_id) = sound else {
                    continue;
                };
                GameSoundEvent::BunkerWalls {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BunkerWallsDown { world, sound } => {
                let Some(sound_id) = sound else {
                    continue;
                };
                GameSoundEvent::BunkerWalls {
                    sound_id,
                    source: Some(anim_world_sound_source(world)),
                }
            }
            SimSoundEvent::BridgeRepaired { world, radar } => {
                // Spatial SFX gated on rules.bridge_rules.repair_sound
                // being set (the original game gates on
                // `RulesClass+0x248 != -1`).
                let sound_id = rules
                    .bridge_rules
                    .repair_sound
                    .as_deref()
                    .unwrap_or_default();
                let source = if sound_id.is_empty() {
                    None
                } else {
                    Some(anim_world_sound_source(world))
                };
                // Infantry519BC9 calls EVA only after House50B6F0 (the sim
                // published `radar`) and radar insertion `0x00519BB6`
                // admitted it. A second owner filter here would incorrectly
                // suppress mode-0 PlayerControl output.
                let mut eva_event = (!observer_view && radar.is_some_and(&mut *admit_radar))
                    .then(|| "EVA_BridgeRepaired".to_string());
                if eva_event.is_some() && !eva_audio_admitted(&mut eva_gate) {
                    eva_event = None;
                }
                if sound_id.is_empty() && eva_event.is_none() {
                    continue;
                }
                GameSoundEvent::BridgeRepaired {
                    sound_id: rules.sound_name(sound_id),
                    source,
                    eva_event,
                }
            }
            SimSoundEvent::UnderAttack {
                owner,
                miner,
                radar,
                ..
            } => {
                // Diamond and voice are both for the LOCAL player only.
                let is_local = owner_is_local(sim.interner(), owner, local_owner_name);
                if !is_local || !admit_radar(radar) {
                    continue;
                }
                // `HouseClass::NotifyUnderAttack 0x004F94FB/0x004F95B3`,
                // `UnitClass::ReceiveDamage 0x00738530`: `PlayEVA` type
                // -1 (stock entries STANDARD NORMAL → pending slot).
                // The radar accept (`CreateRadarEvent`) is native's only
                // rate limit.
                let cue = if miner {
                    "EVA_OreMinerUnderAttack"
                } else {
                    "EVA_OurBaseIsUnderAttack"
                };
                collect_eva_text(
                    &mut hud_text,
                    if miner {
                        "VERA:EvaHarvesterUnderAttack"
                    } else {
                        "VERA:EvaBaseUnderAttack"
                    },
                );
                if eva_audio_admitted(&mut eva_gate) {
                    output.push(GameSoundEvent::Eva {
                        event: cue.to_string(),
                        type_override: None,
                    });
                    if let Some(siren) = base_under_attack_siren(miner, rules) {
                        output.push(siren);
                    }
                }
                continue;
            }
            SimSoundEvent::AllyUnderAttack { owner, radar } => {
                // `NotifyUnderAttack 0x004F95A0..0x004F95CF`: the type-16
                // radar accept, then the ally line for the LOCAL listener
                // and the same siren tail as the base line.
                if !owner_is_local(sim.interner(), owner, local_owner_name) || !admit_radar(radar) {
                    continue;
                }
                collect_eva_text(&mut hud_text, "VERA:EvaAllyUnderAttack");
                if eva_audio_admitted(&mut eva_gate) {
                    output.push(GameSoundEvent::Eva {
                        event: "EVA_OurAllyIsUnderAttack".to_string(),
                        type_override: None,
                    });
                    if let Some(siren) = base_under_attack_siren(false, rules) {
                        output.push(siren);
                    }
                }
                continue;
            }
            SimSoundEvent::UnitLost {
                owner,
                radar,
                type_id,
                ares,
            } => {
                let event = match ares {
                    // `TechnoClass::Death_Announcement 0x004D98CA..0x004D9911`:
                    // `PlayEVA("EVA_UnitLost", -1)` when IsHumanPlayer accepts
                    // the owner, the sim's Spawned gate passed and this radar
                    // type-7 request is admitted.
                    None => {
                        if !owner_is_local_human(owner) || !admit_radar(radar) {
                            continue;
                        }
                        "EVA_UnitLost".to_string()
                    }
                    Some(ares) => {
                        if !owner_is_local_human(owner) {
                            continue;
                        }
                        if ares.radar_event {
                            let _ = admit_radar(radar);
                        }
                        sim.interner().resolve(ares.eva).to_string()
                    }
                };
                collect_eva_object(&mut hud_text, "VERA:EvaUnitLost", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event,
                    type_override: None,
                }
            }
            SimSoundEvent::SuperWeaponInsufficientFunds { .. } if !ares => continue,
            SimSoundEvent::AresSuperWeaponRefused { .. } => continue,
            SimSoundEvent::AresSuperWeaponActivated { .. }
            | SimSoundEvent::AresLightningStormApproaching { .. }
            | SimSoundEvent::AresSuperWeaponAborted { .. } => continue,
            SimSoundEvent::PhobosSuperWeaponLinkedAcquired { owner, sw_type } => {
                if local_owner_name
                    .is_none_or(|name| !sim.interner().resolve(owner).eq_ignore_ascii_case(name))
                {
                    continue;
                }
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| rules.phobos_super_weapon_metadata(&sw.id))
                    .and_then(|metadata| metadata.activated.eva_linked_sw_acquired.as_deref())
                else {
                    continue;
                };
                match superweapon_activation_eva(Some(event), sim, local_owner_name) {
                    Some(event) => event,
                    None => continue,
                }
            }
            SimSoundEvent::PhobosSuperWeaponActivated { owner, sw_type } => {
                let Some(local) = local_owner_name.and_then(|name| sim.interner().get(name)) else {
                    continue;
                };
                let audience = if owner == local {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Owner
                } else if sim
                    .house_alliances()
                    .is_allied(sim.interner(), owner, local)
                {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Allies
                } else {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Enemies
                };
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| rules.phobos_super_weapon_metadata(&sw.id))
                    .and_then(|metadata| metadata.activated.eva(audience))
                else {
                    continue;
                };
                match superweapon_activation_eva(Some(event), sim, local_owner_name) {
                    Some(event) => event,
                    None => continue,
                }
            }
            // 100731FD..10073236: IsAlliedWith(PlayerPtr) on the owner.
            SimSoundEvent::AresAlliedRadarEvent { owner, radar } => {
                let local = local_owner_name.and_then(|name| {
                    sim.houses()
                        .order()
                        .iter()
                        .copied()
                        .find(|&house| sim.interner().resolve(house).eq_ignore_ascii_case(name))
                });
                if local.is_some_and(|local| {
                    sim.house_alliances()
                        .is_allied(sim.interner(), owner, local)
                }) {
                    let _ = admit_radar(radar);
                }
                continue;
            }
            // Common Launch10032FC3: VoxClass::PlayIndex of the data type's
            // EVA_Activated, on every client behind the launch-mute byte.
            SimSoundEvent::AresSuperWeaponActivatedEva { sw_type } => {
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| sw.ares_eva())
                    .and_then(|eva| eva.activated())
                    .filter(|_| {
                        observer_view
                            || (local_owner_name.is_some() && !sim.local_player_defeated())
                    })
                else {
                    continue;
                };
                GameSoundEvent::SuperWeaponActivated {
                    sound_id: crate::rules::ruleset::SoundName::Static(""),
                    source: None,
                    eva_event: Some(event.to_string()),
                }
            }
            SimSoundEvent::AresSuperWeaponDrainRefused { sw_type, .. } => {
                if observer_view {
                    continue;
                }
                let Some(event) = sim
                    .interner()
                    .try_resolve(sw_type)
                    .and_then(|name| rules.super_weapon(name))
                    .and_then(|sw| sw.insufficient_funds_eva.as_deref())
                else {
                    continue;
                };
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_owned(),
                    type_override: None,
                }
            }
            // Reached only when the Rules were read the Ares way
            // (`RuleSet::ares_form`): the stock arm above takes the rest.
            SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type } => {
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(event) = sim
                    .interner()
                    .try_resolve(sw_type)
                    .and_then(|name| rules.super_weapon(name))
                    .and_then(|sw| sw.insufficient_funds_eva.as_deref())
                else {
                    continue;
                };
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_owned(),
                    type_override: None,
                }
            }
            SimSoundEvent::HouseEva { owner, event } => {
                // `HouseClass::Update 0x004F8BA0` / `0x004F8D14`, the Robot
                // Tank lines (`0x0050E0D0`, `0x0050E19B`, `0x00502776`) and
                // the others: `PlayEVA(name, -1)` for the player's house —
                // the entry's own `Type=` and `Priority=` route it (stock:
                // `EVA_InsufficientFunds` STANDARD NORMAL, `EVA_LowPower`
                // QUEUE IMPORTANT).
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::HouseEvaNamed { owner, event } => {
                // Phobos `FootClass_Sell` hook 0x4D9F7B
                // (`Ext/Building/Hooks.Selling.cpp:18-21`): the type's
                // `EVA.Sold` took the stock line's place, under the same
                // local-owner test.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event,
                    type_override: None,
                }
            }
            SimSoundEvent::StructureSold { owner, type_id } => {
                // `BuildingClass::Mission_Selling 0x00449CC1 MOV AL,[EBP+0x41A]`
                // (`0x0044AB22` on the upgrade path): only the local
                // player's own building speaks; `EDX = -1`.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                // Phobos `BuildingClass_Mi_Selling_EVASold_UndeploysInto` hook
                // 0x449CC1 (`Ext/Building/Hooks.Selling.cpp:73-79`): the
                // type's `EVA.Sold` replaces `EVA_StructureSold`; an explicit
                // none (native -1) silences it.
                let event = match phobos_eva_sold(rules, sim, type_id) {
                    Some(Some(cue)) => cue,
                    Some(None) => continue,
                    None => eva_producers::EVA_STRUCTURE_SOLD.to_string(),
                };
                collect_eva_object(&mut hud_text, "VERA:EvaStructureSold", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event,
                    type_override: None,
                }
            }
            SimSoundEvent::SellClick { owner } => {
                if !owner_is_local_human(owner) {
                    continue;
                }
                let Some(sound_id) = rules.general.generic_click_sound.as_deref() else {
                    continue;
                };
                GameSoundEvent::UiSound {
                    sound_id: rules.sound_name(sound_id),
                }
            }
            SimSoundEvent::Repairing { owner, type_id } => {
                // `BuildingClass::ToggleRepair 0x004470A4 CALL
                // 0x0050B6F0` / depot MissionRepair44C4F3 local+41A.
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                collect_eva_object(&mut hud_text, "VERA:EvaRepairing", type_id);
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: eva_producers::EVA_REPAIRING.to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::UnitRepaired {
                owner,
                owner_admitted,
                radar,
            } => {
                // Hospital44B93F already admitted House50B6F0. Depot44BD96
                // defers its local+41A test; both radar insertions gate EVA
                // (44B973/44BDC5). Do not discard an admitted campaign house.
                if observer_view
                    || (!owner_admitted && !owner_is_local(sim.interner(), owner, local_owner_name))
                    || !admit_radar(radar)
                {
                    continue;
                }
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: "EVA_UnitRepaired".to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::BuildingCaptured {
                old_owner,
                new_owner,
                tech_building,
                radar,
                capture_eva_event,
                ares_tech,
            } => {
                // `BuildingClass::ChangeOwner 0x004483C6/0x004483D1
                // CALL 0x0050B6F0` on the old and the new owner; the
                // lines are `eva_producers::capture_eva_events`. Every
                // call passes `EDX = -1` (the `0x00448459 QueueVoice`
                // passes `-1, -1` too).
                let local_is_old = owner_is_local_human(old_owner);
                let local_is_new = owner_is_local_human(new_owner);
                // `0x00448477 CreateRadarEvent(10)` is reached only past the
                // old-or-new-owner `0x0050B6F0` tests (`0x004483C6`,
                // `0x004483D1`; flag read at `0x004483EF`).
                let radar_accepted =
                    (local_is_old || local_is_new) && radar.is_some_and(&mut *admit_radar);
                let capture_event = capture_eva_event.map(|id| sim.interner().resolve(id));
                // Ares 3.0 10013E40 (hook 0x0044840B) plays the type's
                // LostEvaEvent instead.
                let tech_lost = if rules.ares() {
                    ares_tech
                        .lost_eva_event
                        .map(|id| sim.interner().resolve(id))
                } else {
                    Some(eva_producers::EVA_TECH_BUILDING_LOST)
                };
                let events = eva_producers::capture_eva_events(
                    tech_building,
                    radar_accepted,
                    capture_event,
                    tech_lost,
                    local_is_old,
                    local_is_new,
                );
                if !events.is_empty() && eva_audio_admitted(&mut eva_gate) {
                    for event in events {
                        output.push(GameSoundEvent::Eva {
                            event,
                            type_override: None,
                        });
                    }
                }
                continue;
            }
            SimSoundEvent::BuildingInfiltrated {
                owner,
                infiltrator,
                effect,
                radar,
            } => {
                // `BuildingClass::Infiltrate 0x004571FE/0x0045720E CALL
                // 0x0050B6F0` on the owner, then the spy's house: only then
                // `0x0045722F CreateRadarEvent(9)`. The lines are
                // `eva_producers::infiltration_eva_events`; every `PlayEVA`
                // call passes `EDX = -1`.
                let local_is_owner = owner_is_local_human(owner);
                let local_is_infiltrator = owner_is_local_human(infiltrator);
                let radar_accepted = (local_is_owner || local_is_infiltrator) && admit_radar(radar);
                // The spy's own "funds stolen" line: same arm as its voice.
                if radar_accepted
                    && local_is_infiltrator
                    && matches!(
                        effect,
                        crate::sim::spy_infiltration::InfiltrationEffect::Cash
                    )
                {
                    collect_eva_text(&mut hud_text, "VERA:EvaCashStolen");
                }
                let events = eva_producers::infiltration_eva_events(
                    effect,
                    radar_accepted,
                    local_is_owner,
                    local_is_infiltrator,
                );
                if !events.is_empty() && eva_audio_admitted(&mut eva_gate) {
                    for event in events {
                        output.push(GameSoundEvent::Eva {
                            event,
                            type_override: None,
                        });
                    }
                }
                continue;
            }
            SimSoundEvent::SuperWeaponReady { owner, sw_type } => {
                // `HouseClass::Update 0x004F8E42 CMP ESI,[PlayerPtr] ;
                // SETZ CL ; PUSH ECX` is `SuperClass::AI_Ready`'s
                // announce argument (`0x006CBDCF TEST CL,CL`).
                if !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let type_name = sim.interner().resolve(sw_type);
                let Some(event) = rules.super_weapon(type_name).and_then(|sw| {
                    eva_producers::resolved_superweapon_eva(
                        sw,
                        eva_producers::SuperWeaponEvaStage::Ready,
                        eva_producers::super_weapon_ready_event(sw.kind),
                        ares,
                    )
                }) else {
                    continue;
                };
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }
            // The selection clear is `super_selection`'s; the pass plays
            // nothing.
            SimSoundEvent::SuperWeaponStatusChanged { .. } => continue,
            // The refusal's line follows through `hud_messages`;
            // its AddMessage plays the only sound.
            SimSoundEvent::LightningStormRefused { .. }
            | SimSoundEvent::PsychicDominatorRefused { .. } => continue,
            SimSoundEvent::AresSuperWeaponFinished {
                owner,
                sw_type,
                by_trigger,
                ..
            } => {
                if by_trigger || !owner_is_local(sim.interner(), owner, local_owner_name) {
                    continue;
                }
                let Some(event) = rules
                    .super_weapon(sim.interner().resolve(sw_type))
                    .and_then(|sw| sw.ares_eva())
                    .and_then(|eva| eva.ready())
                else {
                    continue;
                };
                GameSoundEvent::EvaRemove {
                    event: event.to_string(),
                }
            }
            SimSoundEvent::SuperWeaponDetected { owner, sw_type } => {
                // `BuildingClass::OnConstructionComplete
                // 0x004468AD..0x00446995`; the gates are the
                // listener's (`eva_producers::super_weapon_detected_allowed`)
                // and the line comes off the `[SuperWeaponTypes]`
                // list index (`0x00446948` jump table).
                if !super_weapon_detection_admitted(sim, rules, owner, sw_type, local_owner_name) {
                    continue;
                }
                let type_name = sim.interner().resolve(sw_type).to_string();
                let Some(event) = rules
                    .super_weapon_order
                    .iter()
                    .position(|section| section.eq_ignore_ascii_case(&type_name))
                    .and_then(|index| {
                        let sw = rules.super_weapon(&type_name)?;
                        eva_producers::resolved_superweapon_eva(
                            sw,
                            eva_producers::SuperWeaponEvaStage::Detected,
                            eva_producers::super_weapon_detected_event(sw.kind, index),
                            ares,
                        )
                    })
                else {
                    continue;
                };
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }
            // VoxClass 0x00752700 from MakeAlly/MakeEnemy; the sim chose the
            // local client's line.
            SimSoundEvent::AllianceChanged { eva: Some(eva), .. } if !observer_view => {
                if !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: eva.event().to_string(),
                    type_override: None,
                }
            }
            SimSoundEvent::AllianceChanged { .. } => continue,
            SimSoundEvent::PlayerDefeated { house } => {
                let you_lost =
                    !is_watching && owner_is_local(sim.interner(), house, local_owner_name);
                let event = if you_lost {
                    "EVA_YouHaveLost"
                } else {
                    eva_producers::EVA_PLAYER_DEFEATED
                };
                if !you_lost && !eva_audio_admitted(&mut eva_gate) {
                    continue;
                }
                GameSoundEvent::Eva {
                    event: event.to_string(),
                    type_override: None,
                }
            }
            // GAMESPEED plays nothing itself (`0x004C794B..0x004C79F4`): its
            // line follows through `hud_messages`, and that AddMessage
            // (`0x005D3BA0`, silent 0) plays the only sound.
            SimSoundEvent::GameSpeedChanged { .. } => continue,
        };
        output.push(app_event);
    }
}

/// `BuildingClass::OnConstructionComplete 0x004468AD..0x00446935`'s
/// listener gates for one detection fact: the EVA line and, with Ares, the
/// `Message.Detected` line its hook (100349D0) prints at the same point.
fn super_weapon_detection_admitted(
    sim: ClientWorld<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    owner: crate::sim::intern::InternedId,
    sw_type: crate::sim::intern::InternedId,
    local_owner_name: Option<&str>,
) -> bool {
    let type_name = sim.interner().resolve(sw_type).to_string();
    let aux_satisfied = if rules.ares_form() {
        sim.super_weapon_available(rules, owner, &type_name)
    } else {
        rules
            .super_weapon(&type_name)
            .is_none_or(|sw| sim.super_weapon_available(rules, owner, &sw.id))
    };
    if sim.session().is_observer_view() {
        return sim.session().game_mode_nonzero() && aux_satisfied;
    }
    let Some(local_name) = local_owner_name else {
        return false;
    };
    let owner_name = sim.interner().resolve(owner).to_string();
    eva_producers::super_weapon_detected_allowed(
        sim.house_alliances().as_map(),
        &owner_name,
        local_name,
        sim.local_player_defeated(),
        sim.session().game_mode_nonzero(),
        aux_satisfied,
    )
}

/// Ares 3.0 `BuildingClass_ChangeOwnership_Tech @ 10013E40` (hook
/// `0x0044840B`): a captured tech building prints `Message.Lost` when the
/// old owner is the player (`HouseClass::Player` outside a campaign), then
/// `Message.Capture` when the new owner is; an empty label prints nothing.
/// The sim fills these labels only when Ares plays (`RuleSet::ares`).
pub fn ares_tech_capture_messages(
    events: &[SimSoundEvent],
    sim: &crate::sim::world::Simulation,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::match_runtime::hud_message::HudMessage> {
    use crate::app::match_runtime::hud_message::HudMessage;
    let local = local_owner_name.and_then(|name| sim.interner().get(name));
    let mut lines = Vec::new();
    for event in events {
        if let SimSoundEvent::BuildingCaptured {
            old_owner,
            new_owner,
            tech_building: true,
            ares_tech,
            ..
        } = *event
        {
            for (owner, label) in [
                (old_owner, ares_tech.message_lost),
                (new_owner, ares_tech.message_capture),
            ] {
                if let Some(label) = label
                    && Some(owner) == local
                {
                    lines.push(HudMessage::AresTechCaptureLabel(label));
                }
            }
        }
    }
    lines
}

/// The SWTypeExt::PrintMessage10033BD0 lines the frame's Super facts print,
/// beside their EVA lines: `Message.Detected` past the detection gates (hook
/// 4468F4, firer the owner), `Message.Ready` for the local owner's
/// readiness (hook 6CBDD7, firer the player), `Message.InsufficientFunds`
/// for its ClickFire refusal (10035130, firer the player), a money drain
/// refusal on a human-controlled House (100358A0, firer the player),
/// `Message.Launch` on every client after a new type's launch (Launch
/// 10032ED0, firer the owner) and `Message.Activate` when UnitDelivery's
/// deferment ends (10075DE0, firer the owner). The caller asks for them only
/// when the Rules were read the Ares way (`RuleSet::ares_form`).
pub fn ares_superweapon_messages(
    events: &[SimSoundEvent],
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::match_runtime::hud_message::HudMessage> {
    use crate::app::match_runtime::hud_message::HudMessage;
    use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
    let interner = sim.interner();
    let local = local_owner_name.and_then(|name| interner.get(name));
    let line = |sw_type, message, firer| {
        Some(HudMessage::AresSuperWeaponMessage {
            sw_type,
            message,
            firer,
        })
    };
    events
        .iter()
        .filter_map(|event| match *event {
            SimSoundEvent::SuperWeaponDetected { owner, sw_type } => {
                super_weapon_detection_admitted(
                    sim.client_world(),
                    rules,
                    owner,
                    sw_type,
                    local_owner_name,
                )
                .then(|| line(sw_type, M::Detected, Some(owner)))
                .flatten()
            }
            SimSoundEvent::SuperWeaponReady { owner, .. }
            | SimSoundEvent::SuperWeaponInsufficientFunds { owner, .. }
                if Some(owner) != local =>
            {
                None
            }
            SimSoundEvent::SuperWeaponReady { owner, sw_type } => {
                line(sw_type, M::Ready, Some(owner))
            }
            SimSoundEvent::SuperWeaponInsufficientFunds { owner, sw_type } => {
                line(sw_type, M::InsufficientFunds, Some(owner))
            }
            SimSoundEvent::AresSuperWeaponDrainRefused { sw_type, .. } => {
                (!sim.session().is_observer_view())
                    .then(|| line(sw_type, M::InsufficientFunds, local))
                    .flatten()
            }
            SimSoundEvent::AresSuperWeaponFinished {
                owner,
                sw_type,
                message: true,
                ..
            }
            | SimSoundEvent::AresLightningStormApproaching { owner, sw_type } => {
                line(sw_type, M::Launch, Some(owner))
            }
            SimSoundEvent::AresSuperWeaponActivated { owner, sw_type } => {
                line(sw_type, M::Activate, Some(owner))
            }
            // SW_PsychicDominator::AbortFire10070780: only for IsPlayer.
            SimSoundEvent::AresSuperWeaponAborted { owner, sw_type } if Some(owner) == local => {
                line(sw_type, M::Abort, Some(owner))
            }
            SimSoundEvent::PhobosSuperWeaponActivated { owner, sw_type } => {
                let local = local?;
                let audience = if owner == local {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Owner
                } else if sim.house_alliances().is_allied(interner, owner, local) {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Allies
                } else {
                    crate::rules::phobos_superweapon::PhobosActivatedAudience::Enemies
                };
                Some(HudMessage::PhobosSuperWeaponMessage {
                    owner,
                    sw_type,
                    audience,
                })
            }
            SimSoundEvent::PhobosSuperWeaponLinkedAcquired { owner, sw_type }
                if Some(owner) == local =>
            {
                Some(HudMessage::PhobosSuperWeaponLinkedAcquired { owner, sw_type })
            }
            _ => None,
        })
        .collect()
}

fn wall_sell_sound_for_local(
    receiver_name: &str,
    local_owner: Option<&str>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<GameSoundEvent> {
    if !local_owner.is_some_and(|local| local.eq_ignore_ascii_case(receiver_name)) {
        return None;
    }
    let rules = rules?;
    Some(GameSoundEvent::UiSound {
        sound_id: rules.sound_name(rules.general.sell_sound.as_deref()?),
    })
}

/// The `[AudioVisual] BaseUnderAttackSound` siren that follows an accepted
/// under-attack EVA line.
///
/// `HouseClass::NotifyUnderAttack`: the shared tail at
/// `0x004F95B8..0x004F95CF` loads `Rules+0x184` and plays it through
/// `VocClass::PlayAtPos @ 0x00750920` with pan `0x2000` and volume `1.0f`,
/// immediately after the EVA call at `0x004F95B3`. The ore-miner branch at
/// `0x004F94FB` plays its own EVA and then jumps (`0x004F9500 JMP`) to
/// `LAB_004F95D4`, past
/// the siren — so a harvester under attack is announced but not sirened.
/// Callers apply the `CreateRadarEvent @ 0x0065FA70` accept gate
/// (`0x004F95A5`) before reaching here.
fn base_under_attack_siren(
    miner: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<GameSoundEvent> {
    if miner {
        return None;
    }
    let sound_id = rules
        .general
        .base_under_attack_sound
        .as_deref()
        .filter(|id| !id.is_empty())?;
    Some(GameSoundEvent::BaseUnderAttackSfx {
        sound_id: rules.sound_name(sound_id),
    })
}

/// VoxClass::PlayEVA reads the listening client's defeated flag (A8B538).
fn superweapon_activation_eva(
    line: Option<&str>,
    sim: ClientWorld<'_>,
    local_owner_name: Option<&str>,
) -> Option<GameSoundEvent> {
    let line = line.filter(|_| {
        sim.session().is_observer_view()
            || (local_owner_name.is_some() && !sim.local_player_defeated())
    })?;
    Some(GameSoundEvent::SuperWeaponActivated {
        sound_id: crate::rules::ruleset::SoundName::Static(""),
        source: None,
        eva_event: Some(line.to_owned()),
    })
}

/// The Ready line `VoxClass::RemoveFromQueues @ 0x00752A40` drops after the
/// local player's launch: the nuclear missile's case 0 drops its own
/// (`0x006CDE16`, `EVA_NuclearMissileReady`), the Iron Curtain's case 1 its own
/// (`0x006CD060`, `EVA_IronCurtainReady`), the Lightning Storm's case 2 its
/// own (`0x006CCDAB`, `EVA_LightningStormReady`), the Chrono Warp's case 4 the
/// Chronosphere's (`0x006CCD2D`, `EVA_ChronosphereReady`), the Psychic
/// Dominator's case 7 its own (`0x006CCE52`, `EVA_PsychicDominatorReady`),
/// and cases 5, 6, 8, 9 and 11
/// theirs through the shared tail `0x006CD51E`: the paradrops
/// `EVA_ReinforcementsReady` (`0x006CD519`), the Spy Plane
/// `EVA_SpyPlaneReady` (`0x006CD702`), the Genetic Mutator
/// `EVA_GeneticMutatorReady` (`0x006CDA5D`), the Psychic Reveal
/// `EVA_PsychicRevealReady` (`0x006CD7DD`); the Force Shield's case 10 its own
/// (`0x006CD2C6`, `EVA_ForceShieldReady`). Each tail also clears the local
/// selection (`super_selection::follow_selection_writes`).
fn launch_drops_ready_line(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
) -> Option<&'static str> {
    use crate::rules::superweapon_type::SuperWeaponKind as K;
    match kind {
        K::MultiMissile => Some("EVA_NuclearMissileReady"),
        K::IronCurtain => Some("EVA_IronCurtainReady"),
        K::LightningStorm => Some("EVA_LightningStormReady"),
        K::ChronoWarp => Some("EVA_ChronosphereReady"),
        K::PsychicDominator => Some("EVA_PsychicDominatorReady"),
        K::ParaDrop | K::AmerParaDrop => Some("EVA_ReinforcementsReady"),
        K::SpyPlane => Some("EVA_SpyPlaneReady"),
        K::GeneticConverter => Some("EVA_GeneticMutatorReady"),
        K::ForceShield => Some("EVA_ForceShieldReady"),
        K::PsychicReveal => Some("EVA_PsychicRevealReady"),
        _ => None,
    }
}

/// Whether a tactical two-party `SimSoundEvent::TacticalVocAt` cue
/// (`YuriMindControlSound`, NPatch `MindClearedSound`) is audible to the local
/// listener:
/// - the local viewer is observing via live watcher observer view
///   (`watcher_observes`), replay observer view (`replay_observer`), or a
///   seated lobby observer house (`is_observer_house`);
/// - the local viewer is watching a running non-campaign match in unseated
///   All-view (`local_owner_name` and `current_house` both `None`); or
/// - any involved house passes native `HouseClass::IsHumanPlayer @ 0x0050B6F0`
///   or delegated tactical control (`ControlProjection::can_order`).
fn tactical_voc_at_audible_to_listener(
    sim: ClientWorld<'_>,
    local_owner_name: Option<&str>,
    houses: &[crate::sim::intern::InternedId],
) -> bool {
    let session = sim.session();
    if session.watcher_observes() || session.replay_observer() {
        return true;
    }
    let listener = match local_owner_name {
        Some(name) => sim
            .houses()
            .order()
            .iter()
            .copied()
            .find(|&house| sim.interner().resolve(house).eq_ignore_ascii_case(name)),
        None => session.current_house(),
    };
    if listener.is_some_and(|owner| session.is_observer_house(owner)) {
        return true;
    }
    if local_owner_name.is_none()
        && listener.is_none()
        && session.started()
        && session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Campaign
    {
        return true;
    }
    let control = sim.control_projection();
    houses
        .iter()
        .any(|&house| sim.house_is_human_player(house) || control.can_order(house))
}

/// The PlayerPtr test (`[0x00A83D4C]` compared inline, or the owned-by-player
/// byte `Techno+0x41A`): the owner is the local player, the scenario's current
/// house. Arms whose native sites call `HouseClass::IsHumanPlayer @
/// 0x0050B6F0` ask [`Simulation::house_is_human_player`] instead.
fn owner_is_local(
    interner: &crate::sim::intern::StringInterner,
    owner: crate::sim::intern::InternedId,
    local_owner_name: Option<&str>,
) -> bool {
    let owner_str = interner.resolve(owner);
    local_owner_name.is_some_and(|local| local.eq_ignore_ascii_case(owner_str))
}

/// Phobos `TechnoTypeExt::EVA.Sold` for one resolved type: `None` keeps the
/// stock sale line, `Some(None)` is native's explicit none (silence), and
/// `Some(Some(name))` is the replacement cue.
fn phobos_eva_sold(
    rules: &RuleSet,
    sim: ClientWorld<'_>,
    type_id: crate::sim::intern::InternedId,
) -> Option<Option<String>> {
    rules
        .object(sim.interner().resolve(type_id))
        .and_then(|object| object.phobos_eva_sold())
        .map(|cue| cue.map(str::to_owned))
}

/// The outcome line: `HouseClass::Flag_To_Win 0x004FCBA9` plays
/// `EVA_YouAreVictorious` (`0x00824C2C`) and `Flag_To_Lose 0x004FCDA1`
/// `EVA_YouHaveLost` (`0x00824C08`), both with `EDX = -1` (the entry's own
/// type; stock rows are STANDARD NORMAL). The side column is the consumer's.
pub fn outcome_eva_event(
    kind: crate::sim::house_state::HouseOutcomeKind,
    campaign: bool,
) -> &'static str {
    //Campaign branches4FCB62/4FCD4B use distinct registered EVA names
    //at824C54/824CAC; multiplayer branches use824C2C/824C08.
    match (kind, campaign) {
        (crate::sim::house_state::HouseOutcomeKind::Victory, true) => "EVA_MissionAccomplished",
        (crate::sim::house_state::HouseOutcomeKind::Defeat, true) => "EVA_MissionFailed",
        (crate::sim::house_state::HouseOutcomeKind::Victory, false) => "EVA_YouAreVictorious",
        (crate::sim::house_state::HouseOutcomeKind::Defeat, false) => "EVA_YouHaveLost",
    }
}

pub fn anim_world_sound_source(world: crate::sim::anim_class::AnimWorldCoord) -> SoundSource {
    let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
    let screen = crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
    SoundSource::new(screen, (rx, ry))
}

/// What one superweapon `Type=` case plays when it fires.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuperWeaponLaunchCue<'a> {
    /// `[AudioVisual]` (or the type's own `StartSound=`) cue name, if any.
    pub sound_id: Option<&'a str>,
    /// `true` when the cue plays at the target coordinate. Every launch cue
    /// this table still carries is positional; the one non-positional cue in
    /// the system, `StormSound`, is not a launch cue at all — see
    /// [`SimSoundEvent::LightningStormBegan`].
    pub positional: bool,
    /// `evamd.ini` event name, if the case plays one. Every site passes type
    /// `-1`, so the entry's own `Type=`/`Priority=` route it.
    pub eva_event: Option<&'static str>,
}

/// The launch cue table of `SuperClass::Launch @ 0x006CC390`.
///
/// Native switches on `*(param_1[10] + 0xB4)` — the launched
/// `SuperWeaponTypeClass`'s `Type=` index, whose name table is the 12 pointers
/// at `0x008425C0` (`MultiMissile`, `IronCurtain`, `LightningStorm`,
/// `ChronoSphere`, `ChronoWarp`, `ParaDrop`, `AmerParaDrop`,
/// `PsychicDominator`, `SpyPlane`, `GeneticConverter`, `ForceShield`,
/// `PsychicReveal`), i.e. exactly [`SuperWeaponKind`]'s order. Per case:
///
/// | `Type=` | cue | EVA |
/// |---|---|---|
/// | `MultiMissile` | `[Rules+0x174]` `DigSound` at target (`0x006CDCAE`, and `0x006CDDE9` on the silo branch) | `EVA_NuclearMissileLaunched` (`0x006CDC98`, `0x006CDE01`) |
/// | `IronCurtain` | — | `EVA_IronCurtainActivated` (`0x006CCF21`) |
/// | `LightningStorm` | — (the `StormSound` cue is deferred, see [`SimSoundEvent::LightningStormBegan`]) | `EVA_LightningStormCreated` (`0x006CCD81`) |
/// | `ChronoSphere` | — | — |
/// | `ChronoWarp` | — | `EVA_ChronosphereActivated` (`0x006CCD03`) |
/// | `ParaDrop`, `AmerParaDrop`, `SpyPlane` | — | — |
/// | `PsychicDominator` | `[Rules+0x24C]` at target (`0x006CCE28`) | `EVA_PsychicDominatorActivated` (`0x006CCDFA`) |
/// | `GeneticConverter` | `[Rules+0x250]` at target (`0x006CD8D3`) | `EVA_GeneticMutatorActivated` (`0x006CD8BD`) |
/// | `ForceShield` | the **type's own** `StartSound=` (`SuperWeaponTypeClass+0xC4`, key at `0x00818418`) at target, skipped when `-1` (`0x006CD16B CMP ECX,-1 ; JZ`), through `VocClass::PlayAt @ 0x007509E0` (`0x006CD176`) | — |
/// | `PsychicReveal` | `[Rules+0x254]` at target (`0x006CD7BF`) | — |
///
/// Every EVA call sits behind `MOV EAX,[0x00A8B538] ; TEST ; JNZ` and nothing
/// else — not the launching house — so an enemy launch announces itself too.
/// `0x00A8B538` is the client-side defeated/spectating flag
/// (`HouseClass::MPlayer_Defeated @ 0x004FC205` sets it to 1); the dispatch
/// reads it as [`crate::sim::world::Simulation::local_player_defeated`].
pub fn superweapon_launch_cue<'a>(
    kind: crate::rules::superweapon_type::SuperWeaponKind,
    general: &'a crate::rules::ruleset::GeneralRules,
    start_sound: Option<&'a str>,
) -> SuperWeaponLaunchCue<'a> {
    use crate::rules::superweapon_type::SuperWeaponKind as K;
    let positional = SuperWeaponLaunchCue {
        positional: true,
        ..Default::default()
    };
    match kind {
        K::MultiMissile => SuperWeaponLaunchCue {
            // DigSound is ordered against this EVA by the silo/one-time arm.
            eva_event: Some("EVA_NuclearMissileLaunched"),
            ..Default::default()
        },
        K::IronCurtain => SuperWeaponLaunchCue {
            eva_event: Some("EVA_IronCurtainActivated"),
            ..Default::default()
        },
        // Case 2 plays the EVA line and nothing else at launch. It hands
        // `[Rules+0x1794]` (`LightningDeferment`, stock 250) to
        // `LightningStorm::Start @ 0x00539EB0`, whose `if (param_2 != 0)`
        // early return fires before the `StormSound` call at `0x0053A044` —
        // so the cue belongs to the deferment expiry, not to the launch.
        // [`SimSoundEvent::LightningStormBegan`] carries it.
        K::LightningStorm => SuperWeaponLaunchCue {
            eva_event: Some("EVA_LightningStormCreated"),
            ..Default::default()
        },
        K::ChronoWarp => SuperWeaponLaunchCue {
            eva_event: Some("EVA_ChronosphereActivated"),
            ..Default::default()
        },
        K::PsychicDominator => SuperWeaponLaunchCue {
            sound_id: general.psychic_dominator_activate_sound.as_deref(),
            // `evamd.ini [EVA_PsychicDominatorActivated] Type=QUEUE` — and all
            // three of its faction values are `Dummy`, so on retail data the
            // line resolves to a zero-sample entry and is inaudible; only the
            // `[AudioVisual]` cue is heard.
            eva_event: Some("EVA_PsychicDominatorActivated"),
            ..positional
        },
        K::GeneticConverter => SuperWeaponLaunchCue {
            sound_id: general.genetic_mutator_activate_sound.as_deref(),
            // `evamd.ini [EVA_GeneticMutatorActivated] Type=QUEUE`.
            eva_event: Some("EVA_GeneticMutatorActivated"),
            ..positional
        },
        K::ForceShield => SuperWeaponLaunchCue {
            sound_id: start_sound.map(str::trim).filter(|s| !s.is_empty()),
            ..positional
        },
        K::PsychicReveal => SuperWeaponLaunchCue {
            sound_id: general.psychic_reveal_activate_sound.as_deref(),
            ..positional
        },
        // Cases 3, 5, 6 and 8 reach neither a `VocClass` nor a `VoxClass` call.
        // New handlers resolve their retained Ares EVA above this stock table;
        // their common sound uses the separate ordered presentation fact.
        K::ChronoSphere
        | K::ParaDrop
        | K::AmerParaDrop
        | K::SpyPlane
        | K::NoEffect
        | K::GenericWarhead
        | K::UnitDelivery
        | K::HunterSeeker
        | K::Protect
        | K::Battery
        | K::SonarPulse
        | K::EMPulse
        | K::Firestorm
        | K::DropPod
        | K::PsychicGas
        // Firestorm 2.0 SuperClass::Place case 3 (0x60BE21..0x60BEC6) plays
        // nothing either.
        | K::IonCannon => SuperWeaponLaunchCue::default(),
    }
}

/// Ordered HUD facts from the existing House/Super producers. Every client posts
/// `TXT_LIGHTNING_STORM` when a storm starts (`LightningStorm::Start @
/// 0x0053A067`) and `TXT_LIGHTNING_STORM_APPROACHING` at the countdown's
/// warnings (`LightningStorm::Process @ 0x0053AB31`). Only the client whose
/// player owns a refused Super posts ClickFire's line for it:
/// `Msg:LightningStormActive` (`LightningStorm::PrintMessage @ 0x0053AE00`)
/// or `Msg:DominatorActive` (`PsyDom::PrintMessage @ 0x0053B410`).
/// House4F8D5C posts low power only for its local owner, after EVA4F8D14.
pub fn hud_messages(
    events: &[SimSoundEvent],
    interner: &crate::sim::intern::StringInterner,
    local_owner_name: Option<&str>,
) -> Vec<crate::app::match_runtime::hud_message::HudMessage> {
    use crate::app::match_runtime::hud_message::HudMessage;
    events
        .iter()
        .filter_map(|event| match *event {
            SimSoundEvent::LightningStormBegan => {
                Some(HudMessage::SuperWeapon("TXT_LIGHTNING_STORM"))
            }
            SimSoundEvent::LightningStormApproaching => {
                Some(HudMessage::SuperWeapon("TXT_LIGHTNING_STORM_APPROACHING"))
            }
            SimSoundEvent::LightningStormRefused { owner } => {
                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::SuperWeapon("Msg:LightningStormActive"))
            }
            SimSoundEvent::PsychicDominatorRefused { owner } => {
                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::SuperWeapon("Msg:DominatorActive"))
            }
            SimSoundEvent::AresSuperWeaponRefused { owner, sw_type } => {
                // Ares10038ECE compares the event House with PlayerPtr.
                owner_is_local(interner, owner, local_owner_name)
                    .then_some(HudMessage::AresSuperWeaponRefused(sw_type))
            }
            // House4F8D14/4F8D5C emits voice and text at the same admitted
            // guard edge. Consume the fact even if audio was delivered inline.
            SimSoundEvent::HouseEva {
                owner,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            } => owner_is_local(interner, owner, local_owner_name).then_some(HudMessage::LowPower),
            // Both MPlayer_Defeated branches post the line; the sim already
            // left out the observer House.
            SimSoundEvent::PlayerDefeated { house } => Some(HudMessage::PlayerDefeated(house)),
            // GAMESPEED names its House unless it is PlayerPtr (0x004C795B).
            SimSoundEvent::GameSpeedChanged { house } => {
                (!owner_is_local(interner, house, local_owner_name))
                    .then_some(HudMessage::PlayerChangedSpeed(house))
            }
            // Every client prints the line; the sim decided whether it is due.
            SimSoundEvent::AllianceChanged {
                owner,
                other,
                formed,
                line: true,
                ..
            } => Some(HudMessage::Alliance {
                owner,
                other,
                formed,
            }),
            _ => None,
        })
        .collect()
}

fn cloak_sound_for_app(
    sound_id: crate::rules::ruleset::SoundName,
    rx: u16,
    ry: u16,
    sub_x: crate::util::fixed_math::SimFixed,
    sub_y: crate::util::fixed_math::SimFixed,
    world_z_leptons: i32,
) -> GameSoundEvent {
    let (sx, sy) =
        crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world_z_leptons);
    GameSoundEvent::CloakSound {
        sound_id,
        source: Some(SoundSource::new((sx, sy), (rx, ry))),
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::app::match_runtime::hud_message::HudMessage;
    use crate::util::fixed_math::SimFixed;

    fn dispatch_rules() -> RuleSet {
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nFixtureOnly=1\n[InfantryTypes]\n0=E1\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [E1]\nVoiceFeedback=Feedback\n\
             [AudioVisual]\nBaseUnderAttackSound=Siren\n",
        ))
        .unwrap()
    }

    #[test]
    fn trigger_eva_dispatch_preserves_original_index_history_without_listener_gates() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_action_values.json",
        ))
        .unwrap();
        let history = rows
            .iter()
            .find(|row| row["case_kind"] == "eva_history")
            .unwrap();
        let indices: Vec<i32> = history["history"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|step| step["calls"].as_array().unwrap())
            .filter(|call| call["call"] == "QueueVoice")
            .map(|call| call["index"].as_i64().unwrap() as i32)
            .collect();
        assert_eq!(indices.len(), 7);
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            indices
                .iter()
                .map(|&index| SimSoundEvent::TriggerEva { index }),
            Simulation::new().client_world(),
            &dispatch_rules(),
            None,
            &mut |_| panic!("original TAction21 does not create or gate on a radar event"),
            &mut output,
            None,
        );
        let observed: Vec<_> = output
            .drain()
            .into_iter()
            .map(|event| match event {
                GameSoundEvent::TriggerEva { index } => index,
                other => panic!("unexpected event {other:?}"),
            })
            .collect();
        assert_eq!(observed, indices);
    }

    /// Original458200 calls global Voc before radar15 and speaks only when
    /// that radar request accepts. Simulation already admitted House50B6F0;
    /// a campaign human need not be the local-owner name used by other arms.
    #[test]
    fn building_abandoned_dispatch_matches_native_sound_radar_and_eva_order() {
        use crate::sim::radar::{RadarEventRequest, RadarEventType};
        use std::cell::RefCell;

        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/garrison_oracle/allegiance.json",
        ))
        .unwrap();
        assert_eq!(fixture["schema_version"], 1);
        let rules = dispatch_rules();
        for name in [
            "empty_player_abandons",
            "radar_refusal_suppresses_eva",
            "campaign_human_abandons",
            "campaign_player_control_abandons",
        ] {
            let row = fixture["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["name"] == name)
                .unwrap();
            let input = &row["input"];
            let calls = row["output"]["calls"].as_array().unwrap();
            let native_sound = calls
                .iter()
                .find(|call| call["op"] == "abandoned_sound")
                .unwrap();
            assert_eq!(native_sound["pan"], 0x2000);
            assert_eq!(native_sound["volume_bits"], "3f800000");
            assert_eq!(native_sound["handle"], 0);
            let native_radar = calls
                .iter()
                .find(|call| call["op"] == "radar_event")
                .unwrap();
            let request = RadarEventRequest::new(
                RadarEventType::StructureAbandoned,
                native_radar["cell"][0].as_u64().unwrap() as u16,
                native_radar["cell"][1].as_u64().unwrap() as u16,
            );
            assert_eq!(
                request.event_type as u8,
                native_radar["event"].as_u64().unwrap() as u8
            );
            let mut sim = Simulation::new();
            sim.session_mut_for_test().set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                    input["game_mode"].as_u64().unwrap() != 0,
                ),
            );
            let houses = input["houses"].as_array().unwrap();
            let owner_name = houses[input["current_owner"].as_u64().unwrap() as usize]["name"]
                .as_str()
                .unwrap();
            let local_name = houses[input["local_house"].as_u64().unwrap() as usize]["name"]
                .as_str()
                .unwrap();
            let owner = sim.intern(owner_name);
            let type_id = sim.intern("GAPILL");
            let sound_name = format!("NativeSound{}", native_sound["sound"].as_i64().unwrap());
            let events = [
                SimSoundEvent::VocCentered {
                    sound_id: rules.sound_name(&sound_name),
                },
                SimSoundEvent::StructureAbandoned {
                    owner,
                    type_id,
                    radar: request,
                },
            ];
            let observed = RefCell::new(Vec::new());
            let mut gate = |actual| {
                assert_eq!(actual, request, "{name}");
                observed.borrow_mut().push("radar_event");
                native_radar["accepted"].as_bool().unwrap()
            };
            let mut output = SoundEventQueue::new();
            // Observe each prepared producer event at the existing dispatcher
            // boundary, preserving one ledger across the sound and radar calls.
            // The producer's choice/order is replayed separately in sim tests.
            for event in events {
                dispatch_sim_sound_events(
                    [event],
                    sim.client_world(),
                    &rules,
                    Some(local_name),
                    &mut gate,
                    &mut output,
                    None,
                );
                for emitted in output.drain() {
                    match emitted {
                        GameSoundEvent::VocAt {
                            sound_id,
                            source: None,
                        } => {
                            assert_eq!(sound_id.name_in(&rules), sound_name, "{name}");
                            observed.borrow_mut().push("abandoned_sound");
                        }
                        GameSoundEvent::Eva {
                            event,
                            type_override: None,
                        } => {
                            assert_eq!(event, "EVA_StructureAbandoned", "{name}");
                            observed.borrow_mut().push("abandoned_eva");
                        }
                        unexpected => panic!("{name}: unexpected event {unexpected:?}"),
                    }
                }
            }
            let expected = calls
                .iter()
                .map(|call| call["op"].as_str().unwrap())
                .filter(|op| matches!(*op, "abandoned_sound" | "radar_event" | "abandoned_eva"))
                .collect::<Vec<_>>();
            assert_eq!(*observed.borrow(), expected, "{name}");
        }
    }

    /// PlanMgr638120 emits the add cue only after node admission; dispatch
    /// preserves that event and plays it solely for its local owning house.
    #[test]
    fn planning_add_sound_uses_retail_rule_and_local_admitted_event() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut rules = retail.rules;
        let expected = rules
            .general
            .add_planning_mode_command_sound
            .clone()
            .expect("retail planning add sound");
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let events = [
            SimSoundEvent::PlanningNodeAdded { owner: remote },
            SimSoundEvent::PlanningNodeAdded { owner: local },
        ];
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            events.clone(),
            sim.client_world(),
            &rules,
            Some("LOCAL"),
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(matches!(output.drain().as_slice(),
            [GameSoundEvent::UiSound { sound_id }] if sound_id.name_in(&rules) == expected));
        dispatch_sim_sound_events(
            events.clone(),
            sim.client_world(),
            &rules,
            None,
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(output.drain().is_empty());
        rules.general.add_planning_mode_command_sound = None;
        dispatch_sim_sound_events(
            events,
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut |_| panic!("planning add is not a radar event"),
            &mut output,
            None,
        );
        assert!(output.drain().is_empty());
    }

    /// `tools/spy_infiltration_oracle.json`: the radar event and the EVA
    /// lines `BuildingClass::Infiltrate` (`0x004571E0`) asks for on the local
    /// player's machine, through the dispatcher and its radar admission.
    #[test]
    fn infiltration_announcements_match_the_original() {
        use crate::sim::spy_infiltration::spy_infiltration_tests::{HOUSES, replay, rows};
        for row in rows() {
            let name = row["name"].as_str().unwrap();
            let local = HOUSES
                .iter()
                .find(|(role, _)| row["local"] == *role)
                .unwrap()
                .1;
            let mut replayed = replay(&row);
            // The local player's machine: PlayerPtr is the local house.
            let local_id = replayed.sim.intern(local);
            replayed
                .sim
                .session_mut_for_test()
                .set_current_house_for_test(Some(local_id));
            let events = replayed.sim.take_sound_events_for_test();
            let mut asked = Vec::new();
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                events,
                replayed.sim.client_world(),
                &replayed.rules,
                Some(local),
                &mut |request| {
                    asked.push(serde_json::json!([
                        request.event_type as i32,
                        [request.rx, request.ry]
                    ]));
                    row["radar_accepted"].as_bool().unwrap()
                },
                &mut output,
                None,
            );
            let expected = row["expected"]["events"].as_array().unwrap();
            let of_kind = |kind: &str| -> Vec<serde_json::Value> {
                expected
                    .iter()
                    .filter(|event| event[0] == kind)
                    .map(|event| match kind {
                        "radar_event" => serde_json::json!([event[1], event[2]]),
                        _ => event[1].clone(),
                    })
                    .collect()
            };
            assert_eq!(asked, of_kind("radar_event"), "{name}: the radar event");
            let spoken: Vec<serde_json::Value> = output
                .drain()
                .iter()
                .map(|event| serde_json::json!(event.sound_id(Some(replayed.rules.sound_names()))))
                .collect();
            assert_eq!(spoken, of_kind("eva"), "{name}: the EVA lines");
        }
    }

    #[test]
    fn dispatcher_preserves_resolved_feedback_before_the_building_cue() {
        let rules = dispatch_rules();
        let sim = Simulation::new();
        let before = sim.rng_state();
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                SimSoundEvent::VocAt {
                    sound_id: crate::rules::ruleset::SoundName::Unlisted("Feedback".into()),
                    audible_to: None,
                    rx: 3,
                    ry: 4,
                    sub_x: SimFixed::from_num(61),
                    sub_y: SimFixed::from_num(174),
                    world_z_leptons: 104,
                },
                SimSoundEvent::VocAtCoord {
                    sound_id: crate::rules::ruleset::SoundName::Unlisted("Damaged".into()),
                    coordinate: crate::sim::components::DriveCoord {
                        x: 3 * 256 + 61,
                        y: 4 * 256 + 174,
                        z: 104,
                    },
                    flags: 0,
                },
            ],
            sim.client_world(),
            &rules,
            Some("DifferentListener"),
            &mut |_| panic!("these cues have no radar gate"),
            &mut output,
            None,
        );
        let events = output.drain();
        assert_eq!(
            events
                .iter()
                .map(|event| event.sound_id(Some(rules.sound_names())))
                .collect::<Vec<_>>(),
            ["Feedback", "Damaged"]
        );
        let source = events[0].source().unwrap();
        assert!(matches!(&events[1], GameSoundEvent::VocAtCoord { .. }));
        assert_eq!(events[1].source(), Some(source));
        assert_eq!(source.cell(), (3, 4));
        assert_eq!(
            source.screen_pos(),
            crate::util::lepton::lepton_to_screen_exact_z(
                3,
                4,
                SimFixed::from_num(61),
                SimFixed::from_num(174),
                104,
            )
        );
        assert_eq!(
            sim.rng_state(),
            before,
            "the app only forwards resolved requests"
        );
    }

    /// A sound for one player alone, such as the repair wrench's click, reaches
    /// them as a cue of their own; one for everybody is part of the battle.
    #[test]
    fn a_sound_for_one_player_alone_is_their_own_cue() {
        use crate::sim::house_state::HouseState;

        let rules = dispatch_rules();
        let mut sim = Simulation::new();
        let player = sim.intern("Americans");
        sim.register_house(HouseState::new(player, 0, Some(player), true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        for (audible_to, own) in [(Some([player, player]), true), (None, false)] {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [SimSoundEvent::VocAt {
                    sound_id: crate::rules::ruleset::SoundName::Static("Click"),
                    audible_to,
                    rx: 3,
                    ry: 4,
                    sub_x: SimFixed::from_num(128),
                    sub_y: SimFixed::from_num(128),
                    world_z_leptons: 0,
                }],
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| panic!("a click has no radar gate"),
                &mut output,
                None,
            );
            let events = output.drain();
            assert_eq!(events.len(), 1);
            assert_eq!(matches!(events[0], GameSoundEvent::OwnCue { .. }), own);
            assert_eq!(events[0].source().map(|place| place.cell()), Some((3, 4)));
        }
    }

    /// `SuperClass::Launch` cases 1, 9 and 11 against the captured
    /// `iron_curtain_launch`, `genetic_launch` and `psychic_launch` lines.
    /// Case 0's branch-dependent order is exercised through the actual order above.
    #[test]
    fn launch_lines_match_native() {
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_sounds_for_test(
            &crate::rules::ini_parser::IniFile::from_str(
                "[General]\nFixtureOnly=1\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
                 [BuildingTypes]\n[SuperWeaponTypes]\n0=IronCurtainSpecial\n\
                 1=GeneticConverterSpecial\n2=PsychicRevealSpecial\n\
                 [IronCurtainSpecial]\nType=IronCurtain\n\
                 [GeneticConverterSpecial]\nType=GeneticConverter\n\
                 [PsychicRevealSpecial]\nType=PsychicReveal\n\
                 [AudioVisual]\nGeneticMutatorActivateSound=GeneticMutatorActivate\n\
                 PsychicRevealActivateSound=PsychicRevealActivate\n",
            ),
            &["GeneticMutatorActivate", "PsychicRevealActivate"],
        )
        .unwrap();
        let oracle: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json"))
                .unwrap();
        let ares = rules.ares_form();
        for (section, name, sound, expected, redirected) in [
            ("iron_curtain_launch", "IronCurtainSpecial", "", 18, false),
            (
                "genetic_launch",
                "GeneticConverterSpecial",
                "GeneticMutatorActivate",
                18,
                true,
            ),
            (
                "psychic_launch",
                "PsychicRevealSpecial",
                "PsychicRevealActivate",
                11,
                false,
            ),
        ] {
            if ares && redirected {
                continue;
            }
            let mut compared = 0;
            for row in oracle[section].as_array().unwrap() {
                let events = row["events"].as_array().unwrap();
                let mut sim = Simulation::new();
                if row["mute"] == true {
                    let local = sim.intern("Local");
                    let mut house =
                        crate::sim::house_state::HouseState::new(local, 0, None, true, 0, 10);
                    house.set_is_defeated_for_test(true);
                    sim.houses_mut_for_test().register(house);
                    sim.session_mut_for_test()
                        .set_current_house_for_test(Some(local));
                }
                let owner = sim.intern(if row["player"] == true {
                    "Local"
                } else {
                    "Remote"
                });
                let sw_type = sim.intern(name);
                let launched =
                    (row["charged"] == true).then_some(SimSoundEvent::SuperWeaponLaunched {
                        owner,
                        sw_type,
                        world: crate::sim::components::DriveCoord::cell(40, 40, 0).into(),
                    });
                let mut output = SoundEventQueue::new();
                dispatch_sim_sound_events(
                    launched,
                    sim.client_world(),
                    &rules,
                    Some("LOCAL"),
                    &mut |_| true,
                    &mut output,
                    None,
                );
                let lines: Vec<String> = output
                    .drain()
                    .into_iter()
                    .flat_map(|event| match event {
                        // The cue is a retained 750E20 request at the target
                        // with flags 0 (`PUSH 0` at each Launch site), never
                        // a one-shot riding on the EVA event.
                        GameSoundEvent::SuperWeaponActivated {
                            eva_event,
                            sound_id,
                            source: None,
                        } if sound_id.name_in(&rules).is_empty() => eva_event
                            .map(|line| format!("eva {line}"))
                            .into_iter()
                            .collect(),
                        GameSoundEvent::VocAtCoord {
                            sound_id,
                            coordinate,
                            flags: 0,
                            ..
                        } if coordinate == [40 * 256 + 128, 40 * 256 + 128, 0] => {
                            vec![format!("play {}", sound_id.name_in(&rules))]
                        }
                        GameSoundEvent::EvaRemove { event } => vec![format!("remove {event}")],
                        other => panic!("{other:?}"),
                    })
                    .collect();
                let mut native = Vec::new();
                for event in events {
                    match event[0].as_str().unwrap() {
                        "eva" => native.push(format!("eva {}", event[1].as_str().unwrap())),
                        "play_at" => native.push(format!("play {sound}")),
                        "vox_find" => native.push(format!("remove {}", event[1].as_str().unwrap())),
                        _ => {}
                    }
                }
                assert_eq!(lines, native, "{row}");
                compared += 1;
            }
            assert_eq!(compared, expected, "{section}");
        }
    }

    /// Case 10 is the only one whose cue comes off the *type* object
    /// (`SuperWeaponTypeClass+0xC4`, `StartSound=`), and `0x006CD16B CMP
    /// ECX,-1 ; JZ 0x006CD17B` skips it when the type authors none. Stock
    /// `[ForceShieldSpecial]` is the only `[SuperWeaponTypes]` section that
    /// does author it.
    #[test]
    fn force_shield_takes_its_cue_from_the_launched_type_not_from_audiovisual() {
        //6CEBCE..6CEBD8 retains the resolved type cue across an unknown
        // later read; exercise its actual early dispatcher and cleanup tail.
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::sound_ini::SoundRegistry;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[SuperWeaponTypes]\n0=Shield\n[Shield]\nType=ForceShield\n\
             StartSound=forceshieldstarting\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Shield]\nStartSound=MissingStart\n"),
        );
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let sounds =
            SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=ForceShieldStarting\n"));
        rules.bind_type_sound_references(processed.ini(), &sounds);
        assert_eq!(
            rules.super_weapon("Shield").unwrap().start_sound.as_deref(),
            Some("ForceShieldStarting")
        );
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let sw_type = sim.intern("Shield");
        let world = crate::sim::anim_class::AnimWorldCoord {
            x: -257,
            y: 1537,
            z: 104,
        };
        let dispatch = |rules: &RuleSet, event| {
            let mut output = SoundEventQueue::new();
            dispatch_sim_sound_events(
                [event],
                sim.client_world(),
                rules,
                Some("LOCAL"),
                &mut |_| panic!("ForceShield sound has no radar admission"),
                &mut output,
                None,
            );
            output.drain()
        };
        // The first case uses the retained reader result. Empty and absent
        // boundary inputs stay silent through the shared cue owner.
        for cue in [Some("ForceShieldStarting"), None, Some("  ")] {
            rules.super_weapons.values_mut().next().unwrap().start_sound = cue.map(str::to_owned);
            let early = dispatch(
                &rules,
                SimSoundEvent::SuperWeaponActivation { sw_type, world },
            );
            if cue == Some("ForceShieldStarting") {
                assert!(matches!(early.as_slice(), [GameSoundEvent::VocAt {
                    sound_id, source: Some(_),
                }] if sound_id.name_in(&rules) == "ForceShieldStarting"));
            } else {
                assert!(early.is_empty());
            }
            for owner in [local, remote] {
                let tail = dispatch(
                    &rules,
                    SimSoundEvent::SuperWeaponLaunched {
                        owner,
                        sw_type,
                        world,
                    },
                );
                if owner == local {
                    assert!(
                        matches!(tail.as_slice(), [GameSoundEvent::EvaRemove { event }]
                        if event == "EVA_ForceShieldReady")
                    );
                } else {
                    assert!(tail.is_empty());
                }
            }
        }
    }

    /// GAMESPEED names its House unless it is PlayerPtr (`0x004C795B`).
    #[test]
    fn a_game_speed_names_its_house_unless_it_is_this_players() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::GameSpeedChanged { house: other },
            SimSoundEvent::GameSpeedChanged { house: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("Local")),
            [HudMessage::PlayerChangedSpeed(other)]
        );
    }

    /// MPlayer_Defeated posts its line in both branches (`0x004FC271`,
    /// `0x004FC34F`) and plays `EVA_YouHaveLost` for the local House
    /// (`0x004FC2EA`), `EVA_PlayerDefeated` for any other (`0x004FC3BC`).
    /// A same-frame Flag_To_Lose line is the duplicate VoxQueue drops
    /// (`audio::vox` `duplicate_rule_matches_entry_and_type`).
    #[test]
    fn a_defeat_names_the_house_and_tells_the_local_player_they_lost() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::PlayerDefeated { house: other },
            SimSoundEvent::PlayerDefeated { house: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("Local")),
            [
                HudMessage::PlayerDefeated(other),
                HudMessage::PlayerDefeated(local)
            ]
        );
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            events,
            sim.client_world(),
            &dispatch_rules(),
            Some("Local"),
            &mut |_| panic!("a defeat is not a radar event"),
            &mut output,
            None,
        );
        let evas: Vec<String> = output
            .drain()
            .into_iter()
            .filter_map(|event| match event {
                GameSoundEvent::Eva { event, .. } => Some(event),
                _ => None,
            })
            .collect();
        assert_eq!(evas, ["EVA_PlayerDefeated", "EVA_YouHaveLost"]);
    }

    #[test]
    fn low_power_advice_posts_its_local_message_in_event_order() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let events = [
            SimSoundEvent::LightningStormBegan,
            SimSoundEvent::HouseEva {
                owner: other,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            },
            SimSoundEvent::HouseEva {
                owner: local,
                event: crate::sim::house_eva::EVA_LOW_POWER,
            },
            SimSoundEvent::HouseEva {
                owner: local,
                event: crate::sim::house_eva::EVA_INSUFFICIENT_FUNDS,
            },
            SimSoundEvent::PsychicDominatorRefused { owner: local },
        ];
        assert_eq!(
            hud_messages(&events, sim.interner(), Some("local")),
            [
                HudMessage::SuperWeapon("TXT_LIGHTNING_STORM"),
                HudMessage::LowPower,
                HudMessage::SuperWeapon("Msg:DominatorActive")
            ],
            "House4F8D14's admitted EVA also posts4F8D5C's localized row"
        );
    }

    #[test]
    fn yuri_mind_control_tactical_voc_at_plays_for_players_observers_spectators_and_delegates() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
        use crate::sim::house_state::HouseState;
        use crate::sim::scenario_session::ScenarioGameMode;

        let rules = RuleSet::from_ini_with_sounds_for_test(
            &IniFile::from_str(
                "[AudioVisual]\nYuriMindControlSound=YuriMindControl\nGenericClick=MenuClick\n",
            ),
            &["YuriMindControl", "MenuClick"],
        )
        .unwrap();
        let mut sim = Simulation::with_seed(42);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        let yuri = sim.intern("Yuri");
        let victim = sim.intern("Allies");
        let bystander = sim.intern("Soviets");
        let observer = sim.intern("Observer");
        sim.register_house(HouseState::new(yuri, 0, Some(yuri), false, 2, 10));
        sim.register_house(HouseState::new(victim, 1, Some(victim), false, 0, 10));
        sim.register_house(HouseState::new(bystander, 2, Some(bystander), true, 1, 10));
        sim.register_house(HouseState::new(observer, 3, Some(observer), true, 0, 10));
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![observer]);

        let tactical_event = |a, b| SimSoundEvent::TacticalVocAt {
            sound_id: rules.sound_name("YuriMindControl"),
            audible_to: [a, b],
            rx: 10,
            ry: 12,
            sub_x: SimFixed::from_num(128),
            sub_y: SimFixed::from_num(128),
            world_z_leptons: 0,
        };
        let ai_repair_click = |owner| SimSoundEvent::VocAt {
            sound_id: rules.sound_name("MenuClick"),
            audible_to: Some([owner, owner]),
            rx: 10,
            ry: 12,
            sub_x: SimFixed::from_num(128),
            sub_y: SimFixed::from_num(128),
            world_z_leptons: 0,
        };
        let heard =
            |sim: &Simulation, event: SimSoundEvent, name: &str, local_name: Option<&str>| {
                let mut output = SoundEventQueue::new();
                dispatch_sim_sound_events(
                    [event],
                    sim.client_world(),
                    &rules,
                    local_name,
                    &mut |_| panic!("VocAt/TacticalVocAt have no radar gate"),
                    &mut output,
                    None,
                );
                output
                    .drain()
                    .iter()
                    .any(|e| e.sound_id(Some(rules.sound_names())) == name)
            };

        // Before scenario start, unseated All-view stays silent.
        sim.session_mut_for_test().set_current_house_for_test(None);
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            None
        ));

        sim.publish_scenario_started();

        // Uninvolved living third-party player: stays silent (native parity).
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(bystander));
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Soviets")
        ));

        // Involved playing player (either capturer or victim): plays.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(yuri));
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Yuri")
        ));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(victim));
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Allies")
        ));

        // Seated lobby observer watching AI-vs-AI: hears mind control
        // (case-insensitive), but NOT AI ToggleRepair UI clicks.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(observer));
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Observer")
        ));
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("observer")
        ));
        assert!(!heard(
            &sim,
            ai_repair_click(yuri),
            "MenuClick",
            Some("Observer")
        ));

        // Replay observer view hears mind control even while focused on an
        // uninvolved house, and never leaks AI repair clicks.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(bystander));
        sim.set_replay_observer(true);
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Soviets")
        ));
        assert!(!heard(
            &sim,
            ai_repair_click(yuri),
            "MenuClick",
            Some("Soviets")
        ));
        sim.set_replay_observer(false);
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Soviets")
        ));

        // Live watcher (LAN/online): hears mind control in observer sidebar
        // view (`observe`), stays scoped to followed player when following an
        // uninvolved house, and never leaks AI repair clicks.
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Lan);
        sim.install_watcher();
        assert!(sim.observe());
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Soviets")
        ));
        assert!(!heard(
            &sim,
            ai_repair_click(yuri),
            "MenuClick",
            Some("Soviets")
        ));
        assert!(sim.follow_house(bystander));
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("Soviets")
        ));
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);

        // Running unseated All-view spectator hears mind control (not AI clicks),
        // while an unknown explicit listener name or Campaign mode stays silent.
        sim.session_mut_for_test().set_current_house_for_test(None);
        assert!(heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            None
        ));
        assert!(!heard(&sim, ai_repair_click(yuri), "MenuClick", None));
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            Some("UnknownHouse")
        ));
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Campaign);
        assert!(!heard(
            &sim,
            tactical_event(yuri, victim),
            "YuriMindControl",
            None
        ));

        // Delegated UnitsOnly co-op partner over Yuri hears mind control, but
        // NOT Yuri's building repair UI clicks.
        let mut sim_coop = Simulation::with_seed(43);
        sim_coop
            .session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Lan);
        let yuri_c = sim_coop.intern("Yuri");
        let victim_c = sim_coop.intern("Allies");
        let delegate_c = sim_coop.intern("Soviets");
        sim_coop.register_house(HouseState::new(yuri_c, 0, Some(yuri_c), false, 2, 10));
        sim_coop.register_house(HouseState::new(victim_c, 1, Some(victim_c), false, 0, 10));
        sim_coop.register_house(HouseState::new(
            delegate_c,
            2,
            Some(delegate_c),
            true,
            1,
            10,
        ));
        sim_coop
            .session_mut_for_test()
            .set_current_house_for_test(Some(delegate_c));
        sim_coop
            .session_mut_for_test()
            .install_shared_house_sources_for_test(vec![0, 1, 2], Some(2));
        sim_coop
            .install_control_grants(vec![ControlGrant {
                source: 2,
                house: 0,
                level: ControlGrantLevel::UnitsOnly,
            }])
            .unwrap();
        assert!(heard(
            &sim_coop,
            tactical_event(yuri_c, victim_c),
            "YuriMindControl",
            Some("Soviets"),
        ));
        assert!(!heard(
            &sim_coop,
            ai_repair_click(yuri_c),
            "MenuClick",
            Some("Soviets"),
        ));
    }

    #[test]
    fn observer_view_silences_private_player_eva_but_keeps_global_announcements() {
        use crate::sim::house_state::{HouseOutcomeKind, HouseState};
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::Simulation;

        let rules = RuleSet::empty_for_test();
        let mut sim = Simulation::with_seed(99);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Wol);
        let p0 = sim.intern("PlayerZero");
        let p1 = sim.intern("PlayerOne");
        let unit_type = sim.intern("MTNK");
        sim.register_house(HouseState::new(p0, 0, Some(p0), true, 0, 10));
        sim.register_house(HouseState::new(p1, 1, Some(p1), true, 1, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(p0));
        sim.install_watcher();

        let dispatch_evas = |sim: &Simulation, events: Vec<SimSoundEvent>| {
            let mut out = SoundEventQueue::new();
            dispatch_sim_sound_events(
                events,
                sim.client_world(),
                &rules,
                Some("PlayerZero"),
                &mut |_| true,
                &mut out,
                None,
            );
            out.drain()
                .into_iter()
                .filter_map(|event| match event {
                    GameSoundEvent::Eva { event, .. } => Some(event),
                    GameSoundEvent::BridgeRepaired {
                        eva_event: Some(event),
                        ..
                    } => Some(event),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let sample = || {
            vec![
                SimSoundEvent::BuildingComplete {
                    owner: p0,
                    type_id: unit_type,
                },
                SimSoundEvent::UnitComplete {
                    owner: p0,
                    radar: crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitReady,
                        1,
                        1,
                    ),
                    type_id: unit_type,
                },
                SimSoundEvent::HouseEva {
                    owner: p0,
                    event: crate::sim::house_eva::EVA_LOW_POWER,
                },
                SimSoundEvent::UnitRepaired {
                    owner: p0,
                    owner_admitted: true,
                    radar: crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitReady,
                        2,
                        2,
                    ),
                },
                SimSoundEvent::BridgeRepaired {
                    world: crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
                    radar: Some(crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitReady,
                        3,
                        3,
                    )),
                },
                SimSoundEvent::AllianceChanged {
                    owner: p0,
                    other: p1,
                    formed: true,
                    line: true,
                    eva: Some(crate::sim::world::AllianceEva::Formed),
                },
                SimSoundEvent::MatchOutcome {
                    owner: p0,
                    kind: HouseOutcomeKind::Defeat,
                },
                SimSoundEvent::PlayerDefeated { house: p0 },
                SimSoundEvent::LightningStormApproaching,
            ]
        };

        // Live-watch Observer Mode silences Player 0's private EVA alerts and
        // personal outcome, while keeping global defeat and storm warnings.
        assert!(sim.observe());
        assert_eq!(
            dispatch_evas(&sim, sample()),
            vec![
                eva_producers::EVA_PLAYER_DEFEATED.to_string(),
                "EVA_LightningStormCreated".to_string(),
            ]
        );

        // Tabbing to Player 0 hears Player 0's base EVA, still never speaking a
        // personal victory/defeat line to a live watcher.
        assert!(sim.follow_house(p0));
        let followed = dispatch_evas(&sim, sample());
        assert!(followed.contains(&"EVA_ConstructionComplete".to_string()));
        assert!(followed.contains(&"EVA_UnitReady".to_string()));
        assert!(followed.contains(&"EVA_LowPower".to_string()));
        assert!(followed.contains(&eva_producers::EVA_PLAYER_DEFEATED.to_string()));
        assert!(!followed.contains(&"EVA_YouAreVictorious".to_string()));
        assert!(!followed.contains(&"EVA_YouHaveLost".to_string()));

        // Replay Observer Mode matches live-watch Observer Mode.
        sim.set_replay_observer(true);
        assert_eq!(
            dispatch_evas(&sim, sample()),
            vec![
                eva_producers::EVA_PLAYER_DEFEATED.to_string(),
                "EVA_LightningStormCreated".to_string(),
            ]
        );
    }

    #[test]
    fn gated_dispatch_drops_eva_group_but_keeps_text_and_radar() {
        use crate::app::match_audio::EvaNotificationThrottle;
        use crate::app::match_runtime::hud_message::HudMessage;
        use crate::sim::radar::{RadarEventRequest, RadarEventType};

        let mut rules = dispatch_rules();
        rules.general.base_under_attack_sound = Some("BaseUnderAttackSiren".to_string());
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        let radar = RadarEventRequest::new(RadarEventType::BaseUnderAttack, 10, 12);
        let event = || SimSoundEvent::UnderAttack {
            owner,
            miner: false,
            radar,
            rx: 10,
            ry: 12,
        };

        let mut throttle = EvaNotificationThrottle::default();
        throttle.set_setting(3); // High: 1 per 10s
        assert!(throttle.admit(0), "spend the single High credit at t=0");

        let mut radar_calls = 0usize;
        let mut hud_text = Vec::new();
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events_gated(
            [event()],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| {
                radar_calls += 1;
                true
            },
            &mut output,
            Some(&mut hud_text),
            Some((&mut throttle, 0)),
        );
        assert_eq!(radar_calls, 1, "radar admission still runs when throttled");
        assert!(
            output.drain().is_empty(),
            "throttled UnderAttack drops both EVA voice and BaseUnderAttackSfx"
        );
        assert_eq!(
            hud_text,
            vec![HudMessage::EvaTextLine {
                label: "VERA:EvaBaseUnderAttack",
            }]
        );

        // Un-gated dispatch keeps exact original voice + siren behavior.
        let mut ungated_output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [event()],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut ungated_output,
            None,
        );
        let drained = ungated_output.drain();
        assert_eq!(drained.len(), 2);
        assert!(matches!(
            &drained[0],
            GameSoundEvent::Eva { event, .. } if event == "EVA_OurBaseIsUnderAttack"
        ));
        assert!(matches!(
            &drained[1],
            GameSoundEvent::BaseUnderAttackSfx { .. }
        ));

        // Composite BridgeRepaired keeps its spatial cue while dropping only
        // its EVA line when throttled, and EvaRemove / MatchOutcome bypass the
        // throttle.
        rules.bridge_rules.repair_sound = Some("BridgeRepairSfx".to_string());
        let mut bridge_out = SoundEventQueue::new();
        dispatch_sim_sound_events_gated(
            [SimSoundEvent::BridgeRepaired {
                world: crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
                radar: Some(RadarEventRequest::new(RadarEventType::UnitReady, 3, 3)),
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut bridge_out,
            None,
            Some((&mut throttle, 0)),
        );
        let bridge_events = bridge_out.drain();
        assert_eq!(bridge_events.len(), 1);
        assert!(matches!(
            &bridge_events[0],
            GameSoundEvent::BridgeRepaired {
                eva_event: None,
                source: Some(_),
                ..
            }
        ));

        let mut verdict_out = SoundEventQueue::new();
        let mut outcome_sim = Simulation::new();
        let human = outcome_sim.intern("Americans");
        outcome_sim.register_house(crate::sim::house_state::HouseState::new(
            human,
            0,
            Some(human),
            true,
            0,
            10,
        ));
        dispatch_sim_sound_events_gated(
            [SimSoundEvent::MatchOutcome {
                owner: human,
                kind: crate::sim::house_state::HouseOutcomeKind::Victory,
            }],
            outcome_sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut verdict_out,
            None,
            Some((&mut throttle, 0)),
        );
        let verdict_events = verdict_out.drain();
        assert_eq!(verdict_events.len(), 1);
        assert!(matches!(
            &verdict_events[0],
            GameSoundEvent::Eva { event, .. } if event == "EVA_MissionAccomplished"
        ));
    }

    /// With the budget spent, a superweapon launch, a map's scripted speech
    /// and the player's own defeat still play; routine lines do not.
    #[test]
    fn critical_eva_lines_play_with_the_budget_spent() {
        use crate::app::match_audio::EvaNotificationThrottle;

        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[SuperWeaponTypes]\n0=Nuke\n1=Curtain\n[Nuke]\nType=MultiMissile\n\
             [Curtain]\nType=IronCurtain\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let other = sim.intern("Other");
        let nuke = sim.intern("Nuke");
        let curtain = sim.intern("Curtain");
        let world = crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 };
        let mut throttle = EvaNotificationThrottle::default();
        throttle.set_setting(3);
        assert!(throttle.admit(0), "spend the only credit");

        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events_gated(
            [
                SimSoundEvent::CannotDeployHere { owner: local },
                SimSoundEvent::SuperWeaponActivation {
                    sw_type: nuke,
                    world,
                },
                SimSoundEvent::SuperWeaponLaunched {
                    owner: other,
                    sw_type: curtain,
                    world,
                },
                SimSoundEvent::TriggerEva { index: 3 },
                SimSoundEvent::PlayerDefeated { house: other },
                SimSoundEvent::PlayerDefeated { house: local },
            ],
            sim.client_world(),
            &rules,
            Some("Local"),
            &mut |_| true,
            &mut output,
            None,
            Some((&mut throttle, 0)),
        );
        let lines: Vec<String> = output
            .drain()
            .into_iter()
            .filter_map(|event| match event {
                GameSoundEvent::SuperWeaponActivated { eva_event, .. } => eva_event,
                GameSoundEvent::Eva { event, .. } => Some(event),
                GameSoundEvent::TriggerEva { index } => Some(format!("trigger {index}")),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            [
                "EVA_NuclearMissileLaunched",
                "EVA_IronCurtainActivated",
                "trigger 3",
                "EVA_YouHaveLost",
            ]
        );
    }

    fn eva_sold_rules() -> RuleSet {
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [BuildingTypes]\n0=TYPED\n1=PLAIN\n[VehicleTypes]\n0=UNIT\n\
             [TYPED]\nStrength=1\nEVA.Sold=EVA_CustomSold\n\
             [PLAIN]\nStrength=1\n[UNIT]\nStrength=1\n",
        ))
        .unwrap()
    }

    fn eva_event_names(output: &mut SoundEventQueue) -> Vec<String> {
        output
            .drain()
            .into_iter()
            .filter_map(|event| match event {
                GameSoundEvent::Eva { event, .. } => Some(event),
                _ => None,
            })
            .collect()
    }

    /// `BuildingClass_Mi_Selling_EVASold_UndeploysInto` hook 0x449CC1
    /// (`Ext/Building/Hooks.Selling.cpp:73-79`): a sold building's `EVA.Sold`
    /// replaces `EVA_StructureSold` for the local owner only.
    #[test]
    fn a_sold_building_prefers_the_types_eva_sold() {
        let rules = eva_sold_rules();
        let mut sim = Simulation::new();
        let americans = sim.intern("Americans");
        let russians = sim.intern("Russians");
        let typed = sim.intern("TYPED");
        let plain = sim.intern("PLAIN");

        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [SimSoundEvent::StructureSold {
                owner: americans,
                type_id: typed,
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut output,
            None,
        );
        assert_eq!(eva_event_names(&mut output), ["EVA_CustomSold"]);

        dispatch_sim_sound_events(
            [SimSoundEvent::StructureSold {
                owner: americans,
                type_id: plain,
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut output,
            None,
        );
        assert_eq!(eva_event_names(&mut output), ["EVA_StructureSold"]);

        dispatch_sim_sound_events(
            [SimSoundEvent::StructureSold {
                owner: russians,
                type_id: typed,
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut output,
            None,
        );
        assert!(eva_event_names(&mut output).is_empty());
    }

    /// `FootClass_Sell` hook 0x4D9F7B (`Ext/Building/Hooks.Selling.cpp:18-21`):
    /// the type-authored sale cue reaches the queue under the same local-owner
    /// test the stock `HouseEva` arm applies.
    #[test]
    fn a_sold_unit_cue_is_forwarded_for_the_local_owner_only() {
        let rules = eva_sold_rules();
        let mut sim = Simulation::new();
        let americans = sim.intern("Americans");
        let russians = sim.intern("Russians");

        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [SimSoundEvent::HouseEvaNamed {
                owner: americans,
                event: "EVA_CustomSold".to_owned(),
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut output,
            None,
        );
        assert_eq!(eva_event_names(&mut output), ["EVA_CustomSold"]);

        dispatch_sim_sound_events(
            [SimSoundEvent::HouseEvaNamed {
                owner: russians,
                event: "EVA_CustomSold".to_owned(),
            }],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| true,
            &mut output,
            None,
        );
        assert!(eva_event_names(&mut output).is_empty());
    }

    fn voice_created_global_rules(is_global: bool) -> RuleSet {
        let value = if is_global { "yes" } else { "no" };
        RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[AudioVisual]\nIsVoiceCreatedGlobal={value}\n\
             [VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=1\n"
        )))
        .unwrap()
    }

    /// `Ext/House/Hooks.UnitFromFactory.cpp:7-13`: with
    /// `[AudioVisual] IsVoiceCreatedGlobal=yes`, the `0x4FB63A` hook skips
    /// `VoxClass::Play(EVA_UnitReady)` unconditionally, after the radar accept
    /// (`0x4FB631`) has already run. With the switch off the stock line and
    /// its accessibility row stay.
    #[test]
    fn unit_complete_is_suppressed_when_voice_created_global_is_yes() {
        for is_global in [false, true] {
            let rules = voice_created_global_rules(is_global);
            let mut sim = Simulation::new();
            let owner = sim.intern("Americans");
            sim.register_house(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
            let unit = sim.intern("UNIT");
            let mut output = SoundEventQueue::new();
            let mut hud_text = Vec::new();
            let mut radar_calls = 0usize;
            dispatch_sim_sound_events(
                [SimSoundEvent::UnitComplete {
                    owner,
                    radar: crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitReady,
                        3,
                        4,
                    ),
                    type_id: unit,
                }],
                sim.client_world(),
                &rules,
                Some("Americans"),
                &mut |_| {
                    radar_calls += 1;
                    true
                },
                &mut output,
                Some(&mut hud_text),
            );
            assert_eq!(
                radar_calls, 1,
                "radar admission precedes the EVA suppression hook"
            );
            let events = output.drain();
            if is_global {
                assert!(events.is_empty(), "global switch drops EVA_UnitReady");
                assert!(hud_text.is_empty(), "the text row shares the EVA gate");
            } else {
                assert!(events.iter().any(|event| matches!(
                    event,
                    GameSoundEvent::Eva { event, .. } if event == "EVA_UnitReady"
                )));
                assert_eq!(hud_text.len(), 1);
            }
        }
    }
}
