//! 写盘前脱敏（R-01…R-13）+ 诊断包二次扫描。
//!
//! **两条原则**（README §8）：① 写盘前脱敏（进盘即已脱敏）；② 导出诊断包时再扫一遍。
//!
//! 为什么手写扫描而不是正则 crate：硬约束「不新增任何 crate 依赖」，仓库里也没有
//! `regex`；脱敏规则全是「找定界符 + 看字符类」，手写扫描比拼正则更快也更可控。
//! `Lazy` 表（白名单/键名表）必须在 `main()` 早期被 `crash::warm()` 预热：
//! panic hook 里**禁止首次初始化 `Lazy`**（A-10，panic 可能就发生在初始化途中 → 重入死锁）。
//!
//! 例外白名单（写死，改这里等于改隐私口径）：
//!   `127.0.0.1` / `localhost` / `0.0.0.0`、端口 `39107`、`session_id`（`s_xxxxxxxx` 形态不匹配
//!   UUID 规则）、`event_id` / `op_id` / `code`（都由调用方按字段写，不裸拼进文案）、
//!   中继频道 id 与 `/ysp/<内置频道>.m3u8` 路径（R-07 原样保留 path，只截 `seg` 的分片 id）。

use once_cell::sync::Lazy;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};

// ==================== 规则表（编译期常量，Lazy 只是容器）====================

/// R-01：URL 查询串里带凭证的键（小写比较）。
static QUERY_CRED_KEYS: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        "token", "access_token", "sign", "signature", "ak", "sk", "key", "api_key", "apikey", "pwd",
        "pass", "password", "auth", "sessionid", "expires", "wssecret", "t",
    ]
});

/// R-06：不过滤的公共主机（自建中继 / 个人域名之外的白名单）。
static HOST_ALLOW: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        "localhost",
        "127.0.0.1",
        "0.0.0.0",
        "[::1]",
        "api.openai.com",
        "api.deepseek.com",
        "api.anthropic.com",
        "api.siliconflow.cn",
        "openrouter.ai",
        "generativelanguage.googleapis.com",
        "github.com",
        "raw.githubusercontent.com",
        "objects.githubusercontent.com",
    ]
});

/// R-06：按后缀放行的公共域（阿里云 OSS / 腾讯云 COS 这类发版与中转公用域）。
static HOST_ALLOW_SUFFIX: Lazy<Vec<&'static str>> =
    Lazy::new(|| vec!["aliyuncs.com", "myqcloud.com", "qcloud.com"]);

/// R-11：结构化字段里「值一律不许出盘」的键（小写后包含即命中；`key` 单独不算 —— mpv 选项名要留）。
static SECRET_KEY_PARTS: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        "password", "passwd", "pwd", "secret", "token", "apikey", "api_key", "authorization",
        "cookie", "credential", "aikey",
    ]
});

/// R-01b：自由文本里裸的 `password=…`（前面没有 `?`/`&`）。只认强凭证键，
/// 避免 `key=` / `t=` 这类泛键误伤正文。
static BARE_CRED_KEYS: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        "password", "passwd", "pwd", "pass", "secret", "token", "access_token", "apikey",
        "api_key", "authorization",
    ]
});

/// R-10：只在结构化字段里出现的自由文本（不记原文，只记长度 + 哈希）。
static TEXT_KEY_EXACT: Lazy<Vec<&'static str>> =
    Lazy::new(|| vec!["prompt", "query", "search", "search_query", "messages", "input_text"]);

/// R-13：路径字段只留长度（不记 basename 以外的任何东西）。
static PATH_KEY_EXACT: Lazy<Vec<&'static str>> =
    Lazy::new(|| vec!["path", "file", "dir", "root", "folder"]);

/// 预热标记：`warm()` 之后 panic hook 里才允许调 `scrub`。
static WARMED: AtomicBool = AtomicBool::new(false);

/// 把 Lazy 表提前建好（panic hook 里不许首次 init —— A-10）。
pub fn warm() {
    Lazy::force(&QUERY_CRED_KEYS);
    Lazy::force(&HOST_ALLOW);
    Lazy::force(&HOST_ALLOW_SUFFIX);
    Lazy::force(&SECRET_KEY_PARTS);
    Lazy::force(&BARE_CRED_KEYS);
    Lazy::force(&TEXT_KEY_EXACT);
    Lazy::force(&PATH_KEY_EXACT);
    let _ = scrub(""); // log:ok 预热规则缓存，纯函数无失败路径
    WARMED.store(true, Ordering::SeqCst);
}

/// panic hook 里用：没 warm 过就**不要**调 `scrub`（会首次 init Lazy → 死锁风险）。
pub fn ready() -> bool {
    WARMED.load(Ordering::SeqCst)
}

// ==================== 对外入口 ====================

/// 脱敏一段自由文本（R-01…R-09、R-11 文案部分）。
pub fn scrub(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    // 顺序有讲究：先路径（用户名可能很长）→ 再凭证 → 再长串 → 再地址类
    let s = r04_paths(input);
    let s = r02_bearer(&s);
    let s = r01_query_tokens(&s);
    let s = r01b_bare_creds(&s);
    let s = r07_relay_paths(&s);
    // UUID 先于「长串 secret」：UUID 也是 32+ 位 [A-Za-z0-9_-]，先让 R-09 认领，
    // 否则会被 R-03 吞成 `<redacted:secret>`（标签不对，也丢掉了 uuid 语义）。
    let s = r09_uuids(&s);
    let s = r03_long_secrets(&s);
    let s = r05_ips(&s);
    let s = r06_hosts(&s);
    let s = r08_macs(&s);
    r11_password_text(&s)
}

/// 脱敏一个 JSON 值（递归；键名命中黑名单按 R-10/R-11/R-13 处理）。
pub fn scrub_json(v: &Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(scrub_map(map)),
        Value::Array(arr) => Value::Array(arr.iter().map(scrub_json).collect()),
        Value::String(s) => Value::String(scrub(s)),
        other => other.clone(),
    }
}

/// 脱敏一个字段表（`fields` 就是 `Map<String, Value>`）。
pub fn scrub_map(map: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in map {
        let low = k.to_ascii_lowercase();
        if SECRET_KEY_PARTS.iter().any(|p| low.contains(p)) {
            out.insert(k.clone(), Value::String("<redacted:cred>".to_string()));
            continue;
        }
        if TEXT_KEY_EXACT.iter().any(|p| low == *p) {
            let raw = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            out.insert(
                k.clone(),
                Value::String(format!(
                    "<redacted:text len={} h={}>",
                    raw.chars().count(),
                    fnv1a_hex(&raw)
                )),
            );
            continue;
        }
        if PATH_KEY_EXACT.iter().any(|p| low == *p) {
            let len = match v {
                Value::String(s) => s.chars().count(),
                other => other.to_string().chars().count(),
            };
            out.insert(k.clone(), Value::String(format!("<redacted:path len={len}>")));
            continue;
        }
        out.insert(k.clone(), scrub_json(v));
    }
    out
}

/// 把一条日志记录变成「可落盘」副本：`msg` / `fields` / `stack` 全部脱敏。
/// `legacy_line` 不进 JSONL（`#[serde(skip)]`），直接清掉省内存；tick.log 镜像用**原记录**，
/// 所以行文本保持一字不变。
pub fn scrub_record(rec: &super::LogRecord) -> super::LogRecord {
    let mut out = rec.clone();
    out.msg = scrub(&out.msg);
    if let Some(f) = out.fields.take() {
        out.fields = Some(scrub_map(&f));
    }
    if let Some(st) = out.stack.take() {
        out.stack = Some(scrub(&st));
    }
    out.legacy_line = None;
    out
}

/// R-10 的短指纹：FNV-1a 32 位（8 位 hex）。用途是「同一段输入能对上同一行」——
/// 不引 sha2 crate，也不引 `shasum` 子进程（热路径里起进程不可接受）。
fn fnv1a_hex(s: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

// ==================== 单条规则（全部手写扫描）====================

#[inline]
fn next_char_len(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(1, |c| c.len_utf8())
}

#[inline]
fn is_tok(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// R-01：`?(token|sign|key|…)=<value>` → 值换成 `<redacted:token>`（键保留）。
fn r01_query_tokens(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'?' || c == b'&' {
            let ks = i + 1;
            let mut j = ks;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'-') {
                j += 1;
            }
            if j > ks && j < b.len() && b[j] == b'=' {
                let key = &s[ks..j];
                let low = key.to_ascii_lowercase();
                if QUERY_CRED_KEYS.iter().any(|k| *k == low) {
                    out.push(c as char);
                    out.push_str(key);
                    out.push('=');
                    let mut k = j + 1;
                    while k < b.len() {
                        let x = b[k];
                        if x == b'&'
                            || x == b'#'
                            || x.is_ascii_whitespace()
                            || x == b'"'
                            || x == b'\''
                            || x == b')'
                            || x >= 0x80
                        {
                            break;
                        }
                        k += 1;
                    }
                    out.push_str("<redacted:token>");
                    i = k;
                    continue;
                }
            }
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

/// R-02：`Bearer <token≥8>` → `Bearer <redacted:token>`（大小写不敏感）。
fn r02_bearer(s: &str) -> String {
    let b = s.as_bytes();
    let low = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if low.as_bytes()[i..].starts_with(b"bearer")
            && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
        {
            let mut j = i + 6;
            let mut spaces = 0;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
                spaces += 1;
            }
            let ts = j;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'.' | b'_' | b'-')) {
                j += 1;
            }
            if spaces > 0 && j - ts >= 8 {
                out.push_str("Bearer <redacted:token>");
                i = j;
                continue;
            }
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

/// R-03：连续 32+ 位 `[A-Za-z0-9_-]`（含 `sk-` 开头）→ `<redacted:secret>`。
fn r03_long_secrets(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if is_tok(b[i]) {
            let mut j = i;
            while j < b.len() && is_tok(b[j]) {
                j += 1;
            }
            if j - i >= 32 {
                out.push_str("<redacted:secret>");
            } else {
                out.push_str(&s[i..j]);
            }
            i = j;
        } else {
            let l = next_char_len(s, i);
            out.push_str(&s[i..i + l]);
            i += l;
        }
    }
    out
}

/// R-04：`/Users/<名>`、`/home/<名>`、`C:\Users\<名>` → 用户名换 `<user>`。
fn r04_paths(s: &str) -> String {
    const PATS: [&str; 3] = ["/Users/", "/home/", "C:\\Users\\"];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let hit = PATS
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, *p)))
            .min_by_key(|(i, _)| *i);
        match hit {
            None => {
                out.push_str(rest);
                break;
            }
            Some((i, pat)) => {
                out.push_str(&rest[..i]);
                out.push_str(pat);
                out.push_str("<user>");
                let after = &rest[i + pat.len()..];
                let end = after
                    .char_indices()
                    .find(|(_, c)| {
                        matches!(*c, '/' | '\\' | '"' | '\'' | ')' | '<' | '>') || c.is_whitespace()
                    })
                    .map(|(k, _)| k)
                    .unwrap_or(after.len());
                rest = &after[end..];
            }
        }
    }
    out
}

/// R-05：IPv4（除 127.0.0.1 / 0.0.0.0）→ `<redacted:ip>`。
fn r05_ips(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let prev_blocks = i > 0 && (b[i - 1].is_ascii_digit() || b[i - 1] == b'.');
        if b[i].is_ascii_digit() && !prev_blocks {
            let mut j = i;
            let mut parts = 0usize;
            let mut ok = true;
            while parts < 4 {
                let st = j;
                while j < b.len() && b[j].is_ascii_digit() && j - st < 3 {
                    j += 1;
                }
                if j == st {
                    ok = false;
                    break;
                }
                parts += 1;
                if parts < 4 {
                    if j < b.len() && b[j] == b'.' {
                        j += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
            }
            let bounded = ok
                && parts == 4
                && (j >= b.len() || !(b[j] == b'.' || b[j].is_ascii_digit()));
            if bounded {
                let txt = &s[i..j];
                let octets_ok = txt.split('.').all(|p| p.parse::<u32>().map(|v| v <= 255).unwrap_or(false));
                let exempt = txt == "127.0.0.1" || txt == "0.0.0.0";
                if octets_ok && !exempt {
                    out.push_str("<redacted:ip>");
                } else {
                    out.push_str(txt);
                }
                i = j;
                continue;
            }
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

/// R-06：`scheme://host` 的 host 不在公共白名单 → `<redacted:host>`（路径/查询保留）。
fn r06_hosts(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if s[i..].starts_with("://") {
            out.push_str("://");
            let hs = i + 3;
            let mut j = hs;
            while j < b.len() {
                let c = b[j];
                if c == b'/'
                    || c == b':'
                    || c == b'?'
                    || c == b'#'
                    || c.is_ascii_whitespace()
                    || matches!(c, b'"' | b'\'' | b'<' | b'>' | b')' | b'`' | b',')
                    || c >= 0x80
                {
                    break;
                }
                j += 1;
            }
            let host = &s[hs..j];
            let low = host.to_ascii_lowercase();
            let allowed = host.is_empty()
                || host.contains('<')
                || HOST_ALLOW.iter().any(|h| low == *h)
                || HOST_ALLOW_SUFFIX.iter().any(|sfx| low == *sfx || low.ends_with(&format!(".{sfx}")));
            if allowed {
                out.push_str(host);
            } else {
                out.push_str("<redacted:host>");
            }
            i = j;
            continue;
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

/// R-07：`127.0.0.1:<port>/(ysp|seg|epgrelay)…` —— 保留 path，`seg` 的分片 id 只留前 4 位 + 长度。
fn r07_relay_paths(s: &str) -> String {
    const HOST: &str = "127.0.0.1:";
    const SEG: &str = "/seg/";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let Some(i) = rest.find(HOST) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..i]);
        let after = &rest[i + HOST.len()..];
        let plen = after.bytes().take_while(|b| b.is_ascii_digit()).count();
        out.push_str(HOST);
        out.push_str(&after[..plen]);
        let tail = &after[plen..];
        if let Some(seg) = tail.strip_prefix(SEG) {
            let endp = seg
                .char_indices()
                .find(|(_, c)| c.is_whitespace() || matches!(*c, '"' | '\'' | ')' | '>'))
                .map(|(k, _)| k)
                .unwrap_or(seg.len());
            let segpart = &seg[..endp];
            let (path, query) = match segpart.find('?') {
                Some(q) => (&segpart[..q], &segpart[q..]),
                None => (segpart, ""),
            };
            let (chan, sid) = match path.split_once('/') {
                Some((c, s2)) => (c, s2),
                None => (path, ""),
            };
            let (core, ext) = match sid.find('.') {
                Some(d) => (&sid[..d], &sid[d..]),
                None => (sid, ""),
            };
            let head: String = core.chars().take(4).collect();
            out.push_str(SEG);
            out.push_str(chan);
            if !sid.is_empty() {
                out.push('/');
                out.push_str(&head);
                out.push_str(&format!("…<redacted:len={}>", core.chars().count()));
                out.push_str(ext);
            }
            out.push_str(query);
            rest = &seg[endp..];
        } else {
            rest = tail;
        }
    }
    out
}

/// R-08：MAC 地址 `aa:bb:cc:dd:ee:ff` / `aa-bb-…` → `<redacted:mac>`。
fn r08_macs(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if let Some(len) = match_mac(b, i) {
            out.push_str("<redacted:mac>");
            i += len;
            continue;
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

fn match_mac(b: &[u8], i: usize) -> Option<usize> {
    let is_hex = |x: u8| x.is_ascii_hexdigit();
    if i + 17 > b.len() {
        return None;
    }
    let sep = b[i + 2];
    if sep != b':' && sep != b'-' {
        return None;
    }
    let mut p = i;
    for g in 0..6 {
        if !(is_hex(b[p]) && is_hex(b[p + 1])) {
            return None;
        }
        p += 2;
        if g < 5 {
            if b[p] != sep {
                return None;
            }
            p += 1;
        }
    }
    // 边界：两侧不能再接 hex/冒号（防截断更长的串）
    if i > 0 && (is_hex(b[i - 1]) || b[i - 1] == sep) {
        return None;
    }
    if p < b.len() && (is_hex(b[p]) || b[p] == sep) {
        return None;
    }
    Some(17)
}

/// R-09：UUID（8-4-4-4-12 小写 hex）→ `<redacted:uuid>`。`s_xxxxxxxx` 形态不匹配，允许保留。
fn r09_uuids(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if let Some(len) = match_uuid(b, i) {
            out.push_str("<redacted:uuid>");
            i += len;
            continue;
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

fn match_uuid(b: &[u8], i: usize) -> Option<usize> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let low_hex = |x: u8| x.is_ascii_digit() || (b'a'..=b'f').contains(&x);
    if i + 36 > b.len() {
        return None;
    }
    if i > 0 && (low_hex(b[i - 1]) || b[i - 1] == b'-') {
        return None;
    }
    let mut p = i;
    for (gi, g) in GROUPS.iter().enumerate() {
        for _ in 0..*g {
            if !low_hex(b[p]) {
                return None;
            }
            p += 1;
        }
        if gi < 4 {
            if b[p] != b'-' {
                return None;
            }
            p += 1;
        }
    }
    if p < b.len() && (low_hex(b[p]) || b[p] == b'-') {
        return None;
    }
    Some(36)
}

/// R-11（文案部分）：`密码<任意非空白>` → `密码<redacted:cred>`。
/// R-01b：裸 `password=value` / `token=value`（非查询串）。值到空白/引号/`&`/`#`/中文为止。
fn r01b_bare_creds(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let boundary = i == 0
            || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'-');
        if boundary && c.is_ascii_alphabetic() {
            let ks = i;
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            if j > ks && j < b.len() && b[j] == b'=' {
                let key = &s[ks..j];
                let low = key.to_ascii_lowercase();
                if BARE_CRED_KEYS.iter().any(|k| *k == low) {
                    let vs = j + 1;
                    let mut k = vs;
                    while k < b.len() {
                        let x = b[k];
                        if x.is_ascii_whitespace()
                            || matches!(x, b'"' | b'\'' | b'&' | b'#' | b',' | b';' | b')' | b'}' | b']')
                            || x >= 0x80
                        {
                            break;
                        }
                        k += 1;
                    }
                    let val = &s[vs..k];
                    out.push_str(key);
                    out.push('=');
                    if !val.is_empty() && !val.starts_with("<redacted:") {
                        out.push_str("<redacted:cred>");
                    } else {
                        out.push_str(val);
                    }
                    i = k;
                    continue;
                }
            }
            out.push_str(&s[ks..j]);
            i = j;
            continue;
        }
        let l = next_char_len(s, i);
        out.push_str(&s[i..i + l]);
        i += l;
    }
    out
}

fn r11_password_text(s: &str) -> String {
    const KEY: &str = "密码";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let Some(i) = rest.find(KEY) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..i + KEY.len()]);
        let after = &rest[i + KEY.len()..];
        let end = after
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || matches!(*c, '"' | '\'' | '，' | '。' | '；'))
            .map(|(k, _)| k)
            .unwrap_or(after.len());
        if end > 0 {
            out.push_str("<redacted:cred>");
        }
        rest = &after[end..];
    }
    out
}

// ==================== 单测（含 6 条夹具，B3）====================

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 夹具文件格式：`[标题]` / `SAMPLE: …` / `FORBIDDEN: a,b`（只许放合成样本，不许写真值）。
    fn fixtures() -> Vec<(String, String, Vec<String>)> {
        let raw = include_str!("../../tests/fixtures/leak-samples.txt");
        let mut out = Vec::new();
        let mut name = String::new();
        let mut sample = String::new();
        let mut forbidden: Vec<String> = Vec::new();
        for line in raw.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if l.starts_with('[') && l.ends_with(']') {
                if !sample.is_empty() {
                    out.push((name.clone(), sample.clone(), forbidden.clone()));
                    sample.clear();
                    forbidden.clear();
                }
                name = l[1..l.len() - 1].to_string();
            } else if let Some(v) = l.strip_prefix("SAMPLE:") {
                sample = v.trim().to_string();
            } else if let Some(v) = l.strip_prefix("FORBIDDEN:") {
                forbidden = v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            }
        }
        if !sample.is_empty() {
            out.push((name, sample, forbidden));
        }
        out
    }

    /// B3 / T1：6 条泄露夹具全部通过 —— 脱敏后不含任何原文敏感子串。
    #[test]
    fn scrub_removes_all_leak_fixtures() {
        let fx = fixtures();
        assert_eq!(fx.len(), 6, "夹具应为 6 条（个人IP/口令字面量/个人域名/带token分享链/Users用户名/带key的curl）");
        for (name, sample, forbidden) in &fx {
            assert!(!forbidden.is_empty(), "夹具 {name} 缺 FORBIDDEN");
            let got = scrub(sample);
            for f in forbidden {
                assert!(!got.contains(f), "夹具 [{name}] 脱敏后仍含敏感子串 {f:?}：{got}");
            }
            // 原文本身必须被改变（否则规则没生效）
            assert_ne!(&got, sample, "夹具 [{name}] 脱敏前后一模一样");
        }
    }

    #[test]
    fn loopback_ip_and_relay_ysp_path_stay() {
        let s = "http://127.0.0.1:39107/ysp/cctv1.m3u8 连不上";
        let got = scrub(s);
        assert!(got.contains("127.0.0.1:39107/ysp/cctv1.m3u8"), "白名单被误伤：{got}");
    }

    #[test]
    fn seg_path_keeps_first4_and_len() {
        let s = "GET http://127.0.0.1:39107/seg/cctv1/1234567890.ts?x=1";
        let got = scrub(s);
        assert!(got.contains("/seg/cctv1/1234…<redacted:len=10>.ts"), "got={got}");
        assert!(!got.contains("1234567890"), "分片 id 原文不许留：{got}");
    }

    #[test]
    fn query_token_value_is_masked_key_kept() {
        let got = scrub("https://api.openai.com/v1/x?api_key=abc123&ok=1");
        assert!(got.contains("api_key=<redacted:token>"), "got={got}");
        assert!(!got.contains("abc123"));
        assert!(got.contains("&ok=1"), "无关参数要保留：{got}");
    }

    #[test]
    fn bearer_and_sk_token_are_masked() {
        // 样例运行时拼：源码里不留完整的 sk- 形态字面量（docs/verify-nemo.mjs 的 E1 凭据扫描会命中）
        let sample = format!("sk-{}", "abcdefghijklmnopqrstuvwxyz0123456789");
        let got = scrub(&format!("Authorization: Bearer {sample}"));
        assert!(got.contains("Bearer <redacted:token>"), "got={got}");
        assert!(!got.contains(sample.as_str()));
    }

    #[test]
    fn public_host_kept_private_host_masked() {
        let ok = scrub("https://api.deepseek.com/v1/chat");
        assert!(ok.contains("api.deepseek.com"), "公共白名单被误伤：{ok}");
        let no = scrub("https://my-relay.duckdns.org/live.m3u8");
        assert!(no.contains("://<redacted:host>/live.m3u8"), "got={no}");
    }

    #[test]
    fn uuid_and_mac_are_masked() {
        let got = scrub("dev 123e4567-e89b-12d3-a456-426614174000 mac aa:bb:cc:dd:ee:ff");
        assert!(got.contains("<redacted:uuid>"), "got={got}");
        assert!(got.contains("<redacted:mac>"), "got={got}");
        assert!(!got.contains("123e4567-e89b"), "{got}");
    }

    #[test]
    fn password_text_is_masked() {
        let got = scrub("登录失败 密码hunter2 错误");
        assert!(got.contains("密码<redacted:cred>"), "got={got}");
        assert!(!got.contains("hunter2"));
    }

    /// scrub_json：password/apiKey/secret 键值不落盘；prompt/query 只留长度+指纹；path 只留长度。
    #[test]
    fn scrub_json_drops_credentials_and_hashes_text() {
        let v = json!({
            "password": "p@ssw0rd",
            "apiKey": "sk-live-1234567890",
            "secret": "topsecret",
            "authorization": "Bearer abcdefghij",
            "prompt": "帮我找今晚的足球比赛",
            "query": "足球",
            "path": "/Users/alice/Documents/secret.ts",
            "ok": "http://127.0.0.1:39107/ysp/cctv1.m3u8",
            "nested": { "token": "tok_123", "n": 3 }
        });
        let out = scrub_json(&v);
        for k in ["password", "apiKey", "secret", "authorization"] {
            assert_eq!(out[k], "<redacted:cred>", "{k} 必须被遮");
        }
        let ps = out["prompt"].as_str().unwrap();
        assert!(ps.starts_with("<redacted:text len=10 h="), "got={ps}");
        assert!(!ps.contains("足球"));
        assert!(out["query"].as_str().unwrap().starts_with("<redacted:text len=2 h="));
        assert_eq!(out["path"], "<redacted:path len=32>");
        assert_eq!(out["ok"], "http://127.0.0.1:39107/ysp/cctv1.m3u8", "白名单不许动");
        assert_eq!(out["nested"]["token"], "<redacted:cred>");
        assert_eq!(out["nested"]["n"], 3, "非字符串原样保留");
        // 原值不许出现在序列化结果里
        let text = out.to_string();
        for leak in ["p@ssw0rd", "sk-live-1234567890", "topsecret", "alice", "足球"] {
            assert!(!text.contains(leak), "输出仍含 {leak}：{text}");
        }
    }

    #[test]
    fn scrub_record_masks_msg_and_fields_but_drops_legacy_line() {
        let mut rec = crate::log::warn("test.redact", "连 10.1.2.3 失败")
            .field("password", "hunter2")
            .legacy_line("原文 10.1.2.3");
        rec.fields.as_mut().unwrap().insert("password".into(), json!("hunter2"));
        let out = scrub_record(&rec);
        assert!(out.msg.contains("<redacted:ip>"), "msg={}", out.msg);
        assert_eq!(out.fields.as_ref().unwrap()["password"], "<redacted:cred>");
        assert!(out.legacy_line.is_none());
        // 原记录没被改（tick.log 用原记录，行文本一字不变）
        assert_eq!(rec.msg, "连 10.1.2.3 失败");
    }

    #[test]
    fn warm_marks_ready_and_is_idempotent() {
        warm();
        assert!(ready());
        assert_eq!(scrub(""), "");
    }
}
