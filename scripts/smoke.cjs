const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { spawnSync } = require("node:child_process");
const { version } = require("../package.json");

const binary = path.resolve(process.argv[2]);
const root = fs.mkdtempSync(path.join(os.tmpdir(), "orch smoke "));
const registry = path.join(root, "capsules.json");
const capsules = ["core", "work"].map(slug => ({
  slug, skill: "orch-" + slug, repo_name: "fixture/" + slug,
  repo_url: "https://github.com/fixture/" + slug, dir: path.join(root, slug)
}));
function call(name, args) {
  return { method: "tools/call", params: {name, arguments: args} };
}
function invoke(requests) {
  const input = requests.map((req, id) =>
    JSON.stringify({jsonrpc: "2.0", id, ...req})).join("\n") + "\n";
  const env = {...process.env};
  delete env.ORCH_ROAM_NO_RECURSION;
  const res = spawnSync(binary, ["--mcp-stdio", "--orch-home", capsules[0].dir,
    "--capsules-file", registry], {input, env, encoding:"utf8", timeout:30000});
  assert.equal(res.status, 0, res.error?.message || res.stderr);
  const replies = res.stdout.trim().split(/\r?\n/).map(line => JSON.parse(line));
  assert.equal(replies.length, requests.length);
  return replies.map((reply, id) => {
    assert.equal(reply.id, id);
    assert.ok(reply.result, JSON.stringify(reply.error));
    return reply.result;
  });
}
try {
  for (const c of capsules) fs.mkdirSync(c.dir);
  fs.writeFileSync(registry, JSON.stringify({default_slug:"core", capsules}));
  const add = capsule => call("orch_memory_add_habit", {capsule, text:"跨机 smoke 521"});
  const [init, tools, bad, added, repeated] = invoke([
    {method:"initialize"}, {method:"tools/list"}, add("missing"), add("work"), add("work")]);
  assert.equal(init.serverInfo.version, version);
  assert.ok(tools.tools.some(t => t.name === "orch_memory_add_habit"));
  assert.ok(bad.isError);
  assert.ok(!added.isError && !repeated.isError);
  fs.writeFileSync(path.join(capsules[1].dir, "capsule.json"), JSON.stringify({role:"workspace",template:"blank"}));
  const bootstrap = (mode,capsule) => call("orch_bootstrap_context",{mode,capsule});
  const [identity, workspace, combined] = invoke([bootstrap("core"), bootstrap("workspace","work"), bootstrap("all")]);
  assert.match(identity.content[0].text,/长期偏好/);
  assert.doesNotMatch(identity.content[0].text,/跨机 smoke 521/);
  assert.match(workspace.content[0].text,/项目的目标/);
  assert.match(workspace.content[0].text,/跨机 smoke 521/);
  assert.match(combined.content[0].text,/fixture\/work/);
  assert.deepEqual(tools.tools.find(t=>t.name==="orch_bootstrap_context").inputSchema.properties.mode.enum,["core","workspace","all"]);
  const events = path.join(capsules[1].dir, "memory", "events.jsonl");
  assert.equal(fs.readFileSync(events, "utf8").trim().split("\n").length, 1);
  const [found] = invoke([call("orch_memory_search", {capsule:"work", keyword:"smoke 521"})]);
  assert.match(found.content[0].text, /跨机 smoke 521/);
  const archive = {capsule:"fixture/work",content:"# Sample"};
  const [missingTarget, saved, retry] = invoke([
    call("orch_archive_conversation",{content:"private"}),
    call("orch_archive_conversation",archive), call("orch_archive_conversation",archive)]);
  assert.ok(missingTarget.isError && !saved.isError && !retry.isError);
  const dir = path.join(capsules[1].dir,"conversations","chatgpt");
  assert.equal(fs.readdirSync(dir).length,1);
  assert.equal(fs.readFileSync(path.join(dir,fs.readdirSync(dir)[0]),"utf8"),archive.content);
  assert.ok(!fs.existsSync(path.join(capsules[0].dir,"conversations")));
  assert.ok(tools.tools.some(t => t.name === "orch_capture_chat"));
  const inbox = path.join(root,".orch-chat-inbox");
  const replay = call("orch_capture_chat",{capsule:"fixture/work",code:"fixture-code",offset:0,
    messages:[{role:"user",text:"local question"},{role:"assistant",text:"local answer"}]});
  assert.ok(invoke([replay])[0].isError);
  fs.mkdirSync(inbox);
  const draft = path.join(inbox,"draft.json");
  fs.writeFileSync(draft,JSON.stringify({slug:"work",repo:"fixture/work",account:"",expires:Math.floor(Date.now()/1000)+600,updated:0,code:"fixture-code",messages:[]}));
  for (const response of [invoke([replay])[0],invoke([replay])[0]]) {
    assert.match(response.content[0].text,/offset=2/);
    assert.doesNotMatch(response.content[0].text,/local question/);
  }
  assert.equal(JSON.parse(fs.readFileSync(draft,"utf8")).messages.length,2);
  assert.equal(fs.readdirSync(dir).length,1);
  fs.unlinkSync(registry);
  assert.ok(invoke([add("work")])[0].isError);
  assert.ok(!fs.existsSync(path.join(capsules[0].dir, "memory", "events.jsonl")));
  console.log("MCP smoke passed", version, "routing, restart, idempotence and lost registry");
} finally {
  fs.rmSync(root, {recursive:true, force:true});
}
