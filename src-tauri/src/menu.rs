//! 原生菜单栏。
//!
//! 与 Swift 版的分工完全一样：菜单只负责**发一个 action 字符串**出去，
//! 网页的 `15-menu.js` 收到后走 `cmds.run(action)`。所以加菜单项仍然是两步
//! （这里加 id + 网页 `cmds.on` 登记），不会在 Rust 侧长出一套业务判断。
//!
//! 差异：Swift 是「建一次菜单 + 逐个 setState 改勾选」；这里**整棵重建**。
//! 菜单项不到 40 个，重建成本可以忽略，而「勾选状态跟着 uistate 走」这件事
//! 少一套可变句柄就少一类状态不同步的 bug。
//!
//! ---
//!
//! **2026-12-13 按原版重排**（用户对照 Swift 版截图指出「目录和子菜单都和原版不同」）。
//! 迁移时这棵树是照「凭印象整理」写的，结果顶层从 6 个变成 7 个、命名换了三处、
//! 子菜单全被摊平。现在的原则只有一条：**以 `mac-app/main.swift` 的 `buildMenu()`
//! 为准，逐项对齐**（顶层顺序、标题、子菜单层级、文案、快捷键）。逐条对照见下面注释。
//!
//! 2026-12-17 菜单 V2（用户选定）：顶层重排为
//! 〔小丑鱼〕/ 播放 / 任务 / 外观 / 高级 / 关于（当日二改：外观挪到高级前）—— 与 SET-V2 设置七类对齐：
//!   外观 = 主题四档 / 五套配色 / 明暗 / 密度 / 重新载入 / 全屏；
//!   播放 = 原「播放」+「频道」合并；任务 = 我的任务 / 新建预约 / 录制默认时长 / 开播前提醒；
//!   高级 = AI 节目管家 / 节目指南 / 一起看；关于 = 关于面板 / 检查更新 / 键盘快捷键。
//!   每个菜单尾部「…设置…」深跳到设置对应分类（data-stab）。
//! （旧版顶层顺序曾是：〔应用菜单〕/ 播放 / 频道 / 显示 / 高级 / 关于。）
//! （迁移时曾多出一个「编辑」组，2026-12-13 用户要求删掉，理由与代价见下方注释。）
//! （也曾多出一个「窗口」组，我注释里还写过"原版是 7 个"—— 那是凭印象，原版就是 6 个。
//! 2026-12-13 同日删除。这两次都是同一个病因：**拿"一般 macOS 应用该有什么"代替读源码**。）
//!
//! 唯一与原版不同的地方：**画质增强三档带勾**（原版不带）。用户 2026-12-13 指定，
//! 为此网页 `pushUiState()` 也跟着多推了一个 `hq`（原版推不出当前档位，所以干脆不画勾）。
//!
//! 原生自己处理的四项不进网页命令表（Swift 侧同样是 native selector）：
//! `reload` / `fullscreen` / `recfolder` / `openurl`，见 `handle_native()`。

use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
#[cfg(not(windows))]
use tauri::menu::AboutMetadataBuilder;
use tauri::{AppHandle, Manager};

struct Flags {
    theme: String,
    density: String,
    fav_only: bool,
    resume: bool,
    hwdec: bool,
    /// 画质增强当前档位：off / std / sharp（网页 `pushUiState()` 推上来的）。
    hq: String,
    /// 外壳骨架：classic / focus / cinema / tv（2026-12-17 菜单 V2 起带勾）。
    layout: String,
    /// 配色皮肤：default / graphite / paper / celadon / indigo。
    skin: String,
    name_sort: bool,
    /// 录制默认时长（分钟，0 = 不限）。
    rec_dur: i64,
    /// 预约开播前提醒（分钟，0 = 不提醒）。
    book_remind: i64,
}

fn flags(state: &Value) -> Flags {
    let get = |k: &str| state.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let flag = |k: &str, d: bool| state.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    let num = |k: &str, d: i64| state.get(k).and_then(|v| v.as_i64()).unwrap_or(d);
    Flags {
        // 原版 `refreshMenuStates()` 的默认值就是 light / normal（不是 system），
        // 这里照抄 —— 它决定「菜单第一次打开时哪个档位带勾」。
        theme: {
            let t = get("theme");
            if t.is_empty() { "light".into() } else { t }
        },
        density: {
            let d = get("density");
            if d.is_empty() { "normal".into() } else { d }
        },
        fav_only: flag("favOnly", false),
        resume: flag("resume", false),
        hwdec: flag("hwdec", false),
        // 网页 `01-settings.js` 的默认值就是 off，这里照抄（第一次打开菜单时的勾位）
        hq: {
            let h = get("hq");
            if h.is_empty() { "off".into() } else { h }
        },
        layout: {
            let l = get("layout");
            if l.is_empty() { "classic".into() } else { l }
        },
        skin: {
            let k = get("skin");
            if k.is_empty() { "default".into() } else { k }
        },
        name_sort: flag("nameSort", false),
        rec_dur: num("recDur", 0),
        book_remind: num("bookRemind", 3),
    }
}

/// 建一棵完整菜单树（6 个顶层组 + 全部子项）。`with_tray_show = true` 只在 Windows 的
/// 托盘右键菜单用：6 组之上再加「显示主窗口」+ 分隔线（隐藏到托盘后除了左键点图标，
/// 菜单里也有显式入口）；其余条目与 macOS 菜单栏、网页顶栏「菜单」弹出的那棵逐项同源。
fn build_menu(app: &AppHandle, f: &Flags, with_tray_show: bool) -> tauri::Result<Menu<tauri::Wry>> {
    // ---- 〔小丑鱼〕应用菜单 ----
    // 2026-12-17 菜单 V2：关于 / 检查更新 / 键盘快捷键 移到独立一级「关于」菜单，
    // 这里只留 设置… / 隐藏 / 退出。数据与更新相关（导入配置、恢复全部默认）不进菜单，
    // 恢复默认是危险项，只在设置 › 数据与更新 里出现。
    let app_menu = {
        let settings = MenuItem::with_id(app, "settings", "设置…", true, Some("CmdOrCtrl+,"))?;
        let sep = PredefinedMenuItem::separator(app)?;
        // Windows 没有 macOS 那套「预定义菜单项」语义：muda 的 PredefinedMenuItem::hide
        // 在 Windows 上只是 ShowWindow(SW_HIDE)、quit 是 PostQuitMessage(0) —— 两者都
        // 不发 MenuEvent，也绕开 Tauri 的退出流程（不存窗口几何、不走 app.exit）。
        // 所以 Windows 分支换成普通项 + 自有 id，由 handle_native 在原生侧处理；
        // macOS 分支一字未动（系统菜单栏的 ⌘H / ⌘Q 语义仍由 PredefinedMenuItem 给）。
        #[cfg(windows)]
        {
            let hide = MenuItem::with_id(app, "win-hide", "隐藏小丑鱼", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "win-quit", "退出小丑鱼", true, None::<&str>)?;
            Submenu::with_items(app, "小丑鱼", true, &[&settings, &sep, &hide, &quit])?
        }
        #[cfg(not(windows))]
        {
            let hide = PredefinedMenuItem::hide(app, Some("隐藏小丑鱼"))?;
            let quit = PredefinedMenuItem::quit(app, Some("退出小丑鱼"))?;
            Submenu::with_items(app, "小丑鱼", true, &[&settings, &sep, &hide, &quit])?
        }
    };

    // ---- 编辑 ----
    // 用户 2026-12-13 明确要求删掉「编辑」组（原版没有）；⌘C/⌘V/⌘X/⌘A 由 hotkeys.rs
    // 用 sendAction 转发。gate 在 tools/test/menu-native.js 里反向钉住。

    // ---- 外观（2026-12-17 菜单 V2：原「显示」并入，主题/配色/明暗/密度/窗口） ----
    let theme = Submenu::with_items(
        app,
        "主题",
        true,
        &[
            &CheckMenuItem::with_id(
                app,
                "layout-classic",
                "原生",
                true,
                f.layout == "classic",
                None::<&str>,
            )?,
            &CheckMenuItem::with_id(
                app,
                "layout-focus",
                "深色",
                true,
                f.layout == "focus",
                None::<&str>,
            )?,
            &CheckMenuItem::with_id(
                app,
                "layout-cinema",
                "影院",
                true,
                f.layout == "cinema",
                None::<&str>,
            )?,
            &CheckMenuItem::with_id(
                app,
                "layout-tv",
                "TV",
                true,
                f.layout == "tv",
                None::<&str>,
            )?,
        ],
    )?;

    let skin = Submenu::with_items(
        app,
        "配色",
        true,
        &[
            &CheckMenuItem::with_id(app, "skin-default", "默认", true, f.skin == "default", None::<&str>)?,
            &CheckMenuItem::with_id(app, "skin-graphite", "石墨", true, f.skin == "graphite", None::<&str>)?,
            &CheckMenuItem::with_id(app, "skin-paper", "宣纸", true, f.skin == "paper", None::<&str>)?,
            &CheckMenuItem::with_id(app, "skin-celadon", "青瓷", true, f.skin == "celadon", None::<&str>)?,
            &CheckMenuItem::with_id(app, "skin-indigo", "靛蓝", true, f.skin == "indigo", None::<&str>)?,
        ],
    )?;

    let light = Submenu::with_items(
        app,
        "明暗",
        true,
        &[
            &CheckMenuItem::with_id(app, "theme-light", "浅色", true, f.theme == "light", None::<&str>)?,
            &CheckMenuItem::with_id(app, "theme-dark", "深色", true, f.theme == "dark", None::<&str>)?,
            &CheckMenuItem::with_id(
                app,
                "theme-system",
                "跟随系统",
                true,
                f.theme == "system",
                None::<&str>,
            )?,
        ],
    )?;

    let density = Submenu::with_items(
        app,
        "频道列表密度",
        true,
        &[
            &CheckMenuItem::with_id(
                app,
                "density-normal",
                "标准",
                true,
                f.density == "normal",
                None::<&str>,
            )?,
            &CheckMenuItem::with_id(
                app,
                "density-compact",
                "紧凑",
                true,
                f.density == "compact",
                None::<&str>,
            )?,
        ],
    )?;

    let appear = Submenu::with_items(
        app,
        "外观",
        true,
        &[
            &theme,
            &skin,
            &light,
            &PredefinedMenuItem::separator(app)?,
            &density,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "reload", "重新载入", true, Some("CmdOrCtrl+R"))?,
            // 全屏用 Ctrl+Cmd+F（原版是 .control + .command）。走 handle_native，理由见旧注释。
            &MenuItem::with_id(app, "fullscreen", "全屏", true, Some("Ctrl+CmdOrCtrl+F"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "settings-appearance", "外观设置…", true, None::<&str>)?,
        ],
    )?;

    // ---- 播放（2026-12-17 菜单 V2：原「播放」与「频道」两组并为一级） ----
    // 画质增强带勾：网页 `pushUiState()` 推 `hq`，这里用 CheckMenuItem。
    let hq = Submenu::with_items(
        app,
        "画质增强",
        true,
        &[
            &CheckMenuItem::with_id(app, "hq-off", "关", true, f.hq == "off", None::<&str>)?,
            &CheckMenuItem::with_id(app, "hq-std", "标准", true, f.hq == "std", None::<&str>)?,
            &CheckMenuItem::with_id(app, "hq-sharp", "锐化", true, f.hq == "sharp", None::<&str>)?,
        ],
    )?;

    let sleep = Submenu::with_items(
        app,
        "睡眠定时",
        true,
        &[
            &MenuItem::with_id(app, "sleep-off", "关闭定时", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep-30", "30 分钟后暂停", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep-60", "60 分钟后暂停", true, None::<&str>)?,
            &MenuItem::with_id(app, "sleep-90", "90 分钟后暂停", true, None::<&str>)?,
        ],
    )?;

    let play = Submenu::with_items(
        app,
        "播放",
        true,
        &[
            &MenuItem::with_id(app, "pause", "暂停 / 继续", true, Some("CmdOrCtrl+P"))?,
            &MenuItem::with_id(app, "retry", "重试当前频道", true, Some("Shift+CmdOrCtrl+R"))?,
            &MenuItem::with_id(app, "pip", "画中画", true, Some("Shift+CmdOrCtrl+P"))?,
            &PredefinedMenuItem::separator(app)?,
            &hq,
            &CheckMenuItem::with_id(
                app,
                "hwdec",
                "硬件解码（VideoToolbox）",
                true,
                f.hwdec,
                None::<&str>,
            )?,
            &MenuItem::with_id(
                app,
                "fav",
                "收藏 / 取消收藏当前频道",
                true,
                Some("Shift+CmdOrCtrl+D"),
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "prev", "上一频道", true, None::<&str>)?,
            &MenuItem::with_id(app, "next", "下一频道", true, None::<&str>)?,
            &MenuItem::with_id(app, "search", "搜索频道…", true, Some("CmdOrCtrl+F"))?,
            &PredefinedMenuItem::separator(app)?,
            &CheckMenuItem::with_id(app, "favonly", "只看收藏", true, f.fav_only, None::<&str>)?,
            &CheckMenuItem::with_id(app, "name-sort", "按名称排序", true, f.name_sort, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "volup", "音量 +", true, Some("CmdOrCtrl+="))?,
            &MenuItem::with_id(app, "voldown", "音量 −", true, Some("CmdOrCtrl+-"))?,
            &sleep,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "copy", "复制当前频道直链", true, Some("Shift+CmdOrCtrl+C"))?,
            &MenuItem::with_id(
                app,
                "openurl",
                "在浏览器打开当前直链",
                true,
                Some("Shift+CmdOrCtrl+O"),
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(
                app,
                "update",
                "更新播放清单",
                true,
                Some("Shift+CmdOrCtrl+U"),
            )?,
            &MenuItem::with_id(app, "sources", "源管理…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &CheckMenuItem::with_id(
                app,
                "resume",
                "启动时恢复上次频道",
                true,
                f.resume,
                None::<&str>,
            )?,
            &MenuItem::with_id(app, "settings-play", "播放与频道设置…", true, None::<&str>)?,
        ],
    )?;

    // ---- 任务（2026-12-17 菜单 V2：原「高级」里的预约/录制重命名并独立成组） ----
    let rec_dur = Submenu::with_items(
        app,
        "录制默认时长",
        true,
        &[
            &CheckMenuItem::with_id(app, "recdur-0", "不限", true, f.rec_dur == 0, None::<&str>)?,
            &CheckMenuItem::with_id(app, "recdur-30", "30 分钟", true, f.rec_dur == 30, None::<&str>)?,
            &CheckMenuItem::with_id(app, "recdur-60", "60 分钟", true, f.rec_dur == 60, None::<&str>)?,
            &CheckMenuItem::with_id(
                app,
                "recdur-120",
                "120 分钟",
                true,
                f.rec_dur == 120,
                None::<&str>,
            )?,
        ],
    )?;

    let remind = Submenu::with_items(
        app,
        "开播前提醒",
        true,
        &[
            &CheckMenuItem::with_id(app, "remind-0", "不提醒", true, f.book_remind == 0, None::<&str>)?,
            &CheckMenuItem::with_id(app, "remind-3", "3 分钟", true, f.book_remind == 3, None::<&str>)?,
            &CheckMenuItem::with_id(app, "remind-5", "5 分钟", true, f.book_remind == 5, None::<&str>)?,
        ],
    )?;

    let task = Submenu::with_items(
        app,
        "任务",
        true,
        &[
            &MenuItem::with_id(app, "rec", "我的任务…", true, Some("Shift+CmdOrCtrl+T"))?,
            &MenuItem::with_id(app, "book", "新建预约…", true, Some("Shift+CmdOrCtrl+B"))?,
            &PredefinedMenuItem::separator(app)?,
            &rec_dur,
            &remind,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "recfolder", "打开录制文件夹", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "settings-rec", "录制与预约设置…", true, None::<&str>)?,
        ],
    )?;

    // ---- 高级（2026-12-17 菜单 V2：原「高级」里的 AI / 节目指南 / 一起看 归入此组） ----
    let adv = Submenu::with_items(
        app,
        "高级",
        true,
        &[
            &MenuItem::with_id(app, "ai", "AI 节目管家…", true, Some("Shift+CmdOrCtrl+A"))?,
            &MenuItem::with_id(app, "epggrid", "节目指南…", true, Some("Shift+CmdOrCtrl+G"))?,
            &MenuItem::with_id(app, "watch", "一起看…", true, Some("Shift+CmdOrCtrl+W"))?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "settings-smart", "高级设置…", true, None::<&str>)?,
        ],
    )?;

    // ---- 关于（2026-12-17 菜单 V2 用户指定：独立一级菜单；弹窗带小丑鱼图标） ----
    let about = {
        let sep = PredefinedMenuItem::separator(app)?;
        let checkupd = MenuItem::with_id(app, "checkupd", "检查更新…", true, Some("CmdOrCtrl+U"))?;
        let keys = MenuItem::with_id(app, "settings-keys", "键盘快捷键…", true, None::<&str>)?;
        // Windows：muda 的 PredefinedMenuItem::about 是内置英文 TaskDialog（"Name:/Version:"），
        // 图标也不跟运行期切换；换成自有 id，由 win_icon::show_about 弹带当前图标的中文
        // TaskDialog（图标取当前选中的图稿，见 win_icon.rs）。
        #[cfg(windows)]
        {
            let about_item = MenuItem::with_id(app, "win-about", "关于小丑鱼", true, None::<&str>)?;
            Submenu::with_items(app, "关于", true, &[&about_item, &sep, &checkupd, &keys])?
        }
        // macOS：显式传 AboutMetadata.icon：系统标准 About 面板默认取 .app 包里的图标，
        // 开发包（/tmp/NemoDev.app）没有图标资源会退成系统通用图标；传进去就与包无关。
        #[cfg(not(windows))]
        {
            let about_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/256x256.png"))?;
            let about_meta = AboutMetadataBuilder::new()
                .name(Some("小丑鱼"))
                .version(Some(env!("CARGO_PKG_VERSION")))
                .copyright(Some("© 2026 小丑鱼 · Nemo"))
                .credits(Some("内置 libmpv 的 IPTV 直播客户端 · 非商业许可 NNCL-1.0"))
                .icon(Some(about_icon))
                .build();
            let about_item = PredefinedMenuItem::about(app, Some("关于小丑鱼"), Some(about_meta))?;
            Submenu::with_items(app, "关于", true, &[&about_item, &sep, &checkupd, &keys])?
        }
    };

    // 顶层 6 个：小丑鱼 / 播放 / 任务 / 外观 / 高级 / 关于（菜单 V2，2026-12-17 用户选定；外观在高级前）。
    // ⚠️ tools/test/menu-native.js 用正则取源码里**第一处** `Menu::with_items` 调用数顶层组数：
    //    这一支必须排在托盘那一支前面，且正好 6 项（别在它之前写带 `&[...])` 的注释）。
    if !with_tray_show {
        return Menu::with_items(app, &[&app_menu, &play, &task, &appear, &adv, &about]);
    }
    // Windows 托盘菜单 =「显示主窗口」+ 分隔线 + 同样的 6 组 + 末尾分隔线 +「退出小丑鱼」。
    // 托盘与弹窗各自独立建树，不共用子菜单句柄（同一个 HMENU 挂两个父菜单不是 Win32 支持的用法）。
    // 2026-12-19 用户要求「托盘栏图标，右击菜单底部放退出应用按钮」：底栏这颗是独立 id
    // `tray-quit`（不与「小丑鱼」子菜单里的 `win-quit` 共用 —— 同 id 在托盘树里会出现两次，
    // 事件回传按 id 路由分不清是哪一颗）；两者都走 win_shell::quit_app（存几何 + app.exit）。
    let show = MenuItem::with_id(app, "tray-show", "显示主窗口", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let tray_quit = MenuItem::with_id(app, "tray-quit", "退出小丑鱼", true, None::<&str>)?;
    Menu::with_items(app, &[&show, &sep, &app_menu, &play, &task, &appear, &adv, &about, &sep2, &tray_quit])
}

pub fn rebuild(app: &AppHandle, state: &Value) -> tauri::Result<()> {
    let f = flags(state);
    // Windows：无边框窗口没有系统菜单栏，`set_menu` 只会在窗口顶上挂一条原生菜单栏
    // （与网页顶栏打架）。这里建两棵同源的树：一棵存 `POPUP_MENU`，由网页顶栏的
    // 「菜单」按钮经 `menu_popup` 在鼠标处弹出（window.popup_menu）；一棵交给
    // `win_shell::set_tray_menu` 挂到托盘图标右键菜单上（与 macOS 菜单栏功能对齐）。
    // macOS 维持 app.set_menu 单棵。
    #[cfg(windows)]
    {
        remember(build_menu(app, &f, false)?);
        let tray = build_menu(app, &f, true)?;
        crate::win_shell::set_tray_menu(app, tray);
    }
    #[cfg(not(windows))]
    app.set_menu(build_menu(app, &f, false)?)?;
    // 每次重建都把「这一轮按哪套勾位建的」记一行，勾位与内核档位是否一致必须能查。
    crate::bridge::append_line(
        app,
        &format!(
            "[menu] 勾位 layout={} skin={} theme={} density={} hq={} hwdec={} favOnly={} resume={} nameSort={} recDur={} bookRemind={}",
            f.layout, f.skin, f.theme, f.density, f.hq, f.hwdec, f.fav_only, f.resume, f.name_sort, f.rec_dur, f.book_remind
        ),
    );
    Ok(())
}

/// 原生自己处理、**不进网页命令表**的菜单项（对应 Swift 的 native selector）。
///
/// 返回 `true` 表示已经处理掉了，调用方不要再往网页发（否则网页会提示
/// 「未登记的命令」——因为这几项本来就没有 `cmds.on`）。
///
/// 为什么这几项不交给网页：
///   * `reload` / `fullscreen` 是**壳**的能力，网页里没有对应 API；
///   * `recfolder` 要开 Finder，网页更没有权限；
///   * `openurl` 要先从网页取当前直链、再交给系统浏览器（WKWebView 不响应 target=_blank）。
pub fn handle_native(app: &AppHandle, id: &str) -> bool {
    match id {
        "reload" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval("location.reload()");
            }
            true
        }
        "fullscreen" => {
            if let Some(w) = app.get_webview_window("main") {
                let now = w.is_fullscreen().unwrap_or(false);
                if let Err(e) = w.set_fullscreen(!now) {
                    eprintln!("[menu] 切换全屏失败: {e}");
                }
            }
            true
        }
        "recfolder" => {
            if let Err(e) = crate::recording::open_root(app) {
                crate::bridge::append_line(app, &format!("[menu] 打开录制文件夹失败: {e}"));
            }
            true
        }
        "openurl" => {
            // 取直链必须问网页（当前频道只有它知道）。回传走已有的桥：
            // 网页 `__nemoCurrentURL()` → postMessage {action:'openurl'} → bridge 里开浏览器。
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval(
                    "(function(){try{var u=window.__nemoCurrentURL?window.__nemoCurrentURL():'';\
                     if(!u)return;var h=window.webkit&&window.webkit.messageHandlers&&\
                     window.webkit.messageHandlers.iptv;if(h)h.postMessage({action:'openurl',url:u});\
                     }catch(e){}})()",
                );
            }
            true
        }
        // ---- Windows 专属：托盘 / 弹窗菜单里的「显示主窗口 / 隐藏 / 退出 / 关于」 ----
        // macOS 的隐藏 / 退出 / 关于是 PredefinedMenuItem（系统菜单栏语义），不会发来这些 id。
        #[cfg(windows)]
        "tray-show" => {
            crate::win_shell::show_main(app);
            true
        }
        #[cfg(windows)]
        "win-hide" => {
            crate::win_shell::hide_main(app);
            true
        }
        #[cfg(windows)]
        "win-quit" => {
            crate::win_shell::quit_app(app);
            true
        }
        #[cfg(windows)]
        "tray-quit" => {
            crate::win_shell::quit_app(app);
            true
        }
        #[cfg(windows)]
        "win-about" => {
            crate::win_icon::show_about(app);
            true
        }
        _ => false,
    }
}

/// uistate 变了就重建一次菜单。
pub fn apply_state(app: &AppHandle, state: &Value) {
    if let Err(e) = rebuild(app, state) {
        eprintln!("[menu] 重建失败: {e}");
    }
}

/// Windows：最近一次建好的菜单树（每次 `uistate` 变化 `rebuild` 都会换一份新的）。
///
/// 为什么不直接 `app.set_menu`：Windows 上的 set_menu 是把 HMENU 挂到窗口菜单栏，
/// 无边框 + 自绘顶栏的设计里那条系统菜单栏没有位置。弹出式（popup_menu）复用
/// 同一棵树、同一批 id，`on_menu_event` 的回调路径与 macOS 完全一致。
#[cfg(windows)]
static POPUP_MENU: std::sync::Mutex<Option<Menu<tauri::Wry>>> = std::sync::Mutex::new(None);

#[cfg(windows)]
fn remember(menu: Menu<tauri::Wry>) {
    *POPUP_MENU.lock().unwrap() = Some(menu);
}

/// Windows：网页顶栏「菜单」按钮 → 在鼠标处弹出原生菜单。
///
/// 注意 popup 出来的菜单**不保证**执行 accelerator（muda 的加速键只在 win32 菜单栏
/// 的消息环里生效），所以快捷键一律走网页 `keydown`（50-bindings.js / 51-keys.js），
/// 菜单项只负责发 id。这与 docs/windows-port.md 的「键盘」一节一致。
#[tauri::command]
pub fn menu_popup(window: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(windows)]
    {
        let guard = POPUP_MENU.lock().unwrap();
        match guard.as_ref() {
            Some(m) => window
                .popup_menu(m)
                .map_err(|e| format!("弹出菜单失败：{e}")),
            None => Err("菜单尚未安装".into()),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Err("menu_popup 仅在 Windows 使用".into())
    }
}

/// 首次安装菜单（此时还没有 uistate，用默认勾选）。
pub fn install(app: &AppHandle) {
    let empty = Value::Null;
    match rebuild(app, &empty) {
        Ok(()) => log_top_titles(app),
        Err(e) => eprintln!("[menu] 安装失败: {e}"),
    }
    schedule_strip_system_items(app.clone());
}

/// 启动后几个时间点各清一次 AppKit 注入的系统项（详见 `mpv::view::strip_menu_junk`）。
///
/// 为什么是几个**绝对**时间点而不是按固定间隔轮询：注入只发生在窗口激活那一刻
/// （Swift 版实测落在启动后 1~3 秒），之后不会再长出来。扫多了纯属浪费。
fn schedule_strip_system_items(app: AppHandle) {
    {
        let a0 = app.clone();
        let _ = a0.clone().run_on_main_thread(move || {
            // 第一次立刻扫：有些注入在建菜单那一刻就完成了。
            // 这一次**无论有没有都记一行** —— 0 条也是一条证据（说明清理跑了、且这次没注入），
            // 否则「日志里没有这行」到底是没跑还是没注入，事后分不清。
            let n = crate::mpv::view::strip_menu_junk();
            crate::bridge::append_line(&a0, &format!("[menu] AppKit 注入项首次扫描：清掉 {n} 条"));
        });
    }
    std::thread::spawn(move || {
        for wait in [1200u64, 1800, 3000, 9000] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            let a = app.clone();
            let _ = a.clone().run_on_main_thread(move || {
                let n = crate::mpv::view::strip_menu_junk();
                if n > 0 {
                    crate::bridge::append_line(&a, &format!("[menu] 清掉 AppKit 注入项 {n} 条"));
                }
            });
        }
    });
}

/// 当前「网页顶栏菜单按钮弹出的那棵树」：macOS 是 app.menu()；Windows 是 POPUP_MENU
/// （app.menu() 在 Windows 上没有 install 过，返回 None，托盘/弹窗那棵树才是真的）。
fn current_menu(app: &AppHandle) -> Option<Menu<tauri::Wry>> {
    #[cfg(windows)]
    {
        let _ = app;
        POPUP_MENU.lock().ok().and_then(|g| g.clone())
    }
    #[cfg(not(windows))]
    {
        app.menu()
    }
}

/// 启动时把顶层菜单标题写一行进 tick.log。
///
/// 为什么值得写：macOS 上 ⌘C/⌘V/⌘X/⌘A 走**菜单栏动作**，网页侧收不到任何事件、
/// 控制台也不报错。迁移时漏掉编辑组，症状是「输入框里粘贴不了」，而唯一的现场
/// 就是「菜单里到底有没有编辑」。有这一行，`grep 顶层= tick.log` 就能自证，
/// 不必靠人把界面点一遍 —— 脚本化按键需要辅助功能授权，多数机器上给不了。
fn log_top_titles(app: &AppHandle) {
    let Some(menu) = current_menu(app) else { return };
    let mut titles: Vec<String> = Vec::new();
    for item in menu.items().unwrap_or_default() {
        if let tauri::menu::MenuItemKind::Submenu(s) = item {
            titles.push(s.text().unwrap_or_default());
        }
    }
    crate::bridge::append_line(app, &format!("[menu] 顶层={}", titles.join("/")));
    // 结构自述（2026-12-13）：用户对照 Swift 版指出「目录和子菜单都不同」。
    // 「像不像原版」不能靠人一眼一眼对 —— 把整棵树的层级压成一行落盘，
    // 拿 `main.swift buildMenu()` 的清单逐段比就行，脚本也能断言。
    // 形如：播放{暂停 / 继续,重试当前频道,画中画,画质增强{关,标准,锐化},…}
    crate::bridge::append_line(app, &format!("[menu] 结构={}", describe_menu(&menu)));
}

/// 把菜单树压成一行：`标题{子项,子项}`，分隔符用 `,`，子菜单用 `{}` 嵌套。
fn describe_menu(menu: &Menu<tauri::Wry>) -> String {
    fn walk(items: &[tauri::menu::MenuItemKind<tauri::Wry>]) -> String {
        let mut out: Vec<String> = Vec::new();
        for it in items {
            match it {
                tauri::menu::MenuItemKind::Submenu(s) => {
                    out.push(format!(
                        "{}{{{}}}",
                        s.text().unwrap_or_default(),
                        walk(&s.items().unwrap_or_default())
                    ));
                }
                tauri::menu::MenuItemKind::Predefined(p) => {
                    // 只留「真有标题」的分隔线之外的东西：分隔线记作 —
                    let t = p.text().unwrap_or_default();
                    out.push(if t.trim().is_empty() { "—".into() } else { t });
                }
                // 勾选项前面加 ✓：这样「画质增强当前是哪一档」也能从日志里自证，
                // 不必靠人开菜单看一眼（冒烟脚本据此断言）。
                tauri::menu::MenuItemKind::Check(c) => out.push(format!(
                    "{}{}",
                    if c.is_checked().unwrap_or(false) { "✓" } else { "" },
                    c.text().unwrap_or_default()
                )),
                tauri::menu::MenuItemKind::Icon(i) => out.push(i.text().unwrap_or_default()),
                tauri::menu::MenuItemKind::MenuItem(m) => out.push(m.text().unwrap_or_default()),
            }
        }
        out.join(",")
    }
    walk(&menu.items().unwrap_or_default())
}
