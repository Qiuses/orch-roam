// Exercise the packaged stdio boundary with private HOME and local POSIX test doubles.
const assert = require("node:assert/strict");
const {spawn, execFileSync} = require("node:child_process");
const {createInterface} = require("node:readline");
const {once} = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {setTimeout: sleep} = require("node:timers/promises");
const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "orch dispatch ")));
const repo = path.join(root,"repo");
const data = path.join(root,".orchroam-jobs");
const env = {
  HOME:root, PATH:root+":/usr/bin:/bin", TMPDIR:root, LANG:"en_US.UTF-8",
  ORCHROAM_CODEX_BIN:path.join(root,"codex"), GIT_CONFIG_NOSYSTEM:"1"
};
const git = (...args) => execFileSync("git",args,{env,cwd:repo,encoding:"utf8"});
function mock(name, script) {
  fs.writeFileSync(path.join(root,name),"#!/bin/sh\nset -eu\n"+script,{mode:0o755});
}
let proc, lines, seq=0;
function start(host) {
  proc = spawn(path.resolve(process.argv[2]),["--mcp-stdio","--host",host,"--orch-home",repo],
    {env,stdio:["pipe","pipe","inherit"]});
  lines = createInterface({input:proc.stdout})[Symbol.asyncIterator]();
}
async function stop() {
  const closed = once(proc,"close");
  proc.stdin.end();
  assert.equal((await closed)[0],0);
  proc = null;
}
async function call(name,args={},fail=false) {
  const id = ++seq;
  proc.stdin.write(JSON.stringify({jsonrpc:"2.0",id,method:"tools/call",params:{name,arguments:args}})+"\n");
  const reply = JSON.parse((await lines.next()).value);
  assert.equal(reply.id,id);
  const value = reply.result?.content[0].text;
  assert.equal(!!reply.result?.isError,fail,JSON.stringify(reply));
  return value;
}
const snapshot = async () => JSON.parse(await call("orch_job_list"));
async function finish(job_id) {
  for (let i=0;i<100;i++) {
    const j = JSON.parse(await call("orch_job_status",{job_id}));
    if (!["running","cancelling"].includes(j.status)) return j;
    await sleep(40);
  }
  throw Error("timeout "+job_id);
}
const watchdog = setTimeout(()=>{proc?.kill(); throw Error("MCP timeout");},30000);
(async () => {
  try {
    fs.mkdirSync(repo);
    mock("agy", 'printf "%s\\0" "$@" > "$HOME/args"\n' +
      'case "$*" in *broken*) echo "unknown flag PRIVATE_ERROR" >&2; exit 2;; esac\necho PRIVATE_REPLY\n');
    mock("codex",'printf "%s\\0" "$@" > "$HOME/codex-args"\n' +
      'case "$*" in *broken*) echo "Missing optional dependency @openai/codex-darwin-x64" >&2; exit 1;; *waitslow*) exec sleep 12;; *writefile*) echo ok > artifact;; esac\necho CODEX_OK\n');
    const args = n => fs.readFileSync(path.join(root,n),"utf8").split("\0").slice(0,-1);
    start("chatgpt");
    const prompt = "--私密 PRIVATE_INPUT\n'a b' \"c\"";
    assert.equal(await call("orch_agy_run",{prompt,model:"demo"}),"PRIVATE_REPLY");
    assert.deepEqual(args("args"),["--disable-slash-commands","--mode","plan","--model","demo","--print="+prompt]);
    await stop();
    start("workbuddy");
    await call("orch_delegate_sub_harness",{harness:"agy",prompt,readonly:false});
    assert.deepEqual(args("args"),["--disable-slash-commands","--print="+prompt]);
    await call("orch_agy_run",{prompt:"broken"},true);
    const broken = await call("orch_codex_run",{prompt:"broken"},true);
    assert.match(broken,/原生依赖/);
    assert.equal(await call("orch_codex_run",{prompt,quick:true}),"CODEX_OK");
    assert.deepEqual(args("codex-args"),["exec","--sandbox","read-only","--skip-git-repo-check","-C",repo,
      "--ephemeral","-c",'model_reasoning_effort="low"',"--",prompt]);
    const snap = await snapshot();
    assert.equal(snap.total_calls,5);
    assert.deepEqual(snap.active_calls,[]);
    assert.equal(snap.jobs.length,0);
    assert.equal(snap.traces.filter(t=>!t.ok).length,2);
    assert.equal(snap.traces.at(-1).source,"codex");
    assert.equal(snap.traces[0].source,"workbuddy");
    assert.equal(snap.traces[0].quick,true);
    assert.equal(snap.traces[0].est_tokens,null);
    assert.ok(snap.traces[0].first_output_ms >= 0);
    assert.ok(!JSON.stringify(snap.traces).includes("PRIVATE_"));
    await call("orch_call_api_model",{id:"locked",prompt},true);
    const apiJob = JSON.parse(await call("orch_job_spawn",{target:"api:locked",prompt}));
    assert.equal((await finish(apiJob.id)).status,"failed");
    assert.equal((await snapshot()).traces.filter(t=>t.target==="api:locked").length,2);
    const job = JSON.parse(await call("orch_job_spawn",{harness:"antigravity",prompt}));
    assert.equal((await finish(job.id)).status,"done");
    assert.equal((await snapshot()).traces.filter(t=>t.id===job.id).length,1);
    await call("orch_job_cancel",{job_id:job.id},true);
    await call("orch_job_status",{job_id:"../fake"},true);
    const failed = JSON.parse(await call("orch_job_spawn",{target:"agy",prompt:"broken"}));
    assert.equal((await finish(failed.id)).status,"failed");
    assert.equal((await snapshot()).traces.filter(t=>t.id===failed.id && !t.ok).length,1);
    const write = {target:"codex",prompt:"writefile",readonly:false,role:"writer"};
    assert.match(await call("orch_job_spawn",{...write,isolate_workspace:true},true),/隔离/);
    assert.match(await call("orch_flow_run",{steps:[write,write]},true),/未全部成功/);
    await call("orch_job_spawn",{prompt},true);
    await call("orch_codex_run",{prompt:"writefile",cwd:path.join(repo,"missing")},true);
    assert.ok(!fs.existsSync(path.join(repo,"artifact")));
    git("init","-q");
    git("-c","user.name=Fixture","-c","user.email=test@example.org","commit","--allow-empty","-qm","base");
    const flow = JSON.parse(await call("orch_flow_run",{goal:"fixture",steps:[write,write]}));
    const paths = new Set();
    for (const id of flow.groups[0].job_ids) {
      const j = await finish(id);
      assert.equal(j.status,"done");
      assert.match(j.diff_summary,/artifact/);
      assert.ok(fs.existsSync(path.join(j.worktree_path,"artifact")));
      paths.add(j.worktree_path);
    }
    assert.equal(paths.size,2);
    assert.equal(git("status","--porcelain"),"");
    const slow = JSON.parse(await call("orch_job_spawn",{target:"codex",prompt:"waitslow"}));
    await sleep(150);
    await call("orch_job_cancel",{job_id:slow.id});
    assert.equal((await finish(slow.id)).status,"cancelled");
    const last = JSON.parse(await call("orch_job_spawn",{target:"codex",prompt:"finish on EOF"}));
    await stop();
    start("workbuddy");
    assert.equal((await finish(last.id)).status,"done");
    const orphan = {...last,id:"job-abandoned",status:"running",supervised:true};
    fs.writeFileSync(path.join(data,"jobs",orphan.id+".json"),JSON.stringify(orphan));
    assert.equal((await finish(orphan.id)).status,"interrupted");
    const previous = await snapshot();
    await stop();
    fs.appendFileSync(path.join(data,"traces.jsonl"),"{bad\n");
    start("antigravity");
    const final = await snapshot();
    assert.equal(final.total_calls,previous.total_calls);
    assert.equal(final.total_calls,new Set(final.traces.map(t=>t.id)).size);
    assert.match(final.warnings.join(""),/追踪/);
    assert.equal(final.running_count,0);
    assert.ok(final.board.length>0);
    await stop();
    console.log("MCP delegation passed:",final.total_calls,"traces, CLI argv, cancellation, concurrent worktrees and restart");
  } finally {
    clearTimeout(watchdog);
    proc?.kill();
    fs.rmSync(root,{force:true,recursive:true,maxRetries:3});
  }
})().catch(e=>{console.error(e);process.exitCode=1});
