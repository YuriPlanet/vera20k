//! General `SfxPlayer` regression tests: spatial gain and pan, playout
//! selection, output gains and EVA stream routing, service-clock admission
//! and WAV decoding through the
//! production owners. Subject-specific suites live in sibling test files.

use super::*;

/// Drive the production clock/service owners without app/window setup.
/// This supplies neither sample choices nor independent RNG logic.
struct TestAudioService {
    clock: arbiter::AudioServiceClock,
    main: crate::sim::rng::MainRng,
}
impl Default for TestAudioService {
    fn default() -> Self {
        Self {
            clock: arbiter::AudioServiceClock::default(),
            main: crate::sim::rng::MainRng::new(31),
        }
    }
}
impl TestAudioService {
    fn pump(
        &mut self,
        player: &mut SfxPlayer,
        now: u64,
        registry: &SoundRegistry,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) {
        let main = self.main.draws();
        let mut draw = PlaybackDraws::new(move |low, high| main.ranged(low, high));
        player.service_device_outputs(now);
        if self.clock.admit(now) {
            player.service_events(now, registry, eva_registry, assets, index, &mut draw);
        }
    }
}

/// About 10 ms of frames, below the 33 ms arbiter pump, clamped to what
/// the device supports.
#[test]
fn sfx_buffer_period_stays_below_the_pump_interval() {
    use rodio::cpal::SupportedBufferSize;
    assert_eq!(
        sfx_buffer_frames(48_000, &SupportedBufferSize::Unknown),
        512
    );
    assert_eq!(
        sfx_buffer_frames(44_100, &SupportedBufferSize::Unknown),
        512
    );
    let range = SupportedBufferSize::Range {
        min: 1024,
        max: 4096,
    };
    assert_eq!(sfx_buffer_frames(48_000, &range), 1024);
    let range = SupportedBufferSize::Range { min: 64, max: 256 };
    assert_eq!(sfx_buffer_frames(48_000, &range), 256);
}

const LISTENER_W: f32 = 1024.0;
const LISTENER_H: f32 = 600.0;

fn source(range_cells: i32, type_flags: u32, min_volume: f32) -> SpatialSource {
    SpatialSource {
        range_cells,
        type_flags,
        min_volume,
    }
}

/// Odd view widths put the centre on a half pixel; the distances are
/// `ftol`-truncated before `abs`, the pan offset is not.
#[test]
fn calc_volume_and_pan_truncates_distances_like_ftol() {
    let src = source(10, sound_type::LOCAL, 0.0);
    // clientX - 511.5 = 0.5 -> ftol 0 -> full volume; pan keeps the 0.5.
    let g = calc_volume_and_pan(512, 300, 1023.0, LISTENER_H, src, false).unwrap();
    assert_eq!(g.volume, 1.0);
    assert_eq!(
        g.pan,
        X87Chop53::ftol_f64_low_masked(0.5 * 8192.0 / 1023.0 + 8192.0)
    );
    // clientX - 511.5 = -0.5 -> ftol 0 as well (truncation toward zero).
    let g = calc_volume_and_pan(511, 300, 1023.0, LISTENER_H, src, false).unwrap();
    assert_eq!(g.volume, 1.0);
    assert_eq!(
        g.pan,
        X87Chop53::ftol_f64_low_masked(-0.5 * 8192.0 / 1023.0 + 8192.0)
    );
}

#[test]
fn spatial_listener_projects_world_pixels_to_client_points() {
    let listener = SpatialListener {
        tactical_width: LISTENER_W as i32,
        tactical_height: LISTENER_H as i32,
        origin_x: 1000.25,
        origin_y: 2000.0,
        zoom: 1.0,
    };
    assert_eq!(listener.client_point(1512.25, 2300.0), (512, 300));
    assert_eq!(listener.client_point(999.75, 1999.0), (0, -1));
    let src = source(10, sound_type::SCREEN, 0.5);
    assert_eq!(
        spatial_gain(src, 1512.25, 2300.0, &listener, false),
        Some(SpatialGain {
            volume: 1.0,
            pan: PAN_CENTRE
        })
    );
}

fn test_decoded_audio() -> DecodedAudio {
    DecodedAudio {
        samples: vec![0.0, 0.0].into(),
        sample_rate: 22_050,
        channels: 2,
        native_channels: 1,
        native_sample_bytes: 2,
    }
}

fn test_output_scales(
    sound_volume: f32,
    voice_volume: f32,
    sound_master_linear: i32,
    focus_output_scale: f32,
) -> SfxOutputScales {
    SfxOutputScales {
        sound_volume,
        voice_volume,
        sound_master_linear,
        eva_master_linear: VOLUME_SCALE,
        focus_output_scale,
        // The limiter idles at full scale until the summed authored
        // `Volume=` budget of the live events passes 100.
        many_sounds_linear: VOLUME_SCALE,
    }
}

#[test]
fn gsi_01_02_focus_gate_restores_distinct_live_sfx_gains_absolutely() {
    let inactive = test_output_scales(1.0, 0.4, VOLUME_SCALE, 0.0);
    let quiet = prepare_normal_sfx_output(test_decoded_audio(), 3277, inactive);
    let loud = prepare_normal_sfx_output(test_decoded_audio(), 12288, inactive);

    assert_eq!(quiet.initial_volume, 0.0);
    assert_eq!(loud.initial_volume, 0.0);
    let active = test_output_scales(1.0, 0.4, VOLUME_SCALE, 1.0);
    assert_eq!(quiet.gain.effective(active), native_volume_amplitude(3277));
    assert_eq!(loud.gain.effective(active), native_volume_amplitude(12288));
}

#[test]
fn gsi_01_02_sfx_armed_while_inactive_retains_gain_for_restore() {
    // Construction while inactive still creates/starts the Player in the
    // production path; only this independently retained output gain is 0.
    let armed_while_inactive = prepare_normal_sfx_output(
        test_decoded_audio(),
        5734,
        test_output_scales(1.0, 0.4, VOLUME_SCALE, 0.0),
    );

    assert_eq!(armed_while_inactive.initial_volume, 0.0);
    assert!(
        (armed_while_inactive
            .gain
            .effective(test_output_scales(1.0, 0.4, VOLUME_SCALE, 1.0))
            - native_volume_amplitude(5734))
        .abs()
            < f32::EPSILON
    );
}

#[test]
fn the_taunt_stream_takes_no_master_and_no_exit_fade() {
    let silent_masters = test_output_scales(0.0, 0.0, 0, 1.0);
    let gain = SfxOutputGain::new(VOLUME_SCALE, SfxChannel::TauntStream);
    assert_eq!(
        gain.effective(silent_masters),
        native_volume_amplitude(VOLUME_SCALE)
    );
    // The foreground gate is the primary buffer: it still silences it.
    assert_eq!(
        gain.effective(test_output_scales(1.0, 1.0, VOLUME_SCALE, 0.0)),
        0.0
    );
}

/// Original action21 lookup/admission controls, through the process's
/// production retail audio reader and the actual Sfx admission owner.
/// The captured stream is paused; no hardware completion is inferred.
#[test]
fn retail_trigger_indices_and_named_eva_share_sfx_admission_including_empty_columns() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    assert_eq!(definitions.eva().len(), 470);
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_action_values.json",
    ))
    .unwrap();
    let mut compared = 0;
    for row in rows
        .iter()
        .filter(|row| row["case_kind"] == "eva_read_dispatch")
    {
        let index = row["value"].as_i64().unwrap() as i32;
        let name = row["raw"].as_str().unwrap().split(',').nth(2).unwrap();
        let after = &row["after"];
        let expected_count = after["critical"].as_array().unwrap().len()
            + after["interrupts"].as_array().unwrap().len()
            + usize::from(!after["pending"].is_null())
            + (0..4)
                .map(|priority| {
                    after["queues"][priority.to_string()]
                        .as_array()
                        .unwrap()
                        .len()
                })
                .sum::<usize>();
        assert!(expected_count <= 1);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Sides]\nGDI=ONE\nNod=TWO\nThirdSide=THREE\n",
            ))
            .unwrap();
        for side_index in 0..3 {
            player.set_eva_side(side_index, &rules);
            player.stop_all();
            player.set_paused(false, 1);
            player.set_paused(true, 1);
            assert_eq!(
                player.queue_eva(
                    index,
                    Some(EvaType::Interrupt),
                    None,
                    definitions.eva(),
                    &assets,
                    None
                ),
                expected_count != 0,
                "{} side{side_index}",
                row["raw"],
            );
            assert_eq!(player.vox.queued_count(), expected_count);
            assert!(player.eva_player.is_none());
            // The named route resolves to the same entry already queued
            // by its index, so its duplicate call cannot create a copy.
            assert!(!player.play_eva(
                name,
                Some(EvaType::Interrupt),
                definitions.eva(),
                &assets,
                None
            ));
            assert_eq!(player.vox.queued_count(), expected_count);
            player.set_paused(false, 1);
            if expected_count != 0 {
                let node = player.vox.take_next(1, false).unwrap();
                assert_eq!(
                    node.event,
                    row["entry"]["name"].as_str().unwrap().to_ascii_uppercase()
                );
                assert_eq!(node.eva_type, EvaType::Interrupt);
                assert_eq!(
                    node.priority as i32,
                    row["entry"]["priority"].as_i64().unwrap() as i32
                );
                assert_eq!(
                    player
                        .vox
                        .sample_for(&node, definitions.eva())
                        .unwrap_or(""),
                    row["entry"]["columns"][side_index.to_string()]
                        .as_str()
                        .unwrap()
                );
            }
            assert_eq!(player.vox.queued_count(), 0);
            assert!(player.eva_player.is_none());
            compared += 1;
        }
    }
    assert_eq!(compared, 45);
}

/// The time jump's `Speech__StopPlayback` (`0x007529A0`, from
/// `0x0053B508`) stops a playing line; `StreamPlayer::Stop` stamps the
/// stop moment as its end (`0x00407A60`), so a line queued next starts
/// once `PlayNextQueued`'s 500 ms gap has run (`0x007527A7..0x007527CF`).
/// SOV01's radar-movie announcement waited for the next jump without it.
/// Needs retail assets and an audio device; skips without either.
#[test]
fn stopped_eva_line_lets_the_queue_resume_after_the_gap() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    let mut service = TestAudioService::default();
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let mut pump = |player: &mut SfxPlayer, now| {
        service.pump(
            player,
            now,
            definitions.sounds(),
            definitions.eva(),
            &assets,
            audio_index,
        );
    };
    pump(&mut player, 1_000);
    assert!(player.play_eva(
        "EVA_UnitReady",
        None,
        definitions.eva(),
        &assets,
        audio_index
    ));
    assert!(player.eva_stream_busy());
    pump(&mut player, 1_100);
    player.stop_eva(true);
    assert!(player.play_eva(
        "EVA_LowPower",
        None,
        definitions.eva(),
        &assets,
        audio_index
    ));
    pump(&mut player, 1_600);
    assert!(player.vox.current().is_none(), "the gap runs from the stop");
    pump(&mut player, 1_700);
    assert_eq!(player.current_eva_event(), Some("EVA_LOWPOWER"));
    player.stop_all();
}

#[test]
#[ignore = "requires active-retail RA2_DIR and an audio output device"]
fn retail_squid_one_shot_device_release_detach_and_hard_stop() {
    let mut service = TestAudioService::default();
    use std::io::Write;
    use std::time::{Duration, Instant};

    // Original gattling_loop shared one-shot controls establish Release
    // 406060 finishing the current buffer, while generic405FD0 requests
    // DriverStop at the next state3 service. Stop405D40 acts immediately.
    // This is the production device consumer, not a supplied native channel
    // callback or an invented idle-lapse trigger. Sample RNG stays untouched.
    let (_root, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("explicit device witness requires active-retail assets");
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let entry = definitions.sounds().get("SquidMove").unwrap();
    assert_eq!(entry.control, control::RANDOM);
    assert_eq!(entry.loop_count, 0);
    assert_eq!(entry.sounds, ["vsqumova", "vsqumovb"]);
    let mut player = SfxPlayer::new().expect("explicit witness requires an output device");
    let epoch = Instant::now();
    let mut reports = Vec::new();
    for operation in ["release", "detach", "hard_stop"] {
        player.stop_all();
        player
            .observe_pcm(PcmObservationConfig {
                sound_ids: vec!["SquidMove".to_owned()],
                max_events: 1,
                max_samples_per_event: 262_144,
            })
            .unwrap();
        assert!(player.play_animation_sound_spatial(
            7_u64,
            "SquidMove",
            SpatialGain::CENTRED_FULL,
            definitions.sounds()
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            if player.pcm_observer.as_ref().unwrap().pulled_nonzero() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{operation}: real device did not pull nonzero PCM"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = player.pcm_observer.as_ref().unwrap().recorded_samples();
        match operation {
            "release" => player.release_animation_sound(7_u64),
            "detach" => player.detach_animation_sound(7_u64),
            _ => player.stop_animation_sound(7_u64),
        }
        assert!(player.handle_sound_id(7).is_none());
        while !player.observed_pcm_settled() {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            assert!(
                Instant::now() < deadline,
                "{operation}: real device queue did not end"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let report = player.finish_pcm_observation().unwrap();
        assert!(!report.truncated);
        assert_eq!(report.outputs.len(), 1);
        let output = &report.outputs[0];
        assert!(output.source_ended && !output.truncated);
        assert_eq!(output.owner, Some(7));
        assert_eq!(output.resolved_samples.len(), 1);
        assert!(entry.sounds.contains(&output.resolved_samples[0]));
        assert!(
            output
                .sample_bits
                .iter()
                .all(|bits| f32::from_bits(*bits).is_finite())
        );
        if operation != "release" {
            assert!(
                output.sample_bits.len() < output.source_sample_count,
                "device continued the entire one-shot after {operation}"
            );
            assert!(
                matches!(output.actions.last().unwrap().kind, "stopped" | "completed"),
                "device completion and next state3 retirement may race"
            );
        } else {
            assert!(output.sample_bits.len() >= output.source_sample_count);
            assert!(
                output.sample_bits[before..]
                    .iter()
                    .any(|bits| f32::from_bits(*bits) != 0.0),
                "current playout must remain audible after {operation}"
            );
            assert_eq!(output.actions.last().unwrap().kind, "completed");
        }
        eprintln!(
            "SquidMove {operation}: sample={} before={before} pulled={} decoded={} source_ended={}",
            output.resolved_samples[0],
            output.sample_bits.len(),
            output.source_sample_count,
            output.source_ended
        );
        reports.push(
            serde_json::json!({"operation": operation, "samples_before_operation": before,
            "observation": report.into_json()}),
        );
    }
    player.queue_unit_voice(7, "SquidSelect");
    player.stop_all();
    assert!(player.voice_queue.pending_for(7).is_none());
    assert!(player.voice_queue.playing_for(7).is_none());
    assert!(player.looping_owners().is_empty());
    if let Some(path) = std::env::var_os("VERA20K_SFX_PCM_TEST_OUTPUT") {
        let path = std::path::PathBuf::from(path);
        assert!(
            path.is_absolute(),
            "witness output must name a scratch absolute path"
        );
        let bytes = serde_json::to_vec(
            &serde_json::json!({"schema_version": "vera20k.sfx-device-control.v1",
            "point": "post_player_pre_device_mixer", "controls": reports}),
        )
        .unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
}

pub(super) fn build_test_wav(
    sample_rate: u32,
    bits: u16,
    channels: u16,
    samples: &[u8],
) -> Vec<u8> {
    let data_size: u32 = samples.len() as u32;
    let fmt_size: u32 = 16;
    let byte_rate: u32 = sample_rate * channels as u32 * bits as u32 / 8;
    let block_align: u16 = channels * bits / 8;
    let riff_size: u32 = 4 + (8 + fmt_size) + (8 + data_size);

    let mut wav: Vec<u8> = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&fmt_size.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    wav.extend_from_slice(samples);
    wav
}
