use crate::imports::*;
use kaspa_wallet_core::account::lane::{
    ANCHOR_SELF_PAYMENT_PETALS, LANE_REGISTRATION_FEE_PETALS, LaneClaim, anchor, claim_lane, lane_key, lane_key_or_new,
    registry_address,
};

#[derive(Default, Handler)]
#[help("Claim a lane of your own on the chain, for anchoring your records")]
pub struct Lane;

impl Lane {
    async fn main(self: Arc<Self>, ctx: &Arc<dyn Context>, argv: Vec<String>, _cmd: &str) -> Result<()> {
        let ctx = ctx.clone().downcast_arc::<KaspaCli>()?;
        let ticker = ctx.ticker();
        match argv.first().map(|s| s.as_str()) {
            Some("claim") => self.claim(&ctx, &argv[1..]).await,
            Some("key") => self.key(&ctx, &argv[1..]).await,
            Some("anchor") => self.anchor(&ctx, &argv[1..]).await,
            #[cfg(not(target_arch = "wasm32"))]
            Some("stamp") => self.stamp(&ctx, &argv[1..]).await,
            #[cfg(not(target_arch = "wasm32"))]
            Some("verify") => self.verify(&ctx, &argv[1..]).await,
            #[cfg(not(target_arch = "wasm32"))]
            Some("upgrade") => self.upgrade(&ctx, &argv[1..]).await,
            #[cfg(not(target_arch = "wasm32"))]
            Some("carry") => self.carry(&ctx, &argv[1..]).await,
            _ => {
                tprintln!(ctx, "");
                tpara!(
                    ctx,
                    "A lane is a company's own corner of the chain: a tag of up to five letters or digits, like a ticker symbol, under which its anchoring transactions live, so anyone can find and verify them. Claiming one costs {} {ticker}, paid to the registry once; the first valid claim of a tag holds it. See marigold.cash for what a lane is for and what verification takes.",
                    sompi_to_kaspa_string(LANE_REGISTRATION_FEE_PETALS)
                );
                tprintln!(ctx, "");
                tprintln!(ctx, "  lane claim <TAG> <key> [label]   claim a tag, e.g. lane claim ACME 8f3a…c1 \"Acme Ltd\"");
                tprintln!(
                    ctx,
                    "{}",
                    crate::ui::dim(
                        "  <key> is your company's public key, 64 hex characters: the key your anchors will be attributed to."
                    )
                );
                tprintln!(ctx, "  lane key <TAG>                   this wallet's key for a lane, made if it has none");
                tprintln!(ctx, "  lane anchor <TAG> <root>         put one 32-byte root on the chain, signed with the lane's key");
                tprintln!(ctx, "  lane stamp <TAG> <file> ...      anchor a batch of records and write a proof file beside each");
                tprintln!(ctx, "  lane verify <proof.ots> [file]   check a proof file against the chain");
                tprintln!(ctx, "  lane upgrade <proof.ots> ...     fetch the Bitcoin date a proof is still waiting for");
                tprintln!(
                    ctx,
                    "  lane carry <TAG> <proof.ots> ... anchor existing proofs on this network too, e.g. a test network's on mainnet"
                );
                tprintln!(ctx, "");
                Ok(())
            }
        }
    }

    async fn claim(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        let ticker = ctx.ticker();
        let Some(tag_text) = argv.first() else {
            tprintln!(ctx, "usage: lane claim <TAG> [label], or lane claim <TAG> <64 hex characters> [label]");
            return Ok(());
        };
        ctx.node_ready_for_notes().await?;
        let tag = LaneClaim::parse_tag(tag_text)?;
        // The key: one given as 64 hex characters, or the wallet's own for
        // this lane, made now if it has none.
        let given: Option<[u8; 32]> = argv.get(1).and_then(|k| hex::decode(k.trim()).ok()).and_then(|b| b.try_into().ok());
        let (pk, key_text, label) = match given {
            Some(pk) => (pk, argv[1].clone(), argv[2..].join(" ")),
            None => {
                let (wallet_secret, _) = ctx.ask_wallet_secret_for_tidying(None).await?;
                let key = lane_key_or_new(&ctx.wallet(), &wallet_secret, tag_text).await?;
                (key.pk, hex::encode(key.pk), argv[1..].join(" "))
            }
        };
        let key = &key_text;
        let claim = LaneClaim::new(tag, pk, &label)?;
        let account = ctx.ledger_account().await?;
        let network_id = ctx.wallet().network_id()?;
        let network = network_id.network_type();
        let to = registry_address(network)?;
        // Said before the money question: a five-letter tag is refused for
        // its own reason until wide lanes are active on this network.
        if LaneClaim::needs_wide_lanes(&claim.tag) {
            let activation = kaspa_consensus_core::config::params::Params::from(network_id).wide_lanes_activation;
            let now = ctx.wallet().rpc_api().get_server_info().await?.virtual_daa_score;
            if !activation.is_active(now) {
                tprintln!(
                    ctx,
                    "{}",
                    style(format!(
                        "Five-letter lanes open on this network at DAA score {} (it is {} now, about {} away). A tag of up to four letters can be claimed today.",
                        activation.daa_score().separated_string(),
                        now.separated_string(),
                        crate::cli::humanised_wait(activation.daa_score().saturating_sub(now) as f64 / kaspa_consensus_core::config::params::Params::from(network_id).bps() as f64)
                    ))
                    .yellow()
                );
                return Ok(());
            }
        }
        let mature = account.balance().map(|b| b.mature).unwrap_or(0);
        if mature < LANE_REGISTRATION_FEE_PETALS {
            tprintln!(
                ctx,
                "{}",
                style(format!(
                    "Claiming a lane costs {} {ticker} from the ledger, and the ledger holds {} {ticker}. Mining, or 'redeem' from notes, puts coins on the ledger.",
                    sompi_to_kaspa_string(LANE_REGISTRATION_FEE_PETALS),
                    crate::ui::ledger_amount(mature)
                ))
                .yellow()
            );
            return Ok(());
        }
        tprintln!(ctx, "");
        tprintln!(
            ctx,
            "Claiming lane {} for key …{}{}.",
            claim.tag_text(),
            &key[key.len().saturating_sub(8)..],
            if label.is_empty() { String::new() } else { format!(" ({label})") }
        );
        tprintln!(
            ctx,
            "Registration: {} {ticker}, paid once to the registry at …{}, plus the network fee.",
            sompi_to_kaspa_string(LANE_REGISTRATION_FEE_PETALS),
            &to.to_string()[to.to_string().len() - 8..]
        );
        tprintln!(
            ctx,
            "{}",
            crate::ui::dim(
                "The first valid claim of a tag holds it; a tag already claimed by someone else is theirs, and the fee is not returned."
            )
        );
        let answer = ctx.term().ask(false, "Claim it? [y/N]: ").await?.trim().to_lowercase();
        if !answer.starts_with('y') {
            tprintln!(ctx, "Nothing claimed.");
            return Ok(());
        }
        let (wallet_secret, payment_secret) = ctx.ask_wallet_secret(Some(&account)).await?;
        let tx = claim_lane(account, wallet_secret, payment_secret, &claim).await?;
        ctx.record("paid", LANE_REGISTRATION_FEE_PETALS, 0, format!("lane {} claimed", claim.tag_text()), tx.to_string());
        tprintln!(ctx, "");
        tprintln!(ctx, "{}", style(format!("Lane {} claimed. Transaction {tx}.", claim.tag_text())).green());
        tpara!(
            ctx,
            "Keep the transaction id: it is the reference for your claim. Your anchoring transactions go in the lane tagged {}; marigold.cash explains the encoding verifiers rely on.",
            claim.tag_text()
        );
        tprintln!(ctx, "");
        Ok(())
    }

    async fn key(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        let Some(tag_text) = argv.first() else {
            tprintln!(ctx, "usage: lane key <TAG>");
            return Ok(());
        };
        LaneClaim::parse_tag(tag_text)?;
        let existing = lane_key(&ctx.wallet(), tag_text).await?;
        let key = match existing {
            Some(key) => key,
            None => {
                let (wallet_secret, _) = ctx.ask_wallet_secret_for_tidying(None).await?;
                let key = lane_key_or_new(&ctx.wallet(), &wallet_secret, tag_text).await?;
                tprintln!(ctx, "");
                tprintln!(
                    ctx,
                    "Made a key for lane {}. It lives with this wallet's notes and is recovered with the wallet's 24 words.",
                    tag_text.to_ascii_uppercase()
                );
                key
            }
        };
        tprintln!(ctx, "");
        tprintln!(ctx, "Lane {}: key {}", tag_text.to_ascii_uppercase(), hex::encode(key.pk));
        tprintln!(
            ctx,
            "{}",
            crate::ui::dim("'lane claim' registers it; 'lane anchor' signs with it. The secret never leaves the wallet.")
        );
        tprintln!(ctx, "");
        Ok(())
    }

    async fn anchor(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        let ticker = ctx.ticker();
        let (Some(tag_text), Some(root_hex)) = (argv.first(), argv.get(1)) else {
            tprintln!(ctx, "usage: lane anchor <TAG> <root: 64 hex characters>");
            return Ok(());
        };
        ctx.node_ready_for_notes().await?;
        LaneClaim::parse_tag(tag_text)?;
        let root: [u8; 32] = hex::decode(root_hex.trim())
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| Error::custom("the root is 64 hex characters (a 32-byte fingerprint)"))?;
        if lane_key(&ctx.wallet(), tag_text).await?.is_none() {
            tprintln!(
                ctx,
                "This wallet has no key for lane {}: 'lane key {}' makes one, and 'lane claim' registers it.",
                tag_text.to_ascii_uppercase(),
                tag_text.to_ascii_uppercase()
            );
            return Ok(());
        }
        let account = ctx.ledger_account().await?;
        let mature = account.balance().map(|b| b.mature).unwrap_or(0);
        // The tenth it pays itself, plus room for the network fee.
        let needed = ANCHOR_SELF_PAYMENT_PETALS + 2_000_000;
        if mature < needed {
            tprintln!(
                ctx,
                "{}",
                style(format!(
                    "An anchor needs a little on the ledger for its own transaction (about {} {ticker}); the ledger holds {} {ticker}.",
                    sompi_to_kaspa_string(needed),
                    crate::ui::ledger_amount(mature)
                ))
                .yellow()
            );
            return Ok(());
        }
        let (wallet_secret, payment_secret) = ctx.ask_wallet_secret_for_tidying(Some(&account)).await?;
        let tx = anchor(account, wallet_secret, payment_secret, tag_text, root).await?;
        ctx.record("anchored", 0, 0, format!("lane {}", tag_text.to_ascii_uppercase()), tx.to_string());
        tprintln!(ctx, "");
        tprintln!(ctx, "{}", style(format!("Anchored in lane {}. Transaction {tx}.", tag_text.to_ascii_uppercase())).green());
        tpara!(
            ctx,
            "Give whoever holds the records this transaction id with their record and its proof. Anyone can check it against an archival node: the transaction is in your lane, its payload carries this root, and it is signed by your lane's key."
        );
        tprintln!(ctx, "");
        Ok(())
    }

    /// `lane stamp <TAG> <file or digest> ... [bitcoin | no-bitcoin]`: one
    /// anchor for a batch of records, and an OpenTimestamps proof file beside
    /// each (docs/marigold/OTS-PROOFS.md).
    #[cfg(not(target_arch = "wasm32"))]
    async fn stamp(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        use kaspa_wallet_core::account::lane::anchor_and_locate;
        use kaspa_wallet_core::ots::{self, Attestation, MarigoldAttestation, Timestamp};
        let ticker = ctx.ticker();
        let Some(tag_text) = argv.first() else {
            tprintln!(ctx, "usage: lane stamp <TAG> <file> [<file> ...]");
            tprintln!(
                ctx,
                "{}",
                crate::ui::dim("A record can also be given as its SHA-256 digest, 64 hex characters, in place of a file.")
            );
            return Ok(());
        };
        let tag = tag_text.to_ascii_uppercase();
        LaneClaim::parse_tag(tag_text)?;
        let network_id = ctx.wallet().network_id()?;
        // Until Marigold's own network is live its dates are a rehearsal's,
        // so on a test network every root is sent to the public
        // OpenTimestamps calendars as well, for a date from Bitcoin; on
        // mainnet only when asked (founder, 2026-12-02).
        let mut bitcoin = !matches!(NetworkType::from(network_id), NetworkType::Mainnet);
        // What is stamped: (digest, where its proof goes, what to call it).
        let mut records: Vec<([u8; 32], std::path::PathBuf, String)> = Vec::new();
        for word in &argv[1..] {
            match word.as_str() {
                "bitcoin" => bitcoin = true,
                "no-bitcoin" => bitcoin = false,
                word => {
                    let as_digest: Option<[u8; 32]> =
                        (word.len() == 64).then(|| hex::decode(word).ok()).flatten().and_then(|b| b.try_into().ok());
                    let (digest, out) = match as_digest {
                        Some(digest) => (digest, std::path::PathBuf::from(format!("{}.ots", word.to_ascii_lowercase()))),
                        None => {
                            let path = std::path::Path::new(word);
                            if !path.is_file() {
                                tprintln!(ctx, "'{word}' is neither a file here nor a 64-character digest. Nothing was anchored.");
                                return Ok(());
                            }
                            (sha256_of_file(path)?, std::path::PathBuf::from(format!("{word}.ots")))
                        }
                    };
                    if out.exists() {
                        tprintln!(
                            ctx,
                            "{} is there already. Move it away first; a proof is never written over. Nothing was anchored.",
                            out.display()
                        );
                        return Ok(());
                    }
                    records.push((digest, out, word.to_string()));
                }
            }
        }
        if records.is_empty() {
            tprintln!(ctx, "Name at least one record: lane stamp {tag} <file> [<file> ...]");
            return Ok(());
        }
        ctx.node_ready_for_notes().await?;
        let Some(key) = lane_key(&ctx.wallet(), tag_text).await? else {
            tprintln!(ctx, "This wallet has no key for lane {tag}: 'lane key {tag}' makes one, and 'lane claim' registers it.");
            return Ok(());
        };
        let account = ctx.ledger_account().await?;
        let mature = account.balance().map(|b| b.mature).unwrap_or(0);
        let needed = ANCHOR_SELF_PAYMENT_PETALS + 2_000_000;
        if mature < needed {
            tprintln!(
                ctx,
                "{}",
                style(format!(
                    "An anchor needs a little on the ledger for its own transaction (about {} {ticker}); the ledger holds {} {ticker}.",
                    sompi_to_kaspa_string(needed),
                    crate::ui::ledger_amount(mature)
                ))
                .yellow()
            );
            return Ok(());
        }
        let nonces: Vec<[u8; 16]> = records.iter().map(|_| rand::random()).collect();
        let leaves: Vec<[u8; 32]> = records.iter().zip(&nonces).map(|((digest, _, _), nonce)| ots::leaf(digest, nonce)).collect();
        let (root, paths) = ots::merkle_paths(&leaves)?;
        let (wallet_secret, payment_secret) = ctx.ask_wallet_secret_for_tidying(Some(&account)).await?;
        tprintln!(ctx, "Anchoring {} record(s) in lane {tag}…", records.len());
        let (txid, block) = anchor_and_locate(account, wallet_secret, payment_secret, tag_text, root).await?;
        ctx.record("anchored", 0, 0, format!("lane {tag}, {} record(s)", records.len()), txid.to_string());
        let mut at_root = Timestamp::default();
        at_root.attest(Attestation::Marigold(MarigoldAttestation {
            network: network_id.to_string(),
            lane: tag.clone(),
            lane_pk: key.pk,
            block: block.as_bytes(),
            txid: txid.as_bytes(),
        }));
        let mut calendars = 0;
        if bitcoin {
            let (stamp, answered) = calendar_submit(&root).await;
            calendars = answered;
            at_root.merge(stamp);
        }
        for (((digest, out, _), nonce), path) in records.iter().zip(&nonces).zip(&paths) {
            let bytes = ots::record_proof(*digest, *nonce, path, &at_root).to_bytes()?;
            write_new(out, &bytes)?;
        }
        tprintln!(ctx, "");
        tprintln!(ctx, "{}", style(format!("Anchored in lane {tag}. Transaction {txid}.")).green());
        match records.as_slice() {
            [(_, out, _)] => tprintln!(ctx, "The proof is {}.", out.display()),
            many => tprintln!(ctx, "{} proof files written, each beside its record with .ots added to the name.", many.len()),
        }
        if bitcoin && calendars > 0 {
            tpara!(
                ctx,
                "The root also went to {calendars} public OpenTimestamps calendar(s), for a date from Bitcoin. That date takes a few hours to be \
                written; 'lane upgrade <proof.ots>' fetches it into the proof then, and any OpenTimestamps program does the same."
            );
        } else if bitcoin {
            tprintln!(ctx, "{}", style("No OpenTimestamps calendar answered, so these proofs carry the Marigold date only.").yellow());
        }
        tpara!(
            ctx,
            "Give each record's holder the record and its proof file. 'lane verify <proof.ots>' checks one against the chain, and so can anyone \
            with an archival node."
        );
        tprintln!(ctx, "");
        Ok(())
    }

    /// `lane verify <proof.ots> [record] [key <64 hex>]`.
    #[cfg(not(target_arch = "wasm32"))]
    async fn verify(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        use kaspa_wallet_core::account::lane::check_anchor;
        use kaspa_wallet_core::ots::{self, Attestation, FileHash, ProofFile};
        let Some(proof_path) = argv.first() else {
            tprintln!(ctx, "usage: lane verify <proof.ots> [the record it is about] [key <the lane's key, 64 hex characters>]");
            return Ok(());
        };
        let bytes = std::fs::read(proof_path).map_err(|e| Error::custom(format!("cannot read {proof_path}: {e}")))?;
        let proof = ProofFile::from_bytes(&bytes)?;
        let mut record: Option<String> = None;
        let mut expected_key: Option<[u8; 32]> = None;
        let mut words = argv[1..].iter();
        while let Some(word) = words.next() {
            if word == "key" {
                expected_key = words.next().and_then(|k| hex::decode(k.trim()).ok()).and_then(|b| b.try_into().ok());
                if expected_key.is_none() {
                    tprintln!(ctx, "After 'key' comes the lane's key, 64 hex characters.");
                    return Ok(());
                }
            } else {
                record = Some(word.clone());
            }
        }
        // The record beside the proof, if nobody named one.
        let record =
            record.or_else(|| proof_path.strip_suffix(".ots").filter(|p| std::path::Path::new(p).is_file()).map(String::from));
        tprintln!(ctx, "");
        match (&record, proof.file_hash) {
            (Some(path), FileHash::Sha256) => {
                if sha256_of_file(std::path::Path::new(path))?.as_slice() != proof.digest.as_slice() {
                    tprintln!(
                        ctx,
                        "{}",
                        style(format!("{path} is NOT the record this proof is about: its fingerprint differs.")).red()
                    );
                    tprintln!(ctx, "");
                    return Ok(());
                }
                tprintln!(ctx, "{}", style(format!("{path} is the record this proof is about.")).green());
            }
            (Some(_), _) => tprintln!(
                ctx,
                "This proof names its record by an older kind of fingerprint, which this wallet does not compute; the record was not compared."
            ),
            (None, _) => tprintln!(
                ctx,
                "The record was not given, so it was not compared. The proof is about the record with fingerprint {}.",
                hex::encode(&proof.digest)
            ),
        }
        let attestations = proof.attestations()?;
        let has_bitcoin = attestations.iter().any(|(_, a)| matches!(a, Attestation::Bitcoin(_)));
        let pending = attestations.iter().filter(|(_, a)| matches!(a, Attestation::Pending(_))).count();
        let mut pending_said = false;
        for (msg, attestation) in &attestations {
            match attestation {
                Attestation::Marigold(m) => {
                    if !ctx.wallet().is_connected() {
                        tprintln!(
                            ctx,
                            "Marigold: anchored in lane {} on {}. Connect ('connect') to check it against the chain.",
                            m.lane,
                            m.network
                        );
                        continue;
                    }
                    let here = ctx.wallet().network_id()?.to_string();
                    if m.network != here {
                        // A proof carried from one network to another names both.
                        tprintln!(
                            ctx,
                            "Marigold ({}): anchored in lane {}. This wallet is on {here}, so that anchor was not checked.",
                            m.network,
                            m.lane
                        );
                        continue;
                    }
                    match check_anchor(&ctx.wallet().rpc_api(), ctx.wallet().network_id()?, m, msg).await {
                        Ok(check) => {
                            let when = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(check.time_ms as i64)
                                .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
                                .unwrap_or_else(|| format!("{} ms", check.time_ms));
                            tprintln!(ctx, "{}", style(format!("Marigold: anchored in lane {} on {when}.", m.lane)).green());
                            match (check.blue, check.anchored) {
                                (Some(false), _) => tprintln!(
                                    ctx,
                                    "{}",
                                    style("  Its block is not part of the chain's accepted history: do not rely on this date.").red()
                                ),
                                (_, Some(true)) => tprintln!(ctx, "  Its block is under the trustees' anchor: final."),
                                (_, Some(false)) => {
                                    tprintln!(ctx, "  Its block is not yet under the trustees' anchor; that takes about a minute.")
                                }
                                _ => {}
                            }
                            let key_hex = hex::encode(m.lane_pk);
                            let own = lane_key(&ctx.wallet(), &m.lane).await.ok().flatten().map(|k| k.pk);
                            match (expected_key, own) {
                                (Some(expected), _) if expected == m.lane_pk => tprintln!(ctx, "  Signed by the key you gave."),
                                (Some(_), _) => {
                                    tprintln!(ctx, "{}", style(format!("  Signed by {key_hex}, which is NOT the key you gave.")).red())
                                }
                                (None, Some(own)) if own == m.lane_pk => {
                                    tprintln!(ctx, "  Signed by this wallet's key for lane {}.", m.lane)
                                }
                                _ => {
                                    tprintln!(ctx, "  Signed by the key {key_hex}.");
                                    tprintln!(
                                        ctx,
                                        "{}",
                                        crate::ui::dim(format!(
                                            "  The proof says that is lane {}'s key; compare it with the key the company publishes, or give it after 'key'.",
                                            m.lane
                                        ))
                                    );
                                }
                            }
                        }
                        Err(err) => tprintln!(ctx, "{}", style(format!("Marigold: the anchor did not check out: {err}")).red()),
                    }
                }
                Attestation::Bitcoin(height) => {
                    tprintln!(
                        ctx,
                        "Bitcoin: block {height}. This wallet has no Bitcoin node to ask; any OpenTimestamps program checks it,"
                    );
                    tprintln!(ctx, "  or compare that block's merkle root with {}.", ots::bitcoin_merkle_root_hex(msg));
                }
                Attestation::Pending(uri) if !has_bitcoin && !pending_said => {
                    pending_said = true;
                    if pending == 1 {
                        tprintln!(ctx, "Bitcoin: on its way, held by {uri}.");
                    } else {
                        tprintln!(ctx, "Bitcoin: on its way, held by {pending} public calendars.");
                    }
                    tprintln!(
                        ctx,
                        "{}",
                        crate::ui::dim(format!(
                            "  'lane upgrade {proof_path}' fetches it once it is written, usually within a few hours."
                        ))
                    );
                }
                Attestation::Pending(_) => {}
                Attestation::Litecoin(height) => tprintln!(ctx, "Litecoin: block {height}; not checked by this wallet."),
                Attestation::Ethereum(height) => tprintln!(ctx, "Ethereum: block {height}; not checked by this wallet."),
                Attestation::Unknown { tag, .. } => {
                    tprintln!(ctx, "One attestation of a kind this wallet does not know ({}) was left as it is.", hex::encode(tag))
                }
            }
        }
        tprintln!(ctx, "");
        Ok(())
    }

    /// `lane carry <TAG> <proof.ots> ... [bitcoin]`: anchor the roots of
    /// existing proofs again, on the network this wallet is on, and add that
    /// anchor to each proof. It is how proofs made on a test network come
    /// to mainnet: the old attestation stays in the file, the new one says
    /// the same root is on this chain since today.
    #[cfg(not(target_arch = "wasm32"))]
    async fn carry(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        use kaspa_wallet_core::account::lane::anchor_and_locate;
        use kaspa_wallet_core::ots::{self, Attestation, MarigoldAttestation, ProofFile, Timestamp};
        let ticker = ctx.ticker();
        let Some(tag_text) = argv.first() else {
            tprintln!(ctx, "usage: lane carry <TAG> <proof.ots> [<proof.ots> ...]");
            return Ok(());
        };
        let tag = tag_text.to_ascii_uppercase();
        LaneClaim::parse_tag(tag_text)?;
        let network_id = ctx.wallet().network_id()?;
        let here = network_id.to_string();
        let mut bitcoin = false;
        let mut proofs: Vec<(String, ProofFile)> = Vec::new();
        // The roots to carry: every message an anchor of this lane sits on,
        // in any of the proofs, that is not anchored on this network yet.
        let mut roots: std::collections::BTreeSet<[u8; 32]> = Default::default();
        for word in &argv[1..] {
            if word == "bitcoin" {
                bitcoin = true;
                continue;
            }
            let bytes = std::fs::read(word).map_err(|e| Error::custom(format!("cannot read {word}: {e}")))?;
            let proof = ProofFile::from_bytes(&bytes)?;
            let found = proof.attestations()?;
            let of_lane = |a: &Attestation, network: Option<&str>| matches!(a, Attestation::Marigold(m) if m.lane == tag && network.is_none_or(|n| m.network == n));
            if !found.iter().any(|(_, a)| of_lane(a, None)) {
                tprintln!(ctx, "{word} has no anchor of lane {tag} in it. Nothing was anchored.");
                return Ok(());
            }
            for (msg, a) in &found {
                let here_already = found.iter().any(|(other, b)| other == msg && of_lane(b, Some(&here)));
                if let (true, false, Ok(root)) = (of_lane(a, None), here_already, <[u8; 32]>::try_from(msg.as_slice())) {
                    roots.insert(root);
                }
            }
            proofs.push((word.clone(), proof));
        }
        if proofs.is_empty() {
            tprintln!(ctx, "Name at least one proof: lane carry {tag} <proof.ots> [<proof.ots> ...]");
            return Ok(());
        }
        if roots.is_empty() {
            tprintln!(ctx, "These proofs are anchored on {here} already; there is nothing to carry.");
            return Ok(());
        }
        ctx.node_ready_for_notes().await?;
        let Some(key) = lane_key(&ctx.wallet(), tag_text).await? else {
            tprintln!(ctx, "This wallet has no key for lane {tag}: 'lane key {tag}' makes one, and 'lane claim' registers it.");
            return Ok(());
        };
        let account = ctx.ledger_account().await?;
        let needed = ANCHOR_SELF_PAYMENT_PETALS + 2_000_000;
        let mature = account.balance().map(|b| b.mature).unwrap_or(0);
        if mature < needed {
            tprintln!(
                ctx,
                "{}",
                style(format!(
                    "An anchor needs a little on the ledger for its own transaction (about {} {ticker}); the ledger holds {} {ticker}.",
                    sompi_to_kaspa_string(needed),
                    crate::ui::ledger_amount(mature)
                ))
                .yellow()
            );
            return Ok(());
        }
        let leaves: Vec<[u8; 32]> = roots.into_iter().collect();
        let (root, paths) = ots::merkle_paths(&leaves)?;
        let (wallet_secret, payment_secret) = ctx.ask_wallet_secret_for_tidying(Some(&account)).await?;
        tprintln!(ctx, "Anchoring {} earlier root(s) in lane {tag} on {here}…", leaves.len());
        let (txid, block) = anchor_and_locate(account, wallet_secret, payment_secret, tag_text, root).await?;
        ctx.record("anchored", 0, 0, format!("lane {tag}, {} earlier root(s) carried", leaves.len()), txid.to_string());
        let mut at_root = Timestamp::default();
        at_root.attest(Attestation::Marigold(MarigoldAttestation {
            network: here.clone(),
            lane: tag.clone(),
            lane_pk: key.pk,
            block: block.as_bytes(),
            txid: txid.as_bytes(),
        }));
        if bitcoin {
            at_root.merge(calendar_submit(&root).await.0);
        }
        for (path, mut proof) in proofs {
            let digest = proof.digest.clone();
            proof.timestamp.walk_mut(&digest, &mut |msg, node| {
                if let Some(at) = leaves.iter().position(|leaf| leaf.as_slice() == msg)
                    && node.attestations.iter().any(|a| matches!(a, Attestation::Marigold(m) if m.lane == tag))
                {
                    node.merge(Timestamp::chain(&paths[at], at_root.clone()));
                }
            })?;
            replace_keeping_a_copy(&path, &proof.to_bytes()?)?;
        }
        tprintln!(ctx, "");
        tprintln!(ctx, "{}", style(format!("Carried to {here}, lane {tag}. Transaction {txid}.")).green());
        tpara!(
            ctx,
            "Each proof now names this anchor beside the ones it had; the file as it was is kept under the same name with .bak added. \
            Hand the holders the new files."
        );
        tprintln!(ctx, "");
        Ok(())
    }

    /// `lane upgrade <proof.ots> ...`: ask the calendars a proof names for
    /// the Bitcoin attestation they promised, and write it into the proof.
    #[cfg(not(target_arch = "wasm32"))]
    async fn upgrade(&self, ctx: &Arc<KaspaCli>, argv: &[String]) -> Result<()> {
        use kaspa_wallet_core::ots::{self, Attestation, ProofFile, Timestamp};
        if argv.is_empty() {
            tprintln!(ctx, "usage: lane upgrade <proof.ots> [<proof.ots> ...]");
            return Ok(());
        }
        let client = calendar_client();
        // One answer per (calendar, message): the proofs of a batch share a root.
        let mut fetched: std::collections::HashMap<(String, Vec<u8>), Option<Timestamp>> = Default::default();
        for path in argv {
            let bytes = std::fs::read(path).map_err(|e| Error::custom(format!("cannot read {path}: {e}")))?;
            let mut proof = ProofFile::from_bytes(&bytes)?;
            let pending: Vec<(Vec<u8>, String)> = proof
                .attestations()?
                .into_iter()
                .filter_map(|(msg, a)| match a {
                    Attestation::Pending(uri) => Some((msg, uri)),
                    _ => None,
                })
                .collect();
            if pending.is_empty() {
                tprintln!(ctx, "{path}: nothing is waiting; the proof is complete.");
                continue;
            }
            let mut waiting = 0;
            let mut skipped = 0;
            for (msg, uri) in &pending {
                if !ots::calendar_is_known(uri) {
                    skipped += 1;
                    continue;
                }
                let key = (uri.clone(), msg.clone());
                if !fetched.contains_key(&key) {
                    fetched.insert(key.clone(), calendar_fetch(&client, uri, msg).await);
                }
                if fetched[&key].is_none() {
                    waiting += 1;
                }
            }
            let mut gained = 0;
            let digest = proof.digest.clone();
            proof.timestamp.walk_mut(&digest, &mut |msg, node| {
                for attestation in node.attestations.clone() {
                    let Attestation::Pending(uri) = &attestation else { continue };
                    let Some(Some(stamp)) = fetched.get(&(uri.clone(), msg.to_vec())) else { continue };
                    let complete = stamp
                        .attestations(msg)
                        .map(|all| all.iter().any(|(_, a)| matches!(a, Attestation::Bitcoin(_))))
                        .unwrap_or(false);
                    node.merge(stamp.clone());
                    if complete {
                        // The promise is kept; the proof no longer needs the calendar.
                        node.attestations.retain(|a| *a != attestation);
                        gained += 1;
                    }
                }
            })?;
            if gained > 0 {
                replace_keeping_a_copy(path, &proof.to_bytes()?)?;
                tprintln!(
                    ctx,
                    "{}",
                    style(format!("{path}: the Bitcoin date is in. The proof as it was is kept as {path}.bak.")).green()
                );
            } else if waiting > 0 {
                tprintln!(ctx, "{path}: Bitcoin has not written it yet. Try again in an hour or two.");
            }
            if skipped > 0 {
                tprintln!(
                    ctx,
                    "{path}: {skipped} calendar address(es) in this proof are not among the public calendars and were not asked."
                );
            }
        }
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sha256_of_file(path: &std::path::Path) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| Error::custom(format!("cannot read {}: {e}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(|e| Error::custom(format!("cannot read {}: {e}", path.display())))?;
        if n == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buf[..n]);
    }
}

/// Writes a proof that is not there yet; one that is there is never replaced.
#[cfg(not(target_arch = "wasm32"))]
fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| Error::custom(format!("cannot write {}: {e}", path.display())))?;
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|e| Error::custom(format!("cannot write {}: {e}", path.display())))
}

/// Puts a changed proof in place of the one it grew from. The first version
/// ever replaced stays beside it as `.bak`, as the reference client does it.
#[cfg(not(target_arch = "wasm32"))]
fn replace_keeping_a_copy(path: &str, bytes: &[u8]) -> Result<()> {
    let backup = format!("{path}.bak");
    if !std::path::Path::new(&backup).exists() {
        std::fs::copy(path, &backup).map_err(|e| Error::custom(format!("cannot keep a copy as {backup}: {e}")))?;
    }
    let tmp = format!("{path}.new");
    std::fs::write(&tmp, bytes).map_err(|e| Error::custom(format!("cannot write {tmp}: {e}")))?;
    std::fs::rename(&tmp, path).map_err(|e| Error::custom(format!("cannot put the new proof in place: {e}")))
}

/// What a calendar may send back, at most (the reference client's limit).
#[cfg(not(target_arch = "wasm32"))]
const MAX_CALENDAR_RESPONSE: usize = 10_000;

#[cfg(not(target_arch = "wasm32"))]
fn calendar_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("marigold-cli/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Sends a root to the public OpenTimestamps aggregators. What comes back
/// from each is a short tree ending in a calendar's promise of a Bitcoin
/// attestation; the answers are merged, and the count says how many came.
#[cfg(not(target_arch = "wasm32"))]
async fn calendar_submit(root: &[u8; 32]) -> (kaspa_wallet_core::ots::Timestamp, usize) {
    use kaspa_wallet_core::ots::{DEFAULT_AGGREGATORS, Timestamp};
    let client = calendar_client();
    let asks = DEFAULT_AGGREGATORS.iter().map(|url| {
        let client = client.clone();
        async move {
            let response = client
                .post(format!("{url}/digest"))
                .header("Accept", "application/vnd.opentimestamps.v1")
                .body(root.to_vec())
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let bytes = response.bytes().await.ok()?;
            if bytes.len() > MAX_CALENDAR_RESPONSE {
                return None;
            }
            Timestamp::from_calendar(&bytes, root).ok()
        }
    });
    let mut merged = Timestamp::default();
    let mut answered = 0;
    for stamp in futures::future::join_all(asks).await.into_iter().flatten() {
        merged.merge(stamp);
        answered += 1;
    }
    (merged, answered)
}

/// Asks a calendar for the rest of the tree from `msg`. `None` while the
/// calendar has nothing more than its promise.
#[cfg(not(target_arch = "wasm32"))]
async fn calendar_fetch(client: &reqwest::Client, uri: &str, msg: &[u8]) -> Option<kaspa_wallet_core::ots::Timestamp> {
    let url = format!("{}/timestamp/{}", uri.trim_end_matches('/'), hex::encode(msg));
    let response = client.get(url).header("Accept", "application/vnd.opentimestamps.v1").send().await.ok()?.error_for_status().ok()?;
    let bytes = response.bytes().await.ok()?;
    if bytes.len() > MAX_CALENDAR_RESPONSE {
        return None;
    }
    kaspa_wallet_core::ots::Timestamp::from_calendar(&bytes, msg).ok()
}
