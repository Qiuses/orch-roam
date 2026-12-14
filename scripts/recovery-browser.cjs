// Exercise the actual desktop HTML and event handlers in a fresh Chrome profile.
// Only the Tauri IPC boundary is replaced. No credentials or network needed.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {pathToFileURL} = require("node:url");
const {spawnSync} = require("node:child_process");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "orch-browser-"));

function fixture() {
  const state = {attempts:0, opened:false, creates:0, mounts:0, signedIn:false, remembered:false, restores:0, pairs:0, syncs:[]};
  window.fixture = state;
  window.addEventListener("error", e => document.body.dataset.failure = e.message);
  window.__TAURI__ = {core:{invoke:async (command, args) => {
    if (command === "get_status") return {
      remembered_accounts: state.remembered ? ["oauth:demo"] : [],
      mounted:state.attempts < 2 || !!state.firstMount, accounts:state.signedIn ? [
        {id:"oauth:other",username:"other",auth_type:"oauth",repo_count:0},
        {id:"oauth:demo",username:"demo",auth_type:"oauth",repo_count:1+state.mounts}
      ] : [], hosts:[], sub_harnesses:[],
      dirty_files:["[demo/work] memory/events.jsonl"],
      capsules:[{slug:"work",skill_name:"orch-work",is_default:true,account_id:"oauth:demo",
        dirty_count:1,repo_name:"demo/work",role:"core",size_human:"23 KB"},
        ...(state.mounts ? [{slug:"notes",skill_name:"orch-notes",skill_alias:"notes",account_id:"oauth:demo",
          dirty_count:0,repo_name:"demo/Notebook",role:"workspace",enabled_in_all:true,size_human:"1 KB"}] : [])]
    };
    if (command === "github_device_start") {
      state.pairs++;
      return {device_code:"fixture",user_code:"demo-code",interval:5,verification_uri:"https://example.org"};
    }
    if (command === "github_device_poll") return {status:"authorized",message:"ok"};
    if (command === "resume_github") {
      if (args.accountId !== "oauth:demo") throw Error("wrong user");
      if (args.saved) {
        if (!state.remembered) throw Error("no opt-in");
        state.restores++;
        if (state.offline) throw Error("offline");
      } else {
        if (state.wrongAccount) throw Error("wrong account");
        state.remembered = args.rememberDevice;
      }
      state.signedIn = true;
      return "ok";
    }
    if (command === "set_remembered") {
      if (args.accountId !== "oauth:demo") throw Error("incorrect account to forget");
      state.remembered = args.enabled;
      return;
    }
    if (command === "create_capsule_in_app") {
      (state.createdInApp ||= []).push(args);
      if (args.repoName === "taken") throw Error("已有同名仓库 <b>taken</b>");
      return {ok:true,message:"created"};
    }
    if (command === "mount_capsules" && state.fresh) {
      state.firstMount = args;
      state.signedIn = true;
      return {ok:true,message:"ready"};
    }
    if (command === "mount_capsules" || command === "append_capsules_oauth") {
      document.body.dataset.failure = "recovery attempted a new mount";
    }
    if (command === "workspace_repos") {
      if (args.accountId === "oauth:other") return new Promise(resolve => {
        state.finishOther = () => resolve([{full_name:"other/notebook"}]);
      });
      if (args.accountId !== "oauth:demo") throw Error("Unexpected account");
      return [{full_name:"demo/work",private:true},{full_name:"demo/Notebook",private:true}];
    }
    if (command === "attach_workspace") {
      if (args.accountId !== "oauth:demo" || args.fullName !== "demo/Notebook") throw Error("Wrong project");
      state.mounts++;
      return {ok:true,added_count:1,message:"ok"};
    }
    if (command === "sessions_list_local" || command === "sessions_list_cloud") return [];
    if (command === "open_url") { state.openedUrl=args.url; return; }
    if (command === "copy_text") { state.copied=args.text; return; }
    if (command === "chat_inbox") {
      if (args.op==="status") return state.draft||null;
      if (args.slug!=="notes") throw Error("unexpected receive target");
      if (args.op==="begin") state.draft={code:"pair",slug:"notes",repo:"demo/Notebook",active:true,count:0,users:0,assistants:0};
      if (args.op==="stop") state.draft.active=false;
      if (args.op==="preview") {
        if (state.draft.active) throw Error("preview before stop");
        return {...state.draft,body:"draft <b>safe</b>"};
      }
      if (args.op==="archive") {
        if (args.content!=="approved" || args.count!==2 || args.code!=="pair") throw Error("unreviewed draft");
        state.draft=null;
        return "conversations/chatgpt/approved0000000000000000.md";
      }
      return state.draft;
    }
    if (command === "import_dialogue") {
      if (args.slug !== "notes" || args.content !== "Selected chat") throw Error("wrong transcript");
      state.imported = true;
      return "conversations/chatgpt/example.md";
    }
    if (command === "synchronize_repository") {
      if (args.slug !== "notes" || args.tokenOverride) throw Error("wrong repository or auth");
      state.syncs.push(args.direction);
      state.expected = args.expectedDialogue;
      if (state.syncs.length === 1) throw Error("PROJECT.md conflict");
      return {message:"checked",revision:"0123456789abcdef0123456789abcdef01234567",pending:0};
    }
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
    if (command === "github_discover_repos" && state.fresh) return {username:"demo", repos:[]};
    if (command === "github_discover_repos") return {username:"demo",repos:[
      ...(args?.includeOther ? [{name:"Notebook",private:true,full_name:"demo/Notebook",clone_url:"https://example.org/notes"}] : []),
      {name:"Orchestrator",private:true,full_name:"demo/Orchestrator",clone_url:"https://example.org/repo"}
    ]};
    if (command === "github_create_repo") {
      if (args.githubUser !== "demo") throw Error("missing creation account");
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
    const f = window.fixture;
    if (f.pairs || f.restores || el("rememberLogin").checked) throw Error("guest attempted restore");
    el("btnContinueLocal").click();
    if (visible("resumeNotice") || visible("logoutModal") || f.attempts) throw Error("continue local");
    document.querySelector('[data-tab="repos"]').click();
    el("accountsList").querySelector("[data-reconnect]").click();
    if (!visible("resumeModal") || el("rememberResume").checked) throw Error("opt-in not optional");
    f.wrongAccount = true;
    const pair = async () => {
      el("btnStartResume").click();
      await step(()=>visible("btnPollResume"), "pairing");
      el("btnPollResume").click();
    };
    await pair();
    await step(()=>el("resumeStatus").textContent.includes("wrong account"), "wrong account blocked");
    if (f.signedIn || f.remembered) throw Error("account mismatch saved");
    f.wrongAccount = false;
    el("rememberResume").click();
    await pair();
    await step(()=>!visible("resumeModal") && f.remembered && f.signedIn,"reconnect");
    document.querySelector('[data-tab="workbench"]').click();
    f.signedIn = false;
    f.offline = true;
    await refreshStatus();
    await restoreSavedAccounts();
    if (!visible("btnRetrySaved") || !el("resumeDetail").textContent.includes("offline") ||
        !el("resumeDetail").textContent.includes("1 项待同步")) throw Error("offline recovery");
    f.offline = false;
    el("btnRetrySaved").click();
    await step(()=>!visible("resumeNotice") && f.signedIn, "retry saved login");
    if (f.pairs !== 2 || f.attempts || f.restores !== 2) throw Error("unexpected login or logout");
    document.querySelector('[data-tab="repos"]').click();
    el("btnNewWorkspaceRepo").click();
    if (!visible("crRepoName") || !el("crSkillAlias").closest("details:not([open])") ||
        el("crAccountSelect").value !== "oauth:demo" || el("crTemplate").value !== "blank") throw Error("project defaults");
    const submit = name => {
      el("crRepoName").value = name;
      el("btnConfirmCreateRepo").click();
    };
    submit("bad/name");
    if (f.createdInApp || !el("crError").textContent) throw Error("invalid name sent");
    submit("taken");
    await step(()=>!el("btnConfirmCreateRepo").disabled, "duplicate error");
    if (!visible("createRepoModal") || el("crError").querySelector("b") || !el("crError").textContent.includes("同名"))
      throw Error("duplicate not recoverable");
    submit(" Travel-Plan ");
    el("btnConfirmCreateRepo").click();
    await step(()=>!visible("createRepoModal") && !el("btnConfirmCreateRepo").disabled,"one field creation");
    const created = f.createdInApp[1];
    if (f.createdInApp.length !== 2 || created.role !== "workspace" || created.template !== "blank" ||
        created.repoName !== "Travel-Plan" || created.accountId !== "oauth:demo" || created.skillAlias !== null)
      throw Error("unexpected new project");
    el("btnNewWorkspaceRepo").click();
    el("crAdvanced").open = true;
    el("crTemplate").value = "content";
    el("crSkillAlias").value = "writing";
    el("crAccountSelect").value = "oauth:other";
    submit("Book");
    await step(()=>!el("btnConfirmCreateRepo").disabled, "optional template");
    const advanced = f.createdInApp[2];
    if (advanced.accountId !== "oauth:other" || advanced.template !== "content" || advanced.skillAlias !== "writing")
      throw Error("advanced choice lost");
    el("btnNewCoreRepo").click();
    el("crAdvanced").open = true;
    if (visible("crTemplateRow") || el("crSkillAlias").value) throw Error("core leaks project choices");
    submit("Personal");
    await step(()=>!el("btnConfirmCreateRepo").disabled, "core");
    const identity = f.createdInApp[3];
    if (identity.role !== "core" || identity.template !== "core" || identity.accountId !== "oauth:demo" ||
        identity.skillAlias !== null || el("coreIdentitySelect").value !== "work") throw Error("identity changed");
    const radio = name => el("pickerRepos").querySelector('input[value="'+name+'"]');
    const switchTo = id => {
      el("pickerAccount").value = "oauth:"+id;
      el("pickerAccount").dispatchEvent(new Event("change"));
    };
    el("btnAttachWorkspace").click();
    await step(()=>visible("workspacePicker") && radio("demo/Notebook"), "open picker");
    if (!radio("demo/work").disabled || !el("btnMountProject").disabled) throw Error("preselection");
    switchTo("other");
    switchTo("demo");
    await step(()=>radio("demo/Notebook"), "switch accounts");
    window.fixture.finishOther();
    await new Promise(resolve => setTimeout(resolve, 5));
    if (radio("other/notebook") || !radio("demo/Notebook")) throw Error("stale response");
    radio("demo/Notebook").click();
    el("btnRefreshPicker").click();
    await step(()=>radio("demo/Notebook"), "refresh picker");
    if (!el("btnMountProject").disabled) throw Error("refresh retained selection");
    el("pickerQuery").value = "note";
    el("pickerQuery").dispatchEvent(new Event("input"));
    if (radio("demo/work")) throw Error("repository filter");
    radio("demo/Notebook").click();
    el("btnMountProject").click();
    el("btnMountProject").click();
    await step(()=>el("dashWorkspacesGrid").textContent.includes("demo/Notebook") && !visible("workspacePicker"), "attach");
    if (window.fixture.mounts !== 1 || window.fixture.attempts || el("coreIdentitySelect").value !== "work" ||
        !document.querySelector('[data-cap-in-all="notes"]')?.checked) throw Error("workspace state");
    document.querySelector('[data-copy-project="notes"]').click();
    await step(()=>f.copied?.includes('capsule="notes"'), "project opener");
    el("btnAttachWorkspace").click();
    await step(()=>radio("demo/Notebook")?.disabled, "already attached");
    el("btnDismissPicker").click();
    document.querySelector('[data-tab="workbench"]').click();
    el("syncRepo").value = "notes";
    el("syncRepo").dispatchEvent(new Event("change"));
    for (const direction of ["download","upload"]) {
      document.querySelector('[data-sync-action="'+direction+'"]').click();
      await step(()=>visible("syncModal"),"sync review");
      if (!el("syncTarget").textContent.includes("demo/Notebook")) throw Error("sync target");
      el("btnRunSync").click();
      el("btnRunSync").click();
      await step(()=>visible("syncOutcome") && !el("btnRunSync").disabled, "sync feedback");
      if (direction === "download") {
        if (!el("syncOutcome").textContent.includes("PROJECT.md")) throw Error("conflict not surfaced");
        el("btnRunSync").click();
        await step(()=>el("syncOutcome").textContent.includes("0123456789"), "retry sync");
      }
      el("btnRunSync").click();
      if (visible("syncModal") || f.attempts || !f.signedIn) throw Error("session ended during sync");
    }
    el("btnGoArchive").click();
    el("btnOpenImport").click();
    if (el("importRepo").value !== "notes") throw Error("lost destination");
    const excerpt = visibleTranscript({current_node:"b",mapping:{
      b:{parent:"a",message:{author:{role:"assistant"},content:{parts:["Answer"]}}},
      a:{parent:"s",message:{author:{role:"user"},content:{parts:["Question"]}}},
      s:{message:{author:{role:"system"},content:{parts:["private"]}}}
    }});
    if (!excerpt.includes("Answer") || !excerpt.includes("Question") || excerpt.includes("private")) throw Error("chat selection");
    el("chatText").value = "Selected chat";
    el("btnImportSync").click();
    await step(()=>visible("syncModal") && f.imported, "archive before sync");
    if (f.syncs.join() !== "download,download,upload") throw Error("premature push");
    el("btnRunSync").click();
    await step(()=>el("btnRunSync").textContent==="完成" && visible("syncOutcome"),"combined sync");
    if (f.syncs.join() !== "download,download,upload,both" || f.expected!=="conversations/chatgpt/example.md") throw Error("wrong mode");
    el("btnRunSync").click();
    document.querySelector('[data-tab="workbench"]').click();
    el("btnReceiveChat").click();
    el("copyReceive").click();
    await step(()=>f.copied?.includes("orch_capture_chat") && !el("copyReceive").disabled,"pairing command");
    if (!f.copied.startsWith("OrchRoam 接收 pair") || !f.copied.includes("demo/Notebook") ||
        visible("previewReceive") || f.syncs.length!==4) throw Error("empty inbox shown as synced");
    Object.assign(f.draft,{count:2,users:1,assistants:1});
    await pollInbox();
    if (!el("chatSummary").textContent.includes("用户 1 条") || !visible("previewReceive")) throw Error("missing counts");
    el("previewReceive").click();
    await step(()=>visible("receivePreview") && !el("syncReceive").disabled,"preview");
    if (el("receivePreview").value!=="draft <b>safe</b>" || f.syncs.length!==4) throw Error("wrong preview");
    el("receivePreview").value="approved";
    el("syncReceive").click();
    await step(()=>visible("syncModal") && !f.draft,"review archive");
    if (!el("syncExplanation").textContent.includes("approved0000000000000000.md") || f.syncs.length!==4) throw Error("missing file");
    el("btnRunSync").click();
    await step(()=>el("btnRunSync").textContent==="完成" && f.expected==="conversations/chatgpt/approved0000000000000000.md","checked dialogue");
    el("btnRunSync").click();
    await step(()=>visible("openCheckedChat"),"receipt link");
    el("openCheckedChat").click();
    await step(()=>f.openedUrl==="https://github.com/demo/Notebook/blob/0123456789abcdef0123456789abcdef01234567/conversations/chatgpt/approved0000000000000000.md","pinned conversation");
    document.querySelector('[data-tab="repos"]').click();
    f.signedIn = false;
    await refreshStatus();
    await restoreSavedAccounts();
    if (f.restores !== 3 || !f.signedIn || f.mounts !== 1 || f.attempts ||
        !document.querySelector('[data-cap-in-all="notes"]')?.checked) throw Error("one restore per account");
    el("accountsList").querySelector('[data-remember="oauth:demo"]').click();
    await step(()=>!f.remembered,"forget device");
    f.signedIn = false;
    await refreshStatus();
    await restoreSavedAccounts();
    if (f.signedIn || f.restores !== 3) throw Error("forgotten account restored");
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
    el("btnOpenLogout").click();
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
    if (input() || window.fixture.attempts !== 2 || !visible("logoutReceipt")) throw Error("unexpected retry state");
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
    el("btnAllOAuthRepos").click();
    await step(()=>repos().length===3,"expanded login list");
    if (!repos()[0].checked || repos()[1].checked || repos()[2].checked ||
        repos()[2].value !== "https://example.org/notes") throw Error("changed login selection");
    f.fresh = true;
    loginOAuth.repos = [];
    el("oauthReposWrap").classList.remove("hidden");
    await loadLoginOAuthRepos();
    if (visible("btnMountSelectedRepos") || !el("btnCreateRepoFromTpl").textContent.includes("进入工作台"))
      throw Error("first use label");
    create("Myself");
    el("btnCreateRepoFromTpl").click();
    await step(()=>visible("firstSteps"), "first identity mount");
    if (f.creates !== 3 || f.firstMount.githubUser !== "demo" ||
        f.firstMount.repoUrls.join() !== "https://example.org/new" || f.firstMount.selectedHosts.length || f.remembered)
      throw Error("unexpected default mount or credential storage");
    el("copyFirstSteps").click();
    await step(()=>f.copied?.includes('mode="core"'), "first conversation");
    el("createFirstProject").click();
    if (!visible("crRepoName") || el("crAdvanced").open || el("crTemplate").value !== "blank")
      throw Error("first project");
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
  console.log("Browser recovery passed: onboarding, projects, local continuation, opt-in, retry, forget, workspace, accounts, board, login, duplicate, missing token, conflict, folder, retry, teardown");
} finally {
  fs.rmSync(root,{recursive:true,force:true,maxRetries:3});
}
