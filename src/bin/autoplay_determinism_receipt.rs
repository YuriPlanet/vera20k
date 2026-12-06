//! Opt-in same-binary equivalence evidence. No gameplay policy or replay
//! startup override; rolling command digest uses exact serialized envelopes
//! in admission order, including empty frames and native tick identity.
use std::io::{self, Write};
use vera20k_core::sim::command::CommandEnvelope;

pub(super) const INTERVAL: u64 = 600;
const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

pub(super) struct Receipt {
    digest: u64,
    frames: u64,
    commands: u64,
}

impl Write for Receipt {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for &byte in bytes {
            self.digest = (self.digest ^ u64::from(byte)).wrapping_mul(PRIME);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

impl Receipt {
    pub(super) fn new() -> Self {
        Self { digest: OFFSET, frames: 0, commands: 0 }
    }

    pub(super) fn record(&mut self, frame: u64, native_tick: u64,
        commands: &[CommandEnvelope]) -> Result<(), String> {
        if self.frames.checked_add(1) != Some(frame) {
            return Err("nonsequential determinism receipt frame".into());
        }
        // JSON tuple boundaries and newline delimiters preserve frame and
        // envelope ordering without a growing in-memory transcript.
        serde_json::to_writer(&mut *self, &(frame,native_tick,commands))
            .map_err(|e| format!("serialize admitted commands: {e}"))?;
        self.write_all(b"\n").map_err(|e| e.to_string())?;
        self.frames = frame;
        self.commands = self.commands.checked_add(commands.len() as u64)
            .ok_or("determinism command count overflow")?;
        Ok(())
    }

    pub(super) fn report(&self, state_hash: u64) {
        println!("autoplay-match: determinism_receipt frame={} commands={} command_hash={:016x} state_hash={:016x}",
            self.frames,self.commands,self.digest,state_hash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vera20k_core::sim::command::Command;
    use vera20k_core::sim::intern::InternedId;

    fn command(actor: u64) -> CommandEnvelope {
        CommandEnvelope::new(InternedId::from_index(1), 1,
            Command::Stop { entity_id: actor })
    }

    #[test]
    fn determinism_receipt_preserves_frame_and_command_order() {
        let mut a = Receipt::new();
        let mut b = Receipt::new();
        let mut c = Receipt::new();
        a.record(1,1,&[command(1),command(2)]).unwrap();
        b.record(1,1,&[command(1),command(2)]).unwrap();
        c.record(1,1,&[command(2),command(1)]).unwrap();
        assert_eq!(a.digest,b.digest);
        assert_ne!(a.digest,c.digest);
        assert_eq!(a.commands,2);
        let old = a.digest;
        a.record(2,2,&[]).unwrap();
        assert_ne!(old,a.digest);
        assert!(a.record(2,2,&[]).is_err());
    }
}
