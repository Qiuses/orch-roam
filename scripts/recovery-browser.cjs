// Exercise the actual desktop HTML and event handlers in a fresh Chrome profile.
// Only the Tauri IPC boundary is replaced. No credentials or network needed.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const {spawnSync} = require("node:child_process");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "orch-browser-"));

function fixture() {
  const state = {attempts:0, opened:false};
  window.fixture = state;
  window.addEventListener("error", e => document.body.dataset.failure = e.message);
  window.__TAURI__ = {core:{invoke:async (command, args) => {
    if (command === "get_status") return {
      mounted:state.attempts < 2, accounts:[], hosts:[], sub_harnesses:[],
      dirty_files:["[fixture/work] memory/events.jsonl"],
      capsules:[{slug:"work",skill_name:"orch-work",is_default:true,account_id:"oauth:demo",
        dirty_count:1,repo_name:"fixture/work",role:"core",size_human:"23 KB"}]
    };
    if (command === "leave_guest") {
      if (!args.pushToCloud || args.cleanChatMode !== "keep" ||
          args.accountTokens["oauth:demo"] !== "fixture") throw Error("Unexpected logout arguments");
      if (++state.attempts === 1) throw Error("PROJECT.md <b>conflict</b>");
      return {message:"ok"};
    }
    if (command === "open_recovery_folder") state.opened = true;
    if (command === "jobs_snapshot") return {jobs:[]};
    return {};
  }}};
}

async function exercise() {
  const el = id => document.getElementById(id);
  const visible = id => el(id).getClientRects().length > 0;
  const step = async (ok, label) => {
    for (let i=0; i<30; ++i) {
      if (ok()) return;
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    throw Error(label);
  };
  try {
    await step(() => visible("btnResumeSync"), "resume banner");
    el("btnResumeSync").click();
    await step(() => visible("logoutTokenBox"), "account input");
    const input = () => el("logoutTokenBox").querySelector("input");
    input().value = "fixture";
    el("btnConfirmLogout").click();
    await step(() => visible("syncFailure"), "failure panel");
    if (input().value || el("syncFailureText").querySelector("b") ||
        !el("syncFailureText").textContent.includes("PROJECT.md")) throw Error("unsafe failure display");
    el("syncFailure").querySelector("button").click();
    if (!window.fixture.opened) throw Error("folder action");
    input().value = "fixture";
    el("btnConfirmLogout").click();
    await step(() => visible("view-login") && !visible("logoutModal"), "retry logout");
    if (input() || window.fixture.attempts !== 2) throw Error("unexpected retry state");
    document.body.dataset.result = "passed";
  } catch (err) { document.body.dataset.failure = String(err); }
}

try {
  for (const file of ["app.js","styles.css"]) fs.copyFileSync("ui/"+file,path.join(root,file));
  const html = fs.readFileSync("ui/index.html","utf8")
    .replace('<script src="app.js">', '<script>('+fixture+')()</script><script src="app.js">')
    .replace('</body>', '<script>('+exercise+')()</script></body>');
  const file = path.join(root,"index.html");
  fs.writeFileSync(file,html);
  const child = spawnSync("google-chrome",["--headless","--disable-gpu","--no-first-run",
    "--user-data-dir="+path.join(root,"profile"),"--window-size=880,600",
    "--virtual-time-budget=3500","--dump-dom",pathToFileURL(file).href],
    {encoding:"utf8",timeout:30000,maxBuffer:4*1024*1024});
  const body = child.stdout?.match(/<body[^>]*>/)?.[0] || "";
  if (child.status || !body.includes('data-result="passed"') || body.includes("data-failure="))
    throw Error(String(child.error || body || child.stderr?.slice(-500)));
  console.log("Browser recovery passed: missing token, conflict, folder, retry, teardown");
} finally {
  fs.rmSync(root,{recursive:true,force:true,maxRetries:3});
}
