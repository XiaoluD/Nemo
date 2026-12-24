//! 路径解析：把 Swift 里散落的 `FileManager` 调用收成一处。
//!
//! 三类目录要分清，混淆会出两类事故：
//!   * **root（只读站点）**：打包后在 `Contents/Resources/web`，改不了。
//!   * **overlay（可写覆盖层）**：`~/Library/Application Support/top.wusi321.nemo/playlists`，
//!     静态服务对 `/playlists/*` 先查这里 —— 更新下来的列表才有地方落。
//!   * **recording（录制产物）**：用户可改，默认落在 Movies/小丑鱼（老用户沿用 Movies/摸鱼台 或 Movies/KaiTai）。

use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

/// 应用数据根目录（macOS: ~/Library/Application Support/top.wusi321.nemo）。
pub fn data_root(app: &AppHandle) -> PathBuf {
    if let Ok(dir) = app.path().app_data_dir() {
        return dir;
    }
    // 极端情况下（没有 HOME）退到临时目录，宁可设置存不住也不要 panic。
    std::env::temp_dir().join("Nemo")
}

/// 可写覆盖层：`/playlists/*` 优先从这里读。
pub fn playlists_dir(app: &AppHandle) -> PathBuf {
    let d = data_root(app).join("playlists");
    if let Err(e) = std::fs::create_dir_all(&d) {
        data_dir_unwritable(&d, &e);
    }
    d
}

/// 录制根目录，默认 `~/Movies/小丑鱼`；`rec-dir` 可以把偏好写到 prefs 里。
pub fn recording_root(app: &AppHandle) -> PathBuf {
    let custom = crate::prefs::get(app, "recRootDir")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .filter(|s| !s.is_empty());
    let dir = match custom {
        Some(p) => PathBuf::from(p),
        None => default_recording_root(),
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        data_dir_unwritable(&dir, &e);
    }
    dir
}

/// 建目录失败的唯一出口：ERROR `NEMO-SYS-011`（字段只记 `path_len`，不把用户目录写进日志）。
fn data_dir_unwritable(dir: &Path, e: &std::io::Error) {
    crate::log::error("NEMO-SYS-011", "sys.data_dir.unwritable", format!("创建目录失败：{e}"))
        .subsystem(crate::log::Subsystem::Sys)
        .field("path_len", dir.to_string_lossy().len() as u64)
        .emit();
}

/// 默认录制根目录：改名「小丑鱼 / Nemo」后是 `~/Movies/小丑鱼`。
///
/// 改名兼容（两级）：老版本默认目录 `~/Movies/摸鱼台`（以及更早的 `~/Movies/KaiTai`）
/// 已经存在、而新目录还没建时继续沿用旧目录 —— 否则升级后设置里显示的保存位置一变，
/// 用户会以为以前录的东西「没了」。新装的机器（旧目录都不存在）直接用新名字。
pub fn default_recording_root() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let movies = home.join("Movies");
    let new = movies.join("小丑鱼");
    if new.exists() {
        return new;
    }
    for legacy in ["摸鱼台", "KaiTai"] {
        let old = movies.join(legacy);
        if old.exists() {
            return old;
        }
    }
    new
}

/// 改名接管：把旧 bundle 标识（`top.wusi321.kaitai`）名下的应用数据与 WebView 存储
/// 复制到新标识（`top.wusi321.nemo`）名下。**必须在 `tauri::Builder` 启动、
/// WebView 创建之前调用**（见 `main()` 第一行）。
///
/// 为什么需要：Tauri 的 `app_data_dir()` 与 WKWebView 的 localStorage 都按 bundle 标识落盘。
/// 2026-12 改名「小丑鱼 / Nemo」时 bundle id 从 `top.wusi321.kaitai` 换成 `top.wusi321.nemo`，
/// 不迁的话偏好、自定义源、收藏、观看记录、预约、AI 配置在新版里全部是空的。
///
/// 边界（与 `adopt_legacy_playlists` 同思路）：
///   * 只拷不删：旧目录原样保留，回退到旧版不受影响；
///   * 只补新目录里还没有的文件，不覆盖新版已经写下的数据；
///   * WebKit 目录只在新目录还没有 WebsiteData 时整体复制，避免半新半旧；
///   * 任何一步失败都不影响启动（只在 stderr 留一行）。
/// 返回值：`(行文本, 错误码)`。`None` = 普通 INFO 行（`[paths] 已接管…`）；
/// `Some("NEMO-SYS-016")` = 接管过程有失败（目录在但一个文件都没能读/写）。
/// 调用方（`main()`）在 `log::init()` 之后统一落盘（这里 emit 会被「写线程还没起」丢掉）。
pub fn adopt_legacy_data_home() -> Vec<(String, Option<&'static str>)> {
    let mut notes: Vec<(String, Option<&'static str>)> = Vec::new();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return notes;
    };
    let old_data = home
        .join("Library")
        .join("Application Support")
        .join("top.wusi321.kaitai");
    let new_data = home
        .join("Library")
        .join("Application Support")
        .join("top.wusi321.nemo");
    if old_data.is_dir() {
        let marker = new_data.join(".legacy-adopted-nemo");
        if !marker.exists() {
            let (n, had_err) = copy_missing_tree(&old_data, &new_data);
            if n > 0 {
                let _ = std::fs::write(
                    &marker,
                    format!("copied {n} files from {}\n", old_data.display()),
                );
                notes.push((
                    format!(
                        "[paths] 已接管旧版应用数据 {n} 个文件（源：{}）",
                        old_data.display()
                    ),
                    None,
                ));
            } else if had_err {
                notes.push((
                    "[paths] 旧版应用数据接管失败（源不可读或目标不可写），旧数据保持原样".to_string(),
                    Some("NEMO-SYS-016"),
                ));
            }
        }
    }
    let old_webkit = home.join("Library").join("WebKit").join("top.wusi321.kaitai");
    let new_webkit = home.join("Library").join("WebKit").join("top.wusi321.nemo");
    // 新 WebKit 目录可能已被系统提前建出空壳，所以判据看 WebsiteData 在不在。
    if old_webkit.is_dir() && !new_webkit.join("WebsiteData").exists() {
        let (n, had_err) = copy_missing_tree(&old_webkit, &new_webkit);
        if n > 0 {
            notes.push((
                format!(
                    "[paths] 已接管旧版 WebView 存储 {n} 个文件（源：{}）",
                    old_webkit.display()
                ),
                None,
            ));
        } else if had_err {
            notes.push((
                "[paths] 旧版 WebView 存储接管失败（源不可读或目标不可写）".to_string(),
                Some("NEMO-SYS-016"),
            ));
        }
    }
    notes
}

/// 递归复制 `src` 到 `dst`：只补 `dst` 里不存在的文件（已有的一律不覆盖）。
/// 返回 `(复制个数, 是否有读/建目录失败)`。
fn copy_missing_tree(src: &Path, dst: &Path) -> (usize, bool) {
    let mut had_err = false;
    let ok_rd = std::fs::read_dir(src);
    let rd = match ok_rd {
        Ok(rd) => rd,
        Err(_) => {
            crate::log::warn_code("NEMO-SYS-016", "paths.legacy_adopt.failed", "读取旧数据目录失败")
                .subsystem(crate::log::Subsystem::Sys)
                .field("path_len", src.to_string_lossy().len() as u64)
                .emit();
            return (0, true);
        }
    };
    if let Err(e) = std::fs::create_dir_all(dst) {
        data_dir_unwritable(dst, &e);
        had_err = true;
    }
    let mut n = 0usize;
    for e in rd.flatten() {
        let p = e.path();
        let target = dst.join(e.file_name());
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                let (m, err) = copy_missing_tree(&p, &target);
                n += m;
                had_err |= err;
            }
            Ok(t) if t.is_file() => {
                if !target.exists() && std::fs::copy(&p, &target).is_ok() {
                    n += 1;
                }
            }
            _ => {}
        }
    }
    (n, had_err)
}

/// 站点根目录。开发态是仓库里的 `web/`，打包后是 `Contents/Resources/web`。
///
/// 判据用「有没有 index.html」而不是「是不是 debug 构建」：`cargo run` 与
/// `tauri build` 的产物都要能自己找到站点，且仓库里跑 `cargo run` 时
/// 不能去读资源目录（那里还没有东西）。
pub fn web_root(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("web"));
        candidates.push(res.join("_up_").join("web"));
    }
    // 开发态：CARGO_MANIFEST_DIR = src-tauri，站点在兄弟目录 web/
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("web"));
            candidates.push(dir.join("../../../web"));
        }
    }

    for c in candidates.iter() {
        if c.join("index.html").is_file() {
            return c.canonicalize().unwrap_or_else(|_| c.clone());
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web")
}

/// 静态服务不许跳出根目录：拒绝 `..`、拒绝绝对路径注入。
pub fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.contains("..") || rel.contains('\0') {
        return None;
    }
    let trimmed = rel.trim_start_matches('/');
    let p = root.join(trimmed);
    if p.starts_with(root) {
        Some(p)
    } else {
        None
    }
}

/// 一次性接管 Swift 版（Tauri 迁移之前）的用户数据。
///
/// 为什么需要：Swift 版把用户数据写在 `~/Library/Application Support/IPTVWeb/playlists`，
/// Tauri 版按 bundle 标识走 `app_data_dir()` → `…/top.wusi321.nemo/playlists`。
/// 目录一换，**自定义源、收藏、历史、设置在新版里就全部「凭空消失」**——用户看到的
/// 是「我的源没了、收藏没了」，而不是「换了个外壳」（2026-12-13 实锤：旧目录里躺着
/// 3 个自定义源 + 6KB 偏好，新目录只有 1.6KB）。
///
/// 边界（刻意收窄）：
///   * 只在**新目录还没有任何用户数据**时动手（判据：没有 user-prefs.json 且没有
///     sources-local.json）。用户已经在新版里用起来了就不覆盖、不合并 —— 合并两份
///     收藏/历史必然扯出「谁覆盖谁」的问题，不如不碰。
///   * 只拷不删：旧目录原样保留，用户回退到 Swift 版不受影响。
///   * 有任何一步失败都不影响启动（返回值只用于落一行日志）。
pub fn adopt_legacy_playlists(app: &AppHandle) -> Option<String> {
    let dst = playlists_dir(app);
    // 接管过就留个记号：用户后来把源全删了，不该在下次启动时又冒出来。
    let marker = dst.join(".legacy-adopted");
    if marker.exists() {
        return None;
    }
    if dst.join("user-prefs.json").exists() || dst.join("sources-local.json").exists() {
        let _ = std::fs::write(&marker, "skipped: 新目录已有用户数据\n");
        return None;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let src = home
        .join("Library")
        .join("Application Support")
        .join("IPTVWeb")
        .join("playlists");
    let entries = std::fs::read_dir(&src).ok()?;

    let mut copied = 0usize;
    for e in entries.flatten() {
        let p = e.path();
        // 只认这三类：偏好快照、源元数据、清单本体。其它东西（日志/临时文件）不要。
        let name = match p.file_name().and_then(|s| s.to_str()) {
            Some(n) => n,
            None => continue,
        };
        let wanted = name == "user-prefs.json"
            || name == "sources-local.json"
            || (name.starts_with("custom-") && name.ends_with(".m3u"))
            // Swift 版落盘的自定义清单叫 kaitai-*.m3u：这是旧文件在磁盘上的真实名字，不能跟着改名。
            || (name.starts_with("kaitai-") && name.ends_with(".m3u"));
        if !wanted {
            continue;
        }
        if !p.is_file() {
            continue;
        }
        if std::fs::copy(&p, dst.join(name)).is_ok() {
            copied += 1;
        }
    }
    if copied == 0 {
        return None;
    }
    let _ = std::fs::write(&marker, format!("adopted {copied} files from {}\n", src.display()));
    Some(format!("[paths] 已接管 Swift 版用户数据 {copied} 个文件（源：{}）", src.display()))
}
