//! Two peers of a certified LAN room, one with a Copilot.

use super::*;
use crate::sim::ext_modules::offline_async::{Config,player_worker::PlayerWorker};
use crate::sim::command::CommandRecord;
use crate::sim::command_queue::{FrameChecksumState,FrameInfo};
use crate::sim::world::{FrameEffects,NetworkCommandBoundary,NetworkCommandError,NetworkCommandQueues,
    NetworkQueueContext,NetworkQueuePass,SimFrameOutput,TickLane};
use vera20k_net::net::{
    live_commands::{LiveCommandSession,LiveCommandMode,StartupAgreement,automation::AutomationPolicy},
    reliable::{LanConnectionConfig,LanConnections,RetryTiming},
    udp::{LanUdpTransport,UdpBindConfig},
    lan_messages::SessionScope,
};
use std::cell::{Cell,RefCell};
use std::net::{Ipv4Addr,SocketAddrV4};
use std::num::{NonZeroU8,NonZeroU32};
use std::time::{Duration,Instant};

fn scene(local:usize)->Arena {
    let rules=rules();
    let mut sim=crate::sim::arena_fixture::rival_arena(&rules,0x51A7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let own=sim.spawn_object("MTNK","Russians",4,4,0,&rules).unwrap();
    let hidden_enemy=sim.spawn_object("MTNK","Americans",10,10,0,&rules).unwrap();
    let visible_enemy=sim.spawn_object("MTNK","Americans",6,6,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    let owners=sim.houses().order().to_vec();
    for &owner in &owners {
        let house=sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_is_human_for_test(true);
        house.set_current_iq_for_test(0);
    }
    sim.install_session_mode(ScenarioGameMode::Lan);
    let session=sim.session_mut_for_test();
    session.set_current_house_for_test(Some(owners[local]));
    session.game_options_mut_for_test().short_game=false;
    session.install_network_timing(10);
    session.install_network_command_timing(0,NonZeroU8::new(5).unwrap(),[0,1]);
    sim.ext_modules_mut().set_automation_allowed_for_test(true);
    Arena {sim,rules,own,hidden_enemy,visible_enemy}
}

fn socket()->LanUdpTransport {
    let bind=SocketAddrV4::new(Ipv4Addr::LOCALHOST,0);
    LanUdpTransport::bind(UdpBindConfig {primary:bind,alternate:bind},
        LanConnections::new(LanConnectionConfig::default(),RetryTiming {
            retry_delta:0,max_retries:u32::MAX,timeout:u32::MAX,
        })).unwrap()
}

struct Boundary {
    live:RefCell<LiveCommandSession>,
    checksums:RefCell<FrameChecksumState>,
    now:Cell<u32>,
    applied:RefCell<Vec<(u32,CommandRecord,bool)>>,
}
impl Boundary {
    fn new(live:LiveCommandSession)->Self {
        Self {live:RefCell::new(live),checksums:RefCell::new(Default::default()),
            now:Cell::new(1000),applied:RefCell::new(Vec::new())}
    }
}
impl NetworkCommandBoundary for &Boundary {
    fn exchange_commands(&mut self,context:NetworkQueueContext,queues:&mut NetworkCommandQueues<'_>)
        ->Result<Option<NetworkQueuePass>,NetworkCommandError> {
        let ahead=queues.max_ahead_frames().unwrap_or(10);
        self.live.borrow_mut().poll(queues,context,ahead,self.now.get(),
            self.now.get().wrapping_mul(16),0).map(Some)
            .map_err(|e|NetworkCommandError::Unavailable(e.to_string()))
    }
    fn record_frame_checksum(&mut self,frame:u32,checksum:u32) {
        self.checksums.borrow_mut().record_frame_checksum(frame,checksum);
    }
    fn compare_frame_info(&self,record:&CommandRecord,current_frame:i32)->Result<bool,NetworkCommandError> {
        self.checksums.borrow().compare_frame_info(FrameInfo::decode(record).unwrap(),current_frame)
            .map_err(NetworkCommandError::Mismatch)
    }
}
fn frame(scene:&mut Arena,b:&Boundary,mut worker:Option<&mut PlayerWorker>)->SimFrameOutput {
    let mut observe=|sim:&Simulation,record:&CommandRecord,applied:bool| {
        b.applied.borrow_mut().push((sim.session().binary_frame(),record.clone(),applied));
        if let Some(worker)=worker.as_deref_mut() { worker.observe_native(sim,record,applied); }
    };
    let mut net=b;
    let mut effects=FrameEffects::empty().with_network_commands(&mut net).with_command_applied(&mut observe);
    let result=if scene.sim.pending_network_wait() {
        scene.sim.resume_network_wait(&scene.rules,&mut effects).unwrap()
    } else {
        scene.sim.advance_app_frame(&[],&scene.rules,33,TickLane::Ordinary,&mut effects).unwrap()
    };
    if let Some(worker)=worker { worker.finish_frame(result.tick.frame_committed); }
    result
}
fn pair_frame(scenes:&mut [Arena;2],b:&[Boundary;2],frame_no:u32,mut worker:Option<&mut PlayerWorker>)->bool {
    let mut complete=[false;2];
    let mut checksums=[None;2];
    let start=Instant::now();
    while !complete.iter().all(|done|*done) {
        for side in 0..2 {
            if complete[side] { continue; }
            let now=1000+frame_no*10+(start.elapsed().as_millis()/16) as u32;
            b[side].now.set(b[side].now.get().max(now));
            let output=frame(&mut scenes[side],&b[side],worker.as_deref_mut().filter(|_|side==1));
            assert!(output.network_failure.is_none(),"LAN native failure at {frame_no}: {:?}",output.network_failure);
            if let Some(sync)=output.multiplayer_checksum {
                checksums[side]=Some(sync.checksum.expect("real multiplayer checksum").value);
            }
            complete[side]=output.tick.frame_committed;
        }
        assert!(start.elapsed()<Duration::from_secs(20),"LAN frame {frame_no} stalled");
        std::thread::yield_now();
    }
    assert_eq!(checksums[0],checksums[1],"LAN frame {frame_no} checksum");
    assert!(checksums[0].is_some(),"no checksum for committed LAN frame {frame_no}");
    true
}

#[test]
fn network_guest_chain_multiple_moves_and_revoke() { drive_guest_chain(2,false); }
#[test]
fn network_guest_chain_beacon_pause_preserves_committed_move() { drive_guest_chain(2,true); }

/// Both players accepted `bytes` for player 1; not the production lobby.
fn certified_pair(scenes:&[Arena;2],bytes:&[u8])->[Boundary;2] {
    let policy=AutomationPolicy {
        room_nonce:[71;16],room_revision:1,authority_row:1,sender:1,
        guest_sha256:crate::util::sha256::sha256_bytes(bytes),
    };
    // Explicit test-room consent on both endpoints, not the production lobby.
    let agreed=StartupAgreement::new([(0,0),(1,1)],[0,1],0x51A7,10,30,
        NonZeroU32::new(5).unwrap(),scenes[0].sim.state_hash(),0,"i3b","").unwrap()
        .with_automation(policy).unwrap();
    let mut wires=[socket(),socket()];
    let addresses=wires.each_ref().map(|wire|wire.primary_addr().unwrap());
    for (i,wire) in wires.iter_mut().enumerate() {
        wire.set_lan_scope(SessionScope {epoch:policy.room_nonce,revision:policy.room_revision}).unwrap();
        wire.connections_mut().add_peer((1-i) as i32,addresses[1-i]).unwrap();
    }
    let [a,b]=wires;
    [
        Boundary::new(LiveCommandSession::new(agreed.clone(),a,0,0x51A7,
            NonZeroU32::new(5).unwrap(),LiveCommandMode::Lan,None).unwrap()),
        Boundary::new(LiveCommandSession::new(agreed,b,1,0x51A7,
            NonZeroU32::new(5).unwrap(),LiveCommandMode::Lan,None).unwrap()),
    ]
}

/// A match in which player 1's Copilot just queued its first Move.
fn queued_move(receipt:i64)->([Arena;2],[Boundary;2],PlayerWorker,u32) {
    let mut scenes=[scene(0),scene(1)];
    let bytes=super::super::offline_async_tests::mover_count(scenes[1].hidden_enemy,1,cell_ref(12,10),receipt,1);
    let boundaries=certified_pair(&scenes,&bytes);
    pair_frame(&mut scenes,&boundaries,0,None);
    let mut worker=PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,
        Config {snapshot_interval:1,max_observation_lag:600,mailbox_capacity:8}).unwrap();
    for f in 1..=200 {
        let side=&mut scenes[1];
        worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).unwrap();
        if worker.diagnostics().admitted==1 { return (scenes,boundaries,worker,f); }
        pair_frame(&mut scenes,&boundaries,f,Some(&mut worker));
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no Move was queued: {:?}",worker.diagnostics());
}

fn copilot_moves(b:&Boundary,actor:u64)->Vec<bool> {
    b.applied.borrow().iter().filter(|(_,r,_)|crate::sim::command::MegaMissionRecord::decode(r)
        .is_some_and(|m|m.source_id==actor as i32 && matches!(m.order,
            crate::sim::command::MegaMissionOrder::Move {target_x:12,target_y:10}))).map(|m|m.2).collect()
}

#[test]
fn network_guest_chain_queued_move_survives_a_player_leaving() {
    let (mut scenes,boundaries,mut worker,first)=queued_move(4);
    let actor=scenes[1].hidden_enemy;
    let gone=scenes[1].sim.houses().order()[0];
    let side=&mut scenes[1];
    assert!(boundaries[1].live.borrow_mut().remove_peer(0));
    let local=side.sim.houses().order()[1];
    let removal=side.sim.encode_remove_player_record(local,0).unwrap();
    let tick=side.sim.session().tick();
    assert!(side.sim.issue_local_command(CommandEnvelope::synchronized(removal,tick)));
    assert!(worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).is_err());
    let retired=worker.stop();
    let start=Instant::now();
    let mut f=first;
    while copilot_moves(&boundaries[1],actor).is_empty() {
        boundaries[1].now.set(1000+f*10+(start.elapsed().as_millis()/16) as u32);
        let output=frame(side,&boundaries[1],None);
        assert!(output.network_failure.is_none(),"{:?}",output.network_failure);
        if output.tick.frame_committed { f+=1; }
        assert!(start.elapsed()<Duration::from_secs(20),"the queued Move never ran");
    }
    assert_eq!(copilot_moves(&boundaries[1],actor),[true]);
    assert!(side.sim.houses().get(&gone).is_some());
    let deadline=Instant::now()+Duration::from_secs(5);
    while !retired.finished() { assert!(Instant::now()<deadline);std::thread::yield_now(); }
}

#[test]
fn network_guest_chain_receipt_claims_only_what_it_can_prove() {
    // The player gives the very same order in the same frame, or
    // nobody saw the order run: neither is a success.
    for repeated in [true,false] {
        let (mut scenes,boundaries,mut worker,first)=queued_move(7);
        let actor=scenes[1].hidden_enemy;
        if repeated {
            let side=&mut scenes[1];
            let house=side.sim.houses().order()[1];
            let same=side.sim.encode_megamission_record(house,&movement(actor)).unwrap();
            let tick=side.sim.session().tick();
            assert!(side.sim.issue_local_command(CommandEnvelope::synchronized(same,tick)));
        }
        for f in first..first+40 {
            pair_frame(&mut scenes,&boundaries,f,Some(&mut worker).filter(|_|repeated));
            let side=&mut scenes[1];
            worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).unwrap();
            if worker.diagnostics().acknowledged==1 { break; }
            std::thread::sleep(Duration::from_millis(2));
        }
        let d=worker.diagnostics();
        assert_eq!((d.applied,d.refused,d.indeterminate,d.acknowledged),(0,0,1,1),"repeated={repeated}");
        assert_eq!(copilot_moves(&boundaries[1],actor).len(),if repeated {2} else {1});
        assert_eq!(d.manual_barriers>0,repeated,"only the player's order is manual input");
        worker.stop();
    }
}

#[test]
fn network_guest_chain_unit_dies_before_its_move_runs() {
    let (mut scenes,boundaries,mut worker,first)=queued_move(7);
    let actor=scenes[1].hidden_enemy;
    for side in &mut scenes { side.sim.despawn_entity_for_test(actor); }
    for f in first..first+40 {
        pair_frame(&mut scenes,&boundaries,f,Some(&mut worker));
        let side=&mut scenes[1];
        worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).unwrap();
        if worker.diagnostics().acknowledged==1 { break; }
        std::thread::sleep(Duration::from_millis(2));
    }
    let d=worker.diagnostics();
    assert_eq!((d.applied,d.refused,d.indeterminate,d.acknowledged),(0,0,1,1),"nothing executed it");
    assert_eq!(d.manual_barriers,0,"the Copilot's own order is not manual input");
    worker.stop();
}

fn drive_guest_chain(count:u32,with_intents:bool) {
    let mut scenes=[scene(0),scene(1)];
    let actor=scenes[1].hidden_enemy;
    assert_eq!(actor,scenes[0].hidden_enemy);
    let bytes=if with_intents {intent_mover(count,false)} else {super::super::offline_async_tests::mover_count(actor,1,cell_ref(12,10),4,count)};
    let boundaries=certified_pair(&scenes,&bytes);
    let mut samples=u32::from(pair_frame(&mut scenes,&boundaries,0,None));
    assert!(boundaries.iter().all(|b|!b.live.borrow().startup_pending()));
    let config=Config {snapshot_interval:1,max_observation_lag:600,mailbox_capacity:8};
    assert!(PlayerWorker::start_network(&scenes[0].sim,&mut boundaries[0].live.borrow_mut(),&bytes,config).is_err());
    let mut worker=PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,config).unwrap();
    if with_intents {
        worker.delegate(&scenes[1].sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
        assert!(worker.delegate(&scenes[1].sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
        worker.mark(&scenes[1].sim,(12,10),75).unwrap();
    }
    let mut paused=false; let mut resumed=false;
    let xy=|scene:&Arena|crate::sim::movement::ground_pose::position_world_xy(
        &scene.sim.entities().get(actor).unwrap().position);
    let initial=xy(&scenes[1]);
    let mut finished=false;
    let mut last_frame=0;
    let mut admitted_at=None;
    for f in 1..=200 {
        let other=&mut scenes[0];
        let house=other.sim.houses().order()[0];
        let stop=other.sim.encode_stop_record(house,other.own).unwrap();
        let tick=other.sim.session().tick();
        assert!(other.sim.issue_local_command(CommandEnvelope::synchronized(stop,tick)));
        let scene=&mut scenes[1];
        worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
        if worker.diagnostics().admitted==1 && admitted_at.is_none() {
            admitted_at=Some(scene.sim.session().binary_frame());
        }
        if with_intents && !paused && worker.diagnostics().admitted==1 {
            worker.pause_delegation(&scene.sim).unwrap();
            paused=true;
            eprintln!("I6 LAN pause after native admission; committed ticket retained");
        }
        if with_intents && paused && !resumed && worker.diagnostics().acknowledged==1 {
            assert_eq!(worker.diagnostics().admitted,1);
            worker.mark(&scene.sim,(13,10),100).unwrap();
            worker.delegate(&scene.sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
            resumed=true;
        }
        samples+=u32::from(pair_frame(&mut scenes,&boundaries,f,Some(&mut worker)));
        assert_eq!(xy(&scenes[0]),xy(&scenes[1]),"LAN physical position at {f}");
        last_frame=f;
        if worker.diagnostics().acknowledged==u64::from(count) && xy(&scenes[1])[0]>initial[0] {
            finished=true;break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(finished,"LAN guest did not settle and move: {:?}",worker.diagnostics());
    assert!(samples>0,"must compare real multiplayer checksum samples");
    if with_intents {assert!(paused && resumed,"actual pause and regrant");}
    let d=worker.diagnostics();
    let expected=u64::from(count);
    assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged,d.indeterminate),(expected,expected,expected,expected,0));
    assert_eq!(d.manual_barriers,0,"neither the other player's orders nor its own Move is manual input");
    // Actual native receiver records, not mock ledger callbacks.
    let mut executed=Vec::new();
    for b in &boundaries {
        let moves=b.applied.borrow();
        let moves=moves.iter().filter(|(_,r,_)|crate::sim::command::MegaMissionRecord::decode(r)
            .is_some_and(|m| m.source_id==actor as i32 &&
                matches!(m.order,crate::sim::command::MegaMissionOrder::Move { .. }))).collect::<Vec<_>>();
        assert_eq!(moves.len(),count as usize);
        assert!(moves[0].0>admitted_at.expect("actual OutList admission frame"),"the stream gave it a later frame");
        assert!(moves.windows(2).all(|pair|pair[0].0<pair[1].0));
        for (index,actual) in moves.iter().enumerate() {
            if with_intents {
                let decoded=crate::sim::command::MegaMissionRecord::decode(&actual.1).unwrap();
                assert_eq!(decoded.order,crate::sim::command::MegaMissionOrder::Move {
                    target_x:12+index as i16,target_y:10 });
            }
            assert!(actual.2);
        }
        executed.push(moves.iter().map(|m|m.0).collect::<Vec<_>>());
    }
    assert_eq!(executed[0],executed[1],"both machines run each Move in the same frame");
    eprintln!("I3-B actual LAN Guest: {d:?}; admitted_at={admitted_at:?}; executed={:?}; samples={samples}; physical {initial:?} -> {:?}",executed[0],xy(&scenes[1]));
    if with_intents {
        eprintln!("I6 LAN intent Guest: committed first Move settled during pause; updated beacon issued second Move; {d:?}");
    }
    // Turning it off is local: the peer sees ordinary Moves end.
    boundaries[1].live.borrow_mut().retire_automation_authority();
    let scene=&mut scenes[1];
    assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
    let retired=worker.stop();
    for f in last_frame+1..=last_frame+20 { samples+=u32::from(pair_frame(&mut scenes,&boundaries,f,None)); }
    let deadline=Instant::now()+Duration::from_secs(5);
    while !retired.finished() {
        assert!(Instant::now()<deadline);std::thread::yield_now();
    }
    assert!(PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,config).is_err());
    eprintln!("I3-B retired; new lease refused; checksum samples={samples}");
}
