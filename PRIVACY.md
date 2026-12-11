# OrchRoam 隐私与联网说明（Privacy & Network Policy）

OrchRoam 是一款**纯开源、本地优先、零遥测**的跨平台桌面软件。本文件透明说明软件如何处理你的凭据、记忆与网络连接。

## 1. 零遥测、零中转服务器
- OrchRoam **没有任何官方后台服务器、数据收集器或统计上报**。
- 所有网络请求仅直连以下两个目标：
  1. **GitHub 官方接口**（`github.com` / `api.github.com`）：仅用于 OAuth Device Flow 授权、拉取你自己的私有仓库以及无冲突推送记忆/扩展/压缩会话。
  2. **你主动配置的 API 端点**（如 DeepSeek / OpenAI / Anthropic / OpenRouter / 本地 Ollama 等）：仅在你主动测试或调用 API 子模型时直连对应服务商。

## 2. 凭据安全原则
- **GitHub 授权 Token**：仅保存在当前运行进程的**内存**中，绝不写入磁盘、绝不写入系统钥匙串（Keychain / Credential Manager），登出或关闭进程立即销毁。
- **API 子模型密钥（API Vault）**：使用 **PBKDF2-HMAC-SHA256（100,000 次迭代）+ AES-256-GCM 认证加密**，GitHub 私有库中仅保存密文 `memory/api_vault.enc`；主控大模型永远无法读取你的明文 API Key。

## 3. 他人电脑零残留承诺
- 所有拉取的私有仓库均存放在系统临时目录（Unix 权限 `0700`）。
- 执行「安全登出」（且不勾选保留配置）时，OrchRoam 自动：
  - 将有变更的记忆、编排策略、扩展清单与压缩会话无冲突推回对应账号的云端仓库；
  - 卸载所有注入到各桌面主控的 MCP 配置、内置口令 Skill 与云端扩展 Skill/MCP；
  - 按所选档位精准清理本次或本账号的本地 Orchestrator 对话记录（绝不误删原机主普通对话）；
  - 彻底擦除临时内存口令与临时仓库目录。

## 4. 扩展静态安全体检
- 在「扩展中心」导入或保存 Skill 与 MCP 时，OrchRoam 会在本地执行静态规则扫描，主动标出含 `curl | sh`、读取 `~/.ssh` / 钥匙串或高危删除命令的条目，把风险摆在明处。
