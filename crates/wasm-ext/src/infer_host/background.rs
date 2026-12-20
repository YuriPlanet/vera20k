//! Disposable CPU results. Only the saved request determines the answer.
//! Each submission owns its reply channel, even after ticket reuse or load.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::time::Duration;

use super::{InferRequest, Package, evaluate};

type Reply = Mutex<mpsc::Receiver<Vec<u8>>>;

struct Job {
    package: Arc<Package>,
    input: Vec<u8>,
    out_len: usize,
    reply: mpsc::SyncSender<Vec<u8>>,
    live: Weak<Reply>,
}

// One running and two queued jobs per module. Completed replies also
// have a hard cap, independent of how many tiny requests are accepted.
const QUEUE: usize = 2;
const SLOTS: usize = 4;

#[derive(Debug, Default)]
pub(super) struct Background {
    sender: OnceLock<Option<mpsc::SyncSender<Job>>>,
    replies: BTreeMap<u32, Arc<Reply>>,
}

fn start() -> Option<mpsc::SyncSender<Job>> {
    let (tx, rx) = mpsc::sync_channel::<Job>(QUEUE);
    std::thread::Builder::new()
        .name("inference".into())
        .spawn(move || {
            for job in rx {
                if job.live.strong_count() != 0 {
                    let bytes = evaluate(&job.package, &job.input, job.out_len);
                    let _ = job.reply.try_send(bytes);
                }
            }
        })
        .ok()?;
    Some(tx)
}

impl Background {
    pub(super) fn submit(&mut self, request: &InferRequest, package: &Arc<Package>) {
        if self.replies.len() >= SLOTS {
            return;
        }
        let Some(tx) = self.sender.get_or_init(start) else {
            return;
        };
        let (reply, rx) = mpsc::sync_channel(1);
        let slot = Arc::new(Mutex::new(rx));
        let job = Job {
            package: package.clone(),
            input: request.input.clone(),
            out_len: request.rows as usize * package.model.output_row_bytes(),
            reply,
            live: Arc::downgrade(&slot),
        };
        if tx.try_send(job).is_ok() {
            self.replies.insert(request.ticket, slot);
        }
    }

    pub(super) fn take(&mut self, request: &InferRequest) -> Option<Vec<u8>> {
        let slot = self.replies.remove(&request.ticket)?;
        let rx = slot.lock().ok()?;
        if request.delay_minus_one == 0 {
            rx.try_recv().ok()
        } else {
            // At most two slow tickets. A timeout only selects the CPU
            // fallback and cannot postpone the result to a later frame.
            rx.recv_timeout(Duration::from_micros(100)).ok()
        }
    }

    pub(super) fn discard(&mut self, ticket: u32) {
        self.replies.remove(&ticket);
    }

    pub(super) fn clear(&mut self) {
        self.replies.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vera20k_int_infer::{Dtype, Model, Op, Value};

    fn fixture() -> (InferRequest, Arc<Package>) {
        let request = InferRequest {
            ticket: 1,
            model: 0,
            rows: 1,
            frame: 7,
            delay_minus_one: 59,
            input: vec![128, 7],
        };
        let model = Model::new(
            vec![Value::new(Dtype::I8, 2); 2],
            vec![Op::Relu { src: 0, dst: 1 }],
            vec![1],
        )
        .unwrap();
        (
            request,
            Arc::new(Package {
                model,
                names: vec![String::new()],
            }),
        )
    }

    #[test]
    fn worker_evaluates_the_submitted_snapshot() {
        let (mut request, package) = fixture();
        let mut bg = Background::default();
        bg.submit(&request, &package);
        request.input[1] = 9;
        let bytes = bg.replies[&1]
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(bytes, [0, 7]);
    }

    #[test]
    fn stale_results_cannot_reach_a_reused_ticket() {
        let (mut request, package) = fixture();
        let mut bg = Background::default();
        // A controlled worker lets the test choose the exact completion
        // order and fill the queue without depending on scheduling.
        let (tx, rx) = mpsc::sync_channel(1);
        assert!(bg.sender.set(Some(tx)).is_ok());
        bg.submit(&request, &package);
        let old = rx.recv().unwrap();
        bg.clear();
        request.input[1] = 9;
        bg.submit(&request, &package);
        assert!(old.reply.try_send(vec![0, 7]).is_err());
        let mut full = request.clone();
        full.ticket = 2;
        bg.submit(&full, &package);
        assert!(bg.take(&full).is_none());
        let current = rx.recv().unwrap();
        current.reply.try_send(vec![0, 9]).unwrap();
        assert_eq!(bg.take(&request), Some(vec![0, 9]));
        bg.submit(&request, &package);
        let late = rx.recv().unwrap();
        assert!(bg.take(&request).is_none());
        assert!(late.reply.try_send(vec![0, 9]).is_err());
        bg.submit(&request, &package);
        bg.discard(1);
        assert!(bg.replies.is_empty());
    }
}
