const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;
const $ = (id) => document.getElementById(id);

let statusData = null;
let currentTab = "workbench";
let durationTimer = null;
let wbApprovalTimer = null;
let toastTimer = null;

// OAuth state (shared helper for both Login view and Add-Account modal)
let loginOAuth = { timer: null, busy: false, intervalSec: 6, sid: 0, deviceCode: "", userCode: "", url: "", username: "", repos: [] };
let addOAuth = { timer: null, busy: false, intervalSec: 6, sid: 0, deviceCode: "", userCode: "", url: "", username: "", repos: [] };

// Pending conflict resolution state
let pendingAppendCtx = null; // { mode: 'oauth' | 'pat', repoUrls, username, patUrl, patToken, conflicts }

// Orchestration & Memory state
let currentOrchSlug = "";
let currentOrchCfg = null;
let currentMemSlug = "";
let allHabitsCache = [];
let apiVaultState = { exists: false, unlocked: true, models: [] };
let currentApiProvider = "custom";

const API_PRESETS = {
  openrouter: { provider: "openrouter", id: "or-sonnet", name: "OpenRouter Claude", url: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-4", strengths: "跨家高质量编码与长文写作" },
  deepseek: { provider: "deepseek", id: "deepseek-r1", name: "DeepSeek R1", url: "https://api.deepseek.com/v1", model: "deepseek-reasoner", strengths: "低成本深度推理与中文分析" },
  openai: { provider: "openai", id: "gpt-4.1-mini", name: "OpenAI GPT-4.1 Mini", url: "https://api.openai.com/v1", model: "gpt-4.1-mini", strengths: "高速结构化提取与日常批处理" },
  gemini: { provider: "gemini", id: "gemini-flash", name: "Gemini 2.5 Flash", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-2.5-flash", strengths: "超长上下文检索与快速总结" },
  ollama: { provider: "ollama", id: "ollama-local", name: "本地 Ollama", url: "http://127.0.0.1:11434/v1", model: "qwen2.5-coder:14b", strengths: "完全离线本地推理，零隐私外泄" },
};

// ==================== HELPERS ====================
function escapeHtml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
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
      const orig = btnEl.textContent;
      btnEl.classList.add("copied");
      btnEl.textContent = "✓ 已复制";
      setTimeout(() => {
        btnEl.classList.remove("copied");
        btnEl.textContent = orig;
      }, 1500);
    }
    if (customToast) showToast(customToast);
  } catch (e) {
    showToast("复制失败：" + e, true);
  }
}

async function openUrl(url) {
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
  const h = String(Math.floor(sec / 3600)).padStart(2, "0");
  const m = String(Math.floor((sec % 3600) / 60)).padStart(2, "0");
  const s = String(sec % 60).padStart(2, "0");
  return `${h}:${m}:${s}`;
}

function startDurationTicker(startedAtMs) {
  if (durationTimer) clearInterval(durationTimer);
  const tick = () => {
    $("dashDuration").textContent = startedAtMs ? formatDuration(Date.now() - startedAtMs) : "00:00:00";
  };
  tick();
  durationTimer = setInterval(tick, 1000);
}

function stopWbApprovalWatcher() {
  if (wbApprovalTimer) {
    clearInterval(wbApprovalTimer);
    wbApprovalTimer = null;
  }
}

function syncWbApprovalWatcher(hosts) {
  const wbNeeds = (hosts || []).some((h) => h.id === "workbuddy" && h.status_code === "needs_mcp_approval");
  if (!wbNeeds) {
    stopWbApprovalWatcher();
    return;
  }
  if (wbApprovalTimer) return;
  let busy = false;
  wbApprovalTimer = setInterval(async () => {
    if (busy) return;
    busy = true;
    try {
      const ok = await invoke("check_mcp_approval");
      if (ok) {
        stopWbApprovalWatcher();
        showToast("已自动检测到 WorkBuddy 信任 my-orchestrator！");
        await refreshStatus();
      }
    } catch (_) {
    } finally {
      busy = false;
    }
  }, 2000);
}

// ==================== NAVIGATION & MODALS ====================
function switchTab(tab) {
  currentTab = tab;
  document.querySelectorAll(".nav-item[data-tab]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === tab);
  });
  ["workbench", "repos", "orchestration", "engines", "memory"].forEach((t) => {
    $(`panel-${t}`).classList.toggle("hidden", t !== tab);
  });
  if (tab === "orchestration") loadOrchestrationPanel();
  if (tab === "engines") loadApiVault();
  if (tab === "memory") loadHabits();
}

document.querySelectorAll(".nav-item[data-tab]").forEach((btn) => {
  btn.addEventListener("click", () => switchTab(btn.dataset.tab));
});

document.querySelectorAll("[data-close-modal]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const id = btn.dataset.closeModal;
    $(id).classList.add("hidden");
    if (id === "addAccountModal") stopOAuthFlow(addOAuth);
  });
});

document.querySelectorAll("[data-open]").forEach((btn) => {
  btn.addEventListener("click", () => openUrl(btn.dataset.open));
});

$("btnOpenGuideLogin").addEventListener("click", () => $("guideModal").classList.remove("hidden"));
$("btnOpenGuideSide").addEventListener("click", () => $("guideModal").classList.remove("hidden"));

// ==================== MAIN STATUS REFRESH ====================
async function refreshStatus() {
  if (!invoke) return;
  try {
    statusData = await invoke("get_status");
    renderAll();
  } catch (e) {
    showToast("获取状态失败：" + e, true);
  }
}

function renderAll() {
  const s = statusData;
  if (!s) return;

  if (!s.mounted) {
    $("view-login").classList.remove("hidden");
    $("view-app").classList.add("hidden");
    if (durationTimer) clearInterval(durationTimer);
    stopWbApprovalWatcher();
    renderLoginHostCheckboxes(s.hosts || []);
    return;
  }

  $("view-login").classList.add("hidden");
  $("view-app").classList.remove("hidden");
  startDurationTicker(s.started_at_ms);
  syncWbApprovalWatcher(s.hosts || []);

  const caps = s.capsules || [];
  const hosts = s.hosts || [];
  const mountedHosts = hosts.filter((h) => h.mounted);
  const readyHosts = mountedHosts.filter((h) => h.ready);
  const attentionHosts = mountedHosts.filter((h) => !h.ready);
  const dirtyCount = (s.dirty_files || []).length;

  // Sidebar summary & badges
  $("sidebarStatusText").textContent = `已连接 ${caps.length} 仓库 · ${Math.max(1, (s.accounts || []).length)} 账号`;
  $("navBadgeRepos").textContent = String(caps.length);
  $("navBadgeWorkbench").classList.toggle("hidden", attentionHosts.length === 0);
  $("navBadgeWorkbench").textContent = String(attentionHosts.length);
  $("logoutDirtyDot").classList.toggle("hidden", dirtyCount === 0);

  // Workbench health strip
  $("dashCapsuleCount").textContent = `${caps.length} 个`;
  $("dashReadyHosts").textContent = `${readyHosts.length} / ${mountedHosts.length}`;
  $("dashDirtyCount").textContent = dirtyCount > 0 ? `${dirtyCount} 项待同步` : "0 项";

  // Sync capsule selectors in Orchestration & Memory tabs
  syncCapsuleSelectors(caps);

  // Render panels
  renderHostCenter(hosts, caps);
  renderAccountsAndCapsules(s.accounts || [], caps);
  renderSubHarnesses(s.sub_harnesses || []);

  if (currentTab === "orchestration") loadOrchestrationPanel();
  if (currentTab === "engines") loadApiVault();
  if (currentTab === "memory") loadHabits();
}

function syncCapsuleSelectors(caps) {
  const opts = caps
    .map((c) => `<option value="${escapeHtml(c.slug)}">${escapeHtml(c.repo_name)}${c.is_default ? "（默认）" : ""}</option>`)
    .join("");
  if (!currentOrchSlug || !caps.some((c) => c.slug === currentOrchSlug)) {
    currentOrchSlug = (caps.find((c) => c.is_default) || caps[0])?.slug || "";
  }
  if (!currentMemSlug || !caps.some((c) => c.slug === currentMemSlug)) {
    currentMemSlug = (caps.find((c) => c.is_default) || caps[0])?.slug || "";
  }
  $("orchCapsuleSelect").innerHTML = opts;
  $("orchCapsuleSelect").value = currentOrchSlug;
  $("memCapsuleSelect").innerHTML = opts;
  $("memCapsuleSelect").value = currentMemSlug;
}

// ==================== LOGIN VIEW: HOST CHECKBOXES ====================
function renderLoginHostCheckboxes(hosts) {
  const renderInto = (elId, inputName) => {
    const el = $(elId);
    if (!el || el.children.length > 0) return;
    el.innerHTML = hosts
      .map((h) => {
        const checked = h.detected && (h.id === "workbuddy" || h.id === "antigravity") ? "checked" : "";
        return `<label class="host-check-tile">
          <input type="checkbox" name="${inputName}" value="${escapeHtml(h.id)}" ${checked} />
          <span><strong>${escapeHtml(h.display_name)}</strong>${h.detected ? "" : " <span class='muted'>(未检测到)</span>"}</span>
        </label>`;
      })
      .join("");
  };
  renderInto("oauthHostsList", "oauthHostSelect");
  renderInto("manualHostsList", "manualHostSelect");
}

// ==================== PANEL 1: WORKBENCH HOST READINESS CENTER ====================
function renderHostCenter(hosts, caps) {
  const el = $("hostCenterList");
  el.innerHTML = hosts
    .map((h) => {
      const dotCls =
        h.status_code === "ready"
          ? "dot-green"
          : h.status_code === "not_mounted"
          ? "dot-gray"
          : "dot-amber";
      const badgeCls =
        h.status_code === "ready"
          ? "badge-green"
          : h.status_code === "not_mounted"
          ? ""
          : "badge-amber";
      const cardCls = h.ready ? "host-card ready" : h.mounted ? "host-card needs-action" : "host-card";

      let bodyHtml = "";
      if (h.mounted && !h.ready) {
        const stepsHtml = (h.guidance_steps || []).map((s) => `<li>${escapeHtml(s)}</li>`).join("");
        let actionBtns = "";
        if (h.status_code === "needs_skills") {
          actionBtns = `<button class="btn btn-primary btn-sm" data-host-sync-skills="${escapeHtml(h.id)}">一键添加缺失 Skill</button>`;
        } else {
          const restartLabel = h.running ? `单独重启 ${h.display_name}` : `启动 ${h.display_name}`;
          actionBtns = `
            <button class="btn btn-primary btn-sm" data-host-restart="${escapeHtml(h.id)}">${escapeHtml(restartLabel)}</button>
            <button class="btn btn-secondary btn-sm" data-host-reloaded="${escapeHtml(h.id)}">我已手动重载</button>
            <button class="btn btn-ghost btn-sm" data-host-recheck="${escapeHtml(h.id)}">重新检测</button>
          `;
        }
        bodyHtml = `<div class="host-guidance">
          <ol>${stepsHtml}</ol>
          <div class="host-actions">${actionBtns}</div>
        </div>`;
      } else if (h.ready) {
        const defaultCap = caps.find((c) => c.is_default) || caps[0];
        let chips = "";
        if (h.id === "claude") {
          const names = ["my-orch", ...caps.map((c) => c.skill_name)].filter((v, i, a) => a.indexOf(v) === i);
          chips = `<span class="muted">在 Claude 输入框点左下角 <code>+</code> 选 Prompt：</span>` +
            names.map((n) => `<button class="skill-chip-btn" data-copy-raw="${escapeHtml(n)}">${escapeHtml(n)}</button>`).join("");
        } else {
          const prefix = h.trigger_prefix || "/";
          chips = `<button class="skill-chip-btn primary-chip" data-copy-raw="${escapeHtml(prefix + "my-orch")}">${escapeHtml(prefix + "my-orch")}（默认库）</button>`;
          for (const c of caps) {
            const cmd = prefix + c.skill_name;
            chips += `<button class="skill-chip-btn" data-copy-raw="${escapeHtml(cmd)}" title="${escapeHtml(c.repo_name)}">${escapeHtml(cmd)}</button>`;
          }
        }
        bodyHtml = `<div class="host-ready-bar">
          <div class="skill-copy-row">
            ${chips}
            <button class="btn btn-secondary btn-sm" style="margin-left:auto;" data-copy-guest-host="${escapeHtml(h.id)}" data-copy-guest-slug="${escapeHtml(defaultCap?.slug || "")}">复制访客隔离首句</button>
          </div>
        </div>`;
      }

      return `<div class="${cardCls}">
        <div class="host-card-head">
          <div class="host-identity">
            <span class="dot ${dotCls}"></span>
            <div>
              <div class="host-name">
                ${escapeHtml(h.display_name)}
                <span class="badge ${badgeCls}" style="margin-left:6px;">${escapeHtml(h.status_label)}</span>
                ${h.running ? '<span class="badge badge-blue" style="margin-left:4px;">运行中</span>' : ""}
              </div>
              <div class="host-sub">${escapeHtml(h.note)}</div>
            </div>
          </div>
          <div style="display:flex;align-items:center;gap:10px;">
            ${h.ready && h.running ? `<button class="btn btn-ghost btn-sm" data-host-restart="${escapeHtml(h.id)}">重启</button>` : ""}
            <label class="toggle" title="${h.mounted ? "停用此主控" : "启用此主控"}">
              <input type="checkbox" data-host-toggle="${escapeHtml(h.id)}" ${h.mounted ? "checked" : ""} />
              <span class="toggle-slider"></span>
            </label>
          </div>
        </div>
        ${bodyHtml}
      </div>`;
    })
    .join("");

  // Bind host actions
  el.querySelectorAll("[data-host-toggle]").forEach((chk) => {
    chk.addEventListener("change", async () => {
      const id = chk.dataset.hostToggle;
      try {
        const res = await invoke(chk.checked ? "enable_host" : "disable_host", { hostId: id });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
        await refreshStatus();
      }
    });
  });

  el.querySelectorAll("[data-host-restart]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.hostRestart;
      btn.disabled = true;
      btn.textContent = "正在安全操作...";
      try {
        const res = await invoke("restart_single_host", { hostId: id });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
        btn.disabled = false;
      }
    });
  });

  el.querySelectorAll("[data-host-reloaded]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await invoke("mark_host_restarted_cmd", { hostId: btn.dataset.hostReloaded });
      showToast("已标记为最新重载状态");
      await refreshStatus();
    });
  });

  el.querySelectorAll("[data-host-recheck]").forEach((btn) => {
    btn.addEventListener("click", () => refreshStatus());
  });

  el.querySelectorAll("[data-host-sync-skills]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.hostSyncSkills;
      btn.disabled = true;
      try {
        const res = await invoke("sync_host_skills_cmd", { hostId: id });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      } finally {
        btn.disabled = false;
      }
    });
  });

  el.querySelectorAll("[data-copy-raw]").forEach((btn) => {
    btn.addEventListener("click", () => copyText(btn.dataset.copyRaw, btn));
  });

  el.querySelectorAll("[data-copy-guest-host]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await invoke("copy_guest_prompt", {
          hostId: btn.dataset.copyGuestHost,
          capsuleSlug: btn.dataset.copyGuestSlug || null,
        });
        const orig = btn.textContent;
        btn.textContent = "✓ 已复制隔离首句";
        setTimeout(() => (btn.textContent = orig), 1500);
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
}

// ==================== PANEL 2: REPOS & ACCOUNTS ====================
function renderAccountsAndCapsules(accounts, caps) {
  const accEl = $("accountsList");
  if (!accounts.length) {
    accEl.innerHTML = `<div class="muted">当前会话为进程重启后恢复状态（暂无内存凭据，登出推送时可按需补充 Token，或点击右上角重新授权）。</div>`;
  } else {
    accEl.innerHTML = accounts
      .map(
        (a) => `<div class="item-row">
          <div class="item-main">
            <div class="item-title">
              <strong>@${escapeHtml(a.username)}</strong>
              <span class="badge badge-blue">${a.auth_type === "oauth" ? "GitHub OAuth" : "Fine-Grained Token"}</span>
              <span class="badge">${a.repo_count} 个已挂载仓库</span>
            </div>
            <div class="item-meta">账号凭据仅暂存于当前内存，登出此账号时自动销毁</div>
          </div>
          <div class="item-actions">
            <button class="btn btn-danger-outline btn-sm" data-logout-acc="${escapeHtml(a.id)}">登出此账号</button>
          </div>
        </div>`
      )
      .join("");

    accEl.querySelectorAll("[data-logout-acc]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        const id = btn.dataset.logoutAcc;
        btn.disabled = true;
        try {
          const res = await invoke("logout_account", { accountId: id, pushToCloud: true });
          showToast(res.message);
          await refreshStatus();
        } catch (e) {
          showToast(String(e), true);
          btn.disabled = false;
        }
      });
    });
  }

  const capEl = $("dashCapsulesList");
  if (!caps.length) {
    capEl.innerHTML = `<div class="muted">尚未挂载个人仓库。</div>`;
    return;
  }
  capEl.innerHTML = caps
    .map(
      (c) => `<div class="item-row">
        <div class="item-main">
          <div class="item-title">
            <strong>${escapeHtml(c.repo_name)}</strong>
            ${c.is_default ? '<span class="badge badge-green">默认库 (/my-orch)</span>' : ""}
            <span class="badge">${escapeHtml(c.preset || "general")}</span>
            ${c.dirty_count > 0 ? `<span class="badge badge-amber">${c.dirty_count} 项待同步</span>` : ""}
          </div>
          <div class="item-meta">所属：@${escapeHtml(c.owner_user || "-")} · 体积：${escapeHtml(c.size_human)}</div>
          <div class="alias-editor">
            <span class="alias-prefix">专属口令：orch-</span>
            <input type="text" class="alias-input" data-alias-input="${escapeHtml(c.slug)}" value="${escapeHtml(c.skill_alias)}" />
            <button class="btn btn-secondary btn-sm" data-alias-save="${escapeHtml(c.slug)}">保存口令</button>
          </div>
        </div>
        <div class="item-actions">
          ${c.is_default ? "" : `<button class="btn btn-primary btn-sm" data-set-default="${escapeHtml(c.slug)}">设为默认</button>`}
          <button class="btn btn-secondary btn-sm" data-open-cap-dir="${escapeHtml(c.slug)}">目录</button>
          <button class="btn btn-danger-outline btn-sm" data-unmount-cap="${escapeHtml(c.slug)}">卸载</button>
        </div>
      </div>`
    )
    .join("");

  capEl.querySelectorAll("[data-alias-save]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const slug = btn.dataset.aliasSave;
      const inp = capEl.querySelector(`[data-alias-input="${CSS.escape(slug)}"]`);
      const newAlias = inp?.value.trim() || "";
      if (!newAlias) return;
      btn.disabled = true;
      try {
        const res = await invoke("rename_capsule_skill", { slug, newAlias });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      } finally {
        btn.disabled = false;
      }
    });
  });

  capEl.querySelectorAll("[data-set-default]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        const res = await invoke("switch_default_capsule", { slug: btn.dataset.setDefault });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });

  capEl.querySelectorAll("[data-open-cap-dir]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        await invoke("open_guest_folder", { capsuleSlug: btn.dataset.openCapDir });
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });

  capEl.querySelectorAll("[data-unmount-cap]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const slug = btn.dataset.unmountCap;
      btn.disabled = true;
      try {
        const res = await invoke("unmount_single_capsule", { slug, pushToCloud: true });
        showToast(res.message);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
        btn.disabled = false;
      }
    });
  });
}

// ==================== PANEL 3: ORCHESTRATION STRATEGY ====================
async function loadOrchestrationPanel() {
  if (!invoke || !currentOrchSlug) return;
  try {
    currentOrchCfg = await invoke("get_capsule_orchestration", { capsuleSlug: currentOrchSlug });
    populateRoleOptions();
    renderOrchForm(currentOrchCfg);
  } catch (e) {
    showToast("读取编排策略失败：" + e, true);
  }
}

function populateRoleOptions() {
  const subs = statusData?.sub_harnesses || [];
  const apis = apiVaultState?.models || [];
  const baseOpts = [
    `<option value="auto">自动按专长选择（推荐）</option>`,
    `<option value="none">不委派（主控自完成）</option>`,
    ...subs.map((h) => `<option value="${escapeHtml(h.id)}">子引擎：${escapeHtml(h.display_name)}</option>`),
    ...apis.map((m) => `<option value="api:${escapeHtml(m.id)}">API 模型：${escapeHtml(m.display_name)}</option>`),
  ].join("");
  ["orchBuilder", "orchReviewer", "orchResearcher"].forEach((id) => {
    $(id).innerHTML = baseOpts;
  });
}

function renderOrchForm(cfg) {
  if (!cfg) return;
  document.querySelectorAll("#orchPresetGrid .preset-card").forEach((card) => {
    card.classList.toggle("active", card.dataset.preset === cfg.preset);
  });
  document.querySelectorAll("#orchCollabSeg .seg-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.collab === cfg.collab_mode);
  });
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
}

$("orchCapsuleSelect").addEventListener("change", (e) => {
  currentOrchSlug = e.target.value;
  loadOrchestrationPanel();
});

document.querySelectorAll("#orchPresetGrid .preset-card").forEach((card) => {
  card.addEventListener("click", async () => {
    try {
      currentOrchCfg = await invoke("get_orchestration_preset", { preset: card.dataset.preset });
      renderOrchForm(currentOrchCfg);
    } catch (e) {
      showToast(String(e), true);
    }
  });
});

document.querySelectorAll("#orchCollabSeg .seg-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    if (!currentOrchCfg) return;
    currentOrchCfg.collab_mode = btn.dataset.collab;
    currentOrchCfg.preset = "custom";
    renderOrchForm(currentOrchCfg);
  });
});

$("btnSaveOrch").addEventListener("click", async () => {
  if (!currentOrchCfg) return;
  const config = {
    preset: currentOrchCfg.preset || "custom",
    collab_mode: currentOrchCfg.collab_mode || "auto",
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
  try {
    const msg = await invoke("save_capsule_orchestration", {
      capsuleSlug: currentOrchSlug,
      config,
    });
    showToast(msg);
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  }
});

// ==================== PANEL 4: SUB-HARNESSES & API VAULT ====================
function renderSubHarnesses(list) {
  const el = $("subHarnessGrid");
  el.innerHTML = list
    .map((h) => {
      let badge = "";
      let dot = "dot-gray";
      let actions = "";
      if (!h.installed) {
        badge = `<span class="badge">未安装</span>`;
        actions = `<button class="btn btn-secondary btn-sm" data-open-ext="${escapeHtml(h.install_url)}">官方下载</button>`;
      } else if (!h.logged_in) {
        dot = "dot-amber";
        badge = `<span class="badge badge-amber">已安装 · 未登录</span>`;
        actions = `<button class="btn btn-primary btn-sm" data-auth-id="${escapeHtml(h.id)}" data-auth-switch="false">终端登录</button>`;
      } else if (h.is_current_host) {
        dot = "dot-green";
        badge = `<span class="badge badge-blue">当前主控（防递归屏蔽）</span>`;
      } else {
        dot = h.enabled ? "dot-green" : "dot-gray";
        badge = h.enabled
          ? `<span class="badge badge-green">已就绪</span>`
          : `<span class="badge">已停用</span>`;
        actions = `
          <button class="btn btn-ghost btn-sm" data-auth-id="${escapeHtml(h.id)}" data-auth-switch="true">切换账号</button>
          <label class="toggle" style="margin-left:auto;">
            <input type="checkbox" data-sub-toggle="${escapeHtml(h.id)}" ${h.enabled ? "checked" : ""} />
            <span class="toggle-slider"></span>
          </label>`;
      }
      return `<div class="engine-card">
        <div class="engine-head">
          <div style="display:flex;align-items:center;gap:7px;">
            <span class="dot ${dot}"></span>
            <strong>${escapeHtml(h.display_name)}</strong>
          </div>
          ${badge}
        </div>
        <div class="engine-desc">${escapeHtml(h.strengths)}</div>
        <div class="engine-foot">${actions}</div>
      </div>`;
    })
    .join("");

  el.querySelectorAll("[data-open-ext]").forEach((b) => b.addEventListener("click", () => openUrl(b.dataset.openExt)));
  el.querySelectorAll("[data-auth-id]").forEach((b) => {
    b.addEventListener("click", async () => {
      try {
        const msg = await invoke("launch_harness_auth", {
          harnessId: b.dataset.authId,
          switchAccount: b.dataset.authSwitch === "true",
        });
        showToast(msg);
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
  el.querySelectorAll("[data-sub-toggle]").forEach((chk) => {
    chk.addEventListener("change", async () => {
      try {
        const msg = await invoke("toggle_sub_harness", { harnessId: chk.dataset.subToggle, enabled: chk.checked });
        showToast(msg);
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
}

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
  const locked = apiVaultState.exists && !apiVaultState.unlocked;
  $("apiVaultLocked").classList.toggle("hidden", !locked);
  $("apiModelsList").classList.toggle("hidden", locked);
  $("btnOpenAddApi").classList.toggle("hidden", locked);
  if (locked) return;

  const models = apiVaultState.models || [];
  if (!models.length) {
    $("apiModelsList").innerHTML = `<div class="muted">尚未添加 API 子模型。点击右上角「+ 添加 API 模型」，配置将以 AES-256-GCM 密文存入私有库。</div>`;
    return;
  }
  $("apiModelsList").innerHTML = models
    .map(
      (m) => `<div class="item-row">
        <div class="item-main">
          <div class="item-title"><strong>${escapeHtml(m.display_name)}</strong> <code>${escapeHtml(m.id)}</code></div>
          <div class="item-meta">${escapeHtml(m.provider)} · ${escapeHtml(m.model_id)} · Key: ${escapeHtml(m.key_masked)}</div>
        </div>
        <div class="item-actions">
          <label class="toggle"><input type="checkbox" data-api-toggle="${escapeHtml(m.id)}" ${m.enabled ? "checked" : ""} /><span class="toggle-slider"></span></label>
          <button class="btn btn-secondary btn-sm" data-api-test="${escapeHtml(m.id)}">测试</button>
          <button class="btn btn-danger-outline btn-sm" data-api-del="${escapeHtml(m.id)}">删除</button>
        </div>
      </div>`
    )
    .join("");

  $("apiModelsList").querySelectorAll("[data-api-toggle]").forEach((chk) => {
    chk.addEventListener("change", async () => {
      try {
        apiVaultState.models = await invoke("api_vault_toggle", { id: chk.dataset.apiToggle, enabled: chk.checked });
        renderApiVault();
      } catch (e) { showToast(String(e), true); }
    });
  });
  $("apiModelsList").querySelectorAll("[data-api-test]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      btn.disabled = true;
      btn.textContent = "测试中";
      try {
        showToast(await invoke("api_vault_test", { id: btn.dataset.apiTest }));
      } catch (e) { showToast(String(e), true); }
      finally { btn.disabled = false; btn.textContent = "测试"; }
    });
  });
  $("apiModelsList").querySelectorAll("[data-api-del]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        apiVaultState.models = await invoke("api_vault_delete", { id: btn.dataset.apiDel });
        renderApiVault();
      } catch (e) { showToast(String(e), true); }
    });
  });
}

$("btnUnlockVault").addEventListener("click", async () => {
  const pass = $("vaultUnlockPass").value.trim();
  if (!pass) return;
  try {
    apiVaultState.models = await invoke("api_vault_unlock", { passphrase: pass });
    apiVaultState.unlocked = true;
    $("vaultUnlockPass").value = "";
    renderApiVault();
    showToast("保险箱已仅在内存中解锁");
  } catch (e) {
    showToast(String(e), true);
  }
});

$("btnOpenAddApi").addEventListener("click", () => {
  currentApiProvider = "custom";
  ["apiId", "apiName", "apiUrl", "apiModel", "apiKey", "apiStrengths", "apiNewPass"].forEach((id) => ($(id).value = ""));
  $("apiNewPassWrap").classList.toggle("hidden", apiVaultState.exists);
  $("apiModelModal").classList.remove("hidden");
});

document.querySelectorAll("[data-api-preset]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const p = API_PRESETS[btn.dataset.apiPreset];
    if (!p) return;
    currentApiProvider = p.provider;
    $("apiId").value = p.id;
    $("apiName").value = p.name;
    $("apiUrl").value = p.url;
    $("apiModel").value = p.model;
    $("apiStrengths").value = p.strengths;
  });
});

$("btnSaveApiModel").addEventListener("click", async () => {
  const entry = {
    id: $("apiId").value.trim(),
    display_name: $("apiName").value.trim() || $("apiId").value.trim(),
    provider: currentApiProvider,
    base_url: $("apiUrl").value.trim(),
    model_id: $("apiModel").value.trim(),
    api_key: $("apiKey").value.trim(),
    strengths: $("apiStrengths").value.trim(),
    enabled: true,
  };
  if (!entry.id || !entry.base_url || !entry.model_id) {
    showToast("请填写调用 ID、Base URL 和模型名称", true);
    return;
  }
  const passphrase = $("apiNewPass").value.trim() || null;
  try {
    apiVaultState.models = await invoke("api_vault_upsert", { passphrase, entry });
    apiVaultState.exists = true;
    apiVaultState.unlocked = true;
    $("apiModelModal").classList.add("hidden");
    renderApiVault();
    showToast("已加密保存 API 模型：" + entry.display_name);
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  }
});

// ==================== PANEL 5: MEMORY CENTER ====================
async function loadHabits() {
  if (!invoke) return;
  try {
    allHabitsCache = await invoke("list_habits", { capsuleSlug: currentMemSlug || null });
    $("navBadgeMemory").classList.toggle("hidden", allHabitsCache.length === 0);
    $("navBadgeMemory").textContent = String(allHabitsCache.length);
    renderHabits();
  } catch (e) {
    $("habitsList").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`;
  }
}

function renderHabits() {
  const kw = ($("memSearchInput").value || "").trim().toLowerCase();
  const list = kw
    ? allHabitsCache.filter((h) => (h.text + " " + h.category + " " + h.source_host).toLowerCase().includes(kw))
    : allHabitsCache;
  if (!list.length) {
    $("habitsList").innerHTML = `<div class="muted">${kw ? "没有匹配的记忆条目。" : "当前仓库暂无已沉淀的长期习惯。在对话中直接说「记住一个习惯：……」即可自动记录。"}</div>`;
    return;
  }
  $("habitsList").innerHTML = list
    .map(
      (h) => `<div class="item-row">
        <div class="item-main">
          <div class="item-title">
            <span class="badge">${escapeHtml(h.category)}</span>
            <span>${escapeHtml(h.text)}</span>
          </div>
          <div class="item-meta">来源：${escapeHtml(h.source_host)} · ${escapeHtml(h.ts)} · v${h.ver}</div>
        </div>
        <div class="item-actions">
          <button class="btn btn-danger-outline btn-sm" data-del-habit="${escapeHtml(h.id)}">撤销</button>
        </div>
      </div>`
    )
    .join("");

  $("habitsList").querySelectorAll("[data-del-habit]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      try {
        showToast(await invoke("delete_habit", { target: btn.dataset.delHabit, capsuleSlug: currentMemSlug || null }));
        await loadHabits();
        await refreshStatus();
      } catch (e) {
        showToast(String(e), true);
      }
    });
  });
}

$("memCapsuleSelect").addEventListener("change", (e) => {
  currentMemSlug = e.target.value;
  loadHabits();
});
$("memSearchInput").addEventListener("input", renderHabits);
$("btnRefreshHabits").addEventListener("click", loadHabits);

// ==================== SHARED RFC-8628 DEVICE FLOW ENGINE ====================
function stopOAuthFlow(flow) {
  flow.sid += 1;
  if (flow.timer) {
    clearTimeout(flow.timer);
    flow.timer = null;
  }
  flow.busy = false;
}

async function runOAuthPollTick(flow, sid, statusElId, onAuthorized, onEnded) {
  if (sid !== flow.sid || !flow.deviceCode || flow.busy) return;
  flow.busy = true;
  try {
    const poll = await invoke("github_device_poll", { deviceCode: flow.deviceCode });
    if (sid !== flow.sid) return;
    $(statusElId).textContent = poll.message;
    if (poll.status === "authorized") {
      stopOAuthFlow(flow);
      await onAuthorized();
      return;
    } else if (poll.status === "expired" || poll.status === "denied") {
      stopOAuthFlow(flow);
      showToast(poll.message, true);
      onEnded();
      return;
    } else if (poll.status === "slow_down") {
      flow.intervalSec = poll.retry_after ? poll.retry_after + 1 : flow.intervalSec + 6;
    } else if (poll.retry_after && poll.retry_after + 1 > flow.intervalSec) {
      flow.intervalSec = poll.retry_after + 1;
    }
  } catch (e) {
    if (sid !== flow.sid) return;
    $(statusElId).textContent = `网络波动（${String(e)}），${flow.intervalSec}秒后自动重试...`;
  } finally {
    flow.busy = false;
  }
  if (sid === flow.sid) {
    flow.timer = setTimeout(() => runOAuthPollTick(flow, sid, statusElId, onAuthorized, onEnded), flow.intervalSec * 1000);
  }
}

// --- Login Page OAuth ---
$("btnGithubOAuth").addEventListener("click", async () => {
  const btn = $("btnGithubOAuth");
  btn.disabled = true;
  btn.textContent = "正在请求配对码...";
  try {
    const start = await invoke("github_device_start", { openBrowser: true });
    stopOAuthFlow(loginOAuth);
    loginOAuth.deviceCode = start.device_code;
    loginOAuth.userCode = start.user_code;
    loginOAuth.url = start.verification_uri;
    loginOAuth.intervalSec = Math.max(6, (start.interval || 5) + 1);
    $("oauthUserCode").textContent = start.user_code;
    $("oauthPollStatus").textContent = "正在等待你在浏览器点击 Authorize...";
    $("oauthIdleWrap").classList.add("hidden");
    $("oauthPendingWrap").classList.remove("hidden");
    showToast("已复制配对码并打开 GitHub 授权页");

    const sid = loginOAuth.sid;
    loginOAuth.timer = setTimeout(
      () =>
        runOAuthPollTick(
          loginOAuth,
          sid,
          "oauthPollStatus",
          async () => {
            $("oauthPendingWrap").classList.add("hidden");
            $("oauthReposWrap").classList.remove("hidden");
            await loadLoginOAuthRepos();
          },
          () => {
            $("oauthPendingWrap").classList.add("hidden");
            $("oauthIdleWrap").classList.remove("hidden");
          }
        ),
      loginOAuth.intervalSec * 1000
    );
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "使用 GitHub 账号一键登录";
  }
});

$("btnCopyOAuthCode").addEventListener("click", (e) => copyText(loginOAuth.userCode, e.currentTarget));
$("btnOpenOAuthUrl").addEventListener("click", () => openUrl(loginOAuth.url || "https://github.com/login/device"));
$("btnManualPollOAuth").addEventListener("click", () => {
  if (!loginOAuth.deviceCode || loginOAuth.busy) return;
  if (loginOAuth.timer) clearTimeout(loginOAuth.timer);
  $("oauthPollStatus").textContent = "正在立即核验授权状态...";
  runOAuthPollTick(
    loginOAuth,
    loginOAuth.sid,
    "oauthPollStatus",
    async () => {
      $("oauthPendingWrap").classList.add("hidden");
      $("oauthReposWrap").classList.remove("hidden");
      await loadLoginOAuthRepos();
    },
    () => {
      $("oauthPendingWrap").classList.add("hidden");
      $("oauthIdleWrap").classList.remove("hidden");
    }
  );
});
$("btnCancelOAuth").addEventListener("click", () => {
  stopOAuthFlow(loginOAuth);
  $("oauthPendingWrap").classList.add("hidden");
  $("oauthIdleWrap").classList.remove("hidden");
});

async function loadLoginOAuthRepos() {
  $("oauthReposList").innerHTML = `<div class="muted">正在扫描你的个人仓库...</div>`;
  try {
    const resp = await invoke("github_discover_repos");
    loginOAuth.username = resp.username;
    loginOAuth.repos = resp.repos || [];
    $("oauthUserBadge").textContent = `已授权 @${resp.username}（发现 ${loginOAuth.repos.length} 个仓库）`;
    if (!loginOAuth.repos.length) {
      $("oauthReposList").innerHTML = `<div class="muted">尚未发现名称含 Orchestrator 的仓库，可在下方一键从空白模板新建私有库。</div>`;
      return;
    }
    $("oauthReposList").innerHTML = loginOAuth.repos
      .map(
        (r) => `<label class="item-row" style="cursor:pointer;">
          <div style="display:flex;align-items:center;gap:10px;">
            <input type="checkbox" name="oauthRepoSelect" value="${escapeHtml(r.clone_url)}" checked />
            <div class="item-main">
              <div class="item-title"><strong>${escapeHtml(r.full_name)}</strong> ${r.private ? '<span class="badge">Private</span>' : ""}</div>
              <div class="item-meta">默认口令：<code>orch-${escapeHtml(r.full_name.toLowerCase().replace(/[^a-z0-9]+/g, "-"))}</code></div>
            </div>
          </div>
        </label>`
      )
      .join("");
  } catch (e) {
    $("oauthReposList").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`;
  }
}

$("btnRefreshOAuthRepos").addEventListener("click", loadLoginOAuthRepos);
$("btnCreateRepoFromTpl").addEventListener("click", async () => {
  const repoName = $("newRepoNameInput").value.trim() || "Orchestrator";
  const btn = $("btnCreateRepoFromTpl");
  btn.disabled = true;
  btn.textContent = "创建中...";
  try {
    const created = await invoke("github_create_repo", { repoName });
    $("newRepoNameInput").value = "";
    showToast(`已基于模板创建私有库：${created.full_name}`);
    await loadLoginOAuthRepos();
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "新建私有库";
  }
});

$("btnMountSelectedRepos").addEventListener("click", async () => {
  const repoUrls = Array.from(document.querySelectorAll('input[name="oauthRepoSelect"]:checked')).map((i) => i.value);
  const selectedHosts = Array.from(document.querySelectorAll('input[name="oauthHostSelect"]:checked')).map((i) => i.value);
  if (!repoUrls.length) return showToast("请至少勾选一个仓库", true);
  const btn = $("btnMountSelectedRepos");
  btn.disabled = true;
  btn.textContent = "正在拉取仓库并初始化...";
  try {
    const res = await invoke("mount_capsules", {
      repoUrls,
      selectedHosts,
      githubUser: loginOAuth.username || null,
    });
    showToast(res.message);
    await refreshStatus();
    switchTab("workbench");
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "挂载所选仓库并进入工作台";
  }
});

// --- Login Page Manual PAT ---
$("btnToggleToken").addEventListener("click", () => {
  const inp = $("tokenInput");
  inp.type = inp.type === "password" ? "text" : "password";
  $("btnToggleToken").textContent = inp.type === "password" ? "明文" : "隐藏";
});

$("btnCheckRepo").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim();
  const token = $("tokenInput").value.trim() || null;
  if (!repoUrl) return ($("repoCheckMsg").textContent = "请先填写仓库地址");
  $("btnCheckRepo").disabled = true;
  try {
    const res = await invoke("check_repo", { repoUrl, token });
    $("repoCheckMsg").textContent = res.message;
  } catch (e) {
    $("repoCheckMsg").textContent = String(e);
  } finally {
    $("btnCheckRepo").disabled = false;
  }
});

$("btnStartLogin").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim();
  const token = $("tokenInput").value.trim();
  const selectedHosts = Array.from(document.querySelectorAll('input[name="manualHostSelect"]:checked')).map((i) => i.value);
  if (!repoUrl || !token) return showToast("请填写私有仓库地址与 Token", true);
  const btn = $("btnStartLogin");
  btn.disabled = true;
  btn.textContent = "正在拉取仓库...";
  try {
    const res = await invoke("mount_guest", { repoUrl, token, selectedHosts });
    $("tokenInput").value = "";
    showToast(res.message);
    await refreshStatus();
    switchTab("workbench");
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "挂载并进入工作台";
  }
});

// ==================== ADD ACCOUNT / REPO MODAL + BILATERAL CONFLICT ====================
function openAddAccountModal() {
  stopOAuthFlow(addOAuth);
  $("addOAuthIdle").classList.remove("hidden");
  $("addOAuthPending").classList.add("hidden");
  $("addOAuthReposWrap").classList.add("hidden");
  $("addPatUrl").value = "";
  $("addPatToken").value = "";
  $("addAccountModal").classList.remove("hidden");
}

$("btnQuickAddRepo").addEventListener("click", openAddAccountModal);
$("btnOpenAddAccount").addEventListener("click", openAddAccountModal);

document.querySelectorAll("[data-add-mode]").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll("[data-add-mode]").forEach((b) => b.classList.toggle("active", b === btn));
    $("addModeOAuth").classList.toggle("hidden", btn.dataset.addMode !== "oauth");
    $("addModePat").classList.toggle("hidden", btn.dataset.addMode !== "pat");
  });
});

$("btnAddOAuthStart").addEventListener("click", async () => {
  const btn = $("btnAddOAuthStart");
  btn.disabled = true;
  try {
    // Do NOT force-open browser automatically so user can copy URL for incognito/account switch if desired
    const start = await invoke("github_device_start", { openBrowser: false });
    stopOAuthFlow(addOAuth);
    addOAuth.deviceCode = start.device_code;
    addOAuth.userCode = start.user_code;
    addOAuth.url = start.verification_uri;
    addOAuth.intervalSec = Math.max(6, (start.interval || 5) + 1);
    $("addOAuthCode").textContent = start.user_code;
    $("addOAuthStatus").textContent = "等待在浏览器确认授权（配对码已复制）...";
    $("addOAuthIdle").classList.add("hidden");
    $("addOAuthPending").classList.remove("hidden");

    const sid = addOAuth.sid;
    addOAuth.timer = setTimeout(
      () =>
        runOAuthPollTick(
          addOAuth,
          sid,
          "addOAuthStatus",
          async () => {
            $("addOAuthPending").classList.add("hidden");
            $("addOAuthReposWrap").classList.remove("hidden");
            await loadAddOAuthRepos();
          },
          () => {
            $("addOAuthPending").classList.add("hidden");
            $("addOAuthIdle").classList.remove("hidden");
          }
        ),
      addOAuth.intervalSec * 1000
    );
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
  }
});

$("btnAddCopyCode").addEventListener("click", (e) => copyText(addOAuth.userCode, e.currentTarget));
$("btnAddCopyUrl").addEventListener("click", (e) => copyText(addOAuth.url || "https://github.com/login/device", e.currentTarget));
$("btnAddOpenUrl").addEventListener("click", () => openUrl(addOAuth.url || "https://github.com/login/device"));
$("btnAddManualPoll").addEventListener("click", () => {
  if (!addOAuth.deviceCode || addOAuth.busy) return;
  if (addOAuth.timer) clearTimeout(addOAuth.timer);
  $("addOAuthStatus").textContent = "正在立即核验授权状态...";
  runOAuthPollTick(
    addOAuth,
    addOAuth.sid,
    "addOAuthStatus",
    async () => {
      $("addOAuthPending").classList.add("hidden");
      $("addOAuthReposWrap").classList.remove("hidden");
      await loadAddOAuthRepos();
    },
    () => {
      $("addOAuthPending").classList.add("hidden");
      $("addOAuthIdle").classList.remove("hidden");
    }
  );
});

async function loadAddOAuthRepos() {
  $("addOAuthReposList").innerHTML = `<div class="muted">正在扫描该账号下的仓库...</div>`;
  try {
    const resp = await invoke("github_discover_repos");
    addOAuth.username = resp.username;
    addOAuth.repos = resp.repos || [];
    $("addOAuthUserBadge").textContent = `已授权 @${resp.username}（发现 ${addOAuth.repos.length} 个仓库）`;
    if (!addOAuth.repos.length) {
      $("addOAuthReposList").innerHTML = `<div class="muted">未发现 Orchestrator 仓库。</div>`;
      return;
    }
    $("addOAuthReposList").innerHTML = addOAuth.repos
      .map(
        (r) => `<label class="item-row" style="cursor:pointer;">
          <div style="display:flex;align-items:center;gap:10px;">
            <input type="checkbox" name="addOAuthRepoChk" value="${escapeHtml(r.clone_url)}" checked />
            <div class="item-main">
              <div class="item-title"><strong>${escapeHtml(r.full_name)}</strong></div>
            </div>
          </div>
        </label>`
      )
      .join("");
  } catch (e) {
    $("addOAuthReposList").innerHTML = `<div class="muted">${escapeHtml(e)}</div>`;
  }
}

async function submitAppend(ctx, aliasOverrides = {}, existingRenames = {}) {
  try {
    let res;
    if (ctx.mode === "oauth") {
      res = await invoke("append_capsules_oauth", {
        repoUrls: ctx.repoUrls,
        githubUser: ctx.username || null,
        aliasOverrides,
        existingRenames,
      });
    } else {
      res = await invoke("append_capsules_manual", {
        repoUrl: ctx.patUrl,
        token: ctx.patToken,
        aliasOverrides,
        existingRenames,
      });
    }

    if (!res.ok && res.conflicts && res.conflicts.length > 0) {
      pendingAppendCtx = { ...ctx, conflicts: res.conflicts };
      openConflictModal(res.conflicts);
      return;
    }

    $("addAccountModal").classList.add("hidden");
    $("conflictModal").classList.add("hidden");
    pendingAppendCtx = null;
    showToast(res.message);
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  }
}

$("btnConfirmAppendOAuth").addEventListener("click", async () => {
  const repoUrls = Array.from(document.querySelectorAll('input[name="addOAuthRepoChk"]:checked')).map((i) => i.value);
  if (!repoUrls.length) return showToast("请至少勾选一个仓库", true);
  const btn = $("btnConfirmAppendOAuth");
  btn.disabled = true;
  await submitAppend({ mode: "oauth", repoUrls, username: addOAuth.username });
  btn.disabled = false;
});

$("btnConfirmAppendPat").addEventListener("click", async () => {
  const patUrl = $("addPatUrl").value.trim();
  const patToken = $("addPatToken").value.trim();
  if (!patUrl || !patToken) return showToast("请填写仓库地址与 Token", true);
  const btn = $("btnConfirmAppendPat");
  btn.disabled = true;
  await submitAppend({ mode: "pat", patUrl, patToken });
  btn.disabled = false;
});

function openConflictModal(conflicts) {
  $("conflictPairsContainer").innerHTML = conflicts
    .map(
      (c, i) => `<div class="conflict-pair">
        <div class="conflict-side">
          <strong>已有仓库：${escapeHtml(c.existing_repo_name)}</strong>
          <span>所属 @${escapeHtml(c.existing_owner || "-")}</span>
          <div class="alias-editor">
            <span class="alias-prefix">orch-</span>
            <input type="text" class="alias-input" data-conf-existing="${i}" value="${escapeHtml(c.existing_alias)}" />
          </div>
        </div>
        <div class="conflict-side">
          <strong>新加入仓库：${escapeHtml(c.incoming_repo_name)}</strong>
          <span>所属 @${escapeHtml(c.incoming_owner || "-")}</span>
          <div class="alias-editor">
            <span class="alias-prefix">orch-</span>
            <input type="text" class="alias-input" data-conf-incoming="${i}" value="${escapeHtml(c.incoming_alias + "-2")}" />
          </div>
        </div>
      </div>`
    )
    .join("");
  $("conflictModal").classList.remove("hidden");
}

$("btnResolveConflicts").addEventListener("click", async () => {
  if (!pendingAppendCtx) return;
  const aliasOverrides = {};
  const existingRenames = {};
  for (let i = 0; i < pendingAppendCtx.conflicts.length; i++) {
    const c = pendingAppendCtx.conflicts[i];
    const exVal = document.querySelector(`[data-conf-existing="${i}"]`)?.value.trim() || c.existing_alias;
    const inVal = document.querySelector(`[data-conf-incoming="${i}"]`)?.value.trim() || c.incoming_alias;
    if (exVal.toLowerCase() === inVal.toLowerCase()) {
      return showToast("两个仓库的新口令后缀不能相同，请修改其中一个或两个", true);
    }
    if (exVal !== c.existing_alias) existingRenames[c.existing_slug] = exVal;
    aliasOverrides[c.incoming_repo_url] = inVal;
  }
  const btn = $("btnResolveConflicts");
  btn.disabled = true;
  await submitAppend(pendingAppendCtx, aliasOverrides, existingRenames);
  btn.disabled = false;
});

// ==================== SAFE LOGOUT & CLOSE GUARD ====================
function syncLogoutTokenBox() {
  const dirtyCount = (statusData?.dirty_files || []).length;
  const needTok = dirtyCount > 0 && $("chkLogoutPush").checked && !statusData?.has_in_memory_token;
  $("logoutTokenBox").classList.toggle("hidden", !needTok);
}

async function openLogoutModal() {
  await refreshStatus();
  const dirty = statusData?.dirty_files || [];
  if (dirty.length > 0) {
    $("logoutDirtyInfo").textContent = `待同步变更（${dirty.length} 项）：\n` + dirty.join("\n");
    $("chkLogoutPush").disabled = false;
    $("chkLogoutPush").checked = true;
  } else {
    $("logoutDirtyInfo").textContent = "本次未产生新的记忆或策略变更。";
    $("chkLogoutPush").checked = false;
    $("chkLogoutPush").disabled = true;
  }
  $("chkKeepMcpSkill").checked = false;
  syncLogoutTokenBox();
  $("logoutModal").classList.remove("hidden");
}

$("btnOpenLogout").addEventListener("click", openLogoutModal);
$("chkLogoutPush").addEventListener("change", syncLogoutTokenBox);

$("btnConfirmLogout").addEventListener("click", async () => {
  const pushToCloud = !$("chkLogoutPush").disabled && $("chkLogoutPush").checked;
  const keepMcpAndSkill = $("chkKeepMcpSkill").checked;
  const cleanChatMode = document.querySelector('input[name="chatClean"]:checked')?.value || "current";
  const tokenOverride = $("logoutTokenInput").value.trim() || null;
  const btn = $("btnConfirmLogout");
  btn.disabled = true;
  btn.textContent = "正在安全登出...";
  try {
    const res = await invoke("leave_guest", { pushToCloud, keepMcpAndSkill, cleanChatMode, tokenOverride });
    $("logoutTokenInput").value = "";
    $("logoutModal").classList.add("hidden");
    showToast(res.message);
    await refreshStatus();
  } catch (e) {
    showToast(String(e), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "确认安全登出";
  }
});

$("btnRefreshAll").addEventListener("click", refreshStatus);
$("btnRefreshEngines").addEventListener("click", async () => {
  await refreshStatus();
  await loadApiVault();
});

$("btnGuardForceClose").addEventListener("click", async () => {
  if (invoke) await invoke("force_close_window");
});
$("btnGuardGoLogout").addEventListener("click", () => {
  $("closeGuardModal").classList.add("hidden");
  openLogoutModal();
});

if (listen) {
  listen("close-requested-while-mounted", () => {
    $("closeGuardModal").classList.remove("hidden");
  });
}

// Initial boot
refreshStatus();
