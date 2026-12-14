use crate::api_vault::ApiModelPublic;
use crate::harnesses::SubHarnessInfo;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const CAPSULE_META_FILE: &str = "capsule.json";
pub const ORCHESTRATION_FILE: &str = "orchestration.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapsuleMeta {
    /// Suffix after `orch-`, e.g. `qiuses-orchestrator` or `writing`.
    #[serde(default)]
    pub skill_alias: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub enabled_in_all: Option<bool>,
    /// "core" (Personal Identity) | "workspace" (Project Workspace)
    #[serde(default)]
    pub role: String,
    /// "core" | "engineering" | "content" | "research" | "blank"
    #[serde(default)]
    pub template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapsuleDocItem {
    pub rel_path: String,
    pub label: String,
    pub hint: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowStepSpec {
    pub role: String,
    pub target: String, // "codex" | "antigravity" | "claude" | "opencode" | "workbuddy" | "api:<id>" | "auto"
    #[serde(default = "default_true")]
    pub readonly: bool,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub instruction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub steps: Vec<WorkflowStepSpec>,
}

pub fn default_workflow_templates() -> Vec<WorkflowTemplate> {
    vec![
        WorkflowTemplate {
            id: "dual-brain-code".into(),
            name: "双脑编码 + 交叉审查".into(),
            description: "主力引擎在独立 worktree 实现代码，独立审查引擎只读核查 diff 与边界条件".into(),
            steps: vec![
                WorkflowStepSpec {
                    role: "builder".into(),
                    target: "codex".into(),
                    readonly: false,
                    group: "编码实现".into(),
                    instruction: "按方案完成代码实现并运行单元测试".into(),
                },
                WorkflowStepSpec {
                    role: "reviewer".into(),
                    target: "antigravity".into(),
                    readonly: true,
                    group: "交叉审查".into(),
                    instruction: "只读审阅全部改动，排查边界缺陷、安全与回归风险".into(),
                },
            ],
        },
        WorkflowTemplate {
            id: "deep-research".into(),
            name: "多模型深度研报".into(),
            description: "并行派发资料搜集与逻辑审校，汇总为带证据出处的结构化报告".into(),
            steps: vec![
                WorkflowStepSpec {
                    role: "researcher".into(),
                    target: "antigravity".into(),
                    readonly: true,
                    group: "资料与事实检索".into(),
                    instruction: "系统检索一手资料与官方文档，区分事实与推断".into(),
                },
                WorkflowStepSpec {
                    role: "critic".into(),
                    target: "claude".into(),
                    readonly: true,
                    group: "交叉质询与精炼".into(),
                    instruction: "质疑逻辑漏洞与遗漏视角，输出结论先行的精炼版本".into(),
                },
            ],
        },
        WorkflowTemplate {
            id: "security-audit".into(),
            name: "全仓安全体检".into(),
            description: "并行排查密钥泄露、越权漏洞、依赖风险与并发竞争条件".into(),
            steps: vec![
                WorkflowStepSpec {
                    role: "static-audit".into(),
                    target: "codex".into(),
                    readonly: true,
                    group: "代码与权限审计".into(),
                    instruction: "扫描硬编码凭据、注入风险、路径穿越与权限校验缺失".into(),
                },
                WorkflowStepSpec {
                    role: "arch-review".into(),
                    target: "claude".into(),
                    readonly: true,
                    group: "架构威胁建模".into(),
                    instruction: "从攻击面角度评估信任边界、数据落盘与并发安全".into(),
                },
            ],
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationConfig {
    /// "general" | "engineering" | "writing" | "research" | "custom"
    #[serde(default = "default_preset")]
    pub preset: String,
    /// "single" | "auto" | "strict_review"
    #[serde(default = "default_collab_mode")]
    pub collab_mode: String,
    /// "auto" | "<harness_id>" | "api:<model_id>" | "none"
    #[serde(default = "default_auto")]
    pub primary_builder: String,
    /// "auto" | "<harness_id>" | "api:<model_id>" | "none"
    #[serde(default = "default_auto")]
    pub reviewer: String,
    /// "auto" | "<harness_id>" | "api:<model_id>" | "none"
    #[serde(default = "default_auto")]
    pub researcher: String,
    #[serde(default = "default_true")]
    pub report_model_first: bool,
    #[serde(default)]
    pub require_verification: bool,
    #[serde(default = "default_rework")]
    pub max_rework_rounds: u8,
    #[serde(default = "default_true")]
    pub forbid_auto_commit: bool,
    #[serde(default = "default_style")]
    pub response_style: String,
    #[serde(default)]
    pub custom_rules: String,
    #[serde(default = "default_workflow_templates")]
    pub workflow_templates: Vec<WorkflowTemplate>,
}

fn default_preset() -> String {
    "general".to_string()
}
fn default_collab_mode() -> String {
    "auto".to_string()
}
fn default_auto() -> String {
    "auto".to_string()
}
fn default_true() -> bool {
    true
}
fn default_rework() -> u8 {
    2
}
fn default_style() -> String {
    "简洁直接的中文，结论先行，不铺垫不奉承；不确定直说，绝不编造事实。".to_string()
}

impl Default for OrchestrationConfig {
    fn default() -> Self {
        preset_config("general")
    }
}

pub fn preset_config(preset: &str) -> OrchestrationConfig {
    match preset {
        "engineering" => OrchestrationConfig {
            preset: "engineering".to_string(),
            collab_mode: "strict_review".to_string(),
            primary_builder: "auto".to_string(),
            reviewer: "auto".to_string(),
            researcher: "auto".to_string(),
            report_model_first: true,
            require_verification: true,
            max_rework_rounds: 2,
            forbid_auto_commit: true,
            response_style: default_style(),
            custom_rules: String::new(),
            workflow_templates: default_workflow_templates(),
        },
        "writing" => OrchestrationConfig {
            preset: "writing".to_string(),
            collab_mode: "auto".to_string(),
            primary_builder: "auto".to_string(),
            reviewer: "auto".to_string(),
            researcher: "auto".to_string(),
            report_model_first: false,
            require_verification: false,
            max_rework_rounds: 2,
            forbid_auto_commit: true,
            response_style: "文风清晰自然、逻辑严密，避免空洞套话与过度列表化。".to_string(),
            custom_rules: String::new(),
            workflow_templates: default_workflow_templates(),
        },
        "research" => OrchestrationConfig {
            preset: "research".to_string(),
            collab_mode: "auto".to_string(),
            primary_builder: "auto".to_string(),
            reviewer: "auto".to_string(),
            researcher: "auto".to_string(),
            report_model_first: true,
            require_verification: true,
            max_rework_rounds: 1,
            forbid_auto_commit: true,
            response_style: "事实核查优先，区分一手证据与推断，重要结论附出处。".to_string(),
            custom_rules: String::new(),
            workflow_templates: default_workflow_templates(),
        },
        _ => OrchestrationConfig {
            preset: "general".to_string(),
            collab_mode: "auto".to_string(),
            primary_builder: "auto".to_string(),
            reviewer: "auto".to_string(),
            researcher: "auto".to_string(),
            report_model_first: false,
            require_verification: false,
            max_rework_rounds: 2,
            forbid_auto_commit: true,
            response_style: default_style(),
            custom_rules: String::new(),
            workflow_templates: default_workflow_templates(),
        },
    }
}

/// Sanitize a custom skill suffix (the part after `orch-`).
/// Keeps lowercase ASCII letters, digits, and single dashes.
pub fn sanitize_alias(raw: &str) -> String {
    let lower = raw.trim().to_lowercase();
    let stripped = lower
        .trim_start_matches('/')
        .trim_start_matches('$')
        .strip_prefix("orch-")
        .unwrap_or(lower.trim_start_matches('/').trim_start_matches('$'));
    let mut out = String::new();
    let mut prev_dash = false;
    for c in stripped.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "main".to_string()
    } else {
        trimmed.chars().take(42).collect()
    }
}

/// Default skill alias from `owner/repo` -> `<owner>-<repo>` (so skill is `orch-<owner>-<repo>`).
pub fn default_alias_for(repo_full_name: &str) -> String {
    let cleaned = repo_full_name
        .trim()
        .trim_end_matches(".git")
        .replace('/', "-");
    sanitize_alias(&cleaned)
}

/// Pick a distinct command before creating the private repository. Never
/// silently replace a user-provided alias or an existing engine command.
pub fn new_capsule_meta(
    owner: &str, name: &str, role: &str, template: &str, requested: Option<&str>,
    used: &[&str],
) -> Result<CapsuleMeta, String> {
    crate::github_api::validate_new_name(name)?;
    if !matches!((role, template), ("core", "core") | ("workspace", "blank" | "engineering" | "content" | "research")) {
        return Err("请选择有效的仓库类型和模板".into());
    }
    let taken = |s: &str| used.contains(&s) || matches!(s,
        "core" | "all" | "flow" | "agy" | "codex" | "claude" | "workbuddy" | "opencode" | "api");
    let skill_alias = if let Some(custom) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        let alias = sanitize_alias(custom);
        if taken(&alias) {
            return Err(format!("口令 /orch-{alias} 已被占用。请换个口令或留空自动生成。"));
        }
        alias
    } else {
        let base = default_alias_for(&format!("{owner}/{name}"));
        let mut alias = base.clone();
        let mut n = 2;
        while taken(&alias) {
            let suffix = format!("-{n}");
            alias = format!("{}{suffix}", base[..base.len().min(42 - suffix.len())].trim_end_matches('-'));
            n += 1;
        }
        alias
    };
    Ok(CapsuleMeta {
        skill_alias, display_name: name.to_string(), enabled_in_all: None,
        role: role.to_string(), template: template.to_string(),
    })
}

pub fn full_skill_name(alias: &str) -> String {
    format!("orch-{}", sanitize_alias(alias))
}

pub fn read_capsule_meta(dir: &Path) -> Option<CapsuleMeta> {
    let p = dir.join(CAPSULE_META_FILE);
    let raw = fs::read_to_string(&p).ok()?;
    let mut meta = serde_json::from_str::<CapsuleMeta>(&raw).ok()?;
    if !meta.skill_alias.trim().is_empty() {
        meta.skill_alias = sanitize_alias(&meta.skill_alias);
    }
    Some(meta)
}

pub fn write_capsule_meta(dir: &Path, meta: &CapsuleMeta) -> Result<(), String> {
    let mut clean = meta.clone();
    clean.skill_alias = sanitize_alias(&clean.skill_alias);
    let body = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())? + "\n";
    fs::write(dir.join(CAPSULE_META_FILE), body)
        .map_err(|e| format!("写入 {} 失败: {}", CAPSULE_META_FILE, e))
}

/// Detect whether a capsule is a Core Identity ("core") or Project Workspace ("workspace"),
/// plus its template slug ("core" | "engineering" | "content" | "research" | "blank").
/// Backward-compatible with legacy repos that have no `role` in `capsule.json`.
pub fn detect_capsule_role(dir: &Path) -> (String, String) {
    if let Some(meta) = read_capsule_meta(dir) {
        if meta.role == "core" || meta.role == "workspace" {
            let tpl = if !meta.template.is_empty() {
                meta.template
            } else if meta.role == "core" {
                "core".to_string()
            } else {
                "blank".to_string()
            };
            return (meta.role, tpl);
        }
    }
    if dir.join("PROJECT.md").is_file() {
        let tpl = if dir.join("STYLE_GUIDE.md").is_file() {
            "content"
        } else if dir.join("SOURCES.md").is_file() {
            "research"
        } else if dir.join("memory").join("pitfalls.md").is_file() {
            "engineering"
        } else {
            "blank"
        };
        return ("workspace".to_string(), tpl.to_string());
    }
    ("core".to_string(), "core".to_string())
}

pub fn capsule_purpose(role: &str) -> &'static str {
    if role == "workspace" {
        "围绕这个项目的目标，按需整理资料、决定和进展，让下次可以接着做。项目内容只留在本项目。"
    } else {
        "在日常交流中逐步了解我，根据我明确表达的背景和长期偏好完善核心身份，随我的更正更新。"
    }
}

pub fn extract_capsule_summary(dir: &Path, role: &str) -> String {
    let target = if role == "workspace" {
        dir.join("PROJECT.md")
    } else {
        dir.join("PROFILE.md")
    };
    let Ok(raw) = fs::read_to_string(&target) else {
        return if role == "workspace" {
            "用项目口令告诉 AI 你想做什么，资料和进展可以边聊边整理。".to_string()
        } else {
            "用 /orch-core 开始对话，告诉 AI 你希望它记住什么。".to_string()
        };
    };
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("<!--") || t.starts_with("---") {
            continue;
        }
        let cleaned = t
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim()
            .replace("**", "");
        if cleaned.chars().count() >= 4 {
            return cleaned.chars().take(64).collect();
        }
    }
    "已就绪，可在对话中逐步完善。".to_string()
}

pub fn scaffold_capsule_files(
    dir: &Path,
    role: &str,
    template: &str,
    repo_name: &str,
    skill_alias: &str,
) -> Result<(), String> {
    fs::create_dir_all(dir.join("memory")).map_err(|e| e.to_string())?;
    let eff_role = if role == "workspace" { "workspace" } else { "core" };
    let eff_tpl = if eff_role == "core" {
        "core"
    } else {
        match template {
            "engineering" | "content" | "research" | "blank" => template,
            _ => "blank",
        }
    };

    let meta = CapsuleMeta {
        skill_alias: sanitize_alias(skill_alias),
        display_name: repo_name.split('/').last().unwrap_or(repo_name).to_string(),
        enabled_in_all: read_capsule_meta(dir).and_then(|m| m.enabled_in_all),
        role: eff_role.to_string(),
        template: eff_tpl.to_string(),
    };
    write_capsule_meta(dir, &meta)?;

    let preset_name = match eff_tpl {
        "engineering" => "engineering",
        "content" => "writing",
        "research" => "research",
        _ => "general",
    };
    if !dir.join(ORCHESTRATION_FILE).exists() {
        save_orchestration(dir, &preset_config(preset_name))?;
    }

    let write_if_missing = |rel: &str, body: &str| -> Result<(), String> {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if !p.is_file() {
            fs::write(&p, body).map_err(|e| format!("写入 {} 失败: {}", rel, e))?;
        }
        Ok(())
    };

    match eff_tpl {
        "core" => {
            write_if_missing("PROFILE.md", &format!("# {}\n", meta.display_name))?;
        }
        "engineering" => {
            write_if_missing(
                "PROJECT.md",
                &format!(
                    "# 项目简报：{}\n\n## 项目目标\n- 用一句话说明这个工程项目要解决什么问题\n\n## 技术栈与目录\n- 语言 / 框架：\n- 关键入口文件：\n- 测试与构建命令：\n\n## 核心架构约束（红线）\n- 严禁破坏的接口、数据格式或安全不变量：\n",
                    meta.display_name
                ),
            )?;
            write_if_missing(
                "ROADMAP.md",
                "# 迭代进度与待办\n\n## 当前里程碑\n- [ ] 待办 1：\n- [ ] 待办 2：\n\n## 已完成\n- [x] 初始化工程项目工作区\n",
            )?;
            write_if_missing(
                "memory/pitfalls.md",
                "# 项目踩坑录\n\n> 记录本项目已踩过的坑与根因，避免 AI 在后续迭代中重复犯错。\n",
            )?;
            write_if_missing("memory/decisions.jsonl", "")?;
        }
        "content" => {
            write_if_missing(
                "PROJECT.md",
                &format!(
                    "# 内容创作定位：{}\n\n## 账号 / 栏目定位\n- 目标受众：\n- 核心价值主张：\n- 发布平台（公众号 / 小红书 / B站 / X）：\n",
                    meta.display_name
                ),
            )?;
            write_if_missing(
                "STYLE_GUIDE.md",
                "# 文风与排版规范\n\n## 语言调性\n- 像真人聊天还是专业专栏：\n- 开头抓手偏好：\n\n## 禁用词与避坑\n- 禁用 AI 腔词汇（如「总而言之」「赋能」「值得注意」等）\n\n## 范文参考\n- 粘贴 1~2 段你最满意的文字风格样本\n",
            )?;
            write_if_missing(
                "TOPICS.md",
                "# 选题库与发布日历\n\n## 筹备中\n- [ ] 选题 1：\n\n## 已发布\n",
            )?;
            write_if_missing("ROADMAP.md", "# 创作计划\n\n- [ ] 完善账号定位与文风样本\n")?;
            write_if_missing("memory/decisions.jsonl", "")?;
        }
        "research" => {
            write_if_missing(
                "PROJECT.md",
                &format!(
                    "# 研究课题：{}\n\n## 核心研究问题\n- 本课题希望回答的 1~3 个核心问题：\n\n## 核心假设\n- 待验证的初始判断：\n",
                    meta.display_name
                ),
            )?;
            write_if_missing(
                "SOURCES.md",
                "# 信源清单与已读笔记\n\n## 一手权威信源\n- \n\n## 待核查资料\n- \n",
            )?;
            write_if_missing(
                "SYNTHESIS.md",
                "# 阶段性结论与开放问题\n\n## 已确认结论\n- \n\n## 尚未解决的分歧与疑问\n- \n",
            )?;
            write_if_missing("ROADMAP.md", "# 研究进度\n\n- [ ] 收集一手资料并建立基线判断\n")?;
            write_if_missing("memory/decisions.jsonl", "")?;
        }
        _ => {
            write_if_missing("PROJECT.md", &format!("# {}\n", meta.display_name))?;
        }
    }
    Ok(())
}

pub fn list_capsule_docs(dir: &Path, role: &str, template: &str) -> Vec<CapsuleDocItem> {
    let specs: Vec<(&str, &str, &str)> = if role == "core" {
        vec![
            ("PROFILE.md", "个人身份画像", "决定 AI 认识你是谁、用什么语气和你说话"),
            ("memory/habits.md", "跨项目长期习惯", "换任何项目都生效的个人工作习惯"),
        ]
    } else {
        match template {
            "engineering" => vec![
                ("PROJECT.md", "项目简报与架构约束", "项目目标、技术栈与不可触碰的红线"),
                ("ROADMAP.md", "当前迭代与待办", "AI 进项目后第一眼看到的下一步任务"),
                ("memory/pitfalls.md", "项目踩坑录", "记录已踩过的坑，防止 AI 重复犯错"),
            ],
            "content" => vec![
                ("PROJECT.md", "账号定位与受众", "目标读者、平台与内容主线"),
                ("STYLE_GUIDE.md", "文风与排版规范", "语气样本、禁用词与结构模板"),
                ("TOPICS.md", "选题库与排期", "待写选题与已发布内容跟踪"),
            ],
            "research" => vec![
                ("PROJECT.md", "研究课题与假设", "核心研究问题与待验证假设"),
                ("SOURCES.md", "信源清单与笔记", "权威一手信源与已读摘要"),
                ("SYNTHESIS.md", "阶段结论与疑问", "已沉淀结论和开放待查问题"),
            ],
            _ => vec![
                ("PROJECT.md", "项目简报", "项目背景、目标与关键约定"),
                ("ROADMAP.md", "当前进度与待办", "阶段里程碑与下一步行动"),
            ],
        }
    };

    specs
        .into_iter()
        .map(|(rel, label, hint)| {
            let content = fs::read_to_string(dir.join(rel)).unwrap_or_default();
            CapsuleDocItem {
                rel_path: rel.to_string(),
                label: label.to_string(),
                hint: hint.to_string(),
                content,
            }
        })
        .collect()
}

pub fn save_capsule_doc(dir: &Path, rel_path: &str, content: &str) -> Result<(), String> {
    if rel_path.contains("..") || rel_path.starts_with('/') || rel_path.starts_with('\\') {
        return Err("非法文件路径".to_string());
    }
    let p = dir.join(rel_path);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&p, content).map_err(|e| format!("保存 {} 失败: {}", rel_path, e))
}

pub fn load_orchestration(dir: &Path) -> OrchestrationConfig {
    let p = dir.join(ORCHESTRATION_FILE);
    if let Ok(raw) = fs::read_to_string(&p) {
        if let Ok(cfg) = serde_json::from_str::<OrchestrationConfig>(&raw) {
            return cfg;
        }
    }
    OrchestrationConfig::default()
}

pub fn save_orchestration(dir: &Path, cfg: &OrchestrationConfig) -> Result<(), String> {
    let body = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())? + "\n";
    fs::write(dir.join(ORCHESTRATION_FILE), body)
        .map_err(|e| format!("写入 {} 失败: {}", ORCHESTRATION_FILE, e))
}

/// Dynamically compile the runtime orchestration charter from OrchRoam's built-in engine
/// + this capsule's `orchestration.json` + currently available sub-harnesses & API models.
pub fn compile_runtime_charter(
    cfg: &OrchestrationConfig,
    current_host: &str,
    sub_harnesses: &[SubHarnessInfo],
    api_models: &[ApiModelPublic],
) -> String {
    let preset_label = match cfg.preset.as_str() {
        "engineering" => "软件工程双脑",
        "writing" => "内容写作与润色",
        "research" => "深度研究与事实核查",
        "custom" => "自定义编排",
        _ => "通用个人助手",
    };

    let collab_desc = match cfg.collab_mode.as_str() {
        "single" => "单脑直出模式：由当前主控直接完成全部任务，不主动调用外部子模型（除非用户明确要求）。",
        "strict_review" => "严格双脑交叉审查模式：中大型任务或关键修改必须由主力执行后，委派独立审查模型交叉核查并亲自实测验收。",
        _ => "智能按需协作模式：简单任务主控直接完成；涉及多文件重构、跨领域研究、长文审校或疑难排障时，按专长自主调度可用子模型协作。",
    };

    let mut out = String::new();
    out.push_str(&format!(
        "## OrchRoam 底座运行时编排宪章（场景：{}）\n",
        preset_label
    ));
    out.push_str(&format!("- **协作模式**：{}\n", collab_desc));
    out.push_str(&format!("- **沟通与输出风格**：{}\n", cfg.response_style));

    if cfg.collab_mode != "single" {
        out.push_str(&format!(
            "- **分工偏好**：主力执行=`{}` | 独立审查=`{}` | 检索研究=`{}`\n",
            cfg.primary_builder, cfg.reviewer, cfg.researcher
        ));
    }

    let mut guardrails = Vec::new();
    if cfg.report_model_first && cfg.collab_mode != "single" {
        guardrails.push("调用子 Harness 或 API 子模型前，先用一句话向用户报明所选模型与任务分工。".to_string());
    }
    if cfg.require_verification {
        guardrails.push(format!(
            "绝不轻信子模型汇报：凡涉及代码/文件改动，交付前必须亲自检查 diff 并运行测试验证；返工上限 {} 轮，超限立即暂停汇报卡点。",
            cfg.max_rework_rounds
        ));
    }
    if cfg.forbid_auto_commit {
        guardrails.push("禁止自动 git commit / git push，除非用户明确指令。".to_string());
    }
    guardrails.push(format!(
        "防递归铁律：当前宿主为 `{}`，严禁通过子 Harness 再回调自身。",
        current_host
    ));

    out.push_str("- **执行护栏**：\n");
    for g in guardrails {
        out.push_str(&format!("  - {}\n", g));
    }

    if !cfg.custom_rules.trim().is_empty() {
        out.push_str("- **本仓库自定义补充规则**：\n");
        for line in cfg.custom_rules.lines() {
            if !line.trim().is_empty() {
                out.push_str(&format!("  - {}\n", line.trim()));
            }
        }
    }

    // Available sub-models summary
    let callable: Vec<&SubHarnessInfo> = sub_harnesses.iter().filter(|h| h.callable).collect();
    let enabled_apis: Vec<&ApiModelPublic> = api_models.iter().filter(|m| m.enabled).collect();
    if cfg.collab_mode != "single" {
        out.push_str("- **当前可用子执行引擎**：");
        if callable.is_empty() && enabled_apis.is_empty() {
            out.push_str("暂无可用子引擎（将由主控直接完成）\n");
        } else {
            out.push('\n');
            for h in callable {
                out.push_str(&format!(
                    "  - [Sub-Harness] `{}`（{}）：{}\n",
                    h.id, h.display_name, h.strengths
                ));
            }
            for m in enabled_apis {
                out.push_str(&format!(
                    "  - [API 子模型] `api:{}`（{} / {}）：{}\n",
                    m.id, m.display_name, m.model_id, m.strengths
                ));
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_capsules_have_distinct_commands_and_neutral_defaults() {
        let core = new_capsule_meta("demo", "Myself", "core", "core", None, &[]).unwrap();
        let project = new_capsule_meta("demo", "Myself", "workspace", "blank", None, &[&core.skill_alias]).unwrap();
        assert_eq!(core.skill_alias, "demo-myself");
        assert_eq!(project.skill_alias, "demo-myself-2");
        assert!(new_capsule_meta("demo", "Notes", "workspace", "blank", Some("/orch-core"), &[]).is_err());
        assert!(new_capsule_meta("demo", "Notes", "workspace", "core", None, &[]).is_err());
        let name = "x".repeat(70);
        let base = default_alias_for(&format!("demo/{name}"));
        let other = new_capsule_meta("demo", &name, "workspace", "blank", None, &[&base]).unwrap();
        assert_ne!(sanitize_alias(&other.skill_alias), base);
    }

    #[test]
    fn role_switch_keeps_profile_and_existing_configuration() {
        let root = std::env::temp_dir().join(format!("orch-roles-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("PROFILE.md"), "original").unwrap();
        fs::write(root.join(ORCHESTRATION_FILE), "custom").unwrap();
        for tpl in ["blank", "engineering", "research", "content"] {
            scaffold_capsule_files(&root, "workspace", tpl, "demo/work", "work").unwrap();
            assert_eq!(detect_capsule_role(&root).0, "workspace");
            assert_eq!(fs::read_to_string(root.join("PROFILE.md")).unwrap(), "original");
            assert_eq!(fs::read_to_string(root.join(ORCHESTRATION_FILE)).unwrap(), "custom");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_alias_sanitization() {
        assert_eq!(sanitize_alias("orch-Work_Space!"), "work-space");
        assert_eq!(sanitize_alias("/orch-my-blog"), "my-blog");
        assert_eq!(default_alias_for("Qiuses/Orchestrator"), "qiuses-orchestrator");
        assert_eq!(full_skill_name("writing"), "orch-writing");
    }

    #[test]
    fn test_compile_charter_respects_preset() {
        let eng = preset_config("engineering");
        let text = compile_runtime_charter(&eng, "workbuddy", &[], &[]);
        assert!(text.contains("软件工程双脑"));
        assert!(text.contains("禁止自动 git commit"));
        assert!(text.contains("返工上限 2 轮"));

        let wrt = preset_config("writing");
        let wtxt = compile_runtime_charter(&wrt, "antigravity", &[], &[]);
        assert!(wtxt.contains("内容写作与润色"));
        assert!(!wtxt.contains("返工上限"));
    }
}
