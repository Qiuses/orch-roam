use crate::api_vault;
use crate::harnesses;
use crate::roam_ops::home_dir;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const STALL_THRESHOLD_MS: i64 = 180_000; // 3 minutes without update -> stalled alert

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    #[serde(default)]
    pub flow_id: Option<String>,
    #[serde(default)]
    pub group_name: String,
    #[serde(default)]
    pub role: String,
    pub target: String, // "codex" | "antigravity" | "claude" | "opencode" | "workbuddy" | "api:<id>"
    #[serde(default)]
    pub model: String,
    pub prompt: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub worktree_path: Option<String>,
    pub readonly: bool,
    /// "running" | "done" | "failed" | "cancelled"
    pub status: String,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub finished_at_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub diff_summary: String,
    #[serde(default)]
    pub stalled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowGroup {
    pub name: String,
    pub job_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowRecord {
    pub id: String,
    pub goal: String,
    #[serde(default)]
    pub template_id: String,
    pub created_at_ms: i64,
    pub groups: Vec<FlowGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardMessage {
    pub id: String,
    #[serde(default)]
    pub flow_id: String,
    pub ts: String,
    pub from_role: String,
    #[serde(default)]
    pub to_role: String,
    pub kind: String, // "brief" | "report" | "review" | "alert"
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceRecord {
    pub id: String,
    pub ts_ms: i64,
    pub ts: String,
    pub target: String,
    pub model: String,
    pub duration_ms: i64,
    pub est_tokens: u64,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobsBoardSnapshot {
    pub jobs: Vec<JobRecord>,
    pub flows: Vec<FlowRecord>,
    pub board: Vec<BoardMessage>,
    pub traces: Vec<TraceRecord>,
    pub running_count: usize,
    pub total_tokens_est: u64,
    pub total_calls: usize,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn gen_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{:x}", prefix, nanos & 0xFFFF_FFFF_FFFF)
}

pub fn jobs_root() -> PathBuf {
    home_dir().join(".orchroam-jobs")
}

fn jobs_dir() -> PathBuf {
    jobs_root().join("jobs")
}

fn flows_dir() -> PathBuf {
    jobs_root().join("flows")
}

fn board_path() -> PathBuf {
    jobs_root().join("board.jsonl")
}

fn traces_path() -> PathBuf {
    jobs_root().join("traces.jsonl")
}

fn ensure_dirs() {
    let _ = fs::create_dir_all(jobs_dir());
    let _ = fs::create_dir_all(flows_dir());
}

fn save_job(job: &JobRecord) {
    ensure_dirs();
    if let Ok(txt) = serde_json::to_string_pretty(job) {
        let _ = fs::write(jobs_dir().join(format!("{}.json", job.id)), txt + "\n");
    }
}

pub fn load_job(job_id: &str) -> Option<JobRecord> {
    let raw = fs::read_to_string(jobs_dir().join(format!("{}.json", job_id))).ok()?;
    let mut job: JobRecord = serde_json::from_str(&raw).ok()?;
    if job.status == "running" {
        let elapsed = now_ms() - job.updated_at_ms;
        job.duration_ms = now_ms() - job.started_at_ms;
        job.stalled = elapsed > STALL_THRESHOLD_MS;
    }
    Some(job)
}

pub fn save_flow(flow: &FlowRecord) {
    ensure_dirs();
    if let Ok(txt) = serde_json::to_string_pretty(flow) {
        let _ = fs::write(flows_dir().join(format!("{}.json", flow.id)), txt + "\n");
    }
}

pub fn post_board_message(flow_id: &str, from_role: &str, to_role: &str, kind: &str, content: &str) {
    ensure_dirs();
    let msg = BoardMessage {
        id: gen_id("msg"),
        flow_id: flow_id.to_string(),
        ts: Local::now().format("%H:%M:%S").to_string(),
        from_role: from_role.to_string(),
        to_role: to_role.to_string(),
        kind: kind.to_string(),
        content: content.chars().take(600).collect(),
    };
    if let Ok(line) = serde_json::to_string(&msg) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(board_path()) {
            let _ = writeln!(f, "{}", line);
        }
    }
}

pub fn record_trace(target: &str, model: &str, duration_ms: i64, est_tokens: u64, ok: bool, summary: &str) {
    ensure_dirs();
    let rec = TraceRecord {
        id: gen_id("tr"),
        ts_ms: now_ms(),
        ts: Local::now().format("%H:%M:%S").to_string(),
        target: target.to_string(),
        model: model.to_string(),
        duration_ms,
        est_tokens,
        ok,
        summary: summary.chars().take(160).collect(),
    };
    if let Ok(line) = serde_json::to_string(&rec) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(traces_path()) {
            let _ = writeln!(f, "{}", line);
        }
    }
}

fn try_create_worktree(base_cwd: &Path, job_id: &str) -> Option<PathBuf> {
    if !base_cwd.join(".git").exists() {
        return None;
    }
    let wt = std::env::temp_dir().join(format!("orch-wt-{}", job_id));
    let out = Command::new("git")
        .args([
            "-C",
            &base_cwd.to_string_lossy(),
            "worktree",
            "add",
            "--detach",
            &wt.to_string_lossy(),
            "HEAD",
        ])
        .output()
        .ok()?;
    if out.status.success() && wt.is_dir() {
        Some(wt)
    } else {
        None
    }
}

fn read_worktree_diff(wt: &Path) -> String {
    let out = Command::new("git")
        .args(["-C", &wt.to_string_lossy(), "diff", "--stat"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
}

fn cleanup_worktree(base_cwd: &str, wt: &Path) {
    if !base_cwd.is_empty() {
        let _ = Command::new("git")
            .args([
                "-C",
                base_cwd,
                "worktree",
                "remove",
                "--force",
                &wt.to_string_lossy(),
            ])
            .output();
    }
    if wt.exists() {
        let _ = fs::remove_dir_all(wt);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_async_job(
    orch_home: PathBuf,
    current_host: String,
    target: String,
    prompt: String,
    model: Option<String>,
    cwd: Option<String>,
    readonly: bool,
    isolate_workspace: bool,
    flow_id: Option<String>,
    group_name: Option<String>,
    role: Option<String>,
) -> Result<JobRecord, String> {
    if prompt.trim().is_empty() {
        return Err("任务 prompt 不能为空".to_string());
    }
    ensure_dirs();
    let job_id = gen_id("job");
    let started = now_ms();
    let effective_cwd = cwd
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| orch_home.to_string_lossy().to_string());

    let worktree = if isolate_workspace && !readonly {
        try_create_worktree(Path::new(&effective_cwd), &job_id)
    } else {
        None
    };

    let role_label = role
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("@{}", target));
    let grp = group_name.unwrap_or_else(|| "独立委派".to_string());

    let job = JobRecord {
        id: job_id.clone(),
        flow_id: flow_id.clone(),
        group_name: grp,
        role: role_label.clone(),
        target: target.clone(),
        model: model.clone().unwrap_or_default(),
        prompt: prompt.clone(),
        cwd: effective_cwd.clone(),
        worktree_path: worktree.as_ref().map(|p| p.to_string_lossy().to_string()),
        readonly,
        status: "running".to_string(),
        started_at_ms: started,
        updated_at_ms: started,
        finished_at_ms: 0,
        duration_ms: 0,
        output: String::new(),
        error: String::new(),
        diff_summary: String::new(),
        stalled: false,
    };
    save_job(&job);

    post_board_message(
        flow_id.as_deref().unwrap_or(""),
        &format!("@{}", current_host),
        &role_label,
        "brief",
        &format!(
            "派发任务给 {}（{}）：{}",
            target,
            if worktree.is_some() { "独立 worktree" } else if readonly { "只读" } else { "读写" },
            prompt.chars().take(180).collect::<String>()
        ),
    );

    let bg_job = job.clone();
    let run_cwd = worktree
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| effective_cwd.clone());

    thread::spawn(move || {
        let res = if let Some(api_id) = bg_job.target.strip_prefix("api:") {
            match api_vault::load_ephemeral_passphrase() {
                Some(pass) => match api_vault::load_vault(&orch_home, &pass) {
                    Ok(models) => {
                        if let Some(entry) = models.iter().find(|m| m.id == api_id && m.enabled) {
                            api_vault::call_openai_compatible(entry, &bg_job.prompt, None)
                        } else {
                            Err(format!("未找到已启用的 API 子模型 '{}'", api_id))
                        }
                    }
                    Err(e) => Err(e),
                },
                None => Err("API 保险箱未解锁，无法后台调用 API 模型".to_string()),
            }
        } else {
            harnesses::delegate_to_sub_harness(
                &orch_home,
                &current_host,
                &bg_job.target,
                &bg_job.prompt,
                if bg_job.model.is_empty() { None } else { Some(bg_job.model.as_str()) },
                Some(&run_cwd),
                bg_job.readonly,
            )
        };

        let finished = now_ms();
        let dur = (finished - bg_job.started_at_ms).max(1);
        let mut latest = load_job(&bg_job.id).unwrap_or(bg_job.clone());
        if latest.status == "cancelled" {
            return;
        }
        latest.finished_at_ms = finished;
        latest.updated_at_ms = finished;
        latest.duration_ms = dur;
        latest.stalled = false;

        if let Some(ref wt_s) = latest.worktree_path {
            latest.diff_summary = read_worktree_diff(Path::new(wt_s));
        }

        match res {
            Ok(out) => {
                let est_toks = ((latest.prompt.len() + out.len()) / 3).max(1) as u64;
                latest.status = "done".to_string();
                latest.output = out.clone();
                save_job(&latest);
                record_trace(
                    &latest.target,
                    if latest.model.is_empty() { "default" } else { &latest.model },
                    dur,
                    est_toks,
                    true,
                    &out,
                );
                post_board_message(
                    latest.flow_id.as_deref().unwrap_or(""),
                    &latest.role,
                    &format!("@{}", current_host),
                    "report",
                    &format!("已完成（{:.1}s）：{}", dur as f64 / 1000.0, out.chars().take(240).collect::<String>()),
                );
            }
            Err(err) => {
                latest.status = "failed".to_string();
                latest.error = err.clone();
                save_job(&latest);
                record_trace(
                    &latest.target,
                    if latest.model.is_empty() { "default" } else { &latest.model },
                    dur,
                    (latest.prompt.len() / 3) as u64,
                    false,
                    &err,
                );
                post_board_message(
                    latest.flow_id.as_deref().unwrap_or(""),
                    &latest.role,
                    &format!("@{}", current_host),
                    "alert",
                    &format!("执行失败（{:.1}s）：{}", dur as f64 / 1000.0, err),
                );
            }
        }
    });

    Ok(job)
}

pub fn cancel_job(job_id: &str) -> Result<String, String> {
    let mut job = load_job(job_id).ok_or_else(|| format!("未找到任务 {}", job_id))?;
    job.status = "cancelled".to_string();
    job.finished_at_ms = now_ms();
    job.updated_at_ms = job.finished_at_ms;
    job.stalled = false;
    if let Some(ref wt) = job.worktree_path {
        cleanup_worktree(&job.cwd, Path::new(wt));
    }
    save_job(&job);
    post_board_message(
        job.flow_id.as_deref().unwrap_or(""),
        "@user",
        &job.role,
        "alert",
        &format!("已手动终止任务 {}", job_id),
    );
    Ok(format!("已终止任务 {}", job_id))
}

pub fn retry_job_with_target(
    orch_home: PathBuf,
    current_host: String,
    job_id: &str,
    new_target: String,
    new_model: Option<String>,
) -> Result<JobRecord, String> {
    let old = load_job(job_id).ok_or_else(|| format!("未找到原任务 {}", job_id))?;
    if old.status == "running" {
        let _ = cancel_job(job_id);
    }
    post_board_message(
        old.flow_id.as_deref().unwrap_or(""),
        "@user",
        &format!("@{}", new_target),
        "brief",
        &format!("将原任务 {} 从 {} 切换至 {} 续跑", job_id, old.target, new_target),
    );
    spawn_async_job(
        orch_home,
        current_host,
        new_target,
        old.prompt,
        new_model,
        Some(old.cwd),
        old.readonly,
        old.worktree_path.is_some(),
        old.flow_id,
        Some(old.group_name),
        Some(old.role),
    )
}

pub fn clear_finished_jobs() -> usize {
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(jobs_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(j) = serde_json::from_str::<JobRecord>(&raw) {
                    if j.status != "running" {
                        if let Some(ref wt) = j.worktree_path {
                            cleanup_worktree(&j.cwd, Path::new(wt));
                        }
                        if fs::remove_file(&p).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }
    removed
}

pub fn snapshot_board() -> JobsBoardSnapshot {
    ensure_dirs();
    let mut jobs: Vec<JobRecord> = Vec::new();
    if let Ok(entries) = fs::read_dir(jobs_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("json") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    if let Some(j) = load_job(stem) {
                        jobs.push(j);
                    }
                }
            }
        }
    }
    jobs.sort_by(|a, b| b.started_at_ms.cmp(&a.started_at_ms));
    jobs.truncate(60);

    let mut flows: Vec<FlowRecord> = Vec::new();
    if let Ok(entries) = fs::read_dir(flows_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(fl) = serde_json::from_str::<FlowRecord>(&raw) {
                    flows.push(fl);
                }
            }
        }
    }
    flows.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
    flows.truncate(10);

    let mut board: Vec<BoardMessage> = fs::read_to_string(board_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<BoardMessage>(l).ok())
        .collect();
    if board.len() > 80 {
        board = board.split_off(board.len() - 80);
    }
    board.reverse();

    let mut traces: Vec<TraceRecord> = fs::read_to_string(traces_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<TraceRecord>(l).ok())
        .collect();
    let total_calls = traces.len();
    let total_tokens_est: u64 = traces.iter().map(|t| t.est_tokens).sum();
    if traces.len() > 60 {
        traces = traces.split_off(traces.len() - 60);
    }
    traces.reverse();

    let running_count = jobs.iter().filter(|j| j.status == "running").count();

    JobsBoardSnapshot {
        jobs,
        flows,
        board,
        traces,
        running_count,
        total_tokens_est,
        total_calls,
    }
}
