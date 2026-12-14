use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

const KDF_ITERATIONS: u32 = 100_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiModelEntry {
    pub id: String,
    pub display_name: String,
    pub provider: String,
    pub base_url: String,
    pub model_id: String,
    pub api_key: String,
    #[serde(default = "default_openai")]
    pub protocol: String, // "openai" | "anthropic"
    #[serde(default)]
    pub strengths: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}
fn default_openai() -> String {
    "openai".to_string()
}

/// Public view returned to UI / MCP (NEVER leaks raw api_key to LLMs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiModelPublic {
    pub id: String,
    pub display_name: String,
    pub provider: String,
    pub base_url: String,
    pub model_id: String,
    pub protocol: String,
    pub key_masked: String,
    pub strengths: String,
    pub enabled: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct EncryptedVaultFile {
    version: u32,
    kdf: String,
    iterations: u32,
    salt_b64: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct VaultPayload {
    models: Vec<ApiModelEntry>,
}

pub fn vault_file_path(orch_home: &Path) -> PathBuf {
    orch_home.join("memory").join("api_vault.enc")
}

/// Ephemeral runtime key file in system temp dir (0600, NEVER inside orch_home, wiped on logout).
pub fn ephemeral_passphrase_path() -> PathBuf {
    std::env::temp_dir().join("orch-roam-vault-key")
}

pub fn store_ephemeral_passphrase(passphrase: &str) -> Result<(), String> {
    let p = ephemeral_passphrase_path();
    fs::write(&p, passphrase.as_bytes()).map_err(|e| format!("写入临时解密会话失败: {}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_ephemeral_passphrase() -> Option<String> {
    fs::read_to_string(ephemeral_passphrase_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn wipe_ephemeral_passphrase() {
    let p = ephemeral_passphrase_path();
    if p.is_file() {
        let _ = fs::write(&p, [0u8; 64]);
        let _ = fs::remove_file(&p);
    }
}

pub fn vault_exists(orch_home: &Path) -> bool {
    vault_file_path(orch_home).is_file()
}

pub fn mask_key(key: &str) -> String {
    let k = key.trim();
    if k.is_empty() {
        return "(无需 Key)".to_string();
    }
    if k.len() <= 8 {
        return "****".to_string();
    }
    format!("{}...{}", &k[..4], &k[k.len() - 4..])
}

pub fn to_public(e: &ApiModelEntry) -> ApiModelPublic {
    ApiModelPublic {
        id: e.id.clone(),
        display_name: e.display_name.clone(),
        provider: e.provider.clone(),
        base_url: e.base_url.clone(),
        model_id: e.model_id.clone(),
        protocol: if e.protocol.is_empty() { "openai".to_string() } else { e.protocol.clone() },
        key_masked: mask_key(&e.api_key),
        strengths: e.strengths.clone(),
        enabled: e.enabled,
    }
}

fn derive_key(passphrase: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut key = [0u8; 32];
    let iters = NonZeroU32::new(iterations.max(10_000)).unwrap();
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iters,
        salt,
        passphrase.as_bytes(),
        &mut key,
    );
    key
}

pub fn save_vault(orch_home: &Path, passphrase: &str, models: &[ApiModelEntry]) -> Result<(), String> {
    let pass = passphrase.trim();
    if pass.len() < 4 {
        return Err("保险箱口令至少需要 4 位字符".to_string());
    }
    let payload = VaultPayload {
        models: models.to_vec(),
    };
    let mut plaintext = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;

    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    rng.fill(&mut salt).map_err(|_| "随机数生成失败".to_string())?;
    rng.fill(&mut nonce_bytes).map_err(|_| "随机数生成失败".to_string())?;

    let key_bytes = derive_key(pass, &salt, KDF_ITERATIONS);
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes).map_err(|_| "密钥初始化失败".to_string())?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    sealing_key
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut plaintext)
        .map_err(|_| "AES-256-GCM 加密失败".to_string())?;

    let file_obj = EncryptedVaultFile {
        version: 1,
        kdf: "pbkdf2-hmac-sha256".to_string(),
        iterations: KDF_ITERATIONS,
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(&plaintext),
    };

    let vp = vault_file_path(orch_home);
    if let Some(parent) = vp.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(&file_obj).map_err(|e| e.to_string())? + "\n";
    let tmp = vp.with_extension("enc.tmp");
    fs::write(&tmp, body).map_err(|e| format!("写入加密保险箱失败: {}", e))?;
    fs::rename(&tmp, &vp).map_err(|e| format!("替换加密保险箱失败: {}", e))?;
    Ok(())
}

pub fn load_vault(orch_home: &Path, passphrase: &str) -> Result<Vec<ApiModelEntry>, String> {
    let vp = vault_file_path(orch_home);
    if !vp.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&vp).map_err(|e| format!("读取保险箱失败: {}", e))?;
    let file_obj: EncryptedVaultFile =
        serde_json::from_str(&raw).map_err(|e| format!("保险箱格式损坏: {}", e))?;

    let salt = B64
        .decode(file_obj.salt_b64.as_bytes())
        .map_err(|_| "salt 解码失败".to_string())?;
    let nonce_vec = B64
        .decode(file_obj.nonce_b64.as_bytes())
        .map_err(|_| "nonce 解码失败".to_string())?;
    if nonce_vec.len() != 12 {
        return Err("nonce 长度无效".to_string());
    }
    let mut nonce_arr = [0u8; 12];
    nonce_arr.copy_from_slice(&nonce_vec);

    let mut ciphertext = B64
        .decode(file_obj.ciphertext_b64.as_bytes())
        .map_err(|_| "密文解码失败".to_string())?;

    let key_bytes = derive_key(passphrase.trim(), &salt, file_obj.iterations);
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes).map_err(|_| "密钥初始化失败".to_string())?;
    let opening_key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_arr);

    let decrypted = opening_key
        .open_in_place(nonce, Aad::empty(), &mut ciphertext)
        .map_err(|_| "保险箱口令错误或密文已被篡改，无法解密".to_string())?;

    let payload: VaultPayload =
        serde_json::from_slice(decrypted).map_err(|e| format!("解密后数据解析失败: {}", e))?;
    Ok(payload.models)
}

/// Call any OpenAI-compatible or Anthropic Messages API endpoint.
pub fn call_openai_compatible(
    entry: &ApiModelEntry,
    prompt: &str,
    system_prompt: Option<&str>,
) -> Result<String, String> {
    call_traced(entry, prompt, system_prompt, "orch-roam-ui")
}

pub fn enabled_entry(home: &Path, id: &str) -> Result<ApiModelEntry, String> {
    let pass = load_ephemeral_passphrase().ok_or("API 模型保险箱未解锁，请先在客户端解锁。")?;
    load_vault(home, &pass)?.into_iter()
        .find(|m| m.id == id && m.enabled)
        .ok_or_else(|| format!("未找到已启用的 API 子模型 '{id}'，请检查可用模型列表。"))
}

pub fn call_traced(
    entry: &ApiModelEntry,
    prompt: &str,
    system_prompt: Option<&str>,
    host: &str,
) -> Result<String, String> {
    let _activity = crate::jobs::SyncActivity::start(host, &format!("api:{}", entry.id), &entry.model_id);
    let start = std::time::Instant::now();
    let mut tokens = None;
    let result = request(entry, prompt, system_prompt, &mut tokens);
    crate::jobs::trace_result(host, &format!("api:{}", entry.id), &entry.model_id,
        start.elapsed().as_millis() as i64, tokens, &result, &Default::default());
    result
}

pub fn request(entry: &ApiModelEntry, prompt: &str, system_prompt: Option<&str>, tokens: &mut Option<u64>) -> Result<String, String> {
    let base = entry.base_url.trim().trim_end_matches('/');

    if entry.protocol == "anthropic" {
        let url = if base.ends_with("/messages") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{}/messages", base)
        } else {
            format!("{}/v1/messages", base)
        };
        let mut body = json!({
            "model": entry.model_id,
            "max_tokens": 4096,
            "messages": [{ "role": "user", "content": prompt }]
        });
        if let Some(sys) = system_prompt.filter(|s| !s.trim().is_empty()) {
            body["system"] = json!(sys);
        }
        let mut req = ureq::post(&url)
            .timeout(std::time::Duration::from_secs(90))
            .set("Content-Type", "application/json")
            .set("anthropic-version", "2023-06-01")
            .set("User-Agent", "OrchRoam/5.0");
        if !entry.api_key.trim().is_empty() {
            req = req.set("x-api-key", entry.api_key.trim());
        }
        let resp = req.send_json(body).map_err(|e| format!("Anthropic API 调用失败: {}", e))?;
        let val: Value = resp.into_json().map_err(|e| format!("解析响应失败: {}", e))?;
        let text = val
            .get("content")
            .and_then(|c| c.as_array())
            .and_then(|arr| arr.first())
            .and_then(|b| b.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        *tokens = val.get("usage").and_then(|u| {
            Some(u.get("input_tokens")?.as_u64()? + u.get("output_tokens")?.as_u64()?)
        });
        return Ok(text);
    }

    let url = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{}/chat/completions", base)
    };

    let mut messages = Vec::new();
    if let Some(sys) = system_prompt.filter(|s| !s.trim().is_empty()) {
        messages.push(json!({ "role": "system", "content": sys }));
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    let body = json!({
        "model": entry.model_id,
        "messages": messages
    });

    let mut req = ureq::post(&url)
        .timeout(std::time::Duration::from_secs(90))
        .set("Content-Type", "application/json")
        .set("User-Agent", "OrchRoam/5.0");
    if !entry.api_key.trim().is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", entry.api_key.trim()));
    }

    let resp = req.send_json(body).map_err(|e| match e {
        ureq::Error::Status(code, r) => {
            let txt = r.into_string().unwrap_or_default();
            format!("API 返回 HTTP {}：{}", code, txt.chars().take(300).collect::<String>())
        }
        ureq::Error::Transport(t) => format!("连接 API 失败：{}", t),
    })?;

    let val: Value = resp
        .into_json()
        .map_err(|e| format!("解析 API 返回 JSON 失败：{}", e))?;

    let reply_str = if let Some(content) = val
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|f| f.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
    {
        content.to_string()
    } else {
        serde_json::to_string_pretty(&val).unwrap_or_default()
    };

    *tokens = val.get("usage").and_then(|u| u.get("total_tokens")).and_then(Value::as_u64);
    Ok(reply_str)
}

/// Fetch live `/models` list from an OpenAI-compatible or Anthropic provider.
pub fn fetch_remote_models(
    base_url: &str,
    api_key: &str,
    protocol: &str,
) -> Result<Vec<String>, String> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("请先填写请求地址（Base URL）".to_string());
    }
    let url = if base.ends_with("/models") {
        base.to_string()
    } else if protocol == "anthropic" && !base.ends_with("/v1") {
        format!("{}/v1/models", base)
    } else {
        format!("{}/models", base)
    };

    let mut req = ureq::get(&url)
        .timeout(std::time::Duration::from_secs(15))
        .set("Accept", "application/json")
        .set("User-Agent", "OrchRoam/5.0");
    if !api_key.trim().is_empty() {
        if protocol == "anthropic" {
            req = req
                .set("x-api-key", api_key.trim())
                .set("anthropic-version", "2023-06-01");
        } else {
            req = req.set("Authorization", &format!("Bearer {}", api_key.trim()));
        }
    }

    let val: Value = req
        .call()
        .map_err(|e| format!("拉取模型列表失败: {}", e))?
        .into_json()
        .map_err(|e| format!("解析模型列表 JSON 失败: {}", e))?;

    let mut models: Vec<String> = Vec::new();
    if let Some(arr) = val.get("data").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|x| x.as_str()) {
                models.push(id.to_string());
            }
        }
    } else if let Some(arr) = val.get("models").and_then(|d| d.as_array()) {
        for item in arr {
            if let Some(id) = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(|x| x.as_str())
            {
                models.push(id.to_string());
            }
        }
    }
    models.sort();
    models.dedup();
    Ok(models)
}

/// Measure endpoint latency in milliseconds.
pub fn ping_endpoint(base_url: &str, api_key: &str, protocol: &str) -> Result<u64, String> {
    let t0 = std::time::Instant::now();
    let _ = fetch_remote_models(base_url, api_key, protocol)?;
    Ok(t0.elapsed().as_millis() as u64)
}
