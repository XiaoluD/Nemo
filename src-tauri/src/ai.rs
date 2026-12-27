//! AI 节目管家的原生代理。
//!
//! 为什么不让网页直接 fetch：网页的 origin 是 `http://127.0.0.1:39107`，
//! 打任何第三方 LLM 端点都会撞 CORS（多数服务不回 `Access-Control-Allow-Origin`），
//! 而带 API Key 的预检请求连浏览器缓存都过不去。原生侧发就没有这层限制。
//!
//! 语义与 Swift 版（`main.swift` 的 `case "ai"` / `case "ai-models"`）逐字对齐：
//!   * `ai`        → POST `{base}/chat/completions`，回 `{text}`（原样字符串，不解析）
//!   * `ai-models` → GET  `{base}/models`，回 `{models: [id...]}`（已排序）
//! 错误一律走 `Err(String)`，内容照 Swift 的文案，网页侧直接 toast 出去。

use serde_json::{json, Value};
use std::time::Duration;

// 归码约定（P1）：错误串**以 `NEMO-AI-6xx` 开头**，本模块不再自己打日志 ——
// 统一由 `bridge.rs` 的 `report_err` 按码表级别 + event 落一条（一个失败一条日志、
// 一个 event_id，配 `nemo-err` 报障卡）。原来的 `log::error` 文案与 event 已并进码表。

/// 拼 endpoint。注意「是否已有尾部斜杠」两种都要处理 —— 用户会把
/// `https://api.xxx.com/v1` 和 `https://api.xxx.com/v1/` 都填进来。
fn join(base: &str, tail: &str) -> Result<String, String> {
    let b = base.trim();
    if b.is_empty() {
        return Err("NEMO-AI-601 接口地址无效".into());
    }
    // 只做字符串拼接，不做 URL 规范化：Swift 版用 URLComponents 会顺手把
    // 查询串丢掉，而有些聚合网关就是靠查询串区分租户的。
    let sep = if b.ends_with('/') { "" } else { "/" };
    let url = format!("{b}{sep}{tail}");
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("NEMO-AI-601 接口地址无效".into());
    }
    Ok(url)
}

/// 传输层错误 → 带码错误串：超时 AI-602、其余 AI-603（对齐码表触发条件）。
fn transport_err(msg: &str) -> String {
    let low = msg.to_ascii_lowercase();
    let code = if low.contains("timeout") || low.contains("timed out") {
        "NEMO-AI-602"
    } else {
        "NEMO-AI-603"
    };
    format!("{code} {msg}")
}

pub fn chat(url: &str, api_key: &str, payload: &Value) -> Result<Value, String> {
    let endpoint = join(url, "chat/completions")?;
    let body = match serde_json::to_string(payload) {
        Ok(b) => b,
        Err(e) => return Err(format!("NEMO-AI-606 payload 序列化失败：{e}")),
    };

    let mut req = ureq::post(&endpoint)
        .timeout(Duration::from_secs(120))
        .set("Content-Type", "application/json");
    if !api_key.is_empty() {
        req = req.set("Authorization", &format!("Bearer {api_key}"));
    }

    match req.send_string(&body) {
        Ok(resp) => match resp.into_string() {
            Ok(text) => Ok(json!({ "text": text })),
            Err(e) => Err(format!("NEMO-AI-604 读取 AI 响应失败：{e}")),
        },
        // ureq 把 4xx/5xx 当 Err(Status)，这里要还原成 Swift 的
        // 「HTTP <code> <前 500 字节正文>」—— 那句正文通常就是服务端的错误说明。
        Err(ureq::Error::Status(code, resp)) => {
            let raw = resp.into_string().unwrap_or_default();
            let detail: String = raw.chars().take(500).collect();
            Err(format!("NEMO-AI-603 HTTP {code} {detail}"))
        }
        Err(e) => Err(transport_err(&e.to_string())),
    }
}

pub fn models(url: &str, api_key: &str) -> Result<Value, String> {
    let endpoint = join(url, "models")?;
    let mut req = ureq::get(&endpoint).timeout(Duration::from_secs(20));
    if !api_key.is_empty() {
        req = req.set("Authorization", &format!("Bearer {api_key}"));
    }

    match req.call() {
        Ok(resp) => {
            let raw = match resp.into_string() {
                Ok(r) => r,
                Err(e) => return Err(format!("NEMO-AI-604 读取 AI 响应失败：{e}")),
            };
            let parsed: Value = match serde_json::from_str(&raw) {
                Ok(v) => v,
                Err(_) => return Err("NEMO-AI-604 响应异常：不是合法 JSON".into()),
            };
            // 缺 `data` 不许再 `.unwrap_or_default()` 静默成空列表（会让用户以为「模型列表为空」，
            // 其实是服务端返回了错误结构）—— 报码并报错。
            let Some(arr) = parsed.get("data").and_then(|d| d.as_array()) else {
                return Err("NEMO-AI-604 响应异常：缺少 data 数组".into());
            };
            let mut ids: Vec<String> = arr
                .iter()
                .filter_map(|it| it.get("id").and_then(|v| v.as_str()).map(str::to_string))
                .collect();
            ids.sort();
            Ok(json!({ "models": ids }))
        }
        Err(ureq::Error::Status(code, _)) => {
            Err(format!("NEMO-AI-603 HTTP {code}（检查地址/Key）"))
        }
        Err(e) => Err(transport_err(&e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn join_handles_trailing_slash() {
        assert_eq!(join("https://a.com/v1", "models").unwrap(), "https://a.com/v1/models");
        assert_eq!(join("https://a.com/v1/", "models").unwrap(), "https://a.com/v1/models");
    }

    #[test]
    fn join_rejects_junk() {
        assert!(join("", "models").is_err());
        assert!(join("ftp://a.com", "models").is_err());
    }

    #[test]
    fn join_errors_carry_ai_601_code() {
        let e = join("", "models").unwrap_err();
        assert!(e.starts_with("NEMO-AI-601 "), "{e}");
    }
}
