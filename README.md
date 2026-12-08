# orch-roam（个人 Agent 无痕漫游启动器）

> 本仓库仅包含**零隐私、零账号信息的通用启动器脚本**（`roam.sh` + `roam.py`），用于在任意电脑上临时、隔离、无痕地挂载你自己的私有 Orchestrator 仓库。
>
> 想创建你自己的个人 Orchestrator？请使用配套公开模板：[Qiuses/orchestrator-template](https://github.com/Qiuses/orchestrator-template)

---

## 在任意电脑上 1 行启动（没装 Python 也能跑）

在终端运行（或者让对方电脑的 AI 帮你下载并在终端打开）：

```bash
curl -fsSL https://raw.githubusercontent.com/Qiuses/orch-roam/main/roam.sh -o /tmp/roam.sh && bash /tmp/roam.sh
```

> **安全提醒**：请**只在终端里**由你本人隐藏输入 GitHub Fine-Grained Token（不回显、不进历史、不进钥匙串），**切勿把 Token 发在任何 AI 聊天框里**。

---

## 自动识别 5 步流

- **尚未挂载 → 自动进入进场流程（第 1–4 步）**：
  1. 隐藏输入你的私有仓库地址与专属 Token，通过一次性内存凭据拉取到 `0700` 权限临时目录，并仅在 `~/.workbuddy/mcp.json` 追加 `my-orchestrator`（不动对方任何原有配置）；
  2. 自动重启 WorkBuddy；
  3. 引导你在「工具管控」中开启 `my-orchestrator`，并在新对话按 `⌘V` 粘贴隔离首句（已自动复制到剪贴板）；
  4. 自动在 WorkBuddy 中打开你的 Orchestrator 文件夹。
- **已挂载（或在原窗口输入 `exit`）→ 直接跳第 5 步安全退场**：
  - 检测本次新学到的记忆，询问是否推回你的云端私有仓库；
  - 精准摘除 `my-orchestrator`，彻底删除 `/tmp` 临时目录与便携缓存——**对方电脑零残留**。
