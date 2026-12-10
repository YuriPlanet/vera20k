//! Pure data owner for client messages (`ClientMessages`).

use std::collections::BTreeMap;

use vera20k_wasm_ext_abi::{MESSAGE_WINDOW, MESSAGES_PER_FRAME, MESSAGES_PER_WINDOW};

use super::ModuleSource;

/// Messages that may wait for one source; a message past it is dropped.
pub const MAX_PENDING: usize = 1024;

/// One accepted message.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PendingMessage {
    pub source: ModuleSource,
    /// The sending player's house reference.
    pub sender: i64,
    pub data: Vec<u8>,
}

/// The waiting messages and the rate counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ClientMessages {
    /// In arrival order (per source; sources interleave freely).
    pending: Vec<PendingMessage>,
    /// Per (house index, source): the frames of the messages accepted in
    /// the last [`MESSAGE_WINDOW`] frames, ascending.
    recent: BTreeMap<(u32, ModuleSource), Vec<u32>>,
}

impl ClientMessages {
    /// Queues an accepted message for its module's `on_message`.
    pub fn queue(&mut self, message: PendingMessage) {
        self.pending.push(message);
    }

    /// Puts back the messages a delivery took but did not reach, behind any
    /// queued since.
    pub fn requeue(&mut self, messages: impl IntoIterator<Item = PendingMessage>) {
        self.pending.extend(messages);
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.recent.is_empty()
    }

    /// Counts a message from `house` to `source` on `frame` if the rate
    /// allows it; false (nothing counted) if it does not.
    pub fn admit(&mut self, house: u32, source: ModuleSource, frame: u32) -> bool {
        let frames = self.recent.entry((house, source)).or_default();
        frames.retain(|&at| at <= frame && frame - at < MESSAGE_WINDOW);
        let this_frame = frames.iter().filter(|&&at| at == frame).count();
        if this_frame >= MESSAGES_PER_FRAME || frames.len() >= MESSAGES_PER_WINDOW {
            if frames.is_empty() {
                self.recent.remove(&(house, source));
            }
            return false;
        }
        frames.push(frame);
        true
    }

    /// Forgets counts older than the window, so an idle match keeps none.
    pub fn prune(&mut self, frame: u32) {
        self.recent.retain(|_, frames| {
            frames.retain(|&at| at <= frame && frame - at < MESSAGE_WINDOW);
            !frames.is_empty()
        });
    }

    pub fn waiting(&self, source: ModuleSource) -> usize {
        self.pending.iter().filter(|m| m.source == source).count()
    }

    /// Takes `source`'s waiting messages, in order.
    pub fn take(&mut self, source: ModuleSource) -> Vec<PendingMessage> {
        let (taken, kept) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|m| m.source == source);
        self.pending = kept;
        taken
    }

    /// Drops `source`'s waiting messages (its module stopped).
    pub(super) fn clear(&mut self, source: ModuleSource) {
        self.pending.retain(|m| m.source != source);
    }

    /// The checksum's bytes: each waiting message, then each rate count.
    pub(super) fn state_bytes(&self) -> impl Iterator<Item = u8> + '_ {
        let pending = self.pending.iter().flat_map(|m| {
            [m.source.tag() as u8]
                .into_iter()
                .chain(m.sender.to_le_bytes())
                .chain((m.data.len() as u32).to_le_bytes())
                .chain(m.data.iter().copied())
        });
        let recent = self.recent.iter().flat_map(|((house, source), frames)| {
            house
                .to_le_bytes()
                .into_iter()
                .chain([source.tag() as u8])
                .chain((frames.len() as u32).to_le_bytes())
                .chain(frames.iter().flat_map(|f| f.to_le_bytes()))
        });
        pending.chain([0xFF]).chain(recent)
    }
}
