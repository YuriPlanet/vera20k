// SPDX-License-Identifier: GPL-3.0-only
//! Single-owner transport for a desktop spatial attachment. The GUI never
//! waits on HTTP, and one outstanding operation bounds both work and replies.
//! No retries of orders, and no automatic fall-back to a local simulation.

use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use super::spatial_connection::Connection;
use super::spatial_replica::{HoverRequest, Order, OrderAdmission, OrderReply, Rect, Replica};

pub enum Operation {
    View(Rect),
    Order(Order),
    Placement(HoverRequest),
}

struct Work {
    operation: Operation,
    trace: Option<serde_json::Value>,
    admission: Option<OrderAdmission>,
}

pub enum Completion {
    View(Arc<Replica>),
    Order(OrderReply),
    Placement { request: HoverRequest, preview: Option<crate::sim::production::BuildingPlacementPreview> },
    Failed { message: String, uncertain_order: bool },
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Busy,
    Closed,
    NoCurrentView,
}

/// Own one per attachment. Drop closes the sender; a currently running HTTP
/// operation may finish on its detached thread (bounded by Connection's
/// timeout); queued work is cancelled where possible. Closing is not a
/// proof that an in-flight order was not admitted. A new attachment must
/// not reuse a capability with an uncertain order outcome. No blocking join
/// is performed on the event loop.
pub struct SpatialIo {
    requests: Option<mpsc::SyncSender<Work>>,
    replies: mpsc::Receiver<Completion>,
    pending_order: Option<bool>,
    cancelled: Arc<AtomicBool>,
    current: bool,
    picture: Option<Arc<Replica>>,
}

impl SpatialIo {
    pub fn start(mut connection: Connection, wake: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        Self::spawn_work(move |work| {
            let result = match work.operation {
                Operation::View(rect) => connection.poll(rect)
                    .map(|picture| Completion::View(Arc::new(picture.clone()))),
                Operation::Order(order) => match work.admission {
                    Some(admission) => connection.issue_admitted(&order, work.trace, admission)
                        .map(Completion::Order),
                    None => connection.issue_with_trace(&order, work.trace)
                        .map(Completion::Order),
                },
                Operation::Placement(request) => {
                    let preview = connection.query_held_placement(&request).unwrap_or_else(|error| {
                        log::warn!("spatial held preview refused: {error}");
                        None
                    });
                    Ok(Completion::Placement { request, preview })
                }
            };
            result.unwrap_or_else(|message| Completion::Failed {
                message,
                uncertain_order: connection.order_uncertain(),
            })
        }, wake)
    }

    pub(super) fn spawn(
        mut execute: impl FnMut(Operation) -> Completion + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        Self::spawn_work(move |work| execute(work.operation), wake)
    }

    fn spawn_work(
        mut execute: impl FnMut(Work) -> Completion + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let (send, receive) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        thread::Builder::new().name("spatial-io".into()).spawn(move || {
            while let Ok(operation) = receive.recv() {
                if worker_cancelled.load(Ordering::Acquire) { break; }
                let result = execute(operation);
                let terminal = matches!(&result, Completion::Failed { uncertain_order: true, .. });
                if worker_cancelled.load(Ordering::Acquire) || reply.send(result).is_err() { break; }
                wake();
                if terminal { break; }
            }
        })?;
        Ok(Self { requests: Some(send), replies, pending_order: None, cancelled, current: false, picture: None })
    }

    /// Test-support constructor for another crate's input/selection tests.
    /// Production uses `start`, which owns a real `Connection` and never retries.
    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_for_test(
        execute: impl FnMut(Operation) -> Completion + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> { Self::spawn(execute, wake) }

    pub fn picture(&self) -> Option<&Arc<Replica>> { self.picture.as_ref() }
    pub fn is_busy(&self) -> bool { self.pending_order.is_some() }
    pub(super) fn has_current_view(&self) -> bool { self.current }
    pub fn is_closed(&self) -> bool { self.requests.is_none() }

    pub fn submit(&mut self, operation: Operation) -> Result<(), SubmitError> {
        self.submit_with_trace(operation, None)
    }

    pub(super) fn submit_with_trace(
        &mut self, operation: Operation, trace: Option<serde_json::Value>,
    ) -> Result<(), SubmitError> {
        self.submit_work(Work { operation, trace, admission: None })
    }

    /// Submit the desktop order path with an exact client admission identity.
    /// The public Operation variant stays unchanged for test/input callers.
    pub(super) fn submit_admitted_order(
        &mut self, order: Order, trace: Option<serde_json::Value>, admission: OrderAdmission,
    ) -> Result<(), SubmitError> {
        self.submit_work(Work { operation: Operation::Order(order), trace, admission: Some(admission) })
    }

    fn submit_work(&mut self, work: Work) -> Result<(), SubmitError> {
        let sender = self.requests.as_ref().ok_or(SubmitError::Closed)?;
        if self.is_busy() { return Err(SubmitError::Busy); }
        let order = matches!(&work.operation, Operation::Order(_));
        let hover = matches!(&work.operation, Operation::Placement(_));
        if (order || hover) && !self.current {
            return Err(SubmitError::NoCurrentView);
        }
        match sender.try_send(work) {
            Ok(()) => {
                self.pending_order = Some(order);
                // Require a new verified view after every order or poll. Old
                // pictures may remain visible but cannot authorize an order.
                if !hover { self.current = false; }
                Ok(())
            }
            Err(mpsc::TrySendError::Full(_)) => Err(SubmitError::Busy),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.close();
                Err(SubmitError::Closed)
            }
        }
    }

    /// Nonblocking GUI drain. An immutable, complete picture replaces the
    /// preceding one only after the connection validated the patch.
    pub fn take_completion(&mut self) -> Option<Completion> {
        if self.is_closed() { return None; }
        let completion = match self.replies.try_recv() {
            Ok(completion) => completion,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                let uncertain_order = self.pending_order == Some(true);
                self.close();
                return Some(Completion::Failed { message: "spatial I/O worker stopped".into(), uncertain_order });
            }
        };
        self.pending_order = None;
        match &completion {
            Completion::View(picture) => {
                self.picture = Some(Arc::clone(picture));
                self.current = true;
            }
            Completion::Placement { .. } => {}, // read-only; keep the verified view
            Completion::Failed { .. } => self.close(),
            _ => self.current = false,
        }
        Some(completion)
    }

    pub fn close(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.requests.take();
        self.current = false;
        self.pending_order = None;
        // Keep the last good picture for diagnostic display only.
    }
}

impl Drop for SpatialIo {
    fn drop(&mut self) { self.close(); }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use super::super::spatial_replica::ActorId;
    use std::time::{Duration, Instant};

    fn next(io: &mut SpatialIo) -> Completion {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = io.take_completion() { return result; }
            assert!(Instant::now() < deadline, "worker timed out");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn spatial_hover_is_bounded_and_preserves_current_view_for_explicit_order() {
        use super::super::spatial_replica::HoverKey;
        let mut io = SpatialIo::spawn(|operation| match operation {
            Operation::View(_) => Completion::View(Arc::new(Replica::default())),
            Operation::Placement(request) => Completion::Placement { request, preview: None },
            Operation::Order(_) => Completion::Order(OrderReply::Queued { tick: 10, sequence: 1 }),
        }, Arc::new(|| {})).unwrap();
        let query = || Operation::Placement(HoverRequest {
            key: HoverKey { type_name: "GAPOWR".into(), product: ActorId(42),
                origin: (1,1), dimensions: (1,1), cells: vec![(1,1)], revision: 1, tick: 10 },
            generation: 1,
        });
        assert_eq!(io.submit(query()), Err(SubmitError::NoCurrentView));
        io.submit(Operation::View(Rect { x:0,y:0,width:1,height:1 })).unwrap();
        assert!(matches!(next(&mut io), Completion::View(_)));
        io.submit(query()).unwrap();
        assert_eq!(io.submit(query()), Err(SubmitError::Busy));
        assert!(matches!(next(&mut io), Completion::Placement { preview: None, .. }));
        assert!(io.has_current_view());
        io.submit(Operation::Order(Order::Deploy { unit: ActorId(42) })).unwrap();
        assert!(matches!(next(&mut io), Completion::Order(OrderReply::Queued { .. })));
    }

    #[test]
    fn worker_bounds_inflight_and_closes_on_uncertain_order() {
        let (release, wait) = mpsc::channel();
        let mut io = SpatialIo::spawn(move |operation| match operation {
            Operation::View(_) => {
                wait.recv().unwrap();
                Completion::View(Arc::new(Replica::default()))
            }
            Operation::Order(_) => Completion::Failed { message: "lost receipt".into(), uncertain_order: true },
            Operation::Placement(_) => panic!("unexpected hover in order-only test"),
        }, Arc::new(|| {})).unwrap();
        let order = || Operation::Order(Order::Deploy { unit: ActorId(u64::MAX) });
        let view = || Operation::View(Rect { x: 0, y: 0, width: 1, height: 1 });
        assert_eq!(io.submit(order()), Err(SubmitError::NoCurrentView));
        io.submit(view()).unwrap();
        assert_eq!(io.submit(view()), Err(SubmitError::Busy));
        assert!(io.take_completion().is_none());
        release.send(()).unwrap();
        assert!(matches!(next(&mut io), Completion::View(_)));
        assert!(io.picture().is_some());
        io.submit(order()).unwrap();
        assert!(matches!(next(&mut io), Completion::Failed { uncertain_order: true, .. }));
        assert!(io.is_closed());
        assert_eq!(io.submit(order()), Err(SubmitError::Closed));
    }

    #[test]
    fn detach_failure_closes_transport_and_rejects_resubmission() {
        let mut io = SpatialIo::spawn(|operation| match operation {
            Operation::View(_) => Completion::Failed {
                message: "connection detached".into(), uncertain_order: false,
            },
            Operation::Order(_) | Operation::Placement(_) => {
                panic!("unexpected operation after detach")
            }
        }, Arc::new(|| {})).unwrap();
        let view = || Operation::View(Rect { x: 0, y: 0, width: 1, height: 1 });
        io.submit(view()).unwrap();
        assert!(matches!(next(&mut io), Completion::Failed { uncertain_order: false, .. }));
        assert!(io.is_closed());
        assert!(io.picture().is_none());
        assert_eq!(io.submit(view()), Err(SubmitError::Closed));
    }
}
