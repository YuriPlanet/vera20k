//! VERA HTTPS lobby payloads. These project the existing shell/session owners;
//! they do not create a second gameplay state. See docs/en/lobby-protocol.md.

use serde::{Deserialize, Serialize};

use crate::app::match_protocol::campaign_room::CampaignRoom;
use crate::app::match_protocol::maps::GeneratedMapManifest;
use crate::app::match_protocol::network_setup::{HostOptions, NetworkSetupEvent};
use crate::app::match_protocol::wol::{WolHighScoreRecord, WolLadderRecord, WolMatch};
use crate::app::match_runtime::session::{NetworkMapMetadata, NetworkVacancy};
use crate::ui::wol_lobby::{WolChannel, WolMember, WolRoomSummary};

#[derive(Clone, Serialize, Deserialize)]
pub struct Channel {
    pub kind: u32,
    pub max_users: i32,
    pub users: i32,
    #[serde(default)]
    pub tournament: i32,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub game_flags: u32,
    #[serde(default = "unknown_ping")]
    pub ping: i32,
    pub name: String,
    #[serde(default)]
    pub ex_info: String,
    #[serde(
        default,
        rename = "room_summary",
        deserialize_with = "room_summary",
        skip_serializing
    )]
    pub summary: Option<WolRoomSummary>,
    /// VERA: the room's id, which a running match names; the game never
    /// sends it.
    #[serde(default, skip_serializing)]
    pub id: String,
    #[serde(default, skip_serializing)]
    pub other_version: bool,
    #[serde(default, skip_serializing)]
    pub version: Option<String>,
}

// Optional display data must never prevent listing or joining a room with an
// older or newer lobby. The host's create/advertise requests never send it.
fn room_summary<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WolRoomSummary>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let Ok(mut summary) = serde_json::from_value::<WolRoomSummary>(value) else {
        return Ok(None);
    };
    let max = crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT;
    if summary.teams.as_ref().is_some_and(|teams| {
        teams.len() > usize::from(*crate::skirmish_launch::ROOM_TEAMS.end())
            || teams.iter().map(|&count| usize::from(count)).sum::<usize>() > max
            || (!teams.is_empty() && teams.iter().filter(|&&count| count > 0).count() < 2)
    }) || [summary.observers, summary.computers]
        .into_iter()
        .flatten()
        .any(|n| usize::from(n) > max)
    {
        return Ok(None);
    }
    summary.map = summary.map.filter(|name| {
        !name.trim().is_empty()
            && name.chars().count() <= 128
            && !name.chars().any(char::is_control)
    });
    Ok(Some(summary))
}

fn unknown_ping() -> i32 {
    -1
}

impl From<WolChannel> for Channel {
    fn from(channel: WolChannel) -> Self {
        Self {
            kind: channel.kind,
            max_users: channel.max_users,
            users: channel.users,
            tournament: channel.tournament,
            flags: channel.flags,
            game_flags: channel.game_flags,
            ping: channel.ping,
            name: channel.name,
            ex_info: channel.ex_info,
            summary: None,
            id: channel.id,
            other_version: false,
            version: None,
        }
    }
}

impl From<Channel> for WolChannel {
    fn from(channel: Channel) -> Self {
        Self {
            kind: channel.kind,
            max_users: channel.max_users,
            users: channel.users,
            tournament: channel.tournament,
            flags: channel.flags,
            game_flags: channel.game_flags,
            ping: channel.ping,
            name: channel.name,
            ex_info: channel.ex_info,
            summary: channel.summary,
            id: channel.id,
            other_version: channel.other_version,
            version: channel.version,
        }
    }
}

#[derive(Deserialize)]
pub struct Member {
    pub player_id: String,
    pub name: String,
    #[serde(default)]
    pub flags: u32,
    #[serde(default)]
    pub squad: i32,
    #[serde(default)]
    pub clan_name: String,
    #[serde(default)]
    pub clan_tag: String,
}

impl Member {
    pub fn into_member(self, local: &str) -> WolMember {
        let flags = (self.flags & !32768)
            | if self.name.eq_ignore_ascii_case(local) {
                32768
            } else {
                0
            };
        WolMember {
            flags,
            squad: self.squad,
            name: self.name,
            clan_name: self.clan_name,
            clan_tag: self.clan_tag,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Options {
    /// Authored campaign room record, sent only to a lobby that offers
    /// `campaign_rooms` (docs/en/lobby-protocol.md, HostOptions). The older
    /// fields carry only the lobby's participant/control and map proofs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<CampaignRoom>,
    pub launch: crate::skirmish_launch::SkirmishLaunchSession,
    pub map_metadata: NetworkMapMetadata,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_map: Option<GeneratedMapManifest>,
    pub vacancies: [NetworkVacancy; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
    pub observer_row: Option<u8>,
    pub cooperative_difficulty: i32,
    /// Cooperative's campaign record, the `C0` text LAN sends as its own
    /// type `0x17` packet (`0x0049D680` through `0x005E3720`). Online it
    /// rides in the options, so every revision and a late join carry it.
    /// Absent in every other mode: lobbies before it refuse the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooperative_campaign: Option<String>,
    pub seed: Option<u32>,
    /// The room's Watching, `delayed` or `live` (docs/en/lobby-protocol.md
    /// "Watching"). Absent while it is off, which the lobby reads as off;
    /// lobbies before it refuse the field. Guests have no use for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watching: Option<String>,
    /// The host's Auto-ready (docs/en/lobby-protocol.md "Auto-ready"):
    /// `false` while each guest accepts by hand, sent only then and only to
    /// a lobby that lists `auto_ready_option`. Missing is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_ready: Option<bool>,
}

impl Options {
    pub fn matches_host_selection(
        &self,
        session: &crate::app::match_runtime::session::MatchSession,
    ) -> bool {
        let authored = session.campaign_room().is_some();
        authored == self.campaign.is_some()
            && (authored
                || session
                    .network_setup()
                    .is_some_and(|setup| setup.mode.same_rules_entry(&self.launch.mode)))
    }

    pub fn into_options(mut self, local: &str) -> anyhow::Result<HostOptions> {
        self.launch.local_player_index = self
            .launch
            .humans
            .iter()
            .position(|human| human.name.eq_ignore_ascii_case(local))
            .ok_or_else(|| anyhow::anyhow!("server roster omits the signed-in player"))?;
        Ok(HostOptions {
            launch: self.launch,
            map_metadata: self.map_metadata,
            vacancies: self.vacancies,
            observer_row: self.observer_row,
            cooperative_difficulty: self.cooperative_difficulty,
            seed: self.seed,
        })
    }

    /// What a guest's options sink makes of one host options event: the
    /// host's `C0` first, as the native host sends it ahead of its options
    /// (`+0x94` at the join accept `0x007A6E5A`, Use Map's `+0x60` before
    /// its publish), so the campaign's country refresh never outlives the
    /// host's rows; then the options themselves.
    pub fn into_setup_events(mut self, local: &str) -> anyhow::Result<Vec<NetworkSetupEvent>> {
        let campaign = self.cooperative_campaign.take();
        let authored = self.campaign.take();
        let options = self.into_options(local)?;
        if let Some(authored) = authored {
            anyhow::ensure!(
                campaign.is_none(),
                "campaign room contains stock Co-op data"
            );
            return Ok(vec![NetworkSetupEvent::CampaignHostSetup {
                options,
                room: authored,
            }]);
        }
        Ok(campaign
            .map(NetworkSetupEvent::CooperativeCampaign)
            .into_iter()
            .chain([NetworkSetupEvent::HostSetup(options)])
            .collect())
    }
}

#[derive(Deserialize)]
pub struct Envelope {
    pub sequence: u64,
    pub kind: String,
    pub payload: serde_json::Value,
}

#[derive(Deserialize)]
pub struct EventBatch {
    pub events: Vec<Envelope>,
    pub cursor: u64,
}

#[derive(Deserialize)]
pub struct Session {
    pub player_id: String,
    pub nickname: String,
    pub token: String,
    // The operator's welcome, when one is set; the game has none of its own.
    #[serde(default)]
    pub motd: Option<String>,
    /// An account's password sign-in with `remember`: this computer's
    /// remembered sign-in (docs/en/lobby-protocol.md "Accounts").
    #[serde(default)]
    pub sign_in_token: Option<String>,
    /// What this lobby offers beyond protocol 4: `visit_lobby`
    /// (docs/en/lobby-protocol.md "Visiting the lobby").
    #[serde(default)]
    pub features: Vec<String>,
}

#[derive(Deserialize)]
pub struct ChannelList {
    pub kind: u32,
    pub channels: Vec<Channel>,
}

/// `GET /v1/matches` (docs/en/lobby-protocol.md "Watching"). The game keeps
/// only these fields of each match.
#[derive(Deserialize)]
pub struct MatchList {
    pub matches: Vec<Match>,
    /// VERA: the matches in play this game may not watch; a lobby from
    /// before them lists none.
    #[serde(default)]
    pub running: Vec<RunningMatch>,
}

/// A match of `running`: as a match to watch, without who plays it or its
/// watchers, and whether its room has a password.
#[derive(Deserialize)]
pub struct RunningMatch {
    pub match_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub map: Option<String>,
    #[serde(default, rename = "room_summary", deserialize_with = "room_summary")]
    pub summary: Option<WolRoomSummary>,
    #[serde(default)]
    pub keyed: bool,
    /// VERA: the room it is played in, as `/v1/channels` lists the room once
    /// it is open again; a lobby from before it names none.
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub other_version: bool,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Deserialize)]
pub struct Match {
    pub match_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub map: Option<String>,
    pub watchers: u32,
    pub max_watchers: u32,
    #[serde(default, deserialize_with = "listed_count")]
    pub observers: Option<u8>,
    #[serde(default, deserialize_with = "listed_count")]
    pub computers: Option<u8>,
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default, rename = "room_summary", deserialize_with = "room_summary")]
    pub summary: Option<WolRoomSummary>,
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub keyed: bool,
    #[serde(default)]
    pub other_version: bool,
    #[serde(default)]
    pub version: Option<String>,
}

fn listed_count<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<u8>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .filter(|&n| usize::from(n) <= crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT))
}

impl From<Match> for WolMatch {
    fn from(value: Match) -> Self {
        // Older watch lists carry these seat totals on the match itself.
        let summary = value.summary.or_else(|| {
            (value.observers.is_some() || value.computers.is_some()).then_some(WolRoomSummary {
                observers: value.observers,
                computers: value.computers,
                ..Default::default()
            })
        });
        Self {
            match_id: value.match_id,
            name: value.name.unwrap_or_default(),
            map: value.map.unwrap_or_default(),
            watchers: value.watchers,
            max_watchers: value.max_watchers,
            names: value.names,
            summary,
            watchable: true,
            keyed: value.keyed,
            room_id: value.room_id.unwrap_or_default(),
            other_version: false,
            version: None,
        }
    }
}

impl From<RunningMatch> for WolMatch {
    fn from(value: RunningMatch) -> Self {
        Self {
            match_id: value.match_id,
            name: value.name.unwrap_or_default(),
            map: value.map.unwrap_or_default(),
            watchers: 0,
            max_watchers: 0,
            names: Vec::new(),
            summary: value.summary,
            watchable: false,
            keyed: value.keyed,
            room_id: value.room_id.unwrap_or_default(),
            other_version: value.other_version,
            version: value.version,
        }
    }
}

#[derive(Deserialize)]
pub struct Joined {
    pub channel: Channel,
    pub members: Vec<Member>,
}

#[derive(Deserialize)]
pub struct OptionsEvent {
    pub official_ruleset: crate::rules::room_inis::OfficialRuleset,
    pub revision: u64,
    pub options: Options,
}

#[derive(Deserialize)]
pub struct StartUser {
    pub player_id: String,
    pub name: String,
    pub flags: u32,
    pub source_index: u8,
}

// Deliberately no Debug: relay admission is a credential.
#[derive(Deserialize)]
pub struct RelayGrant {
    pub address: std::net::SocketAddr,
    pub ticket: String,
    pub packet_key: String,
    pub payload_key: String,
    pub source_index: u8,
    pub ordering_certificate: String,
    // Present when the lobby homes the match on several regional relays.
    #[serde(default)]
    pub federation: Option<String>,
}

#[derive(Deserialize)]
pub struct Start {
    #[serde(default)]
    pub official_ruleset: Option<crate::rules::room_inis::OfficialRuleset>,
    pub match_id: String,
    pub revision: u64,
    pub version: String,
    pub rules_digest: String,
    pub seed: u32,
    pub users: Vec<StartUser>,
    pub relay: RelayGrant,
}

/// `watch_started` (docs/en/lobby-protocol.md "Watching"): the start every
/// player's game got, with the timing it agreed, and this watcher's grant.
#[derive(Deserialize)]
pub struct WatchStarted {
    pub official_ruleset: crate::rules::room_inis::OfficialRuleset,
    pub match_id: String,
    pub version: String,
    pub rules_digest: String,
    pub seed: u32,
    /// The room's tournament value (`[0xB779C4]`), and whether it is a
    /// Quick Co-op room: the start terms every player's game took.
    pub tournament: i32,
    pub quick_coop: bool,
    pub users: Vec<WatchedUser>,
    pub options: Options,
    pub pings: Vec<i32>,
    pub relay: WatchGrant,
}

#[derive(Deserialize)]
pub struct WatchedUser {
    pub name: String,
    pub flags: u32,
    pub source_index: u8,
}

// Deliberately no Debug: a watch grant is a credential.
#[derive(Deserialize)]
pub struct WatchGrant {
    pub address: std::net::SocketAddr,
    pub ticket: String,
    pub packet_key: String,
    pub payload_key: String,
    pub ordering_certificate: String,
}

/// The `ladder` event for the names a `ladder` command asked for, or the
/// rated players' tables the lobby sends unasked after a rated game, or none
/// when a season starts or ends: the running season's records, which a name
/// without a rated game there lacks, and the badge points of those that have
/// played one.
#[derive(Deserialize)]
pub struct Ladder {
    /// The running season's number; `None` when none runs.
    pub season: Option<u32>,
    pub records: Vec<LadderRecord>,
    /// Absent from a lobby from before all-time badges.
    #[serde(default)]
    pub high_scores: Vec<HighScoreRecord>,
}

impl Ladder {
    /// The ladder table from the season's records, and the high-score table,
    /// whose points pick the badges (`0x00783B80`), from the badge points.
    pub fn tables(&self) -> (Vec<WolLadderRecord>, Vec<WolHighScoreRecord>) {
        (
            self.records.iter().map(WolLadderRecord::from).collect(),
            self.high_scores
                .iter()
                .map(WolHighScoreRecord::from)
                .collect(),
        )
    }
}

/// A player's badge points, the points that pick the badge of their OS, and
/// their rank in the running season, 0 when unranked.
#[derive(Deserialize)]
pub struct HighScoreRecord {
    pub name: String,
    pub points: u32,
    pub rank: u32,
}

/// A player's season record: `points` their OS rounded and `os` their OS to
/// the hundredth, which a lobby from before it leaves out.
#[derive(Deserialize)]
pub struct LadderRecord {
    pub name: String,
    pub points: u32,
    #[serde(default)]
    pub os: Option<f64>,
    pub rank: u32,
    pub wins: u32,
    pub losses: u32,
    pub disconnects: u32,
}

/// The lobby's counts in the native record's signed fields.
fn signed(count: u32) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

impl From<&LadderRecord> for WolLadderRecord {
    fn from(record: &LadderRecord) -> Self {
        Self {
            name: record.name.clone(),
            wins: signed(record.wins),
            losses: signed(record.losses),
            points: signed(record.points),
            os_hundredths: record.os.map_or_else(
                || signed(record.points).saturating_mul(100),
                |os| (os * 100.0).round().max(0.0) as i32,
            ),
            rank: signed(record.rank),
            disconnects: signed(record.disconnects),
        }
    }
}

/// The co-op icon's campaign bits have no lobby source and stay clear.
impl From<&HighScoreRecord> for WolHighScoreRecord {
    fn from(record: &HighScoreRecord) -> Self {
        Self {
            name: record.name.clone(),
            points: record.points,
            rank: record.rank,
            coop: 0,
        }
    }
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::app::match_protocol::maps::{AssetMetadata, GeneratedMapManifest};
    use crate::map::source::TransferResource;
    use crate::skirmish_launch::{
        AiDifficulty, HostRules, LaunchCountry, LaunchHumanRole, LaunchStartPosition, LaunchTeam,
        ROOM_TEAMS, SkirmishAiSlot, SkirmishHumanSlot, SkirmishLaunchMode, SkirmishLaunchOptions,
        SkirmishLaunchSession, SkirmishLocalSlot,
    };

    #[test]
    fn public_room_summary_is_optional_and_never_sent_by_the_host() {
        let mut room = json!({"kind":41,"max_users":16,"users":8,"name":"Friday Night"});
        let old: Channel = serde_json::from_value(room.clone()).unwrap();
        assert!(WolChannel::from(old).summary.is_none());
        room["room_summary"] = json!({"map":"Heck Freezes Over","teams":[0,4,0,4],"observers":2});
        let record = WolChannel::from(serde_json::from_value::<Channel>(room.clone()).unwrap());
        let summary = record.summary.as_ref().unwrap();
        assert_eq!(summary.teams.as_deref(), Some([0, 4, 0, 4].as_slice()));
        assert_eq!(summary.map.as_deref(), Some("Heck Freezes Over"));
        assert_eq!(summary.observers, Some(2));
        assert!(
            serde_json::to_value(Channel::from(record))
                .unwrap()
                .get("room_summary")
                .is_none()
        );

        room["room_summary"]["teams"] = json!([30, 30]);
        let record = WolChannel::from(serde_json::from_value::<Channel>(room).unwrap());
        assert_eq!(record.name, "Friday Night");
        assert!(record.summary.is_none());

        let watch: Match = serde_json::from_value(json!({
            "match_id":"running","map":"Snow Valley","watchers":1,"max_watchers":10,
            "observers":2,"computers":1
        }))
        .unwrap();
        let watch = WolMatch::from(watch);
        let seats = watch
            .summary
            .expect("older lobbies already list seated spectators and AI");
        assert_eq!(
            (seats.observers, seats.computers, seats.teams),
            (Some(2), Some(1), None)
        );
    }

    /// VERA: a lobby lists the matches nobody may watch; an older lobby lists
    /// none.
    #[test]
    fn running_matches_come_only_from_a_lobby_that_lists_them() {
        let old: MatchList = serde_json::from_value(json!({"matches": []})).unwrap();
        assert!(old.running.is_empty());
        let list: MatchList = serde_json::from_value(json!({
            "matches": [{"match_id":"pw-live","name":"Secret Match","map":"Snow Valley","watchers":1,"max_watchers":10,"keyed":true}],
            "running": [{"match_id":"locked","name":"Locked Room","map":"Snow Valley","keyed":true}]
        }))
        .unwrap();
        let watchable: Vec<WolMatch> = list.matches.into_iter().map(Into::into).collect();
        assert_eq!(
            watchable
                .iter()
                .map(|watch| (watch.match_id.as_str(), watch.watchable, watch.keyed))
                .collect::<Vec<_>>(),
            [("pw-live", true, true)]
        );
        let running: Vec<WolMatch> = list.running.into_iter().map(Into::into).collect();
        assert_eq!(
            running
                .iter()
                .map(|watch| (watch.match_id.as_str(), watch.watchable, watch.keyed))
                .collect::<Vec<_>>(),
            [("locked", false, true)]
        );
    }

    /// VERA: a running match names its room by the id the game list gives
    /// the room once it is open again; a lobby from before names none. The
    /// game never sends a room's id when it creates or advertises one.
    #[test]
    fn a_running_match_names_its_room_as_the_game_list_does() {
        let list: MatchList = serde_json::from_value(json!({
            "matches": [],
            "running": [
                {"match_id":"m1","name":"Ann's game","room_id":"r1"},
                {"match_id":"m2","name":"Old lobby's game"}
            ]
        }))
        .unwrap();
        let running: Vec<WolMatch> = list.running.into_iter().map(Into::into).collect();
        assert!(running[0].waitable() && !running[1].waitable());
        let rooms: ChannelList = serde_json::from_value(json!({
            "kind": 41,
            "channels": [{"kind":41,"max_users":8,"users":2,"name":"Ann's game","id":"r1"}]
        }))
        .unwrap();
        let room = rooms
            .channels
            .into_iter()
            .map(WolChannel::from)
            .next()
            .unwrap();
        assert_eq!(room.id, running[0].room_id);
        let sent = serde_json::to_value(Channel::from(room)).unwrap();
        assert!(sent.get("id").is_none());
    }

    fn human(row: u8, team: LaunchTeam) -> SkirmishHumanSlot {
        SkirmishHumanSlot {
            raw_slot_index: Some(row),
            name: format!("Player{row}"),
            slot: SkirmishLocalSlot {
                country: LaunchCountry::ALL[usize::from(row) % 10],
                country_random: row % 4 == 3,
                // The original eight colours, then the extra ones to the last, 30.
                color_index: if row < 8 { row } else { row + 3 },
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team,
            },
            role: LaunchHumanRole::default(),
        }
    }

    fn map(file: &str, player_capacity: i32, official: bool, digest: String) -> NetworkMapMetadata {
        NetworkMapMetadata {
            display_name: file.into(),
            player_capacity,
            official,
            byte_length: TransferResource::Map.limit() as i32,
            digest,
            source_sha256: "5a".repeat(32),
            effective_digest: "e7".repeat(32),
        }
    }

    /// The host's options for stock mode `mode` on `map`, every row closed
    /// and the game's own House roster for its people and AI.
    fn room(
        mode: i32,
        map: NetworkMapMetadata,
        humans: Vec<SkirmishHumanSlot>,
        opponents: Vec<SkirmishAiSlot>,
        options: SkirmishLaunchOptions,
    ) -> Options {
        let launch = SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode::stock(mode).unwrap(),
            Some(map.display_name.clone()),
            humans,
            0,
            opponents,
            options,
        );
        Options {
            launch,
            map_metadata: map,
            random_map: None,
            vacancies: [NetworkVacancy::Closed; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
            observer_row: None,
            cooperative_difficulty: 1,
            cooperative_campaign: None,
            campaign: None,
            seed: Some(0),
            watching: None,
            auto_ready: None,
        }
    }

    /// The host's Auto-ready rides at the top of the options only while off;
    /// options without it read as on, as before the switch.
    #[test]
    fn auto_ready_is_sent_only_while_off() {
        let mut options = room(
            1,
            map("test.map", 4, true, "0".repeat(32)),
            vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)],
            Vec::new(),
            Default::default(),
        );
        let on = serde_json::to_value(&options).unwrap();
        assert!(on.get("auto_ready").is_none(), "{on}");
        options.auto_ready = Some(false);
        let off = serde_json::to_value(&options).unwrap();
        assert_eq!(off["auto_ready"], serde_json::json!(false));
        assert!(off["launch"]["options"].get("auto_ready").is_none());
        let read: Options = serde_json::from_value(off).unwrap();
        assert_eq!(read.auto_ready, Some(false));
        let read: Options = serde_json::from_value(on).unwrap();
        assert_eq!(read.auto_ready, None);
    }

    #[test]
    fn online_guests_receive_the_hosts_fog_choice_before_launch() {
        let mut host = room(
            1,
            map("test.map", 4, true, "0".repeat(32)),
            vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)],
            Vec::new(),
            Default::default(),
        );
        // A host may turn fog back off. Keep the room's shroud choice
        // intact until both players commit to the match.
        host.launch.options.shroud = true;
        for enabled in [true, false] {
            host.launch.options.fog_of_war = enabled;
            let message = serde_json::to_vec(&host).unwrap();
            let events = serde_json::from_slice::<Options>(&message)
                .unwrap()
                .into_setup_events("Player1")
                .unwrap();
            let [NetworkSetupEvent::HostSetup(guest)] = events.as_slice() else {
                panic!("expected the host's room settings");
            };
            assert_eq!(guest.launch.local_player_index, 1);
            assert_eq!(guest.launch.options, host.launch.options);
        }
    }

    #[test]
    fn vera_seat_survives_online_room_options_and_guest_rebinding() {
        let session = crate::skirmish_launch::battle_session(
            "test.map",
            &[
                (LaunchCountry::America, AiDifficulty::Hard),
                (LaunchCountry::Russia, AiDifficulty::Vera),
            ],
        );
        let mut opponents = session.opponents;
        for ai in &mut opponents {
            ai.raw_slot_index += 1;
        }
        let host = room(
            1,
            map("test.map", 4, true, "0".repeat(32)),
            vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)],
            opponents,
            Default::default(),
        );
        let wire = serde_json::to_value(&host).unwrap();
        assert_eq!(wire["launch"]["opponents"][0]["difficulty"], "Hard");
        assert_eq!(wire["launch"]["opponents"][1]["difficulty"], "Vera");
        let guest = serde_json::from_value::<Options>(wire)
            .unwrap()
            .into_options("Player1")
            .unwrap();
        assert_eq!(guest.launch.local_player_index, 1);
        assert_eq!(guest.launch.opponents, host.launch.opponents);
    }

    /// The lobby checks the host's options against its own copy of their
    /// shape and limits (docs/en/lobby-protocol.md), and its tests check that
    /// copy against these rooms at the limits the game reaches.
    #[test]
    fn rooms_at_the_limits_send_the_pinned_options() {
        // Thirty people: 28 play on all fifteen teams of a 15-start map and
        // two spectators wait for a seat. Every option a room sends now is on.
        let mut people: Vec<_> = (0..28)
            .map(|row| human(row, LaunchTeam::Team(row % ROOM_TEAMS.end())))
            .collect();
        for row in 28..30 {
            let mut spectator = human(row, LaunchTeam::None);
            spectator.set_observer(true);
            spectator.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
            people.push(spectator);
        }
        let mut own = crate::rules::personal_rules::PersonalRules::default();
        own.set_terrain_deformation(true);
        own.set_superweapon_limit(i32::MAX);
        own.set_building_production_queue(true);
        own.set_fix_original_bugs(true);
        own.set_unit_rebalance(true);
        own.set_wasm_budget(u32::MAX);
        own.set_automation_allowed(true);
        let mut host_rules = HostRules::from_own(&own);
        host_rules.retail_pathfinding = true;
        host_rules.dropship_loadout = true;
        let options = SkirmishLaunchOptions {
            bans: crate::sim::game_options::RoomBans {
                yuri: true,
                france: true,
                spy: true,
                stolen_tech: true,
            },
            no_harvester_auto_attack: true,
            upgrade_crate_limit: 1024,
            extra_upgrade_crates: true,
            computer_takeover: true,
            teams: Some(*ROOM_TEAMS.end()),
            queue: vec!["Player28".into(), "Player29".into()],
            host_rules,
            seat_credits: vec![
                crate::skirmish_launch::SeatCredits {
                    row: 0,
                    player: Some("Player0".into()),
                    credits: 0,
                },
                crate::skirmish_launch::SeatCredits {
                    row: 27,
                    player: None,
                    credits: crate::skirmish_launch::MAX_SEAT_CREDITS,
                },
            ],
            ..SkirmishLaunchOptions::default()
        };
        // A map without a [Digest] sends the reader's default.
        let digest = "No digest here mate. Nope.".to_owned();
        let mut teams = room(
            1,
            map("Fifteen.map", 15, false, digest),
            people,
            vec![],
            options,
        );
        teams.observer_row = Some(29);
        teams.seed = Some(u32::MAX);
        teams.watching = Some("live".into());

        // A generated map for thirty: its seed, preview and thirty starts.
        let mut stage = crate::map::preview::ScenarioStartStaging {
            width: 150,
            height: 150,
            start_x: -75,
            start_y: 0,
            count: 30,
            ..Default::default()
        };
        for start in 0..30 {
            let at = start as i32 * 5;
            stage.pairs[start] = (at, 150 - at);
            stage.cells[start] = (10 + at as i16, 160 - at as i16);
        }
        let start_staging = stage.to_w_text();
        assert!(crate::app::match_protocol::maps::checked_staging(&start_staging, 30).is_ok());
        let seed = crate::map::rmg::RmgOptions {
            num_players: 30,
            ..Default::default()
        };
        let ai = SkirmishAiSlot {
            raw_slot_index: 28,
            country: LaunchCountry::Yuri,
            country_random: false,
            color_index: 30,
            color_random: true,
            start_position: LaunchStartPosition::Position(29),
            team: LaunchTeam::None,
            difficulty: AiDifficulty::Hard,
        };
        let seed_map = map(
            crate::map::skirmish_scenarios::RANDMAP_SED,
            30,
            true,
            seed.native_digest(),
        );
        let people = vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)];
        let mut generated = room(1, seed_map, people, vec![ai], Default::default());
        generated.random_map = Some(GeneratedMapManifest {
            start_staging,
            preview: AssetMetadata {
                source_sha256: "b0".repeat(32),
                byte_length: TransferResource::Preview.limit(),
            },
        });
        generated.vacancies[2] = NetworkVacancy::Waiting;
        generated.vacancies[3..28].fill(NetworkVacancy::Open);
        generated.vacancies[29] = NetworkVacancy::OpenObserver;
        generated.observer_row = Some(29);

        // Cooperative: two players and the host's campaign record.
        let people = vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)];
        let digest = "2jmj7l5rSw0yVb/vlWAYkK/YBwk=".to_owned();
        let mut cooperative = room(
            3,
            map("Coop.map", 2, true, digest),
            people,
            vec![],
            Default::default(),
        );
        cooperative.cooperative_difficulty = 2;
        cooperative.cooperative_campaign =
            Some("C0,0,0,0,0,0,0,0,0,0,0,0,1,2,-1,Player0,Player1".into());

        // An installed mission uses Battle as its transport. The two
        // controllers of the map's player keep separate lobby identities.
        let mut campaign = room(
            1,
            map("Mission.map", 30, false, String::new()),
            vec![human(0, LaunchTeam::None), human(1, LaunchTeam::None)],
            vec![],
            Default::default(),
        );
        let manifest = crate::map::campaign_manifest::CampaignManifest::read(
            "installed/campaign.ini",
            &b"[Stage M0]\nMap=Mission.map\nTitle=Mission.map\n"[..],
        )
        .unwrap();
        let stage = &manifest.stages[0];
        let record = CampaignRoom::new(
            "installed/0".into(),
            stage.id.clone(),
            manifest.digest,
            campaign.map_metadata.source_sha256.clone(),
            campaign.map_metadata.effective_digest.clone(),
            1,
            crate::app::match_protocol::campaign_room::stage_player_limit(stage),
            1,
            Vec::new(),
            Default::default(),
        )
        .with_roster(campaign.launch.humans.iter(), stage);
        record.validate().unwrap();
        campaign.campaign = Some(record);

        crate::test_fixture::assert_sent_json(
            "tests/fixtures/lobby/options.json",
            &json!({
                "about": "The options a host's game sends (`options`, docs/en/lobby-protocol.md) \
                    for rooms at the limits the game reaches, keyed by room. The game's \
                    test in src/app/shell_wol/live_service/wire.rs writes this file; \
                    a lobby accepts each room.",
                "rooms": {
                    "fifteen_teams_of_thirty": teams,
                    "generated_map_for_thirty": generated,
                    "cooperative": cooperative,
                    "shared_campaign": campaign,
                },
            }),
        );
    }
}
