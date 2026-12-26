//! R26 host-selected offline Bridge profile. The process cannot modify it.
//! Read augmentation is separate from command permissions. Resource/game
//! rule changes require a future recorded scenario-launch rule, not a pipe
//! operation. Unsupported effects fail closed rather than silently downgrade.
use crate::sim::world::Simulation;
use crate::sim::ext_modules::player_proxy::{PlayerAuthority,Policy};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BridgeProfile {
    hidden_positions: bool,
    stop: bool,
}
impl BridgeProfile {
    /// Explicit complete profile, or "standard". Unknown fields/values and
    /// duplicate fields are refused. Never read this from child requests.
    pub fn parse(text:&str)->Result<Self,String> {
        if text=="standard" {return Ok(Self::default());}
        let mut result=Self::default();
        let mut seen=0u8;
        for item in text.split(',') {
            let (key,value)=item.split_once('=').ok_or("invalid Bridge profile field")?;
            let bit=match key {
                "observation"=>{result.hidden_positions=match value {
                    "standard"=>false,"hidden_positions"=>true,_=>return Err("unsupported observation profile".into()),
                };1},
                "command"=>{result.stop=match value {
                    "move"=>false,"move_stop"=>true,_=>return Err("unsupported command profile".into()),
                };2},
                "resource"=>{
                    if value!="none" {return Err("resource cheat not implemented as recorded launch rule".into());}
                    4
                }
                _=>return Err("unknown Bridge profile field".into()),
            };
            if seen&bit!=0 {return Err("duplicate Bridge profile field".into());}
            seen|=bit;
        }
        if seen!=7 {return Err("specify observation, command and resource independently".into());}
        Ok(result)
    }
    pub fn hidden_positions(self)->bool {self.hidden_positions}
    pub fn stop(self)->bool {self.stop}
    pub fn check(self,sim:&Simulation)->Result<(),String> {
        if sim.session().execution_topology().is_lockstep() || sim.replay_presentation_enabled()
            || sim.session().replay_observer() || sim.session().outcome_request().is_some() {
            return Err("Bridge profiles require live offline skirmish".into());
        }
        PlayerAuthority::bind(sim,Policy::OfflineOnly).map_err(|e|format!("Bridge profile authority: {e:?}"))?;
        Ok(())
    }
    pub fn description(self)->&'static str {
        match (self.hidden_positions,self.stop) {
            (false,false)=>"Standard observation / Move / no resource changes",
            (true,false)=>"CHEAT hidden positions / Move / no resource changes",
            (false,true)=>"Standard observation / Move+Stop / no resource changes",
            (true,true)=>"CHEAT hidden positions / Move+Stop / no resource changes",
        }
    }
}
