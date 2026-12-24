//! 小文件的原子落盘 + 损坏恢复（P1-6）。
//!
//! 为什么需要：`recordings.json` / `native-prefs.json` 原来是 `fs::write` 直写 ——
//! 写一半崩溃或断电就是截断的 JSON，下次启动 `serde_json::from_str` 失败被当成空，
//! 随即又被下一次写入覆盖：**已有任务凭空消失，且没有任何痕迹**。
//!
//! 现在的做法三步：
//!   1. 写同目录临时文件 → `sync_all` → `rename` 覆盖（rename 在同一文件系统上是原子的）；
//!   2. 覆盖前把旧内容拷一份 `.bak`（只用来兜底读，写失败不影响主流程）；
//!   3. 读的时候主文件解析失败 → 坏文件改名 `.corrupt-<ms>` 留档 → 退 `.bak` 再解析；
//!      两个都坏才当空 —— 而且坏文件永远留着，绝不悄悄覆盖。
//!
//! 边界：前两组只给小 JSON 状态文件用（几 KB 级）；`finalize_part` 给录制产物
//! （GB 级视频）用——它不做 `.bak`、不读回，只负责「临时名 → 正式名」的最后一步。

use serde::de::DeserializeOwned;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// 在文件名后追加后缀（`recordings.json` + `.bak` → `recordings.json.bak`）。
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(|s| s.to_os_string()).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

pub fn bak_path(path: &Path) -> PathBuf {
    sibling(path, ".bak")
}

fn tmp_path(path: &Path) -> PathBuf {
    // 带 pid：同目录两个进程同时写（理论上单实例，但测试会并发跑）不会互相覆盖临时文件
    sibling(path, &format!(".tmp.{}", std::process::id()))
}

/// 原子写文件：临时文件 → fsync → rename。覆盖前旧内容留一份 `.bak`。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // 备份旧文件：只影响恢复质量，失败不阻断本次写入
    if path.is_file() {
        let _ = fs::copy(path, bak_path(path)); // log:ok .bak 只是兜底，拷贝失败不阻断本次写入（原子写失败会另行返回 Err）
    }
    let tmp = tmp_path(path);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp); // log:ok 清理临时文件失败不改变本次结果：随后已向上返回 rename 的错误
        return Err(e);
    }
    // 目录项落盘（unix）：rename 后在 fsync 目录，崩溃时才不会"文件内容在、名字丢"
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all(); // log:ok 目录 fsync 尽力而为：文件内容已 sync，目录项未落盘不影响正确性
        }
    }
    Ok(())
}

/// 把录制中的 `.part` 收口成正式文件（P1-4）：
///   1. `sync_all` —— 内容真正落盘，而不是停在页缓存里（断电/崩溃不丢已录内容）；
///   2. `rename` 成最终文件名 —— 同目录同文件系统，rename 是原子的，不会出现
///      「半截文件挂着最终名」；
///   3. fsync 目录项 —— 崩溃时不会「内容在、名字丢」。
///
/// `.part` 不存在但正式文件已经在 → 视为已收口（重入安全，返回现有大小）。
pub fn finalize_part(part: &Path, final_path: &Path) -> io::Result<u64> {
    if !part.exists() {
        if final_path.exists() {
            return Ok(fs::metadata(final_path).map(|m| m.len()).unwrap_or(0));
        }
        return Err(io::Error::new(io::ErrorKind::NotFound, "录制临时文件不存在"));
    }
    {
        // macOS 上对只读 fd 调 fsync 可能失败，这里用可写句柄
        let f = fs::OpenOptions::new().read(true).write(true).open(part)?;
        f.sync_all()?;
    }
    if let Some(dir) = final_path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::rename(part, final_path)?;
    #[cfg(unix)]
    if let Some(dir) = final_path.parent() {
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all(); // log:ok 目录 fsync 尽力而为：文件内容已 sync，目录项未落盘不影响正确性
        }
    }
    Ok(fs::metadata(final_path).map(|m| m.len()).unwrap_or(0))
}

/// 值的来源：主文件还是 `.bak`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Primary,
    Backup,
}

/// 读 JSON 并带恢复。返回 `(值, 来源)`：
///   * 主文件解析成功 → `(Some(v), Some(Primary))`
///   * 主文件坏（或只有 .bak）→ 坏主文件改名 `.corrupt-<ms>` 留档 → `(Some(v), Some(Backup))`
///   * 都不行（含本来就不存在）→ `(None, None)`
///
/// 注意：主文件坏掉时**一定会**被改名留档后才返回——即使备份也读不出来；
/// 这样下一次写入不会覆盖掉唯一的现场。
pub fn load_json<T: DeserializeOwned>(path: &Path) -> (Option<T>, Option<Source>) {
    fn parse<T: DeserializeOwned>(p: &Path) -> Option<T> {
        let text = fs::read_to_string(p).ok()?;
        serde_json::from_str::<T>(&text).ok()
    }

    let main_exists = path.is_file();
    if main_exists {
        if let Some(v) = parse::<T>(path) {
            return (Some(v), Some(Source::Primary));
        }
        // 坏主文件留档：文件存在但解析失败
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let corrupt = sibling(path, &format!(".corrupt-{ts}"));
        let _ = fs::rename(path, &corrupt); // log:ok 留档失败由调用方按「主文件仍在」判定并走拒绝写入分支
    }
    if let Some(v) = parse::<T>(&bak_path(path)) {
        return (Some(v), Some(Source::Backup));
    }
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nemo-fsutil-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d); // log:ok 测试清理临时目录
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_write_creates_and_replaces_with_backup() {
        let dir = tmpdir("atomic");
        let p = dir.join("state.json");
        atomic_write(&p, br#"{"n":1}"#).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), r#"{"n":1}"#);
        assert!(!bak_path(&p).exists(), "第一次写没有旧文件，不该有 .bak");

        atomic_write(&p, br#"{"n":2}"#).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), r#"{"n":2}"#);
        assert_eq!(fs::read_to_string(bak_path(&p)).unwrap(), r#"{"n":1}"#, ".bak 应是上一版");
        // 临时文件不残留
        let leftover: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftover.is_empty(), "残留临时文件：{leftover:?}");
        let _ = fs::remove_dir_all(&dir); // log:ok 测试清理临时目录
    }

    #[test]
    fn load_recovers_from_backup_and_keeps_corrupt_evidence() {
        let dir = tmpdir("recover");
        let p = dir.join("state.json");
        atomic_write(&p, br#"{"n":1}"#).unwrap();
        atomic_write(&p, br#"{"n":2}"#).unwrap(); // .bak = {"n":1}
        fs::write(&p, br#"{"n":2"#).unwrap(); // 人为截断主文件

        let (v, src): (Option<Value>, _) = load_json(&p);
        assert_eq!(v.unwrap(), json!({"n": 1}));
        assert_eq!(src, Some(Source::Backup));
        assert!(!p.exists(), "坏主文件应被改名留档，而不是留着被下次覆盖");
        let corrupt: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
            .collect();
        assert_eq!(corrupt.len(), 1, "应留一份 .corrupt-* 现场");
        let _ = fs::remove_dir_all(&dir); // log:ok 测试清理临时目录
    }

    #[test]
    fn load_without_any_valid_file_is_empty_not_panic() {
        let dir = tmpdir("empty");
        let p = dir.join("none.json");
        let (v, src): (Option<Value>, _) = load_json(&p);
        assert!(v.is_none());
        assert!(src.is_none());

        // 主坏 + 备份也坏 → 空，但两份都还在（主文件已改名 .corrupt）
        fs::write(&p, "not json").unwrap();
        fs::write(bak_path(&p), "also broken").unwrap();
        let (v, src): (Option<Value>, _) = load_json(&p);
        assert!(v.is_none() && src.is_none());
        assert!(bak_path(&p).exists(), ".bak 坏了也要留着");
        let _ = fs::remove_dir_all(&dir); // log:ok 测试清理临时目录
    }

    #[test]
    fn load_primary_ok_reports_primary() {
        let dir = tmpdir("primary");
        let p = dir.join("state.json");
        atomic_write(&p, br#"{"ok":true}"#).unwrap();
        let (v, src): (Option<Value>, _) = load_json(&p);
        assert_eq!(v.unwrap(), json!({"ok": true}));
        assert_eq!(src, Some(Source::Primary));
        let _ = fs::remove_dir_all(&dir); // log:ok 测试清理临时目录
    }

    /// P1-4：`.part` 收口 = fsync + rename；重入安全；两边都没有如实报 NotFound。
    #[test]
    fn finalize_part_renames_and_is_idempotent() {
        let dir = tmpdir("part");
        let part = dir.join("a.ts.part");
        let final_path = dir.join("a.ts");
        fs::write(&part, b"0123456789").unwrap();
        assert_eq!(finalize_part(&part, &final_path).unwrap(), 10);
        assert!(!part.exists(), ".part 应已改名，不再残留");
        assert_eq!(fs::read(&final_path).unwrap(), b"0123456789");

        // 重入：只剩正式文件 → 当作已收口，返回现有大小
        assert_eq!(finalize_part(&part, &final_path).unwrap(), 10);
        // 覆盖式重入：又有一个同名 .part → 覆盖正式文件
        fs::write(&part, b"abcdefghijkl").unwrap();
        assert_eq!(finalize_part(&part, &final_path).unwrap(), 12);
        assert_eq!(fs::read(&final_path).unwrap(), b"abcdefghijkl");

        // 两边都没有 → NotFound（finish 靠它区分「空手失败」）
        let e = finalize_part(&dir.join("none.part"), &dir.join("none.ts")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        let _ = fs::remove_dir_all(&dir); // log:ok 测试清理临时目录
    }
}
