# OrchRoam — 随身个人 Agent 跨平台客户端（macOS + Windows）

> **这套系统是什么？**
> **OrchRoam** 是一套让你的 AI Agent **脱离单台电脑束缚、自带长期记忆并持续进化**的开源桌面软件（不到 5 MB，**零 Python、零 Node、零 Git 依赖**，纯裸机办公电脑也能跑）。
>
> 只要把你的私有记忆库存在 GitHub，无论换新电脑还是借用他人电脑，打开 OrchRoam 即可在几十秒内把你的**个人画像、历史习惯、多子模型调度能力**安全挂载到 **WorkBuddy / Antigravity / ChatGPT（工作模式 Codex）/ Claude Desktop**；登出前检查并推送变更，按需清理本机工作副本与宿主配置。

---

## 核心特性

1. **多账号同时挂载 + 便携自定义口令**：App 内通过 GitHub 一键登录自动连接全部个人仓库，也支持已登录状态下随时追加第二个 GitHub 账号或他人私有库（独立凭据池、互不串号）。默认口令为 `orch-<用户名>-<仓库名>`，支持自定义 `orch-` 后缀并存入仓库 `capsule.json` 随云端漫游，遇本机重名自动弹出双边改名解决。
2. **主控软件状态中心（零强杀、按需生效）**：仓库登录与主控重启彻底解耦，绝不批量强杀正在运行的桌面软件。在「工作台」按 WorkBuddy / Antigravity / ChatGPT（工作模式 / Codex）/ Claude Desktop 独立检测 MCP 与 Skill 状态，就地完成单点安全重启、一键补装 Skill，并按各宿主专属语法一键复制触发口令与访客隔离首句。
3. **编排底座下沉 + 一库一策可视化配置**：工程编排与多 Agent 调度底座内置于软件与 MCP，仓库仅保留轻量参数文件 `orchestration.json`。工作库可开「软件工程双脑 + 交叉审查 + 禁自动提交」，写作/研究库可设为「写作/研究模式」，修改即落盘、登出时检查并同步。
4. **多子引擎 + AES-256-GCM 加密 API 保险箱**：自动识别本机 `agy` / `codex` / `claude` / `opencode`（防递归自屏蔽），并内置二次加密 API 子模型库（OpenRouter / DeepSeek / OpenAI / Gemini / Ollama），密文随私有库漫游。
5. **免 Git 同步与按需清理**：所有 GitHub 凭据仅存当前进程内存；无 `git` 环境下自动切换纯 Rust REST API 同步；支持单库卸载、单账号登出与全部登出（含三档本地对话清理与关窗防忘拦截）。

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

### 第 4 步：检查同步结果并登出
点击右上角 **「登出」**，按需勾选：
- 是否将所有已挂载仓库本次新学到的记忆推回云端；
- 是否保留工作副本、MCP 与 Skill（借用电脑时请勿勾选）；
- 本地 Orchestrator 对话记录选择（保留 / 清除此次 / 清除全部本账号对话）。

---

## 如何判断数据已同步

- 会话归档先写入本机工作副本，原件保留。精简模式有损，默认关闭。请在登出时推送，并在 GitHub 核对目标仓库。
- Git 推送失败后，本地提交仍在。网络恢复后可重试。遇到远端分歧，应用会在独立索引中合并不同文件的修改，以及两端独立追加的习惯事件和配套日志，并重试一次。双方修改了同一习惯、手工改写了生成的清单，或配置、保险箱等文件存在冲突时，请先复制完整工作目录（包括隐藏的 Git 数据），再手动处理。不要直接放弃变更。
- Git 和免 Git 模式均按记录 ID 比较流程和决策。两端编辑不同记录可以合并。同一记录被双方改成不同内容、一方删除而另一方编辑，或缺少稳定 ID 时，会停止自动合并。
- 免 Git 模式尚不自动合并并发修改的习惯事件。它会逐文件推送并回读，失败时前面的文件可能已经上传。单文件上限为 1,000,000 字节，远端删除暂不自动执行。旧版工作副本缺少基线时请先备份。
- 登出默认保留宿主对话。借用电脑时请检查清理结果和宿主账户，尤其是宿主自己的云端记录。

## 配套仓库与文档
- **启动器与桌面软件（本仓库）**：https://github.com/Qiuses/orch-roam
- **空白灵魂库公开模板**：https://github.com/Qiuses/orchestrator-template
- **隐私与联网说明**：[PRIVACY.md](PRIVACY.md)
