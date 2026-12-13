# Changelog

## v5.2.3 (2026-12-13)

- 在「仓库与账号」新增「挂载已有项目」。使用当前授权即可搜索并挂载 GitHub 上已有的项目，无需退出登录。保留核心身份，挂载后刷新项目列表并为已连接的主控同步口令。
- 登录和添加账号时可点「显示全部仓库」，查找自定义名称的项目。原有选择保留，新显示的仓库需手动勾选。
- 修复应用内新建仓库的账号标识与用户名写反的问题。增加重复挂载、项目角色与账号检查。

## v5.2.2 (2026-12-12)

- 新建私有库前检查空名称和同名仓库。保留原有勾选，GitHub 返回重名时可直接修改或刷新。
- 修复 Antigravity 提示词与参数顺序，兼容旧快捷指令。macOS 优先使用同一 Codex 安装内匹配的原生程序。
- 看板展示跨宿主同步调用和后台任务，区分成功、失败、取消与连接中断。按调用路径统计成功耗时和未知用量，避免 API 调用重复计数。
- Codex 只读委派可显式选用轻量模式。默认保留原推理强度，未启用常驻服务。
- 多个并行写任务自动隔离。隔离失败停止派发相应步骤，保留已提交的任务编号。清理前检查暂存、未跟踪文件和独立提交。

安装后重启已连接的主控，更新 MCP 与快捷指令。在卸载或登出前请先取回隔离目录中的工作成果。取消请求无法保证第三方服务已停止。详见 [使用与验证说明](docs/delegation.md)。

## v5.2.1 (2026-12-12)

- 会话归档默认完整复制，保留原件。精简模式明确标注有损。
- Git 和免 Git 模式支持合并独立新增的习惯及不同 ID 的决策和流程。无法确定的冲突保留工作副本。
- 免 Git 模式一次提交习惯事件、清单和日志。异常中断后可核对远端记录继续恢复。
- 登出时按账号授权，默认保留对话。新增恢复入口、失败详情和明确的放弃确认。
- 修复 Windows 临时索引锁错误和失效仓库选择可能写入默认库的问题。

升级前请先同步并备份旧工作副本。免 Git 模式单文件上限为 1,000,000 字节，不自动删除远端文件。安装包未提供开发者证书签名或 Apple 公证，请核对 SHA256SUMS.txt。

## v5.2.0 (2026-12-11)
- **软件内直达新建仓库 + 5 套实战模板全链路闭环**：
  - 在「身份与项目工作区」页直接提供 **`+ 新建核心身份`** 与 **`+ 新建项目`** 入口，支持选定已登录 GitHub 账号、填仓库名与 `/orch-` 口令，并可视化点选 **5 套实战模板**（核心身份库 / 工程开发 / 内容创作 / 研究学习 / 通用项目），一键创建私有库、按模板初始化全套文件并自动挂载；
  - 公开模板库 `Qiuses/orchestrator-template` 同步升级为最新 v5.2 核心库模板结构。
- **融合 OpenViking + MemoraX + Harness2 的长期记忆与自进化引擎**：
  - **L0 / L1 / L2 渐进加载与白盒目录树**：新增 `orch_memory_tree`（目录树 + L0 一句话摘要 + `.orch-index.json`）与 `orch_memory_read(level="L0"|"L1"|"L2")`，召回轨迹自动记入 `traces.jsonl`；
  - **过程记忆 + 被否决方案一等公民 + 本地 1ms 混合召回**：新增 `memory/procedures.jsonl`（触发场景 / 步骤 / 验证）与 `orch_memory_add_procedure`；`orch_memory_log_decision` 支持 `rejected` 数组防 AI 重提已否决方案；新增 `orch_memory_recall(intent)` 1ms 精准召回 Top-K；
  - **自进化反思闭环**：会话历史每条记录新增「提炼」按钮，调用保险箱 API 模型自动蒸馏出「通用 → 核心库 / 领域 → 项目库」进化建议，进入「记忆与进化中心」待审队列，一键采纳落盘并写入 `memory/evolution_log.jsonl`；
  - **全白盒 5 标签「记忆与进化中心」**：`个人习惯 | 过程记忆 | 决策与否决 | 项目踩坑录 | 进化建议`，全面支持查改删与归档。
- **工作台「一键体检（Doctor）」与 4 项细节修复**：
  - 新增 3 秒一键体检（扫描主控 MCP、Skill YAML 合法性、WorkBuddy 审批、未同步脏文件与待审进化建议）并支持一键修复；
  - 修复会话页第一个项目分组收不起来、修复「按时间 / 按项目」按钮竖排换行、修复 `.db` 二进制会话预览/同步报错、修复扩展中心搜索框打中文 IME 被打断、补全零 Git 模式脏文件白名单并对齐工作台快捷指令格。

## v5.1.0 (2026-12-11)
- **1:1 复刻 CC Switch 会话历史中心（真实标题 + 可折叠项目层级）**：
  - 后端内置 `rusqlite`（零外部依赖）直接只读解析 Antigravity 原生索引库（`conversation_summaries.db`）、WorkBuddy 原生索引库（`workbuddy.db`）与 Codex `session_meta.cwd`，精准还原每条会话的真实标题、工作区路径（如 `~/Myself`）与相对时间（`5 小时前`、`3 天前`、`12月3日`）；
  - 前端 1:1 复刻 CC Switch 布局：顶部 `[宿主 数量 ▾] + 搜索框 + [按时间 | 按项目]`，默认「按项目」呈现灰底可折叠项目分组条与白底扁平列表，完整保留 Gzip 压缩/智能瘦身同步云端与一键还原到本地能力。
- **1:1 复刻 CC Switch 扩展中心 4 大模块（Skills / MCP / 插件 / 提示词）**：
  - **Skills & MCP**：合并展示云端漫游与本机全部条目，表头使用彩色宿主图标 + 实时数量计数、CC Switch 标志性橙色圆角勾选框矩阵（支持云端与本机条目跨宿主直切）、未纳入云端的本机 Skill 顶部提醒横幅 + 一键全部收入云端；
  - **插件**：`已安装 · N` / `云端漫游清单 · M` 下划线标签 + 宿主筛选 + 橙色 Toggle 开关 + 一键恢复安装；
  - **提示词**：按「云端随仓库漫游」或各宿主原生文件（`AGENTS.md` / `USER.md` / `CLAUDE.md`）切换编辑与一键收入云端。
- **核心身份库（人）与项目工作区（事）彻底分离 + 4 套实战模板**：
  - `capsule.json` 显式区分 `role: "core" | "workspace"` 与 4 套实战模板（工程开发 / 内容创作 / 研究学习 / 通用项目），支持同账号创建多个核心身份库、多账号自由混搭；
  - 「身份与项目工作区」重构为**顶部下拉单选 1 个生效核心身份 + 底部网格多选打勾启用项目工作区**（一处勾选同时控制 `/orch-all` 与主控口令），并内置可视化文档编辑器直接编辑 `PROFILE.md`、`PROJECT.md`、`ROADMAP.md`、`STYLE_GUIDE.md`、`memory/pitfalls.md`；
  - `orch_bootstrap_context` 进入项目工作区时自动拼装「继承的核心身份画像 + 本项目完整业务档案」。

## v5.0.1 (2026-12-11)
- **修复 Antigravity 加载全部 OrchRoam Skill 报 YAML 解析错误**：`SKILL.md` 的 YAML frontmatter `description` 字段统一使用双引号安全转义（修复原未加引号的 `[OrchRoam]` 被 YAML 解析为数组导致 `failed to parse frontmatter: yaml: line 1: did not find expected key` 的问题）。
- **修复 WorkBuddy 已信任 MCP 但仍显示「需信任 MCP 服务」且右下角 Toast 循环弹窗**：统一 `hosts.rs`、`roam_ops.rs` 与前端轮询对 `~/.workbuddy/mcp-approvals.json` 的判定逻辑，正确识别 WorkBuddy 真实的毫秒时间戳审批格式；同时为前端轮询增加去重防抖保护，并修复引导步骤列表中的双序号显示瑕疵。

## v5.0.0 (2026-12-11)
- **三态统一身份与工作区模型（彻底替代旧 `/my-orch`）**：软件内选定 1 个「核心身份库」，其余场景仓库可独立开关是否加入 `/orch-all`（同账号默认开、他人账号默认关）；统一为 `/orch-core`（仅核心身份）、`/orch-all`（核心身份 + 全部已开启场景轻量目录索引 + 跨库只读检索）与 `/orch-<场景名>`（核心身份 + 单场景聚焦与定向写入）；「记忆中心」支持「全部已挂载仓库」跨库检索。
- **跨宿主异步编排底座 + Cospan 快捷指令格 + Swarm 协作看板**：
  - MCP 新增异步后台派发与团队流水线工具（`orch_job_spawn` / `orch_job_status` / `orch_job_list` / `orch_job_cancel` / `orch_flow_run`），新增 `workbuddy` CLI 子引擎支持；
  - 工作台顶部新增极简双列「点击即复制」指令格（覆盖三态口令 + 本机已就绪点对点子引擎 `/orch-agy` `/orch-codex` `/orch-claude` `/orch-opencode` `/orch-workbuddy` + `/orch-flow`）；
  - 新增「委派任务与协作看板」：Swarm 风格「目标 + 分组进度总览」、跨引擎共享协作留言板、3 分钟超时卡死预警 + 一键换模型续跑、并行写代码自动 `git worktree` 隔离，以及每次调用的耗时与估算 Token 追踪。
- **CC Switch 风格「统一供应商市场与极简接入」**：新增搜索 + 分类两栏供应商目录（内置 20+ 国内外主流厂商预设：DeepSeek / Kimi / 智谱 GLM / 阿里百炼千问 / 火山引擎 / 腾讯云 / MiniMax / OpenAI / Anthropic / Gemini / xAI / Mistral / OpenRouter / SiliconFlow / Groq / Together / Ollama / LM Studio），支持「只填 API Key 自动填充」「直链获取 API Key」「测速（ms）」「一键拉取 `/models` 模型列表」以及 OpenAI / Anthropic 双协议兼容。
- **CC Switch 风格「扩展中心」（云端按仓库 / 本机双层隔离）**：4 合 1 管理 Skills / MCP / 提示词 / 插件，支持多主控矩阵勾选分发、本机一键收入云端仓库与本地静态安全扫描标注（`已体检` / `敏感命令提示`）；4 类扩展全部随 GitHub 仓库漫游，登出他人电脑自动撤除云端注入项，保持零残留。
- **双向 Gzip 压缩「会话历史中心」**：聚合扫描 WorkBuddy / Antigravity / Codex 本地会话，支持搜索、仅看 Orchestrator、`按时间 | 按项目` 分组、全选多选批量同步到云端（保留本地或同步并删本地）、以及从云端下载无损还原到本地 Harness；内置 **默认 Gzip 无损压缩 + 可选智能瘦身（剥离 >32KB 内联图片与超长工具日志）**。
- **旗舰级桌面体验打磨与开源信任文档**：内置 `中 / EN` 一键双语切换、原生快捷键（`Esc` 关弹窗、`Cmd/Ctrl + 1~8` 切画布）、内置 3 套可随仓库漫游的 Workflow 预设模板，并新增独立《[隐私与联网说明](PRIVACY.md)》。

## v4.0.0 (2026-12-10)
- **旗舰级双栏桌面工作台 UI 重构**：升级为原生左侧边栏 + 右侧 5 大聚焦画布（工作台 / 仓库与账号 / 编排策略 / 模型与引擎 / 记忆中心），全面引入线性 SVG 图标、四态圆点语义、苹果风 Toggle、毛玻璃弹窗与原地复制微反馈；未登录态改为零阻断居中聚焦登录页。
- **主控状态中心与仓库登录解耦（防打断、防卡死）**：彻底取消登录时强制全屏向导与批量强杀重启软件；改为挂载后直接进入「工作台」，按每个启用的主控软件（WorkBuddy / Antigravity / ChatGPT 工作模式 / Claude Desktop）独立检测运行状态、MCP 启用状态与 Skill 同步状态，就地提供专属引导、单点安全重启、一键补装缺失 Skill，以及按宿主专属语法（`/`、`$`、Claude Prompt）一键复制全部仓库口令与访客隔离首句。
- **多账号同时挂载 + 便携自定义 Skill + 重名双边冲突解决**：内存升级为多账号凭据池，支持已登录状态下通过 GitHub 一键授权（含无痕切号链接复制）或手动单库 Token 随时追加其他账号/他人仓库，支持单库卸载与单账号登出；专属 Skill 默认 `orch-<用户名>-<仓库名>`，支持行内自定义 `orch-` 后缀并写入仓库 `capsule.json` 随云端漫游；新增仓库若检测到本机重名，自动弹出双边改名弹窗让用户修改其中一个或两个的名称。
- **编排底座下沉至软件与 MCP，仓库仅存结构化参数**：多 Agent 调度与工程编排底座内置于 OrchRoam 与 MCP；在「编排策略」面板可按每个仓库独立切换场景预设（通用 / 工程双脑 / 写作 / 研究）、协作模式、分工模型偏好与护栏开关，参数自动写入仓库 `orchestration.json` 并在卸载/登出时同步云端；公开模板 `Qiuses/orchestrator-template` 同步精简为领域中立的空白胶囊模板。
- **清理失效子 Harness**：从默认内置列表移除已对个人停服的 `gemini-cli`（企业用户仍可通过 `harnesses.json` 自定义接入）。

## v3.0.1 (2026-12-09)
- **修复 GitHub 一键授权卡在「等待授权中...」**：遵循 RFC 8628 Device Flow 规范，将固定 5 秒 `setInterval` 改为带 `+1s` 防限频缓冲的动态递归 `setTimeout`，并在收到 GitHub `slow_down` 时自动按服务端返回的 `interval` 退避，彻底解决授权完成后收不到 Token 的问题。
- **新增「我已授权，立即检测」按钮**与 15 秒 HTTP 超时保护，单次网络波动不再中断轮询。

## v3.0.0 (2026-12-09)
- **GitHub 一键授权登录（OAuth Device Flow）**：彻底告别繁琐的手动生成 Fine-Grained Token！在 App 内点击「使用 GitHub 一键登录」，复制 8 位授权码并在浏览器点击 Authorize 即可自动完成安全登录（传统手动 Token 方式保留在折叠区「高级 / 手动 Token 登录」中）。
- **自动扫描全部灵魂库 + 一键从模板新建私有库**：登录 GitHub 后自动扫描你账号下所有 Orchestrator 仓库（自动识别含 `PROFILE.md` / `memory/habits.md` 或命名匹配 `orch` / `orchestrator` 的仓库），支持多选一键挂载，并可在 App 内直接一键基于 `Qiuses/orchestrator-template` 创建新的场景私有库。
- **单 MCP 多灵魂库路由与专属 Skill**：无论挂载多少个个人仓库（例如工作、写作、开源），桌面端始终只注册 1 个 `my-orchestrator` MCP；同时自动为默认库生成 `/my-orch`、为每个扩展库生成专属 Skill（`/orch-<slug>`，如 `/orch-writing`）及 Claude Desktop 原生 MCP Prompt，让不同场景记忆完全物理隔离、互不污染。
- **免重启热切换默认灵魂库 + 统一无冲突推送**：在已登录面板「已挂载的灵魂库」卡片中一键「设为默认」即时生效，无需重启任何主控软件；登出时自动遍历所有已挂载仓库并分别执行语义无冲突推送。

## v2.4.0 (2026-12-09)
- **阶段 4：API 子模型二次加密保险箱**：新增 `api_vault.rs`（PBKDF2-HMAC-SHA256 10 万次迭代 + AES-256-GCM 认证加密），GitHub 私有库仅保存密文 `memory/api_vault.enc`（不触发 Secret Scanning、无法直接读取明文 Key）。
- **API 模型管理界面**：已登录面板新增「API 子模型」卡片，支持一键解锁、OpenRouter / DeepSeek / OpenAI / Gemini / 本地 Ollama 预设、连通测试、启停开关与删除；登出时自动零覆写擦除临时口令并将密文同步回云端。
- **MCP 原生 API 调度**：`my-orchestrator` 新增 `orch_list_api_models`（绝不向主模型暴露明文 Key）与 `orch_call_api_model`（标准 OpenAI-Compatible 直调）。
- **发版说明自动化**：GitHub Actions 每次发版自动提取本文件对应版本的更新内容并展示在 Release 顶部。

## v2.3.0 (2026-12-09)
- **阶段 3：纯裸机免装 Git 兜底**：内置轻量 GitHub REST API 客户端（`github_api.rs`），在未安装 Python、Node 甚至 Git 的办公电脑上依然可完成检测、拉取与无冲突推送。
- **防忘登出关窗拦截**：已登录状态下点击关闭窗口时自动弹窗提醒，避免在他人电脑遗留配置。
- **跨平台体验与文档**：补充 `.gitattributes` 解决 Windows CRLF 误报，完善 GitHub 首页与 Release 小白上手指南及未签名软件绕过说明。

## v2.2.1 (2026-12-09)
- **根治 Antigravity MCP 递归炸弹与第 3 步卡死**：登录态探测全面改为 `< 10ms` 零子进程文件检测，加入 `ORCH_ROAM_NO_RECURSION=1` 硬防递归锁、轻量 `check_mcp_approval` 与后台异步 `spawn_blocking` 命令。

## v2.2.0 (2026-12-09)
- **阶段 2：4 大桌面主控支持**：新增 `hosts.rs`，支持自由勾选挂载 **WorkBuddy / Antigravity / ChatGPT（工作模式 Codex）/ Claude Desktop**，自动适配 JSON/TOML 隔离块、Skill/MCP Prompt 触发与按宿主登出清理。

## v2.1.2 (2026-12-09)
- **修复 macOS `.app` 双击环境 `PATH` 缺失**：为所有子进程注入完整 `PATH`，解决 Node/Python 类 CLI（如 `codex`）在 Finder 启动时误报未登录的问题。

## v2.1.1 (2026-12-09)
- **子 Harness 控制中心**：补齐未安装官方下载跳转、已安装未登录一键终端登录、已登录实时启停开关与切换账号按钮。

## v2.1.0 (2026-12-09)
- **阶段 1：多子 Harness + 实时并发记忆底座**：新增 `harnesses.rs`（自动探测 `agy`/`codex`/`claude`/`opencode`/`gemini` 及防递归自屏蔽）与 `memory_store.rs`（`fs2` 跨进程锁 + `events.jsonl` 事件流 + 版本号搭车实时同步 + 语义无冲突推送 + 记忆一键撤销）。

## v2.0.0 (2026-12-09)
- **三段式产品交互升级**：首次打开引导（含风险确认后解锁 AI 建密钥提示词）→ 未登录与全屏分步登录向导（含仓库实时检测、明/密文切换、自动监听 MCP 信任）→ 已登录面板与三档本地对话清理登出弹窗。

## v1.0.0 (2026-12-09)
- **首个跨平台桌面客户端发布**：Tauri v2 单二进制双形态（GUI + 内置 `--mcp-stdio`），彻底摆脱 Python/Node 依赖，支持 macOS & Windows 自动构建。
