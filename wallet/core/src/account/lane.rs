//!
//! The lane registry (docs/marigold/LANE-REGISTRY.md): a company claims a
//! tag of up to sixteen characters, like a ticker symbol with its exchange — its own user-lane subnetwork, where its anchoring
//! transactions live — with one transaction that pays the registration fee
//! to the registry address and carries the claim in its payload. The chain
//! is the registry: the first valid claim of a tag holds it, and anyone
//! with an archival node can list the claims by filtering the registry lane.
//!

use crate::imports::*;
use crate::tx::{Fees, Generator, GeneratorSettings, PaymentDestination, PaymentOutputs, Signer};
use kaspa_addresses::{Address, Prefix};
use kaspa_consensus_core::config::params::ForkActivation;
use kaspa_consensus_core::config::params::Params;
use kaspa_consensus_core::network::NetworkType;
use kaspa_consensus_core::subnets::{
    SUBNETWORK_ID_LANE_REGISTRY, SUBNETWORK_NAMESPACE_LEN, SUBNETWORK_TAG_LEN, SUBNETWORK_WIDE_TAG_LEN, SubnetworkId,
};
use kaspa_hashes::Hash;
use secp256k1::{Keypair, Message, SECP256K1, SecretKey};

/// What a claim costs, in petals: 100 MAGLD (founder, 2026-09-21).
pub const LANE_REGISTRATION_FEE_PETALS: u64 = 100 * 100_000_000;

/// Payload version of a claim of a tag of up to five capitals or digits:
/// 2 carries a five-byte tag; 1, the first testnet claims, a four-byte one.
pub const LANE_CLAIM_VERSION: u8 = 2;

/// Payload version of a claim of any other tag, one longer than five or with
/// a dot or a hyphen in it: a sixteen-byte tag. A tag version 2 can carry is
/// claimed in version 2 and in no other, so that a wallet from before long
/// lanes and one from after read the same holder for every tag both know.
pub const LANE_CLAIM_VERSION_LONG: u8 = 3;

/// The longest label a claim may carry, in bytes.
pub const LANE_LABEL_MAX: usize = 64;

/// Tags that cannot be claimed: the lanes the network itself uses and the
/// registry's own. Nobody else's is reserved: every company, the first
/// integration partner included, claims its lane the same way (founder,
/// 2026-09-22).
pub const RESERVED_TAGS: [&str; 3] = ["POOL", "ANCR", "LANE"];

/// Where the registration fee goes, per network. Testnet: an address of the
/// project's, so claims can be made today; mainnet: set at the parameter
/// freeze (PLAN P9.5).
pub fn registry_address(network: NetworkType) -> Result<Address> {
    match network {
        NetworkType::Testnet => Address::try_from("marigoldtest:qqfc69eulu3v8qamcasxqcx3wxvsfzjkv73fau4exk5kem70nqjsqgm3wm9g8")
            .map_err(|e| Error::Custom(format!("registry address: {e}"))),
        NetworkType::Mainnet => Err(Error::Custom("the mainnet registry address is not set yet".to_string())),
        other => {
            // Development networks: any address of the right prefix will do,
            // the claim is only ever looked at by its own tools.
            let prefix = Prefix::from(other);
            Ok(Address::new(prefix, kaspa_addresses::Version::PubKey, &[0u8; 32]))
        }
    }
}

/// A claim on a lane: the tag (two to sixteen characters, zero-padded), the
/// company's key, a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneClaim {
    pub tag: [u8; SUBNETWORK_TAG_LEN],
    pub pk: [u8; 32],
    pub label: String,
}

/// Which of the chain's lane rules a tag needs before a transaction in its
/// lane is valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneRule {
    /// Up to four bytes: a lane since lanes exist.
    First,
    /// Five bytes: needs wide lanes.
    Wide,
    /// Six to sixteen: needs long lanes.
    Long,
}

impl LaneClaim {
    /// A tag is two to sixteen characters, like a ticker symbol with or
    /// without its exchange (`ACME`, `BRK-B`, `0700.HK`, `600519.XSHG`):
    /// ASCII capitals, digits, the dot and the hyphen, the first a capital or
    /// a digit, and not reserved. Zero-padded to sixteen bytes.
    ///
    /// Two is the fewest because one byte followed by zeros is the shape of
    /// the network's own ids, which consensus accepts from nobody else; a
    /// one-letter ticker is claimed with its exchange (`F.N`). The alphabet
    /// is this wallet's rule and the registry's, not consensus's: the chain
    /// asks only that the bytes after the sixteenth are zero.
    pub fn parse_tag(text: &str) -> Result<[u8; SUBNETWORK_TAG_LEN]> {
        let upper = text.trim().to_ascii_uppercase();
        if !Self::tag_is_well_formed(upper.as_bytes()) {
            // Kept short, and what was typed cut at twenty bytes: the
            // terminal shows a message of up to 160 bytes as it is and
            // replaces a longer one with "That did not work".
            let mut typed = String::new();
            for c in text.trim().chars() {
                if typed.len() + c.len_utf8() > 20 {
                    break;
                }
                typed.push(c);
            }
            let more = if typed.len() < text.trim().len() { "…" } else { "" };
            return Err(Error::Custom(format!(
                "a lane tag is two to sixteen letters, digits, dots or hyphens, starting with a letter or a digit, like ACME or 0700.HK — '{typed}{more}' is not"
            )));
        }
        if RESERVED_TAGS.contains(&upper.as_str()) {
            return Err(Error::Custom(format!("'{upper}' is taken")));
        }
        let mut tag = [0u8; SUBNETWORK_TAG_LEN];
        tag[..upper.len()].copy_from_slice(upper.as_bytes());
        Ok(tag)
    }

    /// The shape and alphabet of a tag, given without its padding.
    fn tag_is_well_formed(tag: &[u8]) -> bool {
        (2..=SUBNETWORK_TAG_LEN).contains(&tag.len())
            && (tag[0].is_ascii_uppercase() || tag[0].is_ascii_digit())
            && tag.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'.' || *b == b'-')
    }

    /// Whether version 2 of the claim payload can carry this tag: up to five
    /// capitals or digits, the whole of what a tag could be before long lanes.
    fn fits_version_2(tag: &[u8]) -> bool {
        tag.len() <= SUBNETWORK_WIDE_TAG_LEN && tag.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    }

    /// The bytes of a tag that are in use, without the padding.
    pub fn used(tag: &[u8; SUBNETWORK_TAG_LEN]) -> &[u8] {
        let end = tag.iter().rposition(|b| *b != 0).map(|i| i + 1).unwrap_or(0);
        &tag[..end]
    }

    /// The lane rule a tag needs: decided by its length alone, since a
    /// shorter tag padded with zeros is a lane under the older rules as well.
    pub fn rule(tag: &[u8; SUBNETWORK_TAG_LEN]) -> LaneRule {
        match Self::used(tag).len() {
            n if n <= SUBNETWORK_NAMESPACE_LEN => LaneRule::First,
            n if n <= SUBNETWORK_WIDE_TAG_LEN => LaneRule::Wide,
            _ => LaneRule::Long,
        }
    }

    /// The switch a tag's lane waits for on a network: none for a tag of up
    /// to four characters.
    pub fn opens_at(tag: &[u8; SUBNETWORK_TAG_LEN], params: &Params) -> Option<ForkActivation> {
        match Self::rule(tag) {
            LaneRule::First => None,
            LaneRule::Wide => Some(params.wide_lanes_activation),
            LaneRule::Long => Some(params.long_lanes_activation),
        }
    }

    /// The lane this claim is for.
    pub fn lane(&self) -> SubnetworkId {
        SubnetworkId::from_tag(Self::used(&self.tag)).expect("a parsed tag is a lane")
    }

    pub fn new(tag: [u8; SUBNETWORK_TAG_LEN], pk: [u8; 32], label: &str) -> Result<Self> {
        let label = label.trim().to_string();
        if label.len() > LANE_LABEL_MAX {
            return Err(Error::Custom(format!("a label is at most {LANE_LABEL_MAX} bytes")));
        }
        if label.contains(|c: char| c.is_control()) {
            return Err(Error::Custom("a label is plain text".to_string()));
        }
        Ok(Self { tag, pk, label })
    }

    pub fn tag_text(&self) -> String {
        String::from_utf8_lossy(Self::used(&self.tag)).to_string()
    }

    /// `version (1) ‖ tag ‖ pk (32) ‖ label length (1) ‖ label`, the tag five
    /// bytes in version 2 and sixteen in version 3, zero-padded in both.
    pub fn encode(&self) -> Vec<u8> {
        let (version, tag_len) = if Self::fits_version_2(Self::used(&self.tag)) {
            (LANE_CLAIM_VERSION, SUBNETWORK_WIDE_TAG_LEN)
        } else {
            (LANE_CLAIM_VERSION_LONG, SUBNETWORK_TAG_LEN)
        };
        let mut out = Vec::with_capacity(1 + tag_len + 33 + self.label.len());
        out.push(version);
        out.extend_from_slice(&self.tag[..tag_len]);
        out.extend_from_slice(&self.pk);
        out.push(self.label.len() as u8);
        out.extend_from_slice(self.label.as_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        // Version 1 carried a four-byte tag, version 2 a five-byte one,
        // version 3 carries sixteen.
        let version = bytes.first().copied();
        let tag_len = match version {
            Some(1) => SUBNETWORK_NAMESPACE_LEN,
            Some(LANE_CLAIM_VERSION) => SUBNETWORK_WIDE_TAG_LEN,
            Some(LANE_CLAIM_VERSION_LONG) => SUBNETWORK_TAG_LEN,
            _ => return Err(Error::Custom("not a lane claim".to_string())),
        };
        let head = 1 + tag_len + 32 + 1;
        if bytes.len() < head {
            return Err(Error::Custom("not a lane claim".to_string()));
        }
        let mut tag = [0u8; SUBNETWORK_TAG_LEN];
        tag[..tag_len].copy_from_slice(&bytes[1..1 + tag_len]);
        let pk: [u8; 32] = bytes[1 + tag_len..1 + tag_len + 32].try_into().unwrap();
        let len = bytes[head - 1] as usize;
        if bytes.len() != head + len || len > LANE_LABEL_MAX {
            return Err(Error::Custom("a lane claim's label does not match its length".to_string()));
        }
        let label = std::str::from_utf8(&bytes[head..]).map_err(|_| Error::Custom("a lane claim's label is not text".to_string()))?;
        let used = Self::used(&tag);
        if !Self::tag_is_well_formed(used) {
            return Err(Error::Custom("a lane claim's tag is not two to sixteen letters, digits, dots or hyphens".to_string()));
        }
        // One encoding for each tag: what version 2 can carry is claimed in
        // version 2 (or 1), everything else in version 3.
        if Self::fits_version_2(used) != (version != Some(LANE_CLAIM_VERSION_LONG)) {
            return Err(Error::Custom("a lane claim's tag does not belong in this version of the claim".to_string()));
        }
        Ok(Self { tag, pk, label: label.to_string() })
    }
}

/// Refuse, with the reason and the score, a tag whose lane is not open on
/// this network yet: a transaction in it would be turned away by every node.
pub async fn ensure_lane_open(wallet: &Arc<Wallet>, tag: &[u8; SUBNETWORK_TAG_LEN]) -> Result<()> {
    let network_id = wallet.network_id()?;
    let Some(activation) = LaneClaim::opens_at(tag, &Params::from(network_id)) else { return Ok(()) };
    let now = wallet.rpc_api().get_server_info().await?.virtual_daa_score;
    if activation.is_active(now) {
        return Ok(());
    }
    Err(Error::Custom(match LaneClaim::rule(tag) {
        LaneRule::Long => format!(
            "lane tags longer than five characters open on this network at DAA score {} — it is {now} now; a tag of up to five can be used today",
            activation.daa_score()
        ),
        _ => format!(
            "five-letter lanes open on this network at DAA score {} — it is {now} now; a tag of up to four letters can be claimed today",
            activation.daa_score()
        ),
    }))
}

/// Make the claim: one transaction in the registry lane paying the fee to
/// the registry address, the claim in its payload. Returns the transaction
/// id, which is the claim's own reference.
pub async fn claim_lane(
    account: Arc<dyn Account>,
    wallet_secret: Secret,
    payment_secret: Option<Secret>,
    claim: &LaneClaim,
) -> Result<Hash> {
    let network_id = account.wallet().network_id()?;
    let network = network_id.network_type();
    let to = registry_address(network)?;
    ensure_lane_open(account.wallet(), &claim.tag).await?;
    let keydata = account.prv_key_data(wallet_secret).await?;
    let signer = Arc::new(Signer::new(account.clone(), keydata, payment_secret));
    let settings = GeneratorSettings::try_new_with_account(
        account.clone(),
        PaymentDestination::PaymentOutputs(PaymentOutputs::from((to, LANE_REGISTRATION_FEE_PETALS))),
        None,
        Fees::SenderPays(0),
        Some(claim.encode()),
    )?
    .with_subnetwork_id(SUBNETWORK_ID_LANE_REGISTRY);
    let generator = Generator::try_new(settings, Some(signer), None)?;
    let mut stream = generator.stream();
    let mut last = None;
    while let Some(transaction) = stream.try_next().await? {
        transaction.try_sign()?;
        last = Some(transaction.try_submit(&account.wallet().rpc_api()).await?);
    }
    last.ok_or_else(|| Error::Custom("the claim produced no transaction".to_string()))
}

/// Payload version of a signed anchor. Version 1 (33 bytes, the root alone)
/// was the gateway contract's first draft; it carries no proof of who wrote
/// it, and a lane is not exclusive at the chain level — anyone can put a
/// transaction in any subnetwork — so from version 2 an anchor is signed by
/// the lane's registered key, and a verifier checks that before the root.
pub const ANCHOR_VERSION: u8 = 2;

/// What a lane's transaction carries: a 32-byte root and the lane key's
/// signature over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorPayload {
    pub root: [u8; 32],
    pub signature: [u8; 64],
}

impl AnchorPayload {
    /// The bytes the lane key signs: a tagged hash of the lane and the root,
    /// so a signature is good for one root in one lane and nothing else.
    fn message(lane: &SubnetworkId, root: &[u8; 32]) -> Message {
        use sha2::Digest;
        let mut hasher = sha2::Sha256::new();
        hasher.update(b"marigold-anchor-v2");
        hasher.update(lane.as_bytes());
        hasher.update(root);
        let digest: [u8; 32] = hasher.finalize().into();
        Message::from_digest(digest)
    }

    pub fn sign(lane_sk: &[u8; 32], lane: &SubnetworkId, root: [u8; 32]) -> Result<Self> {
        let secret_key = SecretKey::from_slice(lane_sk).map_err(|e| Error::Custom(format!("lane key: {e}")))?;
        let keypair = Keypair::from_secret_key(SECP256K1, &secret_key);
        let signature = *keypair.sign_schnorr(Self::message(lane, &root)).as_ref();
        Ok(Self { root, signature })
    }

    /// Whether this anchor, found in `lane`, was signed by the key registered
    /// for that lane.
    pub fn verify(&self, lane: &SubnetworkId, lane_pk: &[u8; 32]) -> Result<()> {
        let pk = secp256k1::XOnlyPublicKey::from_slice(lane_pk)
            .map_err(|_| Error::Custom("the lane's key is not a valid key".to_string()))?;
        let signature = secp256k1::schnorr::Signature::from_slice(&self.signature)
            .map_err(|_| Error::Custom("the anchor's signature is malformed".to_string()))?;
        SECP256K1.verify_schnorr(&signature, &Self::message(lane, &self.root), &pk).map_err(|_| {
            Error::Custom("this anchor was not signed by the lane's registered key — it is not the company's".to_string())
        })
    }

    /// `version (1) ‖ root (32) ‖ signature (64)`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(97);
        out.push(ANCHOR_VERSION);
        out.extend_from_slice(&self.root);
        out.extend_from_slice(&self.signature);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != 97 || bytes[0] != ANCHOR_VERSION {
            return Err(Error::Custom(
                "not a signed anchor (version 2 is 97 bytes; a 33-byte version-1 anchor carries no signature and proves nothing)"
                    .to_string(),
            ));
        }
        Ok(Self { root: bytes[1..33].try_into().unwrap(), signature: bytes[33..].try_into().unwrap() })
    }
}

/// The label under which a lane's key is kept among the wallet's share keys:
/// derived from the vault key like every share key, so it is recoverable from
/// the vault words, and never leaves the wallet.
pub fn lane_key_label(tag: &str) -> String {
    format!("lane:{}", tag.to_ascii_uppercase())
}

/// The wallet's key for `tag`, if it has made one.
pub async fn lane_key(wallet: &Arc<Wallet>, tag: &str) -> Result<Option<crate::storage::notekeys::ShareKeyInfo>> {
    let label = lane_key_label(tag);
    Ok(wallet.store().as_note_key_store()?.share_keys().await?.into_iter().find(|s| s.label == label))
}

/// A key for `tag`, made now if the wallet has none.
pub async fn lane_key_or_new(
    wallet: &Arc<Wallet>,
    wallet_secret: &Secret,
    tag: &str,
) -> Result<crate::storage::notekeys::ShareKeyInfo> {
    if let Some(existing) = lane_key(wallet, tag).await? {
        return Ok(existing);
    }
    wallet.store().as_note_key_store()?.add_share_key(wallet_secret, &lane_key_label(tag)).await
}

/// What stays on the ledger for each lane a wallet holds a key for, when the
/// housekeeping mints the ledger into notes. An anchor is a ledger
/// transaction: it needs [`ANCHOR_SELF_PAYMENT_PETALS`] and its fee on hand,
/// and costs the fee alone (about three thousandths), so one coin is some
/// two hundred and fifty anchors. Without it the housekeeping minted a
/// company's ledger away between two anchors (found 2026-12-02); a ledger
/// left alone altogether would only grow (founder, the same day), so the
/// rule is a fixed amount and everything above it is minted as before.
pub const LANE_LEDGER_RESERVE_PETALS: u64 = 100_000_000;

/// What the housekeeping leaves on this wallet's ledger for anchoring:
/// [`LANE_LEDGER_RESERVE_PETALS`] for each lane it holds a key for, nothing
/// for a wallet with no lane.
pub async fn ledger_reserve_for_lanes(wallet: &Arc<Wallet>) -> Result<u64> {
    let lanes = wallet.store().as_note_key_store()?.share_keys().await?.iter().filter(|key| key.label.starts_with("lane:")).count();
    Ok(LANE_LEDGER_RESERVE_PETALS.saturating_mul(lanes as u64))
}

/// What an anchoring transaction pays itself, so it has an output: two
/// tenths. It was one tenth until 2026-12-02: an output of a tenth weighs
/// the whole storage-mass limit by itself (KIP-9), so no change output could
/// ride beside it, and whatever the transaction's inputs held above the
/// tenth went to the fee. Two tenths leave room for the change.
pub const ANCHOR_SELF_PAYMENT_PETALS: u64 = 20_000_000;

/// Anchor `root` in the lane of `tag`, signed with the wallet's key for that
/// lane: one transaction in the lane's subnetwork, paying two tenths to this
/// wallet's own address plus the network fee. Returns the transaction id,
/// which is what a record holder is given alongside their proof.
pub async fn anchor(
    account: Arc<dyn Account>,
    wallet_secret: Secret,
    payment_secret: Option<Secret>,
    tag: &str,
    root: [u8; 32],
) -> Result<Hash> {
    let parsed = LaneClaim::parse_tag(tag)?;
    let lane = SubnetworkId::from_tag(LaneClaim::used(&parsed)).ok_or_else(|| Error::Custom("not a lane".to_string()))?;
    let wallet = account.wallet();
    ensure_lane_open(wallet, &parsed).await?;
    let key = lane_key(wallet, tag)
        .await?
        .ok_or_else(|| Error::Custom(format!("this wallet has no key for lane {tag}: 'lane key {tag}' makes one")))?;
    let sk = wallet.store().as_note_key_store()?.share_secret(&wallet_secret, key.index).await?;
    let payload = AnchorPayload::sign(&sk, &lane, root)?;
    let to = account.receive_address()?;
    let keydata = account.prv_key_data(wallet_secret).await?;
    let signer = Arc::new(Signer::new(account.clone(), keydata, payment_secret));
    let settings = GeneratorSettings::try_new_with_account(
        account.clone(),
        PaymentDestination::PaymentOutputs(PaymentOutputs::from((to, ANCHOR_SELF_PAYMENT_PETALS))),
        None,
        Fees::SenderPays(0),
        Some(payload.encode()),
    )?
    .with_subnetwork_id(lane);
    let generator = Generator::try_new(settings, Some(signer), None)?;
    let mut stream = generator.stream();
    let mut last = None;
    while let Some(transaction) = stream.try_next().await? {
        transaction.try_sign()?;
        last = Some(transaction.try_submit(&account.wallet().rpc_api()).await?);
    }
    last.ok_or_else(|| Error::Custom("the anchor produced no transaction".to_string()))
}

/// The lane's subnetwork for a tag as text.
pub fn lane_subnetwork(tag: &str) -> Result<SubnetworkId> {
    let parsed = LaneClaim::parse_tag(tag)?;
    SubnetworkId::from_tag(LaneClaim::used(&parsed)).ok_or_else(|| Error::Custom("not a lane".to_string()))
}

/// How long [`anchor_and_locate`] waits for the anchor's block.
const LOCATE_TRIES: usize = 120;

/// Anchor `root` as [`anchor`] does, then find the block that carries the
/// transaction. A node keeps no index of transactions, so a proof names the
/// block (`ots::MarigoldAttestation`), and the block is looked for here,
/// among the blocks that came after the anchor was sent.
pub async fn anchor_and_locate(
    account: Arc<dyn Account>,
    wallet_secret: Secret,
    payment_secret: Option<Secret>,
    tag: &str,
    root: [u8; 32],
) -> Result<(Hash, Hash)> {
    let rpc = account.wallet().rpc_api();
    // Start a few chain blocks back: a block mined beside the tip rather
    // than after it is then still among the ones looked through.
    let mut low = rpc.get_sink().await?.sink;
    for _ in 0..5 {
        match rpc.get_block(low, false).await.ok().and_then(|b| b.verbose_data).map(|v| v.selected_parent_hash) {
            Some(parent) if parent != Hash::default() => low = parent,
            _ => break,
        }
    }
    let txid = anchor(account, wallet_secret, payment_secret, tag, root).await?;
    for _ in 0..LOCATE_TRIES {
        workflow_core::task::sleep(std::time::Duration::from_secs(1)).await;
        let Ok(found) = rpc.get_blocks(Some(low), true, true).await else { continue };
        for block in &found.blocks {
            if block.transactions.iter().any(|tx| rpc_transaction_id(tx) == Some(txid)) {
                return Ok((txid, block.header.hash));
            }
        }
    }
    Err(Error::Custom(format!(
        "the anchor was sent as transaction {txid}, but its block did not show up within two minutes; the root is anchored, the proof files were not written"
    )))
}

fn rpc_transaction_id(tx: &kaspa_rpc_core::RpcTransaction) -> Option<Hash> {
    match &tx.verbose_data {
        Some(verbose) => Some(verbose.transaction_id),
        None => kaspa_consensus_core::tx::Transaction::try_from(tx.clone()).ok().map(|t| t.id()),
    }
}

/// What the chain says about an anchor a proof names.
#[derive(Clone, Debug)]
pub struct AnchorCheck {
    /// The block's time, in milliseconds since 1970: when the root existed at the latest.
    pub time_ms: u64,
    pub daa_score: u64,
    /// Whether the block is part of the chain's accepted history, where the node could say.
    pub blue: Option<bool>,
    /// Whether the block is at or under the trustees' latest anchor, and so final.
    pub anchored: Option<bool>,
}

/// Check a proof's Marigold attestation against the chain: the block it
/// names holds the transaction it names, that transaction is in the lane it
/// names, its payload carries `root`, and the payload is signed by the key
/// the proof names. Whether that key is the lane's registered one is the
/// registry's to say, not this function's.
pub async fn check_anchor(
    rpc: &Arc<DynRpcApi>,
    network_id: NetworkId,
    attestation: &crate::ots::MarigoldAttestation,
    root: &[u8],
) -> Result<AnchorCheck> {
    if attestation.network != network_id.to_string() {
        return Err(Error::Custom(format!(
            "this proof is for {}, and the wallet is on {network_id}: connect to that network to check it",
            attestation.network
        )));
    }
    let root: [u8; 32] =
        root.try_into().map_err(|_| Error::Custom("an anchored root is 32 bytes; this proof attests something else".to_string()))?;
    let lane = lane_subnetwork(&attestation.lane)?;
    let block_hash = Hash::from_bytes(attestation.block);
    let txid = Hash::from_bytes(attestation.txid);
    let block = rpc.get_block(block_hash, true).await.map_err(|_| Error::AnchorBlockNotHeld(block_hash.to_string()))?;
    let tx = block.transactions.iter().find(|tx| rpc_transaction_id(tx) == Some(txid)).ok_or_else(|| {
        Error::Custom(format!("block {block_hash} does not hold transaction {txid}: the proof does not match the chain"))
    })?;
    if tx.subnetwork_id != lane {
        return Err(Error::Custom(format!("transaction {txid} is not in lane {}", attestation.lane)));
    }
    let payload = AnchorPayload::decode(&tx.payload)?;
    if payload.root != root {
        return Err(Error::Custom("the anchor on the chain carries a different root than this proof leads to".to_string()));
    }
    payload.verify(&lane, &attestation.lane_pk)?;
    let blue = rpc.get_current_block_color(block_hash).await.ok().map(|c| c.blue);
    let anchored = rpc
        .get_finality_anchor_status()
        .await
        .ok()
        .filter(|s| s.has_anchor)
        .map(|s| s.latest_anchored_daa_score >= block.header.daa_score);
    Ok(AnchorCheck { time_ms: block.header.timestamp, daa_score: block.header.daa_score, blue, anchored })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_round_trips_and_a_bad_tag_is_refused() {
        let tag = LaneClaim::parse_tag("acme").unwrap();
        assert_eq!(&tag, b"ACME\0\0\0\0\0\0\0\0\0\0\0\0");
        assert_eq!(LaneClaim::rule(&tag), LaneRule::First);
        let wide = LaneClaim::parse_tag("acmex").unwrap();
        assert_eq!(LaneClaim::rule(&wide), LaneRule::Wide);
        assert_eq!(LaneClaim::new(wide, [1u8; 32], "").unwrap().tag_text(), "ACMEX");
        let claim = LaneClaim::new(tag, [7u8; 32], "Acme Ltd").unwrap();
        assert_eq!(claim.lane(), kaspa_consensus_core::subnets::SubnetworkId::from_namespace(*b"ACME"));
        let bytes = claim.encode();
        assert_eq!(bytes[0], 2, "a tag version 2 can carry stays in version 2");
        assert_eq!(bytes.len(), 39 + 8);
        // A version-1 claim, four-byte tag, still decodes.
        let mut v1 = vec![1u8];
        v1.extend_from_slice(b"ACME");
        v1.extend_from_slice(&[7u8; 32]);
        v1.push(8);
        v1.extend_from_slice(b"Acme Ltd");
        assert_eq!(LaneClaim::decode(&v1).unwrap(), claim);
        assert_eq!(LaneClaim::decode(&bytes).unwrap(), claim);
        assert!(LaneClaim::decode(&bytes[..40]).is_err(), "a truncated claim is refused");
        assert!(LaneClaim::parse_tag("pool").is_err(), "the pool's lane is not for claiming");
        assert!(LaneClaim::parse_tag("t360").is_ok(), "nobody's lane is reserved in advance");
        assert!(LaneClaim::parse_tag("").is_err());
        assert!(LaneClaim::new(tag, [0u8; 32], &"x".repeat(65)).is_err());
    }

    /// Long lanes: a ticker with its exchange is a tag, up to sixteen
    /// characters with the dot and the hyphen; one character is not.
    #[test]
    fn a_ticker_with_its_exchange_is_a_tag() {
        use kaspa_consensus_core::config::params::{MAINNET_PARAMS, TESTNET_PARAMS};
        for text in ["0700.HK", "09988.hk", "600519.SS", "000001.SZ", "600519.XSHG", "700.XHKG", "BRK-B", "bp.", "BT-A.L", "F.N", "3M"]
        {
            let tag = LaneClaim::parse_tag(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let claim = LaneClaim::new(tag, [3u8; 32], "A company").unwrap();
            assert_eq!(claim.tag_text(), text.to_ascii_uppercase());
            assert_eq!(claim.lane().tag(), text.to_ascii_uppercase().as_bytes());
            assert_eq!(LaneClaim::decode(&claim.encode()).unwrap(), claim, "{text} round-trips");
        }
        let sixteen = LaneClaim::parse_tag("ABCDEFGH.IJKLMNO").unwrap();
        assert_eq!(LaneClaim::rule(&sixteen), LaneRule::Long);
        assert!(LaneClaim::parse_tag("ABCDEFGH.IJKLMNOP").is_err(), "seventeen is one too many");
        // The refusal is one the terminal shows as it is, whatever was typed.
        for typed in ["ABCDEFGH.IJKLMNOP".to_string(), "X".repeat(300), "é".repeat(40)] {
            let said = LaneClaim::parse_tag(&typed).unwrap_err().to_string();
            assert!(said.len() <= 160, "{} bytes: {said}", said.len());
        }
        assert!(LaneClaim::parse_tag("f").is_err(), "one character is the shape of the network's own ids");
        for bad in [".HK", "-A", "AB CD", "M&M.NS", "BRK/B", "WALMEX*", "ÅB", "AB_C"] {
            assert!(LaneClaim::parse_tag(bad).is_err(), "{bad}");
        }
        assert!(LaneClaim::parse_tag("POOL.X").is_ok(), "only the three tags themselves are reserved");

        // Which switch a tag waits for: its length decides, not its alphabet.
        let short_dotted = LaneClaim::parse_tag("BP.").unwrap();
        assert_eq!(LaneClaim::rule(&short_dotted), LaneRule::First);
        assert!(LaneClaim::opens_at(&short_dotted, &TESTNET_PARAMS).is_none());
        let hk = LaneClaim::parse_tag("0700.HK").unwrap();
        assert_eq!(LaneClaim::rule(&hk), LaneRule::Long);
        assert_eq!(LaneClaim::opens_at(&hk, &TESTNET_PARAMS), Some(TESTNET_PARAMS.long_lanes_activation));
        assert!(LaneClaim::opens_at(&hk, &MAINNET_PARAMS).unwrap().is_active(0), "mainnet has long lanes from its first block");

        // The claim's version follows the tag, and each tag has one encoding.
        let long = LaneClaim::new(hk, [5u8; 32], "Tencent").unwrap();
        let bytes = long.encode();
        assert_eq!(bytes[0], 3);
        assert_eq!(bytes.len(), 1 + 16 + 32 + 1 + 7);
        assert_eq!(LaneClaim::new(short_dotted, [5u8; 32], "").unwrap().encode()[0], 3, "a dot does not fit version 2");
        let mut acme_in_3 = vec![3u8];
        acme_in_3.extend_from_slice(b"ACME\0\0\0\0\0\0\0\0\0\0\0\0");
        acme_in_3.extend_from_slice(&[7u8; 32]);
        acme_in_3.push(0);
        assert!(LaneClaim::decode(&acme_in_3).is_err(), "a tag version 2 can carry is not claimed in version 3");
        let mut dotted_in_2 = vec![2u8];
        dotted_in_2.extend_from_slice(b"BP.\0\0");
        dotted_in_2.extend_from_slice(&[7u8; 32]);
        dotted_in_2.push(0);
        assert!(LaneClaim::decode(&dotted_in_2).is_err(), "version 2 carries capitals and digits only");
        let mut gap = bytes.clone();
        gap[3] = 0;
        assert!(LaneClaim::decode(&gap).is_err(), "a zero inside a tag is not padding");
        let mut one = vec![2u8];
        one.extend_from_slice(b"F\0\0\0\0");
        one.extend_from_slice(&[7u8; 32]);
        one.push(0);
        assert!(LaneClaim::decode(&one).is_err(), "a one-character tag is not a lane");
    }

    /// A signed anchor round-trips, verifies under its lane and key, and
    /// fails under another lane, another key, or a changed root.
    #[test]
    fn an_anchor_is_good_for_one_root_in_one_lane() {
        let sk = [9u8; 32];
        let pk = Keypair::from_secret_key(SECP256K1, &SecretKey::from_slice(&sk).unwrap()).x_only_public_key().0.serialize();
        let lane = SubnetworkId::from_tag(b"ACME").unwrap();
        let root = [0xabu8; 32];
        let anchor = AnchorPayload::sign(&sk, &lane, root).unwrap();
        let bytes = anchor.encode();
        assert_eq!(bytes.len(), 97);
        let back = AnchorPayload::decode(&bytes).unwrap();
        assert_eq!(back, anchor);
        back.verify(&lane, &pk).unwrap();
        assert!(back.verify(&SubnetworkId::from_tag(b"ACMEX").unwrap(), &pk).is_err(), "another lane");
        assert!(back.verify(&lane, &[7u8; 32]).is_err(), "another key");
        let mut other = back;
        other.root[0] ^= 1;
        assert!(other.verify(&lane, &pk).is_err(), "another root");
        let mut v1 = vec![1u8];
        v1.extend_from_slice(&root);
        assert!(AnchorPayload::decode(&v1).is_err(), "an unsigned version-1 anchor is not accepted");
    }
}
