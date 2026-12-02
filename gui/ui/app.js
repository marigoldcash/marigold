const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event.listen;
const $ = (id) => document.getElementById(id);

let opened = null;
let watching = null;
let syncTimer = null;

// A sync of the app's own: say how far it is, every few seconds, until it is done.
async function followSync() {
  try {
    const st = await invoke("sync_state");
    const banner = $("syncing");
    if (st.synced) {
      banner.hidden = true;
      if (st.own_node) { banner.textContent = ""; }
      clearInterval(syncTimer); syncTimer = null;
      return;
    }
    banner.hidden = false;
    banner.textContent = st.own_node
      ? `Your copy of the network is catching up: ${st.headers.toLocaleString()} headers, ${st.blocks.toLocaleString()} blocks so far. Notes work through a public computer meanwhile only if you opened it that way; paying and requesting wait for the sync.`
      : `The node this wallet uses is still catching up (${st.blocks.toLocaleString()} blocks so far); figures may change until it has.`;
  } catch (_) {}
}
function startSyncWatch() {
  if (syncTimer) clearInterval(syncTimer);
  followSync(); syncTimer = setInterval(followSync, 5000);
}

function show(screen) {
  for (const s of document.querySelectorAll(".screen")) s.hidden = s.id !== `screen-${screen}`;
  $("close-wallet").hidden = screen !== "home";
}
$("node").addEventListener("change", () => { $("node-local-hint").hidden = $("node").value !== "local"; });
function tab(name) {
  for (const b of document.querySelectorAll(".tab")) b.classList.toggle("active", b.dataset.tab === name);
  for (const p of document.querySelectorAll(".tab-panel")) p.hidden = p.id !== `tab-${name}`;
  if (name === "balance") refreshBalance();
  if (name === "status") refreshStatus();
  if (name === "backup") refreshBackup(); else stopPairWatch();
}

// The one-time question, once the bot is paired and nothing is backed up yet.
async function offerBackup() {
  try { const st = await invoke("backup_status"); $("offer-backup").hidden = !st.offer; } catch (_) {}
}
$("offer-yes").addEventListener("click", async () => {
  $("offer-error").textContent = ""; $("offer-yes").disabled = true;
  try { await invoke("backup_now"); $("offer-backup").hidden = true; $("say").textContent = "Backed up. The copy of every wallet on this computer stays current by itself while the wallet is open."; }
  catch (e) { $("offer-error").textContent = String(e); }
  $("offer-yes").disabled = false;
});
$("offer-no").addEventListener("click", async () => {
  try { await invoke("backup_decline"); } catch (_) {}
  $("offer-backup").hidden = true; $("say").textContent = "Use the Backup tab later if you change your mind.";
});

// Backup: where it goes, whether it runs by itself, and the bot behind it.
let pairTimer = null;
function stopPairWatch() { if (pairTimer) { clearInterval(pairTimer); pairTimer = null; } }
const when = (secs) => secs ? new Date(secs * 1000).toLocaleString() : "never";
const size = (bytes) => bytes < 1024 ? `${bytes} B` : bytes < 1048576 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1048576).toFixed(1)} MB`;
async function refreshBackup() {
  try {
    const st = await invoke("backup_status");
    $("backup-status").textContent =
      `Backups go to: ${st.destination}\nAutomatic: ${st.automatic}\nLast full copy: ${when(st.checkpoint_at)}${st.checkpoint_at ? ` (${size(st.checkpoint_bytes)})` : ""}\nChange sets since: ${st.deltas}\nLast post: ${when(st.last_post_at)}\nWallets covered: ${st.wallets.length ? st.wallets.join(", ") : "none yet"}`;
    if (document.activeElement !== $("backup-folder")) $("backup-folder").value = st.folder || "";
    $("backup-folder-state").textContent = st.folder ? `Last full copy there: ${when(st.folder_checkpoint_at)}; ${st.folder_deltas} change set(s) since; last written ${when(st.folder_last_post_at)}.` : "";
    $("cover-box").hidden = !st.uncovered.length;
    if (st.uncovered.length) {
      const sel = $("cover-name"); const keep = sel.value;
      sel.innerHTML = st.uncovered.map((n) => `<option>${n}</option>`).join("");
      if (st.uncovered.includes(keep)) sel.value = keep;
    }
    $("offer-backup").hidden = !st.offer;
    $("bot-setup").hidden = st.bot;
    $("bot-pair").hidden = !(st.bot && !st.paired);
    $("backup-actions").hidden = !(st.bot && st.paired);
    if (st.bot && !st.paired) {
      $("pair-code").textContent = st.pairing_code ? `/start ${st.pairing_code}` : "(the code has expired — make a new one)";
      $("bot-repair").hidden = !!st.pairing_code;
      if (!pairTimer) pairTimer = setInterval(refreshBackup, 5000);
    } else stopPairWatch();
    $("backup-toggle").hidden = st.automatic === "not started";
    $("backup-toggle").textContent = st.automatic === "on" ? "Pause automatic backups" : "Resume automatic backups";
    $("backup-toggle").dataset.on = st.automatic === "on" ? "1" : "";
  } catch (e) { $("backup-status").textContent = String(e); }
}
$("backup-now").addEventListener("click", async () => {
  $("backup-error").textContent = ""; $("backup-done").hidden = true; $("backup-now").disabled = true;
  try { const line = await invoke("backup_now"); $("backup-done").textContent = `Telegram backup: ${line}.`; $("backup-done").hidden = false; refreshBackup(); }
  catch (e) { $("backup-error").textContent = String(e); }
  $("backup-now").disabled = false;
});
$("cover-go").addEventListener("click", async () => {
  $("cover-error").textContent = ""; $("cover-go").disabled = true;
  try {
    const name = $("cover-name").value;
    await invoke("backup_cover", { name, words: $("cover-words").value });
    $("cover-words").value = "";
    $("backup-done").textContent = `'${name}' is covered from the next backup on.`; $("backup-done").hidden = false;
    refreshBackup();
  } catch (e) { $("cover-error").textContent = String(e); }
  $("cover-go").disabled = false;
});
$("backup-folder-go").addEventListener("click", async () => {
  $("backup-error").textContent = ""; $("backup-done").hidden = true; $("backup-folder-go").disabled = true;
  try { const line = await invoke("backup_folder", { path: $("backup-folder").value }); $("backup-done").textContent = `Folder backup: ${line}.`; $("backup-done").hidden = false; refreshBackup(); }
  catch (e) { $("backup-error").textContent = String(e); }
  $("backup-folder-go").disabled = false;
});
$("backup-toggle").addEventListener("click", async () => {
  $("backup-error").textContent = "";
  try { await invoke("backup_automatic", { on: !$("backup-toggle").dataset.on }); refreshBackup(); } catch (e) { $("backup-error").textContent = String(e); }
});
$("backup-file").addEventListener("click", async () => {
  $("backup-error").textContent = ""; $("backup-done").hidden = true; $("backup-file").disabled = true;
  try { const path = await invoke("backup_file"); $("backup-done").textContent = `Saved to ${path}. Each wallet opens with its own 24 words.`; $("backup-done").hidden = false; }
  catch (e) { $("backup-error").textContent = String(e); }
  $("backup-file").disabled = false;
});
async function setupBot(token, pin) {
  $("backup-error").textContent = ""; $("bot-setup-go").disabled = true;
  try { await invoke("telegram_setup", { token, pin }); $("bot-token").value = ""; $("bot-pin").value = ""; refreshBackup(); }
  catch (e) { $("backup-error").textContent = String(e); }
  $("bot-setup-go").disabled = false;
}
$("bot-setup-go").addEventListener("click", () => setupBot($("bot-token").value, $("bot-pin").value));
$("bot-repair").addEventListener("click", () => {
  // A new code needs the token and PIN again: back to the setup fields.
  $("bot-pair").hidden = true; $("bot-setup").hidden = false;
});

// Restore from Telegram: token and words first, then the forward.
let restoringTg = false;
$("go-restore-tg").addEventListener("click", () => {
  $("rt-error").textContent = ""; $("rt-done").hidden = true; $("rt-progress").hidden = true; $("rt-progress").textContent = "";
  show("restore-tg");
});
$("rt-back").addEventListener("click", () => { if (!restoringTg) show("open"); });
$("go-restore-dir").addEventListener("click", () => { $("rd-error").textContent = ""; $("rd-done").hidden = true; show("restore-dir"); });
$("rd-back").addEventListener("click", () => show("open"));
$("rd-start").addEventListener("click", async () => {
  $("rd-error").textContent = ""; $("rd-done").hidden = true; $("rd-start").disabled = true;
  try {
    const line = await invoke("restore_folder", { path: $("rd-path").value, words: $("rd-words").value, name: $("rd-name").value });
    $("rd-words").value = ""; $("rd-done").textContent = line; $("rd-done").hidden = false;
    await loadWallets();
  } catch (e) { $("rd-error").textContent = String(e); }
  $("rd-start").disabled = false;
});
$("rt-start").addEventListener("click", async () => {
  $("rt-error").textContent = ""; $("rt-done").hidden = true; $("rt-start").disabled = true; restoringTg = true;
  $("rt-progress").hidden = false; $("rt-progress").textContent = "Waiting for the parts you forward to the bot (up to ten minutes)…";
  try {
    const line = await invoke("restore_telegram", { token: $("rt-token").value, words: $("rt-words").value, name: $("rt-name").value });
    $("rt-token").value = ""; $("rt-words").value = "";
    $("rt-done").textContent = line; $("rt-done").hidden = false;
    await loadWallets();
  } catch (e) { $("rt-error").textContent = String(e); }
  restoringTg = false; $("rt-start").disabled = false;
});
async function refreshBalance() {
  try {
    $("balance").textContent = await invoke("balance");
    $("history").textContent = await invoke("history");
  } catch (e) { $("balance").textContent = String(e); }
}
async function refreshStatus() {
  try { $("status").textContent = await invoke("status"); } catch (e) { $("status").textContent = String(e); }
  try {
    const m = await invoke("machine");
    $("machine").textContent = `Memory: ${m.memory}\n${m.mining}`;
    $("mine-note").textContent = m.can_mine ? "Mining pays to this wallet's ledger address and starts only once the sync is complete." : "Mining needs a network running on this computer or a sync of your own: through a public computer, its operator would see where your rewards go.";
    const mining = !/^Not mining/.test(m.mining);
    $("mine-start").hidden = !m.can_mine || mining; $("mine-stop").hidden = !m.can_mine || !mining;
  } catch (e) { $("machine").textContent = String(e); }
}
$("mine-start").addEventListener("click", async () => {
  $("mine-error").textContent = "";
  try { $("machine").textContent = await invoke("mine", { action: "start" }); setTimeout(refreshStatus, 3000); } catch (e) { $("mine-error").textContent = String(e); }
});
$("mine-stop").addEventListener("click", async () => {
  $("mine-error").textContent = "";
  try { await invoke("mine", { action: "stop" }); refreshStatus(); } catch (e) { $("mine-error").textContent = String(e); }
});
async function copy(text, button, done) {
  try { await navigator.clipboard.writeText(text); button.textContent = done; setTimeout(() => (button.textContent = button.dataset.label), 1500); }
  catch (_) { button.textContent = "Select it and copy"; }
}

async function loadWallets(select_filename) {
  try {
    const list = await invoke("wallets");
    const select = $("wallet-list");
    select.innerHTML = "";
    for (const w of list) {
      const o = document.createElement("option");
      o.value = w.filename; o.textContent = w.title === w.filename ? w.filename : `${w.title} (${w.filename})`;
      select.appendChild(o);
    }
    if (select_filename) select.value = select_filename;
    $("open-error").textContent = list.length ? "" : "No wallet on this machine yet — create one below.";
  } catch (e) { $("open-error").textContent = String(e); }
}
async function init() {
  $("version").textContent = "v" + (await invoke("version"));
  checkUpdate();
  await loadWallets();
  // The "program already running on this computer" choice shows only when
  // there is one, and is then the choice made for you (founder, 2026-10-11).
  try {
    if (await invoke("local_program_present")) {
      const opt = $("node").querySelector('option[value="local"]');
      opt.hidden = false; $("node").value = "local"; $("node-local-hint").hidden = false;
    }
  } catch (_) {}
  await listen("say", (event) => {
    $("say").textContent = event.payload;
    if (restoringTg) $("rt-progress").textContent += `\n${event.payload}`;
  });
  show("open");
}

// Create or restore a wallet.
let restoring = false;
function showCreate(restore) {
  restoring = restore;
  $("create-title").textContent = restore ? "Restore a wallet" : "Create a wallet";
  $("create").textContent = restore ? "Restore" : "Create";
  $("create-words-label").hidden = !restore; $("restore-hint").hidden = !restore;
  $("create-error").textContent = ""; $("create-password").value = ""; $("create-password2").value = ""; $("create-words").value = "";
  show("create");
}
$("go-create").addEventListener("click", () => showCreate(false));
$("go-restore").addEventListener("click", () => showCreate(true));
$("create-back").addEventListener("click", () => show("open"));
$("create").addEventListener("click", async () => {
  $("create-error").textContent = "";
  if ($("create-password").value !== $("create-password2").value) { $("create-error").textContent = "The two passwords differ."; return; }
  $("create").disabled = true;
  try {
    const made = await invoke("create_wallet", { name: $("create-name").value, password: $("create-password").value, words: restoring ? $("create-words").value : null, allowEmpty: $("create-nopass").checked });
    await loadWallets(made.filename);
    if (restoring) { show("open"); }
    else {
      madeWords = made.words.split(" ");
      const ol = $("words"); ol.innerHTML = "";
      for (const w of madeWords) { const li = document.createElement("li"); li.textContent = w; ol.appendChild(li); }
      $("words").hidden = false; $("words-done").hidden = false; $("words-check").hidden = true; $("check-error").textContent = "";
      show("words");
    }
  } catch (e) { $("create-error").textContent = String(e); }
  $("create").disabled = false;
});
// Two words from the paper, at random, before the wallet is used: a
// transcription error found now costs a minute; at recovery it costs
// everything. The list is hidden while asking, and comes back on request.
let madeWords = [], checkAt = [];
$("words-done").addEventListener("click", () => {
  const a = Math.floor(Math.random() * 24); const b = (a + 1 + Math.floor(Math.random() * 23)) % 24;
  checkAt = [Math.min(a, b), Math.max(a, b)];
  $("check-n1").textContent = checkAt[0] + 1; $("check-n2").textContent = checkAt[1] + 1;
  $("check-w1").value = ""; $("check-w2").value = ""; $("check-error").textContent = "";
  $("words").hidden = true; $("words-done").hidden = true; $("words-check").hidden = false; $("check-w1").focus();
});
$("words-show-again").addEventListener("click", () => {
  $("words").hidden = false; $("words-done").hidden = false; $("words-check").hidden = true;
});
$("check-words").addEventListener("click", () => {
  const given = [$("check-w1").value, $("check-w2").value].map(w => w.trim().toLowerCase());
  const wrong = checkAt.findIndex((i, k) => given[k] !== madeWords[i]);
  if (wrong >= 0) { $("check-error").textContent = `That is not word ${checkAt[wrong] + 1}. Check the paper, or show the words again.`; return; }
  madeWords = []; $("words").innerHTML = ""; $("words-check").hidden = true; show("open");
});

$("open").addEventListener("click", async () => {
  const button = $("open");
  button.disabled = true; $("open-error").textContent = "";
  $("say").textContent = $("node").value === "own" ? "Starting the sync here…" : "Connecting…";
  try {
    opened = await invoke("open", { wallet: $("wallet-list").value, password: $("password").value, node: $("node").value });
    $("password").value = "";
    $("context").textContent = `${opened.wallet} · ${opened.network} · ${opened.access}`;
    $("say").textContent = "";
    show("home"); tab("balance"); startSyncWatch(); offerBackup();
  } catch (e) { $("open-error").textContent = String(e); $("say").textContent = ""; }
  button.disabled = false;
});
$("password").addEventListener("keydown", (e) => { if (e.key === "Enter") $("open").click(); });

for (const b of document.querySelectorAll(".tab")) b.addEventListener("click", () => tab(b.dataset.tab));

// A pasted code: the app says what it is before anything happens.
let pasted = null;
$("pay-code").addEventListener("input", async () => {
  const code = $("pay-code").value.trim();
  $("pay-done").hidden = true; $("take-done").hidden = true; $("pay-error").textContent = "";
  $("pay").hidden = true; $("take").hidden = true; $("pay-choose").hidden = true; $("pay-kind").textContent = ""; $("pay-amount").textContent = "";
  pasted = null;
  if (!code) return;
  try {
    const c = await invoke("classify", { code });
    pasted = c;
    if (c.kind === "request") {
      if (c.amount) { $("pay-amount").textContent = `${c.amount} ${opened.ticker}`; $("pay-kind").textContent = "A request for payment."; }
      else { $("pay-kind").textContent = "A request for payment that lets you choose the amount."; $("pay-choose").hidden = false; }
      $("pay").hidden = false;
    } else if (c.kind === "handover" || c.kind === "note") {
      $("pay-kind").textContent = c.kind === "note" ? "A single note handed to you." : "Notes handed to you. Taking them makes them yours alone.";
      $("take").hidden = false;
    } else if (c.kind === "receipt") {
      $("pay-kind").textContent = "A receipt for a payment somebody made. There is nothing to pay here.";
    } else {
      $("pay-error").textContent = "That is not a Marigold code.";
    }
  } catch (e) { $("pay-error").textContent = String(e); }
});
$("pay").addEventListener("click", async () => {
  $("pay").disabled = true; $("pay-error").textContent = "";
  try {
    const paid = await invoke("pay", { code: $("pay-code").value.trim(), amount: $("pay-chosen").value });
    $("pay-summary").textContent = `${paid.value} ${opened.ticker} in ${paid.notes} note(s), fee ${paid.fee} ${opened.ticker}.`;
    $("receipt").value = paid.receipt;
    $("pay-done").hidden = false; $("pay").hidden = true; $("pay-choose").hidden = true;
    $("pay-code").value = ""; $("pay-amount").textContent = ""; $("pay-kind").textContent = ""; $("pay-chosen").value = "";
    refreshBalance();
  } catch (e) { $("pay-error").textContent = String(e); }
  $("pay").disabled = false;
});
$("take").addEventListener("click", async () => {
  $("take").disabled = true; $("pay-error").textContent = "";
  try {
    const line = await invoke("take", { code: $("pay-code").value.trim() });
    $("take-done").textContent = line; $("take-done").hidden = false; $("take").hidden = true;
    $("pay-code").value = ""; $("pay-kind").textContent = "";
    refreshBalance();
  } catch (e) { $("pay-error").textContent = String(e); }
  $("take").disabled = false;
});
// Check a proof: the window reads the two files; only the small proof and the
// record's fingerprint go to the wallet, never the record.
function toBase64(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(text);
}
function toHex(buffer) { return Array.from(new Uint8Array(buffer), (b) => b.toString(16).padStart(2, "0")).join(""); }
for (const id of ["proof-file", "proof-record", "proof-key"]) $(id).addEventListener("input", () => { $("proof-result").hidden = true; $("proof-error").textContent = ""; });
$("proof-check").addEventListener("click", async () => {
  const proofFile = $("proof-file").files[0], recordFile = $("proof-record").files[0];
  $("proof-error").textContent = ""; $("proof-result").hidden = true; $("proof-result").replaceChildren();
  if (!proofFile) { $("proof-error").textContent = "Choose the proof first: the file whose name ends in .ots."; return; }
  if (proofFile.size > 1048576) { $("proof-error").textContent = "That file is too large to be a proof. A proof is a small file whose name ends in .ots; the record goes in the second box."; return; }
  $("proof-check").disabled = true; $("proof-check").textContent = "Checking…";
  try {
    const args = { proof: toBase64(new Uint8Array(await proofFile.arrayBuffer())), proofName: proofFile.name, recordName: null, recordSha256: null, record: null, key: $("proof-key").value.trim() || null };
    if (recordFile) {
      args.recordName = recordFile.name;
      const bytes = await recordFile.arrayBuffer();
      if (window.crypto && window.crypto.subtle) args.recordSha256 = toHex(await window.crypto.subtle.digest("SHA-256", bytes));
      else args.record = toBase64(new Uint8Array(bytes));
    }
    const lines = await invoke("check_proof", args);
    for (const line of lines) {
      const p = document.createElement("p");
      p.className = line.tone + (line.text.startsWith("  ") ? " sub" : "");
      p.textContent = line.text.trim();
      $("proof-result").append(p);
    }
    $("proof-result").hidden = false;
  } catch (e) { $("proof-error").textContent = String(e); }
  $("proof-check").disabled = false; $("proof-check").textContent = "Check";
});
$("copy-receipt").dataset.label = "Copy the receipt";
$("copy-receipt").addEventListener("click", () => copy($("receipt").value, $("copy-receipt"), "Copied"));

// Give: notes as a code, like cash.
$("give").addEventListener("click", async () => {
  $("give").disabled = true; $("give-error").textContent = "";
  try {
    const locked = $("give-key").value.trim() !== "";
    const g = await invoke("give", { amount: $("give-amount").value, key: $("give-key").value, minutes: Number($("give-minutes").value) });
    $("give-summary").textContent = `${g.value} ${opened.ticker} in ${g.notes} note(s), fee ${g.fee} ${opened.ticker}.` + (locked ? " Only the key's holder can take it, within the time you chose; then it comes back to you." : "");
    $("give-qr").src = g.qr; $("give-code").value = g.code; $("give-done").hidden = false;
    $("give-amount").value = "";
    refreshBalance();
  } catch (e) { $("give-error").textContent = String(e); }
  $("give").disabled = false;
});
$("give-key").addEventListener("input", () => { $("give-minutes-label").hidden = $("give-key").value.trim() === ""; });
$("share-key").addEventListener("click", async () => {
  try {
    const k = await invoke("share_key");
    $("share-qr").src = k.qr; $("share-code").value = k.code; $("share-done").hidden = false;
  } catch (e) { $("request-error").textContent = String(e); }
});
$("copy-share").dataset.label = "Copy the key";
$("copy-share").addEventListener("click", () => copy($("share-code").value, $("copy-share"), "Copied"));
$("copy-give").dataset.label = "Copy the code";
$("copy-give").addEventListener("click", () => copy($("give-code").value, $("copy-give"), "Copied"));

// Request: make the code, show it as a QR, and watch until it is paid.
$("request").addEventListener("click", async () => {
  $("request").disabled = true; $("request-error").textContent = ""; $("request-paid").hidden = true;
  try {
    const r = await invoke("request", { amount: $("request-amount").value });
    $("request-qr").src = r.qr; $("request-code").value = r.code;
    $("request-done").hidden = false;
    $("request-watch").textContent = r.amount ? `Watching for ${r.amount} ${opened.ticker}…` : "Watching for the payment…";
    watch(r.code);
  } catch (e) { $("request-error").textContent = String(e); }
  $("request").disabled = false;
});
$("copy-request").dataset.label = "Copy the code";
$("copy-request").addEventListener("click", () => copy($("request-code").value, $("copy-request"), "Copied"));

async function watch(code) {
  watching = code;
  while (watching === code) {
    let result = null;
    try { result = await invoke("wait_request", { code, seconds: 25 }); } catch (e) { $("request-error").textContent = String(e); return; }
    if (watching !== code) return;
    if (result) {
      $("request-paid").textContent = result; $("request-paid").hidden = false;
      $("request-watch").textContent = "";
      watching = null;
      refreshBalance();
      return;
    }
  }
}

$("show-words").addEventListener("click", async () => {
  if (!$("words-again").hidden) { hideWords(); return; }
  $("words-error").textContent = "";
  try {
    const text = await invoke("words", { password: $("words-password").value });
    $("words-password").value = "";
    const ol = $("words-again"); ol.innerHTML = "";
    for (const w of text.split(" ")) { const li = document.createElement("li"); li.textContent = w; ol.appendChild(li); }
    ol.hidden = false; $("show-words").textContent = "Hide my 24 words";
  } catch (e) { $("words-error").textContent = String(e); }
});
function hideWords() { $("words-again").innerHTML = ""; $("words-again").hidden = true; $("show-words").textContent = "Show my 24 words"; }
$("close-wallet").addEventListener("click", hideWords);
$("close-wallet").addEventListener("click", async () => {
  watching = null; stopPairWatch(); if (syncTimer) { clearInterval(syncTimer); syncTimer = null; } $("syncing").hidden = true;
  await invoke("close");
  opened = null; $("context").textContent = "";
  show("open");
});

init();

// The app updates itself: the site's update document is signed with the
// project's key; a newer version shows the banner, and "Update now" downloads,
// installs and restarts. A check that fails — no network, no document yet —
// shows nothing; the daily notice in the terminal wallet covers that case.
async function checkUpdate() {
  try {
    const info = await invoke("check_update");
    if (!info) return;
    $("update-version").textContent = info.version;
    $("update-banner").hidden = false;
  } catch (_) {}
}
$("update-go").addEventListener("click", async () => {
  $("update-error").textContent = ""; $("update-go").disabled = true;
  $("update-progress").hidden = false; $("update-progress").textContent = "Downloading…";
  try { await invoke("install_update"); }
  catch (e) { $("update-error").textContent = String(e); $("update-go").disabled = false; $("update-progress").hidden = true; }
});
listen("update-progress", (e) => {
  const { got, total } = e.payload || {};
  const mb = (n) => (n / 1048576).toFixed(1) + " MB";
  $("update-progress").textContent = total ? `${mb(got)} of ${mb(total)} (${Math.floor(got * 100 / total)}%)` : `${mb(got)} so far`;
});
