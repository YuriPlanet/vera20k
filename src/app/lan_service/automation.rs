// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Local explicit LAN automation consent. Ordinary room chat from remote
//! participants is display-only, never parsed as a local acceptance.
use crate::net::lan_messages::SessionScope;
use crate::net::live_commands::automation::AutomationPolicy;
use crate::app::match_runtime::session::MatchSession;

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
        *self=Self {offer:Some(offer), ..Default::default()};
    }
    fn prepare(&mut self,before:SessionScope,launch:[u8;32])->anyhow::Result<()> {
        anyhow::ensure!(self.offer.is_some(),"No automation offer");
        self.prepared=Some(Prepared {before,launch});
        self.accepted=None;
        Ok(())
    }
    fn accept(&mut self,host:bool,offer:Offer,scope:SessionScope,launch:[u8;32])->anyhow::Result<()> {
        if host {
            let prepared=self.prepared.ok_or_else(||anyhow::anyhow!("Press Start once to publish final settings, then accept"))?;
            anyhow::ensure!(self.offer==Some(offer) && prepared.launch==launch
                && prepared.before.epoch==scope.epoch && prepared.before.revision<scope.revision,
                "Final LAN settings/offer changed or are not yet published; prepare again");
        }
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
        let scope=self.setup_scope().ok_or_else(||anyhow::anyhow!("No room scope"))?;
        let offer=self.automation_consent.checked(scope,fingerprint(session)?)?
            .ok_or_else(||anyhow::anyhow!("No explicit host acceptance"))?;
        valid_room(session,offer)?;
        anyhow::ensure!(self.queued_setup_count()==0,"Final room publication still pending");
        Ok(())
    }

    /// Local chat command, never a received chat message. No Auto-ready
    /// state is consulted. The returned line is displayed locally; the
    /// caller may broadcast the original typed text for human review.
    pub fn automation_command(&mut self,session:&MatchSession,text:&str)->anyhow::Result<(String,bool)> {
        anyhow::ensure!(cfg!(any(target_os="windows",target_os="linux",target_os="macos")),
            "LAN automation review requires a desktop client");
        let parts:Vec<_>=text.split_whitespace().collect();
        match parts.as_slice() {
            ["/ai"] | ["/ai","status"] => {
                let state=match (self.automation_consent.offer,self.automation_consent.accepted) {
                    (_,Some(a))=>{
                        let fresh=self.setup_scope()==Some(a.scope)
                            && fingerprint(session).ok()==Some(a.launch);
                        format!("{} row={} revision={}",if fresh {"ACCEPTED"} else {"EXPIRED"},a.offer.row,a.scope.revision)
                    }
                    (Some(o),None)=>format!("OFFERED row={} (not accepted)",o.row),
                    _=>"OFF".to_owned(),
                };
                Ok((format!("LAN Copilot {state}. Move only, own units; selected units excluded. Host: /ai offer ROW SHA256. Final review: /ai yes ROW SHA256. /ai off."),false))
            }
            ["/ai","off"]=>{
                self.automation_consent=Default::default();
                Ok(("LAN Copilot OFF (local consent cleared)".into(),true))
            }
            ["/ai","offer",row,sha]=>{
                anyhow::ensure!(session.host(),"Only the host offers automation");
                let offer=parse_offer(row,sha)?;
                valid_room(session,offer)?;
                self.automation_consent.offer(offer);
                Ok(("LAN Copilot offered: ordinary Move, owned units only. Start once to publish final settings; then every player explicitly accepts with /ai yes ROW SHA256.".into(),true))
            }
            ["/ai","yes",row,sha]=>{
                let offer=parse_offer(row,sha)?;
                valid_room(session,offer)?;
                anyhow::ensure!(self.queued_setup_count()==0,"Room publication still pending");
                let scope=self.setup_scope().ok_or_else(||anyhow::anyhow!("No room scope"))?;
                self.automation_consent.accept(session.host(),offer,scope,fingerprint(session)?)?;
                Ok((format!("LAN Copilot explicitly accepted row={} revision={}; Move only. Start still requires identical certification by every original peer.",offer.row,scope.revision),true))
            }
            _=>anyhow::bail!("Use /ai status, /ai offer ROW SHA256, /ai yes ROW SHA256, /ai off"),
        }
    }

    /// Consumed exactly once before gameplay takes the socket. Even if
    /// certification fails or the game is replaced, no automatic re-enable.
    pub(super) fn take_automation_policy(&mut self,session:&MatchSession,rows:&[(u8,i8)])
        ->anyhow::Result<Option<AutomationPolicy>> {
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
    #[test]
    fn lobby_automation_real_service_consumes_frozen_launch_once() {
        use std::net::{Ipv4Addr,SocketAddrV4};
        let remote=SocketAddrV4::new(Ipv4Addr::LOCALHOST,30123);
        let mut host=super::super::tests::service();
        let mut session=super::super::tests::session(true,remote);
        let row=session.network_setup().unwrap().humans[1].raw_slot_index.unwrap();
        let digest="ab".repeat(32);
        let offer=format!("/ai offer {row} {digest}");
        let yes=format!("/ai yes {row} {digest}");
        session.set_network_start_seed(77).unwrap();
        session.prepare_network_timing(2,||0).unwrap();
        assert!(host.automation_command(&session,"/ai status").unwrap().0.contains("OFF"));
        host.automation_command(&session,&offer).unwrap();
        assert!(host.automation_command(&session,&yes).is_err());
        host.prepare_automation_review(&session).unwrap();
        let scope=host.setup_scope().unwrap();
        host.setup_scope=Some(SessionScope {revision:scope.revision+1,..scope});
        host.automation_command(&session,&yes).unwrap();
        host.confirm_automation_review(&session).unwrap();
        let _startup=session.freeze_network_start(77,None).unwrap();
        let policy=host.take_automation_policy(&session,&[(row,1)]).unwrap().unwrap();
        assert_eq!((policy.authority_row,policy.sender,policy.room_revision),(row,1,scope.revision+1));
        assert_eq!(policy.guest_sha256,[0xab;32]);
        assert!(host.take_automation_policy(&session,&[(row,1)]).unwrap().is_none());
        eprintln!("I4 lobby: explicit final-revision acceptance consumed once through frozen launch");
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
        host.accept(true,offer,final_scope,[1;32]).unwrap();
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
}
