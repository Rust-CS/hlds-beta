//! Sequenced channel used once a client is connected.
//!
//! Every datagram carries a sequence, an ack, and at most one reliable
//! payload in flight (stop-and-wait, tracked by a single toggling bit).
//! Reliable data too big for one packet travels as numbered fragments.

use std::collections::{BTreeMap, VecDeque};

use crate::bytes::{ByteReader, ByteWriter};
use crate::munge;

pub const NORMAL_STREAM: usize = 0;
pub const FILE_STREAM: usize = 1;
const STREAMS: usize = 2;

const HEADER_LEN: usize = 8;
const MAX_RELIABLE_PAYLOAD: usize = 1200;
const MAX_ROUTABLE_PACKET: usize = 1400;
const MAX_PACKET: usize = 4010;
pub const EXTENDED_MAX_PACKET: usize = 16 * 1024;
const MIN_PACKET: usize = 16;
const MAX_FRAGMENT_LEN: usize = 1400;
const MAX_FRAGMENTS: u16 = 512;
const NOP: u8 = 1;

const RELIABLE_BIT: u32 = 1 << 31;
const FRAGMENT_BIT: u32 = 1 << 30;
const SEQUENCE_MASK: u32 = !(RELIABLE_BIT | FRAGMENT_BIT);

pub const DEFAULT_FRAGMENT_SIZE: usize = 1024;

#[derive(Debug, Clone)]
struct OutFragment {
    id: u16,
    total: u16,
    data: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
struct FragmentSlot {
    fragid: u32,
    offset: u16,
    len: u16,
}

#[derive(Debug, Default, Clone)]
struct Reassembly {
    total: u16,
    parts: BTreeMap<u16, Vec<u8>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Received {
    /// Reliable and unreliable commands of this packet, in order.
    pub payload: Vec<u8>,
    /// Fragmented reliable messages completed by this packet.
    pub messages: Vec<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    TooShort,
    BadHeader,
    BadFragment,
    Stale,
}

#[derive(Debug, Clone)]
pub struct Netchan {
    outgoing_sequence: u32,
    incoming_sequence: u32,
    incoming_acknowledged: u32,
    incoming_reliable_acknowledged: bool,
    incoming_reliable_sequence: bool,
    reliable_sequence: bool,
    last_reliable_sequence: u32,

    reliable: Vec<u8>,
    reliable_fragments: [Option<FragmentSlot>; STREAMS],
    pending: Vec<u8>,
    outgoing_fragments: [VecDeque<OutFragment>; STREAMS],
    incoming_fragments: [Reassembly; STREAMS],
    max_packet: usize,

    pub fragment_size: usize,
}

impl Default for Netchan {
    fn default() -> Self {
        Self::new()
    }
}

impl Netchan {
    pub fn new() -> Self {
        Self::for_protocol(crate::PROTOCOL_VERSION)
    }

    pub fn for_protocol(protocol: i32) -> Self {
        Self {
            // Starting at 1 keeps the peer from discarding our first packet as a duplicate of 0.
            outgoing_sequence: 1,
            incoming_sequence: 0,
            incoming_acknowledged: 0,
            incoming_reliable_acknowledged: false,
            incoming_reliable_sequence: false,
            reliable_sequence: false,
            last_reliable_sequence: 0,
            reliable: Vec::new(),
            reliable_fragments: [None; STREAMS],
            pending: Vec::new(),
            outgoing_fragments: Default::default(),
            incoming_fragments: Default::default(),
            max_packet: if protocol == crate::EXTENDED_PROTOCOL_VERSION {
                EXTENDED_MAX_PACKET
            } else {
                MAX_PACKET
            },
            fragment_size: DEFAULT_FRAGMENT_SIZE,
        }
    }

    pub fn outgoing_sequence(&self) -> u32 {
        self.outgoing_sequence
    }

    pub fn incoming_sequence(&self) -> u32 {
        self.incoming_sequence
    }

    pub fn incoming_acknowledged(&self) -> u32 {
        self.incoming_acknowledged
    }

    /// Bytes queued or in flight on the reliable path.
    pub fn reliable_backlog(&self) -> usize {
        self.reliable.len()
            + self.pending.len()
            + self
                .outgoing_fragments
                .iter()
                .flatten()
                .map(|f| f.data.len())
                .sum::<usize>()
    }

    pub fn queue_reliable(&mut self, data: &[u8]) {
        self.pending.extend_from_slice(data);
    }

    /// Splits `data` into fragments right away, after anything already pending.
    pub fn queue_fragmented(&mut self, data: &[u8]) {
        let pending = std::mem::take(&mut self.pending);
        self.split_into_fragments(&pending);
        self.split_into_fragments(data);
    }

    fn split_into_fragments(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let chunks: Vec<&[u8]> = data
            .chunks(self.fragment_size.clamp(16, MAX_FRAGMENT_LEN))
            .collect();
        let total = chunks.len() as u16;
        let queue = &mut self.outgoing_fragments[NORMAL_STREAM];
        for (i, chunk) in chunks.into_iter().enumerate() {
            queue.push_back(OutFragment {
                id: i as u16 + 1,
                total,
                data: chunk.to_vec(),
            });
        }
    }

    pub fn transmit(&mut self, unreliable: &[u8]) -> Vec<u8> {
        let mut send_reliable = false;
        let mut resending = false;

        if self.incoming_acknowledged > self.last_reliable_sequence
            && self.incoming_reliable_acknowledged != self.reliable_sequence
        {
            send_reliable = true;
            resending = true;
        }

        if self.reliable.is_empty() && self.load_next_reliable() {
            self.reliable_sequence = !self.reliable_sequence;
            send_reliable = true;
        }

        let sequence = self.outgoing_sequence;
        let has_fragments = send_reliable && self.reliable_fragments.iter().any(Option::is_some);
        let mut w1 = sequence;
        if send_reliable {
            w1 |= RELIABLE_BIT;
        }
        if has_fragments {
            w1 |= FRAGMENT_BIT;
        }
        let w2 = self.incoming_sequence
            | if self.incoming_reliable_sequence {
                RELIABLE_BIT
            } else {
                0
            };

        let mut out = ByteWriter::new();
        out.i32(w1 as i32).i32(w2 as i32);
        if has_fragments {
            for slot in &self.reliable_fragments {
                match slot {
                    Some(s) => out.u8(1).i32(s.fragid as i32).u16(s.offset).u16(s.len),
                    None => out.u8(0),
                };
            }
        }
        if send_reliable {
            out.bytes(&self.reliable);
            self.last_reliable_sequence = sequence;
        }
        let limit = if resending {
            MAX_ROUTABLE_PACKET
        } else {
            self.max_packet
        };
        if out.len() + unreliable.len() <= limit {
            out.bytes(unreliable);
        }
        while out.len() < MIN_PACKET {
            out.u8(NOP);
        }

        self.outgoing_sequence += 1;
        let mut packet = out.finish();
        munge::munge(&mut packet[HEADER_LEN..], sequence & 0xFF);
        packet
    }

    /// Moves pending data and the next fragments into the reliable slot.
    fn load_next_reliable(&mut self) -> bool {
        if self.pending.len() > MAX_RELIABLE_PAYLOAD {
            let pending = std::mem::take(&mut self.pending);
            self.split_into_fragments(&pending);
        }
        // Fragments go first so a large message can't be overtaken by later small ones.
        let send_regular =
            !self.pending.is_empty() && self.outgoing_fragments[NORMAL_STREAM].is_empty();
        let any_fragments = self.outgoing_fragments.iter().any(|q| !q.is_empty());
        if !send_regular && !any_fragments {
            return false;
        }

        self.reliable_fragments = [None; STREAMS];
        if send_regular {
            self.reliable = std::mem::take(&mut self.pending);
        }
        for stream in 0..STREAMS {
            let Some(next) = self.outgoing_fragments[stream].front() else {
                continue;
            };
            if self.reliable.len() + next.data.len() >= MAX_RELIABLE_PAYLOAD {
                continue;
            }
            let frag = self.outgoing_fragments[stream].pop_front().unwrap();
            self.reliable_fragments[stream] = Some(FragmentSlot {
                fragid: (u32::from(frag.id) << 16) | u32::from(frag.total),
                offset: self.reliable.len() as u16,
                len: frag.data.len() as u16,
            });
            self.reliable.extend_from_slice(&frag.data);
        }
        true
    }

    pub fn process(&mut self, packet: &[u8]) -> Result<Received, Rejected> {
        if packet.len() < HEADER_LEN {
            return Err(Rejected::TooShort);
        }
        let mut header = ByteReader::new(packet);
        let w1 = header.i32().unwrap() as u32;
        let w2 = header.i32().unwrap() as u32;
        if w2 & FRAGMENT_BIT != 0 {
            return Err(Rejected::BadHeader);
        }

        let mut body = packet[HEADER_LEN..].to_vec();
        munge::unmunge(&mut body, w1 & 0xFF);

        let mut slots = [None; STREAMS];
        let mut r = ByteReader::new(&body);
        if w1 & FRAGMENT_BIT != 0 {
            for slot in &mut slots {
                if r.u8().ok_or(Rejected::BadFragment)? != 0 {
                    *slot = Some(FragmentSlot {
                        fragid: r.i32().ok_or(Rejected::BadFragment)? as u32,
                        offset: r.u16().ok_or(Rejected::BadFragment)?,
                        len: r.u16().ok_or(Rejected::BadFragment)?,
                    });
                }
            }
        }
        let mut payload = r.remaining().to_vec();
        validate_fragments(&slots, payload.len())?;

        let sequence = w1 & SEQUENCE_MASK;
        let ack = w2 & SEQUENCE_MASK;
        if sequence <= self.incoming_sequence {
            return Err(Rejected::Stale);
        }

        let reliable_ack = w2 & RELIABLE_BIT != 0;
        if reliable_ack == self.reliable_sequence && ack >= self.last_reliable_sequence {
            self.reliable.clear();
            self.reliable_fragments = [None; STREAMS];
        }
        self.incoming_sequence = sequence;
        self.incoming_acknowledged = ack;
        self.incoming_reliable_acknowledged = reliable_ack;
        if w1 & RELIABLE_BIT != 0 {
            self.incoming_reliable_sequence = !self.incoming_reliable_sequence;
        }

        let mut messages = Vec::new();
        let mut removed = 0usize;
        for (stream, slot) in slots.iter().enumerate() {
            let Some(s) = slot else { continue };
            let start = s.offset as usize - removed;
            let data: Vec<u8> = payload.drain(start..start + s.len as usize).collect();
            removed += s.len as usize;
            if let Some(done) = self.reassemble(stream, s.fragid, data)
                && stream == NORMAL_STREAM
            {
                messages.push(done);
            }
        }

        Ok(Received { payload, messages })
    }

    fn reassemble(&mut self, stream: usize, fragid: u32, data: Vec<u8>) -> Option<Vec<u8>> {
        let (id, total) = ((fragid >> 16) as u16, fragid as u16);
        let slot = &mut self.incoming_fragments[stream];
        if slot.total != total {
            *slot = Reassembly {
                total,
                parts: BTreeMap::new(),
            };
        }
        slot.parts.insert(id, data);
        if slot.parts.len() != usize::from(total) {
            return None;
        }
        let done = std::mem::take(slot);
        Some(done.parts.into_values().flatten().collect())
    }
}

fn validate_fragments(
    slots: &[Option<FragmentSlot>; STREAMS],
    payload_len: usize,
) -> Result<(), Rejected> {
    let mut prev_end = 0;
    for s in slots.iter().flatten() {
        let (id, total) = ((s.fragid >> 16) as u16, s.fragid as u16);
        let end = s.offset as usize + s.len as usize;
        let ok = (1..=MAX_FRAGMENTS).contains(&total)
            && (1..=total).contains(&id)
            && s.len > 0
            && s.len as usize <= MAX_FRAGMENT_LEN
            && s.offset as usize >= prev_end
            && end <= payload_len;
        if !ok {
            return Err(Rejected::BadFragment);
        }
        prev_end = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_nops(mut v: Vec<u8>) -> Vec<u8> {
        while v.last() == Some(&NOP) {
            v.pop();
        }
        v
    }

    #[test]
    fn unreliable_roundtrip_with_padding() {
        let (mut a, mut b) = (Netchan::new(), Netchan::new());
        let pkt = a.transmit(b"\x03hi\0");
        assert_eq!(pkt.len(), MIN_PACKET);
        let got = b.process(&pkt).unwrap();
        assert_eq!(strip_nops(got.payload), b"\x03hi\0");
    }

    #[test]
    fn extended_protocol_carries_large_snapshots() {
        let payload = vec![0xa5; 8000];
        let protocol = crate::EXTENDED_PROTOCOL_VERSION;
        let mut server = Netchan::for_protocol(protocol);
        let mut client = Netchan::for_protocol(protocol);
        let packet = server.transmit(&payload);
        assert_eq!(client.process(&packet).unwrap().payload, payload);
        assert_eq!(Netchan::new().transmit(&payload).len(), MIN_PACKET);
    }

    #[test]
    fn duplicates_and_reordering_are_dropped() {
        let (mut a, mut b) = (Netchan::new(), Netchan::new());
        let p1 = a.transmit(b"one");
        let p2 = a.transmit(b"two");
        assert!(b.process(&p2).is_ok());
        assert_eq!(b.process(&p1), Err(Rejected::Stale));
        assert_eq!(b.process(&p2), Err(Rejected::Stale));
    }

    #[test]
    fn reliable_is_resent_until_acked() {
        let (mut a, mut b) = (Netchan::new(), Netchan::new());
        a.queue_reliable(b"RELIABLE");

        let lost = a.transmit(b"");
        assert_ne!(lost[3] & 0x80, 0);
        // b never sees it; b's next packet acks a packet after the lost one.
        b.process(&a.transmit(b"")).unwrap();
        a.process(&b.transmit(b"")).unwrap();

        let retry = a.transmit(b"");
        let got = b.process(&retry).unwrap();
        assert!(got.payload.starts_with(b"RELIABLE"));

        a.process(&b.transmit(b"")).unwrap();
        assert_eq!(a.reliable_backlog(), 0);
        let next = a.transmit(b"");
        assert_eq!(next[3] & 0x80, 0, "nothing reliable left to send");
    }

    #[test]
    fn large_reliable_message_arrives_in_fragments() {
        let (mut a, mut b) = (Netchan::new(), Netchan::new());
        a.fragment_size = 300;
        let big: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        a.queue_reliable(&big);

        let mut assembled = Vec::new();
        for _ in 0..100 {
            let got = b.process(&a.transmit(b"")).unwrap();
            assembled.extend(got.messages);
            a.process(&b.transmit(b"")).unwrap();
            if a.reliable_backlog() == 0 {
                break;
            }
        }
        assert_eq!(assembled, vec![big]);
    }

    #[test]
    fn small_reliable_waits_behind_fragments() {
        let (mut a, mut b) = (Netchan::new(), Netchan::new());
        a.fragment_size = 100;
        a.queue_fragmented(&[7u8; 250]);
        a.queue_reliable(b"after");

        let mut order = Vec::new();
        for _ in 0..20 {
            let got = b.process(&a.transmit(b"")).unwrap();
            order.extend(got.messages.into_iter().map(|m| m.len()));
            if strip_nops(got.payload).starts_with(b"after") {
                order.push(0);
            }
            a.process(&b.transmit(b"")).unwrap();
        }
        assert_eq!(order, [250, 0]);
    }

    #[test]
    fn rejects_garbage() {
        let mut b = Netchan::new();
        assert_eq!(b.process(b"\x01\x00"), Err(Rejected::TooShort));

        let mut body = vec![1u8];
        body.extend((1u32 << 16 | 1).to_le_bytes());
        body.extend(0u16.to_le_bytes());
        body.extend(4000u16.to_le_bytes());
        body.extend([0, b'x', b'y', b'z']);
        munge::munge(&mut body, 2);
        let packet = [
            &(2u32 | FRAGMENT_BIT | RELIABLE_BIT).to_le_bytes()[..],
            &[0; 4],
            &body,
        ]
        .concat();
        assert_eq!(b.process(&packet), Err(Rejected::BadFragment));
    }
}
