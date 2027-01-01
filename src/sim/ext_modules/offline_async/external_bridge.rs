//! R25 local external controller. Private inherited child pipes, no listener.
//! This thread owns all process/pipe I/O; the simulation owner only interacts
//! with the existing bounded snapshot and ingress endpoints. No world pointer.
use super::*;
use crate::sim::ext_modules::bridge_policy::BridgeProfile;
use std::io::{BufRead,BufReader,Write};
use std::process::{Child,Command,Stdio};
use std::sync::mpsc::{self,RecvTimeoutError,TrySendError};

const MAX_REQUEST:usize=512;
static NEXT_SESSION:AtomicU64=AtomicU64::new(1);

/// A trusted local host constructs the child command. This is not an OS
/// sandbox for arbitrary executables; no remote-supplied program or arguments.
pub(super) fn spawn(session:&ScenarioSession,house:usize,config:Config,
    program:Command,idle:Duration,profile:BridgeProfile)->Result<Controller,String> {
    validate_config(config)?;
    if idle<Duration::from_millis(100) || idle>Duration::from_secs(300) {
        return Err("Bridge idle timeout out of range".into());
    }
    let generation=NEXT_SESSION.fetch_update(Ordering::Relaxed,Ordering::Relaxed,
        |n|n.checked_add(1)).map_err(|_|"Bridge session IDs exhausted")?;
    let start_frame=session.binary_frame();
    let (inbox,producer)=IngressOwner::new_with_watermark(config.mailbox_capacity,start_frame,generation,0)
        .map_err(mail_fault)?;
    let shared=Arc::new(Shared::default());
    let worker=Arc::clone(&shared);
    let handle=thread::Builder::new().name(format!("vera-bridge-{generation}")).spawn(move||{
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
            serve(program,idle,generation,&worker,producer,profile)));
        match result {
            Ok(Ok(()))=>worker.phase.store(STOPPED,Ordering::Release),
            other=>{
                let reason=match other {Ok(Err(e))=>e,_=>"Bridge supervisor panic".into()};
                log::warn!(target:"copilot","R25 bridge session={generation} retired: {reason}");
                if let Ok(mut f)=worker.failure.lock(){*f=Some(reason);}
                worker.phase.store(FAULTED,Ordering::Release);
            }
        }
    }).map_err(|e|format!("Bridge supervisor: {e}"))?;
    let controller=Controller {
        shared,thread:handle.thread().clone(),bytes:Arc::from(&[][..]),generation,
        restart_attempts:0,checkpoint_serial:0,last_checkpoint:None,house,config,
        published:0,replaced:0,publication_busy:0,last_snapshot_frame:None,last_capture_attempt:None,
        last_snapshot_bytes:0,snapshot_micros:0,snapshot_refused:0,inbox,start_frame,
        sealed:VecDeque::new(),inflight:Vec::new(),completions:VecDeque::new(),
        receipt_cursor:0,native_queued:0,native_refused:0,completed:0,mailbox_busy:0,stale:0,
    };
    drop(handle);
    Ok(controller)
}

/// Kill/reap the direct child on the supervisor, including partial startup
/// and unwind. The owner never waits for child exit. Descendant process
/// containment is outside this trusted-program contract.
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {let _=self.0.kill();let _=self.0.wait();}
}

/// At most one bounded outstanding request in the read channel. Never use
/// read_line on untrusted lengths. EOF in the middle of a record is invalid.
fn read_request(reader:&mut impl BufRead)->Result<Option<String>,String> {
    let mut bytes=Vec::new();
    loop {
        let buf=reader.fill_buf().map_err(|e|e.to_string())?;
        if buf.is_empty() {
            return if bytes.is_empty(){Ok(None)}else{Err("partial bridge request".into())};
        }
        let end=buf.iter().position(|&b|b==b'\n');
        let len=end.map_or(buf.len(),|i|i+1);
        if bytes.len()+len>MAX_REQUEST {return Err("bridge request too long".into());}
        bytes.extend_from_slice(&buf[..len]);
        reader.consume(len);
        if end.is_some() {
            if !bytes.is_ascii(){return Err("bridge request must be ASCII".into());}
            return String::from_utf8(bytes).map(Some).map_err(|e|e.to_string());
        }
    }
}

fn hex(bytes:&[u8])->String {
    const DIGITS:&[u8;16]=b"0123456789abcdef";
    let mut out=String::with_capacity(bytes.len()*2);
    for &b in bytes {out.push(DIGITS[(b>>4) as usize] as char);out.push(DIGITS[(b&15) as usize] as char);}
    out
}
fn error(e:MailError)->String {
    let code=match e {
        MailError::Busy=>"BUSY",MailError::Backpressure=>"BACKPRESSURE",
        MailError::StaleFrame=>"STALE_FRAME",MailError::SequenceGap=>"SEQUENCE_GAP",
        MailError::Conflict=>"CONFLICT",MailError::RetiredOrUnknown=>"RETIRED",
        MailError::Revoked=>"REVOKED",MailError::NotSealed=>"NOT_TERMINAL",
        MailError::Invalid=>"INVALID",MailError::Poisoned=>"FAULT",
    };
    format!("ERR {code}")
}
fn status(s:MailStatus)->i64 {
    match s {
        MailStatus::Queued=>codes::QUEUED,MailStatus::Sealed=>codes::SEALED,MailStatus::Executing=>codes::EXECUTING,
        MailStatus::Terminal(MailOutcome::Applied)=>codes::APPLIED,
        MailStatus::Terminal(MailOutcome::Refused)=>codes::REFUSED,
        MailStatus::Terminal(MailOutcome::Cancelled)=>codes::CANCELLED,
        MailStatus::Terminal(MailOutcome::Indeterminate)=>codes::INDETERMINATE,
    }
}

/// Only one delivered observation token is current in the producer. The
/// owner independently rechecks the frame, grant generation and native
/// authority. A child cannot choose a frame, grant epoch, house or sender.
struct Protocol {
    session:u64,
    hello:bool,
    serial:u64,
    observed:Option<Arc<SeatSnapshot>>,
    profile:BridgeProfile,
}
impl Protocol {
    fn request(&mut self,line:&str,shared:&Shared,producer:&IngressProducer)->Result<String,String> {
        let parts:Vec<_>=line.split_ascii_whitespace().collect();
        if !self.hello {
            if parts.as_slice()!=&["HELLO","1"] {return Err("bridge version handshake required".into());}
            self.hello=true;
            return Ok(format!("HELLO 1 {}",self.session));
        }
        if shared.stop.load(Ordering::Acquire){return Err("bridge revoked".into());}
        if parts.get(1).and_then(|s|s.parse::<u64>().ok())!=Some(self.session) {
            return Ok("ERR SESSION".into());
        }
        let response=match parts.as_slice() {
            ["PING",_]=>"PONG".into(),
            ["OBS",_]=>{
                let latest=match shared.latest.try_lock() {
                    Ok(mut slot)=>slot.take(),
                    Err(TryLockError::WouldBlock)=>return Ok("ERR BUSY".into()),
                    Err(TryLockError::Poisoned(_))=>return Err("snapshot slot poisoned".into()),
                };
                // Repeated OBS without a new owner publication returns WAIT,
                // rather than refreshing an old image's age or token.
                let Some(image)=latest else{return Ok("WAIT".into());};
                let intents=image.intent_bytes().ok_or("missing intent image")?;
                self.serial=self.serial.checked_add(1).ok_or("observation token exhausted")?;
                let response=format!("OBS {} {} {} {} {}",self.serial,image.frame(),
                    image.grant_generation(),hex(&image.encode()),hex(intents));
                self.observed=Some(image);
                shared.callbacks.fetch_add(1,Ordering::Relaxed);
                response
            }
            ["PROFILE",_]=>format!("PROFILE {} {} 0",u8::from(self.profile.hidden_positions()),u8::from(self.profile.stop())),
            ["CHEAT_VIEW",_,token]=>{
                if !self.profile.hidden_positions(){return Ok("ERR DENIED".into());}
                if token.parse::<u64>().ok()!=Some(self.serial){return Ok("ERR INVALID".into());}
                match self.observed.as_ref().and_then(|image|image.bridge_extra()) {
                    Some(extra)=>format!("EXTRA {} {}",self.serial,hex(extra)),
                    None=>"ERR UNAVAILABLE".into(),
                }
            }
            ["STOP",_,token,seq,actor]=>{
                if !self.profile.stop(){return Ok("ERR DENIED".into());}
                let (Ok(token),Ok(sequence),Ok(actor))=(token.parse::<u64>(),seq.parse::<u64>(),actor.parse::<i64>())
                    else{return Ok("ERR INVALID".into());};
                if token!=self.serial || actor<=0 || sequence>=i64::MAX as u64 {return Ok("ERR INVALID".into());}
                let Some(image)=self.observed.as_ref() else{return Ok("ERR NO_OBSERVATION".into());};
                let proposal=Proposal{observed_frame:image.frame(),grant_generation:image.grant_generation(),
                    order:Order{kind:2,target:0,value:0,units:vec![actor]}};
                submit(producer,shared,sequence,proposal)
            }
            ["MOVE",_,token,seq,actor,x,y]=>{
                let (Ok(token),Ok(sequence),Ok(actor),Ok(x),Ok(y))=(token.parse::<u64>(),
                    seq.parse::<u64>(),actor.parse::<i64>(),x.parse::<u16>(),y.parse::<u16>())
                    else{return Ok("ERR INVALID".into());};
                if token!=self.serial || actor<=0 || sequence>=i64::MAX as u64 {
                    return Ok("ERR INVALID".into());
                }
                let Some(image)=self.observed.as_ref() else{return Ok("ERR NO_OBSERVATION".into());};
                // Exactly one semantic Move, no raw events and no alternate
                // domain. Native owner checks foreign/gone/selection/holds.
                let proposal=Proposal{observed_frame:image.frame(),grant_generation:image.grant_generation(),
                    order:Order{kind:0,target:super::super::cell_ref(x,y),value:0,units:vec![actor]}};
                submit(producer,shared,sequence,proposal)
            }
            ["RECEIPT",_,seq]|["ACK",_,seq]=>{
                let Ok(sequence)=seq.parse::<u64>() else{return Ok("ERR INVALID".into());};
                match producer.try_receipt(sequence) {
                    Ok(s) if parts[0]=="ACK"=>{
                        // Do not acknowledge a status sampled before the
                        // owner completed it, even if completion races ACK.
                        if !matches!(s,MailStatus::Terminal(_)){return Ok("ERR NOT_TERMINAL".into());}
                        match producer.try_ack(sequence) {
                            Ok(())=>{shared.acknowledged.fetch_add(1,Ordering::Relaxed);format!("ACK {sequence} {}",status(s))}
                            Err(e)=>error(e),
                        }
                    }
                    Ok(s)=>format!("RECEIPT {sequence} {}",status(s)),
                    Err(e)=>error(e),
                }
            }
            _=>"ERR UNSUPPORTED".into(),
        };
        Ok(response)
    }
}

fn submit(producer:&IngressProducer,shared:&Shared,sequence:u64,proposal:Proposal)->String {
    match producer.try_submit(sequence,proposal) {
        Ok(ingress::MailAdmission::Queued(t))=>{
            shared.submitted.fetch_add(1,Ordering::Relaxed);
            format!("QUEUED {}",t.sequence())
        }
        Ok(ingress::MailAdmission::Duplicate(t))=>format!("DUPLICATE {}",t.sequence()),
        Err(e)=>error(e),
    }
}
fn serve(mut program:Command,idle:Duration,session:u64,shared:&Shared,producer:IngressProducer,profile:BridgeProfile)->Result<(),String>{
    // Only the supervisor performs potentially blocking process startup.
    if shared.stop.load(Ordering::Acquire){return Ok(());}
    let mut child=ChildGuard(program.stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::inherit()).spawn().map_err(|e|format!("Bridge spawn: {e}"))?);
    let stdout=child.0.stdout.take().ok_or("bridge child stdout missing")?;
    let mut stdin=child.0.stdin.take().ok_or("bridge child stdin missing")?;
    let (requests,rx)=mpsc::sync_channel::<Result<String,String>>(1);
    let (replies,tx)=mpsc::sync_channel::<String>(1);
    // Separate blocking pipes from the supervisor. A child that does not
    // read cannot hold the owner or supervisor. Killing the direct child
    // normally closes both pipes. No joins are performed by the owner.
    thread::Builder::new().name("vera-bridge-read".into()).spawn(move||{
        let mut reader=BufReader::new(stdout);
        loop {
            match read_request(&mut reader) {
                Ok(Some(line))=>if requests.send(Ok(line)).is_err(){break;},
                Ok(None)=>break,
                Err(e)=>{let _=requests.send(Err(e));break;}
            }
        }
    }).map_err(|e|format!("Bridge reader: {e}"))?;
    thread::Builder::new().name("vera-bridge-write".into()).spawn(move||{
        for line in tx {
            if stdin.write_all(line.as_bytes()).and_then(|_|stdin.write_all(b"\n"))
                .and_then(|_|stdin.flush()).is_err(){break;}
        }
    }).map_err(|e|format!("Bridge writer: {e}"))?;
    let mut protocol=Protocol{session,hello:false,serial:0,observed:None,profile};
    let mut last=Instant::now();
    shared.phase.store(IDLE,Ordering::Release);
    log::info!(target:"copilot","R25 bridge session={session} child pid={} started (private stdio)",child.0.id());
    loop {
        if shared.stop.load(Ordering::Acquire){return Ok(());}
        if last.elapsed()>=idle {return Err("Bridge idle/handshake timeout".into());}
        if let Some(exit)=child.0.try_wait().map_err(|e|e.to_string())?{
            return Err(format!("Bridge child disconnected: {exit}"));
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Ok(line))=>{
                let reply=protocol.request(&line,shared,&producer)?;
                if shared.stop.load(Ordering::Acquire){return Ok(());}
                match replies.try_send(reply) {
                    Ok(())=>last=Instant::now(),
                    Err(TrySendError::Full(_))=>return Err("Bridge reply backpressure; retire".into()),
                    Err(TrySendError::Disconnected(_))=>return Err("Bridge output disconnected".into()),
                }
                // Bound abusive polling independently of game frames.
                thread::sleep(Duration::from_millis(1));
            }
            Ok(Err(e))=>return Err(e),
            Err(RecvTimeoutError::Timeout)=>{},
            Err(RecvTimeoutError::Disconnected)=>return Err("Bridge input disconnected".into()),
        }
    }
}
