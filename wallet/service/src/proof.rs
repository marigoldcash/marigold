//! Checking a proof file (docs/marigold/OTS-PROOFS.md): the one place that
//! reads a proof, asks the chain about it and says what it found. The
//! terminal's `lane verify` and the desktop's "Proof" screen both show these
//! lines; neither has wording of its own.
//!
//! The terminal's reader is a company's operator, so its lines name lanes,
//! keys and commands. The desktop's reader is whoever was handed a record
//! and its proof, so its lines are everyday ones and the figures stay out
//! unless they are needed to act.

use kaspa_wallet_core::account::lane::{check_anchor, lane_key};
use kaspa_wallet_core::ots::{self, Attestation, FileHash, ProofFile};
use kaspa_wallet_core::wallet::Wallet;
use serde::Serialize;
use std::sync::Arc;

/// How a line is to be shown: green, red, as it is, or dimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Good,
    Bad,
    Plain,
    Hint,
}

/// One line of the answer. A line that belongs to the one before it starts with two spaces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

/// Who reads the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    Terminal,
    Desktop,
}

/// What is asked: a proof, and optionally the record it should be about and
/// the key the company says is its lane's.
pub struct Question<'a> {
    pub proof: &'a [u8],
    /// The proof's file name, for the lines that name it.
    pub proof_name: &'a str,
    /// The record's name and its SHA-256.
    pub record: Option<(&'a str, [u8; 32])>,
    pub expected_key: Option<[u8; 32]>,
    pub front: Front,
}

/// A lane's key as people pass it around: 64 hex characters.
pub fn parse_key(text: &str) -> Option<[u8; 32]> {
    hex::decode(text.trim()).ok().and_then(|bytes| bytes.try_into().ok())
}

fn line(tone: Tone, text: impl Into<String>) -> Line {
    Line { tone, text: text.into() }
}

fn when(time_ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(time_ms as i64)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| format!("{time_ms} ms"))
}

/// Reads the proof and checks it. An error is a proof that could not be read
/// at all; everything else, a record that does not match included, is said
/// in the lines.
pub async fn check(wallet: &Arc<Wallet>, question: Question<'_>) -> Result<Vec<Line>, String> {
    let Question { proof, proof_name, record, expected_key, front } = question;
    let desktop = front == Front::Desktop;
    let proof = ProofFile::from_bytes(proof).map_err(|err| err.to_string())?;
    let mut lines = Vec::new();

    match (&record, proof.file_hash) {
        (Some((name, digest)), FileHash::Sha256) => {
            if digest.as_slice() != proof.digest.as_slice() {
                lines.push(line(Tone::Bad, format!("{name} is NOT the record this proof is about.")));
                lines.push(line(
                    Tone::Plain,
                    "Either the record was changed after the proof was made, or the proof belongs to a different record.",
                ));
                return Ok(lines);
            }
            lines.push(line(Tone::Good, format!("{name} is the record this proof is about.")));
        }
        (Some(_), _) => lines.push(line(
            Tone::Plain,
            "This proof names its record by an older kind of fingerprint, which this wallet does not compute; the record was not compared.",
        )),
        (None, _) if desktop => lines.push(line(Tone::Plain, "No record was chosen, so only the proof itself was checked.")),
        (None, _) => lines.push(line(
            Tone::Plain,
            format!(
                "The record was not given, so it was not compared. The proof is about the record with fingerprint {}.",
                hex::encode(&proof.digest)
            ),
        )),
    }

    let attestations = proof.attestations().map_err(|err| err.to_string())?;
    let has_bitcoin = attestations.iter().any(|(_, a)| matches!(a, Attestation::Bitcoin(_)));
    let pending = attestations.iter().filter(|(_, a)| matches!(a, Attestation::Pending(_))).count();
    let mut pending_said = false;
    let mut unknown_said = false;
    for (msg, attestation) in &attestations {
        match attestation {
            Attestation::Marigold(m) => {
                if !wallet.is_connected() {
                    lines.push(line(
                        Tone::Plain,
                        if desktop {
                            format!(
                                "Marigold: registered under the name {}. The wallet is not connected right now, so this was not checked against the network.",
                                m.lane
                            )
                        } else {
                            format!(
                                "Marigold: anchored in lane {} on {}. Connect ('connect') to check it against the chain.",
                                m.lane, m.network
                            )
                        },
                    ));
                    continue;
                }
                let network_id = wallet.network_id().map_err(|err| err.to_string())?;
                let here = network_id.to_string();
                if m.network != here {
                    // A proof carried from one network to another names both.
                    lines.push(line(
                        Tone::Plain,
                        if desktop {
                            format!(
                                "Marigold ({}): registered there under the name {}. This wallet is on {here}, so that part was not checked.",
                                m.network, m.lane
                            )
                        } else {
                            format!(
                                "Marigold ({}): anchored in lane {}. This wallet is on {here}, so that anchor was not checked.",
                                m.network, m.lane
                            )
                        },
                    ));
                    continue;
                }
                match check_anchor(&wallet.rpc_api(), network_id, m, msg).await {
                    Ok(check) => {
                        let when = when(check.time_ms);
                        lines.push(line(
                            Tone::Good,
                            if desktop {
                                format!("Marigold: registered on {when}, under the name {}.", m.lane)
                            } else {
                                format!("Marigold: anchored in lane {} on {when}.", m.lane)
                            },
                        ));
                        match (check.blue, check.anchored) {
                            (Some(false), _) => lines.push(line(
                                Tone::Bad,
                                if desktop {
                                    "  The network did not keep the block this sits in: do not rely on this date."
                                } else {
                                    "  Its block is not part of the chain's accepted history: do not rely on this date."
                                },
                            )),
                            (_, Some(true)) => lines.push(line(
                                Tone::Plain,
                                if desktop {
                                    "  This is final: it can no longer be changed."
                                } else {
                                    "  Its block is under the trustees' anchor: final."
                                },
                            )),
                            (_, Some(false)) => lines.push(line(
                                Tone::Plain,
                                if desktop {
                                    "  It is very new and becomes final in about a minute. Check again then."
                                } else {
                                    "  Its block is not yet under the trustees' anchor; that takes about a minute."
                                },
                            )),
                            _ => {}
                        }
                        let key_hex = hex::encode(m.lane_pk);
                        let own = lane_key(wallet, &m.lane).await.ok().flatten().map(|k| k.pk);
                        match (expected_key, own) {
                            (Some(expected), _) if expected == m.lane_pk => lines.push(line(
                                Tone::Good,
                                if desktop { "  Signed with the key you entered." } else { "  Signed by the key you gave." },
                            )),
                            (Some(_), _) => lines.push(line(
                                Tone::Bad,
                                if desktop {
                                    format!("  NOT signed with the key you entered. It was signed with {key_hex}.")
                                } else {
                                    format!("  Signed by {key_hex}, which is NOT the key you gave.")
                                },
                            )),
                            (None, Some(own)) if own == m.lane_pk => lines.push(line(
                                Tone::Plain,
                                if desktop {
                                    format!("  Signed with this wallet's own key for {}.", m.lane)
                                } else {
                                    format!("  Signed by this wallet's key for lane {}.", m.lane)
                                },
                            )),
                            _ if desktop => {
                                lines.push(line(Tone::Plain, format!("  The proof says {} made it.", m.lane)));
                                lines.push(line(
                                    Tone::Hint,
                                    format!(
                                        "  To be sure it was them, ask the company for its key, enter it under Advanced and check again. The key in this proof is {key_hex}."
                                    ),
                                ));
                            }
                            _ => {
                                lines.push(line(Tone::Plain, format!("  Signed by the key {key_hex}.")));
                                lines.push(line(
                                    Tone::Hint,
                                    format!(
                                        "  The proof says that is lane {}'s key; compare it with the key the company publishes, or give it after 'key'.",
                                        m.lane
                                    ),
                                ));
                            }
                        }
                    }
                    // Not a fault in the proof: the computer asked no longer has that day.
                    Err(kaspa_wallet_core::error::Error::AnchorBlockNotHeld(block)) if desktop => {
                        lines.push(line(
                            Tone::Plain,
                            format!("Marigold: registered under the name {}, but this could not be checked here.", m.lane),
                        ));
                        lines.push(line(
                            Tone::Hint,
                            "  This proof is older than the day and a half of the network this wallet's connection keeps. Close the wallet, open it with \"A public computer\" chosen, and check again: that one keeps everything.",
                        ));
                        log::info!("proof check: block {block} is not held by the node asked");
                    }
                    Err(err @ kaspa_wallet_core::error::Error::AnchorBlockNotHeld(_)) => {
                        lines.push(line(Tone::Plain, format!("Marigold: could not be checked here: {err}")))
                    }
                    Err(err) => lines.push(line(
                        Tone::Bad,
                        if desktop {
                            format!("Marigold: this proof does not match what the network holds ({err}). Do not rely on it.")
                        } else {
                            format!("Marigold: the anchor did not check out: {err}")
                        },
                    )),
                }
            }
            Attestation::Bitcoin(height) if desktop => {
                lines.push(line(Tone::Plain, format!("Bitcoin: also written into Bitcoin, in its block {height}.")));
                lines.push(line(
                    Tone::Hint,
                    "  This wallet cannot look into Bitcoin itself. Any OpenTimestamps program checks that part (opentimestamps.org).",
                ));
            }
            Attestation::Bitcoin(height) => {
                lines.push(line(
                    Tone::Plain,
                    format!("Bitcoin: block {height}. This wallet has no Bitcoin node to ask; any OpenTimestamps program checks it,"),
                ));
                lines.push(line(
                    Tone::Plain,
                    format!("  or compare that block's merkle root with {}.", ots::bitcoin_merkle_root_hex(msg)),
                ));
            }
            Attestation::Pending(uri) if !has_bitcoin && !pending_said => {
                pending_said = true;
                if desktop {
                    lines.push(line(Tone::Plain, "Bitcoin: on its way."));
                    lines.push(line(
                        Tone::Hint,
                        "  Bitcoin's own date is added within a few hours; whoever gave you the proof can then send you the finished one. The Marigold date does not depend on it.",
                    ));
                } else {
                    lines.push(line(
                        Tone::Plain,
                        if pending == 1 {
                            format!("Bitcoin: on its way, held by {uri}.")
                        } else {
                            format!("Bitcoin: on its way, held by {pending} public calendars.")
                        },
                    ));
                    lines.push(line(
                        Tone::Hint,
                        format!("  'lane upgrade {proof_name}' fetches it once it is written, usually within a few hours."),
                    ));
                }
            }
            Attestation::Pending(_) => {}
            Attestation::Litecoin(_) | Attestation::Ethereum(_) | Attestation::Unknown { .. } if desktop => {
                if !unknown_said {
                    unknown_said = true;
                    lines.push(line(
                        Tone::Hint,
                        "The proof also holds a date of a kind this wallet does not check; it was left as it is.",
                    ));
                }
            }
            Attestation::Litecoin(height) => {
                lines.push(line(Tone::Plain, format!("Litecoin: block {height}; not checked by this wallet.")))
            }
            Attestation::Ethereum(height) => {
                lines.push(line(Tone::Plain, format!("Ethereum: block {height}; not checked by this wallet.")))
            }
            Attestation::Unknown { tag, .. } => lines.push(line(
                Tone::Plain,
                format!("One attestation of a kind this wallet does not know ({}) was left as it is.", hex::encode(tag)),
            )),
        }
    }
    Ok(lines)
}
