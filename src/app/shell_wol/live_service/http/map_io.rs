//! Map files and chunks have one serial worker per sign-in. Only the control
//! worker applies event batches and handles authentication and cursor failures.

use super::*;
use crate::map::source::{OfficialRulesetCache, TransferResource};
use std::sync::{Weak, mpsc};

pub(super) struct Job {
    pub(super) transfer: u64,
    pub(super) active: Weak<()>,
    pub(super) after: u64,
    pub(super) io: MapIo,
    pub(super) completed: Sender<Request>,
}

pub(super) struct Worker {
    token: String,
    lifetime: Arc<()>,
    jobs: Sender<Job>,
}

impl Worker {
    pub(super) fn start(control: &Client) -> Option<Self> {
        let token = control.token.as_ref()?;
        let mut client = control.sibling();
        client.token = Some(token.clone());
        let (jobs, input) = mpsc::channel();
        let lifetime = Arc::new(());
        let visit = Arc::downgrade(&lifetime);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        std::thread::Builder::new()
            .name("vera-lobby-map".into())
            .spawn(move || {
                for job in input {
                    client.map_job(job, &visit);
                }
            })
            .ok()?;
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        wasm_bindgen_futures::spawn_local(async move {
            while visit.strong_count() != 0 && !client.stopping.load(Ordering::Acquire) {
                match next_request(&input).await {
                    Ok(Some(job)) => client.map_job(job, &visit).await,
                    Ok(None) => continue,
                    Err(()) => break,
                }
            }
        });
        Some(Self {
            jobs,
            lifetime,
            token: token.clone(),
        })
    }

    pub(super) fn send(&self, job: Job) -> bool {
        self.jobs.send(job).is_ok()
    }

    pub(super) fn belongs_to(&self, client: &Client) -> bool {
        !client.abandoned && client.token.as_ref() == Some(&self.token)
    }

    pub(super) fn owns(&self, reply: &Finished) -> bool {
        reply.visit.ptr_eq(&Arc::downgrade(&self.lifetime))
    }
}

pub struct Finished {
    visit: Weak<()>,
    active: Weak<()>,
    transfer: u64,
    after: u64,
    result: WorkResult,
}

enum WorkResult {
    Ready(Response),
    Download(Result<Response, RequestFailure>),
    Upload {
        completed: usize,
        batch: Result<Value, RequestFailure>,
    },
}

fn resource_name(resource: TransferResource) -> &'static str {
    match resource {
        TransferResource::Preview => "preview",
        TransferResource::Rules => unreachable!("official rules use their read-only endpoint"),
        TransferResource::Map | TransferResource::Seed => "map",
    }
}

fn downloaded_chunk(transfer: u64, value: Value) -> Response {
    #[derive(serde::Deserialize)]
    struct Chunk {
        digest: String,
        byte_length: usize,
        offset: usize,
        data: String,
        complete: bool,
    }
    // The room's transfer checks this chunk's digest, size and position.
    serde_json::from_value::<Chunk>(value)
        .ok()
        .and_then(|chunk| {
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(chunk.data)
                .ok()?;
            Some(Response::MapChunk {
                transfer,
                digest: chunk.digest,
                total: chunk.byte_length,
                offset: chunk.offset,
                bytes,
                complete: chunk.complete,
            })
        })
        .unwrap_or(Response::MapFailure {
            transfer,
            retryable: false,
        })
}

macro_rules! map_driver {
    ($($asynchronous:tt)?) => {
        impl Client {
            $($asynchronous)? fn map_job(&self, job: Job, visit: &Weak<()>) {
                if job.active.strong_count() == 0
                    || visit.strong_count() == 0
                    || self.stopping.load(Ordering::Acquire)
                {
                    return;
                }
                let Job {
                    transfer,
                    after,
                    io,
                    active,
                    completed: replies,
                } = job;
                let result = match io {
                    MapIo::OfficialRulesPack { pin, mode, directory, downloaded } => {
                        let directory = directory.as_deref();
                        let pack = match downloaded {
                            Some(bytes) => pin.verify_and_cache_download(&bytes, &mode, directory).map(Some),
                            None => Ok(directory.and_then(|dir| pin.cached_pack(dir, &mode))),
                        };
                        WorkResult::Ready(Response::OfficialRulesPack { transfer, pin, mode, pack })
                    }
                    MapIo::ReadMapUpload {
                        source,
                        digest,
                        total,
                    } => WorkResult::Ready(match source.read(&digest, total) {
                        Ok(bytes) => Response::MapUploadPrepared { transfer, bytes },
                        Err(_) => Response::MapFailure {
                            transfer,
                            retryable: false,
                        },
                    }),
                    MapIo::CachedMap {
                        resource,
                        directory,
                        digest,
                        total,
                    } => {
                        let loaded =
                            crate::map::source::load_received_asset(&directory, &digest, total, resource)
                                .ok();
                        WorkResult::Ready(Response::CachedMap { transfer, loaded })
                    }
                    MapIo::InstallMap {
                        resource,
                        directory,
                        digest,
                        total,
                        bytes,
                    } => WorkResult::Ready(
                        match crate::map::source::install_received_asset(
                            &directory, bytes, &digest, total, resource,
                        ) {
                            Ok(loaded) => Response::MapInstalled { transfer, loaded },
                            Err(_) => Response::MapFailure {
                                transfer,
                                retryable: false,
                            },
                        },
                    ),
                    MapIo::OfficialRulesChunk {version, digest, offset} => {
                        let path = format!("/v1/rulesets/{version}/{digest}?offset={offset}");
                        let result = platform_await!(self.request(&path, None)).map(|value| downloaded_chunk(transfer, value));
                        WorkResult::Download(result)
                    }
                    MapIo::MapChunk {
                        resource,
                        seed_digest,
                        digest,
                        offset,
                        match_id,
                    } => {
                        let answer = if crate::map::source::valid_source_sha256(&digest) {
                            let watched = match_id.map_or_else(String::new, |id| format!("&match_id={id}"));
                            let path = format!(
                                "/v1/maps/{seed_digest}?offset={offset}&resource={}{watched}",
                                resource_name(resource)
                            );
                            platform_await!(self.request(&path, None))
                                .map(|value| downloaded_chunk(transfer, value))
                        } else {
                            Err(RequestFailure::Status(400))
                        };
                        WorkResult::Download(answer)
                    }
                    MapIo::UploadMapChunk {
                        resource,
                        id,
                        digest,
                        total,
                        offset,
                        bytes,
                    } => {
                        let completed = offset + bytes.len();
                        let body = json!({"request_id": id.to_string(), "after": after, "operation":"map_upload",
                                    "payload": {"digest": digest, "byte_length": total, "offset": offset,
                                        "resource": resource_name(resource), "data": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)}});
                        let batch = platform_await!(self.request("/v1/commands", Some(&body)));
                        WorkResult::Upload { completed, batch }
                    }
                };
                if visit.strong_count() != 0 && !self.stopping.load(Ordering::Acquire) {
                    // Wake the control worker immediately, including on a fast local transfer.
                    let _ = replies.send(Request::MapFinished(Finished {
                        visit: visit.clone(),
                        active,
                        transfer,
                        after,
                        result,
                    }));
                }
            }

            pub(super) $($asynchronous)? fn finish_map(&mut self, reply: Finished, output: &Sender<Response>) {
                let Finished {
                    transfer,
                    active,
                    after,
                    result,
                    ..
                } = reply;
                if active.strong_count() == 0 {
                    // A superseded selection never changes the current transfer. A successful
                    // host command can still carry room events for this same login.
                    if let WorkResult::Upload {
                        batch: Ok(batch), ..
                    } = result
                    {
                        let _ = self.overlapping_batch(batch, output);
                    }
                    return;
                }
                let response = match result {
                    WorkResult::Ready(response) | WorkResult::Download(Ok(response)) => response,
                    WorkResult::Download(Err(error)) => {
                        platform_await!(self.session_failed(error.clone(), output));
                        match error {
                            RequestFailure::Status(409 | 429) => Response::MapPending { transfer },
                            _ => Response::MapFailure {
                                transfer,
                                retryable: matches!(error.status(), 0 | 500..=599),
                            },
                        }
                    }
                    WorkResult::Upload { completed, batch } => {
                        match batch.and_then(|value| self.overlapping_batch(value, output)) {
                            Ok(()) => Response::MapUploaded {
                                transfer,
                                completed,
                            },
                            Err(RequestFailure::LostCursor) if after < self.cursor => {
                                // The upload used a cursor that the control stream has already recovered.
                                Response::MapFailure {
                                    transfer,
                                    retryable: true,
                                }
                            }
                            Err(error) => {
                                platform_await!(self.session_failed(error.clone(), output));
                                Response::MapFailure {
                                    transfer,
                                    retryable: matches!(
                                        error,
                                        RequestFailure::Status(0 | 409 | 429 | 500..=599)
                                    ),
                                }
                            }
                        }
                    }
                };
                let _ = output.send(response);
            }
        }
    };
}
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
map_driver!();
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
map_driver!(async);

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;
    use crate::rules::room_inis::OfficialRuleset;

    // A fresh worker has no session or usable lobby URL. A hit must come from disk.
    fn rules_job(
        pin: &OfficialRuleset,
        directory: &std::path::Path,
        downloaded: Option<Vec<u8>>,
    ) -> anyhow::Result<Option<crate::rules::room_inis::RoomIniPack>> {
        let mut client = Client::new(
            Arc::new(AtomicBool::new(false)),
            "test-build".into(),
            ureq::Agent::new_with_defaults(),
            String::new(),
        );
        let active = Arc::new(());
        let visit = Arc::new(());
        let (completed, replies) = mpsc::channel();
        let job = Job {
            transfer: 1,
            active: Arc::downgrade(&active),
            after: 0,
            completed,
            io: MapIo::OfficialRulesPack {
                pin: Box::new(pin.clone()),
                mode: "MPBattleMD.ini".into(),
                directory: Some(directory.to_owned()),
                downloaded,
            },
        };
        client.map_job(job, &Arc::downgrade(&visit));
        let Request::MapFinished(reply) = replies.try_recv().unwrap() else {
            panic!("expected cache result")
        };
        let (sender, received) = mpsc::channel();
        client.finish_map(reply, &sender);
        let Response::OfficialRulesPack {
            pin: checked, pack, ..
        } = received.try_recv().unwrap()
        else {
            panic!("expected verified rules response")
        };
        assert_eq!(*checked, *pin);
        pack
    }

    #[test]
    fn another_room_reuses_the_verified_download_and_recovers_from_a_damaged_copy() {
        let fixture = crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json");
        let pin: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
        let bytes = fixture["pack"].as_str().unwrap().as_bytes();
        let mode = "MPBattleMD.ini";
        let profile = tempfile::tempdir().unwrap();
        let directory = profile.path().join("OfficialRules");
        let personal = profile.path().join("rulesmd.ini");
        std::fs::write(&personal, b"[TESTTANK]\nCost=411\n").unwrap();

        assert!(rules_job(&pin, &directory, None).unwrap().is_none());
        let installed = rules_job(&pin, &directory, Some(bytes.to_vec()))
            .unwrap()
            .unwrap();
        let next_room: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
        let saved = rules_job(&next_room, &directory, None).unwrap().unwrap();
        assert_eq!(saved, installed);
        assert_eq!(saved.bytes.as_ref(), bytes);
        assert_eq!(saved.manifest, next_room.manifest());

        let mut other_release = next_room.clone();
        other_release.source_sha256 = "11".repeat(32);
        assert!(other_release.cached_pack(&directory, mode).is_none());
        let mut wrong_file = next_room.clone();
        wrong_file.files[0].as_mut().unwrap().source_sha256 = "22".repeat(32);
        assert!(wrong_file.cached_pack(&directory, mode).is_none());
        assert!(next_room.cached_pack(&directory, "mpcoopmd.ini").is_none());

        let object = directory.join(format!("{}.vri", pin.source_sha256));
        let mut damaged = bytes.to_vec();
        damaged[0] ^= 1;
        std::fs::write(&object, &damaged).unwrap();
        assert!(rules_job(&next_room, &directory, None).unwrap().is_none());
        assert!(rules_job(&next_room, &directory, Some(damaged)).is_err());
        assert_eq!(
            rules_job(&next_room, &directory, Some(bytes.to_vec()))
                .unwrap()
                .unwrap(),
            saved
        );
        assert_eq!(next_room.cached_pack(&directory, mode).unwrap(), saved);
        assert_eq!(std::fs::read(personal).unwrap(), b"[TESTTANK]\nCost=411\n");
    }

    #[test]
    fn a_valid_download_can_play_when_the_cache_cannot_be_written() {
        let fixture = crate::test_fixture::json("tests/fixtures/lobby/official_ruleset.json");
        let pin: OfficialRuleset = serde_json::from_value(fixture["pin"].clone()).unwrap();
        let bytes = fixture["pack"].as_str().unwrap().as_bytes();
        let directory = tempfile::tempdir().unwrap();
        let blocked = directory.path().join("OfficialRules");
        std::fs::write(&blocked, b"existing file").unwrap();
        let verified = pin
            .verify_and_cache_download(bytes, "mpbattlemd.ini", Some(&blocked))
            .unwrap();
        assert_eq!(verified.bytes.as_ref(), bytes);
        assert!(pin.cached_pack(&blocked, "mpbattlemd.ini").is_none());
        assert_eq!(std::fs::read(blocked).unwrap(), b"existing file");
    }

    #[test]
    fn a_replaced_maps_upload_still_delivers_room_events_without_advancing_the_new_transfer() {
        let mut client = Client::new(
            Arc::new(AtomicBool::new(false)),
            "test-build".into(),
            ureq::Agent::new_with_defaults(),
            String::new(),
        );
        let (output, received) = mpsc::channel();
        let batch = json!({"cursor":1, "events":[{"sequence":1, "kind":"options","payload":{}}]});
        client.finish_map(
            Finished {
                visit: Weak::new(),
                active: Weak::new(),
                transfer: 3,
                after: 0,
                result: WorkResult::Upload {
                    completed: 8,
                    batch: Ok(batch),
                },
            },
            &output,
        );
        assert!(
            matches!(received.try_recv(), Ok(Response::Event(event)) if event.kind == "options")
        );
        assert!(
            received.try_recv().is_err(),
            "the expired transfer delivered a completion"
        );
        assert_eq!(client.cursor, 1);
    }
}
