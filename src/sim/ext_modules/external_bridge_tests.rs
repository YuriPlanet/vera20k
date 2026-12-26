//! The offline Copilot run by an external program.

use super::*;
use crate::sim::ext_modules::offline_async::{Config,WorkerPhase,player_worker::PlayerWorker};
use crate::sim::world::{FrameEffects,TickLane};
use std::{path::{Path,PathBuf},process::Command as ChildCommand,time::{Duration,Instant},
    sync::atomic::{AtomicU64,Ordering}};

static TEMP_SERIAL:AtomicU64=AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new()->Self {
        loop {
            let p=std::env::temp_dir().join(format!("vera-r25-{}-{}",std::process::id(),
                TEMP_SERIAL.fetch_add(1,Ordering::Relaxed)));
            match std::fs::create_dir(&p) {
                Ok(())=>return Self(p),
                Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,
                Err(e)=>panic!("bridge test scratch: {e}"),
            }
        }
    }
}
impl Drop for Scratch {fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}

fn child(mode:&str,dir:&Path)->ChildCommand {
    let python=std::env::var_os("VERA20K_BRIDGE_TEST_PYTHON").unwrap_or_else(||
        if cfg!(windows) {"python".into()} else {"python3".into()});
    let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/r25_external_probe.py");
    assert!(script.is_file(),"missing real external process probe: {script:?}");
    let mut command=ChildCommand::new(python);
    command.arg("-u").arg(script).args(["--mode",mode,"--directory"]).arg(dir);
    command
}
fn config()->Config{Config{snapshot_interval:1,max_observation_lag:600,mailbox_capacity:1}}
fn step(scene:&mut Arena,worker:&mut PlayerWorker) {
    worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
    let mut observer=|sim:&Simulation,record:&crate::sim::command::CommandRecord,applied|
        worker.observe_native(sim,record,applied);
    let result=scene.sim.advance_app_frame(&[],&scene.rules,67,TickLane::Ordinary,
        &mut FrameEffects::empty().with_command_applied(&mut observer)).unwrap();
    assert!(result.tick.frame_committed && result.network_failure.is_none());
    worker.finish_frame(result.tick.frame_committed);
}
fn wait(mut ready:impl FnMut()->bool) {
    let deadline=Instant::now()+Duration::from_secs(15);
    while !ready(){assert!(Instant::now()<deadline,"bridge child/test timeout");std::thread::sleep(Duration::from_millis(3));}
}
fn marker(dir:&Path,name:&str)->String {
    let p=dir.join(name);
    wait(||p.is_file());
    std::fs::read_to_string(p).unwrap()
}
fn grant(scene:&Arena,worker:&mut PlayerWorker,x:u16) {
    worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
    worker.mark(&scene.sim,(x,10),75).unwrap();
}
fn xy(scene:&Arena)->[i32;2] {
    crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(scene.hidden_enemy).unwrap().position)
}
fn drive_done(scene:&mut Arena,worker:&mut PlayerWorker,dir:&Path){
    let deadline=Instant::now()+Duration::from_secs(15);
    while !dir.join("done").exists(){
        assert!(Instant::now()<deadline,"bridge diagnostics: {:?}",worker.diagnostics());
        step(scene,worker);
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn external_bridge_real_process_observes_and_receives_native_move() {
    let dir=Scratch::new();
    let mut scene=local_scene(false);
    *scene.sim.fog_mut_for_test()=FogState::new(32,32);
    let mut program=child("positive",&dir.0);
    program.arg("--hidden").arg(scene.own.to_string());
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,12);
    assert!(worker.delegate(&scene.sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
    let start=xy(&scene);
    // Publish exactly the legal pre-tick view. Wait for the independent
    // child to prove duplicate/conflict/backpressure BEFORE admission.
    worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
    let submitted=marker(&dir.0,"submitted");
    assert!(submitted.contains("hidden_absent=1"));
    assert_eq!(worker.diagnostics().submitted,1);
    assert_eq!(worker.diagnostics().admitted,0);
    assert_eq!(xy(&scene),start);
    drive_done(&mut scene,&mut worker,&dir.0);
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.indeterminate),(2,1,1,1,2,0));
    for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
    let end=xy(&scene);assert!(end[0]>start[0]);
    let done=marker(&dir.0,"done");
    assert!(done.contains("ticket0=Applied ticket1=Refused"));
    eprintln!("R25 external actual receiver: {done}; {d:?}; physical {start:?} -> {end:?}");
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn external_bridge_stale_observation_refused_then_fresh_move() {
    let dir=Scratch::new();
    let mut scene=local_scene(false);
    let mut worker=PlayerWorker::start_external(&scene.sim,child("stale",&dir.0),config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,8);
    worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
    let old:u64=marker(&dir.0,"observed").parse().unwrap();
    let start=xy(&scene);
    worker.pause_delegation(&scene.sim).unwrap();
    worker.mark(&scene.sim,(12,10),100).unwrap();
    worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
    step(&mut scene,&mut worker);
    assert!(worker.diagnostics().grant_generation>old);
    std::fs::write(dir.0.join("release"),b"1").unwrap();
    drive_done(&mut scene,&mut worker,&dir.0);
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
    for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
    let end=xy(&scene);assert!(end[0]>start[0]);
    eprintln!("R25 external stale grant: {}; {d:?}; physical {start:?} -> {end:?}",marker(&dir.0,"done"));
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn external_bridge_timeout_disconnect_and_fresh_session_fail_closed() {
    let dir=Scratch::new();
    let mut scene=local_scene(false);
    let network=local_scene(true);
    assert!(PlayerWorker::start_external(&network.sim,child("idle",&dir.0),config(),Duration::from_secs(3)).is_err());
    assert!(!dir.0.join("idle").exists());
    let mut worker=PlayerWorker::start_external(&scene.sim,child("idle",&dir.0),config(),Duration::from_secs(3)).unwrap();
    let old:u64=marker(&dir.0,"idle").parse().unwrap();
    let frame=scene.sim.session().binary_frame();
    for _ in 0..10 {step(&mut scene,&mut worker);}
    assert_eq!(scene.sim.session().binary_frame(),frame+10);
    assert_eq!(worker.diagnostics().submitted,0);
    wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
    assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
    let retired=worker.stop();wait(||retired.finished());
    let mut program=child("disconnect",&dir.0);
    program.arg("--old-session").arg(old.to_string());
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    let new:u64=marker(&dir.0,"disconnected").parse().unwrap();
    assert_ne!(old,new);
    wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
    assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
    let retired=worker.stop();wait(||retired.finished());
    // Malformed oversized line is a bounded fail-closed input.
    let worker=PlayerWorker::start_external(&scene.sim,child("oversize",&dir.0),config(),Duration::from_secs(30)).unwrap();
    marker(&dir.0,"oversize");
    wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
    let retired=worker.stop();wait(||retired.finished());
    assert_eq!(scene.sim.pending_local_command_count(),0);
    eprintln!("R25 external lifecycle: idle child retired, 10 committed frames while child idle, old session {old} rejected by {new}, EOF/oversize retired, LAN denied");
}

fn python_script(name:&str)->ChildCommand {
    let python=std::env::var_os("VERA20K_BRIDGE_TEST_PYTHON").unwrap_or_else(||
        if cfg!(windows) {"python".into()} else {"python3".into()});
    let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools").join(name);
    assert!(script.is_file(),"missing R26 script: {script:?}");
    let mut command=ChildCommand::new(python);
    command.arg("-u").arg(script);
    command
}
struct ModelService(std::process::Child);
impl Drop for ModelService {fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
fn model_child(dir:&Path,mode:&str,hidden:u64,attempts:u32,timeout:&str)->(ModelService,ChildCommand) {
    let mut service=python_script("r26_test_model_service.py");
    service.args(["--directory"]).arg(dir).args(["--mode",mode,"--hidden"]).arg(hidden.to_string())
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    let service=ModelService(service.spawn().unwrap());
    let port:u16=marker(dir,"port").parse().unwrap();
    let mut adapter=python_script("r26_llm_adapter.py");
    adapter.args(["--directory"]).arg(dir).arg("--attempts").arg(attempts.to_string())
        .env("VERA20K_LLM_ENDPOINT",format!("http://127.0.0.1:{port}/decision"))
        .env("VERA20K_LLM_MODEL","deterministic-local-test")
        .env("VERA20K_LLM_TOKEN","local-test-only")
        .env("VERA20K_LLM_TIMEOUT",timeout).env("VERA20K_LLM_INTERVAL","0.1")
        .env_remove("VERA20K_LLM_ALLOW_REMOTE");
    (service,adapter)
}
fn wait_with_frames(scene:&mut Arena,worker:&mut PlayerWorker,dir:&Path,name:&str) {
    let deadline=Instant::now()+Duration::from_secs(15);
    while !dir.join(name).exists() {
        assert!(!dir.join("service-error").exists(),"model service rejected context");
        assert!(Instant::now()<deadline,"R26 wait {name}: {:?}",worker.diagnostics());
        *scene.sim.fog_mut_for_test()=FogState::new(32,32);
        step(scene,worker);
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn llm_bridge_real_http_model_native_receipts_and_history() {
    let dir=Scratch::new();let mut scene=local_scene(false);
    *scene.sim.fog_mut_for_test()=FogState::new(32,32);
    let (_service,program)=model_child(&dir.0,"positive",scene.own,2,"8");
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,12);
    let initial=xy(&scene);
    wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged,d.refused,d.indeterminate),(2,2,2,2,0,0));
    let req1=marker(&dir.0,"request-1");let req2=marker(&dir.0,"request-2");
    let first:serde_json::Value=serde_json::from_str(&req1).unwrap();
    let second:serde_json::Value=serde_json::from_str(&req2).unwrap();
    assert_eq!(first["pid"],second["pid"]);
    assert_ne!(first["pid"].as_u64(),Some(u64::from(std::process::id())));
    assert_eq!(second["receipts"][0]["status"].as_i64(),Some(4));
    assert_eq!(second["hidden_absent"].as_bool(),Some(true));
    let decision:serde_json::Value=serde_json::from_str(&marker(&dir.0,"decision-2")).unwrap();
    assert_eq!(decision["target"],serde_json::json!([13,10]));
    assert_eq!(decision["status"].as_i64(),Some(4));
    for _ in 0..256 {if xy(&scene)[0]>initial[0]{break;}step(&mut scene,&mut worker);}
    let final_xy=xy(&scene);assert!(final_xy[0]>initial[0]);
    eprintln!("R26 real HTTP model: {req2}; {d:?}; physical {initial:?} -> {final_xy:?}");
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn llm_bridge_invalid_service_outputs_never_submit() {
    let dir=Scratch::new();let mut scene=local_scene(false);
    *scene.sim.fog_mut_for_test()=FogState::new(32,32);
    let (_service,program)=model_child(&dir.0,"faults",scene.own,7,"8");
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,12);
    let start=xy(&scene);
    wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged),(0,0,0,0));
    assert_eq!(scene.sim.pending_local_command_count(),0);assert_eq!(xy(&scene),start);
    let reasons=["duplicate_key","decision_schema","actor_not_eligible","http_status",
        "response_budget","redirect_denied","cell_range"];
    for (i,reason) in reasons.iter().enumerate() {
        let text=marker(&dir.0,&format!("decision-{}",i+1));
        let record:serde_json::Value=serde_json::from_str(&text).unwrap();
        assert_eq!(record["result"].as_str(),Some("rejected"));
        assert_eq!(record["reason"].as_str(),Some(*reason));
    }
    eprintln!("R26 model failures: seven actual HTTP invalid/fault responses, zero proposals; {d:?}");
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn llm_bridge_delayed_old_grant_refused_and_new_decision_applied() {
    let dir=Scratch::new();let mut scene=local_scene(false);
    *scene.sim.fog_mut_for_test()=FogState::new(32,32);
    let (_service,program)=model_child(&dir.0,"stale",scene.own,2,"8");
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,8);
    worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
    let old=marker(&dir.0,"request-1");
    let frame=scene.sim.session().binary_frame();
    for _ in 0..10 {step(&mut scene,&mut worker);}
    assert_eq!(scene.sim.session().binary_frame(),frame+10);
    assert_eq!(worker.diagnostics().submitted,0);
    let start=xy(&scene);
    worker.pause_delegation(&scene.sim).unwrap();
    worker.mark(&scene.sim,(12,10),100).unwrap();
    worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
    step(&mut scene,&mut worker);
    std::fs::write(dir.0.join("release"),b"1").unwrap();
    wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
    let d=worker.diagnostics();
    assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
    let new=marker(&dir.0,"request-2");
    for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
    let end=xy(&scene);assert!(end[0]>start[0]);
    eprintln!("R26 delayed model: old {old}; new {new}; ten committed frames while service waiting; {d:?}; physical {start:?} -> {end:?}");
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn llm_bridge_timeout_does_not_submit_late_response() {
    let dir=Scratch::new();let mut scene=local_scene(false);
    *scene.sim.fog_mut_for_test()=FogState::new(32,32);
    let (_service,program)=model_child(&dir.0,"timeout",scene.own,1,"0.5");
    let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
    grant(&scene,&mut worker,12);
    worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
    marker(&dir.0,"request-1");
    let start=xy(&scene);let frame=scene.sim.session().binary_frame();
    // No game dependency on the model call; the provider may
    // reach socket timeout or the adapter's absolute deadline.
    for _ in 0..10 {step(&mut scene,&mut worker);}
    assert_eq!(scene.sim.session().binary_frame(),frame+10);
    let text=marker(&dir.0,"decision-1");
    let record:serde_json::Value=serde_json::from_str(&text).unwrap();
    assert_eq!(record["result"].as_str(),Some("rejected"));
    assert!(matches!(record["reason"].as_str(),Some("decision_timeout"|"provider_io")));
    std::thread::sleep(Duration::from_millis(2200)); // actual late service result
    let d=worker.diagnostics();assert_eq!((d.submitted,d.admitted,d.applied),(0,0,0));
    assert_eq!(xy(&scene),start);assert_eq!(scene.sim.pending_local_command_count(),0);
    assert!(!dir.0.join("service-error").exists());
    eprintln!("R26 model timeout: {text}; late response produced zero proposals; ten frames committed");
    let retired=worker.stop();wait(||retired.finished());
}

#[test]
fn bridge_explicit_profiles_separate_observation_command_resource() {
    use crate::sim::ext_modules::bridge_policy::BridgeProfile;
    assert_eq!(BridgeProfile::parse("standard").unwrap(),BridgeProfile::default());
    for text in ["observation=hidden_positions",
        "observation=hidden_positions,command=move,resource=bonus",
        "observation=standard,command=placement_bypass,resource=none",
        "observation=standard,observation=standard,command=move,resource=none"] {
        assert!(BridgeProfile::parse(text).is_err(),"{text}");
    }
    for (obs,stop) in [(false,false),(true,false),(false,true),(true,true)] {
        let text=format!("observation={},command={},resource=none",
            if obs{"hidden_positions"}else{"standard"},if stop{"move_stop"}else{"move"});
        let profile=BridgeProfile::parse(&text).unwrap();
        let dir=Scratch::new();let mut scene=local_scene(false);
        *scene.sim.fog_mut_for_test()=FogState::new(32,32);
        let network=local_scene(true);
        assert!(profile.check(&network.sim).is_err());
        let mut probe=python_script("r26_profile_probe.py");
        probe.arg("--directory").arg(&dir.0).arg("--hidden").arg(scene.own.to_string())
            .arg("--observation").arg(if obs{"1"}else{"0"}).arg("--stop").arg(if stop{"1"}else{"0"});
        let mut worker=PlayerWorker::start_external_profile(&scene.sim,probe,config(),Duration::from_secs(30),profile).unwrap();
        grant(&scene,&mut worker,12);
        let house=scene.sim.houses().order()[1];
        let money=scene.sim.houses().get(&house).unwrap().economy().available_money();
        wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
        let d=worker.diagnostics();
        let expected=if stop{1}else{0};
        assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged),(expected,expected,expected,expected));
        assert_eq!(scene.sim.houses().get(&house).unwrap().economy().available_money(),money);
        eprintln!("R26 profile isolation: {}; {}; {d:?}",profile.description(),marker(&dir.0,"done"));
        let retired=worker.stop();wait(||retired.finished());
    }
}
