// Exercise the actual desktop HTML and event handlers in a fresh Chrome profile.
// Only the Tauri IPC boundary is replaced. No credentials or network needed.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const {spawnSync} = require("node:child_process");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "orch-browser-"));

function fixture() {
  const state = {attempts:0, opened:false, creates:0};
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
    if (command === "jobs_snapshot") return {
      jobs:[{id:"job-a",prompt:"hello",role:"writer",status:"failed",target:"codex",error:"<script>"}],
      active_calls:[{target:"codex",source:"antigravity",started_at_ms:Date.now()}],
      traces:[{target:"antigravity",source:"workbuddy",kind:"sync",model:"test",ok:false,
        duration_ms:6210,est_tokens:null,summary:"<b>oops</b>"}],
      warnings:["追踪有 1 条记录无法解析"], total_calls:1, unknown_usage:1, total_tokens_est:0
    };
    if (command === "github_discover_repos") return {username:"demo",repos:[
      {name:"Orchestrator",private:true,full_name:"demo/Orchestrator",clone_url:"https://example.org/repo"}
    ]};
    if (command === "github_create_repo") {
      state.creates++;
      if (args.repoName==="taken") throw Error("此账号已有同名仓库");
      return {name:args.repoName,full_name:"demo/"+args.repoName,private:true,clone_url:"https://example.org/new"};
    }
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
    document.querySelector('[data-tab="jobs"]').click();
    await step(() => el("tracesList").textContent.includes("workbuddy → antigravity"), "trace route");
    if (!el("activeCalls").textContent.includes("同步等待中") ||
        !el("timingRows").textContent.includes("成功 0/1") ||
        el("tracesList").querySelector("b") || !el("tracesList").textContent.includes("6.21 s") ||
        !el("tracesSummaryTitle").textContent.includes("未知") || !visible("jobsWarning")) throw Error("trace details");
    document.querySelector('[data-jfilter="all"]').click();
    const output = () => el("jobsList").querySelector("details");
    output().open = true;
    await loadJobsBoard();
    if (!output().open || output().querySelector("script")) throw Error("job details lost");
    document.querySelector('[data-tab="workbench"]').click();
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
    await loadLoginOAuthRepos();
    const repos = () => el("oauthReposList").querySelectorAll("input");
    const create = name => {
      el("newRepoNameInput").value=name;
      el("btnCreateRepoFromTpl").click();
    };
    repos()[0].checked=false;
    create("  ");
    if (!el("newRepoHint").textContent.includes("请输入")) throw Error("empty name accepted");
    create(" ORCHESTRATOR ");
    if (window.fixture.creates || repos()[0].checked) throw Error("duplicate submitted");
    el("newRepoHint").querySelector("button").click();
    if (!repos()[0].checked) throw Error("reuse failed");
    repos()[0].checked=false;
    create("taken");
    await step(()=>!el("btnCreateRepoFromTpl").disabled,"422");
    if (!el("newRepoHint").textContent.includes("刷新列表") || repos()[0].checked) throw Error("conflict");
    create("new"); el("btnCreateRepoFromTpl").click();
    await step(()=>repos().length===2,"custom name disappeared");
    if (repos()[1].checked || !repos()[0].checked || window.fixture.creates!==2) throw Error("duplicate or selections lost");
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
  const child = spawnSync(process.env.CHROME_BIN || "google-chrome",["--headless","--disable-gpu","--no-first-run",
    "--user-data-dir="+path.join(root,"profile"),"--window-size=880,600",
    "--virtual-time-budget=3500","--dump-dom",pathToFileURL(file).href],
    {encoding:"utf8",timeout:30000,maxBuffer:4*1024*1024});
  const body = child.stdout?.match(/<body[^>]*>/)?.[0] || "";
  if (child.status || !body.includes('data-result="passed"') || body.includes("data-failure="))
    throw Error(String(child.error || body || child.stderr?.slice(-500)));
  console.log("Browser recovery passed: board, login, duplicate, missing token, conflict, folder, retry, teardown");
} finally {
  fs.rmSync(root,{recursive:true,force:true,maxRetries:3});
}
