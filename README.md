# OrchRoam — 随身个人 Agent 跨平台客户端（macOS + Windows）

> **这套系统是什么？**
> **OrchRoam** 是一套让你的 AI Agent **脱离单台电脑束缚、自带长期记忆并持续进化**的开源桌面软件（不到 5 MB，**零 Python、零 Node、零 Git 依赖**，纯裸机办公电脑也能跑）。
>
> 只要把你的私有记忆库存在 GitHub，无论换新电脑还是借用他人电脑，打开 OrchRoam 即可在几十秒内把你的**个人画像、历史习惯、多子模型调度能力**安全挂载到 **WorkBuddy / Antigravity / ChatGPT（工作模式 Codex）/ Claude Desktop**；用完一键登出，自动将新学到的记忆无冲突推回云端，并彻底清除本地痕迹与对话记录。

---

## 核心特性

1. **4 大桌面主控实时共享同一个大脑**：同时勾选挂载 WorkBuddy、Antigravity、ChatGPT（工作模式 / Codex）、Claude Desktop，任意一个软件里新教的习惯会在毫秒级通过版本号增量实时同步给其他主控。
2. **多子 Harness 控制中心（防递归）**：自动识别本机 `agy` / `codex` / `claude` / `opencode` / `gemini`，支持未安装一键跳官网、未登录一键拉起终端登录、已登录实时开关启停与切号，并自动屏蔽当前宿主自身以杜绝递归套娃。
3. **绝对隐私与零残留退场**：GitHub Token 仅暂存于进程内存（绝不落盘、不进钥匙串），登出支持「是否推回云端记忆」「是否保留 MCP/Skill」与「三档本地水印对话清理」，关闭窗口时自动防忘登出拦截。
4. **纯裸机免 Git 兜底**：本机没装 `git` 时自动无缝切换为纯 Rust GitHub REST API 直连拉取与无冲突推送。

---

## 小白 3 分钟完整上手教程

### 第 1 步：下载并打开 OrchRoam
前往 [**GitHub Releases 最新版**](https://github.com/Qiuses/orch-roam/releases/latest) 下载对应安装包：
- **macOS (Apple Silicon M1–M4)**：`OrchRoam_*_aarch64.dmg`
- **macOS (Intel)**：`OrchRoam_*_x64.dmg`
- **Windows (64-bit)**：`OrchRoam_*_x64-setup.exe`（或 `.msi`）

> **开源未签名软件首次打开说明（安全提示绕过）**：
> 本项目为免费开源软件，未购买付费商业签名证书，首次打开系统会弹出常规安全提示：
> - **macOS**：将 `OrchRoam.app` 拖入「应用程序」后，若提示“已损坏”或“无法验证开发者”，在终端运行一行 `xattr -cr /Applications/OrchRoam.app` 即可正常打开（或右键点击 App → 打开）。
> - **Windows**：弹出 SmartScreen 蓝色提示框时，点 **「更多信息」→「仍要运行」** 即可。

### 第 2 步：准备你的私有灵魂库与最小权限 Token（仅首次）
打开 OrchRoam 后会进入内置 **首次引导向导**（含所有网址一键跳转与一键复制）：
1. 打开公开空白模板 [**Qiuses/orchestrator-template**](https://github.com/Qiuses/orchestrator-template) → 点右上角绿色按钮 **Use this template** → 建一个叫 `Orchestrator` 的 **Private（私有）** 仓库。
2. 打开 [**GitHub Fine-Grained Token 创建页**](https://github.com/settings/personal-access-tokens/new)：
   - **Repository access** 选 *Only select repositories* → 只勾选你的私有 `Orchestrator`；
   - **Repository permissions → Contents** 选 *Read and write*（其余全部保持 No access）；
   - 生成后将 `github_pat_...` 存在手机密码管理器里（**切勿把密钥发进任何 AI 对话框**）。

### 第 3 步：一键登录与自动引导
1. 在 OrchRoam 填写你的私有仓库地址（可点旁边的「检测仓库」核验）与专属密钥（默认密文，可切换明文），勾选你要挂载的桌面软件，点 **「一键登录」**。
2. 软件会自动拉取记忆库、安装唯一聚合 MCP（`my-orchestrator`）与专用 Skill（`/my-orch`）、重启桌面软件，并在勾选 WorkBuddy 时自动监测信任状态、完成后自动跳进「已登录」面板。

### 第 4 步：在任意已挂载软件里触发使用
- **WorkBuddy / Antigravity**：新对话直接输入 **`/my-orch`**（或在 OrchRoam 点一键复制）即可确认已激活你的专属系统。
- **ChatGPT（工作模式 / Codex）**：新对话输入 **`$my-orch`**。
- **Claude Desktop**：点击输入框左下角 `+` 号，选择原生 MCP Prompt **`my-orch`**。
- 日常想让它记住新习惯，直接说「记住一个习惯：……」；如果 AI 记错了，在 OrchRoam 已登录面板的「记忆清单」里点一下 **「撤销」** 即可。

### 第 5 步：用完安全登出（零残留）
点击右上角 **「登出」**，按需勾选：
- 是否将本次新学到的记忆无冲突推回云端；
- 是否保留专用 MCP 与 Skill（他人电脑保持不勾选即可零残留）；
- 本地 Orchestrator 对话记录选择（保留 / 清除此次 / 清除全部本账号对话）。

---

## 配套仓库
- **启动器与桌面软件（本仓库）**：https://github.com/Qiuses/orch-roam
- **空白灵魂库公开模板**：https://github.com/Qiuses/orchestrator-template
