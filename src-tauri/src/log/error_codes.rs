//! 错误码注册表（`docs/error-codes.md` v1.1 的 Rust 镜像）。
//!
//! **唯一真值仍是 `docs/error-codes.md`**：本文件由脚本按表生成/校对，
//! `bash scripts/check-error-codes.sh` 做三处一致比对（md ↔ 本文件 ↔ `web/js/00-errors-text.js`）。
//! 码是契约：**只增不改**，改语义 = 发新码，旧码标 `deprecated` 保留。
//!
//! 字段与码表九列对应：`level`/`user_msg`/`next_step`/`retryable`/`report`/`event`，
//! 外加 `retry_exhausted_level`（码表「WARN（重试中）→ ERROR（耗尽）」那种）与
//! `ui`（`Some("card")` = 弹错误卡；`None` = 不弹界面，共 6 条）。

use super::{Level, Subsystem};

#[derive(Debug, Clone, Copy)]
pub struct ErrorDef {
    /// `NEMO-<AREA>-<NNN>`（契约，只增不改）
    pub code: &'static str,
    /// 基级别（码表「级别」列归一化后的第一段）
    pub level: Level,
    /// 重试耗尽后升级到的级别（码表带 `→ ERROR` 的行）；没有就是 `None`
    pub retry_exhausted_level: Option<Level>,
    /// 用户可见文案（`ui: None` 的行是「（不弹界面 · ui: none）」，不渲染）
    pub user_msg: &'static str,
    /// 恢复动作（`重试 · 换台 · …`，`无` 表示没有动作）
    pub next_step: &'static str,
    /// 可重试（码表「可重试」列首字 ✅）
    pub retryable: bool,
    /// 是否随用户手动导出的诊断包带出（码表「上报」列首字 是）
    pub report: bool,
    /// JSONL `event` 字段值（点分小写；改文案不改它）
    pub event: &'static str,
    /// 界面形态：`Some("card")` 弹错误卡；`None` 不弹界面（正好 6 条）
    pub ui: Option<&'static str>,
    /// 归码落盘时的 subsystem（`NET` 在 subsystem 枚举里没有对应项，归 `Sys`）
    pub subsystem: Subsystem,
}

/// NEMO-SYS-001 · 壳层·兜底
pub const SYS_001: ErrorDef = ErrorDef {
    code: "NEMO-SYS-001",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "操作没有成功，已记录",
    next_step: "重试 · 导出诊断包",
    retryable: false,
    report: true,
    event: "sys.unclassified",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-002 · 崩溃
pub const SYS_002: ErrorDef = ErrorDef {
    code: "NEMO-SYS-002",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "上次运行异常退出，已生成崩溃记录",
    next_step: "导出诊断包 · 知道了",
    retryable: false,
    report: true,
    event: "boot.prev_crash",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-003 · 异常退出
pub const SYS_003: ErrorDef = ErrorDef {
    code: "NEMO-SYS-003",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "上次没有正常退出（可能被强制结束）",
    next_step: "无",
    retryable: false,
    report: true,
    event: "boot.prev_unclean",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-010 · 本地服务
pub const SYS_010: ErrorDef = ErrorDef {
    code: "NEMO-SYS-010",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "本地端口被占用，已换端口运行（设置需重新记住）",
    next_step: "重启应用 · 无",
    retryable: false,
    report: true,
    event: "http.port.fallback",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-011 · 存储
pub const SYS_011: ErrorDef = ErrorDef {
    code: "NEMO-SYS-011",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "应用数据目录不可写，记录无法保存",
    next_step: "打开设置（换目录）· 导出诊断包",
    retryable: false,
    report: true,
    event: "sys.data_dir.unwritable",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-012 · 存储
pub const SYS_012: ErrorDef = ErrorDef {
    code: "NEMO-SYS-012",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "磁盘空间不足，操作没有完成",
    next_step: "清理磁盘 · 重试",
    retryable: true,
    report: true,
    event: "sys.disk_full",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-013 · 配置
pub const SYS_013: ErrorDef = ErrorDef {
    code: "NEMO-SYS-013",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "设置没能保存，重启后会丢失",
    next_step: "重试 · 无",
    retryable: true,
    report: true,
    event: "sys.prefs.write_failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-015 · 启动
pub const SYS_015: ErrorDef = ErrorDef {
    code: "NEMO-SYS-015",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "本地服务启动失败，应用无法继续",
    next_step: "退出 · 复制错误信息（原生 dialog，此时网页界面不存在，见 README §6.5 注）",
    retryable: false,
    report: true,
    event: "http.start.failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-016 · 升级迁移
pub const SYS_016: ErrorDef = ErrorDef {
    code: "NEMO-SYS-016",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "旧版本设置没能自动迁移",
    next_step: "手动导入配置 · 无",
    retryable: false,
    report: true,
    event: "paths.legacy_adopt.failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-017 · 日志自身
pub const SYS_017: ErrorDef = ErrorDef {
    code: "NEMO-SYS-017",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）",
    next_step: "无",
    retryable: false,
    report: true,
    event: "log.dropped",
    ui: None,
    subsystem: Subsystem::Sys,
};

/// NEMO-SYS-018 · 本地服务·安全
pub const SYS_018: ErrorDef = ErrorDef {
    code: "NEMO-SYS-018",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）",
    next_step: "无",
    retryable: false,
    report: false,
    event: "http.request.rejected",
    ui: None,
    subsystem: Subsystem::Sys,
};

/// NEMO-MPV-101 · 首帧
pub const MPV_101: ErrorDef = ErrorDef {
    code: "NEMO-MPV-101",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "这个台 15 秒没出画面——源站可能已下线、限速，或线路拥堵",
    next_step: "重试 · 换台 · 用外部播放器打开",
    retryable: true,
    report: true,
    event: "mpv.loadfile.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-102 · 加载失败
pub const MPV_102: ErrorDef = ErrorDef {
    code: "NEMO-MPV-102",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "这个台播放失败（线路已断开或格式不被支持）",
    next_step: "重试 · 换源 · 换台",
    retryable: true,
    report: true,
    event: "mpv.end_file.error",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-103 · TLS
pub const MPV_103: ErrorDef = ErrorDef {
    code: "NEMO-MPV-103",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这条 https 线路握手失败，已改用 http 重试",
    next_step: "自动降级重试（10-mpv-pip.js:228-238）",
    retryable: true,
    report: true,
    event: "mpv.tls.downgraded",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-104 · 内核缺失
pub const MPV_104: ErrorDef = ErrorDef {
    code: "NEMO-MPV-104",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "内嵌播放内核不可用，可用外部播放器观看",
    next_step: "用外部播放器打开",
    retryable: false,
    report: true,
    event: "mpv.libmpv.missing",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-105 · 内核初始化
pub const MPV_105: ErrorDef = ErrorDef {
    code: "NEMO-MPV-105",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "播放内核启动失败，本机无法内嵌播放",
    next_step: "重启应用 · 导出诊断包",
    retryable: false,
    report: true,
    event: "mpv.init.failed",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-106 · 渲染
pub const MPV_106: ErrorDef = ErrorDef {
    code: "NEMO-MPV-106",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "图形渲染初始化失败，无法显示视频",
    next_step: "导出诊断包 · 用外部播放器打开",
    retryable: false,
    report: true,
    event: "mpv.render.init_failed",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-107 · 停滞
pub const MPV_107: ErrorDef = ErrorDef {
    code: "NEMO-MPV-107",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "画面卡住了（声音可能还在）",
    next_step: "换台 · 重试",
    retryable: true,
    report: true,
    event: "mpv.render.stalled",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-108 · 命令
pub const MPV_108: ErrorDef = ErrorDef {
    code: "NEMO-MPV-108",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "播放命令没有生效",
    next_step: "重试 · 重启应用",
    retryable: true,
    report: true,
    event: "mpv.command.rejected",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-109 · 画质
pub const MPV_109: ErrorDef = ErrorDef {
    code: "NEMO-MPV-109",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "画质增强未生效（这项设置当前内核不支持）",
    next_step: "无（已自动回落）",
    retryable: false,
    report: true,
    event: "mpv.option.rejected",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-110 · 流结束误报
pub const MPV_110: ErrorDef = ErrorDef {
    code: "NEMO-MPV-110",
    level: Level::Info,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）已自动重连一次",
    next_step: "自动补枪",
    retryable: true,
    report: false,
    event: "mpv.end_file.eof",
    ui: None,
    subsystem: Subsystem::Mpv,
};

/// NEMO-MPV-111 · 事件线程
pub const MPV_111: ErrorDef = ErrorDef {
    code: "NEMO-MPV-111",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "播放内核已停止响应（需重开应用）",
    next_step: "重启应用 · 导出诊断包",
    retryable: false,
    report: true,
    event: "mpv.events.stopped",
    ui: Some("card"),
    subsystem: Subsystem::Mpv,
};

/// NEMO-REL-201 · 路由
pub const REL_201: ErrorDef = ErrorDef {
    code: "NEMO-REL-201",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这个频道不在内置列表里",
    next_step: "换台",
    retryable: false,
    report: false,
    event: "relay.channel.unknown",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-202 · 取票
pub const REL_202: ErrorDef = ErrorDef {
    code: "NEMO-REL-202",
    level: Level::Warn,
    retry_exhausted_level: Some(Level::Error),
    user_msg: "取票失败，正在重试",
    next_step: "自动重试 · 换台",
    retryable: true,
    report: true,
    event: "relay.ticket.failed",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-203 · 清单 403
pub const REL_203: ErrorDef = ErrorDef {
    code: "NEMO-REL-203",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "中继被上游风控，这个台暂停 5 分钟",
    next_step: "换台 · 稍后自动恢复",
    retryable: true,
    report: true,
    event: "relay.ticket.forbidden",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-204 · 中继不可用
pub const REL_204: ErrorDef = ErrorDef {
    code: "NEMO-REL-204",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "中继暂时不可用，正在重试",
    next_step: "自动重试 · 换台",
    retryable: true,
    report: true,
    event: "relay.manifest.unavailable",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-205 · 分片
pub const REL_205: ErrorDef = ErrorDef {
    code: "NEMO-REL-205",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这段画面没取到，正在补",
    next_step: "自动续播",
    retryable: true,
    report: true,
    event: "relay.segment.unavailable",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-206 · 清单超时
pub const REL_206: ErrorDef = ErrorDef {
    code: "NEMO-REL-206",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "中继清单刷新超时",
    next_step: "换台 · 重试",
    retryable: true,
    report: true,
    event: "relay.manifest.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-207 · 分片预取
pub const REL_207: ErrorDef = ErrorDef {
    code: "NEMO-REL-207",
    level: Level::Debug,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）",
    next_step: "无",
    retryable: false,
    report: false,
    event: "relay.segment.prefetch_failed",
    ui: None,
    subsystem: Subsystem::Relay,
};

/// NEMO-REL-208 · 上游节点
pub const REL_208: ErrorDef = ErrorDef {
    code: "NEMO-REL-208",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "上游节点异常，已换节点",
    next_step: "自动换边重试",
    retryable: true,
    report: true,
    event: "relay.upstream.error",
    ui: Some("card"),
    subsystem: Subsystem::Relay,
};

/// NEMO-EPG-301 · 代理
pub const EPG_301: ErrorDef = ErrorDef {
    code: "NEMO-EPG-301",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "节目单源暂时不可用",
    next_step: "重试 · 稍后自动刷新",
    retryable: true,
    report: true,
    event: "epg.fetch.failed",
    ui: Some("card"),
    subsystem: Subsystem::Epg,
};

/// NEMO-EPG-302 · 解析
pub const EPG_302: ErrorDef = ErrorDef {
    code: "NEMO-EPG-302",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "节目单格式看不懂，已忽略今天这份",
    next_step: "重试 · 无",
    retryable: false,
    report: true,
    event: "epg.parse.failed",
    ui: Some("card"),
    subsystem: Subsystem::Epg,
};

/// NEMO-EPG-303 · 超时
pub const EPG_303: ErrorDef = ErrorDef {
    code: "NEMO-EPG-303",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "节目单拉取超时",
    next_step: "自动重试",
    retryable: true,
    report: true,
    event: "epg.fetch.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Epg,
};

/// NEMO-REC-401 · 能力
pub const REC_401: ErrorDef = ErrorDef {
    code: "NEMO-REC-401",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "录制只在内置播放器（App）里可用",
    next_step: "无",
    retryable: false,
    report: false,
    event: "rec.create.unavailable",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-402 · 并发
pub const REC_402: ErrorDef = ErrorDef {
    code: "NEMO-REC-402",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "已同时录 5 路，先停掉一路再录",
    next_step: "打开录制面板（去停一路）",
    retryable: false,
    report: false,
    event: "rec.create.limit_reached",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-403 · 磁盘
pub const REC_403: ErrorDef = ErrorDef {
    code: "NEMO-REC-403",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "磁盘余量不足 10 GB，已拒绝新任务",
    next_step: "打开设置（换录制目录）· 清理磁盘",
    retryable: false,
    report: true,
    event: "rec.create.disk_low",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-404 · 任务
pub const REC_404: ErrorDef = ErrorDef {
    code: "NEMO-REC-404",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这个录制任务已经不在了",
    next_step: "刷新列表",
    retryable: false,
    report: false,
    event: "rec.task.not_found",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-405 · 状态
pub const REC_405: ErrorDef = ErrorDef {
    code: "NEMO-REC-405",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这个任务已经开始录了，请用「停止」",
    next_step: "无",
    retryable: false,
    report: false,
    event: "rec.cancel.not_queued",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-406 · 状态
pub const REC_406: ErrorDef = ErrorDef {
    code: "NEMO-REC-406",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这个任务当前没有在录",
    next_step: "无",
    retryable: false,
    report: false,
    event: "rec.stop.not_recording",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-407 · 录制失败
pub const REC_407: ErrorDef = ErrorDef {
    code: "NEMO-REC-407",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "录制失败：这段没有录到有效内容",
    next_step: "重试 · 换台再录 · 导出诊断包",
    retryable: true,
    report: true,
    event: "rec.failed",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-408 · 中断
pub const REC_408: ErrorDef = ErrorDef {
    code: "NEMO-REC-408",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "上次录制被中断（应用重启），已保留已录部分",
    next_step: "查看录制 · 重新录制",
    retryable: false,
    report: true,
    event: "rec.interrupted",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-409 · 转封装
pub const REC_409: ErrorDef = ErrorDef {
    code: "NEMO-REC-409",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "转成 mp4 失败，已保留 ts 文件（仍可播放）",
    next_step: "用外部播放器打开 · 导出诊断包",
    retryable: false,
    report: true,
    event: "remux.failed",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-410 · ffmpeg 缺失
pub const REC_410: ErrorDef = ErrorDef {
    code: "NEMO-REC-410",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "没找到 ffmpeg，已改用系统转封装",
    next_step: "自动走 AVFoundation · 无",
    retryable: false,
    report: true,
    event: "remux.ffmpeg.missing",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-411 · 转封装超时
pub const REC_411: ErrorDef = ErrorDef {
    code: "NEMO-REC-411",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "转封装超时，已保留 ts 文件",
    next_step: "用外部播放器打开",
    retryable: false,
    report: true,
    event: "remux.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-412 · 产物校验
pub const REC_412: ErrorDef = ErrorDef {
    code: "NEMO-REC-412",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "转封装出来的文件不完整，已保留 ts 文件",
    next_step: "用外部播放器打开 · 导出诊断包",
    retryable: false,
    report: true,
    event: "remux.verify.failed",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-413 · 目录
pub const REC_413: ErrorDef = ErrorDef {
    code: "NEMO-REC-413",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "录制目录写不进去",
    next_step: "打开设置（换目录）",
    retryable: false,
    report: true,
    event: "rec.dir.unwritable",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-414 · 存储·损坏
pub const REC_414: ErrorDef = ErrorDef {
    code: "NEMO-REC-414",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "录制列表读不出来了（文件可能已损坏）",
    next_step: "导出诊断包 · 继续使用",
    retryable: false,
    report: true,
    event: "rec.tasks.corrupt",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-415 · 调度
pub const REC_415: ErrorDef = ErrorDef {
    code: "NEMO-REC-415",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这个预约没能开始录制（缺内核或磁盘不足）",
    next_step: "重试 · 换台再约 · 打开录制面板",
    retryable: true,
    report: true,
    event: "rec.start.failed",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-416 · 通知
pub const REC_416: ErrorDef = ErrorDef {
    code: "NEMO-REC-416",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）录制不受影响",
    next_step: "无",
    retryable: false,
    report: false,
    event: "rec.notify.rejected",
    ui: None,
    subsystem: Subsystem::Rec,
};

/// NEMO-REC-417 · 删除
pub const REC_417: ErrorDef = ErrorDef {
    code: "NEMO-REC-417",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "任务已删除，但文件没删掉（路径在日志里）",
    next_step: "手动删除 · 打开录制文件夹",
    retryable: true,
    report: true,
    event: "rec.file.remove_failed",
    ui: Some("card"),
    subsystem: Subsystem::Rec,
};

/// NEMO-UPD-501 · 检查
pub const UPD_501: ErrorDef = ErrorDef {
    code: "NEMO-UPD-501",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "检查更新失败（网络或源不可达）",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "upd.check.failed",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-502 · 清单
pub const UPD_502: ErrorDef = ErrorDef {
    code: "NEMO-UPD-502",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "更新信息格式不对，已忽略",
    next_step: "无",
    retryable: false,
    report: true,
    event: "upd.manifest.invalid",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-503 · 下载
pub const UPD_503: ErrorDef = ErrorDef {
    code: "NEMO-UPD-503",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "更新包下载失败",
    next_step: "重试 · 稍后再试 · 手动下载",
    retryable: true,
    report: true,
    event: "upd.download.failed",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-504 · 校验
pub const UPD_504: ErrorDef = ErrorDef {
    code: "NEMO-UPD-504",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "更新包校验不通过，已拒绝安装",
    next_step: "重试 · 手动下载",
    retryable: false,
    report: true,
    event: "upd.verify.failed",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-505 · 签名
pub const UPD_505: ErrorDef = ErrorDef {
    code: "NEMO-UPD-505",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "更新包签名校验失败，已拒绝安装",
    next_step: "导出诊断包",
    retryable: false,
    report: true,
    event: "upd.signature.invalid",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-506 · 参数
pub const UPD_506: ErrorDef = ErrorDef {
    code: "NEMO-UPD-506",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "升级信息不完整（缺版本号或地址）",
    next_step: "重新检查更新",
    retryable: false,
    report: false,
    event: "upd.install.missing_info",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-UPD-507 · 并发
pub const UPD_507: ErrorDef = ErrorDef {
    code: "NEMO-UPD-507",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "正在安装，请稍候",
    next_step: "无",
    retryable: false,
    report: false,
    event: "upd.install.duplicate",
    ui: Some("card"),
    subsystem: Subsystem::Upd,
};

/// NEMO-AI-601 · 配置
pub const AI_601: ErrorDef = ErrorDef {
    code: "NEMO-AI-601",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "先填好接口地址和 Key 再用 AI",
    next_step: "打开设置（智能）",
    retryable: false,
    report: false,
    event: "ai.config.invalid",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-AI-602 · 超时
pub const AI_602: ErrorDef = ErrorDef {
    code: "NEMO-AI-602",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "AI 服务响应超时，稍后再试",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "ai.request.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-AI-603 · 上游
pub const AI_603: ErrorDef = ErrorDef {
    code: "NEMO-AI-603",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "AI 服务返回错误",
    next_step: "打开设置（检查 Key）· 重试",
    retryable: true,
    report: true,
    event: "ai.http.error",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-AI-604 · 响应
pub const AI_604: ErrorDef = ErrorDef {
    code: "NEMO-AI-604",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "AI 回的内容看不懂",
    next_step: "重试 · 检查模型是否可用",
    retryable: false,
    report: true,
    event: "ai.response.invalid",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-AI-605 · 输出校验
pub const AI_605: ErrorDef = ErrorDef {
    code: "NEMO-AI-605",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "AI 没听懂，换句话再试",
    next_step: "重新输入",
    retryable: true,
    report: true,
    event: "ai.output.invalid",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-AI-606 · 请求构造
pub const AI_606: ErrorDef = ErrorDef {
    code: "NEMO-AI-606",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "请求没能发出去（数据构造失败）",
    next_step: "重试 · 导出诊断包",
    retryable: false,
    report: true,
    event: "ai.payload.serialize_failed",
    ui: Some("card"),
    subsystem: Subsystem::Ai,
};

/// NEMO-WEB-701 · JS 异常
pub const WEB_701: ErrorDef = ErrorDef {
    code: "NEMO-WEB-701",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "界面出了点问题（已记录）",
    next_step: "刷新页面（重新载入菜单项）· 导出诊断包",
    retryable: false,
    report: true,
    event: "web.js.error",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-702 · Promise
pub const WEB_702: ErrorDef = ErrorDef {
    code: "NEMO-WEB-702",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "有一项操作没有完成",
    next_step: "重试",
    retryable: false,
    report: true,
    event: "web.js.rejection",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-703 · UI 模块
pub const WEB_703: ErrorDef = ErrorDef {
    code: "NEMO-WEB-703",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "部分界面没能加载，可继续使用其它功能",
    next_step: "刷新页面",
    retryable: false,
    report: true,
    event: "web.setup.failed",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-704 · 资源/白屏
pub const WEB_704: ErrorDef = ErrorDef {
    code: "NEMO-WEB-704",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "界面没有正常显示",
    next_step: "重新载入 · 导出诊断包",
    retryable: false,
    report: true,
    event: "web.white_screen",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-705 · hls.js
pub const WEB_705: ErrorDef = ErrorDef {
    code: "NEMO-WEB-705",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "浏览器版播放组件没加载出来",
    next_step: "刷新重试",
    retryable: true,
    report: true,
    event: "web.hls_load_failed",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-706 · IPC
pub const WEB_706: ErrorDef = ErrorDef {
    code: "NEMO-WEB-706",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "网页与原生通道出错",
    next_step: "刷新页面 · 重启应用",
    retryable: false,
    report: true,
    event: "web.ipc.failed",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-707 · 存储
pub const WEB_707: ErrorDef = ErrorDef {
    code: "NEMO-WEB-707",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "设置已生效但没能保存，重启后会丢失",
    next_step: "无",
    retryable: false,
    report: false,
    event: "web.storage.write_failed",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-WEB-708 · 浏览器版播放
pub const WEB_708: ErrorDef = ErrorDef {
    code: "NEMO-WEB-708",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "这些线路都播不了",
    next_step: "换台 · 添加新源",
    retryable: true,
    report: true,
    event: "web.playback.failed",
    ui: Some("card"),
    subsystem: Subsystem::Web,
};

/// NEMO-NET-801 · DNS
pub const NET_801: ErrorDef = ErrorDef {
    code: "NEMO-NET-801",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "网络没通（域名解析失败）",
    next_step: "重试 · 检查网络",
    retryable: true,
    report: true,
    event: "net.dns.failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-802 · 超时
pub const NET_802: ErrorDef = ErrorDef {
    code: "NEMO-NET-802",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "连接超时了，正在重试",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "net.timeout",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-803 · 断开
pub const NET_803: ErrorDef = ErrorDef {
    code: "NEMO-NET-803",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "对方断开了连接",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "net.disconnected",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-804 · 403
pub const NET_804: ErrorDef = ErrorDef {
    code: "NEMO-NET-804",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "对方拒绝了访问",
    next_step: "检查 Key / 无",
    retryable: false,
    report: true,
    event: "net.http.403",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-805 · 404
pub const NET_805: ErrorDef = ErrorDef {
    code: "NEMO-NET-805",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "地址失效了（可能是源已下线）",
    next_step: "换源",
    retryable: false,
    report: true,
    event: "net.http.404",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-806 · 5xx
pub const NET_806: ErrorDef = ErrorDef {
    code: "NEMO-NET-806",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "对方服务暂时不可用，正在重试",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "net.http.5xx",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-807 · 429
pub const NET_807: ErrorDef = ErrorDef {
    code: "NEMO-NET-807",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "请求太频繁被限流，正在等待",
    next_step: "自动等",
    retryable: true,
    report: true,
    event: "net.http.429",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-808 · TLS
pub const NET_808: ErrorDef = ErrorDef {
    code: "NEMO-NET-808",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "加密连接握手失败",
    next_step: "重试 · 导出诊断包",
    retryable: false,
    report: true,
    event: "net.tls.failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-NET-809 · 读体
pub const NET_809: ErrorDef = ErrorDef {
    code: "NEMO-NET-809",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "收到的内容不完整",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "net.body.read_failed",
    ui: Some("card"),
    subsystem: Subsystem::Sys,
};

/// NEMO-WIN-901 · 全屏
pub const WIN_901: ErrorDef = ErrorDef {
    code: "NEMO-WIN-901",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "切换到全屏没有成功",
    next_step: "重试 · 用窗口的全屏 / 最大化按钮",
    retryable: true,
    report: true,
    event: "win.fs.failed",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-902 · 窗口记忆
pub const WIN_902: ErrorDef = ErrorDef {
    code: "NEMO-WIN-902",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "窗口位置和大小不会被记住",
    next_step: "无",
    retryable: false,
    report: true,
    event: "win.autosave.disabled",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-903 · 键盘兜底
pub const WIN_903: ErrorDef = ErrorDef {
    code: "NEMO-WIN-903",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "快捷键可能不生效",
    next_step: "重启应用 · 菜单仍可用",
    retryable: false,
    report: true,
    event: "hotkey.fallback.missing",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-904 · 画中画
pub const WIN_904: ErrorDef = ErrorDef {
    code: "NEMO-WIN-904",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "画中画当前不可用",
    next_step: "无",
    retryable: false,
    report: true,
    event: "pip.unavailable",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-905 · 一起看
pub const WIN_905: ErrorDef = ErrorDef {
    code: "NEMO-WIN-905",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "一起看房间没能打开",
    next_step: "重试",
    retryable: true,
    report: true,
    event: "watch.open.failed",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-906 · 外部播放器
pub const WIN_906: ErrorDef = ErrorDef {
    code: "NEMO-WIN-906",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "本机没装 IINA / VLC / Infuse",
    next_step: "安装播放器 · 无",
    retryable: false,
    report: false,
    event: "open.no_player",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-907 · 外部播放器
pub const WIN_907: ErrorDef = ErrorDef {
    code: "NEMO-WIN-907",
    level: Level::Error,
    retry_exhausted_level: None,
    user_msg: "播放器没能打开这条地址",
    next_step: "重试 · 用浏览器打开",
    retryable: true,
    report: true,
    event: "open.failed",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-908 · 地址校验
pub const WIN_908: ErrorDef = ErrorDef {
    code: "NEMO-WIN-908",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "这条地址不能直接打开（只支持 http/https 绝对地址）",
    next_step: "无",
    retryable: false,
    report: false,
    event: "open.url_rejected",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-909 · 材质
pub const WIN_909: ErrorDef = ErrorDef {
    code: "NEMO-WIN-909",
    level: Level::Debug,
    retry_exhausted_level: None,
    user_msg: "（不弹界面 · ui: none）",
    next_step: "无",
    retryable: false,
    report: false,
    event: "watch.material.failed",
    ui: None,
    subsystem: Subsystem::Win,
};

/// NEMO-WIN-910 · 参数
pub const WIN_910: ErrorDef = ErrorDef {
    code: "NEMO-WIN-910",
    level: Level::Warn,
    retry_exhausted_level: None,
    user_msg: "操作缺少必填内容",
    next_step: "无",
    retryable: false,
    report: false,
    event: "ipc.param.missing",
    ui: Some("card"),
    subsystem: Subsystem::Win,
};

/// 全部 90 个码（顺序与 `docs/error-codes.md` 一致）。
pub const ALL: &[&ErrorDef] = &[
    &SYS_001,
    &SYS_002,
    &SYS_003,
    &SYS_010,
    &SYS_011,
    &SYS_012,
    &SYS_013,
    &SYS_015,
    &SYS_016,
    &SYS_017,
    &SYS_018,
    &MPV_101,
    &MPV_102,
    &MPV_103,
    &MPV_104,
    &MPV_105,
    &MPV_106,
    &MPV_107,
    &MPV_108,
    &MPV_109,
    &MPV_110,
    &MPV_111,
    &REL_201,
    &REL_202,
    &REL_203,
    &REL_204,
    &REL_205,
    &REL_206,
    &REL_207,
    &REL_208,
    &EPG_301,
    &EPG_302,
    &EPG_303,
    &REC_401,
    &REC_402,
    &REC_403,
    &REC_404,
    &REC_405,
    &REC_406,
    &REC_407,
    &REC_408,
    &REC_409,
    &REC_410,
    &REC_411,
    &REC_412,
    &REC_413,
    &REC_414,
    &REC_415,
    &REC_416,
    &REC_417,
    &UPD_501,
    &UPD_502,
    &UPD_503,
    &UPD_504,
    &UPD_505,
    &UPD_506,
    &UPD_507,
    &AI_601,
    &AI_602,
    &AI_603,
    &AI_604,
    &AI_605,
    &AI_606,
    &WEB_701,
    &WEB_702,
    &WEB_703,
    &WEB_704,
    &WEB_705,
    &WEB_706,
    &WEB_707,
    &WEB_708,
    &NET_801,
    &NET_802,
    &NET_803,
    &NET_804,
    &NET_805,
    &NET_806,
    &NET_807,
    &NET_808,
    &NET_809,
    &WIN_901,
    &WIN_902,
    &WIN_903,
    &WIN_904,
    &WIN_905,
    &WIN_906,
    &WIN_907,
    &WIN_908,
    &WIN_909,
    &WIN_910,
];

/// 全部错误码定义（校验脚本 / 单测用）。
#[allow(dead_code)] // 单测目前直接走 `ALL`；留着给将来的遍历型校验（如「所有码都有单测」）
pub fn all() -> &'static [&'static ErrorDef] {
    ALL
}

/// 按码取定义（码表外的值落 `NEMO-SYS-001`，不 panic —— 日志旁路不许把业务带崩）。
pub fn lookup(code: &str) -> &'static ErrorDef {
    for d in ALL {
        if d.code == code {
            return d;
        }
    }
    &SYS_001
}

/// 报告里用的恢复动作字符串（`nemo-err` 的 `nextStep` 就是它）。
pub fn next_step_of(def: &ErrorDef) -> &'static str {
    def.next_step
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T2①：90 个码、`code` 唯一、`event` 全局唯一且形态合法。
    #[test]
    fn registry_has_90_unique_codes_and_events() {
        assert_eq!(ALL.len(), 90, "码表应正好 90 条");
        let mut codes: Vec<&str> = ALL.iter().map(|d| d.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 90, "code 有重复");
        let mut events: Vec<&str> = ALL.iter().map(|d| d.event).collect();
        events.sort_unstable();
        events.dedup();
        assert_eq!(events.len(), 90, "event 有重复");
        for d in ALL {
            assert_eq!(lookup(d.code).code, d.code, "lookup 应命中 {}", d.code);
            let shape_ok = d.event.split('.').count() >= 2
                && d.event.split('.').all(|seg| {
                    !seg.is_empty()
                        && seg.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                });
            assert!(shape_ok, "{} 的 event 形态不合法：{}", d.code, d.event);
            assert!(d.code.starts_with("NEMO-"), "{} 缺 NEMO- 前缀", d.code);
        }
    }

    /// T2②：每个码都有用户文案与恢复动作（九列缺一不可）。
    #[test]
    fn every_code_has_user_msg_and_next_step() {
        for d in ALL {
            assert!(!d.user_msg.trim().is_empty(), "{} 缺用户可见文案", d.code);
            assert!(!d.next_step.trim().is_empty(), "{} 缺恢复动作", d.code);
        }
    }

    /// T2③：`ui: None` 正好 6 条，且就是码表里那 6 条「不弹界面」。
    #[test]
    fn ui_none_is_exactly_six() {
        let mut none: Vec<&str> = ALL.iter().filter(|d| d.ui.is_none()).map(|d| d.code).collect();
        none.sort_unstable();
        let mut want = vec![
            "NEMO-SYS-017",
            "NEMO-SYS-018",
            "NEMO-MPV-110",
            "NEMO-REL-207",
            "NEMO-WIN-909",
            "NEMO-REC-416",
        ];
        want.sort_unstable();
        assert_eq!(none, want, "ui:None 的 6 条被改了");
        // ui: Some 的行必须带「（不弹界面」以外的真人话
        for d in ALL.iter().filter(|d| d.ui.is_some()) {
            assert!(!d.user_msg.starts_with("（不弹界面"), "{} 标了 ui:card 却没有用户文案", d.code);
        }
    }

    /// 重试耗尽升级：码表里带 `→ ERROR` 的行才有 `retry_exhausted_level`。
    #[test]
    fn exhausted_level_only_on_arrow_rows() {
        let with: Vec<&str> = ALL
            .iter()
            .filter(|d| d.retry_exhausted_level.is_some())
            .map(|d| d.code)
            .collect();
        assert_eq!(with, vec!["NEMO-REL-202"], "带 → 的应只有 REL-202");
        assert_eq!(
            REL_202.retry_exhausted_level,
            Some(Level::Error),
            "REL-202 耗尽后应升 ERROR"
        );
    }

    #[test]
    fn lookup_unknown_falls_back_to_sys_001() {
        let d = lookup("NEMO-XXX-000");
        assert_eq!(d.code, "NEMO-SYS-001");
        assert_eq!(d.level, Level::Warn);
    }
}
