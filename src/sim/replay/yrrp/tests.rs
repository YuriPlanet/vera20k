//! Every recording here is built byte by byte: none comes from a real match.

use std::io::Write;

use super::*;

mod frames;

const OLD: (u32, u32) = (2_117_632, 1_797_132_344);
const NEW: (u32, u32) = (2_260_992, 1_797_969_287);
const NEW_SHA1: &str = "fdbb0134f3942021b55953b75044d6a3fde30770";
const SETTINGS: &str = "[Settings]\nName=Second\nMyIndex=0\nSide=6\nColor=2\nGameMode=Battle\n\
    UIMapName=Test Map\nGamePackageVersion=YR 1.2.3\nRa2Mode=Yes\nTournament=1\nCredits=5000\nShortGame=Yes\n\
    Superweapons=No\nGameID=8675309\n\
    WOLGameID=5550123\nSid=secret-token\n[Other1]\nName=First\nMyIndex=2\nSide=-1\nColor=0\n\
    Ip=203.0.113.7\nPort=4321\n[SpawnLocations]\nMulti1=-1\nMulti2=4\nMulti3=6\n[Tunnel]\nIp=203.0.113.9\n";

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn modules(paths: &[(&str, (u32, u32))]) -> Vec<u8> {
    let mut chunk = (paths.len() as u32).to_le_bytes().to_vec();
    for (path, (size, stamp)) in paths {
        let path: Vec<u16> = path.encode_utf16().collect();
        chunk.extend(0x1000_0000_u32.to_le_bytes());
        chunk.extend(size.to_le_bytes());
        chunk.extend(stamp.to_le_bytes());
        chunk.extend((path.len() as u16).to_le_bytes());
        chunk.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
    }
    let mut out = b"GAME\x02\0\0\0\x01\x02MODS".to_vec();
    out.extend((chunk.len() as u32).to_le_bytes());
    out.extend(chunk);
    out
}

fn spawner(module: (u32, u32)) -> Vec<u8> {
    modules(&[("gamemd-spawn.exe", (1, 2)), ("cncnet-spawner.DLL", module)])
}

struct Sample {
    settings: String,
    map: Vec<u8>,
    stream: Vec<u8>,
    last_frame: u32,
    closed: bool,
    statistics: Option<Vec<u8>>,
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            settings: SETTINGS.into(),
            map: b"[Map]\nSize=0,0,50,50\n".to_vec(),
            stream: frames::sample(),
            last_frame: 3,
            closed: true,
            statistics: Some(spawner(NEW)),
        }
    }
}

impl Sample {
    fn build(&self) -> Vec<u8> {
        self.pack(deflate(&self.stream))
    }

    fn pack(&self, stream: Vec<u8>) -> Vec<u8> {
        let settings = deflate(self.settings.as_bytes());
        let map = deflate(&self.map);
        let mut out = vec![0; HEADER_LEN];
        let mut word =
            |at: usize, value: u32| out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        word(0, MAGIC);
        word(4, FORMAT);
        word(8, HEADER_LEN as u32);
        word(12, 4);
        word(16, 1_000_000);
        word(20, -5_i32 as u32);
        word(24, 249);
        word(28, 102);
        for index in 0..RNG_WORDS {
            word(32 + 4 * index, index as u32 * 3);
        }
        word(1032, settings.len() as u32);
        word(1036, map.len() as u32);
        word(1040, 1);
        word(1044, 1_800_000_000);
        word(1052, self.last_frame);
        word(1056, u32::from(self.closed));
        word(1084, self.settings.len() as u32);
        word(1088, self.map.len() as u32);
        if let Some(statistics) = &self.statistics {
            let start = HEADER_LEN + settings.len() + map.len() + stream.len();
            word(1072, start as u32);
            word(1080, deflate(statistics).len() as u32);
            word(1092, statistics.len() as u32);
        }
        out.extend(settings);
        out.extend(map);
        out.extend(stream);
        out.extend(self.statistics.iter().flat_map(|part| deflate(part)));
        out
    }

    fn error(&self) -> String {
        Recording::decode(&self.build()).unwrap_err().to_string()
    }
}

fn patched(at: usize, value: u32) -> String {
    let mut bytes = Sample::default().build();
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    Recording::decode(&bytes).unwrap_err().to_string()
}

#[test]
fn a_recording_reads_whole() {
    let recording = Recording::decode(&Sample::default().build()).unwrap();
    assert_eq!(recording.client, CncnetClient::V9_5_4);
    assert_eq!(recording.seed, -5);
    assert_eq!(recording.next_object_id, 1_000_000);
    assert_eq!(recording.rng.indices, [249, 102]);
    assert_eq!(recording.rng.words.len(), 250);
    assert_eq!(recording.rng.words[249], 747);
    assert_eq!(recording.game_speed, 1);
    assert_eq!(recording.started_unix, 1_800_000_000);
    assert_eq!(recording.map, b"[Map]\nSize=0,0,50,50\n");

    let settings = &recording.settings;
    assert_eq!(settings.map_name, "Test Map");
    assert_eq!(settings.game_mode, "Battle");
    assert_eq!(settings.client_version, "YR 1.2.3");
    assert_eq!(settings.tournament, 1);
    assert!(settings.ra2_mode && settings.short_game && !settings.super_weapons);
    assert_eq!(settings.credits, 5000);
    // Absent keys keep the client's defaults.
    assert!(settings.bases && settings.mcv_redeploy && !settings.crates);
    assert_eq!((settings.unit_count, settings.tech_level), (0, 10));
    let [first, second] = &settings.players[..] else {
        panic!("two players");
    };
    // By color, whoever recorded and whatever `MyIndex` says. The starts
    // follow that order.
    assert_eq!((first.name.as_str(), first.color), ("First", 0));
    assert_eq!((first.country, first.start), (None, None));
    assert!(!first.recorder);
    assert_eq!((second.name.as_str(), second.color), ("Second", 2));
    assert_eq!((second.country, second.start), (Some(6), Some(4)));
    assert!(second.recorder);
}

#[test]
fn addresses_ports_and_session_numbers_are_not_kept() {
    let private = ["203.0.113", "4321", "8675309", "5550123", "secret-token"];
    let sample = Sample::default();
    let refused = Sample {
        statistics: None,
        ..Sample::default()
    };
    let texts = [
        format!("{:?}", Recording::decode(&sample.build()).unwrap()),
        format!("{:?}", Recording::decode(&refused.build()).unwrap_err()),
        refused.error(),
    ];
    for private in private {
        assert!(sample.settings.contains(private), "{private}");
        assert!(
            texts.iter().all(|text| !text.contains(private)),
            "{private}"
        );
    }
}

#[test]
fn a_file_reads_like_its_bytes() {
    let bytes = Sample::default().build();
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(&bytes).unwrap();
    assert_eq!(
        Recording::read(file.path()).unwrap(),
        Recording::decode(&bytes).unwrap()
    );
    assert!(matches!(
        Recording::read(&file.path().join("none")),
        Err(RecordingError::Io(_))
    ));
}

/// A list shows a recording by its settings, whatever its frames hold.
#[test]
fn a_summary_needs_only_the_settings() {
    let whole = RecordingSummary {
        map_name: "Test Map".into(),
        started_unix: 1_800_000_000,
    };
    let mut sample = Sample::default();
    assert_eq!(Recording::summarize(&sample.build()).unwrap(), whole);
    let mut file = tempfile::NamedTempFile::new().unwrap();
    let start = start_of_file_for_test("[Settings]\nColor=0\nUIMapName=Test Map\n", 1_800_000_000);
    file.write_all(&start).unwrap();
    assert_eq!(Recording::inspect(file.path()).unwrap(), whole);
    sample.stream = vec![0xff; 9];
    sample.map = vec![];
    assert!(Recording::decode(&sample.build()).is_err());
    assert_eq!(Recording::summarize(&sample.build()).unwrap(), whole);
    sample.settings.clear();
    assert!(Recording::summarize(&sample.build()).is_err());
    assert!(Recording::summarize(b"other").is_err());
}

#[test]
fn a_closed_recording_cut_anywhere_is_refused() {
    let bytes = Sample::default().build();
    for end in 0..bytes.len() {
        assert!(Recording::decode(&bytes[..end]).is_err(), "cut at {end}");
    }
}

#[test]
fn damaged_bytes_never_panic() {
    let bytes = Sample::default().build();
    // The random table takes any value.
    for at in (0..32).chain(1032..bytes.len()) {
        for flip in [0x01, 0x80, 0xFF] {
            let mut damaged = bytes.clone();
            damaged[at] ^= flip;
            let _ = Recording::decode(&damaged);
        }
    }
}

#[test]
fn the_clients_files_are_listed_with_their_hashes() {
    let sample = Sample {
        settings: format!(
            "{SETTINGS}[ReplayFileHashes]\n0=ares.mix|ab12\n1=broken\n2=Map Code/A.ini|cd\n4=x|y\n"
        ),
        ..Sample::default()
    };
    let files = Recording::decode(&sample.build()).unwrap().client_files;
    let expected = [("ares.mix", "ab12"), ("Map Code/A.ini", "cd")];
    assert_eq!(
        files,
        expected.map(|(name, sha1)| (name.into(), sha1.into()))
    );
}

#[test]
fn unknown_versions_are_refused() {
    assert_eq!(patched(4, 2), "recording format 2 is not supported");
    let client = |module, hash: &str| Sample {
        settings: format!("{SETTINGS}[ReplayFileHashes]\n0=CnCNet-Spawner.dll|{hash}\n"),
        statistics: module,
        ..Sample::default()
    };
    for (module, hash, library) in [
        // A known size with another build's link time is no known client.
        (
            Some(spawner((NEW.0, OLD.1))),
            NEW_SHA1,
            "library size 2260992, link time 1797132344",
        ),
        (Some(spawner(NEW)), "0000", "library SHA-1 0000"),
        (None, "0000", "library SHA-1 0000"),
    ] {
        assert_eq!(
            client(module, hash).error(),
            format!(
                "the recording comes from a CnCNet client this version does not know \
                 (YR 1.2.3, {library})"
            )
        );
    }
    let nameless = Sample {
        statistics: Some(modules(&[("notCnCNet-Spawner.dll", NEW)])),
        ..Sample::default()
    };
    assert_eq!(
        nameless.error(),
        "the recording does not say which CnCNet client made it"
    );
    assert_eq!(
        client(Some(spawner(OLD)), NEW_SHA1).error(),
        "the recording names two different CnCNet clients"
    );
    let twice = modules(&[("CnCNet-Spawner.dll", NEW), ("cncnet-spawner.dll", NEW)]);
    assert_eq!(
        client(Some(twice), NEW_SHA1).error(),
        "the recording's module list is damaged"
    );
    let read = |sample: Sample| Recording::decode(&sample.build()).unwrap().client;
    assert_eq!(read(client(None, NEW_SHA1)), CncnetClient::V9_5_4);
    let old = Sample {
        statistics: Some(spawner(OLD)),
        ..Sample::default()
    };
    assert_eq!(read(old), CncnetClient::V9_5_3);
}

#[test]
fn matches_the_settings_cannot_describe_are_refused() {
    let refused = |what: &str| format!("the recording is of {what}, which is not supported yet");
    for (kind, what) in [
        (0, "a campaign mission"),
        (3, "a LAN game"),
        (5, "a skirmish game"),
        (9, "an unknown kind of game (9)"),
    ] {
        assert_eq!(patched(12, kind), refused(what));
    }
    let with = |setting: &str, section: &str| Sample {
        settings: SETTINGS.replacen("[Settings]\n", &format!("[Settings]\n{setting}\n"), 1)
            + section,
        ..Sample::default()
    };
    for (setting, section, what) in [
        ("AIPlayers=1", "", "a match with AI players"),
        ("IsSpectator=True", "", "a match with spectators"),
        (
            "",
            "[Other2]\nColor=5\nIsSpectator=True\n",
            "a match with spectators",
        ),
        ("", "[IsSpectator]\nMulti2=Yes\n", "a match with spectators"),
        (
            "",
            "[Multi2_Alliances]\nHouseAllyEight=0\n",
            "a match with alliances set in the lobby",
        ),
        (
            "",
            "[CreditsFactor]\nMulti1=1.5\n",
            "a match with different starting credits (CreditsFactor)",
        ),
        (
            "",
            "[HandicapDifficulty]\nMulti2=0\n",
            "a match with handicaps (HandicapDifficulty)",
        ),
        (
            "SpecialHouseIsAlly=No",
            "",
            "a match with SpecialHouseIsAlly off",
        ),
        (
            "ContinueWithoutHumans=Yes",
            "",
            "a match with ContinueWithoutHumans on",
        ),
        (
            "DefeatedBecomesObserver=Yes",
            "",
            "a match with DefeatedBecomesObserver on",
        ),
        (
            "LoadSaveGame=Yes",
            "",
            "a match continued from a saved game",
        ),
        ("IsSinglePlayer=Yes", "", "a campaign mission"),
    ] {
        assert_eq!(with(setting, section).error(), refused(what));
    }
    // The same settings at the client's defaults are an ordinary match.
    let plain = with(
        "AIPlayers=0\nIsSpectator=False\nSpecialHouseIsAlly=Yes",
        "[IsSpectator]\nMulti1=No\n[CreditsFactor]\nMulti1=1.0\n\
         [HandicapDifficulty]\nMulti1=-1\n[Multi1_Alliances]\nHouseAllyOne=-1\n",
    );
    assert!(Recording::decode(&plain.build()).is_ok());
}

#[test]
fn other_files_are_refused() {
    assert_eq!(
        Recording::decode(b"VERAREP\x01").unwrap_err().to_string(),
        "this is not a CnCNet recording"
    );
    assert_eq!(patched(0, 0), "this is not a CnCNet recording");
    assert_eq!(patched(1040, 7), "the recording's header is damaged");
    assert_eq!(patched(8, 1095), "the recording's header is damaged");
    assert_eq!(patched(24, 250), "the recording's random state is damaged");
}

#[test]
fn stated_sizes_are_bounded_and_checked() {
    // The settings, the map and the statistics.
    for (at, part, limit) in [
        (1084, "settings", 262_144),
        (1088, "map", 8_388_608),
        (1092, "statistics", 8_388_608),
    ] {
        assert_eq!(
            patched(at, limit + 1),
            format!("the recording's {part} is larger than {limit}")
        );
        // Within the limit, but not what the part inflates to.
        assert_eq!(
            patched(at, limit),
            format!("the recording's {part} is damaged")
        );
        assert_eq!(patched(at, 5), format!("the recording's {part} is damaged"));
    }
    assert_eq!(patched(1036, u32::MAX), "the recording ends inside its map");
    // Statistics that would start inside the map.
    assert_eq!(patched(1072, 1200), "the recording's header is damaged");
}

#[test]
fn a_huge_file_is_refused() {
    // Sparse: it takes no room on disk.
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().set_len(MAX_FILE as u64 + 2).unwrap();
    assert_eq!(
        Recording::read(file.path()).unwrap_err().to_string(),
        "the recording's file is larger than 268435456"
    );
}

#[test]
fn a_small_file_cannot_inflate_without_end() {
    // One byte more than the buffer's doubling reaches.
    let len = (4 << 20) + 1;
    let zeros = deflate(&vec![0; len]);
    assert!(zeros.len() < 64 << 10);
    assert!(matches!(
        inflate(&zeros, "frames", len - 1),
        Err(RecordingError::TooLarge { .. })
    ));
    let (whole, end) = inflate(&zeros, "frames", len).unwrap();
    assert_eq!((whole.len(), end), (len, End::Exact));
    // Room is made for one byte past the limit and no more.
    assert!(whole.capacity() <= len + 1);
}

#[test]
fn players_follow_the_order_of_their_houses() {
    let sample = Sample {
        settings: format!("{SETTINGS}[Other2]\nName=Third\nMyIndex=1\nColor=1\n"),
        ..Sample::default()
    };
    let players = Recording::decode(&sample.build()).unwrap().settings.players;
    let order: Vec<_> = players
        .iter()
        .map(|player| (player.name.as_str(), player.start))
        .collect();
    assert_eq!(
        order,
        [("First", None), ("Third", Some(4)), ("Second", Some(6))]
    );
}

#[test]
fn players_need_distinct_colors() {
    for (from, to) in [
        ("Color=0", "Color=2"),
        ("Color=0\n", ""),
        ("Color=0", "Color=-1"),
        ("Color=0", "Color=300"),
    ] {
        let sample = Sample {
            settings: SETTINGS.replace(from, to),
            ..Sample::default()
        };
        assert_eq!(sample.error(), "the recording's player list is damaged");
    }
    let empty = Sample {
        settings: "[Other]\nA=1\n".into(),
        ..Sample::default()
    };
    assert_eq!(empty.error(), "the recording's settings is damaged");
}

#[test]
fn only_the_recorded_client_archives_are_used() {
    let root = std::env::temp_dir().join(format!("vera-client-files-{}", std::process::id()));
    let [game, client] = ["game", "client"].map(|name| root.join(name));
    for folder in [&game, &client] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mix = |body: &[u8]| {
        crate::assets::mix_archive::test_support::make_new_format_mix_bytes(&[("a.ini", body)])
    };
    let mut recording = Recording::decode(&Sample::default().build()).unwrap();
    recording.settings.ra2_mode = false;
    let sha1 = |bytes: &[u8]| -> String {
        crate::util::sha1::sha1_bytes(bytes)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect()
    };
    recording.client_files = vec![
        ("CNCNET.MIX".into(), sha1(&mix(b"cncnet"))),
        ("ares.mix".into(), sha1(&mix(b"ares"))),
    ];
    let folders = [game.as_path(), client.as_path()];
    let open = |recording: &Recording| {
        super::archives::open(recording, &folders)
            .map(|files| files.cncnet.get_by_name("a.ini").unwrap().to_vec())
            .map_err(|error| error.to_string())
    };
    std::fs::write(game.join("ares.mix"), mix(b"ares")).unwrap();
    let missing = open(&recording).unwrap_err();
    assert!(
        missing.contains("cncnet.mix") && missing.contains("missing"),
        "{missing}"
    );
    let kind = |recording: &Recording| {
        let Err(error) = super::archives::open(recording, &folders) else {
            panic!("an archive is not there");
        };
        error.downcast::<archives::ArchiveError>().unwrap()
    };
    let files = |missing: &[&'static str], different: &[&'static str]| archives::ArchiveError {
        client: recording.client.version(),
        missing: missing.to_vec(),
        different: different.to_vec(),
    };
    assert_eq!(kind(&recording), files(&["cncnet.mix"], &[]));
    // All of them are named at once.
    std::fs::write(game.join("ares.mix"), mix(b"another")).unwrap();
    assert_eq!(kind(&recording), files(&["cncnet.mix"], &["ares.mix"]));
    std::fs::remove_file(game.join("ares.mix")).unwrap();
    assert_eq!(kind(&recording), files(&["cncnet.mix", "ares.mix"], &[]));
    std::fs::write(game.join("ares.mix"), mix(b"ares")).unwrap();
    // Another release's file is refused, and passed over for the right one.
    std::fs::write(game.join("cncnet.mix"), mix(b"other")).unwrap();
    let other = open(&recording).unwrap_err();
    assert!(
        other.contains("cncnet.mix") && other.contains("differs"),
        "{other}"
    );
    assert!(other.contains(recording.client.version()), "{other}");
    assert_eq!(kind(&recording), files(&[], &["cncnet.mix"]));
    std::fs::write(client.join("cncnet.mix"), mix(b"cncnet")).unwrap();
    assert_eq!(open(&recording).unwrap(), b"cncnet");
    // Only the client's Red Alert 2 rules need the third one, which this
    // recording does not name.
    let damaged = |recording: &Recording| {
        let Err(error) = super::archives::open(recording, &folders) else {
            panic!("the list of files is wrong");
        };
        let error = error.downcast::<RecordingError>().unwrap();
        assert!(matches!(error, RecordingError::Damaged(_)), "{error}");
    };
    let mut unnamed = recording.clone();
    unnamed.settings.ra2_mode = true;
    damaged(&unnamed);
    // The file it does name is no archive.
    let mut no_archive = recording.clone();
    std::fs::write(client.join("cncnet.mix"), b"text").unwrap();
    no_archive.client_files[0].1 = sha1(b"text");
    damaged(&no_archive);
    std::fs::remove_dir_all(root).unwrap();
}
