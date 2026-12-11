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
    pub skill_alias: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub enabled_in_all: Option<bool>,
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

pub fn full_skill_name(alias: &str) -> String {
    format!("orch-{}", sanitize_alias(alias))
}

pub fn read_capsule_meta(dir: &Path) -> Option<CapsuleMeta> {
    let p = dir.join(CAPSULE_META_FILE);
    let raw = fs::read_to_string(&p).ok()?;
    let mut meta = serde_json::from_str::<CapsuleMeta>(&raw).ok()?;
    meta.skill_alias = sanitize_alias(&meta.skill_alias);
    Some(meta)
}

pub fn write_capsule_meta(dir: &Path, meta: &CapsuleMeta) -> Result<(), String> {
    let mut clean = meta.clone();
    clean.skill_alias = sanitize_alias(&clean.skill_alias);
    let body = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())? + "\n";
    fs::write(dir.join(CAPSULE_META_FILE), body)
        .map_err(|e| format!("写入 {} 失败: {}", CAPSULE_META_FILE, e))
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
