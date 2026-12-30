//! LAN's full options and roster wire codec (`Layer::Services`), which a VERA
//! host sends in VS31 setup payloads (`crate::net::lan_messages::extended_setup`)
//! in place of gamemd's Options and Roster packets (`0x005E3720`, `0x005E8EA0`).
//! The payloads are projections: `MatchSession` retains participants, choices,
//! map and readiness; `lan_service_driver::options` applies them through the
//! setup dialog.

use std::net::SocketAddr;

use anyhow::{Result, anyhow, ensure};

use crate::app::match_protocol::campaign_room::CampaignRoom;
use crate::app::match_protocol::maps::{
    GeneratedMapManifest, transfer_length, validate_room_map_name,
};
use crate::app::match_protocol::network_setup::{HostOptions, NetworkSetupRequest};
use crate::app::match_runtime::session::{
    MatchSession, NetworkAiOptions, NetworkMapMetadata, NetworkRosterEntry, NetworkVacancy,
};
use crate::app::shell_network_setup::agreement::MultiplayerAgreement;
use crate::net::lan_messages::{SessionScope, game_name_hash, setup};
use crate::skirmish_launch::{
    AiDifficulty, NETWORK_PLAYER_SLOT_COUNT, SkirmishAiSlot, SkirmishLaunchMode,
    SkirmishLaunchOptions,
};

use super::{LanService, PeerAdmission, active_game_name, direct, remote_sources};

/// The host's full options (`SetupKind::Options`), replaced whole on every
/// revision. Only a game of the same build reads them: the join refuses any
/// other (reason 8), and a guest refuses options that name another build as
/// invalid (`admit_host_room`).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtendedOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_inis: Option<crate::rules::room_inis::RoomIniManifest>,
    pub agreement: MultiplayerAgreement,
    /// Live OptionsClass speed, written by the options parser at 0x005E4DE1.
    pub current_speed: u32,
    /// The setup trackbar value at 0x005E4E01, copied at launch (0x005E74AA).
    pub game_speed: i32,
    pub admissions: Vec<ExtendedAdmission>,
    pub body: TaggedOptionsBody,
    /// VERA: the host's Auto-ready, whether the room's guests accept by
    /// themselves; sent only while off, and missing is on, as before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_ready: Option<bool>,
    /// VERA: ordered Multi-Mod folder stack active on the host when Multi-Mod
    /// Mode is in use, so guests can diagnose load-order mismatches in chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_mod_order: Option<Vec<String>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaggedOptionsBody {
    Stock {
        random_map: Option<GeneratedMapManifest>,
        room: HostRoom,
    },
    Campaign {
        room: CampaignRoom,
        seed: u32,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum OptionsRefusal {
    #[error("invalid LAN options JSON: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("invalid LAN room speeds: applied {current_speed}, selected {game_speed}")]
    InvalidSpeed { current_speed: u32, game_speed: i32 },
}

impl ExtendedOptions {
    pub fn decode(bytes: &[u8]) -> std::result::Result<Self, OptionsRefusal> {
        let options: Self = serde_json::from_slice(bytes)?;
        let selectable = crate::sim::game_options::is_selectable_game_speed;
        if !u8::try_from(options.current_speed).is_ok_and(selectable)
            || !u8::try_from(options.game_speed).is_ok_and(selectable)
        {
            return Err(OptionsRefusal::InvalidSpeed {
                current_speed: options.current_speed,
                game_speed: options.game_speed,
            });
        }
        Ok(options)
    }

    pub fn apply_current_speed(
        &self,
        options: &mut crate::ui::shell::in_game_options_state::InGameOptionsState,
    ) {
        options.game_speed = self.current_speed;
    }
}

/// What a guest applies to its own setup ([`host_options`]): the room's
/// options whole, its mode and map, and each player's and AI row's choices
/// as shell values (gamemd's options string `0x005DBB60` wrote these words).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostRoom {
    pub seed: u32,
    #[serde(with = "StockRoomSettings")]
    pub options: SkirmishLaunchOptions,
    pub mode: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_alliances: Option<ModeAlliances>,
    pub cooperative_difficulty: i32,
    pub selected_map_file: String,
    pub map_metadata: NetworkMapMetadata,
    pub humans: Vec<HumanChoices>,
    /// Every row's AI words, active and inactive ([`NetworkAiOptions`]).
    pub ai: [NetworkAiOptions; NETWORK_PLAYER_SLOT_COUNT],
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeAlliances {
    pub allies_allowed: bool,
    pub must_ally: bool,
}

// Project the shared stock options schema onto the LAN body. The envelope
// owns game_speed, so reading this body leaves that member for host_options.
// A remote derive checks field names and types against the common options.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "SkirmishLaunchOptions", deny_unknown_fields)]
struct StockRoomSettings {
    starting_credits: i32,
    unit_count: i32,
    tech_level: i32,
    #[serde(skip)]
    game_speed: i32,
    default_ai_difficulty: i32,
    short_game: bool,
    bases: bool,
    bridges_destroyable: bool,
    super_weapons: bool,
    build_off_ally: bool,
    crates: bool,
    mcv_redeploy: bool,
    fog_of_war: bool,
    shroud: bool,
    tiberium_grows: bool,
    multi_engineer: bool,
    harvester_truce: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_harvester_auto_attack: bool,
    #[serde(default, skip_serializing_if = "crate::skirmish_launch::is_zero_u16")]
    upgrade_crate_limit: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    extra_upgrade_crates: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    computer_takeover: bool,
    ally_change_allowed: bool,
    #[serde(
        default,
        skip_serializing_if = "crate::sim::game_options::RoomBans::is_empty"
    )]
    bans: crate::sim::game_options::RoomBans,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    teams: Option<u8>,
    #[serde(default, skip_serializing)]
    auto_balance: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    queue: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::skirmish_launch::HostRules::is_empty"
    )]
    host_rules: crate::skirmish_launch::HostRules,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::skirmish_launch::seat_credits_input"
    )]
    seat_credits: Vec<crate::skirmish_launch::SeatCredits>,
}

/// One player's row by name: side (-3 watching, -2 Random), colour (-2
/// Random), start and team.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct HumanChoices {
    pub name: String,
    pub country: i32,
    pub color: i32,
    pub start: i32,
    pub team: i32,
}

/// Host-authored admission projection for native Type3 assembly, derived from
/// Session and replaced with each complete snapshot. Only Session admits a
/// participant/address; a stale Type3 cannot replace the host's current proof.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ExtendedAdmission {
    pub name: String,
    pub endpoint: SocketAddr,
    pub identity: PeerAdmission,
}

/// The host's last admitted room, kept for a player whose Type3 comes after
/// it; replaced on every revision and cleared with the visit.
pub struct ReceivedOptions {
    pub scope: SessionScope,
    pub envelope: ExtendedOptions,
}

impl ReceivedOptions {
    pub fn for_scope(&self, scope: SessionScope) -> Option<&ExtendedOptions> {
        (self.scope == scope).then_some(&self.envelope)
    }
}

pub fn build_extended_admissions(
    service: &LanService,
    session: &MatchSession,
) -> Vec<ExtendedAdmission> {
    session
        .network_setup()
        .expect("projected setup")
        .humans
        .iter()
        .enumerate()
        .filter_map(|(source, human)| {
            let endpoint = session.network_endpoint(source)?;
            Some(ExtendedAdmission {
                name: human.name.clone(),
                endpoint,
                identity: service.peer_admissions.get(&endpoint)?.identity,
            })
        })
        .collect()
}

pub fn queue_payload(
    lan_service: Option<&mut LanService>,
    session: &MatchSession,
    kind: crate::net::lan_messages::extended_setup::SetupKind,
    payload: Vec<u8>,
) -> Result<bool> {
    let endpoints = remote_sources(session)
        .into_iter()
        .filter_map(|source| session.network_endpoint(source))
        .collect::<Vec<_>>();
    let game =
        active_game_name(lan_service.as_deref(), session).ok_or_else(|| anyhow!("no active LAN game"))?;
    let mut scoped = game_name_hash(&game).to_le_bytes().to_vec();
    scoped.extend_from_slice(&payload);
    let service = lan_service.ok_or_else(|| anyhow!("no LAN service"))?;
    // Packet7 must already be in a new guest's receive queue before any
    // full setup can arrive. The same ACK boundary also serializes complete
    // extended snapshots across native global backpressure and reordering.
    if service.queued_setup_count() != 0 {
        return Ok(false);
    }
    let previous_scope = service.ensure_host_scope()?;
    service.setup_generation = service
        .setup_generation
        .checked_add(1)
        .ok_or_else(|| anyhow!("LAN setup generation exhausted"))?;
    let scope = SessionScope {
        epoch: previous_scope.epoch,
        revision: service.setup_generation,
    };
    let parts = crate::net::lan_messages::extended_setup::encode(kind, scope, &scoped)?;
    let packets = endpoints
        .into_iter()
        .flat_map(|endpoint| {
            parts
                .iter()
                .map(move |part| (part.clone(), direct(endpoint)))
        })
        .collect::<Vec<_>>();
    let admitted = service.queue_setup(packets.into_iter())?;
    if admitted && kind == crate::net::lan_messages::extended_setup::SetupKind::Options {
        service.setup_scope = Some(scope);
    }
    Ok(admitted)
}

pub fn publish_roster(
    lan_service: Option<&mut LanService>,
    session: &MatchSession,
) -> Result<bool> {
    ensure!(session.host(), "only the host publishes a LAN roster");
    // A VERA room's spectator rows may lie past the native eight.
    let rows = if session.network_several_observers()
        || session
            .network_setup_capacity()
            .is_some_and(|capacity| capacity > 8)
    {
        NETWORK_PLAYER_SLOT_COUNT
    } else {
        8
    };
    let names = projected_roster(session)?;
    let names = &names[..rows];
    queue_payload(
        lan_service,
        session,
        crate::net::lan_messages::extended_setup::SetupKind::Roster,
        serde_json::to_vec(names)?,
    )
}

pub fn accepts_guest_setup(session: &MatchSession, setup_dialog: bool) -> bool {
    // VS31 is dispatched before loading and live packet handling. Those
    // phases retain the admission scope and immutable launch, but only an
    // editable setup has capacity and a dialog that can accept a revision.
    setup_dialog && !session.host() && session.network_setup_capacity().is_some()
}

pub fn admit_host_room(
    service: &mut LanService,
    session: &MatchSession,
    modes: &[crate::skirmish_modes::SkirmishGameMode],
    scope: SessionScope,
    options: &ExtendedOptions,
    host: &(String, SocketAddr),
) -> Result<(Option<HostOptions>, Vec<SocketAddr>)> {
    // The join admits only this build (reason 8, and the guest's own check
    // of the host's proof), so options naming another are not this room's.
    ensure!(
        options.agreement.version == service.build_version(),
        "LAN options name another build"
    );
    ensure!(
        crate::map::source::valid_source_sha256(&options.agreement.rules_digest),
        "invalid LAN rules agreement"
    );
    ensure!(
        options
            .host_inis
            .as_ref()
            .is_none_or(|m| m.valid() && matches!(options.body, TaggedOptionsBody::Stock { .. })),
        "invalid LAN room rules"
    );
    if let TaggedOptionsBody::Stock { room, .. } = &options.body {
        validate_room_map_name(&room.selected_map_file)?;
        transfer_length(&room.map_metadata)?;
    }
    ensure!(
        options.admissions.len() <= NETWORK_PLAYER_SLOT_COUNT,
        "too many LAN admission proofs"
    );
    if let Some(mod_order) = options.host_mod_order.as_ref() {
        ensure!(
            mod_order.len() <= crate::util::multi_mod_manifest::MAX_MOD_LAYERS
                && mod_order.iter().all(|name| {
                    !name.is_empty()
                        && name.len() <= 64
                        && !name.chars().any(char::is_control)
                }),
            "invalid LAN host mod order"
        );
    }
    let mut endpoints = std::collections::BTreeMap::new();
    let mut names = std::collections::BTreeSet::new();
    for admission in &options.admissions {
        let mut endpoint = admission.endpoint;
        // Scope numbers are local to each machine. Reach a link-local peer
        // through the interface on which this guest heard the host.
        if let SocketAddr::V6(peer) = &mut endpoint
            && peer.ip().is_unicast_link_local()
        {
            let SocketAddr::V6(host_addr) = host.1 else {
                anyhow::bail!("link-local peer without an IPv6 host");
            };
            peer.set_scope_id(host_addr.scope_id());
        }
        ensure!(
            super::lobby::direct_target(endpoint) == Some(endpoint)
                && service.same_lan_route(host.1, endpoint)
                && endpoint != host.1
                && endpoints.insert(endpoint, admission).is_none()
                && names.insert(admission.name.to_ascii_lowercase())
                && !admission.name.eq_ignore_ascii_case(&host.0)
                && admission.identity.join_nonce != [0; 16]
                && admission.identity.admission_nonce != [0; 16],
            "invalid LAN admission proof projection"
        );
    }
    let launch = session.network_setup().ok_or_else(|| anyhow!("no setup"))?;
    let departed = launch
        .humans
        .iter()
        .enumerate()
        .filter_map(|(source, human)| {
            if source == launch.local_player_index {
                return None;
            }
            let endpoint = session.network_endpoint(source)?;
            let retained = (endpoint == host.1 && host.0.eq_ignore_ascii_case(&human.name))
                || endpoints
                    .get(&endpoint)
                    .is_some_and(|admission| admission.name.eq_ignore_ascii_case(&human.name));
            (!retained).then_some(endpoint)
        })
        .collect::<Vec<_>>();
    // Check the same HostSetup admission used by the setup dialog against
    // the prospective roster before changing the scope, proofs or requests.
    let mut projected = session.clone();
    for &endpoint in &departed {
        if let Some(index) = projected.network_endpoint_source(endpoint) {
            projected.remove_network_participant(index)?;
        }
    }
    let host_setup = match &options.body {
        TaggedOptionsBody::Stock { room, .. } => {
            let host_setup = host_options(&projected, modes, room, options.game_speed)?;
            projected.accept_network_host_setup(
                host_setup.launch.clone(),
                host_setup.vacancies,
                host_setup.map_metadata.player_capacity,
                host_setup.observer_row,
                false,
            )?;
            Some(host_setup)
        }
        TaggedOptionsBody::Campaign { room, .. } => {
            ensure!(
                room.source(&host.0).is_some()
                    && room.player_names().all(|name| {
                        name.eq_ignore_ascii_case(&host.0)
                            || names.contains(&name.to_ascii_lowercase())
                    }),
                "campaign playing roster is outside LAN admissions"
            );
            projected.accept_campaign_room(Some(room.clone()), options.game_speed)?;
            None
        }
    };

    service.setup_scope = Some(scope);
    service.deferred_setup.retain(|request| {
        !matches!(
            request,
            NetworkSetupRequest::Ready(_) | NetworkSetupRequest::MapStatus(_)
        )
    });
    service.setup_agreement = Some(options.agreement.clone());
    service.replace_peer_admissions(
        endpoints
            .into_iter()
            .map(|(endpoint, admission)| (endpoint, admission.name.clone(), admission.identity))
            .chain(std::iter::once((
                host.1,
                host.0.clone(),
                PeerAdmission {
                    join_nonce: [0; 16],
                    admission_nonce: [0; 16],
                },
            ))),
    );
    Ok((host_setup, departed))
}

pub fn validate_host_endpoint(
    session: &MatchSession,
    host: &(String, SocketAddr),
    source: SocketAddr,
    name: &str,
) -> Result<()> {
    ensure!(
        !session.host(),
        "host does not receive guest-authored setup"
    );
    ensure!(
        source == host.1 && name.eq_ignore_ascii_case(&host.0),
        "setup is not from the admitted LAN host"
    );
    if let Some(index) = session.network_endpoint_source(source) {
        ensure!(
            session.network_setup().expect("bound participant").humans[index]
                .name
                .eq_ignore_ascii_case(&host.0),
            "host endpoint belongs to another participant"
        );
    }
    Ok(())
}

pub fn projected_room(
    session: &MatchSession,
    cooperative_difficulty: i32,
) -> Result<HostRoom> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow!("no admitted setup"))?;
    Ok(HostRoom {
        seed: session
            .network_start_seed()
            .ok_or_else(|| anyhow!("host seed is not initialized"))?,
        options: launch.options.clone(),
        mode: launch.mode.id,
        mode_alliances: Some(ModeAlliances {
            allies_allowed: launch.mode.allies_allowed,
            must_ally: launch.mode.must_ally,
        }),
        cooperative_difficulty,
        selected_map_file: launch
            .selected_map_file
            .clone()
            .ok_or_else(|| anyhow!("no selected map filename"))?,
        map_metadata: session
            .network_map_metadata()
            .ok_or_else(|| anyhow!("no selected map metadata"))?
            .clone(),
        humans: launch
            .humans
            .iter()
            .map(|human| HumanChoices {
                name: human.name.clone(),
                country: human.slot.country_shell_value(human.is_observer()),
                color: human.slot.color_shell_value(),
                start: human.slot.start_position.shell_value(),
                team: human.slot.team.shell_value(),
            })
            .collect(),
        ai: std::array::from_fn(|row| {
            session
                .network_ai_options(row as u8)
                .expect("thirty setup rows")
        }),
    })
}

/// The host's room on this guest's own setup, as the options arm of
/// gamemd's parse (`0x005E4DA6` in `0x005E3D10`) applies the host's text:
/// the options, mode and map; each player's row by name, while this guest
/// has admitted them (one whose Type3 comes later takes it on reapply); and an
/// AI on each row whose country word is not -1.
pub fn host_options(
    session: &MatchSession,
    modes: &[crate::skirmish_modes::SkirmishGameMode],
    room: &HostRoom,
    game_speed: i32,
) -> Result<HostOptions> {
    let metadata = &room.map_metadata;
    ensure!(
        metadata.source_sha256.is_empty()
            || crate::map::source::valid_source_sha256(&metadata.source_sha256),
        "invalid map source identity"
    );
    crate::map::source::validate_network_map_name(&room.selected_map_file)?;
    let mut launch = session
        .network_setup()
        .ok_or_else(|| anyhow!("no admitted setup"))?
        .clone();
    launch.options = room.options.clone();
    launch.options.game_speed = game_speed;
    let mode = crate::skirmish_modes::mode_by_id(modes, room.mode)
        .ok_or_else(|| anyhow!("unknown LAN game mode {}", room.mode))?;
    launch.mode = SkirmishLaunchMode::from_game_mode(mode);
    if let Some(flags) = &room.mode_alliances {
        ensure!(
            flags.allies_allowed || !flags.must_ally,
            "invalid mode alliance flags"
        );
        launch.mode.allies_allowed = flags.allies_allowed;
        launch.mode.must_ally = flags.must_ally;
    }
    launch.selected_map_file = Some(room.selected_map_file.clone());
    for choices in &room.humans {
        if let Some(human) = launch
            .humans
            .iter_mut()
            .find(|human| human.name.eq_ignore_ascii_case(&choices.name))
        {
            human.slot = super::picks::decoded_pick(
                &human.slot,
                choices.country,
                choices.color,
                choices.start,
                choices.team,
            )?;
            human.set_observer(choices.country == -3);
        }
    }
    let mut opponents = Vec::new();
    for (row, ai) in (0..).zip(&room.ai) {
        if ai.country == -1 {
            continue;
        }
        let old = session
            .network_row_choices(row)
            .ok_or_else(|| anyhow!("no setup row {row}"))?;
        let choices = super::picks::decoded_pick(&old, ai.country, ai.color, ai.start, ai.team)?;
        opponents.push(SkirmishAiSlot {
            raw_slot_index: row,
            country: choices.country,
            country_random: choices.country_random,
            color_index: choices.color_index,
            color_random: choices.color_random,
            start_position: choices.start_position,
            team: choices.team,
            difficulty: decoded_difficulty(ai.difficulty)?,
        });
    }
    launch.ai_player_count = opponents.len() as i32;
    launch.opponents = opponents;
    let vacancies = std::array::from_fn(|row| {
        session
            .network_vacancy(row as u8)
            .unwrap_or(NetworkVacancy::Open)
    });
    Ok(HostOptions {
        launch,
        map_metadata: metadata.clone(),
        vacancies,
        observer_row: session.network_observer_row(),
        cooperative_difficulty: room.cooperative_difficulty,
        seed: Some(room.seed),
    })
}

pub fn decoded_difficulty(value: i32) -> Result<AiDifficulty> {
    AiDifficulty::from_seat_code(value).ok_or_else(|| anyhow!("invalid AI seat code"))
}

pub fn projected_roster(session: &MatchSession) -> Result<[String; NETWORK_PLAYER_SLOT_COUNT]> {
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow!("no admitted setup"))?;
    Ok(std::array::from_fn(|row| {
        if let Some(human) = launch
            .humans
            .iter()
            .find(|human| human.raw_slot_index == Some(row as u8))
        {
            human.name.clone()
        } else if let Some(ai) = session.network_display_ai(row as u8) {
            match ai {
                AiDifficulty::Easy => setup::EASY_AI,
                AiDifficulty::Normal => setup::MEDIUM_AI,
                AiDifficulty::Hard => setup::HARD_AI,
                AiDifficulty::Vera => setup::VERA_AI,
            }
            .to_owned()
        } else {
            match session
                .network_vacancy(row as u8)
                .unwrap_or(NetworkVacancy::Closed)
            {
                NetworkVacancy::Open => setup::OPEN,
                NetworkVacancy::Closed => setup::CLOSED,
                NetworkVacancy::OpenObserver => setup::OPEN_OBSERVER,
                NetworkVacancy::Waiting => setup::WAITING,
            }
            .to_owned()
        }
    }))
}

pub fn parsed_roster(
    session: &MatchSession,
    names: &[String],
) -> Result<[NetworkRosterEntry; NETWORK_PLAYER_SLOT_COUNT]> {
    ensure!(
        names.len() <= NETWORK_PLAYER_SLOT_COUNT,
        "LAN roster exceeds thirty rows"
    );
    let launch = session
        .network_setup()
        .ok_or_else(|| anyhow!("no admitted setup"))?;
    let mut rows = [NetworkRosterEntry::Vacancy(NetworkVacancy::Open); NETWORK_PLAYER_SLOT_COUNT];
    for (row, name) in names.iter().enumerate() {
        rows[row] = match name.as_str() {
            setup::OPEN => NetworkRosterEntry::Vacancy(NetworkVacancy::Open),
            setup::CLOSED => NetworkRosterEntry::Vacancy(NetworkVacancy::Closed),
            setup::OPEN_OBSERVER => NetworkRosterEntry::Vacancy(NetworkVacancy::OpenObserver),
            setup::EASY_AI => NetworkRosterEntry::Ai(AiDifficulty::Easy),
            setup::MEDIUM_AI => NetworkRosterEntry::Ai(AiDifficulty::Normal),
            setup::HARD_AI => NetworkRosterEntry::Ai(AiDifficulty::Hard),
            setup::VERA_AI => NetworkRosterEntry::Ai(AiDifficulty::Vera),
            _ => launch
                .humans
                .iter()
                .position(|human| human.name == *name)
                .map_or(
                    NetworkRosterEntry::Vacancy(NetworkVacancy::Waiting),
                    NetworkRosterEntry::Human,
                ),
        };
    }
    Ok(rows)
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;
    use crate::app::match_runtime::session::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::{
        LaunchCountry, LaunchStartPosition, LaunchTeam, SkirmishLaunchSession,
    };
    use std::net::Ipv4Addr;

    fn fixture(host: bool) -> MatchSession {
        let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.opponents.clear();
        launch.ai_player_count = 0;
        launch.mode =
            SkirmishLaunchMode::from_game_mode(&crate::skirmish_modes::stock_skirmish_modes()[0]);
        launch.selected_map_file = Some("test.map".into());
        launch.humans.truncate(1);
        launch.humans[0].name = "Host".into();
        launch.humans[0].raw_slot_index = Some(0);
        launch.humans[0].slot.country_random = false;
        launch.humans[0].slot.country = LaunchCountry::America;
        launch.humans[0].slot.color_random = false;
        launch.humans[0].slot.color_index = 0;
        let mut guest = launch.humans[0].clone();
        guest.name = "Guest".into();
        guest.raw_slot_index = Some(1);
        guest.slot.color_index = 2;
        launch.humans.push(guest);
        launch.local_player_index = usize::from(!host);
        launch.options.game_speed = 4;
        launch.options.starting_credits = 9000;
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, host, Some(7), false)
            .unwrap();
        session.set_network_start_seed(0xf1234567).unwrap();
        session
            .accept_network_map_metadata(
                NetworkMapMetadata {
                    display_name: "Høyde地".into(),
                    player_capacity: 8,
                    official: true,
                    byte_length: 123456,
                    digest: "0123456789abcdef0123456789abcdef".into(),
                    source_sha256: String::new(),
                    effective_digest: String::new(),
                },
                None,
                true,
            )
            .unwrap();
        session
    }

    /// The host's room as its guests read it off the wire.
    fn projected_envelope(host: &MatchSession) -> ExtendedOptions {
        let room = projected_room(host, 1).unwrap();
        ExtendedOptions {
            host_inis: None,
            agreement: MultiplayerAgreement {
                version: "test-build".into(),
                rules_digest: "0".repeat(64),
            },
            current_speed: 3,
            game_speed: room.options.game_speed,
            admissions: Vec::new(),
            body: TaggedOptionsBody::Stock {
                random_map: None,
                room,
            },
            auto_ready: None,
            host_mod_order: None,
        }
    }

    fn sent(host: &MatchSession) -> ExtendedOptions {
        let envelope = projected_envelope(host);
        ExtendedOptions::decode(&serde_json::to_vec(&envelope).unwrap()).unwrap()
    }

    fn apply(guest: &mut MatchSession, envelope: &ExtendedOptions) {
        let TaggedOptionsBody::Stock { room, .. } = &envelope.body else {
            panic!("stock test fixture")
        };
        let options = host_options(
            guest,
            &crate::skirmish_modes::stock_skirmish_modes(),
            room,
            envelope.game_speed,
        )
        .unwrap();
        guest
            .accept_network_host_setup(
                options.launch,
                options.vacancies,
                options.map_metadata.player_capacity,
                options.observer_row,
                false,
            )
            .unwrap();
        guest.accept_network_inactive_ai_options(room.ai).unwrap();
    }

    /// The host's Auto-ready rides in its options only while off; a room
    /// whose options carry none is on, as before.
    #[test]
    fn lan_auto_ready_round_trips_and_defaults_on() {
        let host = fixture(true);
        let mut envelope = projected_envelope(&host);
        let on = serde_json::to_value(&envelope).unwrap();
        assert!(on.get("auto_ready").is_none(), "{on}");
        assert_eq!(sent(&host).auto_ready, None);
        envelope.auto_ready = Some(false);
        let bytes = serde_json::to_vec(&envelope).unwrap();
        assert_eq!(ExtendedOptions::decode(&bytes).unwrap().auto_ready, Some(false));
    }

    #[test]
    fn link_local_admissions_use_the_guests_interface_and_reject_collisions() {
        let host = ("Host".to_owned(), "[fe80::1%8]:1234".parse().unwrap());
        let mut guest = fixture(false);
        guest.bind_network_endpoint(&host.0, host.1).unwrap();
        let mut service = super::super::tests::service();
        let scope = service.setup_scope().unwrap();
        let mut envelope = projected_envelope(&fixture(true));
        let TaggedOptionsBody::Stock { room, .. } = &mut envelope.body else {
            panic!("stock fixture")
        };
        room.map_metadata.source_sha256 = "1".repeat(64);
        room.map_metadata.effective_digest = "2".repeat(64);
        let identity = PeerAdmission {
            join_nonce: [3; 16],
            admission_nonce: [4; 16],
        };
        envelope.admissions.push(ExtendedAdmission {
            name: "Guest".into(),
            endpoint: "[fe80::2%3]:1234".parse().unwrap(),
            identity,
        });
        let modes = crate::skirmish_modes::stock_skirmish_modes();
        let apply = |service: &mut LanService, options: &ExtendedOptions| {
            admit_host_room(service, &guest, &modes, scope, options, &host)
        };
        let wire = serde_json::to_vec(&envelope).unwrap();
        apply(&mut service, &ExtendedOptions::decode(&wire).unwrap()).unwrap();
        let mut proof = service.control_proof().unwrap();
        proof.join_nonce = identity.join_nonce;
        proof.admission_nonce = identity.admission_nonce;
        assert!(service.peer_admission_matches("[fe80::2%8]:1234".parse().unwrap(), &proof));
        assert!(!service.peer_admission_matches("[fe80::2%3]:1234".parse().unwrap(), &proof));
        envelope.admissions[0].endpoint = "[fe80::1%3]:1234".parse().unwrap();
        assert!(apply(&mut service, &envelope).is_err());
    }

    #[test]
    fn invalid_options_are_refused_and_stale_options_cannot_reapply() {
        let host = fixture(true);
        let envelope = projected_envelope(&host);
        // An earlier build's layout does not read as this one's.
        let legacy = serde_json::json!({
            "agreement": {"version": "older-build", "rules_digest": "0".repeat(64)},
            "room": {"current_speed": 3, "options": {"game_speed": 4}}
        });
        assert!(matches!(
            ExtendedOptions::decode(&serde_json::to_vec(&legacy).unwrap()),
            Err(OptionsRefusal::Malformed(_))
        ));

        let mut invalid = serde_json::to_value(&envelope).unwrap();
        invalid["current_speed"] = 7.into();
        assert!(matches!(
            ExtendedOptions::decode(&serde_json::to_vec(&invalid).unwrap()),
            Err(OptionsRefusal::InvalidSpeed { .. })
        ));

        let scope = SessionScope {
            epoch: [1; 16],
            revision: 2,
        };
        let saved = ReceivedOptions { scope, envelope };
        assert!(saved.for_scope(scope).is_some());
        let other_visit = SessionScope {
            epoch: [2; 16],
            ..scope
        };
        assert!(saved.for_scope(other_visit).is_none());
        assert!(
            saved
                .for_scope(SessionScope {
                    revision: 1,
                    ..scope
                })
                .is_none()
        );
    }

    #[test]
    fn setup_fragment_admission_ends_at_the_frozen_launch() {
        let mut guest = fixture(false);
        assert!(accepts_guest_setup(&guest, true));
        assert!(!accepts_guest_setup(&guest, false));
        assert!(!accepts_guest_setup(&fixture(true), true));

        guest.prepare_network_timing(2, || 0).unwrap();
        guest.freeze_network_start(0xf1234567, None).unwrap();
        assert!(
            guest.network_setup().is_some(),
            "loading retains the launch"
        );
        assert!(!accepts_guest_setup(&guest, true));
        assert!(!accepts_guest_setup(&guest, false));
    }

    #[test]
    fn roster_reassembly_keeps_its_own_revision_floor() {
        use crate::net::lan_messages::extended_setup::{Reassembly, SetupKind, encode};

        let scope = SessionScope {
            epoch: [2; 16],
            revision: 3,
        };
        let mut receiver = Reassembly::default();
        for (kind, revision, result) in [
            (SetupKind::Options, 4, Some((SetupKind::Options, vec![4]))),
            (SetupKind::Roster, 3, Some((SetupKind::Roster, vec![3]))),
            (SetupKind::Roster, 2, None),
        ] {
            let packet = encode(kind, SessionScope { revision, ..scope }, &[revision as u8])
                .unwrap()
                .pop()
                .unwrap();
            assert_eq!(receiver.receive(&packet, 0).unwrap(), result);
        }
    }

    /// The room's options reach a guest whole, VERA's beside gamemd's, with
    /// an AI on any row.
    #[test]
    fn published_mode_settings_replace_the_hosts_personal_flags_and_reach_the_lan_guest() {
        let mut host = fixture(true);
        let mut guest = fixture(false);
        let original = host.network_setup().unwrap().mode.clone();
        let mut published = original.clone();
        published.allies_allowed = false;
        published.must_ally = false;
        published.random_maps_allowed = false;
        published.map_filter = "official".into();
        host.apply_published_mode(&published).unwrap();
        assert_eq!(host.network_setup().unwrap().mode, published);
        apply(&mut guest, &sent(&host));
        assert!(!guest.network_setup().unwrap().mode.allies_allowed);
        let mut older_echo = original;
        older_echo.id += 1;
        host.apply_published_mode(&older_echo).unwrap();
        assert_eq!(host.network_setup().unwrap().mode, published);
    }

    #[test]
    fn vera_seat_survives_lan_roster_and_options_alongside_brutal() {
        let mut host = fixture(true);
        host.set_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Hard))
            .unwrap();
        host.set_network_row_kind(3, NetworkRowKind::Ai(AiDifficulty::Vera))
            .unwrap();
        let roster = projected_roster(&host).unwrap();
        assert_eq!(roster[2], setup::HARD_AI);
        assert_eq!(roster[3], setup::VERA_AI);
        let mut guest = fixture(false);
        // The options own the launch roster. The separate roster packet owns display rows.
        apply(&mut guest, &sent(&host));
        assert_eq!(
            guest.network_setup().unwrap().opponents,
            host.network_setup().unwrap().opponents
        );
        guest
            .accept_network_roster(parsed_roster(&guest, &roster).unwrap())
            .unwrap();
        assert_eq!(guest.network_display_ai(2), Some(AiDifficulty::Hard));
        assert_eq!(guest.network_display_ai(3), Some(AiDifficulty::Vera));
        assert!(decoded_difficulty(4).is_err());
    }

    #[test]
    fn switching_modes_clears_the_guests_computer_in_both_options_and_roster() {
        let mut host = fixture(true);
        let mut guest = fixture(false);
        host.set_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
        for expected in [Some(AiDifficulty::Normal), None] {
            if expected.is_none() {
                host.select_network_map(
                    SkirmishLaunchMode::stock(4).unwrap(),
                    "test.map".into(),
                    8,
                )
                .unwrap();
            }
            apply(&mut guest, &sent(&host));
            let roster = projected_roster(&host).unwrap();
            guest
                .accept_network_roster(parsed_roster(&guest, &roster).unwrap())
                .unwrap();
            assert_eq!(guest.network_display_ai(2), expected);
            assert_eq!(guest.network_ai_options(2), host.network_ai_options(2));
            let setup = guest.network_setup().unwrap();
            assert_eq!(setup.ai_player_count, i32::from(expected.is_some()));
            assert_eq!(setup.opponents.len(), usize::from(expected.is_some()));
        }
        assert_eq!(guest.network_setup().unwrap().mode.id, 4);
        assert_eq!(guest.network_vacancy(2), Some(NetworkVacancy::Open));
    }

    #[test]
    fn host_options_reach_a_guest_whole() {
        let mut host = fixture(true);
        let mut launch = host.network_setup().unwrap().clone();
        launch.humans[1].set_observer(true);
        host.accept_network_setup(launch, true, Some(7), false)
            .unwrap();
        let mut options = host.network_setup().unwrap().options.clone();
        options.tech_level += 1;
        options.fog_of_war = true;
        options.shroud = true;
        options.bridges_destroyable = !options.bridges_destroyable;
        options.bans.yuri = true;
        options.teams = Some(3);
        options.queue = vec!["Guest".into()];
        options.host_rules.superweapon_limit = 5;
        options.host_rules.retail_pathfinding = true;
        options.host_rules.unit_rebalance = true;
        options.host_rules.dropship_loadout = true;
        options
            .set_seat_credits(vec![crate::skirmish_launch::SeatCredits {
                row: 0,
                player: Some("Host".into()),
                credits: 9050,
            }])
            .unwrap();
        host.set_network_options(options).unwrap();
        host.set_network_row_kind(9, NetworkRowKind::Ai(AiDifficulty::Easy))
            .unwrap();
        let mut guest = fixture(false);
        apply(&mut guest, &sent(&host));
        let (host, guest) = (
            host.network_setup().unwrap(),
            guest.network_setup().unwrap(),
        );
        assert_eq!(guest.options, host.options);
        assert!(guest.humans[1].is_observer());
        assert_eq!(
            guest
                .opponents
                .iter()
                .map(|ai| (ai.raw_slot_index, ai.difficulty))
                .collect::<Vec<_>>(),
            [(9, AiDifficulty::Easy)]
        );
    }

    #[test]
    fn roster_rebinds_rows_without_creating_nodes_and_late_type3_fills_waiting() {
        let mut guest = fixture(false);
        let host_address = SocketAddr::from((Ipv4Addr::LOCALHOST, 1234));
        guest.bind_network_endpoint("Host", host_address).unwrap();
        guest.set_network_player_ready(0, true).unwrap();
        let names = [
            "Guest",
            setup::OPEN,
            "Late",
            setup::HARD_AI,
            "Host",
            setup::CLOSED,
            setup::OPEN,
            setup::OPEN_OBSERVER,
        ]
        .map(str::to_owned);
        guest
            .accept_network_roster(parsed_roster(&guest, &names).unwrap())
            .unwrap();
        let launch = guest.network_setup().unwrap();
        assert_eq!(launch.humans.len(), 2);
        assert_eq!(launch.humans[0].name, "Host");
        assert_eq!(launch.humans[0].raw_slot_index, Some(4));
        assert_eq!(launch.local_player_index, 1);
        assert_eq!(launch.local_player().raw_slot_index, Some(0));
        assert!(guest.network_player_ready(0));
        assert_eq!(guest.network_endpoint(0), Some(host_address));
        assert_eq!(guest.network_vacancy(2), Some(NetworkVacancy::Waiting));
        assert_eq!(projected_roster(&guest).unwrap()[2], setup::WAITING);
        let mut late = launch.humans[0].clone();
        late.name = "Late".into();
        late.raw_slot_index = Some(2);
        guest.add_network_participant(late).unwrap();
        assert_eq!(guest.network_setup().unwrap().humans.len(), 3);
        assert_eq!(guest.network_vacancy(2), None);
        assert_eq!(projected_roster(&guest).unwrap()[2], "Late");
    }

    #[test]
    fn join_and_peer_changes_share_human_and_ai_color_occupancy() {
        let mut host = fixture(true);
        assert!(host.network_color_in_use(2));
        assert!(!host.network_color_in_use(5));
        host.set_network_row_kind(3, NetworkRowKind::Ai(AiDifficulty::Hard))
            .unwrap();
        let mut choices = host.network_row_choices(3).unwrap();
        choices.color_index = 5;
        choices.color_random = false;
        host.set_network_row_choices(3, choices).unwrap();
        assert!(host.network_color_in_use(5));
    }

    #[test]
    fn lan_peer_policy_keeps_direct_team_and_shared_collision_checks() {
        let mut lan = fixture(true);
        let mut own = lan.network_setup().unwrap().local_slot().clone();
        own.start_position = LaunchStartPosition::Position(3);
        lan.set_network_row_choices(0, own.clone()).unwrap();
        let mut request = lan.network_setup().unwrap().humans[1].slot.clone();
        request.color_index = own.color_index;
        request.color_random = false;
        request.start_position = own.start_position;
        request.team = LaunchTeam::Team(7);
        request.country = LaunchCountry::Yuri;
        request.country_random = false;
        let mut wol = lan.clone();
        let result = lan
            .accept_lan_peer_choices(1, request.clone(), false)
            .unwrap();
        assert!(result.options);
        assert!(!result.roster);
        let slot = &lan.network_setup().unwrap().humans[1].slot;
        assert!(slot.color_random);
        // VERA shared control: the guest shares the host's start and House.
        assert_eq!(slot.start_position, LaunchStartPosition::Position(3));
        assert_eq!(slot.team, LaunchTeam::Team(7));
        assert_eq!(slot.country, LaunchCountry::Yuri);
        wol.accept_network_peer_choices(1, request, false, Some(&[LaunchCountry::America]))
            .unwrap();
        let slot = &wol.network_setup().unwrap().humans[1].slot;
        assert_eq!(slot.team, LaunchTeam::None);
        assert_eq!(slot.country, LaunchCountry::America);
    }
}
