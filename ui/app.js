const invoke = window.__TAURI__?.core?.invoke;
const $ = (id) => document.getElementById(id);

const AI_REPO_PROMPT = `请帮我从公开模板 https://github.com/Qiuses/orchestrator-template 复制创建一个属于我自己的 GitHub 私有仓库（Private），仓库名建议叫 Orchestrator。请使用 gh CLI 或 GitHub 工具完成创建，不要把仓库设为公开，创建完成后把仓库的 HTTPS 地址（https://github.com/<我的用户名>/Orchestrator.git）发给我。`;

const AI_TOKEN_PROMPT = `我已知晓风险。请指导我（或在授权下协助我）在 GitHub 创建一个最小权限 Fine-Grained Personal Access Token：名称为 orchestrator-roam，Repository access 仅限我的私有仓库 Orchestrator，Repository permissions 仅给 Contents: Read and write，其余权限全部保持 No access。请不要将生成后的 Token 明文写入任何本地文件或聊天记录。`;

let statusData = null;
let wizardStep = 0; // 0 = not in wizard, 1/2/3 = active wizard step
let approvalPollTimer = null;
let durationTimer = null;

function showToast(msg, isError = false) {
  const el = $("toast");
  el.textContent = msg;
  el.className = `toast ${isError ? "toast-err" : "toast-ok"}`;
  clearTimeout(el._t);
  el._t = setTimeout(() => el.classList.add("hidden"), 5500);
}

async function copyText(text, label = "已复制到剪贴板") {
  try {
    if (invoke) {
      await invoke("copy_text", { text });
    } else if (navigator.clipboard) {
      await navigator.clipboard.writeText(text);
    }
    showToast(label);
  } catch (e) {
    showToast(String(e), true);
  }
}

async function openUrl(url) {
  try {
    await invoke("open_url", { url });
  } catch (e) {
    showToast(String(e), true);
  }
}

function showPhase(name) {
  ["onboarding", "login", "wizard", "dashboard"].forEach((p) => {
    $(`phase-${p}`).classList.toggle("hidden", p !== name);
  });
  $("btnOpenGuideTop").classList.toggle("hidden", name === "onboarding" || name === "wizard");
}

function formatDuration(ms) {
  if (!ms || ms < 0) return "00:00:00";
  const sec = Math.floor(ms / 1000);
  const h = String(Math.floor(sec / 3600)).padStart(2, "0");
  const m = String(Math.floor((sec % 3600) / 60)).padStart(2, "0");
  const s = String(sec % 60).padStart(2, "0");
  return `${h}:${m}:${s}`;
}

function startDurationTicker(startedAtMs) {
  clearInterval(durationTimer);
  if (!startedAtMs) {
    $("dashDuration").textContent = "--:--:--";
    return;
  }
  const tick = () => {
    $("dashDuration").textContent = formatDuration(Date.now() - startedAtMs);
  };
  tick();
  durationTimer = setInterval(tick, 1000);
}

function stopApprovalPoll() {
  if (approvalPollTimer) {
    clearInterval(approvalPollTimer);
    approvalPollTimer = null;
  }
}

async function refreshStatus() {
  if (!invoke) return;
  try {
    statusData = await invoke("get_status");
    renderFromStatus(statusData);
  } catch (e) {
    showToast(String(e), true);
  }
}

function renderFromStatus(st) {
  const pill = $("statusPill");

  if (wizardStep > 0) {
    pill.textContent = "登录引导中...";
    pill.className = "pill pill-busy";
    showPhase("wizard");
    return;
  }

  if (!st.onboarded && !st.mounted) {
    pill.textContent = "首次引导";
    pill.className = "pill pill-idle";
    showPhase("onboarding");
    $("ob-welcome").classList.remove("hidden");
    $("ob-setup").classList.add("hidden");
    return;
  }

  if (st.mounted && !st.login_completed) {
    // Resume wizard at step 3 if user closed mid-login
    enterWizardStep(3);
    return;
  }

  if (st.mounted && st.login_completed) {
    stopApprovalPoll();
    pill.textContent = "已登录 · 运行中";
    pill.className = "pill pill-on";
    showPhase("dashboard");

    $("dashRepoName").textContent = st.repo_name || "Personal Orchestrator";
    $("dashSize").textContent = st.repo_size_human || "-";
    $("dashStartTime").textContent = st.started_at_iso || "已连接";
    $("dashDirtyCount").textContent = `${(st.dirty_files || []).length} 项`;
    $("dashGuestDir").textContent = st.guest_dir;
    startDurationTicker(st.started_at_ms);

    renderMountedHosts(st.hosts || []);
    renderDashboardCapsules(st.capsules || []);
    renderSubHarnesses(st.sub_harnesses || []);
    loadApiVault();
    loadHabitsList();
    return;
  }

  // Unmounted & onboarded -> Login screen
  stopApprovalPoll();
  clearInterval(durationTimer);
  pill.textContent = "未登录";
  pill.className = "pill pill-idle";
  renderHostSelector(st.hosts || [], "hostSelectorGrid", "hostSelect");
  renderHostSelector(st.hosts || [], "manualHostGrid", "manualHostSelect");
  showPhase("login");
}

function enterWizardStep(step) {
  wizardStep = step;
  $("statusPill").textContent = `登录中 (${step}/3)`;
  $("statusPill").className = "pill pill-busy";
  showPhase("wizard");

  [1, 2, 3].forEach((n) => {
    const el = $(`st-${n}`);
    el.classList.remove("active", "done");
    if (n < step) el.classList.add("done");
    if (n === step) el.classList.add("active");
    $(`wiz-step-${n}`).classList.toggle("hidden", n !== step);
  });

  if (step === 1) $("wizTitle").textContent = "第 1 步：拉取私有库并安装专用 MCP 与 Skill";
  if (step === 2) $("wizTitle").textContent = "第 2 步：重启 WorkBuddy";
  if (step === 3) {
    $("wizTitle").textContent = "第 3 步：在 WorkBuddy 信任 my-orchestrator";
    startApprovalPolling();
  } else {
    stopApprovalPoll();
  }
}

let approvalPollInFlight = false;
function startApprovalPolling() {
  stopApprovalPoll();
  approvalPollInFlight = false;
  approvalPollTimer = setInterval(async () => {
    if (approvalPollInFlight) return;
    approvalPollInFlight = true;
    try {
      const approved = await invoke("check_mcp_approval");
      if (approved) {
        stopApprovalPoll();
        $("wiz3DetectText").textContent = "✅ 已自动检测到 WorkBuddy 信任 my-orchestrator！正在进入已登录界面...";
        await invoke("complete_login");
        wizardStep = 0;
        showToast("已自动完成登录验证，欢迎使用你的专属 Orchestrator！");
        await refreshStatus();
      }
    } catch (_) {
    } finally {
      approvalPollInFlight = false;
    }
  }, 1500);
}

// ==================== PHASE 1 EVENTS ====================
$("btnObHasBoth").addEventListener("click", async () => {
  await invoke("set_onboarded", { done: true });
  await refreshStatus();
});
$("btnObNeedSetup").addEventListener("click", () => {
  $("ob-welcome").classList.add("hidden");
  $("ob-setup").classList.remove("hidden");
});
$("btnObBack").addEventListener("click", () => {
  $("ob-setup").classList.add("hidden");
  $("ob-welcome").classList.remove("hidden");
});
$("btnObDone").addEventListener("click", async () => {
  await invoke("set_onboarded", { done: true });
  await refreshStatus();
});
$("btnOpenGuideTop").addEventListener("click", () => {
  showPhase("onboarding");
  $("ob-welcome").classList.add("hidden");
  $("ob-setup").classList.remove("hidden");
});

document.querySelectorAll("[data-copy]").forEach((btn) => {
  btn.addEventListener("click", () => copyText(btn.dataset.copy, "已复制：" + btn.dataset.copy));
});
document.querySelectorAll("[data-open]").forEach((btn) => {
  btn.addEventListener("click", () => openUrl(btn.dataset.open));
});

$("btnCopyAiRepoPrompt").addEventListener("click", () =>
  copyText(AI_REPO_PROMPT, "已复制 AI 建库提示词，可直接发给 AI 执行！")
);
$("chkAcceptTokenRisk").addEventListener("change", (e) => {
  $("aiTokenPromptWrap").classList.toggle("hidden", !e.target.checked);
});
$("btnCopyAiTokenPrompt").addEventListener("click", () =>
  copyText(AI_TOKEN_PROMPT, "已复制 AI 协助创建密钥提示词（请务必注意隐私安全）")
);

// ==================== PHASE 2 EVENTS ====================
$("btnToggleToken").addEventListener("click", () => {
  const inp = $("tokenInput");
  const isPwd = inp.type === "password";
  inp.type = isPwd ? "text" : "password";
  $("btnToggleToken").textContent = isPwd ? "隐藏密文" : "显示明文";
});

$("btnCheckRepo").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim();
  const token = $("tokenInput").value.trim() || null;
  const msgEl = $("repoCheckMsg");
  if (!repoUrl) {
    msgEl.textContent = "请先填写仓库地址";
    msgEl.className = "inline-hint hint-err";
    return;
  }
  const btn = $("btnCheckRepo");
  btn.disabled = true;
  btn.textContent = "检测中...";
  try {
    const res = await invoke("check_repo", { repoUrl, token });
    msgEl.textContent = res.message;
    msgEl.className = "inline-hint hint-ok";
  } catch (e) {
    msgEl.textContent = String(e);
    msgEl.className = "inline-hint hint-err";
  } finally {
    btn.disabled = false;
    btn.textContent = "检测仓库";
  }
});

$("btnStartLogin").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim();
  const token = $("tokenInput").value.trim();
  if (!repoUrl || !token) {
    showToast("请填写私有仓库地址与专属密钥", true);
    return;
  }
  const selectedHosts = Array.from(document.querySelectorAll('input[name="manualHostSelect"]:checked')).map(
    (el) => el.value
  );
  if (selectedHosts.length === 0) {
    showToast("请至少勾选一个要挂载的桌面主控", true);
    return;
  }
  await runMountWizard(
    () => invoke("mount_guest", { repoUrl, token, selectedHosts }),
    selectedHosts
  );
  $("tokenInput").value = "";
});

async function runMountWizard(mountFn, selectedHosts) {
  const needsWbApproval = selectedHosts.includes("workbuddy");
  enterWizardStep(1);
  try {
    await mountFn();
    enterWizardStep(2);
    try {
      const r = await invoke("restart_workbuddy");
      showToast(r.message);
      if (needsWbApproval) {
        enterWizardStep(3);
      } else {
        await invoke("complete_login");
        wizardStep = 0;
        showToast("所有已选主控已完成挂载，无需额外审批，直接进入主面板！");
        await refreshStatus();
      }
    } catch (e) {
      $("wiz2Text").textContent = `${e}（请手动重启已勾选的桌面软件后点击下一步）`;
    }
  } catch (e) {
    wizardStep = 0;
    showToast(String(e), true);
    await refreshStatus();
  }
}

// ==================== GITHUB OAUTH DEVICE FLOW ====================
let oauthPollTimer = null;
let oauthPollBusy = false;
let oauthIntervalSec = 6;
let oauthSessionId = 0;
let oauthState = { deviceCode: "", userCode: "", url: "", username: "", repos: [] };

function stopOAuthPoll() {
  oauthSessionId += 1;
  if (oauthPollTimer) {
    clearTimeout(oauthPollTimer);
    oauthPollTimer = null;
  }
  oauthPollBusy = false;
}

async function runOAuthPollTick(sessionId) {
  if (sessionId !== oauthSessionId || !oauthState.deviceCode) return;
  if (oauthPollBusy) return;
  oauthPollBusy = true;
  try {
    const poll = await invoke("github_device_poll", { deviceCode: oauthState.deviceCode });
    if (sessionId !== oauthSessionId) return;
    $("oauthPollStatus").textContent = poll.message;
    if (poll.status === "authorized") {
      stopOAuthPoll();
      $("oauthPendingWrap").classList.add("hidden");
      $("oauthReposWrap").classList.remove("hidden");
      await loadOAuthRepos();
      return;
    } else if (poll.status === "expired" || poll.status === "denied") {
      stopOAuthPoll();
      showToast(poll.message, true);
      $("oauthPendingWrap").classList.add("hidden");
      $("oauthIdleWrap").classList.remove("hidden");
      return;
    } else if (poll.status === "slow_down") {
      oauthIntervalSec = poll.retry_after ? poll.retry_after + 1 : oauthIntervalSec + 6;
    } else if (poll.retry_after && poll.retry_after + 1 > oauthIntervalSec) {
      oauthIntervalSec = poll.retry_after + 1;
    }
  } catch (e) {
    if (sessionId !== oauthSessionId) return;
    $("oauthPollStatus").textContent = `网络波动（${String(e)}），${oauthIntervalSec}秒后自动重试...`;
  } finally {
    oauthPollBusy = false;
  }
  if (sessionId === oauthSessionId) {
    oauthPollTimer = setTimeout(() => runOAuthPollTick(sessionId), oauthIntervalSec * 1000);
  }
}

$("btnGithubOAuth").addEventListener("click", async () => {
  const btn = $("btnGithubOAuth");
  btn.disabled = true;
  btn.textContent = "正在请求 GitHub 配对码...";
  try {
    const start = await invoke("github_device_start");
    stopOAuthPoll();
    oauthState.deviceCode = start.device_code;
    oauthState.userCode = start.user_code;
    oauthState.url = start.verification_uri;
    oauthIntervalSec = Math.max(6, (start.interval || 5) + 1);
    $("oauthUserCode").textContent = start.user_code;
    $("oauthPollStatus").textContent = "正在等待你在浏览器点击 Authorize...";
    $("oauthIdleWrap").classList.add("hidden");
    $("oauthPendingWrap").classList.remove("hidden");
    showToast("已复制配对码并打开 GitHub，粘贴授权即可！");

    const sid = oauthSessionId;
    oauthPollTimer = setTimeout(() => runOAuthPollTick(sid), oauthIntervalSec * 1000);
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "使用 GitHub 账号一键登录 →";
  }
});

$("btnCopyOAuthCode").addEventListener("click", () => copyText(oauthState.userCode, "已复制配对码：" + oauthState.userCode));
$("btnOpenOAuthUrl").addEventListener("click", () => openUrl(oauthState.url || "https://github.com/login/device"));
$("btnManualPollOAuth").addEventListener("click", () => {
  if (!oauthState.deviceCode || oauthPollBusy) return;
  if (oauthPollTimer) {
    clearTimeout(oauthPollTimer);
    oauthPollTimer = null;
  }
  $("oauthPollStatus").textContent = "正在立即向 GitHub 核验授权状态...";
  runOAuthPollTick(oauthSessionId);
});
$("btnCancelOAuth").addEventListener("click", () => {
  stopOAuthPoll();
  $("oauthPendingWrap").classList.add("hidden");
  $("oauthIdleWrap").classList.remove("hidden");
});

async function loadOAuthRepos() {
  const el = $("oauthReposList");
  el.textContent = "正在扫描你的个人 Orchestrator 仓库...";
  try {
    const resp = await invoke("github_discover_repos");
    oauthState.username = resp.username;
    oauthState.repos = resp.repos || [];
    $("oauthUserBadge").textContent = `✅ 已授权 GitHub 账号：@${resp.username}（自动发现 ${oauthState.repos.length} 个灵魂仓库）`;
    renderOAuthRepos();
  } catch (e) {
    el.textContent = String(e);
  }
}

function renderOAuthRepos() {
  const el = $("oauthReposList");
  if (!oauthState.repos.length) {
    el.innerHTML = `<div class="muted" style="margin:0;">尚未发现名称含 Orchestrator 的仓库。直接在下方输入名称（如 <code>Orchestrator</code>）点「+ 从模板一键建私有库」即可秒建！</div>`;
    return;
  }
  el.innerHTML = oauthState.repos
    .map(
      (r, idx) => `<label class="habit-row" style="cursor:pointer;">
        <div style="display:flex;align-items:center;gap:8px;flex:1;">
          <input type="checkbox" name="oauthRepoSelect" value="${escapeHtml(r.clone_url)}" checked />
          <div class="habit-main">
            <span><strong>${escapeHtml(r.full_name)}</strong> ${r.private ? '<span class="badge">Private</span>' : ''}</span>
            <span class="habit-meta">自动映射 Skill：<code>${idx === 0 ? "/my-orch" : "/orch-" + escapeHtml(r.slug)}</code></span>
          </div>
        </div>
      </label>`
    )
    .join("");
}

$("btnRefreshOAuthRepos").addEventListener("click", loadOAuthRepos);

$("btnCreateRepoFromTpl").addEventListener("click", async () => {
  const name = $("newRepoNameInput").value.trim() || "Orchestrator";
  const btn = $("btnCreateRepoFromTpl");
  btn.disabled = true;
  btn.textContent = "创建中...";
  try {
    const created = await invoke("github_create_repo", { repoName: name });
    $("newRepoNameInput").value = "";
    showToast(`已从公开模板新建私有仓库：${created.full_name}！`);
    await loadOAuthRepos();
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "+ 从模板一键建私有库";
  }
});

$("btnMountOAuthCapsules").addEventListener("click", async () => {
  const repoUrls = Array.from(document.querySelectorAll('input[name="oauthRepoSelect"]:checked')).map((el) => el.value);
  const selectedHosts = Array.from(document.querySelectorAll('input[name="hostSelect"]:checked')).map((el) => el.value);
  if (!repoUrls.length) {
    showToast("请至少勾选一个灵魂仓库（或先点一键建私有库）", true);
    return;
  }
  if (!selectedHosts.length) {
    showToast("请至少勾选一个要挂载的桌面主控", true);
    return;
  }
  await runMountWizard(
    () => invoke("mount_capsules", { repoUrls, selectedHosts, githubUser: oauthState.username }),
    selectedHosts
  );
});

$("btnWizRestart").addEventListener("click", async () => {
  try {
    const r = await invoke("restart_workbuddy");
    showToast(r.message);
    enterWizardStep(3);
  } catch (e) {
    showToast(String(e), true);
  }
});

$("btnWizStep2Done").addEventListener("click", async () => {
  const st = await invoke("get_status");
  if (st.needs_workbuddy_approval) {
    enterWizardStep(3);
  } else {
    await invoke("complete_login");
    wizardStep = 0;
    await refreshStatus();
  }
});

$("btnWizStep3Done").addEventListener("click", async () => {
  stopApprovalPoll();
  await invoke("complete_login");
  wizardStep = 0;
  showToast("已进入已登录主面板！");
  await refreshStatus();
});

$("btnCancelLogin").addEventListener("click", async () => {
  stopApprovalPoll();
  try {
    await invoke("cancel_login");
    wizardStep = 0;
    showToast("已取消登录并清理临时挂载，回到未登录状态。");
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  }
});

// ==================== PHASE 3 EVENTS ====================
$("btnCopyGuestDir").addEventListener("click", () => {
  if (statusData?.guest_dir) copyText(statusData.guest_dir, "已复制本地临时仓库地址");
});
$("btnOpenGuestDir").addEventListener("click", async () => {
  try {
    const r = await invoke("open_guest_folder");
    showToast(r.message);
  } catch (e) {
    showToast(String(e), true);
  }
});
$("btnCopySkillCmd").addEventListener("click", () =>
  copyText(statusData?.skill_command || "/my-orch", "已复制 /my-orch，直接发进 WorkBuddy 即可确认调用！")
);
$("btnCopyGuestPrompt").addEventListener("click", async () => {
  try {
    await invoke("copy_guest_prompt");
    showToast("已复制完整访客隔离首句！");
  } catch (e) {
    showToast(String(e), true);
  }
});
$("btnRefreshDash").addEventListener("click", refreshStatus);
$("btnRefreshHabits").addEventListener("click", loadHabitsList);

function renderHostSelector(hosts, gridId, inputName) {
  const grid = $(gridId);
  if (!grid || grid.dataset.rendered === "1") return;
  grid.dataset.rendered = "1";
  grid.innerHTML = hosts
    .map((h) => {
      const checked = h.detected && (h.id === "workbuddy" || h.id === "antigravity") ? "checked" : "";
      const tag = h.detected ? `<span class="ok-text" style="font-size:11px;">已检测</span>` : `<span class="off-text" style="font-size:11px;">未检测到</span>`;
      return `<label class="host-opt">
        <input type="checkbox" name="${inputName}" value="${escapeHtml(h.id)}" ${checked} />
        <div class="host-opt-body">
          <div class="host-opt-title"><span>${escapeHtml(h.display_name)}</span>${tag}</div>
          <span class="host-opt-sub">触发：<code>${escapeHtml(h.trigger_hint)}</code></span>
        </div>
      </label>`;
    })
    .join("");
}

function renderDashboardCapsules(capsules) {
  const el = $("dashCapsulesList");
  if (!el) return;
  if (!capsules || capsules.length === 0) {
    el.innerHTML = `<div class="muted" style="margin:0;">当前运行在单仓库模式。</div>`;
    return;
  }
  el.innerHTML = capsules
    .map(
      (c) => `<div class="habit-row">
        <div class="habit-main">
          <span><strong>${escapeHtml(c.repo_name)}</strong> ${c.is_default ? '<span class="badge badge-green">默认主库</span>' : ''}</span>
          <span class="habit-meta">Skill：<code>${escapeHtml(c.skill_command)}</code> · 体积 ${escapeHtml(c.size_human)} · 待同步 ${c.dirty_count} 项</span>
        </div>
        <div style="display:flex;gap:6px;align-items:center;">
          <button class="btn-mini" data-cap-copy="${escapeHtml(c.skill_command)}">复制口令</button>
          ${c.is_default ? "" : `<button class="btn-mini btn-mini-accent" data-cap-default="${escapeHtml(c.slug)}">设为默认</button>`}
        </div>
      </div>`
    )
    .join("");

  el.querySelectorAll("[data-cap-copy]").forEach((btn) => {
    btn.addEventListener("click", () => copyText(btn.dataset.capCopy, `已复制 ${btn.dataset.capCopy}`));
  });
  el.querySelectorAll("[data-cap-default]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        const res = await invoke("switch_default_capsule", { slug: btn.dataset.capDefault });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
}

function renderMountedHosts(hosts) {
  const wrap = $("dashMountedHosts");
  if (!wrap) return;
  const active = hosts.filter((h) => h.mounted);
  wrap.innerHTML = active
    .map((h) => `<span class="host-chip">${escapeHtml(h.display_name)} · ${escapeHtml(h.trigger_hint)}</span>`)
    .join("");
}

function renderSubHarnesses(list) {
  const grid = $("subHarnessGrid");
  if (!grid) return;
  grid.innerHTML = list
    .map((h) => {
      let badgeHtml = "";
      let actionsHtml = "";

      if (h.is_current_host) {
        badgeHtml = `<strong class="off-text">当前主控（防递归屏蔽）</strong>`;
        actionsHtml = `<span class="meta-label">当前宿主本身</span>`;
      } else if (!h.installed) {
        badgeHtml = `<strong class="off-text">未安装</strong>`;
        actionsHtml = h.install_url
          ? `<button class="btn-mini btn-mini-accent" data-h-open="${escapeHtml(h.install_url)}">下载 / 安装指引 →</button>`
          : `<span class="meta-label">手动安装 ${escapeHtml(h.binary)}</span>`;
      } else if (!h.logged_in) {
        badgeHtml = `<strong class="warn-text">已安装 · 未登录</strong>`;
        actionsHtml = `<button class="btn-mini btn-mini-accent" data-h-login="${escapeHtml(h.id)}">去登录 →</button>`;
      } else {
        badgeHtml = h.enabled
          ? `<strong class="ok-text">已登录 · 可调用${h.supports_acp ? " (ACP)" : ""}</strong>`
          : `<strong class="off-text">已登录 · 已停用</strong>`;
        actionsHtml = `
          <label class="switch-wrap">
            <input type="checkbox" data-h-toggle="${escapeHtml(h.id)}" ${h.enabled ? "checked" : ""} />
            <span>${h.enabled ? "已开启" : "已关闭"}</span>
          </label>
          <button class="btn-mini" data-h-switch="${escapeHtml(h.id)}">切换账号</button>
        `;
      }

      return `<div class="engine-card">
        <div class="engine-top">
          <span class="engine-title">${escapeHtml(h.display_name)}</span>
          ${badgeHtml}
        </div>
        <div class="engine-actions">${actionsHtml}</div>
      </div>`;
    })
    .join("");

  grid.querySelectorAll("[data-h-open]").forEach((btn) => {
    btn.addEventListener("click", () => openUrl(btn.dataset.hOpen));
  });
  grid.querySelectorAll("[data-h-login]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        const msg = await invoke("launch_harness_auth", { harnessId: btn.dataset.hLogin, switchAccount: false });
        showToast(msg);
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
  grid.querySelectorAll("[data-h-switch]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        const msg = await invoke("launch_harness_auth", { harnessId: btn.dataset.hSwitch, switchAccount: true });
        showToast(msg);
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
  grid.querySelectorAll("[data-h-toggle]").forEach((chk) => {
    chk.addEventListener("change", async () => {
      try {
        const msg = await invoke("toggle_sub_harness", { harnessId: chk.dataset.hToggle, enabled: chk.checked });
        showToast(msg);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
}

async function loadHabitsList() {
  const el = $("habitsList");
  if (!el || !invoke) return;
  try {
    const items = await invoke("list_habits");
    if (!items || items.length === 0) {
      el.innerHTML = `<div class="muted" style="margin:0;">暂无已沉淀的习惯。在 WorkBuddy 中说「记住一个习惯：…」即可自动记录。</div>`;
      return;
    }
    el.innerHTML = items
      .map(
        (h) => `<div class="habit-row">
          <div class="habit-main">
            <span>${escapeHtml(h.text)}</span>
            <span class="habit-meta">${escapeHtml(h.category)} · ${h.date}${h.source_host && h.source_host !== "seed" ? " · via:" + escapeHtml(h.source_host) : ""}</span>
          </div>
          <button class="btn-del" data-del-id="${escapeHtml(h.id)}">撤销</button>
        </div>`
      )
      .join("");
    el.querySelectorAll("[data-del-id]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        try {
          const msg = await invoke("delete_habit", { target: btn.dataset.delId });
          showToast(msg);
          await loadHabitsList();
          await refreshStatus();
        } catch (e) {
          showToast(String(e), true);
        }
      });
    });
  } catch (e) {
    el.textContent = String(e);
  }
}

function escapeHtml(s) {
  return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

// Logout Modal
function syncLogoutTokenVisibility() {
  const dirtyCount = statusData?.dirty_files?.length || 0;
  const needTok = dirtyCount > 0 && $("chkLogoutPush").checked && !statusData?.has_in_memory_token;
  $("logoutTokenBox").classList.toggle("hidden", !needTok);
}

$("btnOpenLogout").addEventListener("click", async () => {
  await refreshStatus();
  const dirty = statusData?.dirty_files || [];
  if (dirty.length > 0) {
    $("logoutDirtyInfo").textContent = `本次新沉淀记忆（${dirty.length} 项）：\n` + dirty.join("\n");
    $("chkLogoutPush").disabled = false;
    $("chkLogoutPush").checked = true;
  } else {
    $("logoutDirtyInfo").textContent = "本次未产生新的记忆文件变更。";
    $("chkLogoutPush").checked = false;
    $("chkLogoutPush").disabled = true;
  }
  $("chkKeepMcpSkill").checked = false;
  syncLogoutTokenVisibility();
  $("logoutModal").classList.remove("hidden");
});

$("chkLogoutPush").addEventListener("change", syncLogoutTokenVisibility);
$("btnToggleLogoutToken").addEventListener("click", () => {
  const inp = $("logoutTokenInput");
  const isPwd = inp.type === "password";
  inp.type = isPwd ? "text" : "password";
  $("btnToggleLogoutToken").textContent = isPwd ? "隐藏密文" : "显示明文";
});
$("btnCloseLogout").addEventListener("click", () => $("logoutModal").classList.add("hidden"));
$("btnCancelLogout").addEventListener("click", () => $("logoutModal").classList.add("hidden"));

$("btnConfirmLogout").addEventListener("click", async () => {
  const pushToCloud = !$("chkLogoutPush").disabled && $("chkLogoutPush").checked;
  const keepMcpAndSkill = $("chkKeepMcpSkill").checked;
  const cleanChatMode = document.querySelector('input[name="chatClean"]:checked')?.value || "current";
  const tokenOverride = $("logoutTokenInput").value.trim() || null;

  const btn = $("btnConfirmLogout");
  btn.disabled = true;
  btn.textContent = "正在登出并清理...";
  try {
    const res = await invoke("leave_guest", {
      pushToCloud,
      keepMcpAndSkill,
      cleanChatMode,
      tokenOverride,
    });
    $("logoutTokenInput").value = "";
    $("logoutModal").classList.add("hidden");
    showToast(res.message);
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "确认登出";
  }
});

// ==================== API VAULT MANAGER ====================
let apiVaultState = { exists: false, unlocked: true, models: [] };
let currentApiProvider = "custom";

const API_PRESETS = {
  openrouter: { provider: "openrouter", id: "or-sonnet", name: "OpenRouter Claude", url: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", strengths: "跨家高质量编码与长文写作" },
  deepseek: { provider: "deepseek", id: "deepseek-r1", name: "DeepSeek R1", url: "https://api.deepseek.com/v1", model: "deepseek-reasoner", strengths: "低成本深度推理与中文分析" },
  openai: { provider: "openai", id: "gpt-4.1-mini", name: "OpenAI GPT-4.1 Mini", url: "https://api.openai.com/v1", model: "gpt-4.1-mini", strengths: "高速结构化提取与日常批处理" },
  gemini: { provider: "gemini", id: "gemini-flash", name: "Gemini 2.5 Flash", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-2.5-flash", strengths: "超长上下文检索与快速总结" },
  ollama: { provider: "ollama", id: "ollama-local", name: "本地 Ollama", url: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:14b", strengths: "完全离线本地推理，零隐私外泄" },
};

async function loadApiVault() {
  if (!invoke) return;
  try {
    apiVaultState = await invoke("api_vault_status");
    renderApiVault();
  } catch (e) {
    $("apiModelsList").textContent = String(e);
  }
}

function renderApiVault() {
  const lockedEl = $("apiVaultLocked");
  const listEl = $("apiModelsList");
  const addBtn = $("btnOpenAddApi");

  if (apiVaultState.exists && !apiVaultState.unlocked) {
    lockedEl.classList.remove("hidden");
    listEl.classList.add("hidden");
    addBtn.classList.add("hidden");
    return;
  }
  lockedEl.classList.add("hidden");
  listEl.classList.remove("hidden");
  addBtn.classList.remove("hidden");

  const models = apiVaultState.models || [];
  if (models.length === 0) {
    listEl.innerHTML = `<div class="muted" style="margin:0;">尚未添加 API 子模型。点击右上角「+ 添加 API 模型」，配置将以 AES-256-GCM 加密存入云端。</div>`;
    return;
  }
  listEl.innerHTML = models
    .map(
      (m) => `<div class="habit-row">
        <div class="habit-main">
          <span><strong>${escapeHtml(m.display_name)}</strong> <code>${escapeHtml(m.id)}</code></span>
          <span class="habit-meta">${escapeHtml(m.provider)} · ${escapeHtml(m.model_id)} · Key: ${escapeHtml(m.key_masked)}</span>
        </div>
        <div style="display:flex;align-items:center;gap:6px;">
          <label class="switch-wrap">
            <input type="checkbox" data-api-toggle="${escapeHtml(m.id)}" ${m.enabled ? "checked" : ""} />
          </label>
          <button class="btn-mini" data-api-test="${escapeHtml(m.id)}">测试</button>
          <button class="btn-del" data-api-del="${escapeHtml(m.id)}">删除</button>
        </div>
      </div>`
    )
    .join("");

  listEl.querySelectorAll("[data-api-toggle]").forEach((chk) => {
    chk.addEventListener("change", async () => {
      try {
        apiVaultState.models = await invoke("api_vault_toggle", { id: chk.dataset.apiToggle, enabled: chk.checked });
        showToast(`已${chk.checked ? "启用" : "停用"} API 模型：${chk.dataset.apiToggle}`);
        renderApiVault();
      } catch (e) { showToast(String(e), true); }
    });
  });
  listEl.querySelectorAll("[data-api-test]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      btn.disabled = true;
      btn.textContent = "测试中...";
      try {
        const msg = await invoke("api_vault_test", { id: btn.dataset.apiTest });
        showToast(msg);
      } catch (e) { showToast(String(e), true); }
      finally { btn.disabled = false; btn.textContent = "测试"; }
    });
  });
  listEl.querySelectorAll("[data-api-del]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        apiVaultState.models = await invoke("api_vault_delete", { id: btn.dataset.apiDel });
        showToast(`已删除 API 模型：${btn.dataset.apiDel}`);
        renderApiVault();
      } catch (e) { showToast(String(e), true); }
    });
  });
}

$("btnUnlockVault").addEventListener("click", async () => {
  const pass = $("vaultUnlockPass").value.trim();
  if (!pass) { showToast("请输入保险箱口令", true); return; }
  try {
    const models = await invoke("api_vault_unlock", { passphrase: pass });
    $("vaultUnlockPass").value = "";
    apiVaultState = { exists: true, unlocked: true, models };
    showToast("保险箱已解锁（仅存内存，登出自动擦除）！");
    renderApiVault();
  } catch (e) { showToast(String(e), true); }
});

$("btnOpenAddApi").addEventListener("click", () => {
  $("apiNewPassWrap").classList.toggle("hidden", apiVaultState.exists);
  $("addApiModal").classList.remove("hidden");
});
$("btnCloseAddApi").addEventListener("click", () => $("addApiModal").classList.add("hidden"));
$("btnCancelAddApi").addEventListener("click", () => $("addApiModal").classList.add("hidden"));

document.querySelectorAll("[data-preset]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const p = API_PRESETS[btn.dataset.preset];
    if (!p) return;
    currentApiProvider = p.provider;
    $("apiId").value = p.id;
    $("apiDisplayName").value = p.name;
    $("apiBaseUrl").value = p.url;
    $("apiModelId").value = p.model;
    $("apiStrengths").value = p.strengths;
  });
});

$("btnSaveApiModel").addEventListener("click", async () => {
  const entry = {
    id: $("apiId").value.trim(),
    display_name: $("apiDisplayName").value.trim() || $("apiId").value.trim(),
    provider: currentApiProvider,
    base_url: $("apiBaseUrl").value.trim(),
    model_id: $("apiModelId").value.trim(),
    api_key: $("apiKey").value.trim(),
    strengths: $("apiStrengths").value.trim(),
    enabled: true,
  };
  if (!entry.id || !entry.base_url || !entry.model_id) {
    showToast("请填写模型短 ID、Base URL 和 Model ID", true);
    return;
  }
  const passphrase = $("apiNewPass").value.trim() || null;
  try {
    const models = await invoke("api_vault_upsert", { passphrase, entry });
    apiVaultState = { exists: true, unlocked: true, models };
    ["apiId", "apiDisplayName", "apiBaseUrl", "apiModelId", "apiKey", "apiStrengths", "apiNewPass"].forEach((k) => ($(k).value = ""));
    $("addApiModal").classList.add("hidden");
    showToast("已用 AES-256-GCM 加密保存 API 模型（登出时将密文同步回云端）！");
    renderApiVault();
    await refreshStatus();
  } catch (e) { showToast(String(e), true); }
});

// Close-window guard when still mounted
if (window.__TAURI__?.event?.listen) {
  window.__TAURI__.event.listen("close-requested-while-mounted", () => {
    $("closeGuardModal").classList.remove("hidden");
  });
}
$("btnCloseGuardCancel").addEventListener("click", () => $("closeGuardModal").classList.add("hidden"));
$("btnCloseGuardForce").addEventListener("click", () => invoke("force_close_window"));
$("btnCloseGuardLogout").addEventListener("click", () => {
  $("closeGuardModal").classList.add("hidden");
  $("btnOpenLogout").click();
});

refreshStatus();
