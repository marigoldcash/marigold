//!
//! OpenTimestamps proof files (`.ots`), read and written the way the
//! reference library does (python-opentimestamps 0.5.0), so that a proof made
//! here opens in any OpenTimestamps client and one made there opens here
//! (docs/marigold/OTS-PROOFS.md).
//!
//! A proof is the digest of a file followed by a tree: each edge is an
//! operation on the message so far (append, prepend, a hash), each node may
//! carry attestations, statements that the message at that node existed at
//! some time. Bitcoin's attestation is the reference one. Marigold's own,
//! [`MarigoldAttestation`], says that the message is a root anchored in a
//! company's lane; a client that does not know it keeps it and skips it,
//! which is what lets one file carry both clocks.
//!
//! Nothing here talks to a network: the calendar calls live in the terminal
//! wallet, the node check in `account::lane`.
//!

use crate::imports::*;
use sha2::{Digest, Sha256};

/// The first 31 bytes of every proof file.
pub const HEADER_MAGIC: &[u8; 31] = b"\x00OpenTimestamps\x00\x00Proof\x00\xbf\x89\xe2\xe8\x84\xe8\x92\x94";
pub const MAJOR_VERSION: u8 = 1;

/// The longest message an operation takes or gives, and the longest argument.
pub const MAX_OP_LENGTH: usize = 4096;
pub const MAX_ATTESTATION_PAYLOAD: usize = 8192;
pub const MAX_URI_LENGTH: usize = 1000;
pub const MAX_BLOCK_HEIGHT: u64 = u32::MAX as u64;
/// How deep a tree may go before it is refused.
pub const RECURSION_LIMIT: usize = 256;
/// A varuint is at most nine bytes, which keeps it within 63 bits.
const MAX_VARUINT_BYTES: usize = 9;

const TAG_PENDING: [u8; 8] = [0x83, 0xdf, 0xe3, 0x0d, 0x2e, 0xf9, 0x0c, 0x8e];
const TAG_BITCOIN: [u8; 8] = [0x05, 0x88, 0x96, 0x0d, 0x73, 0xd7, 0x19, 0x01];
const TAG_LITECOIN: [u8; 8] = [0x06, 0x86, 0x9a, 0x0d, 0x73, 0xd7, 0x1b, 0x45];
const TAG_ETHEREUM: [u8; 8] = [0x30, 0xfe, 0x80, 0x87, 0xb5, 0xc7, 0xea, 0xd7];
/// Marigold's attestation tag: eight random bytes, drawn once (2026-12-02),
/// as every OpenTimestamps tag is.
pub const TAG_MARIGOLD: [u8; 8] = [0xed, 0x0c, 0xc5, 0x14, 0xe2, 0xc4, 0x04, 0xd0];
/// Version of the Marigold attestation's contents.
pub const MARIGOLD_ATTESTATION_VERSION: u8 = 1;

const URI_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._/:";

fn bad(text: impl Into<String>) -> Error {
    Error::Custom(format!("not a valid proof file: {}", text.into()))
}

/// An edge of the tree: what is done to the message.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Sha1,
    Ripemd160,
    Sha256,
    Keccak256,
    Append(Vec<u8>),
    Prepend(Vec<u8>),
    Reverse,
    Hexlify,
}

impl Op {
    pub fn tag(&self) -> u8 {
        match self {
            Op::Sha1 => 0x02,
            Op::Ripemd160 => 0x03,
            Op::Sha256 => 0x08,
            Op::Keccak256 => 0x67,
            Op::Append(_) => 0xf0,
            Op::Prepend(_) => 0xf1,
            Op::Reverse => 0xf2,
            Op::Hexlify => 0xf3,
        }
    }

    fn arg(&self) -> &[u8] {
        match self {
            Op::Append(arg) | Op::Prepend(arg) => arg,
            _ => &[],
        }
    }

    /// The message after this operation. The limits are the reference
    /// library's: a message or a result over 4096 bytes is refused, and
    /// hexlify takes half that.
    pub fn apply(&self, msg: &[u8]) -> Result<Vec<u8>> {
        let max_msg = if matches!(self, Op::Hexlify) { MAX_OP_LENGTH / 2 } else { MAX_OP_LENGTH };
        if msg.len() > max_msg {
            return Err(bad(format!("a message of {} bytes is too long for an operation", msg.len())));
        }
        let out = match self {
            Op::Sha1 => {
                use sha1::Digest as _;
                sha1::Sha1::digest(msg).to_vec()
            }
            Op::Ripemd160 => {
                use ripemd::Digest as _;
                ripemd::Ripemd160::digest(msg).to_vec()
            }
            Op::Sha256 => Sha256::digest(msg).to_vec(),
            Op::Keccak256 => {
                use sha3::Digest as _;
                sha3::Keccak256::digest(msg).to_vec()
            }
            Op::Append(arg) => [msg, arg].concat(),
            Op::Prepend(arg) => [arg.as_slice(), msg].concat(),
            Op::Reverse => {
                if msg.is_empty() {
                    return Err(bad("an empty message cannot be reversed"));
                }
                msg.iter().rev().copied().collect()
            }
            Op::Hexlify => {
                if msg.is_empty() {
                    return Err(bad("an empty message cannot be written as hex"));
                }
                hex::encode(msg).into_bytes()
            }
        };
        if out.len() > MAX_OP_LENGTH {
            return Err(bad(format!("an operation's result of {} bytes is too long", out.len())));
        }
        Ok(out)
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.tag());
        if let Op::Append(arg) | Op::Prepend(arg) = self {
            write_varbytes(out, arg);
        }
    }

    fn read(tag: u8, r: &mut Reader) -> Result<Self> {
        Ok(match tag {
            0x02 => Op::Sha1,
            0x03 => Op::Ripemd160,
            0x08 => Op::Sha256,
            0x67 => Op::Keccak256,
            0xf0 => Op::Append(r.varbytes(MAX_OP_LENGTH, 1)?),
            0xf1 => Op::Prepend(r.varbytes(MAX_OP_LENGTH, 1)?),
            0xf2 => Op::Reverse,
            0xf3 => Op::Hexlify,
            other => return Err(bad(format!("unknown operation 0x{other:02x}"))),
        })
    }
}

/// The reference order: by tag, then by argument.
impl Ord for Op {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.tag(), self.arg()).cmp(&(other.tag(), other.arg()))
    }
}
impl PartialOrd for Op {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Marigold's attestation: the message at this node is a root anchored in a
/// company's lane. Everything a verifier needs to find the anchor is here;
/// nothing here is believed until the chain has been asked
/// (`account::lane::check_anchor`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MarigoldAttestation {
    /// The network's id as the node spells it: "mainnet", "testnet-10".
    pub network: String,
    /// The lane's tag: two to sixteen capitals, digits, dots or hyphens.
    pub lane: String,
    /// The key the anchor is signed with. The proof only claims it is the
    /// lane's; the lane registry says whether it is.
    pub lane_pk: [u8; 32],
    /// The block that carries the anchoring transaction. A node has no index
    /// of transactions, so the block is what makes the anchor findable.
    pub block: [u8; 32],
    /// The anchoring transaction.
    pub txid: [u8; 32],
}

impl MarigoldAttestation {
    /// `version (1) ‖ network (varbytes) ‖ lane (varbytes) ‖ key (32) ‖ block (32) ‖ transaction (32)`.
    pub fn payload(&self) -> Vec<u8> {
        let mut out = vec![MARIGOLD_ATTESTATION_VERSION];
        write_varbytes(&mut out, self.network.as_bytes());
        write_varbytes(&mut out, self.lane.as_bytes());
        out.extend_from_slice(&self.lane_pk);
        out.extend_from_slice(&self.block);
        out.extend_from_slice(&self.txid);
        out
    }

    /// `None` for a version this program does not know or contents that do
    /// not parse: the attestation is then kept as an unknown one, untouched.
    fn parse(payload: &[u8]) -> Option<Self> {
        let mut r = Reader::new(payload);
        if r.u8().ok()? != MARIGOLD_ATTESTATION_VERSION {
            return None;
        }
        let network = String::from_utf8(r.varbytes(32, 1).ok()?).ok()?;
        let lane = String::from_utf8(r.varbytes(16, 1).ok()?).ok()?;
        let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        // A lane's tag may carry dots as well (`0700.HK`).
        if !plain(&network) || !plain(&lane.replace('.', "")) {
            return None;
        }
        let lane_pk = r.bytes(32).ok()?.try_into().ok()?;
        let block = r.bytes(32).ok()?.try_into().ok()?;
        let txid = r.bytes(32).ok()?.try_into().ok()?;
        r.at_end().then_some(Self { network, lane, lane_pk, block, txid })
    }
}

/// A statement that the message at a node existed at some time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Attestation {
    /// A calendar has the message and will have a Bitcoin attestation for it.
    Pending(String),
    /// The message is the merkle root of the Bitcoin block at this height.
    Bitcoin(u64),
    Litecoin(u64),
    Ethereum(u64),
    Marigold(MarigoldAttestation),
    /// One this program does not know: kept as it is.
    Unknown {
        tag: [u8; 8],
        payload: Vec<u8>,
    },
}

impl Attestation {
    pub fn tag(&self) -> [u8; 8] {
        match self {
            Attestation::Pending(_) => TAG_PENDING,
            Attestation::Bitcoin(_) => TAG_BITCOIN,
            Attestation::Litecoin(_) => TAG_LITECOIN,
            Attestation::Ethereum(_) => TAG_ETHEREUM,
            Attestation::Marigold(_) => TAG_MARIGOLD,
            Attestation::Unknown { tag, .. } => *tag,
        }
    }

    fn payload(&self) -> Vec<u8> {
        match self {
            Attestation::Pending(uri) => {
                let mut out = Vec::new();
                write_varbytes(&mut out, uri.as_bytes());
                out
            }
            Attestation::Bitcoin(height) | Attestation::Litecoin(height) | Attestation::Ethereum(height) => {
                let mut out = Vec::new();
                write_varuint(&mut out, *height);
                out
            }
            Attestation::Marigold(m) => m.payload(),
            Attestation::Unknown { payload, .. } => payload.clone(),
        }
    }

    /// The reference order: attestations of one kind by their contents (a
    /// height as a number, the rest as bytes), different kinds by tag. A
    /// Marigold attestation sorts as the unknown one it is to other clients.
    fn sort_key(&self) -> ([u8; 8], Vec<u8>) {
        let within = match self {
            Attestation::Pending(uri) => uri.as_bytes().to_vec(),
            Attestation::Bitcoin(h) | Attestation::Litecoin(h) | Attestation::Ethereum(h) => h.to_be_bytes().to_vec(),
            other => other.payload(),
        };
        (self.tag(), within)
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.tag());
        write_varbytes(out, &self.payload());
    }

    fn read(r: &mut Reader) -> Result<Self> {
        let tag: [u8; 8] = r.bytes(8)?.try_into().unwrap();
        let payload = r.varbytes(MAX_ATTESTATION_PAYLOAD, 0)?;
        let height = |payload: &[u8]| -> Result<u64> {
            let mut p = Reader::new(payload);
            let height = p.varuint()?;
            if height > MAX_BLOCK_HEIGHT || !p.at_end() {
                return Err(bad("a block height that is too large or followed by more"));
            }
            Ok(height)
        };
        Ok(match tag {
            TAG_PENDING => {
                let mut p = Reader::new(&payload);
                let uri = p.varbytes(MAX_URI_LENGTH, 0)?;
                if !p.at_end() || uri.iter().any(|c| !URI_CHARS.contains(c)) {
                    return Err(bad("a calendar address with characters that are not allowed"));
                }
                Attestation::Pending(String::from_utf8(uri).map_err(|_| bad("a calendar address that is not text"))?)
            }
            TAG_BITCOIN => Attestation::Bitcoin(height(&payload)?),
            TAG_LITECOIN => Attestation::Litecoin(height(&payload)?),
            TAG_ETHEREUM => Attestation::Ethereum(height(&payload)?),
            TAG_MARIGOLD => match MarigoldAttestation::parse(&payload) {
                Some(m) => Attestation::Marigold(m),
                None => Attestation::Unknown { tag, payload },
            },
            _ => Attestation::Unknown { tag, payload },
        })
    }
}

/// A node of the tree: the attestations on the message here, and the
/// operations that lead on from it. The message itself is not stored; it is
/// worked out from the file's digest on the way down ([`Timestamp::walk`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timestamp {
    pub attestations: Vec<Attestation>,
    pub ops: Vec<(Op, Timestamp)>,
}

impl Timestamp {
    pub fn is_empty(&self) -> bool {
        self.attestations.is_empty() && self.ops.is_empty()
    }

    pub fn attest(&mut self, attestation: Attestation) {
        if !self.attestations.contains(&attestation) {
            self.attestations.push(attestation);
        }
    }

    /// The node after `op`, made if it is not there.
    pub fn op(&mut self, op: Op) -> &mut Timestamp {
        let at = match self.ops.iter().position(|(o, _)| *o == op) {
            Some(at) => at,
            None => {
                self.ops.push((op, Timestamp::default()));
                self.ops.len() - 1
            }
        };
        &mut self.ops[at].1
    }

    /// Everything `other` says about the same message, added to this node.
    pub fn merge(&mut self, other: Timestamp) {
        for attestation in other.attestations {
            self.attest(attestation);
        }
        for (op, stamp) in other.ops {
            self.op(op).merge(stamp);
        }
    }

    /// A straight line of operations ending in `tail`.
    pub fn chain(ops: &[Op], tail: Timestamp) -> Timestamp {
        ops.iter().rev().fold(tail, |next, op| Timestamp { attestations: Vec::new(), ops: vec![(op.clone(), next)] })
    }

    /// Calls `visit` with the message at every node, the node, and how deep it is.
    pub fn walk(&self, msg: &[u8], visit: &mut dyn FnMut(&[u8], &Timestamp)) -> Result<()> {
        visit(msg, self);
        for (op, stamp) in &self.ops {
            stamp.walk(&op.apply(msg)?, visit)?;
        }
        Ok(())
    }

    /// The same, with the node open to change.
    pub fn walk_mut(&mut self, msg: &[u8], visit: &mut dyn FnMut(&[u8], &mut Timestamp)) -> Result<()> {
        visit(msg, self);
        for (op, stamp) in &mut self.ops {
            stamp.walk_mut(&op.apply(msg)?, visit)?;
        }
        Ok(())
    }

    /// Every attestation in the tree with the message it attests.
    pub fn attestations(&self, msg: &[u8]) -> Result<Vec<(Vec<u8>, Attestation)>> {
        let mut found = Vec::new();
        self.walk(msg, &mut |msg, node| found.extend(node.attestations.iter().map(|a| (msg.to_vec(), a.clone()))))?;
        Ok(found)
    }

    /// Branches that end in no attestation say nothing and are dropped.
    /// True if this node itself is left with nothing.
    pub fn prune(&mut self) -> bool {
        self.ops.retain_mut(|(_, stamp)| !stamp.prune());
        self.is_empty()
    }

    /// Written in the reference order, so a file made here is byte for byte
    /// what the reference library writes for the same tree.
    pub fn write(&self, out: &mut Vec<u8>) -> Result<()> {
        if self.is_empty() {
            return Err(Error::Custom("a proof with no attestation in it cannot be written".to_string()));
        }
        let mut attestations: Vec<&Attestation> = self.attestations.iter().collect();
        attestations.sort_by_key(|a| a.sort_key());
        attestations.dedup();
        let mut ops: Vec<&(Op, Timestamp)> = self.ops.iter().collect();
        ops.sort_by(|a, b| a.0.cmp(&b.0));
        let items = attestations.len() + ops.len();
        let mut written = 0;
        for attestation in attestations {
            written += 1;
            if written < items {
                out.push(0xff);
            }
            out.push(0x00);
            attestation.write(out);
        }
        for (op, stamp) in ops {
            written += 1;
            if written < items {
                out.push(0xff);
            }
            op.write(out);
            stamp.write(out)?;
        }
        Ok(())
    }

    /// Read as the reference library reads: every operation is applied to
    /// the message as it is met, and a tree whose operations cannot be
    /// applied is refused.
    pub fn read(r: &mut Reader, msg: &[u8]) -> Result<Self> {
        Self::read_depth(r, msg, RECURSION_LIMIT)
    }

    fn read_depth(r: &mut Reader, msg: &[u8], depth: usize) -> Result<Self> {
        if depth == 0 {
            return Err(bad("the tree is deeper than a proof may be"));
        }
        let mut node = Timestamp::default();
        loop {
            let mut tag = r.u8()?;
            let more = tag == 0xff;
            if more {
                tag = r.u8()?;
            }
            if tag == 0x00 {
                node.attest(Attestation::read(r)?);
            } else {
                let op = Op::read(tag, r)?;
                if node.ops.iter().any(|(o, _)| *o == op) {
                    return Err(bad("an operation is repeated at one node"));
                }
                let result = op.apply(msg)?;
                let stamp = Self::read_depth(r, &result, depth - 1)?;
                node.ops.push((op, stamp));
            }
            if !more {
                return Ok(node);
            }
        }
    }

    /// A timestamp as a calendar sends it: the tree for `msg`, and nothing after.
    pub fn from_calendar(bytes: &[u8], msg: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let stamp = Self::read(&mut r, msg)?;
        if !r.at_end() {
            return Err(bad("more bytes after the end of the tree"));
        }
        Ok(stamp)
    }
}

/// The hash a proof file names for the file it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileHash {
    Sha1,
    Ripemd160,
    Sha256,
}

impl FileHash {
    fn op(self) -> Op {
        match self {
            FileHash::Sha1 => Op::Sha1,
            FileHash::Ripemd160 => Op::Ripemd160,
            FileHash::Sha256 => Op::Sha256,
        }
    }

    pub fn digest_length(self) -> usize {
        if self == FileHash::Sha256 { 32 } else { 20 }
    }
}

/// A proof file: the digest of the file it is about, and the tree from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofFile {
    pub file_hash: FileHash,
    pub digest: Vec<u8>,
    pub timestamp: Timestamp,
}

impl ProofFile {
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = HEADER_MAGIC.to_vec();
        out.push(MAJOR_VERSION);
        out.push(self.file_hash.op().tag());
        out.extend_from_slice(&self.digest);
        self.timestamp.write(&mut out)?;
        Ok(out)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.bytes(HEADER_MAGIC.len()).ok() != Some(HEADER_MAGIC.as_slice()) {
            return Err(Error::Custom("this is not an OpenTimestamps proof file".to_string()));
        }
        let major = r.u8()?;
        if major != MAJOR_VERSION {
            return Err(bad(format!("version {major} proofs are not known to this program")));
        }
        let file_hash = match r.u8()? {
            0x02 => FileHash::Sha1,
            0x03 => FileHash::Ripemd160,
            0x08 => FileHash::Sha256,
            other => return Err(bad(format!("the file's hash is of a kind (0x{other:02x}) a proof may not use"))),
        };
        let digest = r.bytes(file_hash.digest_length())?.to_vec();
        let timestamp = Timestamp::read(&mut r, &digest)?;
        if !r.at_end() {
            return Err(bad("more bytes after the end of the proof"));
        }
        Ok(Self { file_hash, digest, timestamp })
    }

    pub fn attestations(&self) -> Result<Vec<(Vec<u8>, Attestation)>> {
        self.timestamp.attestations(&self.digest)
    }
}

/// The tree over a batch of 32-byte leaves, built as the reference library
/// builds it (`make_merkle_tree` with `cat_sha256`): neighbours are paired,
/// `SHA256(left ‖ right)`, and an odd one out moves up as it is. Returns the
/// root and, for every leaf, the operations that lead from it to the root.
pub fn merkle_paths(leaves: &[[u8; 32]]) -> Result<([u8; 32], Vec<Vec<Op>>)> {
    if leaves.is_empty() {
        return Err(Error::Custom("a batch needs at least one record".to_string()));
    }
    let mut paths: Vec<Vec<Op>> = vec![Vec::new(); leaves.len()];
    // Each entry: the message so far, and the leaves under it.
    let mut level: Vec<([u8; 32], Vec<usize>)> = leaves.iter().enumerate().map(|(i, leaf)| (*leaf, vec![i])).collect();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut pairs = level.chunks_exact(2);
        for pair in &mut pairs {
            let (left, right) = (&pair[0], &pair[1]);
            for &leaf in &left.1 {
                paths[leaf].extend([Op::Append(right.0.to_vec()), Op::Sha256]);
            }
            for &leaf in &right.1 {
                paths[leaf].extend([Op::Prepend(left.0.to_vec()), Op::Sha256]);
            }
            let parent: [u8; 32] = Sha256::new().chain_update(left.0).chain_update(right.0).finalize().into();
            next.push((parent, [left.1.as_slice(), right.1.as_slice()].concat()));
        }
        next.extend(pairs.remainder().iter().cloned());
        level = next;
    }
    Ok((level[0].0, paths))
}

/// A record's leaf in a batch: `SHA256(digest ‖ nonce)`. The nonce is the
/// reference client's habit and ours for the same reason: a proof shows its
/// neighbours' leaves, and without a nonce a neighbour's leaf would be the
/// plain digest of somebody else's record.
pub fn leaf(file_digest: &[u8; 32], nonce: &[u8; 16]) -> [u8; 32] {
    Sha256::new().chain_update(file_digest).chain_update(nonce).finalize().into()
}

/// The proof file of one record of a batch: from the record's digest through
/// its nonce and its path to the root, where `root` holds the attestations.
pub fn record_proof(file_digest: [u8; 32], nonce: [u8; 16], path: &[Op], root: &Timestamp) -> ProofFile {
    let mut ops = vec![Op::Append(nonce.to_vec()), Op::Sha256];
    ops.extend_from_slice(path);
    ProofFile { file_hash: FileHash::Sha256, digest: file_digest.to_vec(), timestamp: Timestamp::chain(&ops, root.clone()) }
}

/// The merkle root a Bitcoin block must have for a Bitcoin attestation on
/// `msg` to hold, written the way block explorers show it.
pub fn bitcoin_merkle_root_hex(msg: &[u8]) -> String {
    hex::encode(msg.iter().rev().copied().collect::<Vec<u8>>())
}

/// Whether a calendar address in a proof is one of the public calendars'.
/// A proof is a file from anywhere, and upgrading it fetches the addresses
/// it names, so only these are fetched (the reference client's whitelist).
pub fn calendar_is_known(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("https://") else { return false };
    let host = rest.strip_suffix('/').unwrap_or(rest);
    [".calendar.opentimestamps.org", ".calendar.eternitywall.com", ".calendar.catallaxy.com"]
        .iter()
        .any(|suffix| host.strip_suffix(suffix).is_some_and(|name| !name.is_empty() && !name.contains('/')))
}

/// The public aggregators a root is sent to (the reference client's defaults).
pub const DEFAULT_AGGREGATORS: [&str; 4] = [
    "https://a.pool.opentimestamps.org",
    "https://b.pool.opentimestamps.org",
    "https://a.pool.eternitywall.com",
    "https://ots.btc.catallaxy.com",
];

/// Reads the format's integers and byte strings.
pub struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, at: 0 }
    }

    pub fn at_end(&self) -> bool {
        self.at == self.buf.len()
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|end| *end <= self.buf.len()).ok_or_else(|| bad("it ends too soon"))?;
        let out = &self.buf[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn varuint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for i in 0..MAX_VARUINT_BYTES {
            let b = self.u8()?;
            value |= u64::from(b & 0x7f) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(bad("a number written in more bytes than a proof may use"))
    }

    fn varbytes(&mut self, max: usize, min: usize) -> Result<Vec<u8>> {
        let len = self.varuint()?;
        if len > max as u64 || len < min as u64 {
            return Err(bad(format!("a field of {len} bytes where {min} to {max} are allowed")));
        }
        Ok(self.bytes(len as usize)?.to_vec())
    }
}

fn write_varuint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let b = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn write_varbytes(out: &mut Vec<u8>, bytes: &[u8]) {
    write_varuint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marigold() -> MarigoldAttestation {
        MarigoldAttestation { network: "testnet-10".into(), lane: "ACME".into(), lane_pk: [7; 32], block: [8; 32], txid: [9; 32] }
    }

    #[test]
    fn a_proof_round_trips_and_keeps_what_it_does_not_know() {
        let mut root = Timestamp::default();
        root.attest(Attestation::Marigold(marigold()));
        root.attest(Attestation::Pending("https://alice.btc.calendar.opentimestamps.org".into()));
        root.attest(Attestation::Unknown { tag: [1; 8], payload: vec![2, 3, 4] });
        root.op(Op::Append(vec![5; 4])).op(Op::Sha256).attest(Attestation::Bitcoin(878_000));
        let proof = record_proof([0xaa; 32], [0xbb; 16], &[Op::Prepend(vec![1; 32]), Op::Sha256], &root);
        let bytes = proof.to_bytes().unwrap();
        assert!(bytes.starts_with(HEADER_MAGIC));
        let back = ProofFile::from_bytes(&bytes).unwrap();
        assert_eq!(back.to_bytes().unwrap(), bytes, "what is read is written back byte for byte");
        let found = back.attestations().unwrap();
        assert_eq!(found.len(), 4);
        assert!(found.iter().any(|(_, a)| *a == Attestation::Marigold(marigold())));
        assert!(found.iter().any(|(_, a)| matches!(a, Attestation::Unknown { tag, .. } if *tag == [1; 8])));
    }

    #[test]
    fn a_marigold_attestation_of_a_later_version_is_kept_as_unknown() {
        let mut payload = marigold().payload();
        payload[0] = 2;
        let mut bytes = Vec::new();
        Attestation::Unknown { tag: TAG_MARIGOLD, payload: payload.clone() }.write(&mut bytes);
        let read = Attestation::read(&mut Reader::new(&bytes)).unwrap();
        assert_eq!(read, Attestation::Unknown { tag: TAG_MARIGOLD, payload });
    }

    /// Long lanes: a ticker with its exchange is read back as the lane it
    /// is; seventeen characters or a stray character is not a lane, and the
    /// attestation is kept as an unknown one.
    #[test]
    fn a_long_lane_tag_is_read_back() {
        let read = |lane: &str| {
            let attestation = MarigoldAttestation { lane: lane.into(), ..marigold() };
            let mut bytes = Vec::new();
            Attestation::Unknown { tag: TAG_MARIGOLD, payload: attestation.payload() }.write(&mut bytes);
            (Attestation::read(&mut Reader::new(&bytes)).unwrap(), attestation)
        };
        for lane in ["0700.HK", "600519.XSHG", "BRK-B", "ABCDEFGH.IJKLMNO"] {
            let (back, attestation) = read(lane);
            assert_eq!(back, Attestation::Marigold(attestation), "{lane}");
        }
        for lane in ["ABCDEFGH.IJKLMNOP", "M&M.NS", "AB CD"] {
            let (back, _) = read(lane);
            assert!(matches!(back, Attestation::Unknown { tag, .. } if tag == TAG_MARIGOLD), "{lane}");
        }
    }

    #[test]
    fn the_batch_tree_is_the_reference_one() {
        // Three leaves: the first two pair up, the third moves up as it is.
        let leaves = [[1u8; 32], [2u8; 32], [3u8; 32]];
        let (root, paths) = merkle_paths(&leaves).unwrap();
        let h = |a: &[u8], b: &[u8]| -> [u8; 32] { Sha256::new().chain_update(a).chain_update(b).finalize().into() };
        assert_eq!(root, h(&h(&leaves[0], &leaves[1]), &leaves[2]));
        for (leaf, path) in leaves.iter().zip(&paths) {
            let end = path.iter().try_fold(leaf.to_vec(), |msg, op| op.apply(&msg)).unwrap();
            assert_eq!(end, root.to_vec(), "every leaf's path ends at the root");
        }
        assert_eq!(paths[2], vec![Op::Prepend(h(&leaves[0], &leaves[1]).to_vec()), Op::Sha256]);
        assert_eq!(merkle_paths(&[[4u8; 32]]).unwrap(), ([4u8; 32], vec![vec![]]));
        assert!(merkle_paths(&[]).is_err());
    }

    #[test]
    fn what_the_reference_library_refuses_is_refused() {
        let good = record_proof([0; 32], [0; 16], &[], &Timestamp { attestations: vec![Attestation::Bitcoin(1)], ops: vec![] });
        let bytes = good.to_bytes().unwrap();
        // Trailing bytes, a wrong magic, an unknown operation, a repeated one.
        assert!(ProofFile::from_bytes(&[bytes.as_slice(), &[0]].concat()).is_err());
        assert!(ProofFile::from_bytes(&bytes[1..]).is_err());
        let head = [HEADER_MAGIC.as_slice(), &[1, 0x08], &[0u8; 32]].concat();
        assert!(ProofFile::from_bytes(&[head.as_slice(), &[0x09]].concat()).is_err());
        let twice = [head.as_slice(), &[0xff, 0x08, 0x00], &TAG_BITCOIN, &[1, 1], &[0x08, 0x00], &TAG_BITCOIN, &[1, 2]].concat();
        assert!(ProofFile::from_bytes(&twice).is_err());
        // An empty tree cannot be written, and a height past the limit is not read.
        assert!(Timestamp::default().write(&mut Vec::new()).is_err());
        let tall = [head.as_slice(), &[0x00], &TAG_BITCOIN, &[5, 0xff, 0xff, 0xff, 0xff, 0x1f]].concat();
        assert!(ProofFile::from_bytes(&tall).is_err());
    }

    #[test]
    fn only_the_public_calendars_are_fetched() {
        assert!(calendar_is_known("https://alice.btc.calendar.opentimestamps.org"));
        assert!(calendar_is_known("https://finney.calendar.eternitywall.com/"));
        assert!(!calendar_is_known("http://alice.btc.calendar.opentimestamps.org"));
        assert!(!calendar_is_known("https://calendar.opentimestamps.org.example.com"));
        assert!(!calendar_is_known("https://.calendar.opentimestamps.org"));
        assert!(!calendar_is_known("https://example.com/x.calendar.opentimestamps.org"));
    }

    #[test]
    fn pruning_drops_the_branches_that_say_nothing() {
        let mut stamp = Timestamp::default();
        stamp.op(Op::Sha256).op(Op::Append(vec![1])).attest(Attestation::Bitcoin(5));
        stamp.op(Op::Append(vec![2])).op(Op::Sha256);
        assert!(!stamp.prune());
        assert_eq!(stamp.ops.len(), 1);
        assert_eq!(bitcoin_merkle_root_hex(&[1, 2, 3]), "030201");
    }
}
