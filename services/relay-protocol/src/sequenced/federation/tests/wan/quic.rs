//! Quinn's packet engine driven from the same clock as the relays. No sockets.
use super::{Mode, carries_entries};
use bytes::{Buf, BytesMut};
use quinn_proto::{
    ClientConfig, Connection, ConnectionHandle, DatagramEvent, Dir, Endpoint, Event, ReadError,
    ServerConfig, StreamId,
    rustls::{RootCertStore, pki_types::PrivatePkcs8KeyDer},
};
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Quic {
    endpoint: Endpoint,
    peer: SocketAddr,
    state: Option<(ConnectionHandle, Connection)>,
    mode: Mode,
    outgoing: Option<StreamId>,
    incoming: Option<StreamId>,
    buffer: BytesMut,
    start: Instant,
    timer: Option<Instant>,
    dirty: bool,
}

impl Quic {
    pub fn pair(mode: Mode) -> [Self; 2] {
        let start = Instant::now();
        let identity = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let cert = identity.cert.der().clone();
        let mut roots = RootCertStore::empty();
        roots.add(cert.clone()).unwrap();
        let client = ClientConfig::with_root_certificates(Arc::new(roots)).unwrap();
        let server = ServerConfig::with_single_cert(
            vec![cert],
            PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der()).into(),
        )
        .unwrap();
        let mut pair = std::array::from_fn(|i| Self {
            endpoint: Endpoint::new(
                Default::default(),
                (i == 1).then(|| Arc::new(server.clone())),
                false,
                None,
            ),
            peer: SocketAddr::from(([192, 0, 2, 2 - i as u8], 5000)),
            state: None,
            mode,
            outgoing: None,
            incoming: None,
            buffer: BytesMut::new(),
            start,
            timer: None,
            dirty: true,
        });
        pair[0].state = Some(
            pair[0]
                .endpoint
                .connect(start, client, pair[0].peer, "localhost")
                .unwrap(),
        );
        pair
    }

    pub fn step(
        &mut self,
        ms: u64,
        input: Vec<Vec<u8>>,
        send: Vec<Vec<u8>>,
        app: &mut Vec<Vec<u8>>,
        out: &mut Vec<Vec<u8>>,
    ) {
        let now = self.start + Duration::from_millis(ms);
        let due = self.timer.is_some_and(|t| t <= now);
        if !self.dirty && input.is_empty() && send.is_empty() && !due {
            return;
        }
        self.dirty = false;
        for pkt in input {
            let mut buf = Vec::new();
            match self.endpoint.handle(
                now,
                self.peer,
                None,
                None,
                BytesMut::from(pkt.as_slice()),
                &mut buf,
            ) {
                Some(DatagramEvent::NewConnection(request)) => {
                    assert!(self.state.is_none());
                    self.state = Some(self.endpoint.accept(request, now, &mut buf, None).unwrap());
                }
                Some(DatagramEvent::ConnectionEvent(id, ev)) => {
                    let (key, conn) = self.state.as_mut().unwrap();
                    assert_eq!(*key, id);
                    conn.handle_event(ev);
                }
                Some(DatagramEvent::Response(tx)) => out.push(buf[..tx.size].to_vec()),
                None => {}
            }
        }
        let Some((id, c)) = self.state.as_mut() else {
            assert!(send.is_empty());
            return;
        };
        if due {
            c.handle_timeout(now);
        }
        while let Some(ev) = c.poll() {
            if let Event::ConnectionLost { reason } = ev {
                panic!("QUIC disconnected: {reason:?}");
            }
        }
        if !send.is_empty() {
            assert!(!c.is_handshaking());
        }
        for data in send {
            if matches!(self.mode, Mode::QuicStream)
                || (matches!(self.mode, Mode::QuicMixed) && carries_entries(&data))
            {
                let sid = *self
                    .outgoing
                    .get_or_insert_with(|| c.streams().open(Dir::Uni).unwrap());
                let mut frame = (data.len() as u16).to_be_bytes().to_vec();
                frame.extend(data);
                assert_eq!(c.send_stream(sid).write(&frame).unwrap(), frame.len());
            } else {
                c.datagrams().send(data.into(), false).unwrap();
                if matches!(self.mode, Mode::QuicSplit) {
                    // Give each VERA copy its own transmission opportunity.
                    // Quinn's congestion control and pacing still apply.
                    drain(c, now, out);
                }
            }
        }
        if matches!(self.mode, Mode::QuicStream | Mode::QuicMixed) {
            if self.incoming.is_none() {
                self.incoming = c.streams().accept(Dir::Uni);
            }
            if let Some(sid) = self.incoming {
                let mut stream = c.recv_stream(sid);
                let mut chunks = stream.read(true).unwrap();
                loop {
                    match chunks.next(65536) {
                        Ok(Some(part)) => self.buffer.extend_from_slice(&part.bytes),
                        Err(ReadError::Blocked) | Ok(None) => break,
                        Err(err) => panic!("{err:?}"),
                    }
                }
                let _ = chunks.finalize();
                while self.buffer.len() >= 2 {
                    let size = u16::from_be_bytes([self.buffer[0], self.buffer[1]]) as usize;
                    if self.buffer.len() < size + 2 {
                        break;
                    }
                    self.buffer.advance(2);
                    app.push(self.buffer.split_to(size).to_vec());
                }
            }
        }
        while let Some(datagram) = c.datagrams().recv() {
            app.push(datagram.to_vec());
        }
        while let Some(e) = c.poll_endpoint_events() {
            if let Some(e) = self.endpoint.handle_event(*id, e) {
                c.handle_event(e);
            }
        }
        drain(c, now, out);
        self.timer = c.poll_timeout();
    }
}

fn drain(c: &mut Connection, now: Instant, out: &mut Vec<Vec<u8>>) {
    let mut buf = Vec::with_capacity(1500);
    while let Some(tx) = c.poll_transmit(now, 1, &mut buf) {
        assert!(tx.segment_size.is_none());
        out.push(buf[..tx.size].to_vec());
        buf.clear();
    }
}
