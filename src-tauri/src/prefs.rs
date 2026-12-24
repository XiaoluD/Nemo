//! 原生侧偏好：只存网页层拿不到/不该管的那几项（录制目录、窗口几何）。
//!
//! 网页的设置全在 localStorage，**不要**往这里搬 —— 那份数据的所有权是网页的，
//! 两边各存一份就会出现「导出的配置文件和应用行为不一致」。
//!
//! 落盘位置：`<data_root>/native-prefs.json`。用户更新应用不碰这个目录。

use once_cell::sync::Lazy;
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::AppHandle;

static CACHE: Lazy<Mutex<Option<(PathBuf, Map<String, Value>)>>> = Lazy::new(|| Mutex::new(None));

fn file_path(app: &AppHandle) -> PathBuf {
    crate::paths::data_root(app).join("native-prefs.json")
}

fn with_map<T>(app: &AppHandle, f: impl FnOnce(&mut Map<String, Value>) -> T) -> T {
    let path = file_path(app);
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    // 缓存（路径, 内容）一起换：只有一个 app 实例，但测试里会换目录
    let need_load = match guard.as_ref() {
        Some((p, _)) => p != &path,
        None => true,
    };
    if need_load {
        // P1-6：主文件损坏时从 .bak 恢复（坏文件改名 .corrupt-* 留档），不再当空覆盖
        let loaded: Option<Value> = crate::fsutil::load_json::<Value>(&path).0;
        let map = loaded.and_then(|v| v.as_object().cloned()).unwrap_or_default();
        *guard = Some((path, map));
    }
    let (_, map) = guard.as_mut().expect("刚写入");
    f(map)
}

fn flush(app: &AppHandle) {
    let path = file_path(app);
    let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, map)) = guard.as_ref() {
        if let Ok(s) = serde_json::to_string_pretty(map) {
            // P1-6：temp+fsync+rename，覆盖前留 .bak
            if let Err(e) = crate::fsutil::atomic_write(&path, s.as_bytes()) {
                eprintln!("[prefs] 写 native-prefs.json 失败：{e}");
            }
        }
    }
}

pub fn get(app: &AppHandle, key: &str) -> Option<Value> {
    with_map(app, |m| m.get(key).cloned())
}

pub fn set(app: &AppHandle, key: &str, value: Value) {
    with_map(app, |m| {
        m.insert(key.to_string(), value);
    });
    flush(app);
}

pub fn remove(app: &AppHandle, key: &str) {
    with_map(app, |m| {
        m.remove(key);
    });
    flush(app);
}

/// 空串按「清除」处理 —— 网页发 `path: ""` 表示恢复默认（与原 `rec-dir` 语义一致）。
pub fn set_or_clear(app: &AppHandle, key: &str, value: &str) {
    if value.is_empty() {
        remove(app, key);
    } else {
        set(app, key, Value::String(value.to_string()));
    }
}
