//! Real KCP packets, optionally protected by systematic Reed-Solomon 2+1.
//! Only the repair shard waits for another packet. Data is delivered at once.
use kcp::Kcp;
use reed_solomon_erasure::galois_8::ReedSolomon;
use std::{cell::RefCell, collections::HashMap, io, rc::Rc};

#[derive(Clone, Default)]
struct Output(Rc<RefCell<Vec<Vec<u8>>>>);

impl io::Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().push(data.to_vec());
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type Group = [Option<Vec<u8>>; 3];

struct Fec {
    code: ReedSolomon,
    group: u32,
    first: Option<Vec<u8>>,
    received: HashMap<u32, Group>,
    recovered: usize,
}

impl Fec {
    fn new() -> Self {
        Self {
            code: ReedSolomon::new(2, 1).unwrap(),
            group: 0,
            first: None,
            received: HashMap::new(),
            recovered: 0,
        }
    }

    fn send(&mut self, data: Vec<u8>, out: &mut Vec<Vec<u8>>) {
        let mut shard = (data.len() as u16).to_be_bytes().to_vec();
        shard.extend(data);
        let frame = |index: u8, data: &[u8]| {
            let mut pkt = self.group.to_be_bytes().to_vec();
            pkt.push(index);
            pkt.extend_from_slice(data);
            pkt
        };
        out.push(frame(u8::from(self.first.is_some()), &shard));
        if let Some(mut first) = self.first.take() {
            let width = first.len().max(shard.len());
            first.resize(width, 0);
            shard.resize(width, 0);
            let mut shards = [first, shard, vec![0; width]];
            self.code.encode(&mut shards).unwrap();
            out.push(frame(2, &shards[2]));
            self.group += 1;
        } else {
            self.first = Some(shard);
        }
    }

    fn recv(&mut self, pkt: &[u8], kcp: &mut Kcp<Output>) {
        let id = u32::from_be_bytes(pkt[..4].try_into().unwrap());
        let index = pkt[4] as usize;
        let group = self.received.entry(id).or_default();
        if group[index].is_some() {
            return;
        }
        let feed = |kcp: &mut Kcp<Output>, shard: &[u8]| {
            let n = u16::from_be_bytes([shard[0], shard[1]]) as usize;
            kcp.input(&shard[2..2 + n]).unwrap();
        };
        if index < 2 {
            feed(kcp, &pkt[5..]);
        }
        group[index] = Some(pkt[5..].to_vec());
        if let Some(width) = group[2].as_ref().map(Vec::len)
            && group[0].is_some() != group[1].is_some()
        {
            let missing = usize::from(group[0].is_some());
            for data in group.iter_mut().flatten() {
                data.resize(width, 0);
            }
            self.code.reconstruct_data(group).unwrap();
            feed(kcp, group[missing].as_ref().unwrap());
            self.recovered += 1;
        }
    }
}

pub(super) struct Arq {
    kcp: Kcp<Output>,
    wire: Output,
    fec: Option<Fec>,
}

impl Arq {
    pub fn new(fec: bool) -> Self {
        let wire = Output::default();
        let mut kcp = Kcp::new(57, wire.clone());
        kcp.set_mtu(1180).unwrap();
        kcp.set_nodelay(true, 10, 2, true);
        kcp.set_wndsize(128, 128);
        kcp.update(0).unwrap();
        Self {
            kcp,
            wire,
            fec: fec.then(Fec::new),
        }
    }
    pub fn recovered(&self) -> usize {
        self.fec.as_ref().map_or(0, |f| f.recovered)
    }
    pub fn step(
        &mut self,
        ms: u64,
        input: Vec<Vec<u8>>,
        send: Vec<Vec<u8>>,
        app: &mut Vec<Vec<u8>>,
        out: &mut Vec<Vec<u8>>,
    ) {
        for pkt in input {
            if let Some(fec) = &mut self.fec {
                fec.recv(&pkt, &mut self.kcp);
            } else {
                self.kcp.input(&pkt).unwrap();
            }
        }
        let flush = !send.is_empty();
        for msg in send {
            assert_eq!(self.kcp.send(&msg).unwrap(), msg.len());
        }
        self.kcp.update(ms as u32).unwrap();
        if flush && self.wire.0.borrow().is_empty() {
            self.kcp.flush().unwrap();
        }
        while let Ok(size) = self.kcp.peeksize() {
            let mut buf = vec![0; size];
            assert_eq!(self.kcp.recv(&mut buf).unwrap(), size);
            app.push(buf);
        }
        for pkt in self.wire.0.borrow_mut().drain(..) {
            if let Some(fec) = &mut self.fec {
                fec.send(pkt, out);
            } else {
                out.push(pkt);
            }
        }
    }
}
