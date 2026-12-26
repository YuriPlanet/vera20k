//! Let the native relay worker sleep on the primary socket and a game-thread
//! notification at the same time. The existing timer still services the
//! alternate socket, keepalives and other work without a precise deadline.

use super::*;
use polling::{Event, Events, Poller};

pub(super) struct Signal(Arc<Poller>);

impl Signal {
    pub(super) fn notify(&self) {
        let _ = self.0.notify();
    }
}

pub(super) struct ReadWait {
    poller: Arc<Poller>,
    socket: UdpSocket,
    events: Events,
}

impl ReadWait {
    pub(super) fn register(socket: &UdpSocket) -> Option<(Self, Signal)> {
        match Self::new(socket) {
            Ok(wait) => {
                let signal = Signal(Arc::clone(&wait.poller));
                Some((wait, signal))
            }
            Err(error) => {
                log::warn!("Relay readiness unavailable, using timed I/O: {error}");
                None
            }
        }
    }

    fn new(socket: &UdpSocket) -> io::Result<Self> {
        let wait = Self {
            poller: Arc::new(Poller::new()?),
            socket: socket.try_clone()?,
            events: Events::new(),
        };
        // SAFETY: the worker owns this duplicate for the entire registration.
        // Drop removes it before closing it, including on thread spawn failure.
        // Only UdpIo reads the underlying socket.
        unsafe { wait.poller.add(&wait.socket, Event::readable(1))? };
        Ok(wait)
    }

    pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        // One-shot readiness. Rearm after the previous pass drained the socket.
        if !self.events.is_empty() {
            self.poller.modify(&self.socket, Event::readable(1))?;
            self.events.clear();
        }
        self.poller.wait(&mut self.events, Some(timeout))?;
        Ok(())
    }
}

impl Drop for ReadWait {
    fn drop(&mut self) {
        let _ = self.poller.delete(&self.socket);
    }
}

#[cfg(all(test, tests_net))]
#[test]
fn relay_event_readiness_rearms_without_consuming_the_datagram() {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket.set_nonblocking(true).unwrap();
    let address = socket.local_addr().unwrap();
    let (mut wait, signal) = ReadWait::register(&socket).unwrap();
    for byte in [1, 2] {
        socket.send_to(&[byte], address).unwrap();
        wait.wait(Duration::from_secs(5)).unwrap();
        assert!(wait.events.iter().any(|event| event.readable));
        let mut data = [0];
        assert_eq!(socket.recv_from(&mut data).unwrap().0, 1);
        assert_eq!(data, [byte]);
    }
    drop(wait);
    drop(signal);
    drop(socket);
    UdpSocket::bind(address).unwrap();
}
