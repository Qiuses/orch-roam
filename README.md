# OrchRoam — 随身个人 Agent 跨平台客户端（macOS + Windows）

> **一句话说明**：下载并双击打开 **OrchRoam**（不到 5 MB），零终端、零 Python 依赖，内置小白图文教程与 5 步可视化引导，让你在任意一台 Mac 或 Windows 电脑上无痕漫游自己的私有个人 Agent，用完一键退场零残留。
>
> 配套公开空白模板：[Qiuses/orchestrator-template](https://github.com/Qiuses/orchestrator-template)

---

## 方式一：下载桌面 App（推荐，纯小白 0 门槛）

前往 [**Releases 页面**](https://github.com/Qiuses/orch-roam/releases/latest) 下载对应安装包（或直接让电脑上的 AI 帮你从该页面下载打开）：

- **macOS (Apple Silicon M1–M4)**：`OrchRoam_*_aarch64.dmg`
- **macOS (Intel)**：`OrchRoam_*_x64.dmg`
- **Windows (64-bit)**：`OrchRoam_*_x64-setup.exe`

### 打开 App 后的极简流程
1. **自动识别状态**：未挂载显示进场页，已挂载自动跳到运行中 / 第 5 步退场页。
2. **第 1 步（无痕拉取）**：输入你的私有仓库地址和隐藏 Token（仅存内存，绝不落盘、不进钥匙串），点「一键拉取并无痕挂载」。
3. **第 2–4 步（一键按钮）**：点「一键重启 WorkBuddy」→ 在工具管控打开 `my-orchestrator` → 点「复制访客隔离首句」去新对话 `⌘V`/`Ctrl+V` 粘贴。
4. **第 5 步（安全退场）**：用完勾选是否把新学到的记忆推回云端，点「一键安全退场并销毁本地残留」，对方电脑恢复原状。

> 软件内自带 **「小白教程」** 标签页，含一键直达模板复制页与 GitHub Fine-Grained Token 创建页。

---

## 方式二：保留的轻量终端 1 行命令（macOS / Linux 备用）

```bash
curl -fsSL https://raw.githubusercontent.com/Qiuses/orch-roam/main/roam.sh -o /tmp/roam.sh && bash /tmp/roam.sh
```
