//! 日志配置解析 —— **唯一入口**，写入逻辑只接受已解析好的 [`LogConfig`]。
//!
//! 为什么要有这一层（而不是在各处 `std::env::var`）：默认值藏在执行逻辑里时，
//! 「为什么这次是 INFO」永远查不出来。这里显式 resolve，并返回一条 warning 让
//! `log::init()` 在写任何别的东西之前先把它落盘（配置错误必须大声）。
//!
//! 环境变量：
//!   * `NEMO_LOG` = ERROR | WARN | INFO | DEBUG | TRACE（大小写不敏感），默认 INFO；
//!   * `NEMO_LEGACY_TICK_LOG=0` 关掉 tick.log 镜像（默认开）。

use super::Level;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogConfig {
    /// 级别门槛：低于它的记录直接掉头（`emit()` 里一个原子读 + 比较）。
    pub level: Level,
    /// 是否把 `legacy_line` 原样镜像到 `tick.log`（兼容旧断言，默认开）。
    pub legacy_tick: bool,
    /// 结构化主日志 `logs/nemo.jsonl`（P0 起固定开）。
    pub jsonl: bool,
    /// 诊断模式（P1 起由设置页写 `prefs.diagMode`）。
    pub diag: bool,
}

/// 解析配置。`env` 传 `|k| std::env::var(k).ok()`，单测可注入假环境。
///
/// 非法值**不 panic**（日志级别拼错不该让人看不了电视），但也**不静默**：
/// 降级成 INFO 并返回一条 warning，由调用方在刷别的东西之前先写。
pub fn resolve(env: impl Fn(&str) -> Option<String>, prefs_diag: bool) -> (LogConfig, Option<String>) {
    const DEFAULT: Level = Level::Info;
    let raw = env("NEMO_LOG");
    let (level, warn) = match raw.as_deref().map(str::trim) {
        None | Some("") => (
            if prefs_diag { Level::Debug } else { DEFAULT },
            None,
        ),
        Some(s) => match Level::parse(s) {
            Some(l) => (l, None),
            // 故意不 panic：但绝不静默 —— 降级 + 大声说一条。
            None => (
                DEFAULT,
                Some(format!(
                    "NEMO_LOG=\"{s}\" 无效（期望 ERROR|WARN|INFO|DEBUG|TRACE）→ 已按 INFO 运行"
                )),
            ),
        },
    };
    let legacy = env("NEMO_LEGACY_TICK_LOG").as_deref() != Some("0");
    (
        LogConfig { level, legacy_tick: legacy, jsonl: true, diag: prefs_diag },
        warn,
    )
}

/// 读 `native-prefs.json` 里的 `diagMode`（设置页写入的布尔）。
///
/// 为什么在这里自己读文件而不是走 `prefs::get(app, …)`：`log::init()` 早于
/// `tauri::Builder`，拿不到 `AppHandle`；`prefs.rs` 的缓存又要 app。文件很小（<4KB），
/// 启动时读一次，读不到/坏 JSON 一律按「未开诊断模式」——不 panic、不阻塞。
pub fn read_diag_pref(dir: &std::path::Path) -> bool {
    let p = dir.join("native-prefs.json");
    let Ok(text) = std::fs::read_to_string(p) else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("diagMode").and_then(|x| x.as_bool()))
        .unwrap_or(false)
}

/// 数据根目录的**回退**算法（与 `paths::data_root` 同一套规则）。
///
/// 为什么需要它：`log::init()` 必须早于 `tauri::Builder`（崩溃 hook 要在窗口之前装好），
/// 而 `paths::data_root(app)` 要 `AppHandle` —— 那时还拿不到。所以先按环境变量拼出
/// 同一个路径，`setup()` 里再用 `app.path().app_data_dir()` 校正一次
/// （`log::set_data_root`，不一致时以 app_data_dir 为准）。
///
/// 不改 `paths.rs`：不往那边塞全局变量（清单里点名的坑）。
pub fn data_dir() -> PathBuf {
    let bundle = "top.wusi321.nemo";
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            return home.join("Library").join("Application Support").join(bundle);
        }
    } else if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            return appdata.join(bundle);
        }
    } else {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
        if let Some(base) = base {
            return base.join(bundle);
        }
    }
    // 极端情况（没有 HOME）：退临时目录 —— 宁可日志落得偏，也不要 panic。
    std::env::temp_dir().join("Nemo")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k: &str| map.get(k).cloned()
    }

    #[test]
    fn default_is_info_with_legacy_on() {
        let (cfg, warn) = resolve(env_of(&[]), false);
        assert_eq!(cfg.level, Level::Info);
        assert!(cfg.legacy_tick);
        assert!(warn.is_none());
    }

    #[test]
    fn parses_levels_case_insensitively() {
        for (raw, want) in [
            ("error", Level::Error),
            ("WARN", Level::Warn),
            (" Debug ", Level::Debug),
            ("TRACE", Level::Trace),
        ] {
            let (cfg, warn) = resolve(env_of(&[("NEMO_LOG", raw)]), false);
            assert_eq!(cfg.level, want, "NEMO_LOG={raw}");
            assert!(warn.is_none(), "合法值不该有 warning");
        }
    }

    /// 拼错不许 panic，但必须降级成 INFO **并且**给出一条 warning（配置错误大声说）。
    #[test]
    fn invalid_level_degrades_with_warning() {
        let (cfg, warn) = resolve(env_of(&[("NEMO_LOG", "verbose")]), false);
        assert_eq!(cfg.level, Level::Info);
        let w = warn.expect("非法值必须给出 warning");
        assert!(w.contains("verbose") && w.contains("INFO"), "warning 里要有实际值：{w}");
    }

    #[test]
    fn legacy_tick_can_be_switched_off() {
        let (cfg, _) = resolve(env_of(&[("NEMO_LEGACY_TICK_LOG", "0")]), false);
        assert!(!cfg.legacy_tick);
        // 除了 "0" 之外的任何值都算开（包括空）
        let (cfg, _) = resolve(env_of(&[("NEMO_LEGACY_TICK_LOG", "0 ")]), false);
        assert!(cfg.legacy_tick);
    }

    #[test]
    fn diag_mode_raises_level_when_env_absent() {
        let (cfg, _) = resolve(env_of(&[]), true);
        assert_eq!(cfg.level, Level::Debug);
        assert!(cfg.diag);
        // 环境变量优先于偏好
        let (cfg, _) = resolve(env_of(&[("NEMO_LOG", "warn")]), true);
        assert_eq!(cfg.level, Level::Warn);
    }

    #[test]
    fn data_dir_ends_with_bundle_id() {
        let d = data_dir();
        assert!(
            d.ends_with("top.wusi321.nemo") || d.ends_with("Nemo"),
            "数据根目录不对：{}",
            d.display()
        );
    }
}
