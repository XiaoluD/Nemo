//! 结构化错误 `NemoError`：把「码 + 细节 + 上下文」从归码点一路带到 IPC 边界。
//!
//! 三条规矩（README §6.3）：
//!   1. **归码点只报一次**：首次 `report_once()` 按码表级别落一条日志（带 `code` + `event_id`），
//!      重复调用降级成一条 DEBUG（`sys.error.duplicate`）—— 防「一个故障三条 ERROR」；
//!   2. **对用户只回原样的中文串**：`From<NemoError> for String` 给回 `detail`，
//!      `Result<Value, String>` 的 IPC 契约不变（53 个 js 文件的 `.catch(e => toast('失败：' + e))` 照旧）；
//!   3. **结构化字段走旁路**：`emit_ui()` 发 `nemo-err` 事件给网页错误卡
//!      （`{code, message, retryable, nextStep, eventId, action}`）。
//!
//! `event_id` 在构造时就分配好 —— 日志行与 `nemo-err` 里的 `eventId` **必须是同一个值**，
//! 否则用户报「事件 ID 8f3a1c」在日志里查不到（B4 的判据）。

use super::error_codes::{self, ErrorDef};
use super::{Level, LogRecord};
use serde_json::{Map, Value};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter};

/// 给界面看的「用户可见面」（只含码 + 文案 + 下一步 + 是否可重试，**不含 detail**）。
#[derive(Debug, Clone)]
pub struct UserFacing {
    pub code: &'static str,
    pub title: &'static str,
    pub why: &'static str,
    pub next_step: &'static str,
    pub retryable: bool,
}

pub struct NemoError {
    /// 归码：唯一的语义来源（`error_codes.rs` 里的常量）
    pub def: &'static ErrorDef,
    /// 技术细节 / 原中文错误串（**进日志、也原样回 IPC**；脱敏由写盘路径统一做）
    pub detail: String,
    /// 错误链（打 DEBUG 用）
    pub source: Option<Box<dyn std::error::Error + Send + Sync>>,
    /// 附带的 `fields`（url 长度 / seq / key …）；键名要过 schema（小写下划线）
    pub context: Map<String, Value>,
    /// 报障事件 ID（6 位 hex，与日志行同值）
    pub event_id: String,
    /// `tick.log` 镜像原文（`report_once` 落盘时一并写；没有就只在 jsonl 里）
    pub legacy_line: Option<String>,
    /// 一次用户操作的串联 id（`op_` + 6 hex）：同一次播放的日志行共用它
    pub op_id: Option<String>,
    /// 是否已经报过（只报一次）
    shown: AtomicBool,
}

impl NemoError {
    /// 归码构造。`detail` 是原中文错误串（对用户可见），`event_id` 在这里分配。
    pub fn new(def: &'static ErrorDef, detail: impl Into<String>) -> NemoError {
        NemoError {
            def,
            detail: detail.into(),
            source: None,
            context: Map::new(),
            event_id: super::next_event_id(),
            legacy_line: None,
            op_id: None,
            shown: AtomicBool::new(false),
        }
    }

    /// 按码字符串构造（查表；查不到落 `NEMO-SYS-001`）。
    pub fn by_code(code: &str, detail: impl Into<String>) -> NemoError {
        NemoError::new(error_codes::lookup(code), detail)
    }

    pub fn code(&self) -> &'static str {
        self.def.code
    }

    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// 附一个结构化字段（进日志 `fields`，**不进** `nemo-err`）。
    pub fn ctx(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.context.insert(key.to_string(), value.into());
        self
    }

    /// 挂错误链（只进 DEBUG，不改变对外文案）。
    pub fn with_source<E>(mut self, e: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        self.source = Some(Box::new(e));
        self
    }

    /// 附 `tick.log` 镜像原文：老格式行文本由调用方给（**一个字不改**，兼容旧断言）。
    pub fn legacy_line(mut self, line: impl Into<String>) -> Self {
        self.legacy_line = Some(line.into());
        self
    }

    /// 串起 op：同一次用户操作的多行日志共用一个 `op_id`（`op_` + 6 hex）。
    pub fn op(mut self, op_id: Option<&str>) -> Self {
        if let Some(o) = op_id {
            if !o.is_empty() {
                self.op_id = Some(o.to_string());
            }
        }
        self
    }

    /// 用户可见面（读码表，不读 detail）。
    pub fn user(&self) -> UserFacing {
        let (title, why) = split_title_why(self.def.user_msg);
        UserFacing {
            code: self.def.code,
            title,
            why,
            next_step: error_codes::next_step_of(self.def),
            retryable: self.def.retryable,
        }
    }

    /// 是否已经报过（测试用）。
    pub fn is_shown(&self) -> bool {
        self.shown.load(Ordering::SeqCst)
    }

    /// root cause 报一次：首次按码表级别落日志（带 code + 与 `nemo-err` 同值的 event_id），
    /// 重复调用只落一条 DEBUG（`sys.error.duplicate`）。**不向界面发事件**（那是 `emit_ui`）。
    ///
    /// **不拿 AppHandle**：调用方（`mpv` 失败点、单测）不一定有——落盘本来就不需要它。
    pub fn report_once(&self) {
        if self.shown.swap(true, Ordering::SeqCst) {
            LogRecord::new(
                Level::Debug,
                self.def.subsystem,
                "sys.error.duplicate",
                format!("同一错误已报过，不再重复记：{}", self.def.code),
            )
            .field("code", self.def.code)
            .field("event_id", self.event_id.clone())
            .emit();
            return;
        }
        let msg = if self.detail.trim().is_empty() { self.def.user_msg } else { self.detail.as_str() };
        let mut rec = LogRecord::new(self.def.level, self.def.subsystem, self.def.event, msg);
        rec.code = Some(self.def.code.to_string());
        rec.event_id = Some(self.event_id.clone());
        rec.op_id = self.op_id.clone();
        rec.legacy_line = self.legacy_line.clone();
        for (k, v) in &self.context {
            rec = rec.field(k, v.clone());
        }
        if let Some(src) = &self.source {
            rec = rec.field("cause", src.to_string());
        }
        rec.emit();
    }

    /// 报障卡载荷（`nemo-err` 的六个键）：`{code, message, retryable, nextStep, eventId, action}`。
    ///
    /// 单独暴露成纯函数是为了能**不起 Tauri 应用**就断言它（T4：`eventId` 必须与日志那条
    /// `event_id` 同值 —— 用户抄的码在日志里查不到 = 报障白抄）。
    pub fn ui_payload(&self, action: &str) -> Value {
        serde_json::json!({
            "code": self.def.code,
            "message": self.detail,
            "retryable": self.def.retryable,
            "nextStep": error_codes::next_step_of(self.def),
            "eventId": self.event_id,
            "action": action,
        })
    }

    /// 旁路给网页错误卡：`emit("nemo-err", ui_payload(action))`。
    /// **不再打 ERROR**（日志已在 `report_once` 里落过）。
    pub fn emit_ui(&self, app: &AppHandle, action: &str) {
        let _ = app.emit("nemo-err", self.ui_payload(action)); // log:ok 前端未监听时无副作用（错误已按级别落盘）
    }

    /// IPC 边界一步到位：报一次 + 发 `nemo-err` + 转回原中文串（`Result<_, String>` 契约）。
    pub fn into_ipc(self, app: &AppHandle, action: &str) -> String {
        self.report_once();
        self.emit_ui(app, action);
        self.detail
    }
}

/// `NEMO-MPV-101` 的用户文案 → `(title, why)`：有 `——` 就拆，没有就整句当 title。
fn split_title_why(user_msg: &str) -> (&str, &str) {
    match user_msg.split_once("——") {
        Some((a, b)) => (a.trim(), b.trim()),
        None => (user_msg.trim(), ""),
    }
}

impl fmt::Display for NemoError {
    /// 只打 `detail` —— 这就是 `Err(String)` 契约里的那句中中文人话。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl fmt::Debug for NemoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NemoError")
            .field("code", &self.def.code)
            .field("event_id", &self.event_id)
            .field("detail", &self.detail)
            .finish()
    }
}

impl std::error::Error for NemoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref().map(|e| e as &(dyn std::error::Error + 'static))
    }
}

/// 最外层转回 IPC 契约：`Err(NemoError)` → `Err(String)`，内容与迁移前逐字一致。
impl From<NemoError> for String {
    fn from(e: NemoError) -> String {
        e.detail
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::error_codes;

    #[test]
    fn detail_is_the_ipc_string_not_the_user_copy() {
        let e = NemoError::new(&error_codes::REC_401, "录制仅内嵌版可用");
        assert_eq!(String::from(e), "录制仅内嵌版可用");
    }

    #[test]
    fn event_id_is_six_hex_and_stable_across_calls() {
        let e = NemoError::new(&error_codes::MPV_101, "这个台 15 秒没出画面");
        assert_eq!(e.event_id().len(), 6);
        assert!(e.event_id().bytes().all(|b| b.is_ascii_hexdigit()));
        let first = e.event_id().to_string();
        // Display 不带码不带 id；event_id 不因重复读而变化
        assert_eq!(e.to_string(), "这个台 15 秒没出画面");
        assert_eq!(e.event_id(), first);
    }

    #[test]
    fn user_facing_splits_title_and_why() {
        let e = NemoError::new(&error_codes::MPV_101, "x");
        let u = e.user();
        assert_eq!(u.code, "NEMO-MPV-101");
        assert_eq!(u.title, "这个台 15 秒没出画面");
        assert_eq!(u.why, "源站可能已下线、限速，或线路拥堵");
        assert!(u.retryable);
        assert_eq!(u.next_step, "重试 · 换台 · 用外部播放器打开");
        // 没有 —— 的条：整句当 title，why 空
        let e2 = NemoError::new(&error_codes::REC_404, "任务不存在");
        assert_eq!(e2.user().why, "");
        assert_eq!(e2.user().title, "这个录制任务已经不在了");
    }

    #[test]
    fn by_code_falls_back_to_sys_001() {
        assert_eq!(NemoError::by_code("NEMO-NOPE-999", "x").code(), "NEMO-SYS-001");
        assert_eq!(NemoError::by_code("NEMO-MPV-101", "x").code(), "NEMO-MPV-101");
    }

    #[test]
    fn ctx_attaches_fields_without_touching_detail() {
        let e = NemoError::new(&error_codes::MPV_109, "set_option 失败").ctx("key", "scale");
        assert_eq!(e.context.get("key").and_then(|v| v.as_str()), Some("scale"));
        assert_eq!(e.detail, "set_option 失败");
    }

    /// 报障卡的六个键 + 「`eventId` 与日志那条 `event_id` 同值」（B4 判据）。
    #[test]
    fn ui_payload_has_six_keys_with_the_same_event_id_as_the_log_line() {
        let _g = crate::log::tests::capture_guard();
        let _ = crate::log::tests::capture(); // log:ok 取走并清空采集夹具
        let e = NemoError::new(&error_codes::MPV_101, "15 秒内没有出画面")
            .op(Some("op_00a1b2"))
            .legacy_line("[mpv] loadfile 后 15 秒没有首帧（load_seq=3），报失败但不掐流")
            .ctx("load_seq", 3u64);
        e.report_once();
        let recs = crate::log::tests::capture();
        let rec = recs
            .iter()
            .find(|r| r.code.as_deref() == Some("NEMO-MPV-101"))
            .expect("report_once 必须落一条带码记录");
        assert_eq!(rec.event, "mpv.loadfile.timeout");
        assert_eq!(rec.level, Level::Error);
        assert_eq!(rec.op_id.as_deref(), Some("op_00a1b2"));
        assert!(rec.legacy_line.as_deref().unwrap_or("").contains("15 秒没有首帧"));
        let payload = e.ui_payload("mpv:play");
        let obj = payload.as_object().expect("载荷必须是对象");
        assert_eq!(obj.len(), 6, "nemo-err 必须正好六键：{payload}");
        for k in ["code", "message", "retryable", "nextStep", "eventId", "action"] {
            assert!(obj.contains_key(k), "缺键 {k}：{payload}");
        }
        assert_eq!(payload["eventId"], rec.event_id.clone().unwrap());
        assert_eq!(payload["code"], "NEMO-MPV-101");
        assert_eq!(payload["action"], "mpv:play");
        // 再报一次：不再落 ERROR（只报一次），event_id 不变
        e.report_once();
        assert!(crate::log::tests::capture()
            .iter()
            .all(|r| r.code.as_deref() != Some("NEMO-MPV-101")));
    }
}
