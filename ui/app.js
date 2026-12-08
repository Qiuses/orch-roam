const invoke = window.__TAURI__?.core?.invoke;

const $ = (id) => document.getElementById(id);

let currentStatus = null;

function showToast(msg, isError = false) {
  const el = $("toast");
  el.textContent = msg;
  el.className = `toast ${isError ? "toast-err" : "toast-ok"}`;
  clearTimeout(el._timer);
  el._timer = setTimeout(() => el.classList.add("hidden"), 6000);
}

async function refreshStatus() {
  if (!invoke) {
    showToast("未检测到 Tauri 运行时（请通过 OrchRoam 客户端打开）", true);
    return;
  }
  try {
    currentStatus = await invoke("get_status");
    renderStatus(currentStatus);
  } catch (err) {
    showToast(String(err), true);
  }
}

function renderStatus(st) {
  const pill = $("statusPill");
  if (st.mounted) {
    pill.textContent = "已挂载 · 运行中";
    pill.className = "pill pill-on";
    $("view-unmounted").classList.add("hidden");
    $("view-mounted").classList.remove("hidden");
    $("mountedDir").textContent = st.guest_dir;

    const dirtyBox = $("dirtySummary");
    const pushWrap = $("pushToggleWrap");
    const exitTokWrap = $("exitTokenWrap");

    if (st.dirty_files && st.dirty_files.length > 0) {
      dirtyBox.textContent = `检测到本次新沉淀的记忆（${st.dirty_files.length} 项）：\n` + st.dirty_files.join("\n");
      pushWrap.classList.remove("hidden");
      const needTok = $("chkPushCloud").checked && !st.has_in_memory_token;
      exitTokWrap.classList.toggle("hidden", !needTok);
    } else {
      dirtyBox.textContent = "本次尚无新的记忆变更，退场时可直接无痕清理。";
      pushWrap.classList.add("hidden");
      exitTokWrap.classList.add("hidden");
    }
  } else {
    pill.textContent = "未挂载 · 准备进场";
    pill.className = "pill pill-idle";
    $("view-mounted").classList.add("hidden");
    $("view-unmounted").classList.remove("hidden");
  }

  // Render environment tab
  const rows = [
    ["当前平台", st.platform, true],
    ["WorkBuddy", st.workbuddy_detected ? `已检测到 (${st.workbuddy_name})` : "未自动探测到（可手动重启）", st.workbuddy_detected],
    ["Git", st.has_git ? "已就绪" : "未安装（拉取云端仓库必需）", st.has_git],
    ["Antigravity (agy)", st.has_agy ? "已就绪（自动启用 orch_agy_*）" : "未安装（将优雅降级）", st.has_agy],
    ["Codex (codex)", st.has_codex ? "已就绪（自动启用 orch_codex_*）" : "未安装（将优雅降级）", st.has_codex],
    ["MCP 配置路径", st.mcp_path, true],
  ];
  $("envList").innerHTML = rows
    .map(
      ([k, v, ok]) =>
        `<div class="env-row"><span>${k}</span><span class="${ok ? "tag-ok" : "tag-no"}">${v}</span></div>`
    )
    .join("");
}

// Tabs
document.querySelectorAll(".tab").forEach((btn) => {
  btn.addEventListener("click", () => {
    document.querySelectorAll(".tab").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    const target = btn.dataset.tab;
    ["roam", "guide", "env"].forEach((name) => {
      $(`tab-${name}`).classList.toggle("hidden", name !== target);
    });
  });
});

// Mount (Step 1)
$("btnMount").addEventListener("click", async () => {
  const repoUrl = $("repoUrl").value.trim();
  const token = $("tokenInput").value.trim();
  if (!repoUrl || !token) {
    showToast("请先填写云端私有仓库地址和专属 Token", true);
    return;
  }
  const btn = $("btnMount");
  btn.disabled = true;
  btn.textContent = "正在安全拉取并挂载...";
  try {
    const res = await invoke("mount_guest", { repoUrl, token });
    $("tokenInput").value = "";
    showToast(res.message);
    await refreshStatus();
  } catch (err) {
    showToast(String(err), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "一键拉取并无痕挂载";
  }
});

// Step 2: Restart WorkBuddy
$("btnRestartWb").addEventListener("click", async () => {
  try {
    const res = await invoke("restart_workbuddy");
    showToast(res.message);
  } catch (err) {
    showToast(String(err), true);
  }
});

// Step 3: Copy Guest Prompt
$("btnCopyPrompt").addEventListener("click", async () => {
  try {
    await invoke("copy_guest_prompt");
    showToast("访客隔离首句已复制到剪贴板，去 WorkBuddy 新对话按 ⌘V / Ctrl+V 粘贴即可！");
  } catch (err) {
    showToast(String(err), true);
  }
});

// Step 4: Open Guest Folder
$("btnOpenFolder").addEventListener("click", async () => {
  try {
    const res = await invoke("open_guest_folder");
    showToast(res.message);
  } catch (err) {
    showToast(String(err), true);
  }
});

// Step 5: Leave
$("chkPushCloud").addEventListener("change", () => {
  if (!currentStatus) return;
  const needTok = $("chkPushCloud").checked && !currentStatus.has_in_memory_token;
  $("exitTokenWrap").classList.toggle("hidden", !needTok);
});

$("btnLeave").addEventListener("click", async () => {
  const hasDirty = currentStatus?.dirty_files?.length > 0;
  const pushToCloud = hasDirty && $("chkPushCloud").checked;
  const tokenOverride = $("exitTokenInput").value.trim() || null;

  const btn = $("btnLeave");
  btn.disabled = true;
  btn.textContent = "正在安全退场...";
  try {
    const res = await invoke("leave_guest", { pushToCloud, tokenOverride });
    $("exitTokenInput").value = "";
    showToast(res.message);
    await refreshStatus();
  } catch (err) {
    showToast(String(err), true);
  } finally {
    btn.disabled = false;
    btn.textContent = "一键安全退场并销毁本地残留";
  }
});

$("btnRefreshDirty").addEventListener("click", refreshStatus);
$("btnRefreshEnv").addEventListener("click", refreshStatus);

// External helper links
const openUrl = (url) => invoke && invoke("open_url", { url }).catch((e) => showToast(String(e), true));
$("linkCreateToken").addEventListener("click", (e) => {
  e.preventDefault();
  openUrl("https://github.com/settings/personal-access-tokens/new");
});
$("btnOpenTokenPage").addEventListener("click", () =>
  openUrl("https://github.com/settings/personal-access-tokens/new")
);
$("btnOpenTemplate").addEventListener("click", () =>
  openUrl("https://github.com/Qiuses/orchestrator-template")
);

refreshStatus();
