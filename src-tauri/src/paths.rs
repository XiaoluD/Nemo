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
    // Windows（P2）：macOS 没有 `~/Movies`。默认 `%USERPROFILE%\Videos\小丑鱼`；
    // 系统没有 Videos（被重定向/精简镜像）时退到 `%LOCALAPPDATA%\Nemo\recordings`。
    // 改名兼容同 macOS：Videos 下已有 摸鱼台 / KaiTai 而新目录不存在时沿用旧目录。
    #[cfg(windows)]
    {
        if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            let videos = home.join("Videos");
            let new = videos.join("小丑鱼");
            if new.exists() {
                return new;
            }
            for legacy in ["摸鱼台", "KaiTai"] {
                let old = videos.join(legacy);
                if old.exists() {
                    return old;
                }
            }
            if videos.is_dir() {
                return new;
            }
        }
        if let Some(la) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(la).join("Nemo").join("recordings");
        }
        return std::env::temp_dir().join("Nemo-recordings");
    }
    #[cfg(not(windows))]
    {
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
///
/// Windows 上比 POSIX 多一层口子，词法检查必须一起堵上（见 `win_rel_is_plain`）：
/// 反斜杠、盘符、UNC、NTFS 备用数据流、保留设备名、结尾点/空格；命中的路径还会
/// 规范化后再比一次前缀，防目录联接（junction）/符号链接把人带出根目录。
pub fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.contains("..") || rel.contains('\0') {
        return None;
    }
    #[cfg(windows)]
    if !win_rel_is_plain(rel) {
        return None;
    }
    let trimmed = rel.trim_start_matches('/');
    let p = root.join(trimmed);
    if !p.starts_with(root) {
        return None;
    }
    // 软链接 / junction 逃逸：纯词法拦不住「web 里放一个指向 C:\Windows 的 junction，
    // 再请求 /link/win.ini」。存在就规范化后再比一次前缀（不存在时留给上层 404）。
    #[cfg(windows)]
    if let (Ok(cr), Ok(cp)) = (root.canonicalize(), p.canonicalize()) {
        if !cp.starts_with(&cr) {
            return None;
        }
    }
    Some(p)
}

/// Windows 相对路径白名单：只放行普通相对路径段。规则与理由：
///   * `\`：反斜杠分隔符 —— 同时挡掉 `\\?\` 长路径前缀、UNC `\\server\share`、`\Windows`；
///   * `:`：盘符相对路径 `C:foo` 与 NTFS 备用数据流 `file.txt:stream`；
///   * 以 `.` 或空格结尾的段：Win32 会静默去掉结尾的点和空格，`foo.` 就是 `foo`，
///     `.. ` 这类还能借它绕过上面那条 `..` 检查；
///   * 保留设备名：CON / PRN / AUX / NUL / COM0-9 / LPT0-9，带扩展名（`CON.txt`）同样保留。
#[cfg(windows)]
fn win_rel_is_plain(rel: &str) -> bool {
    if rel.contains('\\') || rel.contains(':') || rel.starts_with("//") {
        return false;
    }
    for seg in rel.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return false;
        }
        // 设备名看第一个点之前的部分：`CON.txt` 与 `CON` 是同一个设备
        let stem = seg.split('.').next().unwrap_or(seg);
        let up = stem.trim_end_matches(' ').to_ascii_uppercase();
        let reserved = matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((up.starts_with("COM") || up.starts_with("LPT"))
                && up.len() == 4
                && matches!(up.as_bytes()[3], b'0'..=b'9'));
        if reserved {
            return false;
        }
    }
    true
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
    let src = legacy_playlists_src()?;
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

/// 旧版用户数据（playlists 那层）的来源目录。
#[cfg(target_os = "macos")]
fn legacy_playlists_src() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(
        home.join("Library")
            .join("Application Support")
            .join("IPTVWeb")
            .join("playlists"),
    )
}

/// Windows（P2）：旧 Windows 壳（v1.9.7 / windows-app/KaiTai，WebView2 + WinForms）
/// 把清单存在 **exe 旁 `web/playlists`**（见 `MainForm.cs` 的 `case "save"`）。
/// 开发态 exe 在 `target/debug`，`../../../web/playlists` 才是仓库的 web/playlists；
/// 安装态 exe 旁的 `web/playlists` … 注意安装后 `<exe 旁>/web` 是**只读站点根**，
/// 从它里面拷只会命中「旧壳留在同一目录」的情况，新目录（overlay）是 APPDATA，不会相等。
#[cfg(windows)]
fn legacy_playlists_src() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let mut cands = vec![dir.join("web").join("playlists")];
    cands.push(dir.join("../../../web/playlists"));
    // 旧壳也可能装在上级目录（比如 Program Files\KaiTai，数据被重定向到 VirtualStore 时
    // 不在这里处理）。只认实际存在且有内容的目录。
    cands
        .into_iter()
        .find(|p| p.is_dir() && std::fs::read_dir(p).map(|mut it| it.next().is_some()).unwrap_or(false))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn legacy_playlists_src() -> Option<PathBuf> {
    None
}

/// Windows（P2）：接管旧 Windows 壳（WinForms + WebView2）的 WebView2 存储。
///
/// 旧壳用 `EnsureCoreWebView2Async()`（不指定 userDataFolder）→ 存储落在 exe 旁的
/// `<exe名>.exe.WebView2\EBWebView`（exe 目录不可写时退到 `%LOCALAPPDATA%\<exe名>.exe.WebView2`）。
/// 新壳（Tauri/wry）的存储是 `%LOCALAPPDATA%\top.wusi321.nemo\EBWebView`。
/// 两处 origin 都是 `http://127.0.0.1:<端口>` —— 只要端口沿用 39107，拷贝 Local Storage
/// 就能把设置/收藏/历史带过来。所以**必须在 WebView 创建之前**调（与 mac 的
/// `adopt_legacy_data_home` 同一时机、同一约束）。
///
/// 边界：只在新目录还没有 EBWebView 整目录时动手（一旦新壳跑起来就有自己的壳了，
/// 半新半旧必出事）；只拷 `Default\Local Storage` 这一块（设置全在这），只拷不删；
/// 无论成败都写 marker，失败只在 stderr 留痕，不影响启动。
#[cfg(windows)]
pub fn adopt_legacy_win_shell() -> Vec<String> {
    let mut notes = Vec::new();
    let Some(la) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return notes;
    };
    let new_base = la.join("top.wusi321.nemo");
    let marker = new_base.join(".legacy-adopted-win");
    if marker.exists() || new_base.join("EBWebView").exists() {
        return notes;
    }
    let Some(exe) = std::env::current_exe().ok() else { return notes };
    let Some(dir) = exe.parent() else { return notes };
    let name = exe
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // WebView2 默认数据目录名 = "<exe 文件名>.WebView2"（含 .exe 后缀）
    let mut cands: Vec<PathBuf> = Vec::new();
    if !name.is_empty() {
        cands.push(dir.join(format!("{name}.WebView2")));
        cands.push(la.join(format!("{name}.WebView2")));
    }
    // 旧壳可执行名不一定等于现在的名字（KaiTai.exe / 摸鱼台.exe）都试一遍
    for old in ["KaiTai.exe.WebView2", "nemo.exe.WebView2"] {
        cands.push(dir.join(old));
        cands.push(la.join(old));
    }
    let Some(old_base) = cands.into_iter().find(|p| p.join("EBWebView").is_dir()) else {
        return notes;
    };
    let src = old_base.join("EBWebView").join("Default").join("Local Storage");
    if !src.is_dir() {
        return notes;
    }
    let dst = new_base.join("EBWebView").join("Default").join("Local Storage");
    let (n, had_err) = copy_missing_tree(&src, &dst);
    let _ = std::fs::create_dir_all(&new_base);
    let _ = std::fs::write(
        &marker,
        format!("copied {n} files from {}\n", src.display()),
    );
    if n > 0 {
        notes.push(format!(
            "[paths] 已接管旧 Windows 壳的 WebView2 存储 {n} 个文件（源：{}）",
            old_base.display()
        ));
    } else if had_err {
        notes.push(
            "[paths] 旧 Windows 壳 WebView2 存储接管失败（源不可读或目标不可写），旧数据保持原样"
                .to_string(),
        );
    }
    notes
}

#[cfg(not(windows))]
pub fn adopt_legacy_win_shell() -> Vec<String> {
    Vec::new()
}

#[cfg(all(test, windows))]
mod win_tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from(r"C:\app\web")
    }

    #[test]
    fn safe_join_accepts_normal_relative_paths() {
        assert!(safe_join(&root(), "/index.html").is_some());
        assert!(safe_join(&root(), "js/app.js").is_some());
        assert!(safe_join(&root(), "/playlists/张三.m3u").is_some());
        assert!(safe_join(&root(), "a/b/c.css").is_some());
    }

    #[test]
    fn safe_join_rejects_traversal_and_injection() {
        for bad in [
            "/../secret",
            "..\\..\\Windows\\win.ini",
            "js/../../x",
            "/C:/Windows/win.ini",
            "C:foo.txt",
            "\\\\server\\share\\x",
            "//server/share/x",
            // NTFS 备用数据流
            "js/app.js:stream",
            "/index.html::$DATA",
            // 保留设备名
            "CON",
            "/nul",
            "js/COM1.txt",
            "aux.js",
            "LPT9",
            "prn",
            "com0",
            // 结尾点 / 空格（Win32 会静默剥离）
            "index.html.",
            "/js /app.js",
            "file.txt. ",
            "js/file. ",
            "a./b",
            "\u{0000}",
        ] {
            assert!(safe_join(&root(), bad).is_none(), "应拒绝: {bad:?}");
        }
    }

    #[test]
    fn safe_join_allows_names_that_merely_contain_reserved_words() {
        assert!(safe_join(&root(), "js/console.js").is_some());
        assert!(safe_join(&root(), "js/com10.js").is_some());
        assert!(safe_join(&root(), "js/aux-panel.js").is_some());
    }

    #[test]
    fn default_recording_root_is_under_userprofile_videos() {
        // 真实环境变量依赖：只断言形状（含 Videos 或 LOCALAPPDATA 回退），不写盘
        let p = default_recording_root();
        let s = p.to_string_lossy().to_lowercase();
        assert!(
            s.contains("videos") || s.contains("appdata") || s.contains("nemo-recordings"),
            "意外的录制根目录: {}",
            p.display()
        );
    }
}
