# OrchRoam — 随身个人 Agent 跨平台客户端（macOS + Windows）

> **这套系统是什么？**
> **OrchRoam** 是一套让你的 AI Agent **脱离单台电脑束缚、自带长期记忆并持续进化**的开源桌面软件（不到 5 MB，**零 Python、零 Node、零 Git 依赖**，纯裸机办公电脑也能跑）。
>
> 只要把你的私有记忆库存在 GitHub，无论换新电脑还是借用他人电脑，打开 OrchRoam 即可在几十秒内把你的**个人画像、历史习惯、多子模型调度能力**安全挂载到 **WorkBuddy / Antigravity / ChatGPT（工作模式 Codex）/ Claude Desktop**；用完一键登出，自动将新学到的记忆无冲突推回云端，并彻底清除本地痕迹与对话记录。

---

## 核心特性

1. **GitHub 一键登录 + 多灵魂库自由隔离**：App 内直接通过 GitHub OAuth Device Flow 授权登录，自动扫描账号下全部 Orchestrator 仓库，也可一键从公开模板新建场景私有库（如工作、写作、研究）。只注册 1 个 `my-orchestrator` MCP，同时生成 `/my-orch`（默认库）与 `/orch-<场景名>` 专属 Skill，并支持在面板里**免重启热切换默认库**。
2. **4 大桌面主控实时共享同一个大脑**：同时勾选挂载 WorkBuddy、Antigravity、ChatGPT（工作模式 / Codex）、Claude Desktop，任意一个软件里新教的习惯会在毫秒级通过版本号增量实时同步给其他主控。
3. **多子 Harness + 加密 API 子模型控制中心**：自动识别本机 `agy` / `codex` / `claude` / `opencode` / `gemini`（防递归自屏蔽），并内置 AES-256-GCM 二次加密 API 保险箱（OpenRouter / DeepSeek / OpenAI / Gemini / Ollama），密文随私有库漫游。
4. **绝对隐私与零残留退场**：GitHub Token 仅暂存于进程内存（绝不落盘、不进钥匙串），登出自动遍历所有已挂载仓库执行语义无冲突推送，并支持「是否保留 MCP/Skill」与「三档本地水印对话清理」，关闭窗口时自动防忘登出拦截。
5. **纯裸机免 Git 兜底**：本机没装 `git` 时自动无缝切换为纯 Rust GitHub REST API 直连拉取与无冲突推送。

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

### 第 2 步：一键登录 GitHub 并自动挂载灵魂库（推荐，30 秒搞定）
1. 打开 OrchRoam，在主界面直接点击 **「使用 GitHub 一键登录」**。
2. 界面会弹出一个 8 位授权码并自动打开 GitHub 授权页；粘贴授权码并点 **Authorize**，App 会自动识别登录成功并扫描你账号下的全部 Orchestrator 私有仓库。
3. **如果你还没有任何灵魂库**：直接在 App 内输入名称（如 `Orchestrator` 或 `orch-writing`），点击 **「从模板一键新建私有库」** 即可自动基于公开模板 [Qiuses/orchestrator-template](https://github.com/Qiuses/orchestrator-template) 创建。
4. 勾选要挂载的一个或多个灵魂库（可同时挂载多个场景），勾选要挂载的桌面软件，点击 **「一键挂载所选仓库」**。
   > 如需极简单库权限，也可展开下方的 **「高级：手动填写单个仓库与 Fine-Grained Token」**（Token 仅需单库 `Contents: Read and write` 权限）。

### 第 3 步：在任意已挂载软件里触发使用（支持多库专属 Skill）
- **WorkBuddy / Antigravity**：
  - 输入 **`/my-orch`** 触发当前默认灵魂库；
  - 若挂载了多个场景库，输入 **`/orch-<slug>`**（例如 `/orch-writing`，在已登录面板可一键复制）即可精准唤醒对应场景库，记忆互不污染。
- **ChatGPT（工作模式 / Codex）**：新对话输入 **`$my-orch`** 或 **`$orch-<slug>`**。
- **Claude Desktop**：点击输入框左下角 `+` 号，选择原生 MCP Prompt **`my-orch`** 或 **`orch-<slug>`**。
- **免重启热切换默认库**：在 OrchRoam 已登录面板的「已挂载的灵魂库」卡片里，点任意仓库旁的 **「设为默认」**，下一次 `/my-orch` 对话即刻生效，无需重启桌面软件。
- 日常想让它记住新习惯，直接说「记住一个习惯：……」；如果 AI 记错了，在 OrchRoam 已登录面板的「记忆清单」里点一下 **「撤销」** 即可。

### 第 4 步：用完安全登出（零残留）
点击右上角 **「登出」**，按需勾选：
- 是否将所有已挂载仓库本次新学到的记忆统一无冲突推回云端；
- 是否保留专用 MCP 与全部 Skill（他人电脑保持不勾选即可零残留）；
- 本地 Orchestrator 对话记录选择（保留 / 清除此次 / 清除全部本账号对话）。

---

## 配套仓库
- **启动器与桌面软件（本仓库）**：https://github.com/Qiuses/orch-roam
- **空白灵魂库公开模板**：https://github.com/Qiuses/orchestrator-template
