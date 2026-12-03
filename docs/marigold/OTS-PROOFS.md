# Proof files: OpenTimestamps `.ots`, with Marigold's own attestation (2026-12-02)

A company that anchors a batch of records in its lane hands each record's holder one small file, the proof. This page says what that file is. Decided 2026-12-02 (DECISIONS, "Proofs are OpenTimestamps files"): the file is a standard OpenTimestamps proof, the format of [opentimestamps.org](https://opentimestamps.org), and Marigold's anchor is one attestation inside it. The code is `wallet/core/src/ots.rs` (the format), `wallet/core/src/account/lane.rs` (`anchor_and_locate`, `check_anchor`), `wallet/service/src/proof.rs` (reading a proof, checking it and saying what was found, for every front end) and the `lane` command of the terminal wallet.

## Why this format

Before this, the gateway contract left the proof's shape to each integrator, so every integrator would have invented one and every auditor would have needed a tool per company. OpenTimestamps is the one widely used format for exactly this: a file's digest, the steps from it to a root, and statements about when that root existed. Its reference library skips a statement of a kind it does not know and keeps it in the file, so one file can carry Bitcoin's statement, which any OpenTimestamps program checks, and Marigold's, which a Marigold wallet or anyone with an archival node checks.

"OpenTimestamps compliant" is not a certification; there is no standards body, the format is what the reference library reads. What is claimed here is what was tested: files written by `lane stamp` and `lane carry` on testnet-10 were read by python-opentimestamps 0.5.0 and written back byte for byte, and the reference client's `prune` keeps Marigold's attestation unless it is told `--discard unknown`.

## The file

A proof is the reference format without change: the 31-byte header, version 1, the SHA-256 digest of the record, then a tree whose edges are operations on the message so far and whose nodes may hold attestations.

For a record in a batch the tree is a straight line down to the batch's root:

1. `append` a 16-byte random nonce, then `sha256`: the record's leaf. The nonce is the reference client's habit and is kept for its reason: a proof shows its neighbours' leaves, and without a nonce a leaf would be the plain digest of somebody else's record.
2. For each level of the batch's tree, `append` or `prepend` the neighbour and `sha256`. The tree is the reference one (`make_merkle_tree` with `cat_sha256`): neighbours are paired, an odd one out moves up as it is.
3. At the root: the attestations.

Only SHA-256, `append` and `prepend` are written. Every operation of the reference format is read, so a proof made elsewhere opens here.

## Marigold's attestation

Tag `ed0cc514e2c404d0`: eight random bytes drawn once, as every OpenTimestamps tag is. It sits on a 32-byte message and says: this message is a root anchored in a company's lane. Its contents, version 1:

| Field | Bytes | Meaning |
|---|---|---|
| version | 1 | `0x01` |
| network | varbytes | the network's id as the node spells it: `mainnet`, `testnet-10` |
| lane | varbytes | the lane's tag: two to sixteen capitals, digits, dots or hyphens (one to five capitals or digits until long lanes, 2026-12-02) |
| key | 32 | the key the anchor is signed with |
| block | 32 | the block that carries the anchoring transaction |
| transaction | 32 | the anchoring transaction's id |

A program that meets a later version keeps the attestation as an unknown one, untouched; a wallet from before long lanes does the same with a tag longer than five characters or one with a dot in it. The block is named because a node keeps no index of transactions: with the block's hash, any node that still holds the block can show the transaction. The network is named because proofs made on a test network exist before mainnet does, and a verifier has to know which chain to ask.

**Checking it** (`check_anchor`): fetch the block; find the transaction in it; its subnetwork is the lane's; its payload is a version-2 anchor (ANCHORING-GATEWAY.md, "The on-chain encoding") whose root is the attested message; the payload's signature verifies under the key the attestation names. The time attested is the block's own timestamp. The wallet also says whether the block is part of the chain's accepted history and whether it is under the trustees' latest anchor, which makes it final.

**What the attestation does not settle** is whether that key is the lane's registered one. The proof only claims it; the lane registry says. `lane verify <proof> key <hex>` compares it with a key the verifier has from the company, and a wallet that holds the lane's key says so by itself. A lookup in the registry belongs to the verification service (LANE-REGISTRY.md) and is not built.

**An old anchor needs an archival node.** An ordinary node prunes blocks after about a day and a half, and says so when asked for one it no longer holds.

## Bitcoin's attestation, and when it is in the file

Until Marigold's mainnet is live, a date from a test network is a rehearsal's: the chain is mostly mined by the project and its trustees' keys are throwaway ones. So on a test network `lane stamp` also sends the batch's root to the four public OpenTimestamps aggregators (the reference client's defaults), and each answers with a short tree ending in a pending attestation: a calendar's promise that the root will be in a Bitcoin block. A few hours later `lane upgrade <proof>` fetches the finished path and writes it into the file, as any OpenTimestamps program does; only the public calendars' addresses are fetched, the reference client's whitelist. On mainnet the root is not sent unless the word `bitcoin` follows the command (founder, 2026-12-02: once Marigold is live a proof carries Marigold's attestation alone). A calendar learns the root and nothing else, and the root is public on the chain anyway.

This wallet has no Bitcoin node, so it does not check a Bitcoin attestation itself: `lane verify` names the block's height and the merkle root that block must have, and any OpenTimestamps program checks it.

## From a test network to mainnet: `lane carry`

A proof made on testnet-10 names an anchor on a chain that will be switched off. `lane carry <TAG> <proof.ots> ...`, run on mainnet, gathers the roots those proofs' anchors sit on, anchors one root over them in the same lane on this network, and adds to each file the short path to it and a second Marigold attestation. The file then says three things: the root was in the lane on testnet-10 at the time that network recorded, Bitcoin had it by the date its attestation gives, and it is on mainnet since the day it was carried. The file as it was is kept beside it with `.bak` added. Carrying is possible because a proof can always grow: nothing already in it changes.

## The commands

```
lane stamp <TAG> <file> [<file> ...] [bitcoin | no-bitcoin]
lane verify <proof.ots> [<the record>] [key <the lane's key>]
lane upgrade <proof.ots> [<proof.ots> ...]
lane carry <TAG> <proof.ots> [<proof.ots> ...] [bitcoin]
```

`lane stamp` takes a record as a file or as its SHA-256 digest (64 hex characters), makes one anchor for all of them, and writes `<file>.ots` beside each; a proof that is there already is never written over. An anchor's transaction pays two tenths of a coin back to the wallet's own ledger address, so each one costs the network fee and nothing else; the ledger needs about 0.22 to make one. A wallet that holds a lane keeps one coin on the ledger for each lane it has a key for (`LANE_LEDGER_RESERVE_PETALS`): its automatic minting turns into notes only what is above that, so the ledger neither empties between anchors nor grows. One coin is about two hundred and fifty anchors' fees. `mint all`, by hand, still mints all of it.

## Checking a proof in the desktop wallet

Making proofs is a company's work and stays in the terminal wallet. Checking one is for whoever was handed a record and its proof, so the desktop wallet has a "Proof" screen: choose the proof, choose the record, read the answer. The window reads the two files itself and hands the wallet the proof's bytes and the record's SHA-256, so the record never leaves the window. The check is `proof::check` in the wallet service, the same call the terminal's `lane verify` makes, with one difference: the wording. The terminal's reader is an operator and is told lanes, keys and commands; the desktop's reader is told that the record was registered, when, under which name, and whether that is final, and the key is asked for only under Advanced.

A wallet that syncs its own copy of the network keeps about a day and a half of blocks, so it cannot check an older proof; the screen says so and names the way out, which is to open the wallet through a public computer. The project's public node on testnet-10 is an archival one.

## What is not built

- The gateway returning a proof file for a root sent to it (ANCHORING-GATEWAY.md, open item 5): the gateway itself is not built.
- A registry lookup of a lane's key during `lane verify`.
- A Bitcoin check inside the wallet.
- Fetching the finished Bitcoin path from the desktop wallet (`lane upgrade` in the terminal, or any OpenTimestamps program).
