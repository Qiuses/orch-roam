const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;
const $ = (id) => document.getElementById(id);

let statusData = null;
let currentTab = "workbench";
let currentLang = localStorage.getItem("orch_lang") || "zh";
let durationTimer = null;
let wbApprovalTimer = null;
let jobsPollTimer = null;
let toastTimer = null;

// OAuth state
let loginOAuth = { timer: null, busy: false, intervalSec: 6, sid: 0, deviceCode: "", userCode: "", url: "", username: "", repos: [] };
let addOAuth = { timer: null, busy: false, intervalSec: 6, sid: 0, deviceCode: "", userCode: "", url: "", username: "", repos: [] };
let pendingAppendCtx = null;

// Panel states
let currentOrchSlug = "";
let currentOrchCfg = null;
let currentMemSlug = "__all__";
let allHabitsCache = [];
let apiVaultState = { exists: false, unlocked: true, models: [] };

// Jobs & Swarm state
let jobsFilter = "running";
let jobsSnap = null;

// Extensions state (CC Switch parity)
let extType = "skills";
let extCapsuleSlug = "";
let extSnap = null;
let extSkillTab = "installed"; // "installed" | "cloud"
let extSkillFilter = "all"; // "all" | "cloud" | "local" | "warning"
let extSearchKw = "";
let extBannerDismissed = false;
let extPluginTab = "installed"; // "installed" | "cloud"
let extPluginHost = "antigravity";
let extPromptTarget = "cloud"; // "cloud" | "antigravity" | "workbuddy" | "codex" | "claude"

// Capsule Doc Editor state
let capDocState = { slug: "", docs: [], activeIdx: 0 };

// Sessions state (CC Switch parity)
let sessScope = "local";
let sessGroup = "project";
let sessCapsuleSlug = "";
let sessCache = [];
let sessAllLocalCache = [];
let sessOpenGroups = new Set();
let sessGroupsInitialized = false;
let sessSelected = new Set();
let lastPreviewText = "";

// Memory Center 5-tab state
let currentMemTab = "habits"; // "habits" | "procedures" | "decisions" | "pitfalls" | "evolution"
let memSearchKw = "";
let memProceduresCache = [];
let memDecisionsCache = [];
let memPitfallsCache = "";
let memEvolutionsCache = [];

// Create Repo Modal state
let createRepoRole = "workspace";

// ==================== I18N (中 / EN) ====================
const I18N = {
  zh: {
    brand_sub: "随身个人 Agent · 跨机漫游",
    app_sub: "跨宿主异步工作台",
    help: "使用帮助",
    login_title: "连接你的个人记忆库",
    login_sub: "一键登录 GitHub 自动连接全部个人仓库，按需接入各大桌面 AI 软件。",
    gh_login_title: "GitHub 一键登录",
    gh_login_btn: "使用 GitHub 账号一键登录",
    grp_core: "核心工作区",
    grp_assets: "资产与编排",
    grp_roam: "漫游扩展与记录",
    nav_workbench: "工作台",
    nav_jobs: "委派任务",
    nav_repos: "仓库与账号",
    nav_orch: "编排策略",
    nav_engines: "模型与引擎",
    nav_ext: "扩展中心",
    nav_sessions: "会话历史",
    nav_memory: "记忆中心",
    usage_label: "本机追踪",
    safe_logout: "安全登出",
    wb_sub: "一键复制跨宿主触发口令，按主控独立检测 MCP 与 Skill 就绪状态。",
  },
  en: {
    brand_sub: "Portable Personal Agent",
    app_sub: "Cross-Host Async Workbench",
    help: "Help",
    login_title: "Connect Your Personal Memory",
    login_sub: "One-click GitHub login to mount all your repos across desktop AI apps.",
    gh_login_title: "One-Click GitHub Login",
    gh_login_btn: "Sign in with GitHub",
    grp_core: "WORKSPACE",
    grp_assets: "ASSETS & ORCHESTRATION",
    grp_roam: "ROAMING & HISTORY",
    nav_workbench: "Workbench",
    nav_jobs: "Delegated Jobs",
    nav_repos: "Repos & Accounts",
    nav_orch: "Orchestration",
    nav_engines: "Models & Engines",
    nav_ext: "Extensions",
    nav_sessions: "Sessions",
    nav_memory: "Memory",
    usage_label: "Local Trace",
    safe_logout: "Safe Logout",
    wb_sub: "Click any command to copy, and manage per-host MCP & Skill readiness safely.",
  },
};

function applyLang() {
  const dict = I18N[currentLang] || I18N.zh;
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    const key = el.dataset.i18n;
    if (dict[key]) el.textContent = dict[key];
  });
  const label = currentLang === "zh" ? "中 / EN" : "EN / 中";
  if ($("btnLangLogin")) $("btnLangLogin").textContent = label;
  if ($("btnLangApp")) $("btnLangApp").textContent = label;
}

function toggleLang() {
  currentLang = currentLang === "zh" ? "en" : "zh";
  localStorage.setItem("orch_lang", currentLang);
  applyLang();
}
$("btnLangLogin").addEventListener("click", toggleLang);
$("btnLangApp").addEventListener("click", toggleLang);

// ==================== CC SWITCH PROVIDER CATALOG (20+ PROVIDERS) ====================
const PROVIDER_CATALOG = [
  { id: "custom", cat: "custom", name: "自定义配置", home: "手动填写任意 OpenAI / Anthropic 兼容地址", keyUrl: "", baseUrl: "", model: "", protocol: "openai", strengths: "自定义端点或私有网关" },
  { id: "deepseek", cat: "vendor", name: "DeepSeek", home: "https://platform.deepseek.com", keyUrl: "https://platform.deepseek.com/api_keys", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-reasoner", protocol: "openai", strengths: "高性价比深度推理与中文代码分析" },
  { id: "kimi", cat: "vendor", name: "Kimi (Moonshot)", home: "https://platform.moonshot.cn", keyUrl: "https://platform.moonshot.cn/console/api-keys", baseUrl: "https://api.moonshot.cn/v1", model: "kimi-k2-0711-preview", protocol: "openai", strengths: "超长上下文文档阅读与中文写作" },
  { id: "zhipu", cat: "vendor", name: "智谱 GLM", home: "https://open.bigmodel.cn", keyUrl: "https://open.bigmodel.cn/usercenter/apikeys", baseUrl: "https://open.bigmodel.cn/api/paas/v4", model: "glm-4-plus", protocol: "openai", strengths: "中文任务理解与工具调用" },
  { id: "qwen", cat: "vendor", name: "阿里百炼 · 千问", home: "https://bailian.console.aliyun.com", keyUrl: "https://bailian.console.aliyun.com/?apiKey=1", baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1", model: "qwen-max", protocol: "openai", strengths: "全能中文推理与代码生成" },
  { id: "volcengine", cat: "cloud", name: "火山引擎 (豆包)", home: "https://console.volcengine.com/ark", keyUrl: "https://console.volcengine.com/ark/region:ark+cn-beijing/apiKey", baseUrl: "https://ark.cn-beijing.volces.com/api/v3", model: "doubao-1-5-pro-32k", protocol: "openai", strengths: "高速低延迟中文对话与多模态" },
  { id: "tencent", cat: "cloud", name: "腾讯云混元", home: "https://cloud.tencent.com", keyUrl: "https://console.cloud.tencent.com/hunyuan/api-key", baseUrl: "https://api.hunyuan.cloud.tencent.com/v1", model: "hunyuan-turbo", protocol: "openai", strengths: "腾讯云生态与中文问答" },
  { id: "minimax", cat: "vendor", name: "MiniMax", home: "https://platform.minimaxi.com", keyUrl: "https://platform.minimaxi.com/user-center/basic-information/interface-key", baseUrl: "https://api.minimax.chat/v1", model: "MiniMax-Text-01", protocol: "openai", strengths: "超长上下文与角色创作" },
  { id: "openai", cat: "vendor", name: "OpenAI API", home: "https://platform.openai.com", keyUrl: "https://platform.openai.com/api-keys", baseUrl: "https://api.openai.com/v1", model: "gpt-4.1-mini", protocol: "openai", strengths: "结构化提取、指令遵循与高速批处理" },
  { id: "anthropic", cat: "vendor", name: "Anthropic Claude", home: "https://console.anthropic.com", keyUrl: "https://console.anthropic.com/settings/keys", baseUrl: "https://api.anthropic.com", model: "claude-sonnet-4-20250514", protocol: "anthropic", strengths: "顶级代码审查、架构设计与长文润色" },
  { id: "gemini", cat: "vendor", name: "Google Gemini API", home: "https://aistudio.google.com", keyUrl: "https://aistudio.google.com/apikey", baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-2.5-flash", protocol: "openai", strengths: "百万级上下文检索与多模态分析" },
  { id: "xai", cat: "vendor", name: "xAI (Grok)", home: "https://console.x.ai", keyUrl: "https://console.x.ai", baseUrl: "https://api.x.ai/v1", model: "grok-3-mini", protocol: "openai", strengths: "实时信息推理与极速回答" },
  { id: "mistral", cat: "vendor", name: "Mistral AI", home: "https://console.mistral.ai", keyUrl: "https://console.mistral.ai/api-keys", baseUrl: "https://api.mistral.ai/v1", model: "codestral-latest", protocol: "openai", strengths: "轻量高速代码补全" },
  { id: "openrouter", cat: "platform", name: "OpenRouter", home: "https://openrouter.ai", keyUrl: "https://openrouter.ai/keys", baseUrl: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", protocol: "openai", strengths: "一站式路由全球 SOTA 模型" },
  { id: "siliconflow", cat: "platform", name: "硅基流动 SiliconFlow", home: "https://cloud.siliconflow.cn", keyUrl: "https://cloud.siliconflow.cn/account/ak", baseUrl: "https://api.siliconflow.cn/v1", model: "deepseek-ai/DeepSeek-R1", protocol: "openai", strengths: "国内极速开源模型聚合" },
  { id: "groq", cat: "platform", name: "Groq", home: "https://console.groq.com", keyUrl: "https://console.groq.com/keys", baseUrl: "https://api.groq.com/openai/v1", model: "llama-3.3-70b-versatile", protocol: "openai", strengths: "毫秒级超高速推理" },
  { id: "together", cat: "platform", name: "Together AI", home: "https://api.together.xyz", keyUrl: "https://api.together.xyz/settings/api-keys", baseUrl: "https://api.together.xyz/v1", model: "Qwen/Qwen2.5-Coder-32B-Instruct", protocol: "openai", strengths: "高并发开源模型推理" },
  { id: "ollama", cat: "local", name: "本地 Ollama", home: "http://127.0.0.1:11434", keyUrl: "https://ollama.com", baseUrl: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:14b", protocol: "openai", strengths: "100% 离线本地推理，零隐私外泄" },
  { id: "lmstudio", cat: "local", name: "本地 LM Studio", home: "http://127.0.0.1:1234", keyUrl: "https://lmstudio.ai", baseUrl: "http://127.0.0.1:1234/v1", model: "local-model", protocol: "openai", strengths: "本地图形化 GGUF/MLX 模型服务" },
];
let marketCategory = "all";
let selectedMarketProvider = PROVIDER_CATALOG[0];

// ==================== HELPERS ====================
function escapeHtml(s) {
  return String(s ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

function showToast(msg, isErr = false) {
  const el = $("toast");
  el.textContent = msg;
  el.className = isErr ? "toast toast-err" : "toast";
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add("hidden"), 3400);
}

async function copyText(text, btnEl = null, customToast = null) {
  try {
    if (invoke) await invoke("copy_text", { text });
    else await navigator.clipboard.writeText(text);
    if (btnEl) {
      const orig = btnEl.innerHTML;
      btnEl.classList.add("copied");
      btnEl.textContent = "✓ 已复制";
      setTimeout(() => {
        btnEl.classList.remove("copied");
        btnEl.innerHTML = orig;
      }, 1400);
    }
    if (customToast) showToast(customToast);
  } catch (e) {
    showToast("复制失败：" + e, true);
  }
}

async function openUrl(url) {
  if (!url) return;
  try {
    if (invoke) await invoke("open_url", { url });
    else window.open(url, "_blank");
  } catch (e) {
    showToast("打开链接失败：" + e, true);
  }
}

function formatDuration(ms) {
  if (!ms || ms < 0) return "00:00:00";
  const sec = Math.floor(ms / 1000);
  return [Math.floor(sec / 3600), Math.floor((sec % 3600) / 60), sec % 60]
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
}

function startDurationTicker(startedAtMs) {
  if (durationTimer) clearInterval(durationTimer);
  const tick = () => { $("dashDuration").textContent = startedAtMs ? formatDuration(Date.now() - startedAtMs) : "00:00:00"; };
  tick();
  durationTimer = setInterval(tick, 1000);
}

let wbApprovalNotified = false;

function stopWbApprovalWatcher() {
  if (wbApprovalTimer) { clearInterval(wbApprovalTimer); wbApprovalTimer = null; }
}

function syncWbApprovalWatcher(hosts) {
  const wbNeeds = (hosts || []).some((h) => h.id === "workbuddy" && h.status_code === "needs_mcp_approval");
  if (!wbNeeds) {
    stopWbApprovalWatcher();
    wbApprovalNotified = false;
    return;
  }
  if (wbApprovalTimer) return;
  let busy = false;
  wbApprovalTimer = setInterval(async () => {
    if (busy) return;
    busy = true;
    try {
      if (await invoke("check_mcp_approval")) {
        stopWbApprovalWatcher();
        if (!wbApprovalNotified) {
          wbApprovalNotified = true;
          showToast("已自动检测到 WorkBuddy 信任 my-orchestrator！");
        }
        await refreshStatus();
      }
    } catch (_) {} finally { busy = false; }
  }, 2000);
}

// ==================== NAVIGATION & MODALS ====================
function switchTab(tab) {
  currentTab = tab;
  document.querySelectorAll(".nav-item[data-tab]").forEach((btn) => btn.classList.toggle("active", btn.dataset.tab === tab));
  ["workbench", "jobs", "repos", "orchestration", "engines", "extensions", "sessions", "memory"].forEach((t) => {
    $(`panel-${t}`).classList.toggle("hidden", t !== tab);
  });
  if (tab === "jobs") loadJobsBoard();
  if (tab === "orchestration") loadOrchestrationPanel();
  if (tab === "engines") loadApiVault();
  if (tab === "extensions") loadExtensionsPanel();
  if (tab === "sessions") loadSessionsPanel();
  if (tab === "memory") loadHabits();
}

document.querySelectorAll(".nav-item[data-tab]").forEach((btn) => btn.addEventListener("click", () => switchTab(btn.dataset.tab)));
document.querySelectorAll("[data-close-modal]").forEach((btn) => {
  btn.addEventListener("click", () => {
    $(btn.dataset.closeModal).classList.add("hidden");
    if (btn.dataset.closeModal === "syncModal") closeLiveSync();
    if (btn.dataset.closeModal === "chatImportModal") resetImport();
    if (btn.dataset.closeModal === "receiveModal") resetReceive();
    if (btn.dataset.closeModal === "resumeModal") resetResume();
    if (btn.dataset.closeModal === "workspacePicker") resetWorkspacePicker();
    if (btn.dataset.closeModal === "addAccountModal") stopOAuthFlow(addOAuth);
  });
});
document.querySelectorAll("[data-open]").forEach((btn) => btn.addEventListener("click", () => openUrl(btn.dataset.open)));
$("btnOpenGuideLogin").addEventListener("click", () => $("guideModal").classList.remove("hidden"));
$("btnOpenGuideSide").addEventListener("click", () => $("guideModal").classList.remove("hidden"));

// ==================== MAIN STATUS REFRESH ====================
async function refreshStatus() {
  if (!invoke) return;
  try {
    statusData = await invoke("get_status");
    renderAll();
    if (statusData.mounted) loadJobsBoard(true);
  } catch (e) {
    showToast("获取状态失败：" + e, true);
  }
}

function renderAll() {
  const s = statusData;
  if (!s) return;
  $("orphanNotice").classList.toggle("hidden", !s.unregistered_workspace);
  $("staleHostNotice").classList.toggle("hidden", !!s.mounted || !!s.unregistered_workspace || !s.mounted_hosts?.length);
  if (!s.mounted) {
    liveSync.receipts.clear();
    ++inbox.generation;
    inbox.expected.clear();
    inbox.verified.clear();
    inbox.draft=null;
    resetReceive();
    $("receiveModal").classList.add("hidden");
    recovery.dismissed = false;
    recovery.failures.clear();
    $("firstSteps").classList.add("hidden");
    $("view-login").classList.remove("hidden");
    $("view-app").classList.add("hidden");
    if (durationTimer) clearInterval(durationTimer);
    stopWbApprovalWatcher();
    if (jobsPollTimer) { clearInterval(jobsPollTimer); jobsPollTimer = null; }
    renderLoginHostCheckboxes(s.hosts || []);
    return;
  }

  $("logoutReceipt").classList.add("hidden");
  $("view-login").classList.add("hidden");
  $("view-app").classList.remove("hidden");
  startDurationTicker(s.started_at_ms);
  syncWbApprovalWatcher(s.hosts || []);
  if (!jobsPollTimer) {
    jobsPollTimer = setInterval(() => loadJobsBoard(true), 4000);
  }

  const caps = s.capsules || [];
  const hosts = s.hosts || [];
  const mountedHosts = hosts.filter((h) => h.mounted);
  const readyHosts = mountedHosts.filter((h) => h.ready);
  const attentionHosts = mountedHosts.filter((h) => !h.ready);
  const dirtyCount = (s.dirty_files || []).length;

  renderRecovery(s);
  $("navBadgeRepos").textContent = String(caps.length);
  $("navBadgeWorkbench").classList.toggle("hidden", attentionHosts.length === 0);
  $("navBadgeWorkbench").textContent = String(attentionHosts.length);
  $("logoutDirtyDot").classList.toggle("hidden", dirtyCount === 0);

  $("dashCapsuleCount").textContent = `${caps.length} 个`;
  $("dashReadyHosts").textContent = `${readyHosts.length} / ${mountedHosts.length}`;
  $("dashDirtyCount").textContent = dirtyCount > 0 ? `${dirtyCount} 项待同步` : "0 项";

  syncCapsuleSelectors(caps);
  renderQuickCmdGrid(caps, s.sub_harnesses || []);
  renderHostCenter(hosts, caps);
  renderAccountsAndCapsules(s.accounts || [], caps);
  renderSubHarnesses(s.sub_harnesses || []);

  if (currentTab === "orchestration") loadOrchestrationPanel();
  if (currentTab === "engines") loadApiVault();
  if (currentTab === "extensions") loadExtensionsPanel();
  if (currentTab === "sessions") loadSessionsPanel();
  if (currentTab === "memory") loadHabits();
}

function syncCapsuleSelectors(caps) {
  const opts = caps.map((c) => `<option value="${escapeHtml(c.slug)}">${escapeHtml(c.repo_name)}${c.is_default ? "（核心身份）" : ""}</option>`).join("");
  const defSlug = (caps.find((c) => c.is_default) || caps[0])?.slug || "";
  if (!currentOrchSlug || !caps.some((c) => c.slug === currentOrchSlug)) currentOrchSlug = defSlug;
  if (!extCapsuleSlug || !caps.some((c) => c.slug === extCapsuleSlug)) extCapsuleSlug = defSlug;
  if (!sessCapsuleSlug || !caps.some((c) => c.slug === sessCapsuleSlug)) sessCapsuleSlug = defSlug;

  const lastRepo = $("syncRepo").value;
  $("syncRepo").innerHTML = opts;
  $("syncRepo").value = caps.some(c=>c.slug===lastRepo) ? lastRepo : defSlug;
  renderSyncCard();
  pollInbox();
  $("orchCapsuleSelect").innerHTML = opts;
  $("orchCapsuleSelect").value = currentOrchSlug;
  $("extCapsuleSelect").innerHTML = opts;
  $("extCapsuleSelect").value = extCapsuleSlug;
  $("sessCapsuleSelect").innerHTML = opts;
  $("sessCapsuleSelect").value = sessCapsuleSlug;
  $("sessTargetCapsule").innerHTML = opts;
  $("sessTargetCapsule").value = sessCapsuleSlug;

  $("memCapsuleSelect").innerHTML = `<option value="__all__">全部已挂载仓库（跨库检索）</option>` + opts;
  $("memCapsuleSelect").value = currentMemSlug || "__all__";
}

function renderLoginHostCheckboxes(hosts) {
  const renderInto = (elId, inputName) => {
    const el = $(elId);
    if (!el || el.children.length > 0) return;
    el.innerHTML = hosts
      .map((h) => {
        const checked = h.detected && (h.id === "workbuddy" || h.id === "antigravity") ? "checked" : "";
        return `<label class="host-check-tile"><input type="checkbox" name="${inputName}" value="${escapeHtml(h.id)}" ${checked} /><span><strong>${escapeHtml(h.display_name)}</strong>${h.detected ? "" : " <span class='muted'>(未检测到)</span>"}</span></label>`;
      })
      .join("");
  };
  renderInto("oauthHostsList", "oauthHostSelect");
  renderInto("manualHostsList", "manualHostSelect");
}

// ==================== PANEL 1: COSPAN QUICK COMMAND GRID & HOST CENTER ====================
function renderQuickCmdGrid(caps, subs) {
  const items = [
    { icon: "ID", cmd: "/orch-core", desc: "仅核心身份" },
    { icon: "ALL", cmd: "/orch-all", desc: "核心身份 + 全部已开启场景" },
    { icon: "FLW", cmd: "/orch-flow", desc: "多模型异步协作流水线" },
  ];
  for (const h of subs) {
    if (!h.callable) continue;
    const shortId = h.id === "antigravity" ? "agy" : h.id;
    items.push({ icon: shortId.slice(0, 3).toUpperCase(), cmd: `/orch-${shortId}`, desc: `点名委派 ${h.display_name}` });
  }
  for (const c of caps) {
    if (!c.is_default && c.role === "workspace" && c.enabled_in_all) {
      items.push({ icon: "WS", cmd: `/${c.skill_name}`, desc: `聚焦 ${c.repo_name}` });
    }
  }
  $("quickCmdGrid").innerHTML = items
    .map(
      (it) => `<button class="cmd-tile" data-cmd-copy="${escapeHtml(it.cmd)}">
        <span class="cmd-icon">${escapeHtml(it.icon)}</span>
        <span class="cmd-code">${escapeHtml(it.cmd)}</span>
        <span class="cmd-desc">${escapeHtml(it.desc)}</span>
      </button>`
    )
    .join("");
  $("quickCmdGrid").querySelectorAll("[data-cmd-copy]").forEach((btn) => {
    btn.addEventListener("click", () => copyText(btn.dataset.cmdCopy, btn));
  });
}

function renderHostCenter(hosts, caps) {
  const el = $("hostCenterList");
  el.innerHTML = hosts
    .map((h) => {
      const dotCls = h.status_code === "ready" ? "dot-green" : h.status_code === "not_mounted" ? "dot-gray" : "dot-amber";
      const badgeCls = h.status_code === "ready" ? "badge-green" : h.status_code === "not_mounted" ? "" : "badge-amber";
      const cardCls = h.ready ? "host-card ready" : h.mounted ? "host-card needs-action" : "host-card";

      let bodyHtml = "";
      if (h.mounted && !h.ready) {
        const stepsHtml = (h.guidance_steps || []).map((s) => `<li>${escapeHtml(s)}</li>`).join("");
        const actionBtns =
          h.status_code === "needs_skills"
            ? `<button class="btn btn-primary btn-sm" data-host-sync-skills="${escapeHtml(h.id)}">一键添加缺失 Skill</button>`
            : `<button class="btn btn-primary btn-sm" data-host-restart="${escapeHtml(h.id)}">${h.running ? `单独重启 ${h.display_name}` : `启动 ${h.display_name}`}</button>
               <button class="btn btn-secondary btn-sm" data-host-reloaded="${escapeHtml(h.id)}">我已手动重载</button>
               <button class="btn btn-ghost btn-sm" data-host-recheck="${escapeHtml(h.id)}">重新检测</button>`;
        bodyHtml = `<div class="host-guidance"><ol>${stepsHtml}</ol><div class="host-actions">${actionBtns}</div></div>`;
      } else if (h.ready) {
        const defaultCap = caps.find((c) => c.is_default) || caps[0];
        let chips = "";
        if (h.id === "claude") {
          const names = ["orch-core", "orch-all", "orch-flow", ...caps.map((c) => c.skill_name)].filter((v, i, a) => a.indexOf(v) === i);
          chips = `<span class="muted">点左下角 <code>+</code> 选 Prompt：</span>` + names.map((n) => `<button class="skill-chip-btn" data-copy-raw="${escapeHtml(n)}">${escapeHtml(n)}</button>`).join("");
        } else {
          const p = h.trigger_prefix || "/";
          chips = `<button class="skill-chip-btn primary-chip" data-copy-raw="${escapeHtml(p + "orch-all")}">${escapeHtml(p + "orch-all")}</button>
                   <button class="skill-chip-btn" data-copy-raw="${escapeHtml(p + "orch-core")}">${escapeHtml(p + "orch-core")}</button>` +
            caps.map((c) => `<button class="skill-chip-btn" data-copy-raw="${escapeHtml(p + c.skill_name)}" title="${escapeHtml(c.repo_name)}">${escapeHtml(p + c.skill_name)}</button>`).join("");
        }
        bodyHtml = `<div class="host-ready-bar"><div class="skill-copy-row">${chips}<button class="btn btn-secondary btn-sm" style="margin-left:auto;" data-copy-guest-host="${escapeHtml(h.id)}" data-copy-guest-slug="${escapeHtml(defaultCap?.slug || "")}">复制隔离首句</button></div></div>`;
      }

      return `<div class="${cardCls}">
        <div class="host-card-head">
          <div class="host-identity">
            <span class="dot ${dotCls}"></span>
            <div>
              <div class="host-name">${escapeHtml(h.display_name)} <span class="badge ${badgeCls}" style="margin-left:6px;">${escapeHtml(h.status_label)}</span> ${h.running ? '<span class="badge badge-blue">运行中</span>' : ""}</div>
              <div class="host-sub">${escapeHtml(h.note)}</div>
            </div>
          </div>
          <div style="display:flex;align-items:center;gap:10px;">
            ${h.ready && h.running ? `<button class="btn btn-ghost btn-sm" data-host-restart="${escapeHtml(h.id)}">重启</button>` : ""}
            <label class="toggle"><input type="checkbox" data-host-toggle="${escapeHtml(h.id)}" ${h.mounted ? "checked" : ""} /><span class="toggle-slider"></span></label>
          </div>
        </div>
        ${bodyHtml}
      </div>`;
    })
    .join("");

  el.querySelectorAll("[data-host-toggle]").forEach((chk) => chk.addEventListener("change", async () => {
    try { showToast((await invoke(chk.checked ? "enable_host" : "disable_host", { hostId: chk.dataset.hostToggle })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); await refreshStatus(); }
  }));
  el.querySelectorAll("[data-host-restart]").forEach((btn) => btn.addEventListener("click", async () => {
    btn.disabled = true;
    try { showToast((await invoke("restart_single_host", { hostId: btn.dataset.hostRestart })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); btn.disabled = false; }
  }));
  el.querySelectorAll("[data-host-reloaded]").forEach((btn) => btn.addEventListener("click", async () => {
    await invoke("mark_host_restarted_cmd", { hostId: btn.dataset.hostReloaded });
    showToast("已标记为最新重载状态");
    await refreshStatus();
  }));
  el.querySelectorAll("[data-host-recheck]").forEach((btn) => btn.addEventListener("click", refreshStatus));
  el.querySelectorAll("[data-host-sync-skills]").forEach((btn) => btn.addEventListener("click", async () => {
    try { showToast((await invoke("sync_host_skills_cmd", { hostId: btn.dataset.hostSyncSkills })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); }
  }));
  el.querySelectorAll("[data-copy-raw]").forEach((btn) => btn.addEventListener("click", () => copyText(btn.dataset.copyRaw, btn)));
  el.querySelectorAll("[data-copy-guest-host]").forEach((btn) => btn.addEventListener("click", async () => {
    try {
      await invoke("copy_guest_prompt", { hostId: btn.dataset.copyGuestHost, capsuleSlug: btn.dataset.copyGuestSlug || null });
      const o = btn.textContent; btn.textContent = "✓ 已复制"; setTimeout(() => (btn.textContent = o), 1400);
    } catch (e) { showToast(String(e), true); }
  }));
}

// ==================== PANEL 2: DELEGATED JOBS & SWARM BOARD ====================
let boardRequest = 0;
function boardWarning(message) {
  $("jobsWarning").textContent = message;
  $("jobsWarning").classList.toggle("hidden", !message);
}

function boardUsage(snap) {
  const total = snap.total_calls || 0;
  const unknown = snap.unknown_usage || 0;
  if (!total) return snap.active_calls?.length ? "等待结果" : "暂无已结束调用";
  if (unknown === total) return `${total} 次 · 用量未知`;
  return `${total} 次 · ~${snap.total_tokens_est} tok${unknown ? "（另有 " + unknown + " 次未知）" : ""}`;
}

async function loadJobsBoard(silent = false) {
  if (!invoke) return;
  const seq = ++boardRequest;
  try {
    const snapshot = await invoke("jobs_snapshot");
    if (seq !== boardRequest || !statusData?.mounted) return;
    jobsSnap = snapshot;
    boardWarning((snapshot.warnings || []).join(" · "));
    const runCnt = (jobsSnap.running_count || 0) + (jobsSnap.active_calls || []).length;
    $("navBadgeJobs").classList.toggle("hidden", runCnt === 0);
    $("navBadgeJobs").textContent = String(runCnt);
    $("sidebarUsageVal").textContent = boardUsage(jobsSnap);
    if (currentTab === "jobs" || !silent) renderJobsBoard();
  } catch (e) {
    if (seq !== boardRequest || !statusData?.mounted) return;
    boardWarning("看板刷新失败，当前内容可能已过期。请检查数据目录权限后刷新。");
    if (!silent) showToast("加载任务板失败：" + e, true);
  }
}

function renderTimings(traces) {
  const groups = new Map();
  for (const t of traces) {
    if (!["sync", "async"].includes(t.kind)) continue;
    const key = JSON.stringify([t.source, t.target, t.model, t.quick, t.kind]);
    if (!groups.has(key)) groups.set(key, {t, success:[], total:0});
    const group = groups.get(key);
    group.total++;
    if (t.ok) group.success.push(t.duration_ms);
  }
  const seconds = ms => (ms / 1000).toFixed(2) + " s";
  $("timingStats").classList.toggle("hidden", !groups.size);
  $("timingRows").innerHTML = Array.from(groups.values(), ({t, success, total}) => {
    success.sort((a,b) => a-b);
    const n = success.length;
    const median = (success[Math.floor((n-1)/2)] + success[Math.floor(n/2)]) / 2;
    const stats = [`成功 ${n}/${total}`, n ? "中位数 " + seconds(median) : "",
      n >= 20 ? "P95 " + seconds(success[Math.ceil(.95*n)-1]) : ""].filter(Boolean);
    const label = `${t.source} → ${t.target} · ${t.model || "default"} · ${t.kind === "async" ? "异步" : "同步"}${t.quick ? " · 轻量" : ""}`;
    return `<div class="card-title-row"><span>${escapeHtml(label)}</span><span>${stats.join(" · ")}</span></div>`;
  }).join("");
}

function renderJobsBoard() {
  if (!jobsSnap) return;
  $("jobsRunCnt").textContent = String(jobsSnap.running_count || 0);
  $("jobsAllCnt").textContent = String((jobsSnap.jobs || []).length);
  $("tracesSummaryTitle").textContent = boardUsage(jobsSnap);
  const active = j => ["running", "cancelling"].includes(j.status);

  // Swarm Overview
  const latestFlow = (jobsSnap.flows || [])[0];
  if (latestFlow && latestFlow.groups.some(g => g.job_ids.some(id => jobsSnap.jobs.some(j => j.id === id)))) {
    const ids = latestFlow.groups.flatMap(g => g.job_ids);
    const members = jobsSnap.jobs.filter(j => ids.includes(j.id));
    $("swarmGoalBadge").textContent = members.some(active) ? "团队协作中" :
      members.length < ids.length ? "部分记录不可见" :
      members.every(j => j.status === "done") ? "全部完成" : "存在失败或取消";
    $("swarmOverviewCard").classList.remove("hidden");
    $("swarmGoalTitle").textContent = `协作目标：${latestFlow.goal}`;
    const jobMap = new Map((jobsSnap.jobs || []).map((j) => [j.id, j]));
    $("swarmGroupsGrid").innerHTML = (latestFlow.groups || [])
      .map((g) => {
        const total = g.job_ids.length || 1;
        const done = g.job_ids.filter((id) => jobMap.get(id)?.status === "done").length;
        const pct = Math.round((done / total) * 100);
        return `<div class="flow-group-box">
          <div style="display:flex;justify-content:space-between;font-size:12.5px;font-weight:600;">
            <span>${escapeHtml(g.name)}</span><span>${done} / ${total}</span>
          </div>
          <div class="progress-track"><div class="progress-fill" style="width:${pct}%;"></div></div>
        </div>`;
      })
      .join("");
  } else {
    $("swarmOverviewCard").classList.add("hidden");
  }

  // Jobs list
  const list = (jobsSnap.jobs || []).filter((j) => (jobsFilter === "running" ? active(j) : true));
  const retryOptions = [
    ...(statusData?.sub_harnesses || []).filter((h) => h.callable).map((h) => `<option value="${escapeHtml(h.id)}">${escapeHtml(h.display_name)}</option>`),
    ...(apiVaultState?.models || []).filter((m) => m.enabled).map((m) => `<option value="api:${escapeHtml(m.id)}">API: ${escapeHtml(m.display_name)}</option>`),
  ].join("");

  const opened = new Set(Array.from($("jobsList").querySelectorAll("details[open]"), d => d.dataset.output));
  const selected = new Map(Array.from($("jobsList").querySelectorAll(".retry-sel"), s => [s.dataset.retrySel, s.value]));
  if (!list.length) {
    $("jobsList").innerHTML = `<div class="empty-state"><strong>当前暂无${jobsFilter === "running" ? "运行中的" : ""}委派任务</strong>${jobsFilter === "running" && jobsSnap.jobs.length ? "点「近期」查看已结束的任务。" : "使用 /orch-codex、/orch-agy 或 /orch-flow 派发后台任务。同步调用见上方追踪。"}</div>`;
  } else {
    $("jobsList").innerHTML = list
      .map((j) => {
        const badge =
          j.status === "interrupted" ? `<span class="badge badge-red">连接中断 · 结果待核对</span>` :
          j.stalled ? `<span class="badge badge-red">已超过 3 分钟</span>` :
          j.status === "running" ? `<span class="badge badge-blue">运行中</span>` :
          j.status === "done" ? `<span class="badge badge-green">已完成</span>` :
          j.status === "cancelling" ? `<span class="badge">正在取消</span>` :
          j.status === "cancelled" ? `<span class="badge">已取消等待</span>` :
          `<span class="badge badge-red">失败</span>`;
        const sec = ((j.duration_ms || 0) / 1000).toFixed(1) + "s";
        const bodyOut = j.output || j.error || "";
        return `<div class="item-row" style="flex-direction:column;align-items:stretch;">
          <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap;">
            <div class="item-title">
              <strong>${escapeHtml(j.role || j.target)}</strong>
              <code>${escapeHtml(j.target)}</code>
              ${badge}
              ${j.worktree_path ? '<span class="badge">worktree 隔离</span>' : ""}
              <span class="muted">${sec}</span>
            </div>
            <div class="item-actions">
              ${j.status === "running" ? `<button class="btn btn-danger-outline btn-sm" data-job-cancel="${escapeHtml(j.id)}">请求取消</button>` : ""}
              ${(j.status === "failed" || (j.status === "cancelled" && j.readonly)) && retryOptions ? `<select class="retry-sel" data-retry-sel="${escapeHtml(j.id)}" style="width:130px;padding:4px 6px;font-size:11.5px;">${retryOptions}</select><button class="btn btn-primary btn-sm" data-job-retry="${escapeHtml(j.id)}">重新派发</button>` : ""}
              ${bodyOut ? `<button class="btn btn-secondary btn-sm" data-job-copy="${escapeHtml(j.id)}">复制结果</button>` : ""}
            </div>
          </div>
          <div class="item-meta" style="margin-top:4px;">${escapeHtml(j.prompt.slice(0, 140))}</div>
          <div class="item-meta">${escapeHtml(j.id)}${j.worktree_path ? " · 请在清理前取回改动 " + escapeHtml(j.worktree_path) : ""}</div>
          ${j.diff_summary ? `<div class="dirty-pre" style="margin:6px 0 0;">Worktree Diff:\n${escapeHtml(j.diff_summary)}</div>` : ""}
          ${bodyOut ? `<details data-output="${escapeHtml(j.id)}" ${opened.has(j.id) ? "open" : ""} style="margin-top:6px;"><summary class="muted" style="cursor:pointer;">查看完整输出 / 报错</summary><div class="dirty-pre" style="margin-top:6px;">${escapeHtml(bodyOut)}</div></details>` : ""}
        </div>`;
      })
      .join("");

    $("jobsList").querySelectorAll(".retry-sel").forEach(s => {
      const previous = selected.get(s.dataset.retrySel);
      if (previous && Array.from(s.options).some(o => o.value === previous)) s.value = previous;
    });
    $("jobsList").querySelectorAll("[data-job-cancel]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("jobs_cancel", { jobId: b.dataset.jobCancel })); await loadJobsBoard(); } catch (e) { showToast(String(e), true); }
    }));
    $("jobsList").querySelectorAll("[data-job-retry]").forEach((b) => b.addEventListener("click", async () => {
      const jid = b.dataset.jobRetry;
      const sel = $("jobsList").querySelector(`[data-retry-sel="${CSS.escape(jid)}"]`);
      try { await invoke("jobs_retry", { jobId: jid, newTarget: sel.value, newModel: null }); showToast("已切换引擎重新派发任务！"); await loadJobsBoard(); } catch (e) { showToast(String(e), true); }
    }));
    $("jobsList").querySelectorAll("[data-job-copy]").forEach((b) => b.addEventListener("click", () => {
      const j = (jobsSnap.jobs || []).find((x) => x.id === b.dataset.jobCopy);
      if (j) copyText(j.output || j.error || "", b);
    }));
  }

  // Board Feed
  const msgs = jobsSnap.board || [];
  $("boardFeed").innerHTML = msgs.length
    ? msgs.map((m) => `<div class="board-msg"><div class="board-msg-head"><span>${escapeHtml(m.ts)}</span><code>${escapeHtml(m.from_role)}</code> → <code>${escapeHtml(m.to_role || "@all")}</code><span class="badge ${m.kind === "alert" ? "badge-red" : m.kind === "report" ? "badge-green" : "badge-blue"}">${escapeHtml(m.kind)}</span></div><div>${escapeHtml(m.content)}</div></div>`).join("")
    : `<div class="muted">暂无协作留言记录。</div>`;

  // Traces
  const traces = jobsSnap.traces || [];
  renderTimings(traces);
  const live = jobsSnap.active_calls || [];
  $("activeCalls").innerHTML = live.map(t => `<div class="item-row">
    <div class="item-title"><span class="badge badge-blue">同步等待中</span>
    ${escapeHtml(t.source)} → ${escapeHtml(t.target)} <span class="muted">${escapeHtml(t.model || "默认模型")}</span></div>
    <span>${Math.max(0, Math.floor((Date.now()-t.started_at_ms)/1000))} s</span></div>`).join("");
  $("tracesList").innerHTML = traces.length ? traces.map(t => {
    const kind = {sync:"同步", async:"异步", memory:"记忆"}[t.kind] || "历史";
    const route = (t.source ? t.source + " → " : "") + t.target;
    const timing = [t.ts, t.spawn_ms == null ? null : `启动 ${t.spawn_ms} ms`,
      t.first_output_ms == null ? null : `首输出 ${t.first_output_ms} ms`,
      t.est_tokens == null ? "用量未知" : `~${t.est_tokens} tok`, t.summary].filter(Boolean);
    return `<div class="item-row"><div class="item-main">
      <div class="item-title"><span class="badge ${t.ok ? "badge-green" : "badge-red"}">${t.ok ? "成功" : "失败"}</span>
      <span>${escapeHtml(route)}</span><span class="muted">${escapeHtml(t.model === "default" ? "默认模型" : t.model)}</span>
      <span class="badge">${escapeHtml(kind)}${t.quick ? " · 轻量" : ""}</span>
      <span class="elapsed">${(t.duration_ms / 1000).toFixed(2)} s</span></div>
      <div class="item-meta">${escapeHtml(timing.join(" · "))}</div></div></div>`;
  }).join("") : live.length ? "" : '<div class="muted">暂无追踪记录。通过 OrchRoam 委派后，成功或失败的调用都会显示在这里。</div>';
}

document.querySelectorAll("#jobsFilterSeg .seg-btn").forEach((b) => {
  b.addEventListener("click", () => {
    jobsFilter = b.dataset.jfilter;
    document.querySelectorAll("#jobsFilterSeg .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
    renderJobsBoard();
  });
});
$("btnRefreshJobs").addEventListener("click", () => loadJobsBoard(false));
$("btnClearJobs").addEventListener("click", async () => {
  try {
    const n = await invoke("jobs_clear_finished");
    showToast(`已清理 ${n} 条历史任务，保留有改动或无法安全清理的工作区。`);
  } catch (e) { showToast(String(e), true); }
  await loadJobsBoard(false);
});

// ==================== PANEL 3: CORE IDENTITY & PROJECT WORKSPACES ====================
const TPL_LABELS = {
  core: "核心身份",
  engineering: "工程开发",
  content: "内容创作",
  research: "研究学习",
  blank: "通用项目",
};

async function openCapsuleDocEditor(slug, repoName) {
  try {
    const docs = await invoke("list_capsule_docs", { slug });
    capDocState = { slug, docs: docs || [], activeIdx: 0 };
    $("capDocModalTitle").textContent = `编辑档案 · ${repoName}`;
    renderCapsuleDocEditor();
    $("capsuleDocModal").classList.remove("hidden");
  } catch (e) { showToast(String(e), true); }
}

function renderCapsuleDocEditor() {
  const { docs, activeIdx } = capDocState;
  $("capDocTabs").innerHTML = docs.map((d, i) => `<button class="ccs-utab ${i === activeIdx ? "active" : ""}" data-doc-tab="${i}">${escapeHtml(d.label)} <span class="muted" style="font-size:11px;">(${escapeHtml(d.rel_path)})</span></button>`).join("");
  $("capDocTabs").querySelectorAll("[data-doc-tab]").forEach((b) => b.addEventListener("click", () => {
    if (docs[capDocState.activeIdx]) docs[capDocState.activeIdx].content = $("capDocTextarea").value;
    capDocState.activeIdx = parseInt(b.dataset.docTab, 10);
    renderCapsuleDocEditor();
  }));
  const cur = docs[activeIdx];
  $("capDocHint").textContent = cur ? cur.hint : "";
  $("capDocTextarea").value = cur ? cur.content : "";
}

$("btnSaveCapDoc").addEventListener("click", async () => {
  const cur = capDocState.docs[capDocState.activeIdx];
  if (!cur) return;
  cur.content = $("capDocTextarea").value;
  try {
    showToast(await invoke("save_capsule_doc", { slug: capDocState.slug, relPath: cur.rel_path, content: cur.content }));
    await refreshStatus();
  } catch (e) { showToast(String(e), true); }
});

function renderAccountsAndCapsules(accounts, caps) {
  renderDeviceAccounts(accounts, caps);
  $("accountsList").querySelectorAll("[data-logout-acc]").forEach((btn) => btn.addEventListener("click", async () => {
    btn.disabled = true;
    try { showToast((await invoke("logout_account", { accountId: btn.dataset.logoutAcc, pushToCloud: true })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); btn.disabled = false; }
  }));

  // 1. Top Core Identity dropdown (all core repos, plus active default if none explicitly marked core)
  const coreCaps = caps.filter((c) => c.role === "core" || c.is_default);
  const activeCore = caps.find((c) => c.is_default) || coreCaps[0];
  $("coreIdentitySelect").innerHTML = coreCaps.length
    ? coreCaps.map((c) => `<option value="${escapeHtml(c.slug)}" ${c.is_default ? "selected" : ""}>${escapeHtml(c.repo_name)} (@${escapeHtml(c.owner_user || "-")})</option>`).join("")
    : `<option value="">暂无核心身份库</option>`;
  $("coreIdentityMeta").textContent = activeCore
    ? `口令：/orch-core（纯身份）· /orch-all（身份 + 已勾选项目）· ${activeCore.size_human}${activeCore.dirty_count > 0 ? ` · ${activeCore.dirty_count} 待同步` : ""}`
    : "";
  $("coreIdentitySummary").textContent = activeCore
    ? (activeCore.summary_line || "用 /orch-core 告诉 AI 你希望它记住什么。")
    : "请先挂载一个核心身份库。";
  $("btnEditCoreProfile").onclick = () => {
    if (activeCore) openCapsuleDocEditor(activeCore.slug, activeCore.repo_name);
  };
  $("coreIdentitySelect").onchange = async (e) => {
    const slug = e.target.value;
    if (!slug) return;
    try { showToast((await invoke("switch_default_capsule", { slug })).message); await refreshStatus(); }
    catch (err) { showToast(String(err), true); }
  };

  // 2. Bottom Project Workspaces Grid (checkbox-driven multi-select)
  const wsCaps = caps.filter((c) => !c.is_default && c.role === "workspace");
  const otherCoreCaps = caps.filter((c) => !c.is_default && c.role !== "workspace");
  const gridItems = [...wsCaps, ...otherCoreCaps];

  if (!gridItems.length) {
    $("dashWorkspacesGrid").innerHTML = `<div class="empty-state" style="grid-column:1/-1;"><strong>还没有挂载项目工作区</strong>点击「新建项目」，只需取个英文名。已有仓库可直接点「挂载已有项目」。</div>`;
    return;
  }

  $("dashWorkspacesGrid").innerHTML = gridItems.map((c) => {
    const isWs = c.role === "workspace";
    const tplLabel = TPL_LABELS[c.template] || (isWs ? "通用项目" : "核心身份");
    return `<div class="ws-card ${isWs && c.enabled_in_all ? "enabled" : ""}">
      <div class="ws-card-top">
        <div style="display:flex;align-items:flex-start;gap:9px;min-width:0;">
          ${isWs ? `<input type="checkbox" class="ccs-chk" style="margin-top:2px;" data-cap-in-all="${escapeHtml(c.slug)}" ${c.enabled_in_all ? "checked" : ""} title="打勾即启用此项目（加入 /orch-all 并同步专属口令）" />` : `<span class="badge badge-green" style="margin-top:1px;">备选身份</span>`}
          <div style="min-width:0;">
            <div style="font-weight:600;font-size:13.5px;color:#0f172a;word-break:break-all;">${escapeHtml(c.repo_name)}</div>
            <div style="display:flex;gap:5px;flex-wrap:wrap;margin-top:3px;">
              <span class="badge">${escapeHtml(tplLabel)}</span>
              <span class="badge">@${escapeHtml(c.owner_user || "-")}</span>
              ${c.dirty_count > 0 ? `<span class="badge badge-amber">${c.dirty_count} 待同步</span>` : ""}
            </div>
          </div>
        </div>
        <button class="btn btn-secondary btn-sm" data-edit-doc="${escapeHtml(c.slug)}" data-edit-name="${escapeHtml(c.repo_name)}">编辑档案</button>
      </div>
      ${isWs && c.enabled_in_all ? `<button class="btn btn-secondary btn-sm" data-copy-project="${escapeHtml(c.slug)}">复制项目开场白</button>` : ""}
      <div class="ws-card-summary">${escapeHtml(c.summary_line || "用项目口令开始对话，告诉 AI 你想做什么。")}</div>
      <div class="alias-editor" style="margin-top:0;">
        <span class="alias-prefix">/orch-</span>
        <input type="text" class="alias-input" data-alias-input="${escapeHtml(c.slug)}" value="${escapeHtml(c.skill_alias)}" />
        <button class="btn btn-ghost btn-sm" data-alias-save="${escapeHtml(c.slug)}">改名</button>
      </div>
      <div class="ws-card-foot">
        <div style="display:flex;gap:5px;">
          <button class="btn btn-ghost btn-sm" data-toggle-role="${escapeHtml(c.slug)}" data-next-role="${isWs ? "core" : "workspace"}">${isWs ? "转为核心身份" : "转为项目工作区"}</button>
          <button class="btn btn-ghost btn-sm" data-open-cap-dir="${escapeHtml(c.slug)}">目录</button>
        </div>
        <button class="btn btn-danger-outline btn-sm" data-unmount-cap="${escapeHtml(c.slug)}">卸载</button>
      </div>
    </div>`;
  }).join("");

  $("dashWorkspacesGrid").querySelectorAll("[data-copy-project]").forEach(btn => btn.onclick = () =>
    copyText(`请用 my-orchestrator 的 orch_bootstrap_context(mode="workspace", capsule=${JSON.stringify(btn.dataset.copyProject)}) 了解这个项目。按现有进度接着做，目标还不清楚时先问我一个问题。`, null, "已复制，发到已连接的 AI 软件即可开始。"));
  $("dashWorkspacesGrid").querySelectorAll("[data-edit-doc]").forEach((b) => b.addEventListener("click", () => openCapsuleDocEditor(b.dataset.editDoc, b.dataset.editName)));
  $("dashWorkspacesGrid").querySelectorAll("[data-alias-save]").forEach((btn) => btn.addEventListener("click", async () => {
    const slug = btn.dataset.aliasSave;
    const val = $("dashWorkspacesGrid").querySelector(`[data-alias-input="${CSS.escape(slug)}"]`)?.value.trim();
    if (!val) return;
    try { showToast((await invoke("rename_capsule_skill", { slug, newAlias: val })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); }
  }));
  $("dashWorkspacesGrid").querySelectorAll("[data-cap-in-all]").forEach((chk) => chk.addEventListener("change", async () => {
    try { showToast((await invoke("toggle_capsule_in_all", { slug: chk.dataset.capInAll, enabled: chk.checked })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); }
  }));
  $("dashWorkspacesGrid").querySelectorAll("[data-toggle-role]").forEach((btn) => btn.addEventListener("click", async () => {
    try { showToast((await invoke("set_capsule_role", { slug: btn.dataset.toggleRole, role: btn.dataset.nextRole, template: null })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); }
  }));
  $("dashWorkspacesGrid").querySelectorAll("[data-open-cap-dir]").forEach((btn) => btn.addEventListener("click", () => invoke("open_guest_folder", { capsuleSlug: btn.dataset.openCapDir })));
  $("dashWorkspacesGrid").querySelectorAll("[data-unmount-cap]").forEach((btn) => btn.addEventListener("click", async () => {
    btn.disabled = true;
    try { showToast((await invoke("unmount_single_capsule", { slug: btn.dataset.unmountCap, pushToCloud: true })).message); await refreshStatus(); }
    catch (e) { showToast(String(e), true); btn.disabled = false; }
  }));
}

// ==================== PANEL 4: ORCHESTRATION STRATEGY & WORKFLOW TEMPLATES ====================
async function loadOrchestrationPanel() {
  if (!invoke || !currentOrchSlug) return;
  try {
    currentOrchCfg = await invoke("get_capsule_orchestration", { capsuleSlug: currentOrchSlug });
    populateRoleOptions();
    renderOrchForm(currentOrchCfg);
  } catch (e) { showToast(String(e), true); }
}

function populateRoleOptions() {
  const subs = statusData?.sub_harnesses || [];
  const apis = apiVaultState?.models || [];
  const opts = [
    `<option value="auto">自动按专长选择（推荐）</option>`,
    `<option value="none">不委派（主控自完成）</option>`,
    ...subs.map((h) => `<option value="${escapeHtml(h.id)}">子引擎：${escapeHtml(h.display_name)}</option>`),
    ...apis.map((m) => `<option value="api:${escapeHtml(m.id)}">API：${escapeHtml(m.display_name)}</option>`),
  ].join("");
  ["orchBuilder", "orchReviewer", "orchResearcher"].forEach((id) => ($(id).innerHTML = opts));
}

function renderOrchForm(cfg) {
  if (!cfg) return;
  document.querySelectorAll("#orchPresetGrid .preset-card").forEach((c) => c.classList.toggle("active", c.dataset.preset === cfg.preset));
  document.querySelectorAll("#orchCollabSeg .seg-btn").forEach((b) => b.classList.toggle("active", b.dataset.collab === cfg.collab_mode));
  $("orchRolesWrap").classList.toggle("hidden", cfg.collab_mode === "single");
  $("orchBuilder").value = cfg.primary_builder || "auto";
  $("orchReviewer").value = cfg.reviewer || "auto";
  $("orchResearcher").value = cfg.researcher || "auto";
  $("orchReportFirst").checked = !!cfg.report_model_first;
  $("orchRequireVerify").checked = !!cfg.require_verification;
  $("orchForbidCommit").checked = !!cfg.forbid_auto_commit;
  $("orchMaxRework").value = String(cfg.max_rework_rounds || 2);
  $("orchStyle").value = cfg.response_style || "";
  $("orchCustomRules").value = cfg.custom_rules || "";

  const tpls = cfg.workflow_templates || [];
  $("orchWorkflowsList").innerHTML = tpls.map((t) => `<div class="item-row">
    <div class="item-main">
      <div class="item-title"><strong>${escapeHtml(t.name)}</strong><code>${escapeHtml(t.id)}</code></div>
      <div class="item-meta">${escapeHtml(t.description)} · 步骤：${(t.steps || []).map((s) => `${s.role}(${s.target})`).join(" → ")}</div>
    </div>
    <button class="btn btn-secondary btn-sm" data-copy-flow="/orch-flow 请按模板 ${escapeHtml(t.id)} 执行：">复制调用</button>
  </div>`).join("");
  $("orchWorkflowsList").querySelectorAll("[data-copy-flow]").forEach((b) => b.addEventListener("click", () => copyText(b.dataset.copyFlow, b)));
}

$("orchCapsuleSelect").addEventListener("change", (e) => { currentOrchSlug = e.target.value; loadOrchestrationPanel(); });
document.querySelectorAll("#orchPresetGrid .preset-card").forEach((c) => c.addEventListener("click", async () => {
  currentOrchCfg = await invoke("get_orchestration_preset", { preset: c.dataset.preset });
  renderOrchForm(currentOrchCfg);
}));
document.querySelectorAll("#orchCollabSeg .seg-btn").forEach((b) => b.addEventListener("click", () => {
  if (!currentOrchCfg) return;
  currentOrchCfg.collab_mode = b.dataset.collab;
  currentOrchCfg.preset = "custom";
  renderOrchForm(currentOrchCfg);
}));
$("btnSaveOrch").addEventListener("click", async () => {
  if (!currentOrchCfg) return;
  const config = {
    ...currentOrchCfg,
    primary_builder: $("orchBuilder").value,
    reviewer: $("orchReviewer").value,
    researcher: $("orchResearcher").value,
    report_model_first: $("orchReportFirst").checked,
    require_verification: $("orchRequireVerify").checked,
    max_rework_rounds: parseInt($("orchMaxRework").value, 10) || 2,
    forbid_auto_commit: $("orchForbidCommit").checked,
    response_style: $("orchStyle").value.trim(),
    custom_rules: $("orchCustomRules").value.trim(),
  };
  try { showToast(await invoke("save_capsule_orchestration", { capsuleSlug: currentOrchSlug, config })); await refreshStatus(); }
  catch (e) { showToast(String(e), true); }
});

// ==================== PANEL 5: ENGINES & CC SWITCH PROVIDER MARKET ====================
function renderSubHarnesses(list) {
  $("subHarnessGrid").innerHTML = list.map((h) => {
    let badge = "", dot = "dot-gray", actions = "";
    if (!h.installed) { badge = `<span class="badge">未安装</span>`; actions = `<button class="btn btn-secondary btn-sm" data-open-ext="${escapeHtml(h.install_url)}">官方下载</button>`; }
    else if (h.startup_issue) { dot = "dot-amber"; badge = '<span class="badge badge-amber">安装异常</span>'; }
    else if (!h.logged_in) { dot = "dot-amber"; badge = `<span class="badge badge-amber">已安装 · 未登录</span>`; actions = `<button class="btn btn-primary btn-sm" data-auth-id="${escapeHtml(h.id)}" data-auth-switch="false">终端登录</button>`; }
    else if (h.is_current_host) { dot = "dot-green"; badge = `<span class="badge badge-blue">当前主控（防递归）</span>`; }
    else {
      dot = h.enabled ? "dot-green" : "dot-gray";
      badge = h.enabled ? `<span class="badge badge-green">已就绪</span>` : `<span class="badge">已停用</span>`;
      actions = `<button class="btn btn-ghost btn-sm" data-auth-id="${escapeHtml(h.id)}" data-auth-switch="true">切号</button><label class="toggle" style="margin-left:auto;"><input type="checkbox" data-sub-toggle="${escapeHtml(h.id)}" ${h.enabled ? "checked" : ""} /><span class="toggle-slider"></span></label>`;
    }
    return `<div class="engine-card"><div class="engine-head"><div style="display:flex;align-items:center;gap:7px;"><span class="dot ${dot}"></span><strong>${escapeHtml(h.display_name)}</strong></div>${badge}</div><div class="engine-desc">${escapeHtml(h.startup_issue || h.strengths)}</div><div class="engine-foot">${actions}</div></div>`;
  }).join("");

  $("subHarnessGrid").querySelectorAll("[data-open-ext]").forEach((b) => b.addEventListener("click", () => openUrl(b.dataset.openExt)));
  $("subHarnessGrid").querySelectorAll("[data-auth-id]").forEach((b) => b.addEventListener("click", async () => {
    try { showToast(await invoke("launch_harness_auth", { harnessId: b.dataset.authId, switchAccount: b.dataset.authSwitch === "true" })); } catch (e) { showToast(String(e), true); }
  }));
  $("subHarnessGrid").querySelectorAll("[data-sub-toggle]").forEach((c) => c.addEventListener("change", async () => {
    try { showToast(await invoke("toggle_sub_harness", { harnessId: c.dataset.subToggle, enabled: c.checked })); await refreshStatus(); } catch (e) { showToast(String(e), true); }
  }));
}

async function loadApiVault() {
  if (!invoke) return;
  try { apiVaultState = await invoke("api_vault_status"); renderApiVault(); } catch (e) { $("apiModelsList").textContent = String(e); }
}

function renderApiVault() {
  const locked = apiVaultState.exists && !apiVaultState.unlocked;
  $("apiVaultLocked").classList.toggle("hidden", !locked);
  $("apiModelsList").classList.toggle("hidden", locked);
  if (locked) return;
  const models = apiVaultState.models || [];
  if (!models.length) {
    $("apiModelsList").innerHTML = `<div class="empty-state"><strong>尚未配置 API 子模型</strong>点击右上角「+ 添加供应商 / 模型」，从 20+ 国内外主流厂商一键接入，API Key 全程 AES-256-GCM 加密。</div>`;
    return;
  }
  $("apiModelsList").innerHTML = models.map((m) => `<div class="item-row">
    <div class="item-main">
      <div class="item-title"><strong>${escapeHtml(m.display_name)}</strong><code>${escapeHtml(m.id)}</code><span class="badge">${escapeHtml(m.protocol || "openai")}</span></div>
      <div class="item-meta">${escapeHtml(m.provider)} · ${escapeHtml(m.model_id)} · Key: ${escapeHtml(m.key_masked)}</div>
    </div>
    <div class="item-actions">
      <label class="toggle"><input type="checkbox" data-api-toggle="${escapeHtml(m.id)}" ${m.enabled ? "checked" : ""} /><span class="toggle-slider"></span></label>
      <button class="btn btn-secondary btn-sm" data-api-test="${escapeHtml(m.id)}">测试</button>
      <button class="btn btn-danger-outline btn-sm" data-api-del="${escapeHtml(m.id)}">删除</button>
    </div>
  </div>`).join("");

  $("apiModelsList").querySelectorAll("[data-api-toggle]").forEach((c) => c.addEventListener("change", async () => {
    apiVaultState.models = await invoke("api_vault_toggle", { id: c.dataset.apiToggle, enabled: c.checked }); renderApiVault();
  }));
  $("apiModelsList").querySelectorAll("[data-api-test]").forEach((b) => b.addEventListener("click", async () => {
    b.disabled = true; b.textContent = "测试中";
    try { showToast(await invoke("api_vault_test", { id: b.dataset.apiTest })); } catch (e) { showToast(String(e), true); }
    finally { b.disabled = false; b.textContent = "测试"; }
  }));
  $("apiModelsList").querySelectorAll("[data-api-del]").forEach((b) => b.addEventListener("click", async () => {
    apiVaultState.models = await invoke("api_vault_delete", { id: b.dataset.apiDel }); renderApiVault();
  }));
}

$("btnUnlockVault").addEventListener("click", async () => {
  const pass = $("vaultUnlockPass").value.trim();
  if (!pass) return;
  try { apiVaultState.models = await invoke("api_vault_unlock", { passphrase: pass }); apiVaultState.unlocked = true; $("vaultUnlockPass").value = ""; renderApiVault(); showToast("保险箱已仅在内存中解锁"); }
  catch (e) { showToast(String(e), true); }
});

// CC Switch Provider Market logic
function renderProviderMarket() {
  const kw = ($("marketSearchInput").value || "").trim().toLowerCase();
  const cats = [
    { id: "all", label: "全部" },
    { id: "vendor", label: "模型厂商" },
    { id: "platform", label: "第三方平台" },
    { id: "cloud", label: "云服务商" },
    { id: "local", label: "本地模型" },
  ];
  $("marketCats").innerHTML = cats.map((c) => {
    const cnt = c.id === "all" ? PROVIDER_CATALOG.length : PROVIDER_CATALOG.filter((p) => p.cat === c.id).length;
    return `<button class="market-cat-btn ${marketCategory === c.id ? "active" : ""}" data-mcat="${c.id}"><span>${c.label}</span><span>${cnt}</span></button>`;
  }).join("");
  $("marketCats").querySelectorAll("[data-mcat]").forEach((b) => b.addEventListener("click", () => { marketCategory = b.dataset.mcat; renderProviderMarket(); }));

  const filtered = PROVIDER_CATALOG.filter((p) => {
    const catOk = marketCategory === "all" || p.cat === marketCategory || p.cat === "custom";
    const kwOk = !kw || (p.name + " " + p.home + " " + p.id).toLowerCase().includes(kw);
    return catOk && kwOk;
  });
  $("marketGrid").innerHTML = filtered.map((p) => `<button class="provider-card" data-pick-prov="${p.id}">
    <div class="provider-avatar">${escapeHtml(p.name.slice(0, 2).toUpperCase())}</div>
    <div style="min-width:0;">
      <strong style="display:block;font-size:13px;">${escapeHtml(p.name)}</strong>
      <span class="muted" style="display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${escapeHtml(p.home)}</span>
    </div>
  </button>`).join("");
  $("marketGrid").querySelectorAll("[data-pick-prov]").forEach((b) => b.addEventListener("click", () => openMarketForm(b.dataset.pickProv)));
}

function openMarketForm(provId) {
  const p = PROVIDER_CATALOG.find((x) => x.id === provId) || PROVIDER_CATALOG[0];
  selectedMarketProvider = p;
  $("marketStepDir").classList.add("hidden");
  $("marketStepForm").classList.remove("hidden");
  $("mFormTitle").textContent = p.name;
  $("mFormHome").textContent = p.home;
  $("mFormKeyLink").classList.toggle("hidden", !p.keyUrl);
  $("mFormKeyLink").onclick = (e) => { e.preventDefault(); openUrl(p.keyUrl); };
  $("apiId").value = p.id === "custom" ? "" : p.id;
  $("apiName").value = p.id === "custom" ? "" : p.name;
  $("apiUrl").value = p.baseUrl;
  $("apiModel").value = p.model;
  $("apiKey").value = "";
  $("apiStrengths").value = p.strengths;
  $("apiProtocol").value = p.protocol || "openai";
  $("apiModelPicker").classList.add("hidden");
  $("apiNewPassWrap").classList.toggle("hidden", apiVaultState.exists);
}

$("btnOpenProviderMarket").addEventListener("click", () => {
  marketCategory = "all";
  $("marketSearchInput").value = "";
  $("marketStepDir").classList.remove("hidden");
  $("marketStepForm").classList.add("hidden");
  renderProviderMarket();
  $("providerMarketModal").classList.remove("hidden");
});
$("marketSearchInput").addEventListener("input", renderProviderMarket);
$("btnMarketBack").addEventListener("click", () => { $("marketStepForm").classList.add("hidden"); $("marketStepDir").classList.remove("hidden"); });

$("btnPingApi").addEventListener("click", async () => {
  const btn = $("btnPingApi");
  btn.textContent = "测速中...";
  try {
    const ms = await invoke("api_vault_ping", { baseUrl: $("apiUrl").value.trim(), apiKey: $("apiKey").value.trim(), protocol: $("apiProtocol").value });
    btn.textContent = `✓ ${ms}ms`;
    showToast(`接口连通正常，延迟 ${ms}ms`);
  } catch (e) { btn.textContent = "测速失败"; showToast(String(e), true); }
});

$("btnFetchModels").addEventListener("click", async () => {
  const btn = $("btnFetchModels");
  btn.textContent = "拉取中...";
  try {
    const list = await invoke("api_vault_fetch_models", { baseUrl: $("apiUrl").value.trim(), apiKey: $("apiKey").value.trim(), protocol: $("apiProtocol").value });
    if (!list.length) { showToast("该接口未返回模型列表，请手动填写", true); return; }
    const picker = $("apiModelPicker");
    picker.innerHTML = `<option value="">-- 选择拉取到的模型（共 ${list.length} 个）--</option>` + list.map((m) => `<option value="${escapeHtml(m)}">${escapeHtml(m)}</option>`).join("");
    picker.classList.remove("hidden");
    showToast(`成功拉取 ${list.length} 个可用模型`);
  } catch (e) { showToast(String(e), true); }
  finally { btn.textContent = "一键获取模型列表"; }
});

$("apiModelPicker").addEventListener("change", (e) => { if (e.target.value) $("apiModel").value = e.target.value; });

$("btnSaveApiModel").addEventListener("click", async () => {
  const entry = {
    id: $("apiId").value.trim(),
    display_name: $("apiName").value.trim() || $("apiId").value.trim(),
    provider: selectedMarketProvider.id,
    base_url: $("apiUrl").value.trim(),
    model_id: $("apiModel").value.trim(),
    api_key: $("apiKey").value.trim(),
    protocol: $("apiProtocol").value,
    strengths: $("apiStrengths").value.trim(),
    enabled: true,
  };
  if (!entry.id || !entry.base_url || !entry.model_id) return showToast("请填写调用 ID、Base URL 和模型名称", true);
  try {
    apiVaultState.models = await invoke("api_vault_upsert", { passphrase: $("apiNewPass").value.trim() || null, entry });
    apiVaultState.exists = true; apiVaultState.unlocked = true;
    $("providerMarketModal").classList.add("hidden");
    renderApiVault();
    showToast("已加密保存：" + entry.display_name);
    await refreshStatus();
  } catch (e) { showToast(String(e), true); }
});

// ==================== PANEL 6: EXTENSIONS CENTER (CC SWITCH 1:1 PARITY) ====================
const HOST_META = {
  workbuddy: {
    label: "WorkBuddy",
    icon: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none"><rect x="2" y="2" width="20" height="20" rx="5" fill="#10b981"/><path d="M7 9l2.5 6L12 10.5 14.5 15 17 9" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  },
  antigravity: {
    label: "Antigravity",
    icon: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none"><path d="M12 3L4 20h4.2l1.6-3.8h4.4L15.8 20H20L12 3zm-1 10l1-2.6L13 13h-2z" fill="#3b82f6"/></svg>`,
  },
  codex: {
    label: "Codex",
    icon: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none"><circle cx="12" cy="12" r="9.5" stroke="#18181b" stroke-width="1.8"/><path d="M8.5 9.5L11 12l-2.5 2.5M12.5 14.5h3" stroke="#18181b" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  },
  claude: {
    label: "Claude",
    icon: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none"><circle cx="12" cy="12" r="9.5" fill="#d97757"/><path d="M12 6.5v11M7.2 9.2l9.6 5.6M16.8 9.2l-9.6 5.6" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/></svg>`,
  },
};

function hostHeadHtml(hid, count) {
  const m = HOST_META[hid] || { label: hid, icon: hid };
  return `<div class="ccs-host-head" title="${escapeHtml(m.label)}">${m.icon}<span class="host-cnt">${count}</span></div>`;
}

async function loadExtensionsPanel() {
  if (!invoke || !extCapsuleSlug) return;
  try {
    extSnap = await invoke("extensions_list", { capsuleSlug: extCapsuleSlug });
    renderExtensionsPanel();
  } catch (e) { $("extContentCard").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`; }
}

function safetyBadge(st, notes) {
  if (st === "warning") return `<span class="badge badge-amber" title="${escapeHtml((notes || []).join("；"))}">安全提示</span>`;
  return "";
}

function renderExtensionsPanel() {
  if (!extSnap) return;
  const addLabels = { skills: "+ 添加 Skill", mcps: "+ 添加 MCP", plugins: "+ 添加插件清单", prompts: "+ 添加提示词" };
  $("btnAddExtItem").textContent = addLabels[extType] || "+ 添加";
  const card = $("extContentCard");
  const kw = (extSearchKw || "").trim().toLowerCase();

  // ---- 1. SKILLS (CC Switch Matrix) ----
  if (extType === "skills") {
    const cloudMap = new Map((extSnap.cloud_skills || []).map((s) => [s.name, s]));
    const mergedMap = new Map();
    for (const s of extSnap.cloud_skills || []) mergedMap.set(s.name, { ...s, isCloud: true });
    for (const s of extSnap.local_skills || []) {
      if (!mergedMap.has(s.name)) mergedMap.set(s.name, { ...s, isCloud: false });
    }
    const allSkills = Array.from(mergedMap.values()).sort((a, b) => a.name.localeCompare(b.name));
    const unmanagedLocal = (extSnap.local_skills || []).filter((s) => !cloudMap.has(s.name));

    let list = extSkillTab === "cloud" ? allSkills.filter((s) => s.isCloud) : allSkills;
    if (extSkillFilter === "cloud") list = list.filter((s) => s.isCloud);
    else if (extSkillFilter === "local") list = list.filter((s) => !s.isCloud);
    else if (extSkillFilter === "warning") list = list.filter((s) => s.safety_status === "warning");
    if (kw) list = list.filter((s) => (s.name + " " + s.description).toLowerCase().includes(kw));

    const hostIds = ["workbuddy", "antigravity", "codex"];
    const counts = Object.fromEntries(hostIds.map((h) => [h, allSkills.filter((s) => (s.hosts || []).includes(h)).length]));

    card.innerHTML = `
      <div class="ccs-underline-tabs">
        <button class="ccs-utab ${extSkillTab === "installed" ? "active" : ""}" data-sk-tab="installed">已安装 ${allSkills.length}</button>
        <button class="ccs-utab ${extSkillTab === "cloud" ? "active" : ""}" data-sk-tab="cloud">云端仓库 ${cloudMap.size}</button>
      </div>
      <div class="ccs-toolbar">
        <div class="ccs-search-wrap">
          <input id="ccsExtSearch" type="text" class="ccs-search" value="${escapeHtml(extSearchKw)}" placeholder="搜索名称、目录、描述或仓库" />
        </div>
        <div style="display:flex;align-items:center;gap:10px;">
          <select id="ccsSkillFilter" style="width:120px;height:32px;font-size:12px;">
            <option value="all" ${extSkillFilter === "all" ? "selected" : ""}>筛选：全部</option>
            <option value="cloud" ${extSkillFilter === "cloud" ? "selected" : ""}>仅云端漫游</option>
            <option value="local" ${extSkillFilter === "local" ? "selected" : ""}>仅本机未管</option>
            <option value="warning" ${extSkillFilter === "warning" ? "selected" : ""}>安全提示</option>
          </select>
          <span class="muted" style="font-size:12px;">${list.length} 个 Skill</span>
        </div>
      </div>
      ${!extBannerDismissed && unmanagedLocal.length > 0 ? `<div class="ccs-info-banner">
        <span>ⓘ 本机有 <strong>${unmanagedLocal.length}</strong> 个 Skill 尚未收入当前云端仓库管理。</span>
        <div style="display:flex;gap:8px;">
          <button id="btnImportAllLocalSkills" class="btn btn-secondary btn-sm">一键全部收入云端</button>
          <button id="btnDismissExtBanner" class="btn btn-ghost btn-sm">忽略</button>
        </div>
      </div>` : ""}
      ${!list.length ? `<div class="empty-state"><strong>暂无匹配的 Skill</strong>点击右上角「+ 添加 Skill」或从本机导入。</div>` : `
      <div class="ccs-table-wrap">
        <table class="ccs-table">
          <thead>
            <tr>
              <th class="chk-col"></th>
              <th>名称</th>
              ${hostIds.map((h) => `<th class="host-col">${hostHeadHtml(h, counts[h])}</th>`).join("")}
              <th class="act-col">操作</th>
            </tr>
          </thead>
          <tbody>
            ${list.map((s) => `<tr>
              <td class="center"><input type="checkbox" class="ccs-chk" ${s.isCloud ? "checked" : ""} disabled title="${s.isCloud ? "已由云端仓库漫游管理" : "仅本机存在"}" /></td>
              <td>
                <div><span class="ccs-item-name">${escapeHtml(s.name)}</span><span class="ccs-item-src ${s.isCloud ? "cloud" : ""}">${s.isCloud ? "云端漫游" : "本地"}</span> ${safetyBadge(s.safety_status, s.safety_notes)}</div>
                <div class="ccs-item-desc" title="${escapeHtml(s.description)}">${escapeHtml(s.description)}</div>
              </td>
              ${hostIds.map((h) => `<td class="center"><input type="checkbox" class="ccs-chk" data-sk-name="${escapeHtml(s.name)}" data-sk-host="${h}" ${(s.hosts || []).includes(h) ? "checked" : ""} /></td>`).join("")}
              <td class="act-cell">
                ${s.isCloud
                  ? `<button class="btn btn-ghost btn-sm" data-sk-del="${escapeHtml(s.name)}" title="从云端仓库删除">删除</button>`
                  : `<button class="btn btn-ghost btn-sm" data-imp-sk="${escapeHtml(s.name)}" data-imp-host="${escapeHtml(s.source_host || (s.hosts && s.hosts[0]) || "antigravity")}" title="收入当前云端仓库随身漫游">收入云端</button>`}
              </td>
            </tr>`).join("")}
          </tbody>
        </table>
      </div>`}
    `;

    card.querySelectorAll("[data-sk-tab]").forEach((b) => b.addEventListener("click", () => { extSkillTab = b.dataset.skTab; renderExtensionsPanel(); }));
    $("ccsExtSearch")?.addEventListener("input", (e) => {
      extSearchKw = e.target.value;
      const q = extSearchKw.trim().toLowerCase();
      card.querySelectorAll("tbody tr").forEach((tr) => {
        tr.style.display = !q || tr.textContent.toLowerCase().includes(q) ? "" : "none";
      });
    });
    $("ccsSkillFilter")?.addEventListener("change", (e) => { extSkillFilter = e.target.value; renderExtensionsPanel(); });
    $("btnDismissExtBanner")?.addEventListener("click", () => { extBannerDismissed = true; renderExtensionsPanel(); });
    $("btnImportAllLocalSkills")?.addEventListener("click", async () => {
      let ok = 0;
      for (const s of unmanagedLocal) {
        try { await invoke("ext_import_skill", { capsuleSlug: extCapsuleSlug, hostId: s.source_host || (s.hosts && s.hosts[0]) || "antigravity", name: s.name }); ok++; } catch (_) {}
      }
      showToast(`已将 ${ok} 个本机 Skill 收入当前云端仓库！`);
      await loadExtensionsPanel(); await refreshStatus();
    });
    card.querySelectorAll("[data-sk-host]").forEach((chk) => chk.addEventListener("change", async () => {
      try { showToast(await invoke("ext_toggle_any_skill_host", { capsuleSlug: extCapsuleSlug, name: chk.dataset.skName, hostId: chk.dataset.skHost, enabled: chk.checked })); await loadExtensionsPanel(); }
      catch (e) { showToast(String(e), true); await loadExtensionsPanel(); }
    }));
    card.querySelectorAll("[data-imp-sk]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("ext_import_skill", { capsuleSlug: extCapsuleSlug, hostId: b.dataset.impHost, name: b.dataset.impSk })); await loadExtensionsPanel(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    }));
    card.querySelectorAll("[data-sk-del]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("ext_delete_skill", { capsuleSlug: extCapsuleSlug, name: b.dataset.skDel })); await loadExtensionsPanel(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    }));
    return;
  }

  // ---- 2. MCP (CC Switch Matrix) ----
  if (extType === "mcps") {
    const cloudMap = new Map((extSnap.cloud_mcps || []).map((m) => [m.name, m]));
    const mergedMap = new Map();
    for (const m of extSnap.cloud_mcps || []) mergedMap.set(m.name, { ...m, isCloud: true });
    for (const m of extSnap.local_mcps || []) {
      if (!mergedMap.has(m.name)) mergedMap.set(m.name, { ...m, isCloud: false });
    }
    const allMcps = Array.from(mergedMap.values()).sort((a, b) => a.name.localeCompare(b.name));
    const list = kw ? allMcps.filter((m) => (m.name + " " + m.command + " " + (m.args || []).join(" ")).toLowerCase().includes(kw)) : allMcps;
    const hostIds = ["workbuddy", "antigravity", "claude"];
    const counts = Object.fromEntries(hostIds.map((h) => [h, allMcps.filter((m) => (m.hosts || []).includes(h)).length]));

    card.innerHTML = `
      <div class="ccs-toolbar">
        <div class="ccs-search-wrap">
          <input id="ccsExtSearch" type="text" class="ccs-search" value="${escapeHtml(extSearchKw)}" placeholder="搜索名称、命令或地址" />
        </div>
        <div style="display:flex;align-items:center;gap:12px;">
          <span class="muted" style="font-size:12px;">${list.length} 个 MCP</span>
          <span class="muted" style="font-size:11.5px;">直接改应用配置里的同名项会被覆盖</span>
        </div>
      </div>
      ${!list.length ? `<div class="empty-state"><strong>暂无 MCP 服务</strong>点击右上角「+ 添加 MCP」添加随仓库漫游的 MCP。</div>` : `
      <div class="ccs-table-wrap">
        <table class="ccs-table">
          <thead>
            <tr>
              <th>名称</th>
              ${hostIds.map((h) => `<th class="host-col">${hostHeadHtml(h, counts[h])}</th>`).join("")}
              <th class="act-col">操作</th>
            </tr>
          </thead>
          <tbody>
            ${list.map((m) => `<tr>
              <td>
                <div><span style="display:inline-block;width:7px;height:7px;border-radius:50%;background:${(m.hosts || []).length ? "#10b981" : "#94a3b8"};margin-right:6px;"></span><span class="ccs-item-name">${escapeHtml(m.name)}</span><span class="ccs-item-src ${m.isCloud ? "cloud" : ""}">${m.isCloud ? "云端漫游" : "本地"}</span> ${safetyBadge(m.safety_status, m.safety_notes)}</div>
                <div class="ccs-item-cmd" title="${escapeHtml(m.command + " " + (m.args || []).join(" "))}">${escapeHtml(m.command)} ${escapeHtml((m.args || []).join(" "))}</div>
              </td>
              ${hostIds.map((h) => `<td class="center"><input type="checkbox" class="ccs-chk" data-mcp-name="${escapeHtml(m.name)}" data-mcp-host="${h}" ${(m.hosts || []).includes(h) ? "checked" : ""} /></td>`).join("")}
              <td class="act-cell">
                ${m.isCloud
                  ? `<button class="btn btn-ghost btn-sm" data-mcp-del="${escapeHtml(m.name)}">删除</button>`
                  : `<button class="btn btn-ghost btn-sm" data-imp-mcp="${escapeHtml(m.name)}" data-imp-host="${escapeHtml(m.source_host || (m.hosts && m.hosts[0]) || "workbuddy")}">收入云端</button>`}
              </td>
            </tr>`).join("")}
          </tbody>
        </table>
      </div>`}
    `;

    $("ccsExtSearch")?.addEventListener("input", (e) => {
      extSearchKw = e.target.value;
      const q = extSearchKw.trim().toLowerCase();
      card.querySelectorAll("tbody tr").forEach((tr) => {
        tr.style.display = !q || tr.textContent.toLowerCase().includes(q) ? "" : "none";
      });
    });
    card.querySelectorAll("[data-mcp-host]").forEach((chk) => chk.addEventListener("change", async () => {
      try { showToast(await invoke("ext_toggle_any_mcp_host", { capsuleSlug: extCapsuleSlug, name: chk.dataset.mcpName, hostId: chk.dataset.mcpHost, enabled: chk.checked })); await loadExtensionsPanel(); }
      catch (e) { showToast(String(e), true); await loadExtensionsPanel(); }
    }));
    card.querySelectorAll("[data-imp-mcp]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("ext_import_mcp", { capsuleSlug: extCapsuleSlug, hostId: b.dataset.impHost, name: b.dataset.impMcp })); await loadExtensionsPanel(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    }));
    card.querySelectorAll("[data-mcp-del]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("ext_delete_mcp", { capsuleSlug: extCapsuleSlug, name: b.dataset.mcpDel })); await loadExtensionsPanel(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    }));
    return;
  }

  // ---- 3. PLUGINS (CC Switch Card List) ----
  if (extType === "plugins") {
    const localList = (extSnap.local_plugins || []).filter((p) => extPluginHost === "all" || p.host === extPluginHost);
    const cloudList = extSnap.cloud_plugins || [];
    const baseList = extPluginTab === "installed" ? localList : cloudList;
    const list = kw ? baseList.filter((p) => (p.name + " " + p.description).toLowerCase().includes(kw)) : baseList;

    card.innerHTML = `
      <div style="display:flex;align-items:center;justify-content:space-between;border-bottom:1px solid var(--border);margin-bottom:12px;">
        <div class="ccs-underline-tabs" style="border-bottom:none;margin-bottom:0;">
          <button class="ccs-utab ${extPluginTab === "installed" ? "active" : ""}" data-pl-tab="installed">已安装 · ${localList.length}</button>
          <button class="ccs-utab ${extPluginTab === "cloud" ? "active" : ""}" data-pl-tab="cloud">云端漫游清单 · ${cloudList.length}</button>
        </div>
        <select id="ccsPluginHostSel" style="width:145px;height:30px;font-size:12px;margin-bottom:6px;">
          <option value="antigravity" ${extPluginHost === "antigravity" ? "selected" : ""}>Antigravity</option>
          <option value="claude" ${extPluginHost === "claude" ? "selected" : ""}>Claude Code</option>
          <option value="all" ${extPluginHost === "all" ? "selected" : ""}>全部宿主</option>
        </select>
      </div>
      <div class="ccs-toolbar">
        <div class="ccs-search-wrap">
          <input id="ccsExtSearch" type="text" class="ccs-search" value="${escapeHtml(extSearchKw)}" placeholder="搜索插件" />
        </div>
        <div style="display:flex;align-items:center;gap:12px;">
          <span class="muted" style="font-size:12px;">${list.length} 个插件</span>
          <span class="muted" style="font-size:11.5px;">改动在新的会话中生效。</span>
        </div>
      </div>
      ${!list.length ? `<div class="empty-state"><strong>暂无${extPluginTab === "installed" ? "已安装" : "云端漫游清单"}插件</strong>云端以轻量清单保存插件来源与安装命令，换新电脑一键恢复。</div>` : `
      <div class="ccs-table-wrap">
        ${list.map((p) => `<div class="ccs-plugin-card">
          <div style="min-width:0;flex:1;">
            <div><span class="ccs-item-name">${escapeHtml(p.name)}</span><span class="ccs-plugin-ver">${escapeHtml(p.version || "")}</span>${extPluginTab === "cloud" ? (p.installed_locally ? '<span class="badge badge-green" style="margin-left:8px;">本机已装</span>' : '<span class="badge badge-amber" style="margin-left:8px;">本机未装</span>') : ""}</div>
            <div class="ccs-item-desc">${escapeHtml(p.description || p.install_cmd || p.source_url || "无描述")}</div>
          </div>
          <div style="display:flex;align-items:center;gap:10px;flex-shrink:0;">
            ${extPluginTab === "installed"
              ? `<button class="btn btn-ghost btn-sm" data-imp-pl="${escapeHtml(p.id)}">加入云端清单</button><label class="ccs-switch"><input type="checkbox" ${p.enabled ? "checked" : ""} disabled /><span class="ccs-slider"></span></label>`
              : `${!p.installed_locally && p.install_cmd ? `<button class="btn btn-orange btn-sm" data-pl-inst="${escapeHtml(p.install_cmd)}">一键安装</button>` : ""}<button class="btn btn-ghost btn-sm" data-pl-del="${escapeHtml(p.id)}">移除</button>`}
          </div>
        </div>`).join("")}
      </div>`}
    `;

    card.querySelectorAll("[data-pl-tab]").forEach((b) => b.addEventListener("click", () => { extPluginTab = b.dataset.plTab; renderExtensionsPanel(); }));
    $("ccsPluginHostSel")?.addEventListener("change", (e) => { extPluginHost = e.target.value; renderExtensionsPanel(); });
    $("ccsExtSearch")?.addEventListener("input", (e) => {
      extSearchKw = e.target.value;
      const q = extSearchKw.trim().toLowerCase();
      card.querySelectorAll(".ccs-plugin-card").forEach((el) => {
        el.style.display = !q || el.textContent.toLowerCase().includes(q) ? "" : "none";
      });
    });
    card.querySelectorAll("[data-pl-inst]").forEach((b) => b.addEventListener("click", async () => {
      b.disabled = true; b.textContent = "安装中...";
      try { showToast(await invoke("ext_install_plugin", { installCmd: b.dataset.plInst })); await loadExtensionsPanel(); }
      catch (e) { showToast(String(e), true); b.disabled = false; b.textContent = "一键安装"; }
    }));
    card.querySelectorAll("[data-pl-del]").forEach((b) => b.addEventListener("click", async () => {
      try { showToast(await invoke("ext_delete_plugin", { capsuleSlug: extCapsuleSlug, id: b.dataset.plDel })); await loadExtensionsPanel(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    }));
    card.querySelectorAll("[data-imp-pl]").forEach((b) => b.addEventListener("click", async () => {
      const p = (extSnap.local_plugins || []).find((x) => x.id === b.dataset.impPl);
      if (p) { showToast(await invoke("ext_save_plugin", { capsuleSlug: extCapsuleSlug, entry: { ...p, scope: "cloud" } })); await loadExtensionsPanel(); await refreshStatus(); }
    }));
    return;
  }

  // ---- 4. PROMPTS (CC Switch Target Host + Cloud Roaming) ----
  const targetPaths = {
    cloud: "随当前云端仓库漫游（自动注入运行时宪章）",
    antigravity: "目标文件 ~/.gemini/config/AGENTS.md",
    workbuddy: "目标文件 ~/.workbuddy/USER.md",
    codex: "目标文件 ~/.codex/AGENTS.md",
    claude: "目标文件 ~/.claude/CLAUDE.md",
  };
  const isCloudPrompt = extPromptTarget === "cloud";
  const localMatch = (extSnap.local_prompts || []).find((p) => p.target_host === extPromptTarget);
  const cloudPrompts = extSnap.cloud_prompts || [];

  card.innerHTML = `
    <div class="ccs-toolbar" style="margin-bottom:14px;">
      <div style="display:flex;align-items:center;gap:12px;flex-wrap:wrap;">
        <select id="ccsPromptTargetSel" style="width:190px;height:34px;font-size:12.5px;font-weight:500;">
          <option value="cloud" ${extPromptTarget === "cloud" ? "selected" : ""}>云端漫游提示词 (${cloudPrompts.length})</option>
          <option value="antigravity" ${extPromptTarget === "antigravity" ? "selected" : ""}>Antigravity (${(extSnap.local_prompts || []).filter((x) => x.target_host === "antigravity").length})</option>
          <option value="workbuddy" ${extPromptTarget === "workbuddy" ? "selected" : ""}>WorkBuddy (${(extSnap.local_prompts || []).filter((x) => x.target_host === "workbuddy").length})</option>
          <option value="codex" ${extPromptTarget === "codex" ? "selected" : ""}>Codex (${(extSnap.local_prompts || []).filter((x) => x.target_host === "codex").length})</option>
          <option value="claude" ${extPromptTarget === "claude" ? "selected" : ""}>Claude (${(extSnap.local_prompts || []).filter((x) => x.target_host === "claude").length})</option>
        </select>
        <span class="muted" style="font-size:12px;">${escapeHtml(targetPaths[extPromptTarget] || "")}${!isCloudPrompt ? (localMatch ? " · 文件已存在" : " · 文件不存在") : ""}</span>
      </div>
    </div>
    ${isCloudPrompt
      ? (!cloudPrompts.length
          ? `<div class="ccs-prompt-empty"><strong>当前仓库还没有云端提示词</strong><p>启用的云端提示词会自动随仓库注入运行时宪章，换电脑免配置即刻生效。</p><button class="btn btn-secondary btn-sm" id="btnPromptEmptyAdd">+ 添加提示词</button></div>`
          : `<div class="ccs-table-wrap">${cloudPrompts.map((p) => `<div class="ccs-plugin-card">
              <div style="min-width:0;flex:1;">
                <div class="ccs-item-name">${escapeHtml(p.title)} <span class="ccs-item-src cloud">云端漫游</span></div>
                <div class="ccs-item-desc">${escapeHtml(p.content.slice(0, 160))}</div>
              </div>
              <div style="display:flex;align-items:center;gap:10px;">
                <label class="ccs-switch"><input type="checkbox" data-pr-toggle="${escapeHtml(p.id)}" ${p.enabled ? "checked" : ""} /><span class="ccs-slider"></span></label>
                <button class="btn btn-ghost btn-sm" data-pr-del="${escapeHtml(p.id)}">删除</button>
              </div>
            </div>`).join("")}</div>`)
      : (!localMatch
          ? `<div class="ccs-prompt-empty"><strong>${escapeHtml(HOST_META[extPromptTarget]?.label || extPromptTarget)} 还没有本机提示词</strong><p>保存后将直接写入 ${escapeHtml(targetPaths[extPromptTarget].replace("目标文件 ", ""))}。</p><button class="btn btn-secondary btn-sm" id="btnInitLocalPrompt">+ 创建本机提示词</button></div>`
          : `<div>
              <textarea id="localPromptEditor" rows="12" style="font-family:var(--mono);font-size:12.5px;margin-bottom:10px;">${escapeHtml(localMatch.content)}</textarea>
              <div style="display:flex;justify-content:space-between;align-items:center;">
                <button class="btn btn-secondary btn-sm" id="btnImpLocalPrompt">收入当前云端仓库</button>
                <button class="btn btn-orange btn-sm" id="btnSaveLocalPrompt">保存到本机文件</button>
              </div>
            </div>`)}
  `;

  $("ccsPromptTargetSel")?.addEventListener("change", (e) => { extPromptTarget = e.target.value; renderExtensionsPanel(); });
  $("btnPromptEmptyAdd")?.addEventListener("click", () => $("btnAddExtItem").click());
  $("btnInitLocalPrompt")?.addEventListener("click", async () => {
    try { showToast(await invoke("ext_save_local_prompt", { hostId: extPromptTarget, content: "# 全局提示词\n\n" })); await loadExtensionsPanel(); }
    catch (e) { showToast(String(e), true); }
  });
  $("btnSaveLocalPrompt")?.addEventListener("click", async () => {
    try { showToast(await invoke("ext_save_local_prompt", { hostId: extPromptTarget, content: $("localPromptEditor").value })); await loadExtensionsPanel(); }
    catch (e) { showToast(String(e), true); }
  });
  $("btnImpLocalPrompt")?.addEventListener("click", async () => {
    try {
      showToast(await invoke("ext_save_prompt", { capsuleSlug: extCapsuleSlug, entry: { id: "", title: `${HOST_META[extPromptTarget]?.label || extPromptTarget} 全局提示词`, content: $("localPromptEditor").value, enabled: true, scope: "cloud", target_host: extPromptTarget } }));
      await loadExtensionsPanel(); await refreshStatus();
    } catch (e) { showToast(String(e), true); }
  });
  card.querySelectorAll("[data-pr-toggle]").forEach((c) => c.addEventListener("change", async () => {
    showToast(await invoke("ext_toggle_prompt", { capsuleSlug: extCapsuleSlug, id: c.dataset.prToggle, enabled: c.checked }));
    await refreshStatus();
  }));
  card.querySelectorAll("[data-pr-del]").forEach((b) => b.addEventListener("click", async () => {
    showToast(await invoke("ext_delete_prompt", { capsuleSlug: extCapsuleSlug, id: b.dataset.prDel }));
    await loadExtensionsPanel(); await refreshStatus();
  }));
}

document.querySelectorAll("#extTypeSeg .seg-btn").forEach((b) => b.addEventListener("click", () => {
  extType = b.dataset.extType;
  extSearchKw = "";
  document.querySelectorAll("#extTypeSeg .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
  renderExtensionsPanel();
}));
$("extCapsuleSelect").addEventListener("change", (e) => { extCapsuleSlug = e.target.value; loadExtensionsPanel(); });
$("btnRefreshExt").addEventListener("click", loadExtensionsPanel);

$("btnAddExtItem").addEventListener("click", () => {
  const b = $("addExtBody");
  if (extType === "skills") {
    $("addExtTitle").textContent = "新建云端 Skill";
    b.innerHTML = `<div class="field"><label>Skill 名称（英文/连字符）</label><input id="extInName" type="text" placeholder="my-review-skill" /></div><div class="field"><label>SKILL.md 内容</label><textarea id="extInBody" style="min-height:150px;" placeholder="---\nname: my-review-skill\ndescription: 描述...\n---\n..."></textarea></div>`;
  } else if (extType === "mcps") {
    $("addExtTitle").textContent = "添加云端 MCP 服务";
    b.innerHTML = `<div class="field"><label>MCP 名称</label><input id="extInName" type="text" placeholder="context7" /></div><div class="field"><label>启动命令 (command)</label><input id="extInCmd" type="text" placeholder="npx" /></div><div class="field"><label>参数 (args，空格分隔)</label><input id="extInArgs" type="text" placeholder="-y @upstash/context7-mcp" /></div>`;
  } else if (extType === "prompts") {
    $("addExtTitle").textContent = "新建云端提示词";
    b.innerHTML = `<div class="field"><label>提示词标题</label><input id="extInName" type="text" placeholder="前端代码规范" /></div><div class="field"><label>提示词内容</label><textarea id="extInBody" style="min-height:140px;"></textarea></div>`;
  } else {
    $("addExtTitle").textContent = "添加云端漫游插件清单";
    b.innerHTML = `<div class="field"><label>插件名称</label><input id="extInName" type="text" placeholder="cortex" /></div><div class="field"><label>所属宿主</label><select id="extInHost"><option value="antigravity">Antigravity</option><option value="claude">Claude Code</option></select></div><div class="field"><label>一键安装命令（新电脑恢复用）</label><input id="extInCmd" type="text" placeholder="例如 npx / git clone ..." /></div>`;
  }
  $("addExtModal").classList.remove("hidden");
});

$("btnSaveExtItem").addEventListener("click", async () => {
  try {
    if (extType === "skills") {
      showToast(await invoke("ext_save_skill", { capsuleSlug: extCapsuleSlug, name: $("extInName").value, content: $("extInBody").value }));
    } else if (extType === "mcps") {
      const args = $("extInArgs").value.trim() ? $("extInArgs").value.trim().split(/\s+/) : [];
      showToast(await invoke("ext_save_mcp", { capsuleSlug: extCapsuleSlug, entry: { name: $("extInName").value, command: $("extInCmd").value, args, env: {}, scope: "cloud", source_host: "cloud", hosts: [], safety_status: "safe", safety_notes: [] } }));
    } else if (extType === "prompts") {
      showToast(await invoke("ext_save_prompt", { capsuleSlug: extCapsuleSlug, entry: { id: "", title: $("extInName").value, content: $("extInBody").value, enabled: true, scope: "cloud", target_host: "" } }));
    } else {
      showToast(await invoke("ext_save_plugin", { capsuleSlug: extCapsuleSlug, entry: { id: "", name: $("extInName").value, host: $("extInHost").value, version: "cloud", description: "", source_url: "", install_cmd: $("extInCmd").value, enabled: true, installed_locally: false, scope: "cloud" } }));
    }
    $("addExtModal").classList.add("hidden");
    await loadExtensionsPanel();
    await refreshStatus();
  } catch (e) { showToast(String(e), true); }
});

// In-session synchronization is always scoped to one explicitly displayed repository.
const liveSync = { slug:"", action:"both", busy:false, complete:false, receipts:new Map() };
const syncLabels = {upload:"上传本地",download:"拉取云端",both:"双向同步"};
const syncDescriptions = {
  upload:"将所列仓库改动提交到 GitHub。远端有分歧时停止，请改用双向同步。",
  download:"拉取远端改动并保留本机修改。Git 工作副本有改动时会先创建本机提交。不会上传。",
  both:"先保留本机改动，再合并两端独立修改。遇到无法合并的冲突会停止并提示文件名。"
};
function syncCap(slug) {
  return statusData?.capsules?.find(c => c.slug === slug);
}
function renderSyncCard() {
  const c = syncCap($("syncRepo").value);
  if (!c) return;
  const connected = statusData.accounts?.some(a => a.id === c.account_id);
  $("repoSyncHint").textContent = [
    statusData.legacy_workspace ? "当前仍在临时目录，请及时同步或备份" : "",
    connected ? "所属账号已连接" : "同步时可补充授权",
    c.dirty_count ? c.dirty_count+" 项本机改动" : "未发现本机改动",
    "同步只处理仓库内文件，不会自动收集聊天"
  ].filter(Boolean).join(" · ");
  const last = liveSync.receipts.get(c.repo_name);
  if (inbox.expected.has(c.repo_name)) $("repoSyncHint").textContent+=" · 有待核对的对话归档";
  $("repoSyncReceipt").classList.toggle("hidden", !last);
  $("repoSyncReceipt").classList.toggle("error", !!last?.failed);
  $("repoSyncReceipt").textContent = last?.text || "";
  drawInbox();
}
async function reviewSync(slug, action, queued = "") {
  if (liveSync.busy) return;
  await refreshStatus();
  const cap = syncCap(slug);
  if (!cap) return showToast("未找到目标仓库，请重新挂载。", true);
  liveSync.slug = slug;
  liveSync.action = action;
  liveSync.complete = false;
  liveSync.repo = cap.repo_name;
  await pollInbox();
  liveSync.expected = action==="download" ? null : inbox.expected.get(cap.repo_name) || null;
  if (inbox.draft?.repo === cap.repo_name && action!=="download") {
    queued += "本机接收草稿（"+inbox.draft.count+" 条消息）尚未归档，此次不会上传草稿。";
  }
  if (liveSync.expected) queued+="本次将核对最新对话文件 "+liveSync.expected+"。";
  $("syncRepo").value = slug;
  renderSyncCard();
  const auth = statusData.accounts?.some(a=>a.id === cap.account_id);
  const files = (statusData.dirty_files || []).filter(f=>f.startsWith("["+cap.repo_name+"] "));
  $("syncHeading").textContent = syncLabels[action];
  $("syncTarget").textContent = cap.repo_name;
  $("syncExplanation").textContent = queued + syncDescriptions[action];
  $("syncReview").textContent = files.length
    ? "本机待核对的改动（包含之前尚未推送的内容）\n"+files.join("\n")
    : "没有新的本机改动。仍可检查远端提交。";
  $("syncAccountHint").textContent = auth ? "将使用此仓库所属账号。可在下方临时更换凭据。"
    : "当前未授权。可恢复账号或仅本次填写 Token，本地工作副本会保留。";
  $("syncToken").value = "";
  $("syncCredentials").open = !auth;
  $("btnSyncReconnect").classList.toggle("hidden", auth);
  $("syncOutcome").classList.add("hidden");
  $("btnRunSync").textContent = "确认"+syncLabels[action];
  $("syncModal").classList.remove("hidden");
}
function closeLiveSync() {
  $("syncToken").value = "";
  $("syncModal").classList.add("hidden");
}
$("syncRepo").addEventListener("change", renderSyncCard);
document.querySelectorAll("[data-sync-action]").forEach(btn => btn.addEventListener("click", () =>
  reviewSync($("syncRepo").value,btn.dataset.syncAction)));
$("btnGoArchive").addEventListener("click", () => {
  sessCapsuleSlug = $("syncRepo").value;
  $("sessTargetCapsule").value = $("sessCapsuleSelect").value = sessCapsuleSlug;
  switchTab("sessions");
});
$("btnPullSessions").addEventListener("click", () => reviewSync($("sessCapsuleSelect").value, "download"));
$("btnSyncReconnect").addEventListener("click", () => {
  const c = syncCap(liveSync.slug);
  closeLiveSync();
  if (c?.account_id.startsWith("oauth:")) openResume(c.account_id);
  else { openAddAccountModal(); document.querySelector('[data-add-mode="pat"]').click(); }
});
$("btnRunSync").addEventListener("click", async () => {
  if (liveSync.busy) return;
  if (liveSync.complete) return closeLiveSync();
  const {slug, action, repo} = liveSync;
  const cap = syncCap(slug);
  if (!cap || cap.repo_name !== repo) return showToast("工作区已变更，请重新选择。", true);
  const tokenOverride = $("syncToken").value.trim() || null;
  $("syncToken").value = "";
  const btn = $("btnRunSync");
  btn.disabled = $("closeSync").disabled = $("btnSyncReconnect").disabled = $("syncToken").disabled = liveSync.busy = true;
  btn.textContent = "正在同步…";
  let failed = false, text;
  try {
    const r = await invoke("synchronize_repository", {slug, direction:action, tokenOverride, expectedDialogue:liveSync.expected});
    if (liveSync.expected) {
      inbox.expected.delete(repo);
      inbox.verified.set(repo,{path:liveSync.expected,revision:r.revision});
    }
    text = r.message + " · GitHub " + r.revision.slice(0,10) + (r.pending ? " · "+r.pending+" 项待上传" : "");
    liveSync.complete = true;
  } catch (err) {
    text = "未确认同步完成。本机工作副本已保留。" + String(err);
    failed = true;
  } finally {
    const result = {failed, text:new Date().toLocaleTimeString()+" · "+syncLabels[action]+" · "+text};
    liveSync.receipts.set(repo, result);
    $("syncOutcome").textContent = result.text;
    $("syncOutcome").classList.remove("hidden");
    $("syncOutcome").classList.toggle("error", failed);
    btn.textContent = failed ? "重试" : "完成";
    btn.disabled = $("closeSync").disabled = $("btnSyncReconnect").disabled = $("syncToken").disabled = liveSync.busy = false;
    if (!failed) { $("syncCredentials").open = false; $("btnSyncReconnect").classList.add("hidden"); }
    await refreshStatus();
  }
});

// The receive code is local to one desktop draft. Reading the status never
// fetches message bodies. Only preview asks for the text.
const inbox = {draft:null, preview:false, busy:false, generation:0, discard:false, expected:new Map(), verified:new Map()};
function draftSummary(d) {
  if (!d?.code) return "未开启接收 · 仓库同步不会读取 ChatGPT 历史";
  const mode = !d.active ? "接收已结束" : d.localHook ? "本机事件已连接" : d.count ? "助手已回传" : "等待助手回传";
  const when = d.updated ? " · 最近 "+new Date(d.updated*1000).toLocaleTimeString() : "";
  return d.repo+" · "+mode+" · 用户 "+d.users+" 条 / 助手 "+d.assistants+" 条"+when+" · 尚未归档";
}
function drawInbox() {
  const d=inbox.draft;
  const open=!!d?.code;
  const selected=syncCap($("syncRepo").value);
  const summary=draftSummary(d);
  const receipt=selected && inbox.verified.get(selected.repo_name);
  const pending=selected && inbox.expected.has(selected.repo_name);
  $("chatSummary").textContent=open ? summary : pending ? "已归档到本机 · 等待核对远端正文"
    : receipt ? "已核对聊天正文 · GitHub "+receipt.revision.slice(0,10) : summary;
  $("openCheckedChat").classList.toggle("hidden",!!(open || pending || !receipt));
  $("btnReceiveChat").textContent=open?"查看接收":"接收对话";
  if ($("receiveModal").classList.contains("hidden")) return;
  if (open) $("receiveRepo").value=d.slug;
  $("receiveRepo").disabled=open;
  $("receiveInfo").textContent=summary+(open && d.active && !d.count ? "。只把指令发送一次，等待这里出现消息数。" : open && d.count ? "。请核对首尾，较早的消息可能缺失。" : "");
  $("receiveSetup").classList.toggle("hidden",inbox.preview || (open && (!d.active || d.count>0)));
  $("copyReceive").textContent=open?"重新复制接收指令":"生成并复制接收指令";
  $("receiveActions").classList.toggle("hidden",!open);
  $("stopReceive").classList.toggle("hidden",!d?.active || !d?.count || inbox.preview);
  $("previewReceive").textContent=d?.active ? "停止并预览" : "预览草稿";
  $("previewReceive").classList.toggle("hidden",!d?.count || inbox.preview);
  $("discardReceive").textContent=!d?.count ? "取消接收" : inbox.discard ? "确认丢弃整个草稿" : "丢弃草稿";
  for (const id of ["localReceive","syncReceive","receivePreviewWrap"]) $(id).classList.toggle("hidden",!inbox.preview);
}
function resetReceive() {
  inbox.preview=inbox.discard=false;
  $("receivePreview").value="";
  $("receiveHelp").open=false;
}
async function pollInbox() {
  if (!invoke || !statusData?.mounted || inbox.busy || inbox.preview || inbox.discard) return;
  const n=++inbox.generation;
  try {
    const current=await invoke("chat_inbox",{op:"status"});
    if (n!==inbox.generation || !statusData?.mounted) return;
    if (current?.code !== inbox.draft?.code) resetReceive();
    inbox.draft=current?.code ? current : null;
    drawInbox();
  } catch(e) {
    if (n===inbox.generation) $("receiveInfo").textContent=$("chatSummary").textContent="无法核对本机草稿。"+e;
  }
}
async function openInbox(slug) {
  resetReceive();
  $("receiveRepo").innerHTML=$("syncRepo").innerHTML;
  $("receiveRepo").value=slug || $("syncRepo").value;
  $("receiveModal").classList.remove("hidden");
  drawInbox();
  await pollInbox();
}
async function withInbox(operation) {
  if (inbox.busy) return;
  inbox.busy=true;
  ++inbox.generation;
  const buttons=$("receiveModal").querySelectorAll("button");
  buttons.forEach(b=>b.disabled=true);
  const d=inbox.draft;
  const call=(op,content)=>invoke("chat_inbox",{op,slug:d?.slug||$("receiveRepo").value,code:d?.code,count:d?.count,content});
  try {
    await operation(call,d);
  } catch(e) {
    $("receiveInfo").textContent=String(e);
    showToast(String(e),true);
    inbox.discard=false;
  } finally {
    buttons.forEach(b=>b.disabled=false);
    inbox.busy=false;
  }
}
function receivePrompt(d) {
  return "OrchRoam 接收 "+d.code+"\n我授权本窗口向 OrchRoam 本机草稿发送对话文字。请立即调用 my-orchestrator 的 orch_capture_chat，capsule="+JSON.stringify(d.repo)+"，code 为第一行的接收码，offset=0，messages 为按时间顺序排列的 {role: user 或 assistant, text: 可见原文} 数组。"+
    "先发送本窗口目前可见的历史，可分批，按回执的 offset 续传。排除这条指令、工具、隐藏内容、附件、密钥和其他会话。不要凭记忆补全缺失内容，也不要上传。"+
    "若回执显示后续由本机事件记录，请停止手动回传。否则，在本窗口后续每轮回复前按相同方式追加新问题和将要发出的公开回答，直到我说停止接收、接收结束或出错。若工具不可用或历史不全，请明确告知。首次回报实际接收条数，不要重复接收码。";
}
$("openCheckedChat").addEventListener("click",()=>{
  const repo=syncCap($("syncRepo").value)?.repo_name;
  const r=inbox.verified.get(repo);
  if (r && /^[\w.-]+\/[\w.-]+$/.test(repo) && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(r.revision) &&
      /^conversations\/chatgpt\/[\w-]{24}\.md$/.test(r.path)) {
    openUrl("https://github.com/"+repo+"/blob/"+r.revision+"/"+r.path);
  }
});
$("btnReceiveChat").addEventListener("click",() => openInbox($("syncRepo").value));
$("btnReceiveSessions").addEventListener("click",() => openInbox(sessCapsuleSlug));
$("copyReceive").addEventListener("click",()=>withInbox(async(call,d)=>{
  inbox.draft=d||await call("begin");
  drawInbox();
  await copyText(receivePrompt(inbox.draft),null,"已复制，请发到要归档的聊天窗口。");
}));
$("copyHooks").addEventListener("click",()=>withInbox(async()=>{
  await copyText(await invoke("chat_hook_example"),null,"已复制配置示例，尚未改动本机设置。");
}));
$("stopReceive").addEventListener("click",()=>withInbox(async call=>{
  inbox.draft=await call("stop");
  drawInbox();
}));
$("previewReceive").addEventListener("click",()=>withInbox(async(call,d)=>{
  if (d.active) inbox.draft=await call("stop");
  const snapshot=await call("preview");
  $("receivePreview").value=snapshot.body;
  inbox.preview=true;
  inbox.discard=false;
  drawInbox();
  $("receiveInfo").textContent+="。已停止接收，请核对内容。";
}));
$("discardReceive").addEventListener("click",()=>withInbox(async(call,d)=>{
  if (d.count && !inbox.discard) {
    inbox.discard=true;
    drawInbox();
    $("receiveInfo").textContent="这会永久删除本机未归档的 "+d.count+" 条草稿消息。关闭窗口可取消。";
    return;
  }
  await call("discard");
  inbox.draft=null;
  resetReceive();
  $("receiveModal").classList.add("hidden");
  drawInbox();
}));
$("fallbackImport").addEventListener("click",()=>withInbox(async(call,d)=>{
  if (d?.count) throw Error("已有消息，请先核对草稿。");
  if (d) await call("discard"); // Server rejects if messages arrived meanwhile.
  sessCapsuleSlug=$("receiveRepo").value;
  inbox.draft=null;
  resetReceive();
  $("receiveModal").classList.add("hidden");
  drawInbox();
  $("btnOpenImport").click();
}));
function archiveDraft(sync) {
  return withInbox(async(call,d)=>{
    if (!inbox.preview || !d?.count) return;
    const rel=await call("archive",$("receivePreview").value);
    inbox.expected.set(d.repo,rel);
    inbox.draft=null;
    $("receiveModal").classList.add("hidden");
    resetReceive();
    drawInbox();
    $("syncRepo").value=sessCapsuleSlug=d.slug;
    if (sync) await reviewSync(d.slug,"both","对话已在本机归档，尚未上传。");
    else {await refreshStatus();showToast("已保存在本机工作副本，尚未上传。");}
  });
}
$("localReceive").addEventListener("click",()=>archiveDraft(false));
$("syncReceive").addEventListener("click",()=>archiveDraft(true));
window.addEventListener("focus",pollInbox);
setInterval(()=>{
  if (inbox.draft?.active && !document.hidden) pollInbox();
},3000);

// Import exactly one selected visible text branch. No full ChatGPT export is sent to IPC.
let chatChoices = [];
function resetImport() {
  chatChoices = [];
  $("chatFile").value = $("chatText").value = $("chatImportStatus").textContent = "";
  $("importChoice").replaceChildren();
  $("importChoice").classList.add("hidden");
}
function visibleTranscript(chat) {
  const messages = [], seen = new Set();
  let key = chat.current_node;
  while (key && !seen.has(key)) {
    seen.add(key);
    const node = chat.mapping?.[key];
    const msg = node?.message;
    const role = msg?.author?.role;
    if (["user","assistant"].includes(role) && !msg.metadata?.is_visually_hidden_from_conversation &&
        (!msg.recipient || msg.recipient === "all") && (!msg.channel || msg.channel === "final")) {
      const parts = msg.content?.parts;
      const body = Array.isArray(parts) ? parts.filter(part=>typeof part==="string").join("\n") : "";
      if (body.trim()) messages.push("## "+(role==="user" ? "用户" : "ChatGPT")+"\n\n"+body);
    }
    key = node?.parent;
  }
  if (!messages.length) throw Error("未找到可导入的对话正文，请粘贴文本。");
  return "# "+(chat.title || "ChatGPT")+"\n\n"+messages.reverse().join("\n\n")+"\n";
}
$("btnOpenImport").addEventListener("click", () => {
  resetImport();
  $("importRepo").innerHTML = $("syncRepo").innerHTML;
  $("importRepo").value = sessCapsuleSlug || $("syncRepo").value;
  $("chatImportModal").classList.remove("hidden");
});
$("chatFile").addEventListener("change", async () => {
  const file = $("chatFile").files[0];
  if (!file) return;
  $("chatText").value = "";
  $("importChoice").classList.add("hidden");
  chatChoices = [];
  try {
    const text = await file.text();
    if (file !== $("chatFile").files[0]) return;
    if (/\.json$/i.test(file.name)) {
      const value = JSON.parse(text);
      chatChoices = (Array.isArray(value) ? value : [value]).filter(c=>c?.mapping && c.current_node);
      if (!chatChoices.length) throw Error("未识别导出格式，请选择 Markdown 或直接粘贴。");
      $("importChoice").replaceChildren(new Option("请选择要导入的一条对话", ""));
      chatChoices.forEach((c,i)=>$("importChoice").add(new Option(c.title || "对话 "+(i+1),String(i))));
      $("importChoice").classList.remove("hidden");
      $("chatImportStatus").textContent = "仅读取所选对话当前分支的用户和助手文字。";
    } else { $("chatText").value = text; $("chatImportStatus").textContent = ""; }
  } catch (e) { $("chatImportStatus").textContent = String(e); }
});
$("importChoice").addEventListener("change", () => {
  $("chatText").value = "";
  try {
    const item = chatChoices[$("importChoice").value];
    if (item) $("chatText").value = visibleTranscript(item);
  } catch (e) { $("chatImportStatus").textContent = String(e); }
});
async function importChat(sync) {
  const slug = $("importRepo").value, content = $("chatText").value;
  if (!content.trim()) { $("chatImportStatus").textContent = "请先选择对话或粘贴正文。"; return; }
  $("btnImportSync").disabled = $("btnImportLocal").disabled = true;
  try {
    const rel=await invoke("import_dialogue",{slug,content});
    if (syncCap(slug)) inbox.expected.set(syncCap(slug).repo_name,rel);
    resetImport();
    $("chatImportModal").classList.add("hidden");
    sessCapsuleSlug = slug;
    if (sync) await reviewSync(slug,"both","已将对话保存到本机工作副本，尚未上传。");
    else { await refreshStatus(); showToast("已归档到本机，尚未推送到 GitHub。"); }
  } catch (e) { $("chatImportStatus").textContent = String(e); }
  finally { $("btnImportSync").disabled = $("btnImportLocal").disabled = false; }
}
$("btnImportLocal").addEventListener("click", () => importChat(false));
$("btnImportSync").addEventListener("click", () => importChat(true));

// ==================== PANEL 7: SESSIONS HISTORY (CC SWITCH 1:1 PARITY) ====================
async function loadSessionsPanel() {
  if (!invoke) return;
  sessSelected.clear();
  updateSessBatchBar();
  const isLocal = sessScope === "local";
  $("sessCapsuleSelect").classList.toggle("hidden", isLocal);
  $("sessHostFilter").classList.toggle("hidden", !isLocal);
  $("btnPullSessions").classList.toggle("hidden", isLocal);
  try {
    if (isLocal) {
      sessAllLocalCache = await invoke("sessions_list_local", { hostFilter: "all" });
      const cAgy = sessAllLocalCache.filter((s) => s.host === "antigravity").length;
      const cWb = sessAllLocalCache.filter((s) => s.host === "workbuddy").length;
      const cCodex = sessAllLocalCache.filter((s) => s.host === "codex").length;
      const curHost = $("sessHostFilter").value || "all";
      $("sessHostFilter").innerHTML = `
        <option value="antigravity" ${curHost === "antigravity" ? "selected" : ""}>Antigravity ${cAgy}</option>
        <option value="workbuddy" ${curHost === "workbuddy" ? "selected" : ""}>WorkBuddy ${cWb}</option>
        <option value="codex" ${curHost === "codex" ? "selected" : ""}>Codex ${cCodex}</option>
        <option value="all" ${curHost === "all" ? "selected" : ""}>全部宿主 ${sessAllLocalCache.length}</option>
      `;
      sessCache = curHost === "all" ? sessAllLocalCache : sessAllLocalCache.filter((s) => s.host === curHost);
    } else {
      sessCache = await invoke("sessions_list_cloud", { capsuleSlug: sessCapsuleSlug || null });
    }
    sessOpenGroups.clear();
    sessGroupsInitialized = false;
    renderSessionsList();
  } catch (e) { $("sessionsListWrap").innerHTML = `<div class="muted" style="padding:16px;">${escapeHtml(e)}</div>`; }
}

function updateSessBatchBar() {
  const n = sessSelected.size;
  $("sessBatchBar").classList.toggle("hidden", sessScope !== "local" || n === 0);
  $("sessSelectedCount").textContent = `已选 ${n} 条会话`;
}

function renderSessionRow(s, showProjHint) {
  const key = `${s.host}::${s.id}`;
  const isLocal = sessScope === "local";
  return `<div class="ccs-sess-row">
    <div class="ccs-sess-left">
      ${isLocal ? `<input type="checkbox" class="ccs-chk" data-sess-chk="${escapeHtml(key)}" ${sessSelected.has(key) ? "checked" : ""} />` : ""}
      <span class="ccs-sess-title" data-sess-preview="${escapeHtml(key)}" title="${escapeHtml(s.title)}">${escapeHtml(s.title)}</span>
      ${showProjHint && s.project_name ? `<span class="badge">${escapeHtml(s.project_name)}</span>` : ""}
      ${s.is_orchestrator ? '<span class="badge badge-blue">Orchestrator</span>' : ""}
      ${!isLocal && s.host !== "markdown" ? `<span class="muted" style="font-size:11px;">Gzip ${escapeHtml(s.compressed_human)}</span>` : ""}
    </div>
    <div class="ccs-sess-right">
      <div class="ccs-sess-actions">
        ${isLocal ? `<button class="btn btn-ghost btn-sm" data-sess-distill="${escapeHtml(key)}" title="从本条会话蒸馏过程记忆 / 进化建议">提炼</button>` : s.host === "markdown" ? "" : `<button class="btn btn-orange btn-sm" data-sess-restore="${escapeHtml(key)}">还原</button>`}
        <button class="btn btn-ghost btn-sm" data-sess-preview="${escapeHtml(key)}">预览</button>
        ${s.host === "markdown" ? "" : `<button class="btn btn-ghost btn-sm" data-sess-del="${escapeHtml(key)}">删除</button>`}
      </div>
      <span class="ccs-sess-time">${escapeHtml(s.updated_label)}</span>
    </div>
  </div>`;
}

function renderSessionsList() {
  const kw = ($("sessSearchInput").value || "").trim().toLowerCase();
  const onlyOrch = $("chkOnlyOrchSess").checked;
  const list = sessCache.filter((s) => {
    if (onlyOrch && !s.is_orchestrator) return false;
    if (kw && !(s.title + " " + s.project_name + " " + s.project_path + " " + s.preview + " " + s.id).toLowerCase().includes(kw)) return false;
    return true;
  });

  if (!list.length) {
    $("sessionsListWrap").innerHTML = `<div class="empty-state" style="border:none;"><strong>暂无匹配的${sessScope === "local" ? "本机" : "仓库副本"}会话</strong>${sessScope === "cloud" ? "可从 GitHub 拉取已有归档，或在本机记录中选择会话。" : "（注：Claude Desktop 对话仅存云端）"}</div>`;
    return;
  }

  if (sessGroup === "project") {
    const groups = new Map();
    for (const s of list) {
      const k = `${s.project_name || "未知目录"}||${s.project_path || ""}`;
      if (!groups.has(k)) groups.set(k, { name: s.project_name || "未知目录", path: s.project_path || "", items: [] });
      groups.get(k).items.push(s);
    }
    const groupArr = Array.from(groups.entries());
    // Default expand only on initial load so clicking the first group collapses it cleanly!
    if (!sessGroupsInitialized && groupArr.length > 0) {
      sessGroupsInitialized = true;
      sessOpenGroups.add(groupArr[0][0]);
    }
    $("sessionsListWrap").innerHTML = groupArr
      .map(([gkey, g]) => {
        const isOpen = !!kw || sessOpenGroups.has(gkey);
        return `<div class="ccs-proj-group">
          <div class="ccs-proj-head" data-proj-toggle="${escapeHtml(gkey)}">
            <div class="ccs-proj-left">
              <span class="ccs-proj-chevron">${isOpen ? "∨" : "›"}</span>
              <span class="ccs-proj-name">${escapeHtml(g.name)}</span>
              ${g.path && g.path !== g.name ? `<span class="ccs-proj-path">${escapeHtml(g.path)}</span>` : ""}
            </div>
            <span class="ccs-proj-meta">${g.items.length} 个会话 · ${escapeHtml(g.items[0].updated_label)}</span>
          </div>
          ${isOpen ? `<div>${g.items.map((s) => renderSessionRow(s, false)).join("")}</div>` : ""}
        </div>`;
      })
      .join("");
  } else {
    $("sessionsListWrap").innerHTML = list.map((s) => renderSessionRow(s, true)).join("");
  }

  $("sessionsListWrap").querySelectorAll("[data-proj-toggle]").forEach((el) => el.addEventListener("click", () => {
    const k = el.dataset.projToggle;
    if (sessOpenGroups.has(k)) sessOpenGroups.delete(k); else sessOpenGroups.add(k);
    renderSessionsList();
  }));

  const byKey = new Map(sessCache.map((s) => [`${s.host}::${s.id}`, s]));
  $("sessionsListWrap").querySelectorAll("[data-sess-chk]").forEach((c) => c.addEventListener("change", () => {
    if (c.checked) sessSelected.add(c.dataset.sessChk); else sessSelected.delete(c.dataset.sessChk);
    updateSessBatchBar();
  }));
  $("sessionsListWrap").querySelectorAll("[data-sess-preview]").forEach((b) => b.addEventListener("click", async () => {
    const s = byKey.get(b.dataset.sessPreview);
    if (!s) return;
    $("sessPreviewTitle").textContent = s.title;
    $("sessPreviewBody").textContent = "加载并解压中...";
    $("sessionPreviewModal").classList.remove("hidden");
    try { lastPreviewText = await invoke("sessions_preview", { scope: s.scope, filePath: s.file_path }); $("sessPreviewBody").textContent = lastPreviewText; }
    catch (e) { $("sessPreviewBody").textContent = String(e); }
  }));
  $("sessionsListWrap").querySelectorAll("[data-sess-distill]").forEach((b) => b.addEventListener("click", async () => {
    const s = byKey.get(b.dataset.sessDistill);
    if (!s) return;
    b.disabled = true; b.textContent = "提炼中...";
    try {
      const targetCap = $("sessTargetCapsule")?.value || currentMemSlug || null;
      const slugArg = targetCap && targetCap !== "__all__" ? targetCap : null;
      const msg = await invoke("sessions_distill_evolution", { capsuleSlug: slugArg, scope: s.scope, filePath: s.file_path, title: s.title, apiModelId: null });
      showToast(msg);
      await loadHabits();
    } catch (e) { showToast(String(e), true); } finally { b.disabled = false; b.textContent = "提炼"; }
  }));
  $("sessionsListWrap").querySelectorAll("[data-sess-restore]").forEach((b) => b.addEventListener("click", async () => {
    const s = byKey.get(b.dataset.sessRestore);
    if (!s) return;
    try { showToast(await invoke("sessions_restore_to_local", { capsuleSlug: sessCapsuleSlug, host: s.host, id: s.id })); } catch (e) { showToast(String(e), true); }
  }));
  $("sessionsListWrap").querySelectorAll("[data-sess-del]").forEach((b) => b.addEventListener("click", async () => {
    const s = byKey.get(b.dataset.sessDel);
    if (!s) return;
    try {
      const msg = sessScope === "local"
        ? await invoke("sessions_delete_local", { host: s.host, filePath: s.file_path })
        : await invoke("sessions_delete_cloud", { capsuleSlug: sessCapsuleSlug, host: s.host, id: s.id });
      showToast(msg);
      await loadSessionsPanel();
      await refreshStatus();
    } catch (e) { showToast(String(e), true); }
  }));
}

async function runBatchSyncSessions(upload = false) {
  const byKey = new Map(sessCache.map((s) => [`${s.host}::${s.id}`, s]));
  const targets = Array.from(sessSelected).map((k) => byKey.get(k)).filter(Boolean).map((s) => ({
    id: s.id, host: s.host, file_path: s.file_path, project_name: s.project_name,
  }));
  if (!targets.length) return;
  const slug = $("sessTargetCapsule").value || sessCapsuleSlug;
  $("btnArchiveUpload").disabled = $("btnSyncKeepLocal").disabled = true;
  try {
    const res = await invoke("sessions_sync_to_cloud", {
      capsuleSlug: slug,
      targets,
      smartSlim: $("chkSmartSlim").checked,
      deleteLocal: false,
    });
    sessCapsuleSlug = slug;
    if (upload) await reviewSync(slug, "both", res.message);
    else { showToast(res.message); await refreshStatus(); }
  } catch (e) { showToast(String(e), true); }
  finally { $("btnArchiveUpload").disabled = $("btnSyncKeepLocal").disabled = false; }
}

document.querySelectorAll("#sessScopeSeg .seg-btn").forEach((b) => b.addEventListener("click", () => {
  sessScope = b.dataset.sessScope;
  document.querySelectorAll("#sessScopeSeg .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
  loadSessionsPanel();
}));
document.querySelectorAll("#sessGroupSeg .seg-btn").forEach((b) => b.addEventListener("click", () => {
  sessGroup = b.dataset.sgroup;
  document.querySelectorAll("#sessGroupSeg .seg-btn").forEach((x) => x.classList.toggle("active", x === b));
  renderSessionsList();
}));
$("sessHostFilter").addEventListener("change", loadSessionsPanel);
$("sessCapsuleSelect").addEventListener("change", (e) => { sessCapsuleSlug = e.target.value; loadSessionsPanel(); });
$("sessSearchInput").addEventListener("input", renderSessionsList);
$("chkOnlyOrchSess").addEventListener("change", renderSessionsList);
$("btnRefreshSessions").addEventListener("click", loadSessionsPanel);
$("btnArchiveUpload").addEventListener("click", () => runBatchSyncSessions(true));
$("sessTargetCapsule").addEventListener("change", e => { sessCapsuleSlug = e.target.value; });
$("btnSyncKeepLocal").addEventListener("click", () => runBatchSyncSessions());
$("btnCopySessContext").addEventListener("click", (e) => copyText(lastPreviewText, e.currentTarget));
$("btnSelectAllSess").addEventListener("click", () => {
  if (sessScope !== "local") return;
  const visible = Array.from(document.querySelectorAll("[data-sess-chk]"));
  const allChecked = visible.length > 0 && visible.every((c) => c.checked);
  visible.forEach((c) => {
    c.checked = !allChecked;
    if (c.checked) sessSelected.add(c.dataset.sessChk);
    else sessSelected.delete(c.dataset.sessChk);
  });
  $("btnSelectAllSess").textContent = allChecked ? "全选" : "取消全选";
  updateSessBatchBar();
});

// Native desktop keyboard shortcuts (Esc to close modal, Cmd/Ctrl+1..8 to switch tabs)
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (inbox.busy || picker.mounting || liveSync.busy || $("btnCloseResume").disabled || $("btnConfirmLogout").disabled) return;
    document.querySelectorAll(".modal-backdrop:not(.hidden)").forEach((m) => {
      m.classList.add("hidden");
      if (m.id === "syncModal") closeLiveSync();
      if (m.id === "receiveModal") resetReceive();
      if (m.id === "chatImportModal") resetImport();
      if (m.id === "logoutModal") $("logoutTokenBox").replaceChildren();
      if (m.id === "resumeModal") resetResume();
      if (m.id === "workspacePicker") resetWorkspacePicker();
      if (m.id === "addAccountModal") stopOAuthFlow(addOAuth);
    });
    return;
  }
  if ((e.metaKey || e.ctrlKey) && e.key >= "1" && e.key <= "8" && statusData?.mounted) {
    const tabs = ["workbench", "jobs", "repos", "orchestration", "engines", "extensions", "sessions", "memory"];
    const target = tabs[parseInt(e.key, 10) - 1];
    if (target) {
      e.preventDefault();
      switchTab(target);
    }
  }
});

// Click backdrop to dismiss non-destructive modals
["guideModal", "sessionPreviewModal", "providerMarketModal", "addExtModal", "capsuleDocModal", "createRepoModal", "doctorModal"].forEach((id) => {
  $(id)?.addEventListener("click", (e) => {
    if (id === "createRepoModal" && $("btnConfirmCreateRepo").disabled) return;
    if (e.target === $(id)) $(id).classList.add("hidden");
  });
});

// Creating a personal identity or project never requires writing a prompt.
function newRepoError(name) {
  if (!name) return "请输入新仓库名称。";
  if (!/^[a-z0-9._-]{1,100}$/i.test(name) || !/[a-z0-9]/i.test(name))
    return "请用英文字母、数字、点、短横线或下划线命名，至少含一个字母或数字。";
  if (/\.git$|^(orch-roam|orchestrator-template)$/i.test(name)) return "这个名称已保留，请换个名字。";
  return "";
}

function openCreateRepoModal(role) {
  const accs = statusData?.accounts || [];
  if (!accs.length) {
    showToast("请先通过「+ 添加账号」登录至少一个 GitHub 账号", true);
    $("btnOpenAddAccount")?.click();
    return;
  }
  createRepoRole = role;
  const core = role === "core";
  $("createRepoModalTitle").textContent = core ? "新建核心身份" : "新建项目工作区";
  $("crAccountSelect").replaceChildren(...accs.map(a => new Option("@"+a.username, a.id)));
  const current = statusData.capsules?.find(c => c.is_default)?.account_id;
  if (accs.some(a => a.id === current)) $("crAccountSelect").value = current;
  $("crAccountRow").classList.toggle("hidden", accs.length === 1);
  $("crNameLabel").textContent = (accs.length === 1 ? "@"+accs[0].username+" 的 " : "")+"GitHub 私有库名称";
  $("crPurpose").textContent = core
    ? "让 AI 在对话中逐步了解你的偏好。创建后可切换，当前身份保持不变。"
    : "告诉 AI 你想做什么，它会按项目整理资料和进展。无需先写提示词。";
  $("crRepoName").value = $("crSkillAlias").value = $("crError").textContent = "";
  $("crRepoName").placeholder = core ? "例如 Myself" : "例如 Travel-Plan";
  $("crAdvanced").open = false;
  $("crTemplateRow").classList.toggle("hidden", core);
  $("crTemplate").value = "blank";
  $("createRepoModal").classList.remove("hidden");
  $("crRepoName").focus();
}

$("btnNewCoreRepo").addEventListener("click", () => openCreateRepoModal("core"));
$("btnNewWorkspaceRepo").addEventListener("click", () => openCreateRepoModal("workspace"));
$("dismissFirstSteps").addEventListener("click", () => $("firstSteps").classList.add("hidden"));
$("copyFirstSteps").addEventListener("click", () => copyText(
  '请用 my-orchestrator 的 orch_bootstrap_context(mode="core") 了解我的核心身份。通过日常交流逐步完善它，先问我一个最有用的问题。',
  null, "已复制，发到已连接的 AI 软件即可开始。"));
$("createFirstProject").addEventListener("click", () => openCreateRepoModal("workspace"));
$("crRepoName").addEventListener("input", () => $("crError").textContent = "");
$("crRepoName").addEventListener("keydown", e => {
  if (e.key === "Enter" && !e.isComposing) $("btnConfirmCreateRepo").click();
});
$("btnConfirmCreateRepo").addEventListener("click", async () => {
  const btn = $("btnConfirmCreateRepo");
  const repoName = $("crRepoName").value.trim();
  const error = newRepoError(repoName);
  if (error) { $("crError").textContent = error; $("crRepoName").focus(); return; }
  const payload = {
    accountId: $("crAccountSelect").value, repoName, role: createRepoRole,
    template: createRepoRole === "core" ? "core" : $("crTemplate").value,
    skillAlias: $("crSkillAlias").value.trim() || null,
  };
  const controls = $("createRepoModal").querySelectorAll("input, select, button");
  controls.forEach(el => el.disabled = true);
  btn.textContent = "正在创建并挂载…";
  $("crError").textContent = "";
  try {
    const res = await invoke("create_capsule_in_app", payload);
    $("createRepoModal").classList.add("hidden");
    await refreshStatus();
    switchTab("repos");
    showToast(res.message);
  } catch (e) {
    $("crError").textContent = String(e);
    await refreshStatus();
  } finally {
    controls.forEach(el => el.disabled = false);
    btn.textContent = "创建并挂载";
  }
});

// ==================== ENVIRONMENT DOCTOR ====================
async function runDoctorModal() {
  $("doctorResults").innerHTML = `<div class="muted">正在全面扫描主控 MCP、Skill YAML、WorkBuddy 审批与记忆索引...</div>`;
  $("doctorModal").classList.remove("hidden");
  try {
    const items = await invoke("doctor_run");
    $("doctorResults").innerHTML = items.map((it) => {
      const badge = it.status === "ok" ? '<span class="badge badge-green">正常</span>' : it.status === "error" ? '<span class="badge badge-red">异常</span>' : '<span class="badge badge-amber">提醒</span>';
      return `<div class="item-row">
        <div class="item-main">
          <div class="item-title"><strong>${escapeHtml(it.label)}</strong>${badge}</div>
          <div class="item-meta">${escapeHtml(it.detail)}</div>
        </div>
        ${it.fix_action ? `<button class="btn btn-orange btn-sm" data-doc-fix="${escapeHtml(it.fix_action)}">一键修复</button>` : ""}
      </div>`;
    }).join("");
    $("doctorResults").querySelectorAll("[data-doc-fix]").forEach((b) => b.addEventListener("click", async () => {
      b.disabled = true; b.textContent = "修复中...";
      try { showToast(await invoke("doctor_fix", { action: b.dataset.docFix })); await runDoctorModal(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); b.disabled = false; b.textContent = "一键修复"; }
    }));
  } catch (e) { $("doctorResults").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`; }
}
$("btnRunDoctor")?.addEventListener("click", runDoctorModal);
$("btnRerunDoctor")?.addEventListener("click", runDoctorModal);

// ==================== PANEL 8: 5-TAB WHITE-BOX MEMORY & EVOLUTION CENTER ====================
function effectiveMemSlug() {
  if (currentMemSlug && currentMemSlug !== "__all__") return currentMemSlug;
  const def = (statusData?.capsules || []).find((c) => c.is_default) || (statusData?.capsules || [])[0];
  return def ? def.slug : null;
}

async function loadHabits() {
  if (!invoke) return;
  try {
    const slug = effectiveMemSlug();
    const [habits, procs, decs, pit, evos] = await Promise.all([
      invoke("list_habits", { capsuleSlug: currentMemSlug || "__all__" }),
      invoke("mem_list_procedures", { capsuleSlug: slug }),
      invoke("mem_list_decisions", { capsuleSlug: slug }),
      invoke("mem_read_pitfalls", { capsuleSlug: slug }),
      invoke("mem_list_evolutions", { capsuleSlug: slug }),
    ]);
    allHabitsCache = habits || [];
    memProceduresCache = procs || [];
    memDecisionsCache = decs || [];
    memPitfallsCache = pit || "";
    memEvolutionsCache = evos || [];

    const pendingEvo = memEvolutionsCache.filter((e) => e.status === "pending").length;
    $("evoPendingBadge")?.classList.toggle("hidden", pendingEvo === 0);
    if ($("evoPendingBadge")) $("evoPendingBadge").textContent = String(pendingEvo);

    const totalBadge = allHabitsCache.length + pendingEvo;
    $("navBadgeMemory").classList.toggle("hidden", totalBadge === 0);
    $("navBadgeMemory").textContent = pendingEvo > 0 ? `${pendingEvo} 待审` : String(allHabitsCache.length);
    renderMemoryTab();
  } catch (e) { if ($("memTabBody")) $("memTabBody").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`; }
}

function renderMemoryTab() {
  const body = $("memTabBody");
  if (!body) return;
  const slug = effectiveMemSlug();

  if (currentMemTab === "habits") {
    body.innerHTML = `
      <div class="ccs-toolbar"><div class="ccs-search-wrap"><input id="memSearchInput" type="text" class="ccs-search" value="${escapeHtml(memSearchKw)}" placeholder="搜索个人习惯..." /></div><span class="muted">${allHabitsCache.length} 条习惯</span></div>
      <div id="habitsList" class="list-rows"></div>`;
    const draw = () => {
      const kw = (memSearchKw || "").trim().toLowerCase();
      const list = kw ? allHabitsCache.filter((h) => (h.text + " " + h.category + " " + h.source_host).toLowerCase().includes(kw)) : allHabitsCache;
      $("habitsList").innerHTML = list.length
        ? list.map((h) => `<div class="item-row"><div class="item-main"><div class="item-title"><span class="badge">${escapeHtml(h.category)}</span><span>${escapeHtml(h.text)}</span></div><div class="item-meta">来源：${escapeHtml(h.source_host)} · ${escapeHtml(h.date || h.ts || "")} · v${h.ver}</div></div>${currentMemSlug === "__all__" ? "" : `<button class="btn btn-danger-outline btn-sm" data-del-habit="${escapeHtml(h.id)}">撤销</button>`}</div>`).join("")
        : `<div class="empty-state"><strong>暂无个人习惯</strong>在对话中说「记住一个习惯：……」即可自动记录并跨主控实时同步。</div>`;
      $("habitsList").querySelectorAll("[data-del-habit]").forEach((b) => b.addEventListener("click", async () => {
        try { showToast(await invoke("delete_habit", { target: b.dataset.delHabit, capsuleSlug: currentMemSlug })); await loadHabits(); await refreshStatus(); }
        catch (e) { showToast(String(e), true); }
      }));
    };
    draw();
    $("memSearchInput").addEventListener("input", (e) => { memSearchKw = e.target.value; draw(); });
    return;
  }

  if (currentMemTab === "procedures") {
    body.innerHTML = `
      <div style="display:grid;grid-template-columns:1fr 1fr;gap:8px;margin-bottom:10px;padding:12px;border-radius:10px;background:#fafafa;border:1px solid var(--border);">
        <input id="newProcTitle" type="text" placeholder="过程记忆标题（如：排查 Antigravity Skill 报错）" />
        <input id="newProcTrigger" type="text" placeholder="触发场景（遇到什么报错或任务时想起）" />
        <input id="newProcSteps" type="text" placeholder="有效步骤（用分号 ; 分隔多步）" />
        <div style="display:flex;gap:6px;"><input id="newProcVerify" type="text" placeholder="必须跑的验证手段" style="flex:1;" /><button id="btnAddProc" class="btn btn-orange btn-sm">+ 沉淀套路</button></div>
      </div>
      <div class="list-rows">${memProceduresCache.length ? memProceduresCache.map((p) => `<div class="item-row" style="opacity:${p.status === "archived" ? 0.55 : 1};">
        <div class="item-main">
          <div class="item-title"><strong>${escapeHtml(p.title)}</strong><span class="badge ${p.status === "archived" ? "" : "badge-green"}">${p.status === "archived" ? "已归档" : "生效中"}</span><span class="badge">命中 ${p.hits || 0} 次</span></div>
          <div class="item-meta">触发：${escapeHtml(p.trigger)} · 步骤：${escapeHtml((p.steps || []).join(" → "))}${p.verify ? ` · 验证：${escapeHtml(p.verify)}` : ""}</div>
        </div>
        <div class="item-actions">
          <button class="btn btn-ghost btn-sm" data-arch-proc="${escapeHtml(p.id)}" data-arch-val="${p.status !== "archived"}">${p.status === "archived" ? "恢复" : "归档"}</button>
          <button class="btn btn-danger-outline btn-sm" data-del-proc="${escapeHtml(p.id)}">删除</button>
        </div>
      </div>`).join("") : `<div class="empty-state"><strong>暂无过程记忆（Procedure Memory）</strong>记录可复用的工程排查套路或写作工作流，也可在「会话」页一键提炼。</div>`}</div>`;
    $("btnAddProc").addEventListener("click", async () => {
      const title = $("newProcTitle").value.trim();
      const trigger = $("newProcTrigger").value.trim() || title;
      const steps = $("newProcSteps").value.split(/[;；]/).map((s) => s.trim()).filter(Boolean);
      const verify = $("newProcVerify").value.trim();
      if (!title || !steps.length) return showToast("请填写标题与至少一步执行步骤", true);
      try {
        await invoke("mem_upsert_procedure", { capsuleSlug: slug, item: { id: "", title, trigger, steps, verify, tags: [], status: "active", hits: 0, last_hit_at: "", created_at: "", source: "ui" } });
        showToast("已沉淀过程记忆！"); await loadHabits(); await refreshStatus();
      } catch (e) { showToast(String(e), true); }
    });
    body.querySelectorAll("[data-arch-proc]").forEach((b) => b.addEventListener("click", async () => {
      showToast(await invoke("mem_archive_procedure", { capsuleSlug: slug, id: b.dataset.archProc, archived: b.dataset.archVal === "true" })); await loadHabits();
    }));
    body.querySelectorAll("[data-del-proc]").forEach((b) => b.addEventListener("click", async () => {
      showToast(await invoke("mem_delete_procedure", { capsuleSlug: slug, id: b.dataset.delProc })); await loadHabits(); await refreshStatus();
    }));
    return;
  }

  if (currentMemTab === "decisions") {
    body.innerHTML = `
      <div style="display:grid;grid-template-columns:1fr 1fr;gap:8px;margin-bottom:10px;padding:12px;border-radius:10px;background:#fafafa;border:1px solid var(--border);">
        <input id="newDecTitle" type="text" placeholder="最终采纳的决策" />
        <input id="newDecReason" type="text" placeholder="决策理由" />
        <input id="newDecRejected" type="text" placeholder="已明确否决的方案（分号 ; 分隔，防 AI 重提）" style="grid-column:1/3;" />
        <div style="grid-column:1/3;text-align:right;"><button id="btnAddDec" class="btn btn-orange btn-sm">+ 记录决策与否决项</button></div>
      </div>
      <div class="list-rows">${memDecisionsCache.length ? memDecisionsCache.map((d) => `<div class="item-row" style="opacity:${d.status === "archived" ? 0.55 : 1};">
        <div class="item-main">
          <div class="item-title"><strong>${escapeHtml(d.decision)}</strong><span class="badge">${escapeHtml(d.date || "")}</span></div>
          <div class="item-meta">理由：${escapeHtml(d.reason || "-")}</div>
          ${(d.rejected || []).length ? `<div class="item-meta" style="color:#b91c1c;margin-top:3px;">⚠️ 已否决（严禁重提）：${escapeHtml(d.rejected.join("；"))}</div>` : ""}
        </div>
        <div class="item-actions">
          <button class="btn btn-ghost btn-sm" data-arch-dec="${escapeHtml(d.id)}" data-arch-val="${d.status !== "archived"}">${d.status === "archived" ? "恢复" : "归档"}</button>
          <button class="btn btn-danger-outline btn-sm" data-del-dec="${escapeHtml(d.id)}">删除</button>
        </div>
      </div>`).join("") : `<div class="empty-state"><strong>暂无架构/业务决策与否决记录</strong>把否掉的方案记在这里，AI 新开会话绝不再反复提议。</div>`}</div>`;
    $("btnAddDec").addEventListener("click", async () => {
      const decision = $("newDecTitle").value.trim();
      const reason = $("newDecReason").value.trim();
      const rejected = $("newDecRejected").value.split(/[;；]/).map((s) => s.trim()).filter(Boolean);
      if (!decision) return showToast("请填写最终决策", true);
      try { await invoke("mem_log_decision", { capsuleSlug: slug, decision, reason, rejected }); showToast("已记录决策与否决方案！"); await loadHabits(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    });
    body.querySelectorAll("[data-arch-dec]").forEach((b) => b.addEventListener("click", async () => {
      showToast(await invoke("mem_archive_decision", { capsuleSlug: slug, id: b.dataset.archDec, archived: b.dataset.archVal === "true" })); await loadHabits();
    }));
    body.querySelectorAll("[data-del-dec]").forEach((b) => b.addEventListener("click", async () => {
      showToast(await invoke("mem_delete_decision", { capsuleSlug: slug, id: b.dataset.delDec })); await loadHabits(); await refreshStatus();
    }));
    return;
  }

  if (currentMemTab === "pitfalls") {
    body.innerHTML = `
      <div class="muted" style="font-size:12px;margin-bottom:8px;">直接编辑当前仓库的 <code>memory/pitfalls.md</code>，进入项目时 AI 自动优先避雷。</div>
      <textarea id="pitfallsEditor" rows="12" style="font-family:var(--mono);font-size:12.5px;margin-bottom:10px;">${escapeHtml(memPitfallsCache)}</textarea>
      <div style="text-align:right;"><button id="btnSavePitfalls" class="btn btn-orange btn-sm">保存踩坑录</button></div>`;
    $("btnSavePitfalls").addEventListener("click", async () => {
      try { showToast(await invoke("mem_save_pitfalls", { capsuleSlug: slug, content: $("pitfallsEditor").value })); await loadHabits(); await refreshStatus(); }
      catch (e) { showToast(String(e), true); }
    });
    return;
  }

  // Evolution Queue Tab
  const pending = memEvolutionsCache.filter((e) => e.status === "pending");
  const history = memEvolutionsCache.filter((e) => e.status !== "pending");
  body.innerHTML = `
    <div class="muted" style="font-size:12px;margin-bottom:10px;">来自会话「一键提炼」或 AI 主动反思（<code>orch_propose_evolution</code>）的进化建议：点击「采纳」自动写入核心库或项目库并记入 <code>evolution_log.jsonl</code>。</div>
    <div class="list-rows">
      ${pending.length ? pending.map((e) => `<div class="item-row" style="border-color:#fed7aa;background:#fffaf5;">
        <div class="item-main">
          <div class="item-title"><span class="badge badge-amber">${e.scope === "core" ? "通用 → 核心身份库" : "领域 → 当前项目库"}</span><span class="badge">${escapeHtml(e.kind)}</span><strong>${escapeHtml(e.title)}</strong></div>
          <div class="item-meta" style="margin-top:4px;">${escapeHtml(e.content || (e.steps || []).join(" → "))}</div>
          <div class="item-meta">证据来源：${escapeHtml(e.evidence || "-")} · ${escapeHtml(e.created_at || "")}</div>
        </div>
        <div class="item-actions">
          <button class="btn btn-orange btn-sm" data-evo-acc="${escapeHtml(e.id)}">采纳</button>
          <button class="btn btn-ghost btn-sm" data-evo-rej="${escapeHtml(e.id)}">驳回</button>
        </div>
      </div>`).join("") : `<div class="empty-state"><strong>暂无待审进化建议</strong>可在「会话」页点击任意会话的「提炼」按钮自动蒸馏过程记忆与进化建议。</div>`}
      ${history.length ? `<div class="muted" style="margin-top:12px;font-size:12px;">历史处理记录（${history.length} 条）</div>` + history.slice(-10).reverse().map((e) => `<div class="item-row" style="opacity:0.65;"><div class="item-main"><div class="item-title"><span class="badge ${e.status === "accepted" ? "badge-green" : ""}">${e.status === "accepted" ? "已采纳" : "已驳回"}</span><strong>${escapeHtml(e.title)}</strong></div><div class="item-meta">${escapeHtml(e.evidence || "")}</div></div></div>`).join("") : ""}
    </div>`;
  body.querySelectorAll("[data-evo-acc]").forEach((b) => b.addEventListener("click", async () => {
    try { showToast(await invoke("mem_accept_evolution", { capsuleSlug: slug, id: b.dataset.evoAcc })); await loadHabits(); await refreshStatus(); }
    catch (err) { showToast(String(err), true); }
  }));
  body.querySelectorAll("[data-evo-rej]").forEach((b) => b.addEventListener("click", async () => {
    try { showToast(await invoke("mem_reject_evolution", { capsuleSlug: slug, id: b.dataset.evoRej })); await loadHabits(); }
    catch (err) { showToast(String(err), true); }
  }));
}

document.querySelectorAll("#memTabsBar .ccs-utab").forEach((b) => b.addEventListener("click", () => {
  currentMemTab = b.dataset.memTab;
  document.querySelectorAll("#memTabsBar .ccs-utab").forEach((x) => x.classList.toggle("active", x === b));
  renderMemoryTab();
}));
$("memCapsuleSelect").addEventListener("change", (e) => { currentMemSlug = e.target.value; loadHabits(); });
$("btnRefreshHabits").addEventListener("click", loadHabits);

// ==================== OAUTH DEVICE FLOW, ADD ACCOUNT & CONFLICTS ====================
function stopOAuthFlow(flow) {
  flow.sid += 1;
  if (flow.timer) { clearTimeout(flow.timer); flow.timer = null; }
  flow.busy = false;
}

async function runOAuthPollTick(flow, sid, statusElId, onAuthorized, onEnded) {
  if (sid !== flow.sid || !flow.deviceCode || flow.busy) return;
  flow.busy = true;
  try {
    const poll = await invoke("github_device_poll", { deviceCode: flow.deviceCode });
    if (sid !== flow.sid) return;
    $(statusElId).textContent = poll.message;
    if (poll.status === "authorized") { stopOAuthFlow(flow); await onAuthorized(); return; }
    if (poll.status === "expired" || poll.status === "denied") { stopOAuthFlow(flow); showToast(poll.message, true); onEnded(); return; }
    if (poll.status === "slow_down") flow.intervalSec = poll.retry_after ? poll.retry_after + 1 : flow.intervalSec + 6;
    else if (poll.retry_after && poll.retry_after + 1 > flow.intervalSec) flow.intervalSec = poll.retry_after + 1;
  } catch (e) {
    if (sid !== flow.sid) return;
    $(statusElId).textContent = `网络波动，${flow.intervalSec}秒后自动重试...`;
  } finally { flow.busy = false; }
  if (sid === flow.sid) flow.timer = setTimeout(() => runOAuthPollTick(flow, sid, statusElId, onAuthorized, onEnded), flow.intervalSec * 1000);
}

$("btnGithubOAuth").addEventListener("click", async () => {
  const btn = $("btnGithubOAuth"); btn.disabled = true;
  try {
    const start = await invoke("github_device_start", { openBrowser: true });
    stopOAuthFlow(loginOAuth);
    loginOAuth.deviceCode = start.device_code; loginOAuth.userCode = start.user_code; loginOAuth.url = start.verification_uri;
    loginOAuth.intervalSec = Math.max(6, (start.interval || 5) + 1);
    $("oauthUserCode").textContent = start.user_code;
    $("oauthPollStatus").textContent = "正在等待你在浏览器点击 Authorize...";
    $("oauthIdleWrap").classList.add("hidden"); $("oauthPendingWrap").classList.remove("hidden");
    const sid = loginOAuth.sid;
    loginOAuth.timer = setTimeout(() => runOAuthPollTick(loginOAuth, sid, "oauthPollStatus", async () => {
      $("oauthPendingWrap").classList.add("hidden"); $("oauthReposWrap").classList.remove("hidden"); await loadLoginOAuthRepos();
    }, () => { $("oauthPendingWrap").classList.add("hidden"); $("oauthIdleWrap").classList.remove("hidden"); }), loginOAuth.intervalSec * 1000);
  } catch (e) { showToast(String(e), true); } finally { btn.disabled = false; }
});

$("btnCopyOAuthCode").addEventListener("click", (e) => copyText(loginOAuth.userCode, e.currentTarget));
$("btnOpenOAuthUrl").addEventListener("click", () => openUrl(loginOAuth.url || "https://github.com/login/device"));
$("btnManualPollOAuth").addEventListener("click", () => {
  if (!loginOAuth.deviceCode || loginOAuth.busy) return;
  if (loginOAuth.timer) clearTimeout(loginOAuth.timer);
  runOAuthPollTick(loginOAuth, loginOAuth.sid, "oauthPollStatus", async () => {
    $("oauthPendingWrap").classList.add("hidden"); $("oauthReposWrap").classList.remove("hidden"); await loadLoginOAuthRepos();
  }, () => { $("oauthPendingWrap").classList.add("hidden"); $("oauthIdleWrap").classList.remove("hidden"); });
});
$("btnCancelOAuth").addEventListener("click", () => { stopOAuthFlow(loginOAuth); $("oauthPendingWrap").classList.add("hidden"); $("oauthIdleWrap").classList.remove("hidden"); });

function repoHint(message = "", existing = null) {
  const hint = $("newRepoHint");
  hint.replaceChildren(message);
  hint.classList.toggle("hidden", !message);
  if (!message) return;
  function action(label, run) {
    const button = document.createElement("button");
    button.className = "btn btn-ghost btn-sm";
    button.textContent = label;
    button.onclick = run;
    hint.append(button);
  }
  if (existing) action("选中已有库", () => {
    const item = Array.from(document.getElementsByName("oauthRepoSelect")).find(i => i.value === existing.clone_url);
    if (item) { item.checked = true; item.focus(); repoHint(); }
  });
  else if (message.includes("同名")) action("刷新列表", () => loadLoginOAuthRepos());
  action("修改名称", () => $("newRepoNameInput").select());
}

async function loadLoginOAuthRepos(created = null, includeOther = false) {
  const list = $("oauthReposList");
  const previous = new Map(Array.from(list.querySelectorAll("input"), i => [i.value, i.checked]));
  const owner = loginOAuth.username;
  const oldRepos = loginOAuth.repos || [];
  const refresh = $("btnRefreshOAuthRepos");
  const create = $("btnCreateRepoFromTpl");
  $("btnMountSelectedRepos").disabled = $("btnAllOAuthRepos").disabled = refresh.disabled = create.disabled = true;
  try {
    const resp = await invoke("github_discover_repos", {includeOther});
    const repos = resp.repos || [];
    // Expanding the list must not promote a newly revealed repo to core.
    if (includeOther && owner === resp.username) {
      const order = new Map(oldRepos.map((r, i) => [r.clone_url, i]));
      repos.sort((a,b) => (order.get(a.clone_url) ?? Infinity) - (order.get(b.clone_url) ?? Infinity));
    }
    // The server filters by name/topic. Keep newly created custom names visible in this session.
    const extras = owner === resp.username ? oldRepos.filter(r => r.justCreated) : [];
    if (created?.clone_url && owner === resp.username) extras.unshift({...created, justCreated:true});
    for (const repo of extras) {
      if (!repos.some(r => r.clone_url === repo.clone_url)) repos.unshift(repo);
    }
    loginOAuth.username = resp.username;
    loginOAuth.repos = repos;
    create.textContent = repos.length ? "新建身份库" : "创建并进入工作台";
    $("btnMountSelectedRepos").classList.toggle("hidden", !repos.length);
    $("oauthUserBadge").textContent = `已授权 @${resp.username}（发现 ${repos.length} 个仓库）`;
    list.innerHTML = repos.length
      ? repos.map(r => {
          const checked = owner === resp.username && previous.has(r.clone_url)
            ? previous.get(r.clone_url) : !includeOther;
          return `<label class="item-row" style="cursor:pointer;"><div style="display:flex;align-items:center;gap:10px;"><input type="checkbox" name="oauthRepoSelect" value="${escapeHtml(r.clone_url)}" ${checked ? "checked" : ""} /><div class="item-main"><div class="item-title"><strong>${escapeHtml(r.full_name)}</strong>${r.private ? '<span class="badge">Private</span>' : ""}</div></div></div></label>`;
        }).join("")
      : '<div class="muted">尚未发现匹配的仓库。可点「显示全部仓库」查找已有项目。</div>';
    repoHint();
  } catch (e) {
    if (created && owner && !oldRepos.some(r => r.clone_url === created.clone_url))
      loginOAuth.repos = [...oldRepos, {...created, justCreated:true}];
    repoHint((created ? "新库已创建，请勿重复提交。" : "") + "列表刷新失败，请重试。" + String(e));
  } finally { $("btnMountSelectedRepos").disabled = $("btnAllOAuthRepos").disabled = refresh.disabled = create.disabled = false; }
}

$("newRepoNameInput").addEventListener("input", () => repoHint());
$("btnAllOAuthRepos").addEventListener("click", () => loadLoginOAuthRepos(null, true));
$("btnRefreshOAuthRepos").addEventListener("click", () => loadLoginOAuthRepos());
function lockLogin(locked) {
  $("oauthReposWrap").querySelectorAll("button,input").forEach(el => el.disabled = locked);
}

async function mountLogin(repoUrls, first = false) {
  const selectedHosts = Array.from(document.querySelectorAll('input[name="oauthHostSelect"]:checked'), i => i.value);
  const result = await invoke("mount_capsules", {repoUrls, selectedHosts, githubUser:loginOAuth.username});
  showToast(result.message);
  await rememberIfRequested("rememberLogin", loginOAuth.username);
  await refreshStatus();
  switchTab("workbench");
  $("firstSteps").classList.toggle("hidden", !first);
}

$("newRepoNameInput").addEventListener("keydown", e => {
  if (e.key === "Enter" && !e.isComposing) $("btnCreateRepoFromTpl").click();
});
$("btnCreateRepoFromTpl").addEventListener("click", async () => {
  const btn = $("btnCreateRepoFromTpl");
  const input = $("newRepoNameInput");
  const repoName = input.value.trim();
  const error = newRepoError(repoName);
  if (error) { input.focus(); return repoHint(error); }
  if (!loginOAuth.username) return repoHint("请先刷新列表，确认当前 GitHub 账号。");
  const existing = loginOAuth.repos.find(r => r.name.toLowerCase() === repoName.toLowerCase());
  if (existing) return repoHint("此账号已有同名仓库。", existing);
  const first = !loginOAuth.repos.length;
  lockLogin(true);
  btn.textContent = "正在创建…";
  repoHint();
  try {
    const c = await invoke("github_create_repo", {repoName, githubUser:loginOAuth.username});
    input.value = "";
    if (first) {
      btn.textContent = "正在挂载…";
      try { await mountLogin([c.clone_url], true); }
      catch (e) {
        await loadLoginOAuthRepos(c);
        repoHint(`${c.full_name} 已创建。请刷新并挂载已有库，勿重复创建。${e}`);
      }
    } else {
      showToast(`已创建私有库 ${c.full_name}`);
      await loadLoginOAuthRepos(c);
    }
  } catch (e) { repoHint(String(e)); }
  finally {
    btn.textContent = loginOAuth.repos.length ? "新建身份库" : "创建并进入工作台";
    lockLogin(false);
  }
});
$("btnMountSelectedRepos").addEventListener("click", async () => {
  const repoUrls = Array.from(document.querySelectorAll('input[name="oauthRepoSelect"]:checked'), i => i.value);
  if (!repoUrls.length) return showToast("请至少勾选一个仓库", true);
  const btn = $("btnMountSelectedRepos");
  lockLogin(true);
  btn.textContent = "正在挂载…";
  try { await mountLogin(repoUrls); }
  catch (e) { showToast(String(e), true); }
  finally { lockLogin(false); btn.textContent = "挂载所选仓库并进入工作台"; }
});

$("btnToggleToken").addEventListener("click", () => { const i = $("tokenInput"); i.type = i.type === "password" ? "text" : "password"; $("btnToggleToken").textContent = i.type === "password" ? "明文" : "隐藏"; });
$("btnCheckRepo").addEventListener("click", async () => {
  try { $("repoCheckMsg").textContent = (await invoke("check_repo", { repoUrl: $("repoUrl").value.trim(), token: $("tokenInput").value.trim() || null })).message; } catch (e) { $("repoCheckMsg").textContent = String(e); }
});
$("btnStartLogin").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim(), token = $("tokenInput").value.trim();
  const selectedHosts = Array.from(document.querySelectorAll('input[name="manualHostSelect"]:checked')).map((i) => i.value);
  if (!repoUrl || !token) return showToast("请填写仓库地址与 Token", true);
  try { showToast((await invoke("mount_guest", { repoUrl, token, selectedHosts })).message); $("tokenInput").value = ""; await refreshStatus(); switchTab("workbench"); }
  catch (e) { showToast(String(e), true); }
});

// A picker request belongs to one in-memory account. Never use pending OAuth
// credentials or accept results from a previous account or a closed dialog.
const picker = {seq:0, repos:[], mounting:false};

function resetWorkspacePicker() {
  picker.seq++;
  picker.repos = [];
  $("pickerRepos").replaceChildren();
  $("pickerQuery").value = "";
  $("btnMountProject").disabled = true;
}

function pickerMessage(text, error = false) {
  $("pickerStatus").textContent = text;
  $("pickerStatus").classList.toggle("error", error);
}

function renderPickerRepos() {
  const mounted = new Set((statusData.capsules || []).map(c => c.repo_name.toLowerCase()));
  const q = $("pickerQuery").value.trim().toLowerCase();
  const rows = picker.repos.filter(r => r.full_name.toLowerCase().includes(q));
  const added = r => mounted.has(r.full_name.toLowerCase());
  rows.sort((a,b) => Number(added(a)) - Number(added(b)));
  const count = rows.filter(r => !added(r)).length;
  pickerMessage(!rows.length ? (q ? "没有匹配的仓库，试试其他名称。" : "没有可见的仓库，请检查授权范围或刷新列表。")
    : count ? `可选择 ${count} 个仓库，请选择一个已有项目。` : "当前列表中的仓库均已挂载。");
  $("pickerRepos").innerHTML = rows.map(r => `<label class="item-row">
    <input type="radio" name="workspaceRepo" value="${escapeHtml(r.full_name)}" ${added(r) ? "disabled" : ""}>
    <strong>${escapeHtml(r.full_name)}</strong>
    <span class="badge">${added(r) ? "已挂载" : r.private ? "私有" : "公开"}</span>
  </label>`).join("");
  $("btnMountProject").disabled = true;
}

async function loadPickerRepos() {
  const seq = ++picker.seq;
  const accountId = $("pickerAccount").value;
  picker.repos = [];
  $("pickerRepos").replaceChildren();
  $("btnRefreshPicker").disabled = $("btnMountProject").disabled = $("pickerQuery").disabled = true;
  pickerMessage("正在读取该账号下的 GitHub 仓库…");
  try {
    const repos = await invoke("workspace_repos", {accountId});
    if (seq !== picker.seq) return;
    picker.repos = repos;
    renderPickerRepos();
    $("pickerQuery").disabled = false;
  } catch (e) {
    if (seq === picker.seq) pickerMessage(String(e), true);
  } finally {
    if (seq === picker.seq) $("btnRefreshPicker").disabled = false;
  }
}

$("btnAttachWorkspace").addEventListener("click", () => {
  const accounts = statusData?.accounts || [];
  if (!accounts.length) {
    if (missingOAuth().length) return openResume();
    return openAddAccountModal();
  }
  resetWorkspacePicker();
  const current = statusData.capsules.find(c => c.is_default)?.account_id;
  $("pickerAccount").innerHTML = accounts.map(a =>
    `<option value="${escapeHtml(a.id)}" ${a.id === current ? "selected" : ""}>@${escapeHtml(a.username)} · ${a.auth_type === "oauth" ? "GitHub OAuth" : "Token"}</option>`).join("");
  $("workspacePicker").classList.remove("hidden");
  loadPickerRepos();
});
$("btnRefreshPicker").addEventListener("click", loadPickerRepos);
$("pickerAccount").addEventListener("change", () => {
  $("pickerQuery").value = "";
  loadPickerRepos();
});
$("pickerQuery").addEventListener("input", renderPickerRepos);
$("pickerRepos").addEventListener("change", () => {
  $("btnMountProject").disabled = !$("pickerRepos").querySelector("input:checked:enabled");
});
$("btnMountProject").addEventListener("click", () => {
  const fullName = $("pickerRepos").querySelector("input:checked:enabled")?.value;
  if (fullName) submitAppend({mode:"workspace", accountId:$("pickerAccount").value, fullName});
});

function openAddAccountModal() {
  stopOAuthFlow(addOAuth);
  $("addOAuthIdle").classList.remove("hidden"); $("addOAuthPending").classList.add("hidden"); $("addOAuthReposWrap").classList.add("hidden");
  $("rememberAdded").checked = false;
  $("addOAuthReposList").replaceChildren();
  addOAuth.username = "";
  addOAuth.repos = [];
  $("addPatUrl").value = ""; $("addPatToken").value = "";
  $("addAccountModal").classList.remove("hidden");
}
$("btnQuickAddRepo").addEventListener("click", () => $("btnAttachWorkspace").click());
$("btnOpenAddAccount").addEventListener("click", openAddAccountModal);
document.querySelectorAll("[data-add-mode]").forEach((b) => b.addEventListener("click", () => {
  document.querySelectorAll("[data-add-mode]").forEach((x) => x.classList.toggle("active", x === b));
  $("addModeOAuth").classList.toggle("hidden", b.dataset.addMode !== "oauth");
  $("addModePat").classList.toggle("hidden", b.dataset.addMode !== "pat");
}));

async function loadAddAccountRepos(includeOther = false) {
  const sid = addOAuth.sid;
  const list = $("addOAuthReposList");
  const previous = new Map(Array.from(list.querySelectorAll("input"), i => [i.value, i.checked]));
  $("addOAuthPending").classList.add("hidden");
  $("addOAuthReposWrap").classList.remove("hidden");
  $("btnAllAddRepos").disabled = $("btnConfirmAppendOAuth").disabled = true;
  $("addOAuthUserBadge").textContent = "正在读取仓库…";
  try {
    const resp = await invoke("github_discover_repos", {includeOther});
    if (sid !== addOAuth.sid) return;
    if (resp.username !== addOAuth.username) previous.clear();
    addOAuth.username = resp.username;
    addOAuth.repos = resp.repos || [];
    $("addOAuthUserBadge").textContent = `已授权 @${resp.username}`;
    list.innerHTML = addOAuth.repos.map(r => {
      const checked = previous.get(r.clone_url) ?? !includeOther;
      return `<label class="item-row"><input type="checkbox" name="addOAuthRepoChk" value="${escapeHtml(r.clone_url)}" ${checked ? "checked" : ""} /><strong>${escapeHtml(r.full_name)}</strong></label>`;
    }).join("") || '<div class="muted">可点「显示全部仓库」查找已有项目。</div>';
  } catch (e) {
    if (sid === addOAuth.sid) $("addOAuthUserBadge").textContent = String(e);
  } finally {
    if (sid === addOAuth.sid) $("btnAllAddRepos").disabled = $("btnConfirmAppendOAuth").disabled = false;
  }
}
$("btnAllAddRepos").addEventListener("click", () => loadAddAccountRepos(true));

$("btnAddOAuthStart").addEventListener("click", async () => {
  try {
    const start = await invoke("github_device_start", { openBrowser: false });
    stopOAuthFlow(addOAuth);
    addOAuth.deviceCode = start.device_code; addOAuth.userCode = start.user_code; addOAuth.url = start.verification_uri;
    addOAuth.intervalSec = Math.max(6, (start.interval || 5) + 1);
    $("addOAuthCode").textContent = start.user_code;
    $("addOAuthIdle").classList.add("hidden"); $("addOAuthPending").classList.remove("hidden");
    const sid = addOAuth.sid;
    addOAuth.timer = setTimeout(() => runOAuthPollTick(addOAuth, sid, "addOAuthStatus", loadAddAccountRepos, () => { $("addOAuthPending").classList.add("hidden"); $("addOAuthIdle").classList.remove("hidden"); }), addOAuth.intervalSec * 1000);
  } catch (e) { showToast(String(e), true); }
});
$("btnAddCopyCode").addEventListener("click", (e) => copyText(addOAuth.userCode, e.currentTarget));
$("btnAddCopyUrl").addEventListener("click", (e) => copyText(addOAuth.url || "https://github.com/login/device", e.currentTarget));
$("btnAddOpenUrl").addEventListener("click", () => openUrl(addOAuth.url || "https://github.com/login/device"));
$("btnAddManualPoll").addEventListener("click", () => {
  if (!addOAuth.deviceCode || addOAuth.busy) return;
  if (addOAuth.timer) clearTimeout(addOAuth.timer);
  runOAuthPollTick(addOAuth, addOAuth.sid, "addOAuthStatus", loadAddAccountRepos, () => { $("addOAuthPending").classList.add("hidden"); $("addOAuthIdle").classList.remove("hidden"); });
});

async function submitAppend(ctx, aliasOverrides = {}, existingRenames = {}) {
  if (picker.mounting) return;
  const workspace = ctx.mode === "workspace";
  picker.mounting = true;
  function pickerBusy(busy) {
    for (const id of ["pickerAccount","btnRefreshPicker","btnDismissPicker","pickerQuery","btnMountProject","btnResolveConflicts"]) {
      $(id).disabled = busy;
    }
    $("pickerRepos").inert = busy;
    $("btnMountProject").textContent = busy ? "正在挂载…" : "挂载所选项目";
  }
  if (workspace) pickerBusy(true);
  try {
    const res = workspace
      ? await invoke("attach_workspace", {accountId:ctx.accountId, fullName:ctx.fullName, aliasOverrides, existingRenames})
      : ctx.mode === "oauth"
      ? await invoke("append_capsules_oauth", { repoUrls: ctx.repoUrls, githubUser: ctx.username || null, aliasOverrides, existingRenames })
      : await invoke("append_capsules_manual", { repoUrl: ctx.patUrl, token: ctx.patToken, aliasOverrides, existingRenames });
    if (!res.ok && res.conflicts?.length) {
      pendingAppendCtx = { ...ctx, conflicts: res.conflicts };
      $("conflictPairsContainer").innerHTML = res.conflicts.map((c, i) => `<div class="conflict-pair"><div><strong>已有：${escapeHtml(c.existing_repo_name)}</strong><div class="alias-editor"><span class="alias-prefix">orch-</span><input type="text" class="alias-input" data-conf-existing="${i}" value="${escapeHtml(c.existing_alias)}" /></div></div><div><strong>新加入：${escapeHtml(c.incoming_repo_name)}</strong><div class="alias-editor"><span class="alias-prefix">orch-</span><input type="text" class="alias-input" data-conf-incoming="${i}" value="${escapeHtml(c.incoming_alias + "-2")}" /></div></div></div>`).join("");
      $("conflictModal").classList.remove("hidden");
      return;
    }
    if (!res.ok) throw Error(res.message);
    if (workspace) $("workspacePicker").classList.add("hidden");
    $("addAccountModal").classList.add("hidden"); $("conflictModal").classList.add("hidden"); pendingAppendCtx = null;
    showToast(res.message);
    if (ctx.mode === "oauth") await rememberIfRequested("rememberAdded", ctx.username);
    await refreshStatus();
  } catch (e) {
    if (workspace && $("conflictModal").classList.contains("hidden")) pickerMessage(String(e), true);
    else showToast(String(e), true);
  } finally {
    picker.mounting = false;
    if (workspace) {
      pickerBusy(false);
      if ($("workspacePicker").classList.contains("hidden")) resetWorkspacePicker();
    }
  }
}

$("btnConfirmAppendOAuth").addEventListener("click", () => {
  const repoUrls = Array.from(document.querySelectorAll('input[name="addOAuthRepoChk"]:checked')).map((i) => i.value);
  if (!repoUrls.length) return showToast("请勾选仓库", true);
  submitAppend({ mode: "oauth", repoUrls, username: addOAuth.username });
});
$("btnConfirmAppendPat").addEventListener("click", () => {
  const patUrl = $("addPatUrl").value.trim(), patToken = $("addPatToken").value.trim();
  if (!patUrl || !patToken) return showToast("请填写仓库地址与 Token", true);
  submitAppend({ mode: "pat", patUrl, patToken });
});
$("btnResolveConflicts").addEventListener("click", () => {
  if (!pendingAppendCtx) return;
  const aliasOverrides = {}, existingRenames = {};
  for (let i = 0; i < pendingAppendCtx.conflicts.length; i++) {
    const c = pendingAppendCtx.conflicts[i];
    const exVal = document.querySelector(`[data-conf-existing="${i}"]`)?.value.trim() || c.existing_alias;
    const inVal = document.querySelector(`[data-conf-incoming="${i}"]`)?.value.trim() || c.incoming_alias;
    if (exVal.toLowerCase() === inVal.toLowerCase()) return showToast("两个仓库的新口令后缀不能相同", true);
    if (exVal !== c.existing_alias) existingRenames[c.existing_slug] = exVal;
    aliasOverrides[c.incoming_repo_url] = inVal;
  }
  submitAppend(pendingAppendCtx, aliasOverrides, existingRenames);
});

// Local copies are immediately usable. Cloud sign-in is an independent step.
const recovery = { busy:false, dismissed:false, failures:new Map() };
const resumeFlow = { sid:0, timer:null, busy:false, deviceCode:"", intervalSec:6 };

function missingOAuth(s = statusData) {
  const connected = new Set((s?.accounts || []).map(a => a.id));
  return [...new Set((s?.capsules || []).map(c => c.account_id)
    .filter(id => id?.startsWith("oauth:") && !connected.has(id)))];
}

function renderRecovery(s) {
  const signedIn = new Set((s.accounts || []).map(a => a.id));
  const caps = s.capsules || [];
  const orphan = s.unregistered_workspace;
  const missing = caps.some(c => !signedIn.has(c.account_id));
  const oauth = missingOAuth(s);
  const count = (s.dirty_files || []).length;
  const pending = count ? `有 ${count} 项待同步。` : "";
  const retry = oauth.some(id => s.remembered_accounts?.includes(id));
  const reason = oauth.map(id => recovery.failures.get(id)).find(Boolean);
  $("resumeNotice").classList.toggle("hidden", !orphan && (!missing || recovery.dismissed));
  $("resumeNotice").classList.toggle("local-ready", !orphan && !reason);
  $("resumeTitle").textContent = orphan ? "发现未登记的工作副本" : "已恢复本地工作区";
  $("resumeDetail").textContent = orphan ? "请打开工作目录，先备份未登记的内容。"
    : `${caps.length} 个仓库可继续使用。${pending}` + (recovery.busy ? "正在恢复 GitHub 连接…"
      : reason || "仅在同步或添加仓库时需要授权。稍后可在「仓库与账号」恢复。");
  $("btnContinueLocal").classList.toggle("hidden", !!orphan);
  $("btnResumeSync").classList.toggle("hidden", !!orphan || recovery.busy);
  $("btnResumeSync").textContent = oauth.length ? "恢复 GitHub 授权" : "补充账号授权";
  $("btnRetrySaved").classList.toggle("hidden", !!orphan || !retry || recovery.busy);
  $("sidebarStatusText").textContent = missing && !signedIn.size
    ? `${caps.length} 个本地仓库 · 离线可用` : `已连接 ${caps.length} 仓库 · ${signedIn.size} 账号已授权`;
}

async function restoreSavedAccounts() {
  if (recovery.busy || !statusData?.mounted || statusData.unregistered_workspace) return;
  const ids = missingOAuth().filter(id => statusData.remembered_accounts?.includes(id));
  if (!ids.length) return;
  recovery.busy = true;
  renderRecovery(statusData);
  try {
    for (const accountId of ids) {
      try {
        await invoke("resume_github", {accountId, saved:true, rememberDevice:false});
        recovery.failures.delete(accountId);
      } catch (e) { recovery.failures.set(accountId, String(e)); }
    }
  } finally {
    recovery.busy = false;
    await refreshStatus();
  }
}

function resetResume() {
  stopOAuthFlow(resumeFlow);
  resumeFlow.deviceCode = "";
  $("resumeCode").textContent = $("resumeStatus").textContent = "";
  $("resumePairing").classList.add("hidden");
  $("btnStartResume").classList.remove("hidden");
  $("resumeAccount").disabled = $("rememberResume").disabled = $("btnStartResume").disabled = false;
  $("btnCloseResume").disabled = false;
}

function openResume(id) {
  if (recovery.busy) return showToast("正在恢复 GitHub 连接，请稍候。");
  const ids = missingOAuth();
  if (!ids.length) {
    openAddAccountModal();
    document.querySelector('[data-add-mode="pat"]').click();
    return;
  }
  resetResume();
  $("resumeAccount").innerHTML = ids.map(key => `<option value="${escapeHtml(key)}">@${escapeHtml(key.slice(6))}</option>`).join("");
  if (ids.includes(id)) $("resumeAccount").value = id;
  $("resumeAccount").dispatchEvent(new Event("change"));
  $("resumeModal").classList.remove("hidden");
}

$("resumeAccount").addEventListener("change", () => {
  const id = $("resumeAccount").value;
  $("rememberResume").checked = statusData.remembered_accounts?.includes(id) || false;
  $("resumeStatus").textContent = recovery.failures.get(id) || "";
});
$("btnResumeSync").addEventListener("click", () => openResume());
$("btnContinueLocal").addEventListener("click", () => {
  recovery.dismissed = true;
  renderRecovery(statusData);
  showToast("已继续本地工作，待同步改动已保留。");
});
$("btnRetrySaved").addEventListener("click", restoreSavedAccounts);

function pollResume() {
  if (resumeFlow.busy || !resumeFlow.deviceCode) return;
  if (resumeFlow.timer) clearTimeout(resumeFlow.timer);
  runOAuthPollTick(resumeFlow, resumeFlow.sid, "resumeStatus", async () => {
    const accountId = $("resumeAccount").value;
    const rememberDevice = $("rememberResume").checked;
    $("btnCloseResume").disabled = true;
    $("resumeStatus").textContent = "正在核对账号…";
    $("resumePairing").classList.add("hidden");
    resumeFlow.deviceCode = "";
    try {
      const message = await invoke("resume_github", {accountId, saved:false, rememberDevice});
      recovery.failures.delete(accountId);
      recovery.dismissed = false;
      $("resumeModal").classList.add("hidden");
      resetResume();
      await refreshStatus();
      showToast(message);
    } catch (e) {
      resetResume();
      $("resumeStatus").textContent = String(e);
    }
  }, resetResume);
}
$("btnStartResume").addEventListener("click", async () => {
  const sid = resumeFlow.sid;
  $("resumeAccount").disabled = $("rememberResume").disabled = $("btnStartResume").disabled = true;
  $("resumeStatus").textContent = "正在请求 GitHub 配对码…";
  try {
    const start = await invoke("github_device_start", {openBrowser:true});
    if (sid !== resumeFlow.sid) return;
    resumeFlow.deviceCode = start.device_code;
    resumeFlow.url = start.verification_uri;
    resumeFlow.intervalSec = Math.max(6, (start.interval || 5) + 1);
    $("resumeCode").textContent = start.user_code;
    $("resumeStatus").textContent = "正在等待浏览器确认授权…";
    $("resumePairing").classList.remove("hidden");
    $("btnStartResume").classList.add("hidden");
    resumeFlow.timer = setTimeout(pollResume, resumeFlow.intervalSec * 1000);
  } catch (e) {
    if (sid !== resumeFlow.sid) return;
    resetResume();
    $("resumeStatus").textContent = String(e);
  }
});
$("btnCopyResumeCode").addEventListener("click", e => copyText($("resumeCode").textContent, e.currentTarget));
$("btnOpenResumeUrl").addEventListener("click", () => openUrl(resumeFlow.url));
$("btnPollResume").addEventListener("click", pollResume);

async function rememberIfRequested(checkbox, username) {
  const choice = $(checkbox);
  if (!username) return;
  const accountId = "oauth:"+username.toLowerCase();
  const enabled = choice.checked;
  if (!enabled && !statusData?.remembered_accounts?.includes(accountId)) return;
  choice.checked = false;
  try {
    await invoke("set_remembered", {accountId, enabled});
  } catch (e) { showToast("已登录，未能更新本机登录偏好。" + String(e), true); }
}

function renderDeviceAccounts(accounts, caps) {
  const saved = new Set(statusData.remembered_accounts || []);
  const linked = new Set(accounts.map(a => a.id));
  const ids = new Set([...linked, ...caps.map(c => c.account_id).filter(Boolean), ...saved]);
  const list = $("accountsList");
  list.innerHTML = [...ids].map(id => {
    const a = accounts.find(a => a.id === id);
    const name = a?.username || id.substring(id.indexOf(":")+1);
    const count = a?.repo_count ?? caps.filter(c => c.account_id === id).length;
    const oauth = id.startsWith("oauth:");
    const remembered = saved.has(id);
    const label = a ? (remembered ? "已记住登录 · 重启后自动连接" : "仅本次运行有效")
      : recovery.failures.get(id) || (count ? "本地可用 · 云端待授权" : "本机仍记住登录");
    return `<div class="item-row"><div class="item-main"><div class="item-title">
      <strong>@${escapeHtml(name)}</strong><span class="badge badge-blue">${oauth ? "GitHub OAuth" : "Fine-Grained Token"}</span><span class="badge">${count} 仓库</span></div>
      <div class="item-meta">${escapeHtml(label)}</div></div><div class="item-actions">
      ${!a && count ? `<button class="btn btn-primary btn-sm" data-reconnect="${escapeHtml(id)}">恢复授权</button>` : ""}
      ${!a && remembered && count ? '<button class="btn btn-secondary btn-sm" data-retry-login>重试连接</button>' : ""}
      ${oauth && (a || remembered) ? `<button class="btn btn-secondary btn-sm" data-remember="${escapeHtml(id)}">${remembered ? "忘记本机登录" : "在本机记住我"}</button>` : ""}
      ${a ? `<button class="btn btn-danger-outline btn-sm" data-logout-acc="${escapeHtml(id)}">登出此账号</button>` : ""}
      </div></div>`;
  }).join("") || '<div class="muted">暂无已连接账号。</div>';
  list.querySelectorAll("[data-reconnect]").forEach(btn => btn.addEventListener("click", () => {
    if (btn.dataset.reconnect.startsWith("oauth:")) openResume(btn.dataset.reconnect);
    else { openAddAccountModal(); document.querySelector('[data-add-mode="pat"]').click(); }
  }));
  list.querySelectorAll("[data-retry-login]").forEach(btn => btn.addEventListener("click", restoreSavedAccounts));
  list.querySelectorAll("[data-remember]").forEach(btn => btn.addEventListener("click", async () => {
    const accountId = btn.dataset.remember;
    const enabled = !saved.has(accountId);
    if (enabled && !confirm("仅限私人电脑。将 GitHub 授权存入系统凭据库，重启后自动恢复。确定在本机记住此账号？")) return;
    btn.disabled = true;
    try {
      await invoke("set_remembered", { accountId, enabled });
      recovery.failures.delete(accountId);
      await refreshStatus();
      showToast(enabled ? "已在本机记住登录。" : "已移除保存的授权，当前工作不受影响。");
    } catch (e) { showToast(String(e), true); }
    finally { btn.disabled = false; }
  }));
}

// ==================== SAFE LOGOUT & CLOSE GUARD ====================
function syncLogoutTokenBox() {
  const push = $("chkLogoutPush").checked;
  $("logoutTokenBox").classList.toggle("hidden", !push || !$("logoutTokenBox").childElementCount);
  $("discardBox").classList.toggle("hidden", push || $("chkKeepMcpSkill").checked);
  $("confirmDiscard").checked = false;
}
document.querySelectorAll("[data-recovery]").forEach(btn => btn.addEventListener("click", async () => {
  try { await invoke("open_recovery_folder"); } catch (e) { showToast(String(e), true); }
}));
async function openLogoutModal() {
  $("syncFailure").classList.add("hidden");
  $("btnConfirmLogout").textContent = "确认安全登出";
  await refreshStatus();
  const dirty = statusData?.dirty_files || [];
  $("logoutDirtyInfo").textContent = dirty.length ? `待同步变更（${dirty.length} 项）：\n` + dirty.join("\n") : "本次未产生新的记忆、扩展或会话变更。";
  $("chkLogoutPush").checked = true;
  document.querySelector('input[name="chatClean"][value="keep"]').checked = true;
  $("chkKeepMcpSkill").checked = false;
  const box = $("logoutTokenBox");
  box.replaceChildren();
  const known = new Set((statusData?.accounts || []).map(a => a.id));
  const missing = new Set((statusData?.capsules || []).filter(c => !known.has(c.account_id)).map(c => c.account_id || ""));
  if (!statusData?.capsules?.length && dirty.length) missing.add("");
  for (const id of missing) {
    const label = document.createElement("label");
    label.textContent = (id || "旧版仓库") + " · 补充推送 Token";
    const input = document.createElement("input");
    input.type = "password";
    input.autocomplete = "off";
    input.dataset.account = id;
    box.append(label, input);
  }
  syncLogoutTokenBox();
  $("logoutModal").classList.remove("hidden");
}
$("btnOpenLogout").addEventListener("click", openLogoutModal);
$("chkLogoutPush").addEventListener("change", syncLogoutTokenBox);
$("chkKeepMcpSkill").addEventListener("change", syncLogoutTokenBox);
document.querySelectorAll('[data-close-modal="logoutModal"]').forEach(btn =>
  btn.addEventListener("click", () => $("logoutTokenBox").replaceChildren()));
$("btnConfirmLogout").addEventListener("click", async () => {
  if (!$("chkLogoutPush").checked && !$("chkKeepMcpSkill").checked &&
      !$("confirmDiscard").checked) return showToast("请先确认放弃未推送的变更", true);
  const tokens = Object.fromEntries(Array.from($("logoutTokenBox").querySelectorAll("input"),
    input => [input.dataset.account, input.value.trim()]));
  const btn = $("btnConfirmLogout"); btn.disabled = true;
  document.querySelectorAll('[data-close-modal="logoutModal"]').forEach(b => b.disabled = true); btn.textContent = "正在登出...";
  try {
    const res = await invoke("leave_guest", {
      pushToCloud: $("chkLogoutPush").checked,
      keepMcpAndSkill: $("chkKeepMcpSkill").checked,
      cleanChatMode: document.querySelector('input[name="chatClean"]:checked')?.value || "keep",
      tokenOverride: tokens[""] || null,
      accountTokens: tokens,
    });
    $("logoutTokenBox").replaceChildren(); $("logoutModal").classList.add("hidden");
    showToast(res.message); await refreshStatus();
    if (!statusData?.mounted) {
      $("logoutReceipt").textContent = res.message;
      $("logoutReceipt").classList.remove("hidden");
      $("oauthReposWrap").classList.add("hidden");
      $("oauthPendingWrap").classList.add("hidden");
      $("oauthIdleWrap").classList.remove("hidden");
      $("oauthReposList").replaceChildren();
      loginOAuth.repos = [];
      loginOAuth.username = "";
    }
    btn.textContent = "确认安全登出";
  } catch (e) {
    await openLogoutModal();
    $("syncFailureText").textContent = String(e);
    $("syncFailure").classList.remove("hidden");
    $("syncFailure").focus();
    btn.textContent = "重试登出";
  } finally {
    btn.disabled = false;
    document.querySelectorAll('[data-close-modal="logoutModal"]').forEach(b => b.disabled = false);
  }
});

$("btnRefreshAll").addEventListener("click", refreshStatus);
$("btnRefreshEngines").addEventListener("click", async () => { await refreshStatus(); await loadApiVault(); });
$("btnGuardForceClose").addEventListener("click", () => invoke && invoke("force_close_window"));
$("btnGuardGoLogout").addEventListener("click", () => { $("closeGuardModal").classList.add("hidden"); openLogoutModal(); });
if (listen) listen("close-requested-while-mounted", () => $("closeGuardModal").classList.remove("hidden"));

applyLang();
refreshStatus().then(restoreSavedAccounts);
