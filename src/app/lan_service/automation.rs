// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Local explicit LAN automation consent. Ordinary room chat from remote
//! participants is display-only, never parsed as a local acceptance.
use crate::net::lan_messages::SessionScope;
use crate::net::live_commands::automation::AutomationPolicy;
use crate::app::match_runtime::session::MatchSession;
use std::{collections::BTreeMap, net::SocketAddrV4, path::Path, io::Read};
use super::PeerAdmission;

const MAGIC:&[u8;4]=b"VAI1";
const WIRE_LEN:usize=4+24+1+32+16+16+1+8;
pub fn is_control(bytes:&[u8])->bool { bytes.starts_with(MAGIC) }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum Kind { Review, Yes, No, Cancel }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct Wire { scope:SessionScope, offer:Offer, peer:PeerAdmission, kind:Kind, serial:u64 }
impl Wire {
    fn encode(self)->Vec<u8> {
        let mut bytes=MAGIC.to_vec();
        bytes.extend(self.scope.encode());
        bytes.push(self.offer.row);
        bytes.extend(self.offer.digest);
        bytes.extend(self.peer.join_nonce);
        bytes.extend(self.peer.admission_nonce);
        bytes.push(match self.kind { Kind::Review=>0,Kind::Yes=>1,Kind::No=>2,Kind::Cancel=>3 });
        bytes.extend(self.serial.to_le_bytes());
        bytes
    }
    fn decode(bytes:&[u8])->anyhow::Result<Self> {
        anyhow::ensure!(bytes.len()==WIRE_LEN && is_control(bytes),"Invalid LAN automation message");
        let scope=SessionScope::decode(&bytes[4..28]).ok_or_else(||anyhow::anyhow!("Invalid automation scope"))?;
        let offer=Offer {row:bytes[28],digest:bytes[29..61].try_into()?};
        let peer=PeerAdmission {join_nonce:bytes[61..77].try_into()?,admission_nonce:bytes[77..93].try_into()?};
        let kind=match bytes[93] {0=>Kind::Review,1=>Kind::Yes,2=>Kind::No,3=>Kind::Cancel,_=>anyhow::bail!("Invalid automation decision")};
        let serial=u64::from_le_bytes(bytes[94..102].try_into()?);
        anyhow::ensure!(scope.epoch!=[0;16] && scope.revision!=0 && offer.row<32 && offer.digest!=[0;32]
            && peer.join_nonce!=[0;16] && peer.admission_nonce!=[0;16]
            && (matches!(kind,Kind::Review|Kind::Cancel)==(serial==0)),"Invalid automation message fields");
        Ok(Self {scope,offer,peer,kind,serial})
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct Review {scope:SessionScope,offer:Offer}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct Vote {peer:PeerAdmission,serial:u64,yes:bool}

/// Selected trusted local bytes, not a remotely supplied path. Keep the
/// exact bytes reviewed until the match takes ownership.
struct SelectedGuest {name:String,bytes:Vec<u8>,digest:[u8;32]}
impl std::fmt::Debug for SelectedGuest {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("SelectedGuest").field("name",&self.name).field("length",&self.bytes.len()).finish()
    }
}
fn read_guest(path:&Path)->anyhow::Result<SelectedGuest> {
    let file=std::fs::File::open(path)?;
    anyhow::ensure!(file.metadata()?.is_file(),"Guest must be a regular file");
    let limit=crate::map::ext_module_pack::MAX_MODULE_BYTES;
    let mut bytes=Vec::new();
    file.take(limit as u64+1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len()<=limit && bytes.starts_with(b"\0asm\x01\0\0\0"),"Invalid or oversized Wasm module");
    let digest=crate::util::sha256::sha256_bytes(&bytes);
    let name=path.file_name().and_then(|n|n.to_str()).unwrap_or("Guest").to_owned();
    Ok(SelectedGuest {name,bytes,digest})
}
fn hex(digest:[u8;32])->String { digest.iter().map(|b|format!("{b:02x}")).collect() }


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Offer {
    row:u8,
    digest:[u8;32],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Prepared {
    before:SessionScope,
    launch:[u8;32],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Accepted {
    offer:Offer,
    scope:SessionScope,
    launch:[u8;32],
}

#[derive(Debug, Default)]
pub(super) struct Consent {
    offer:Option<Offer>,
    prepared:Option<Prepared>,
    accepted:Option<Accepted>,
    review:Option<Review>,
    // Reject conflicting/replayed host reviews at a revision, including
    // after Cancel. A new offer requires a new ordinary Options revision.
    canceled:Option<Review>,
    votes:BTreeMap<SocketAddrV4,Vote>,
    decision_serial:u64,
    selected:Option<SelectedGuest>,
}

fn parse_offer(row:&str,digest:&str)->anyhow::Result<Offer> {
    let row:u8=row.parse()?;
    anyhow::ensure!(row<32 && digest.len()==64 && digest.bytes().all(|b|b.is_ascii_hexdigit()),
        "Use /ai offer ROW SHA256 or /ai yes ROW SHA256 (64 hex digits)");
    let mut sha=[0;32];
    for (i,byte) in sha.iter_mut().enumerate() {
        *byte=u8::from_str_radix(&digest[i*2..i*2+2],16)?;
    }
    anyhow::ensure!(sha!=[0;32],"Guest SHA-256 cannot be zero");
    Ok(Offer {row,digest:sha})
}

fn fingerprint(session:&MatchSession)->anyhow::Result<[u8;32]> {
    let mut launch=session.network_setup().ok_or_else(||anyhow::anyhow!("No admitted room"))?.clone();
    // Normalize the ordinary fog-start freeze on both sides. Readiness
    // and connected-source bookkeeping are different before/after freeze.
    launch.options.apply_fog_start();
    let bytes=serde_json::to_vec(&(&launch,session.network_map_metadata(),session.network_start_seed()))?;
    Ok(crate::util::sha256::sha256_bytes(&bytes))
}

fn valid_room(session:&MatchSession,offer:Offer)->anyhow::Result<()> {
    let launch=session.network_setup().ok_or_else(||anyhow::anyhow!("No admitted room"))?;
    anyhow::ensure!(session.campaign_room().is_none() && !session.network_shares_bases()
        && launch.humans.len()>=2 && launch.humans.iter().all(|h|!h.is_observer())
        && launch.humans.iter().any(|h|h.raw_slot_index==Some(offer.row)),
        "LAN Copilot requires a full non-observer, non-shared-house skirmish roster and an admitted human authority row");
    Ok(())
}

impl Consent {
    fn offer(&mut self,offer:Offer) {
        let selected=self.selected.take();
        *self=Self {offer:Some(offer),selected,..Default::default()};
    }
    fn prepare(&mut self,before:SessionScope,launch:[u8;32])->anyhow::Result<()> {
        anyhow::ensure!(self.offer.is_some(),"No automation offer");
        self.prepared=Some(Prepared {before,launch});
        self.accepted=None;
        self.review=None;
        self.votes.clear();
        Ok(())
    }
    fn accept(&mut self,host:bool,offer:Offer,scope:SessionScope,launch:[u8;32])->anyhow::Result<()> {
        if host {
            let prepared=self.prepared.ok_or_else(||anyhow::anyhow!("Press Start once to publish final settings, then accept"))?;
            anyhow::ensure!(self.offer==Some(offer) && prepared.launch==launch
                && prepared.before.epoch==scope.epoch && prepared.before.revision<scope.revision,
                "Final LAN settings/offer changed or are not yet published; prepare again");
        }
        anyhow::ensure!(self.review==Some(Review {scope,offer}),"No matching final host automation review");
        self.accepted=Some(Accepted {offer,scope,launch});
        Ok(())
    }
    fn checked(&self,scope:SessionScope,launch:[u8;32])->anyhow::Result<Option<Offer>> {
        let Some(accepted)=self.accepted else {
            anyhow::ensure!(self.offer.is_none(),"LAN automation offered but not explicitly accepted");
            return Ok(None);
        };
        anyhow::ensure!(accepted.scope==scope && accepted.launch==launch,
            "LAN automation consent expired: room revision or launch changed; accept final settings again or /ai off");
        if let Some(offer)=self.offer {
            anyhow::ensure!(offer==accepted.offer,"LAN automation offer changed");
        }
        Ok(Some(accepted.offer))
    }
}

impl super::LanService {
    pub fn automation_offered(&self)->bool { self.automation_consent.offer.is_some() }
    pub fn automation_prepared(&self)->bool { self.automation_consent.prepared.is_some() }

    /// The room changed after the first Start: that review can no longer be
    /// accepted by everyone. Drop it, keeping the offer, so this Start
    /// publishes a new one.
    pub fn drop_stale_automation_review(&mut self,session:&MatchSession) {
        let scope=self.setup_scope();
        let current=fingerprint(session).ok();
        let consent=&mut self.automation_consent;
        let Some(prepared)=consent.prepared else {return;};
        if current==Some(prepared.launch) && consent.review.is_none_or(|review|scope==Some(review.scope)) {return;}
        consent.prepared=None;
        consent.review=None;
        consent.accepted=None;
        consent.votes.clear();
    }

    /// Called after the host has resolved ordinary assignments, before the
    /// final Options/roster publication. First Start does not send GO.
    pub fn prepare_automation_review(&mut self,session:&MatchSession)->anyhow::Result<()> {
        let offer=self.automation_consent.offer.ok_or_else(||anyhow::anyhow!("No automation offer"))?;
        valid_room(session,offer)?;
        let scope=self.setup_scope().ok_or_else(||anyhow::anyhow!("No room scope"))?;
        self.automation_consent.prepare(scope,fingerprint(session)?)
    }

    /// Second Start is permitted only on the exact reviewed revision.
    pub fn confirm_automation_review(&self,session:&MatchSession)->anyhow::Result<()> {
        anyhow::ensure!(self.queued_setup_count()==0,"Final room publication still pending");
        self.validate_automation_start(session)
    }

    /// Readiness and consent remain live while a reviewed GO is waiting for
    /// transport. Outstanding publications alone do not invalidate votes.
    pub fn validate_automation_start(&self, session: &MatchSession) -> anyhow::Result<()> {
        let launch = session.network_setup().ok_or_else(|| anyhow::anyhow!("No admitted room"))?;
        anyhow::ensure!(
            (0..launch.humans.len()).all(|index| session.network_player_ready(index)),
            "Waiting for every player to be ready"
        );
        anyhow::ensure!(
            (0..launch.humans.len()).all(|index| index == launch.local_player_index
                || session.network_map_status(index).unwrap_or(0) != 0),
            "A peer lost its verified map"
        );
        self.validate_automation_votes(session)
    }

    fn validate_automation_votes(&self,session:&MatchSession)->anyhow::Result<()> {
        let scope=self.setup_scope().ok_or_else(||anyhow::anyhow!("No room scope"))?;
        let offer=self.automation_consent.checked(scope,fingerprint(session)?)?
            .ok_or_else(||anyhow::anyhow!("No explicit host acceptance"))?;
        valid_room(session,offer)?;
        anyhow::ensure!(self.automation_consent.review==Some(Review {scope,offer}),"Final automation offer not published");
        for (endpoint,peer) in self.automation_recipients(session)? {
            anyhow::ensure!(self.automation_consent.votes.get(&endpoint)
                .is_some_and(|vote|vote.peer==peer && vote.yes),"Not every admitted player explicitly accepted the final automation offer");
        }
        Ok(())
    }

    fn automation_recipients(&self,session:&MatchSession)->anyhow::Result<Vec<(SocketAddrV4,PeerAdmission)>> {
        let launch=session.network_setup().ok_or_else(||anyhow::anyhow!("No admitted room"))?;
        (0..launch.humans.len()).filter(|&i|i!=launch.local_player_index).map(|i| {
            let endpoint=session.network_endpoint(i).ok_or_else(||anyhow::anyhow!("Automation recipient has no admitted endpoint"))?;
            let peer=self.peer_admissions.get(&endpoint).ok_or_else(||anyhow::anyhow!("Automation recipient has no admission proof"))?;
            anyhow::ensure!(peer.identity.join_nonce!=[0;16] && peer.identity.admission_nonce!=[0;16],"Invalid automation admission proof");
            Ok((endpoint,peer.identity))
        }).collect()
    }

    /// Publish only after ordinary final Options/roster finished, without
    /// changing the room revision independently of that owner.
    pub fn publish_automation_review(&mut self,session:&MatchSession)->anyhow::Result<bool> {
        if !session.host() || self.automation_consent.review.is_some() || self.queued_setup_count()!=0
            || self.deferred_setup.iter().any(|request|matches!(request,
                super::NetworkSetupRequest::PublishOptions|super::NetworkSetupRequest::PublishRoster)) {
            return Ok(false);
        }
        let (Some(offer),Some(prepared),Some(scope))=(self.automation_consent.offer,self.automation_consent.prepared,self.setup_scope()) else {return Ok(false);};
        if prepared.before.epoch!=scope.epoch || prepared.before.revision>=scope.revision
            || prepared.launch!=fingerprint(session)? {return Ok(false);}
        valid_room(session,offer)?;
        let packets=self.automation_recipients(session)?.into_iter().map(|(endpoint,peer)|
            (Wire {scope,offer,peer,kind:Kind::Review,serial:0}.encode(),super::direct(endpoint))).collect::<Vec<_>>();
        if !self.queue_setup(packets.into_iter())? {return Ok(false);}
        self.automation_consent.review=Some(Review {scope,offer});
        log::info!(target:"copilot","I5 final review published revision={} row={} sha256={}",scope.revision,offer.row,hex(offer.digest));
        Ok(true)
    }

    /// This is the only received decision path. Endpoint and admission
    /// correlation are checked independently of packet fields. LAN admission
    /// is not a cryptographic transport against an on-path attacker.
    pub fn receive_automation_control(&mut self,session:&MatchSession,source:SocketAddrV4,
        bytes:&[u8],delivery:crate::net::reliable::Delivery)->anyhow::Result<bool> {
        anyhow::ensure!(delivery==crate::net::reliable::Delivery::Reliable,"Automation control must use reliable global delivery");
        let wire=Wire::decode(bytes)?;
        if self.setup_scope()!=Some(wire.scope) {return Ok(false);}
        let review=Review {scope:wire.scope,offer:wire.offer};
        if session.host() {
            anyhow::ensure!(matches!(wire.kind,Kind::Yes|Kind::No),"Guest cannot publish automation policy");
            anyhow::ensure!(self.automation_recipients(session)?.contains(&(source,wire.peer)),
                "Automation decision not from admitted participant");
            if self.automation_consent.review!=Some(review) {return Ok(false);}
            let votes=&mut self.automation_consent.votes;
            if votes.get(&source).is_some_and(|old|old.peer==wire.peer && old.serial>=wire.serial) {return Ok(false);}
            votes.insert(source,Vote {peer:wire.peer,serial:wire.serial,yes:wire.kind==Kind::Yes});
            log::info!(target:"copilot","I5 explicit vote revision={} serial={} accepted={}",wire.scope.revision,wire.serial,wire.kind==Kind::Yes);
        } else {
            anyhow::ensure!(matches!(wire.kind,Kind::Review|Kind::Cancel)
                && self.admitted_host.as_ref().is_some_and(|(_,endpoint)|*endpoint==source)
                && self.join_nonce==Some(wire.peer.join_nonce) && self.admission_nonce==Some(wire.peer.admission_nonce),
                "Automation offer not from admitted host");
            if self.automation_consent.canceled==Some(review) {return Ok(false);}
            if let Some(previous)=self.automation_consent.review {
                if previous.scope==wire.scope && previous!=review {anyhow::bail!("Conflicting automation review");}
            }
            if wire.kind==Kind::Cancel {
                self.automation_consent.review=None;
                self.automation_consent.accepted=None;
                self.automation_consent.canceled=Some(review);
            } else if self.automation_consent.review!=Some(review) {
                valid_room(session,wire.offer)?;
                self.automation_consent.review=Some(review);
                self.automation_consent.accepted=None;
                self.automation_consent.decision_serial=0;
            } else {return Ok(false);}
        }
        Ok(true)
    }

    fn send_decision(&mut self,review:Review,yes:bool)->anyhow::Result<()> {
        let endpoint=self.admitted_host.as_ref().map(|(_,endpoint)|*endpoint).ok_or_else(||anyhow::anyhow!("No admitted host"))?;
        let peer=PeerAdmission {join_nonce:self.join_nonce.ok_or_else(||anyhow::anyhow!("No join nonce"))?,
            admission_nonce:self.admission_nonce.ok_or_else(||anyhow::anyhow!("No admission nonce"))?};
        let serial=self.automation_consent.decision_serial.checked_add(1).ok_or_else(||anyhow::anyhow!("Decision counter exhausted"))?;
        let wire=Wire {scope:review.scope,offer:review.offer,peer,kind:if yes {Kind::Yes}else{Kind::No},serial};
        anyhow::ensure!(self.queue_setup([(wire.encode(),super::direct(endpoint))].into_iter())?,"Automation decision queue full");
        self.automation_consent.decision_serial=serial;
        Ok(())
    }

    /// Local-only selection; a host can only offer its own actual selected
    /// module. Remote messages never carry or open paths.
    pub fn select_automation_guest(&mut self,session:&MatchSession,path:&Path)->anyhow::Result<String> {
        anyhow::ensure!(session.host(),"Only the host selects the local authority Guest");
        anyhow::ensure!(self.automation_consent.offer.is_none(),"Clear current offer before selecting another Guest");
        let selected=read_guest(path)?;
        let row=session.network_setup().and_then(|launch|launch.local_player().raw_slot_index)
            .ok_or_else(||anyhow::anyhow!("No local authority row"))?;
        let offer=Offer {row,digest:selected.digest};
        valid_room(session,offer)?;
        let label=format!("{} — SHA-256 {}",selected.name,hex(selected.digest));
        self.automation_consent.selected=Some(selected);
        self.automation_consent.offer(offer);
        Ok(label)
    }

    pub fn accept_automation_review(&mut self,session:&MatchSession)->anyhow::Result<()> {
        let review=self.automation_consent.review.ok_or_else(||anyhow::anyhow!("No final automation review"))?;
        anyhow::ensure!(self.setup_scope()==Some(review.scope),"Automation review expired");
        valid_room(session,review.offer)?;
        anyhow::ensure!(self.queued_setup_count()==0,"Room publication still pending");
        let launch=fingerprint(session)?;
        self.automation_consent.accept(session.host(),review.offer,review.scope,launch)?;
        if !session.host() {
            if let Err(error)=self.send_decision(review,true) {
                self.automation_consent.accepted=None;
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn clear_automation_review(&mut self,session:&MatchSession)->anyhow::Result<()> {
        if let Some(review)=self.automation_consent.review {
            if self.setup_scope()==Some(review.scope) {
                if session.host() {
                    let packets=self.automation_recipients(session)?.into_iter().map(|(endpoint,peer)|
                        (Wire {scope:review.scope,offer:review.offer,peer,kind:Kind::Cancel,serial:0}.encode(),super::direct(endpoint))).collect::<Vec<_>>();
                    anyhow::ensure!(self.queue_setup(packets.into_iter())?,"Automation cancellation queue full");
                } else { self.send_decision(review,false)?; }
            }
        }
        if session.host() {
            self.automation_consent=Default::default();
        } else {
            // Preserve serial and received offer, so re-acceptance has a
            // strictly newer counter. A withdrawn player has no grant.
            self.automation_consent.accepted=None;
        }
        Ok(())
    }

    pub fn invalidate_guest_automation_scope(&mut self,scope:SessionScope) {
        if self.automation_consent.review.is_some_and(|review|review.scope!=scope)
            || self.automation_consent.accepted.is_some_and(|accepted|accepted.scope!=scope) {
            self.automation_consent.review=None;
            self.automation_consent.accepted=None;
            self.automation_consent.decision_serial=0;
        }
        if self.automation_consent.canceled.is_some_and(|review|review.scope!=scope) {
            self.automation_consent.canceled=None;
        }
    }

    pub fn automation_review_text(&self,session:&MatchSession)->String {
        let consent=&self.automation_consent;
        let offer=consent.offer.or_else(||consent.review.map(|r|r.offer));
        let Some(offer)=offer else {return crate::i18n::tr("VERA:LanAiOffDetail");};
        let mut lines=vec![crate::i18n::tr("VERA:LanAiScope"),format!("ROW {}  SHA-256 {}",offer.row,hex(offer.digest))];
        if let Some(selected)=&consent.selected {lines.push(selected.name.clone());}
        let fresh=consent.review.is_some_and(|r|self.setup_scope()==Some(r.scope))
            && (!session.host() || consent.prepared.is_some_and(|p|fingerprint(session).ok()==Some(p.launch)));
        if !fresh {lines.push(crate::i18n::tr("VERA:LanAiReviewPending"));}
        if let Some(launch)=session.network_setup() {
            for (i,human) in launch.humans.iter().enumerate() {
                if !session.host() && i!=launch.local_player_index {continue;}
                let yes=if i==launch.local_player_index {
                    fresh && consent.accepted.is_some_and(|a|self.setup_scope()==Some(a.scope)
                        && fingerprint(session).ok()==Some(a.launch))
                } else {
                    fresh && session.network_endpoint(i).and_then(|endpoint|{
                        let vote=consent.votes.get(&endpoint)?;
                        let peer=self.peer_admissions.get(&endpoint)?;
                        Some(vote.yes && vote.peer==peer.identity)
                    })==Some(true)
                };
                lines.push(format!("{}: {}",human.name,crate::i18n::tr(if yes {"VERA:LanAiAccepted"} else {"VERA:LanAiWaiting"})));
            }
        }
        lines.join("\n")
    }

    pub(super) fn take_automation_launch(&mut self,session:&MatchSession,rows:&[(u8,i8)])
        ->anyhow::Result<(Option<AutomationPolicy>,Option<Vec<u8>>)> {
        if session.host() && self.automation_consent.offer.is_some() {
            self.validate_automation_votes(session)?;
            let selected=self.automation_consent.selected.as_ref().ok_or_else(||anyhow::anyhow!("No reviewed local Guest"))?;
            anyhow::ensure!(self.automation_consent.offer.is_some_and(|o|o.digest==selected.digest),
                "Reviewed Guest identity changed");
        }
        // Copy exact immutable reviewed bytes before consuming the consent.
        let bytes=self.automation_consent.selected.as_ref().map(|guest|guest.bytes.clone());
        let policy=self.take_automation_policy(session,rows)?;
        Ok((policy,bytes))
    }

    /// These commands may contain a local filename. Only return a local notice.
    pub fn automation_command(&mut self,session:&MatchSession,text:&str)->anyhow::Result<String> {
        anyhow::ensure!(cfg!(any(target_os="windows",target_os="linux",target_os="macos")),
            "LAN automation review requires a desktop client");
        let parts:Vec<_>=text.split_whitespace().collect();
        match parts.as_slice() {
            ["/ai"] | ["/ai","status"] => Ok(self.automation_review_text(session)),
            ["/ai","off"] => { self.clear_automation_review(session)?; Ok(crate::i18n::tr("VERA:LanAiOffDetail")) },
            ["/ai","file",..] => {
                let path = text.trim_start_matches(char::is_whitespace)
                    .strip_prefix("/ai").unwrap_or_default().trim_start()
                    .strip_prefix("file").unwrap_or_default().trim().trim_matches('"');
                anyhow::ensure!(!path.is_empty(),"Choose a local Wasm file");
                let label=self.select_automation_guest(session,Path::new(path))?;
                Ok(format!("{}\n{label}",crate::i18n::tr("VERA:LanAiReviewPending")))
            }
            ["/ai","yes",row,sha] => {
                let offer=parse_offer(row,sha)?;
                anyhow::ensure!(self.automation_consent.review.is_some_and(|r|r.offer==offer),"No matching final host offer");
                self.accept_automation_review(session)?;
                Ok(self.automation_review_text(session))
            }
            _=>anyhow::bail!("Use AI file/review/accept/off controls or /ai file PATH"),
        }
    }

    /// Consumed exactly once before gameplay takes the socket. Even if
    /// certification fails or the game is replaced, no automatic re-enable.
    pub(super) fn take_automation_policy(&mut self,session:&MatchSession,rows:&[(u8,i8)])
        ->anyhow::Result<Option<AutomationPolicy>> {
        if session.host() && self.automation_consent.offer.is_some() {
            self.validate_automation_votes(session)?;
        }
        let consent=std::mem::take(&mut self.automation_consent);
        if consent.offer.is_none() && consent.accepted.is_none() { return Ok(None); }
        let scope=self.setup_scope().ok_or_else(||anyhow::anyhow!("No final room scope"))?;
        let Some(offer)=consent.checked(scope,fingerprint(session)?)? else { return Ok(None); };
        valid_room(session,offer)?;
        let sender=rows.iter().find_map(|&(row,sender)|(row==offer.row).then_some(sender))
            .ok_or_else(||anyhow::anyhow!("Automation authority row absent from final roster"))?;
        Ok(Some(AutomationPolicy { room_nonce:scope.epoch,room_revision:scope.revision,
            authority_row:offer.row,sender,guest_sha256:offer.digest }))
    }
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;
    use crate::net::reliable::Delivery;
    #[test]
    fn lobby_automation_real_service_consumes_frozen_launch_once() {
        use std::net::{Ipv4Addr,SocketAddrV4};
        let remote=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30123);
        let mut host=super::super::tests::service();
        let mut session=super::super::tests::session(true,remote);
        session.set_network_player_ready(0, true).unwrap();
        session.set_network_player_ready(1, true).unwrap();
        session.set_network_map_status(1, 1).unwrap();
        let row=session.network_setup().unwrap().local_player().raw_slot_index.unwrap();
        let offer=Offer {row,digest:[0xab;32]};
        let peer=PeerAdmission {join_nonce:[11;16],admission_nonce:[12;16]};
        host.replace_peer_admissions([(remote,"Guest".into(),peer)]);
        session.set_network_start_seed(77).unwrap();
        session.prepare_network_timing(2,||0).unwrap();
        host.automation_consent.offer(offer);
        assert!(host.accept_automation_review(&session).is_err());
        host.prepare_automation_review(&session).unwrap();
        let scope=host.setup_scope().unwrap();
        let final_scope=SessionScope {revision:scope.revision+1,..scope};
        host.setup_scope=Some(final_scope);
        // Transport-specific test below checks actual queue path. Here
        // the final publication is recorded after its ordinary ACK drain.
        host.automation_consent.review=Some(Review {scope:final_scope,offer});
        host.accept_automation_review(&session).unwrap();
        assert!(host.confirm_automation_review(&session).is_err());
        let yes=Wire {scope:final_scope,offer,peer,kind:Kind::Yes,serial:1};
        assert!(host.receive_automation_control(&session,remote,&yes.encode(),Delivery::Reliable).unwrap());
        host.confirm_automation_review(&session).unwrap();
        let _startup=session.freeze_network_start(77,None).unwrap();
        let policy=host.take_automation_policy(&session,&[(row,0)]).unwrap().unwrap();
        assert_eq!((policy.authority_row,policy.sender,policy.room_revision),(row,0,final_scope.revision));
        assert_eq!(policy.guest_sha256,[0xab;32]);
        assert!(host.take_automation_policy(&session,&[(row,0)]).unwrap().is_none());
        eprintln!("I4 lobby: explicit final-revision acceptance consumed once through frozen launch");
    }
    #[test]
    fn lobby_automation_option_changed_after_start_needs_a_new_review() {
        use std::net::{Ipv4Addr,SocketAddrV4};
        let mut host=super::super::tests::service();
        let mut session=super::super::tests::session(true,SocketAddrV4::new(Ipv4Addr::LOCALHOST,30123));
        let row=session.network_setup().unwrap().local_player().raw_slot_index.unwrap();
        host.automation_consent.offer(Offer {row,digest:[1;32]});
        host.prepare_automation_review(&session).unwrap();
        host.drop_stale_automation_review(&session);
        assert!(host.automation_prepared());
        let mut options=session.network_setup().unwrap().options.clone();
        options.crates=!options.crates;
        session.set_network_options(options).unwrap();
        host.drop_stale_automation_review(&session);
        assert!(!host.automation_prepared() && host.automation_offered());
    }
    #[test]
    fn lobby_automation_consent_is_explicit_revision_bound_and_one_shot() {
        let offer=parse_offer("1",&"ab".repeat(32)).unwrap();
        let scope=SessionScope {epoch:[8;16],revision:9};
        let final_scope=SessionScope {revision:10,..scope};
        let mut host=Consent::default();
        let mut guest=Consent::default();
        assert_eq!(host.checked(scope,[1;32]).unwrap(),None);
        host.offer(offer);
        assert!(host.checked(scope,[1;32]).is_err());
        assert!(host.accept(true,offer,scope,[1;32]).is_err());
        host.prepare(scope,[1;32]).unwrap();
        assert!(host.accept(true,offer,scope,[1;32]).is_err());
        assert!(host.accept(true,offer,final_scope,[2;32]).is_err());
        host.review=Some(Review {scope:final_scope,offer});
        host.accept(true,offer,final_scope,[1;32]).unwrap();
        assert!(guest.accept(false,offer,final_scope,[3;32]).is_err());
        guest.review=host.review;
        guest.accept(false,offer,final_scope,[3;32]).unwrap();
        assert_eq!(host.checked(final_scope,[1;32]).unwrap(),Some(offer));
        assert_eq!(guest.checked(final_scope,[3;32]).unwrap(),Some(offer));
        assert!(guest.checked(SessionScope {revision:11,..scope},[3;32]).is_err());
        assert!(guest.checked(final_scope,[4;32]).is_err());
        assert!(guest.checked(SessionScope {epoch:[9;16],..final_scope},[3;32]).is_err());
        let consumed=std::mem::take(&mut guest);
        assert_eq!(consumed.checked(final_scope,[3;32]).unwrap(),Some(offer));
        assert_eq!(guest.checked(final_scope,[3;32]).unwrap(),None);
        assert!(parse_offer("1",&"00".repeat(32)).is_err());
        assert!(parse_offer("32",&"ab".repeat(32)).is_err());
        assert!(parse_offer("1","ab").is_err());
    }
    #[test]
    fn lobby_automation_wire_rejects_forged_stale_and_reordered_decisions() {
        use std::net::{Ipv4Addr,SocketAddrV4};
        let remote=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30123);
        let wrong=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30124);
        let mut host=super::super::tests::service();
        let mut session=super::super::tests::session(true,remote);
        session.set_network_player_ready(0, true).unwrap();
        session.set_network_player_ready(1, true).unwrap();
        session.set_network_map_status(1, 1).unwrap();
        session.set_network_start_seed(77).unwrap();
        let scope=host.setup_scope().unwrap();
        let offer=Offer {row:session.network_setup().unwrap().local_player().raw_slot_index.unwrap(),digest:[1;32]};
        let peer=PeerAdmission {join_nonce:[2;16],admission_nonce:[3;16]};
        host.replace_peer_admissions([(remote,"Guest".into(),peer)]);
        host.automation_consent.offer(offer);
        host.automation_consent.prepared=Some(Prepared {before:SessionScope {revision:scope.revision-1,..scope},launch:fingerprint(&session).unwrap()});
        host.automation_consent.review=Some(Review {scope,offer});
        host.accept_automation_review(&session).unwrap();
        let yes=Wire {scope,offer,peer,kind:Kind::Yes,serial:1};
        assert_eq!(Wire::decode(&yes.encode()).unwrap(),yes);
        assert!(Wire::decode(&yes.encode()[..WIRE_LEN-1]).is_err());
        assert!(host.receive_automation_control(&session,wrong,&yes.encode(),Delivery::Reliable).is_err());
        assert!(host.receive_automation_control(&session,remote,&yes.encode(),Delivery::Unreliable).is_err());
        let forged=Wire {peer:PeerAdmission {admission_nonce:[9;16],..peer},..yes};
        assert!(host.receive_automation_control(&session,remote,&forged.encode(),Delivery::Reliable).is_err());
        let stale=Wire {scope:SessionScope {revision:scope.revision-1,..scope},..yes};
        assert!(!host.receive_automation_control(&session,remote,&stale.encode(),Delivery::Reliable).unwrap());
        assert!(host.confirm_automation_review(&session).is_err());
        assert!(host.receive_automation_control(&session,remote,&yes.encode(),Delivery::Reliable).unwrap());
        assert!(host.confirm_automation_review(&session).is_ok());
        let no=Wire {kind:Kind::No,serial:2,..yes};
        assert!(host.receive_automation_control(&session,remote,&no.encode(),Delivery::Reliable).unwrap());
        assert!(!host.receive_automation_control(&session,remote,&yes.encode(),Delivery::Reliable).unwrap());
        assert!(host.confirm_automation_review(&session).is_err());
        let yes2=Wire {serial:3,..yes};
        host.receive_automation_control(&session,remote,&yes2.encode(),Delivery::Reliable).unwrap();
        assert!(host.confirm_automation_review(&session).is_ok());
        host.replace_peer_admissions([(remote,"Guest".into(),PeerAdmission {admission_nonce:[4;16],..peer})]);
        assert!(host.confirm_automation_review(&session).is_err());
        eprintln!("I5 GO gate: forged/stale/reordered/refused/re-admitted decisions blocked");
    }
    #[test]
    fn lobby_automation_guest_accept_requires_received_host_review() {
        use std::net::{Ipv4Addr,SocketAddrV4};
        let remote=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30123);
        let wrong=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30124);
        let mut guest=super::super::tests::service();
        let session=super::super::tests::session(false,remote);
        let scope=guest.setup_scope().unwrap();
        let offer=Offer {row:0,digest:[1;32]};
        let peer=PeerAdmission {join_nonce:[2;16],admission_nonce:[3;16]};
        guest.admitted_host=Some(("Host".into(),remote));
        guest.join_nonce=Some(peer.join_nonce);guest.admission_nonce=Some(peer.admission_nonce);
        let review=Wire {scope,offer,peer,kind:Kind::Review,serial:0};
        assert!(guest.accept_automation_review(&session).is_err());
        assert!(guest.receive_automation_control(&session,wrong,&review.encode(),Delivery::Reliable).is_err());
        assert!(guest.receive_automation_control(&session,remote,&review.encode(),Delivery::Reliable).unwrap());
        assert!(guest.automation_consent.accepted.is_none(),"receipt is not consent");
        assert!(guest.accept_automation_review(&session).is_ok());
        let accepted=guest.automation_consent.accepted.unwrap();
        assert_eq!(accepted.offer,offer);
        assert!(!guest.receive_automation_control(&session,remote,&review.encode(),Delivery::Reliable).unwrap());
        let cancel=Wire {kind:Kind::Cancel,..review};
        assert!(guest.receive_automation_control(&session,remote,&cancel.encode(),Delivery::Reliable).unwrap());
        assert!(guest.automation_consent.accepted.is_none());
        assert!(!guest.receive_automation_control(&session,remote,&review.encode(),Delivery::Reliable).unwrap());
    }
    #[test]
    fn lobby_automation_selected_guest_keeps_reviewed_bytes() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("guest.wasm");
        let bytes=b"\0asm\x01\0\0\0";
        std::fs::write(&path,bytes).unwrap();
        let selected=read_guest(&path).unwrap();
        std::fs::write(&path,b"changed").unwrap();
        assert_eq!(selected.bytes,bytes);
        assert_eq!(selected.digest,crate::util::sha256::sha256_bytes(bytes));
        assert!(read_guest(&path).is_err());
        assert!(read_guest(dir.path()).is_err());
    }
    #[test]
    fn lobby_automation_real_udp_review_vote_and_withdrawal() {
        use std::time::{Duration,Instant};
        let mut host=super::super::tests::service();
        let mut guest=super::super::tests::service();
        let host_addr=host.transport.as_ref().unwrap().primary_addr().unwrap();
        let guest_addr=guest.transport.as_ref().unwrap().primary_addr().unwrap();
        let mut host_session=super::super::tests::session(true,guest_addr);
        host_session.set_network_player_ready(0, true).unwrap();
        host_session.set_network_player_ready(1, true).unwrap();
        host_session.set_network_map_status(1, 1).unwrap();
        let mut guest_session=super::super::tests::session(false,host_addr);
        host_session.set_network_start_seed(77).unwrap();
        guest_session.set_network_start_seed(77).unwrap();
        let peer=PeerAdmission {join_nonce:[21;16],admission_nonce:[22;16]};
        host.replace_peer_admissions([(guest_addr,"Guest".into(),peer)]);
        guest.admitted_host=Some(("Host".into(),host_addr));
        guest.join_nonce=Some(peer.join_nonce);guest.admission_nonce=Some(peer.admission_nonce);
        let dir=tempfile::tempdir().unwrap();
        let file=dir.path().join("guest.wasm");
        std::fs::write(&file,b"\0asm\x01\0\0\0").unwrap();
        host.select_automation_guest(&host_session,&file).unwrap();
        host.prepare_automation_review(&host_session).unwrap();
        let scope=host.setup_scope().unwrap();
        let scope=SessionScope {revision:scope.revision+1,..scope};
        host.setup_scope=Some(scope);guest.setup_scope=Some(scope);
        assert!(host.publish_automation_review(&host_session).unwrap());
        let mut now=0u32;
        fn pump(a:&mut super::super::LanService,b:&mut super::super::LanService,
            sa:&MatchSession,sb:&MatchSession,now:&mut u32) {
            *now=now.wrapping_add(1);
            a.flush_setup();b.flush_setup();
            a.transport.as_mut().unwrap().service(*now);
            b.transport.as_mut().unwrap().service(*now);
            while let Some(msg)=a.pop_global_received() {
                if is_control(&msg.payload) {a.receive_automation_control(sa,msg.source,&msg.payload,msg.delivery).unwrap();}
            }
            while let Some(msg)=b.pop_global_received() {
                if is_control(&msg.payload) {b.receive_automation_control(sb,msg.source,&msg.payload,msg.delivery).unwrap();}
            }
        }
        let deadline=Instant::now()+Duration::from_secs(5);
        while guest.automation_consent.review.is_none() || host.queued_setup_count()!=0 {
            assert!(Instant::now()<deadline,"review delivery stalled");
            pump(&mut host,&mut guest,&host_session,&guest_session,&mut now);
            std::thread::yield_now();
        }
        assert!(guest.automation_consent.accepted.is_none());
        host.accept_automation_review(&host_session).unwrap();
        assert!(host.confirm_automation_review(&host_session).is_err());
        guest.accept_automation_review(&guest_session).unwrap();
        let deadline=Instant::now()+Duration::from_secs(5);
        while host.confirm_automation_review(&host_session).is_err() || guest.queued_setup_count()!=0 {
            assert!(Instant::now()<deadline,"vote delivery stalled");
            pump(&mut host,&mut guest,&host_session,&guest_session,&mut now);
            std::thread::yield_now();
        }
        // With the AI vote still in place a normal Ready withdrawal
        // blocks both the host's second Start and the final GO send.
        host_session.set_network_player_ready(1, false).unwrap();
        assert!(host.validate_automation_votes(&host_session).is_ok());
        assert!(host.confirm_automation_review(&host_session).is_err());
        host_session.set_network_player_ready(1, true).unwrap();
        host.confirm_automation_review(&host_session).unwrap();
        host_session.set_network_map_status(1, 0).unwrap();
        assert!(host.confirm_automation_review(&host_session).is_err());
        host_session.set_network_map_status(1, 1).unwrap();
        host.confirm_automation_review(&host_session).unwrap();
        guest.clear_automation_review(&guest_session).unwrap();
        let deadline=Instant::now()+Duration::from_secs(5);
        while host.confirm_automation_review(&host_session).is_ok() || guest.queued_setup_count()!=0 {
            assert!(Instant::now()<deadline,"withdrawal delivery stalled");
            pump(&mut host,&mut guest,&host_session,&guest_session,&mut now);
            std::thread::yield_now();
        }
        assert!(guest.automation_consent.accepted.is_none());
        assert!(host.confirm_automation_review(&host_session).is_err());
        guest.invalidate_guest_automation_scope(SessionScope {revision:scope.revision+1,..scope});
        assert!(guest.automation_consent.review.is_none());
        eprintln!("I5 real UDP: host review, explicit guest vote, unanimous GO gate, withdrawal and revision retirement");
    }
}
