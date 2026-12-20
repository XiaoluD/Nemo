/*
 * nemowiz.c - Nemo installer wizard overlay (prototype C, "brand immersive").
 *
 * A 32-bit NSIS plugin (cdecl exports, 5-argument NSIS plugin signature) that
 * paints a fully custom dark UI on top of the NSIS installer window and drives
 * the wizard flow:
 *
 *   C1 welcome -> C2 location + options -> C3 installing -> C4 done
 *
 * NSIS still owns the actual installation (sections, registry, shortcuts,
 * uninstaller).  This plugin only draws and reports the user's choices back
 * to the script (`wizard.nsh`).
 *
 * Language: Simplified Chinese is the default (wizard.nsh forces
 * $LANGUAGE 2052 before calling Page1).  Only an explicit English id (1033)
 * starts in English.  Every page carries a [中文][English] switch in the
 * top-left corner that flips W.isZh live; `GetLang` reports the final value
 * so wizard.nsh can sync $LANGUAGE before the (hidden) stock pages run.
 *
 * Build the committed DLL from src-tauri/nsis/wizard (Zig 0.17.1 as a
 * 32-bit cross compiler; no MSVC x86 toolchain needed):
 *
 *   ../../../../_tools/zig/ziglang/zig.exe cc -target x86-windows-gnu -shared -O2 \
 *     -o ../plugins/x86-unicode/NemoWiz.dll nemowiz.c \
 *     -lgdiplus -luser32 -lgdi32 -lole32 -luuid -lshell32 -ladvapi32
 *
 * (delete the emitted NemoWiz.pdb / nemowiz.lib afterwards; only the DLL is
 * tracked).  Pure C + GDI+ flat API: no C++ runtime, the DLL unloads cleanly.
 */
#include "wiz_gfx.h"
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shobjidl.h>

/* ---------------------------------------------------------------------- */
/* NSIS plugin glue                                                       */
/* ---------------------------------------------------------------------- */

/* NSIS unloads a plugin DLL right after each plugin call unless the plugin
 * registers a callback through extra_parameters::RegisterPluginCallback.
 * We keep the DLL resident for the whole installer run so that the overlay
 * window (whose wndproc lives here) and our state stay valid between calls. */
typedef struct {
    int *exec_flags;
    void *ExecuteCodeSegment;
    void *validate_filename;
    int (__stdcall *RegisterPluginCallback)(HMODULE, UINT_PTR (__cdecl *)(int));
} nsis_extra_t;

static UINT_PTR __cdecl on_nspim(int msg)
{
    (void)msg;
    return 0;
}

static void keep_loaded(void *extra)
{
    static int done = 0;
    nsis_extra_t *ep;
    HMODULE hm = NULL;
    if (done || !extra) return;
    ep = (nsis_extra_t *)extra;
    if (!ep->RegisterPluginCallback) return;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                            (LPCWSTR)(const void *)&on_nspim, &hm))
        return;
    if (ep->RegisterPluginCallback(hm, on_nspim) == 0) done = 1;
}

typedef struct nsis_stack { struct nsis_stack *next; wchar_t text[1024]; } nsis_stack_t;

static void pop_str(void *top, wchar_t *out, int cap)
{
    nsis_stack_t *st = *(nsis_stack_t **)top;
    if (!st) { if (cap > 0) out[0] = 0; return; }
    wcopy(out, cap, st->text);
    *(nsis_stack_t **)top = st->next;
}

static void push_str(void *top, const wchar_t *s)
{
    nsis_stack_t *st = (nsis_stack_t *)GlobalAlloc(GPTR, sizeof(nsis_stack_t));
    if (!st) return;
    st->next = *(nsis_stack_t **)top;
    wcopy(st->text, 1024, s);
    *(nsis_stack_t **)top = st;
}

/* ---------------------------------------------------------------------- */
/* state                                                                  */
/* ---------------------------------------------------------------------- */

#define WIZ_W 560.0f
#define WIZ_H 370.0f

enum { ST_NONE = 0, ST_WELCOME, ST_OPTIONS, ST_INSTALL, ST_ERROR, ST_DONE };
enum {
    IT_NONE = 0,
    IT_CANCEL, IT_NEXT, IT_BACK, IT_INSTALL, IT_CHANGE,
    IT_PILL_DESK, IT_PILL_START, IT_PILL_RUN,
    IT_CANCEL_INSTALL, IT_CLOSE_ERR, IT_DONE, IT_LAUNCH,
    IT_LANG_ZH, IT_LANG_EN,
    IT_MODE_USER, IT_MODE_ALL
};

/* Who the install is for.  MODE_USER: per-user install into %LOCALAPPDATA%,
 * no elevation (the installer manifest is asInvoker).  MODE_ALL: machine-wide
 * install into C:\Program Files\NemoTV; the wizard only picks the folder and
 * then hands over to an elevated copy of setup.exe (/ALLUSERS), which owns the
 * actual Program Files + HKLM + all-users shortcut work. */
enum { MODE_USER = 0, MODE_ALL = 1 };
#define MAX_ITEMS 14

typedef struct { int id; float x, y, w, h; int disabled; } Item;

typedef struct {
    HWND parent, hwnd;
    int dpi;
    float scale;
    int pw, ph;                 /* physical back buffer size */

    int state;
    int modal_done;
    int live;                   /* wizard owns the parent window (X is ours to handle) */
    LONG_PTR origParentProc;    /* parent #32770 proc before our subclass hook */
    int parentHooked;
    wchar_t action[32];

    int isZh;
    wchar_t appVer[40];
    wchar_t prevVer[64];
    wchar_t verKind[16];        /* "new" | "same" | "upgrade" | "downgrade" (from wizard.nsh) */
    wchar_t instDir[600];
    wchar_t defaultDir[600];    /* per-user default folder offered when instDir is not writable */
    wchar_t sharedDir[600];     /* all-users default folder: %ProgramFiles%\NemoTV */
    int mode;                   /* MODE_USER | MODE_ALL */
    unsigned long long requiredBytes;
    wchar_t pkgSize[32];        /* e.g. "47.4 MB" */

    int optDesk, optStart, optRun;
    unsigned long long freeBytes;
    int spaceOk;
    int dirWritable;            /* 1 when this user can create/write W.instDir */

    /* installing */
    int filesDone;
    int kernelDone;
    int stage;                  /* 0 copying, 1 registry, 2 shortcuts, 3 finishing */
    double shownPct, targetPct;
    int pctEstimated;           /* 1 when the stock progress bar is not driving targetPct */
    DWORD animStart, lastPaint, lastPctDrawn;
    int lastStageDrawn;
    wchar_t curFile[300];
    wchar_t errDetail[600];

    /* interaction */
    int hot, pressed, focus, kbd, tracking;
    Item items[MAX_ITEMS];
    int nitems;
    int primaryId;

    /* gdi+ */
    void *bits;                 /* render buffer: g_gfx + g_pix draw here */
    void *front;                /* published frame: memcpy'd from bits when a */
                                /* frame is complete; paint() only reads this */
    unsigned int *bg;
    GpBitmap *bmp;
    void *tmpbits;
    GpBitmap *tmpbmp;
    GpGraphics *tmpg;
    int tpm, tpmH;
    ULONG_PTR gdipToken;
    int gdipUp;

    int paintedOnce;
} Wizard;

static Wizard W;

/* NSIS runs `Section Install` (which calls NemoWiz::Pump / NemoWiz::Stage
 * after every extracted file and per phase) on a worker thread, while the
 * overlay window - its 33 ms timer (on_timer) and all mouse/keyboard input -
 * lives on the installer UI thread.  Both sides render: without a lock two
 * threads draw into the same GpGraphics / back buffer at once and GDI+ emits
 * patchy, half-cleared frames.  Every entry point that touches the frame
 * (render_all, paint, hit-testing) serialises on this section, which is also
 * recursive, so a handler re-entering on the owning thread keeps working. */
static CRITICAL_SECTION g_cs;
static LONG g_csState;   /* 0 = not created, 1 = creating, 2 = ready */

static void wiz_lock(void)
{
    for (;;) {
        LONG s = g_csState;
        if (s == 2) break;
        if (s == 0 && InterlockedCompareExchange(&g_csState, 1, 0) == 0) {
            InitializeCriticalSection(&g_cs);
            g_csState = 2;
            break;
        }
        Sleep(0);
    }
    EnterCriticalSection(&g_cs);
}

static void wiz_unlock(void)
{
    LeaveCriticalSection(&g_cs);
}

/* ---------------------------------------------------------------------- */
/* strings                                                                */
/* ---------------------------------------------------------------------- */

static const wchar_t *zh(const wchar_t *z, const wchar_t *e) { return W.isZh ? z : e; }

/* ---------------------------------------------------------------------- */
/* helpers                                                                */
/* ---------------------------------------------------------------------- */

static int wends(const wchar_t *s, const wchar_t *suffix)
{
    int n = wlen(s), m = wlen(suffix);
    if (m > n) return 0;
    return memcmp(s + n - m, suffix, (size_t)m * sizeof(wchar_t)) == 0;
}

static int wcontains(const wchar_t *s, const wchar_t *sub)
{
    int n = wlen(s), m = wlen(sub), i;
    if (m == 0 || m > n) return 0;
    for (i = 0; i + m <= n; i++) {
        if (memcmp(s + i, sub, (size_t)m * sizeof(wchar_t)) == 0) return 1;
    }
    return 0;
}

static void fmt_size(unsigned long long bytes, wchar_t *out)
{
    if (bytes >= 1073741824ULL) {
        unsigned long long t = (bytes * 10ULL + 536870912ULL) / 1073741824ULL;
        wsprintfW(out, L"%u.%u GB", (unsigned)(t / 10), (unsigned)(t % 10));
    } else {
        unsigned long long t = (bytes * 10ULL + 524288ULL) / 1048576ULL;
        wsprintfW(out, L"%u.%u MB", (unsigned)(t / 10), (unsigned)(t % 10));
    }
}

static void update_space(void)
{
    wchar_t probe[600];
    int guard = 0;
    wcopy(probe, 600, W.instDir);
    W.freeBytes = 0;
    while (guard++ < 64) {
        ULARGE_INTEGER avail, total, freeb;
        if (GetDiskFreeSpaceExW(probe, &avail, &total, &freeb)) {
            W.freeBytes = avail.QuadPart;
            break;
        }
        int n = wlen(probe);
        while (n > 0 && probe[n - 1] == L'\\') { probe[--n] = 0; }
        while (n > 0 && probe[n - 1] != L'\\') { probe[--n] = 0; }
        if (n == 0) break;
        if (n >= 2 && probe[n - 1] == L':') {
            /* stripped to "C:" -> retry as "C:\" */
            if (n + 2 < 600) { probe[n] = L'\\'; probe[n + 1] = 0; }
        }
        if (n == 3 && probe[1] == L':' && probe[2] == L'\\') {
            ULARGE_INTEGER a2, t2, f2;
            if (GetDiskFreeSpaceExW(probe, &a2, &t2, &f2)) W.freeBytes = a2.QuadPart;
            break;
        }
    }
    W.spaceOk = (W.freeBytes >= W.requiredBytes + 8ULL * 1024ULL * 1024ULL);
}

/* Can this (non-elevated) user create files in "dir"?  The per-user installer
 * runs with the caller's token, so a folder such as C:\Program Files\Nemo can
 * be picked in the folder dialog and still refuse every write.  Probe the
 * closest existing ancestor with a temp file + a temp sub folder instead of
 * letting NSIS discover it one stock "Error opening file for writing" box per
 * extracted file.  Never leaves anything behind. */
static int dir_writable(const wchar_t *dir)
{
    wchar_t base[620], probe[700], sub[700];
    DWORD pid = GetCurrentProcessId();
    DWORD attr;
    HANDLE h;
    int n;
    if (!dir || !dir[0]) return 0;
    wcopy(base, 620, dir);
    n = wlen(base);
    while (n > 3 && base[n - 1] == L'\\') base[--n] = 0;
    if (n == 2 && base[1] == L':') { base[2] = L'\\'; base[3] = 0; n = 3; }
    while (n > 0) {
        attr = GetFileAttributesW(base);
        if (attr != INVALID_FILE_ATTRIBUTES) {
            if (!(attr & FILE_ATTRIBUTE_DIRECTORY)) return 0;  /* a file occupies the folder path */
            break;
        }
        if (n <= 3) return 0;
        n--;
        while (n > 0 && base[n - 1] != L'\\') n--;
        base[n] = 0;
    }
    if (n == 0) return 0;
    if (base[n - 1] != L'\\') { base[n] = L'\\'; base[n + 1] = 0; }
    wsprintfW(probe, L"%s.nemo-write-probe-%lu.tmp", base, (unsigned long)pid);
    h = CreateFileW(probe, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, NULL);
    if (h == INVALID_HANDLE_VALUE) return 0;
    CloseHandle(h);
    DeleteFileW(probe);
    wsprintfW(sub, L"%s.nemo-write-probe-%lu.d", base, (unsigned long)pid);
    if (!CreateDirectoryW(sub, NULL)) return 0;
    RemoveDirectoryW(sub);
    return 1;
}

/* Is the current process running with an elevated (administrator) token?
 * The installer manifest is asInvoker, so the interactive wizard is never
 * elevated; only the /ALLUSERS child copy of setup.exe is. */
static int is_elevated(void)
{
    HANDLE tok = NULL;
    TOKEN_ELEVATION te;
    DWORD n = 0;
    int r = 0;
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)) {
        if (GetTokenInformation(tok, TokenElevation, &te, sizeof(te), &n)) r = te.TokenIsElevated ? 1 : 0;
        CloseHandle(tok);
    }
    return r;
}

/* Start `file` with `params` through the UAC "runas" verb.  Returns 1 when the
 * elevated child was started, 0 when the user declined the UAC prompt (or the
 * launch failed).  wait != 0 blocks until that child exits and reports its exit
 * code through *exitcode (used by the uninstaller hand-over so the caller can
 * clean up afterwards). */
static int run_elevated(const wchar_t *file, const wchar_t *params, int wait, DWORD *exitcode)
{
    SHELLEXECUTEINFOW sei;
    if (!file || !file[0]) return 0;
    ZeroMemory(&sei, sizeof(sei));
    sei.cbSize = sizeof(sei);
    sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    sei.lpVerb = L"runas";
    sei.lpFile = file;
    sei.lpParameters = params && params[0] ? params : NULL;
    sei.nShow = SW_SHOWNORMAL;
    if (!ShellExecuteExW(&sei) || !sei.hProcess) return 0;
    if (wait) {
        DWORD ec = 0;
        WaitForSingleObject(sei.hProcess, INFINITE);
        if (GetExitCodeProcess(sei.hProcess, &ec) && exitcode) *exitcode = ec;
    }
    CloseHandle(sei.hProcess);
    return 1;
}

/* Localised message box the scripts can call without carrying UTF-8 strings
 * (NSIS scripts here stay ASCII-only; the plugin owns every localised word). */
static void info_box(const wchar_t *key)
{
    int zhUi = W.appVer[0] ? W.isZh : 1;   /* before Page1 nothing is loaded: default to Chinese */
    if (lstrcmpW(key, L"needadmin") == 0) {
        MessageBoxW(NULL,
            zhUi ? L"安装给所有用户需要管理员权限。\n\n刚才没有获得管理员授权，安装已取消。\n如仍要装给所有用户，请重新点「开始安装」并在系统弹出的确认框里选「是」；或改用「仅我使用」。"
                 : L"Installing for all users needs administrator rights.\n\nAdministrator approval was not granted, so setup stopped.\nClick Install again and choose Yes in the Windows prompt, or pick \"Only me\".",
            zhUi ? L"需要管理员权限" : L"Administrator rights needed",
            MB_ICONWARNING | MB_OK);
    } else if (lstrcmpW(key, L"needadmin_remove") == 0) {
        MessageBoxW(NULL,
            zhUi ? L"这台电脑上原来是为「所有用户」安装的（程序在 C:\\Program Files\\NemoTV）。\n\n改为「仅我使用」需要管理员权限先把旧版本卸载掉，刚才没有获得授权，安装已取消。\n请重新点「开始安装」并在系统确认框里选「是」，或者继续选择「本机所有用户」。"
                 : L"Nemo was previously installed for all users (in C:\\Program Files\\NemoTV).\n\nSwitching to \"Only me\" needs administrator rights to remove that copy first. Approval was not granted, so setup stopped.\nClick Install again and choose Yes in the Windows prompt, or keep \"All users on this PC\".",
            zhUi ? L"需要管理员权限" : L"Administrator rights needed",
            MB_ICONWARNING | MB_OK);
    } else if (lstrcmpW(key, L"needadmin_uninstall") == 0) {
        MessageBoxW(NULL,
            zhUi ? L"小丑鱼是为「本机所有用户」安装的，卸载需要管理员权限。\n\n刚才没有获得授权，卸载已取消。"
                 : L"Nemo is installed for all users on this PC; uninstalling it needs administrator rights.\n\nApproval was not granted, so uninstall stopped.",
            zhUi ? L"需要管理员权限" : L"Administrator rights needed",
            MB_ICONWARNING | MB_OK);
    }
}

/* Append src to dst (dst always stays NUL-terminated). */
static void wcat(wchar_t *dst, int cap, const wchar_t *src)
{
    int n = wlen(dst), i = 0;
    if (!src) return;
    while (src[i] && n < cap - 1) dst[n++] = src[i++];
    dst[n] = 0;
}

/* Nearest existing ancestor directory of "dir" (so the shell folder dialog
 * opens somewhere that really exists instead of falling back to whatever
 * folder it last remembered).  Empty when nothing exists. */
static void existing_ancestor(const wchar_t *dir, wchar_t *out, int cap)
{
    wchar_t tmp[620];
    int n;
    out[0] = 0;
    if (!dir || !dir[0]) return;
    wcopy(tmp, 620, dir);
    n = wlen(tmp);
    while (n > 3 && tmp[n - 1] == L'\\') tmp[--n] = 0;
    if (n == 2 && tmp[1] == L':') { tmp[2] = L'\\'; tmp[3] = 0; n = 3; }
    while (n > 1) {
        DWORD a = GetFileAttributesW(tmp);
        if (a != INVALID_FILE_ATTRIBUTES) {
            if (a & FILE_ATTRIBUTE_DIRECTORY) wcopy(out, cap, tmp);
            return;
        }
        if (n <= 3) return;
        n--;
        while (n > 0 && tmp[n - 1] != L'\\') n--;
        tmp[n] = 0;
        if (n == 2 && tmp[1] == L':') { tmp[2] = L'\\'; tmp[3] = 0; n = 3; }
    }
}

/* ---------------------------------------------------------------------- */
/* back buffer                                                            */
/* ---------------------------------------------------------------------- */

static void free_buffer(void)
{
    if (W.bmp) { GdipDisposeImage((GpImage *)W.bmp); W.bmp = NULL; }
    if (W.bits) { GlobalFree(W.bits); W.bits = NULL; }
    if (W.front) { GlobalFree(W.front); W.front = NULL; }
    if (W.tmpbmp) { GdipDisposeImage((GpImage *)W.tmpbmp); W.tmpbmp = NULL; }
    if (W.tmpbits) { GlobalFree(W.tmpbits); W.tmpbits = NULL; }
    if (W.tmpg) { GdipDeleteGraphics(W.tmpg); W.tmpg = NULL; }
    g_gfx = NULL;
    g_pix = NULL;
    g_bg = NULL;
}

static void fill_background(void)
{
    /* radial-gradient(120% 95% at 86% -12%, #3d1c0c 0%, #1d1411 50%, #120e0c 100%) */
    const float cx = 0.86f * (float)W.pw, cy = -0.12f * (float)W.ph;
    const float rx = 1.20f * (float)W.pw, ry = 0.95f * (float)W.ph;
    int x, y;
    for (y = 0; y < W.ph; y++) {
        float ny = ((float)y + 0.5f - cy) / ry;
        for (x = 0; x < W.pw; x++) {
            float nx = ((float)x + 0.5f - cx) / rx;
            float t = sqrtf(nx * nx + ny * ny);
            float r, g, b;
            if (t < 0.5f) {
                float u = t / 0.5f;
                r = 0x3d + (0x1d - 0x3d) * u; g = 0x1c + (0x14 - 0x1c) * u; b = 0x0c + (0x11 - 0x0c) * u;
            } else {
                float u = (t - 0.5f) / 0.5f; if (u > 1.0f) u = 1.0f;
                r = 0x1d + (0x12 - 0x1d) * u; g = 0x14 + (0x0e - 0x14) * u; b = 0x11 + (0x0c - 0x11) * u;
            }
            g_bg[y * W.pw + x] = 0xFF000000u | ((unsigned int)((int)(r + 0.5f) & 0xFF) << 16)
                               | ((unsigned int)((int)(g + 0.5f) & 0xFF) << 8) | (unsigned int)((int)(b + 0.5f) & 0xFF);
        }
    }
}

static int make_buffer(void)
{
    int pw = (int)(WIZ_W * W.scale + 0.5f), ph = (int)(WIZ_H * W.scale + 0.5f);
    if (pw <= 0 || ph <= 0) return 0;
    if (W.bits && W.front && W.pw == pw && W.ph == ph && W.bmp) return 1;
    free_buffer();
    W.pw = pw; W.ph = ph;
    W.bits = GlobalAlloc(GPTR, (SIZE_T)pw * ph * 4);
    W.front = GlobalAlloc(GPTR, (SIZE_T)pw * ph * 4);
    W.bg = (unsigned int *)GlobalAlloc(GPTR, (SIZE_T)pw * ph * 4);
    if (!W.bits || !W.front || !W.bg) return 0;
    g_pix = (unsigned int *)W.bits;
    g_bg = W.bg;
    g_pw = pw; g_ph = ph; g_scale = W.scale;
    if (GdipCreateBitmapFromScan0(pw, ph, pw * 4, PixelFormat32bppPARGB, (BYTE *)W.bits, &W.bmp) != Ok) return 0;
    if (GdipGetImageGraphicsContext((GpImage *)W.bmp, &g_gfx) != Ok) return 0;
    fill_background();
    /* scratch bitmap for gradient text */
    W.tpm = (int)(360 * W.scale + 0.5f);
    W.tpmH = (int)(140 * W.scale + 0.5f);
    W.tmpbits = GlobalAlloc(GPTR, (SIZE_T)W.tpm * W.tpmH * 4);
    if (W.tmpbits && GdipCreateBitmapFromScan0(W.tpm, W.tpmH, W.tpm * 4, PixelFormat32bppPARGB, (BYTE *)W.tmpbits, &W.tmpbmp) == Ok) {
        GdipGetImageGraphicsContext((GpImage *)W.tmpbmp, &W.tmpg);
    }
    return 1;
}

static void reset_frame(void)
{
    memcpy(g_pix, g_bg, (size_t)W.pw * W.ph * 4);
    GdipResetWorldTransform(g_gfx);
    GdipSetSmoothingMode(g_gfx, SmoothingModeAntiAlias);
    GdipSetPixelOffsetMode(g_gfx, PixelOffsetModeHalf);
    GdipSetTextRenderingHint(g_gfx, TextRenderingHintAntiAlias);
    GdipSetCompositingQuality(g_gfx, CompositingQualityHighSpeed);
    GdipScaleWorldTransform(g_gfx, W.scale, W.scale, MatrixOrderAppend);
}

static void present(void)
{
    InvalidateRect(W.hwnd, NULL, FALSE);
}

static void ensure_caption(void)
{
    wchar_t want[96], cur[128];
    if (!W.parent) return;
    if (W.isZh) wsprintfW(want, L"小丑鱼 %s 安装", W.appVer);
    else wsprintfW(want, L"Nemo %s Setup", W.appVer);
    cur[0] = 0;
    GetWindowTextW(W.parent, cur, 128);
    if (lstrcmpW(cur, want) != 0) SetWindowTextW(W.parent, want);
}

static void render_and_update(void)
{
    if (!W.hwnd || !W.bmp) return;
    ensure_caption();
    present();
    UpdateWindow(W.hwnd);
}

/* ---------------------------------------------------------------------- */
/* items & focus                                                          */
/* ---------------------------------------------------------------------- */

static void add_item(int id, float x, float y, float w, float h, int disabled)
{
    if (W.nitems >= MAX_ITEMS) return;
    Item *it = &W.items[W.nitems++];
    it->id = id; it->x = x; it->y = y; it->w = w; it->h = h; it->disabled = disabled;
}

static const Item *find_item(int id)
{
    int i;
    for (i = 0; i < W.nitems; i++) if (W.items[i].id == id) return &W.items[i];
    return NULL;
}

static int hit_item_xy(float dx, float dy)
{
    int i, hit = IT_NONE;
    wiz_lock();
    for (i = W.nitems - 1; i >= 0; i--) {
        Item *it = &W.items[i];
        if (it->disabled) continue;
        if (dx >= it->x && dx < it->x + it->w && dy >= it->y && dy < it->y + it->h) { hit = it->id; break; }
    }
    wiz_unlock();
    return hit;
}

static int hit_item_screen(int sx, int sy)
{
    POINT pt; pt.x = sx; pt.y = sy;
    ScreenToClient(W.hwnd, &pt);
    return hit_item_xy((float)pt.x / W.scale, (float)pt.y / W.scale);
}

/* mouse messages carry client coordinates (lParam), not screen coordinates;
   only GetMessagePos() in WM_SETCURSOR is in screen space */
static int hit_item_client(int cx, int cy)
{
    return hit_item_xy((float)cx / W.scale, (float)cy / W.scale);
}

/* focus order per state (button ids in tab order) */
static void focus_list(int *ids, int *n)
{
    *n = 0;
    if (W.state == ST_WELCOME) { ids[(*n)++] = IT_CANCEL; ids[(*n)++] = IT_NEXT; }
    else if (W.state == ST_OPTIONS) {
        ids[(*n)++] = IT_MODE_USER; ids[(*n)++] = IT_MODE_ALL;
        ids[(*n)++] = IT_CHANGE; ids[(*n)++] = IT_PILL_DESK; ids[(*n)++] = IT_PILL_START; ids[(*n)++] = IT_PILL_RUN;
        ids[(*n)++] = IT_BACK; ids[(*n)++] = IT_INSTALL;
    } else if (W.state == ST_DONE) {
        if (W.optRun) { ids[(*n)++] = IT_DONE; ids[(*n)++] = IT_LAUNCH; } else { ids[(*n)++] = IT_DONE; }
    } else if (W.state == ST_ERROR) { ids[(*n)++] = IT_CLOSE_ERR; }
    else if (W.state == ST_INSTALL) { ids[(*n)++] = IT_CANCEL_INSTALL; }
    /* the language switch is reachable with Tab on every page */
    ids[(*n)++] = IT_LANG_ZH; ids[(*n)++] = IT_LANG_EN;
}

static void enter_state(int st)
{
    W.state = st;
    W.hot = IT_NONE;
    W.pressed = IT_NONE;
    W.items[0].id = IT_NONE;
    W.nitems = 0;
    W.primaryId = IT_NONE;
    W.focus = W.primaryId;
    if (st == ST_WELCOME) W.primaryId = IT_NEXT;
    else if (st == ST_OPTIONS) W.primaryId = IT_INSTALL;
    else if (st == ST_DONE) W.primaryId = W.optRun ? IT_LAUNCH : IT_DONE;
    else if (st == ST_ERROR) W.primaryId = IT_CLOSE_ERR;
    else if (st == ST_INSTALL) W.primaryId = IT_CANCEL_INSTALL;
    W.focus = W.primaryId;
}

/* ---------------------------------------------------------------------- */
/* drawing helpers (design coordinates)                                   */
/* ---------------------------------------------------------------------- */

static void draw_focus_ring(float x, float y, float w, float h, float r)
{
    stroke_round(x - 2.5f, y - 2.5f, w + 5.0f, h + 5.0f, r + 2.5f, ARGB_RGB(255, 178, 138), 1.4f);
}

typedef struct {
    float textW;
    float backW;
    float backX;
} ButtonPos;

/* Primary button (gradient). Returns geometry for hit rect etc. */
static ButtonPos draw_primary(const wchar_t *label, float x, float y, int hot, int pressed, int focused, int disabled)
{
    ButtonPos bp;
    float tw = 0, th = 0;
    wmeasure(label, 13.0f, 1, 0, &tw, &th);
    tw += 13.0f * 0.10f; /* breathing space for GDI+ trailing gap */
    float bw = tw + 44.0f;
    float bh = 38.0f;
    bp.textW = tw; bp.backW = bw; bp.backX = x;
    if (disabled) {
        fill_round(x, y, bw, bh, 11.0f, ARGB_RGB(58, 42, 34));
        wtext(label, x + 22.0f, y + bh / 2.0f, 13.0f, 1, 0, ARGB_RGB(142, 120, 106), 0);
        if (focused) draw_focus_ring(x, y, bw, bh, 11.0f);
        return bp;
    }
    float dy = pressed ? 1.0f : 0.0f;
    if (!pressed) {
        unsigned int cr = 232, cg = 89, cb = 12;
        GdipFlush(g_gfx, FlushIntentionSync);
        float a = hot ? 0.42f : 0.30f;
        glow(x + bw / 2.0f, y + bh * 0.72f + 6.0f, bw * 0.60f, bh * 0.70f, cr, cg, cb, a, 1.0f);
    }
    ARGB cTop, cBot;
    if (pressed) { cTop = ARGB_RGB(0xE0, 0x54, 0x0A); cBot = ARGB_RGB(0xC8, 0x4A, 0x08); }
    else if (hot) { cTop = ARGB_RGB(0xFF, 0x99, 0x6E); cBot = ARGB_RGB(0xF2, 0x63, 0x17); }
    else { cTop = ARGB_RGB(0xFF, 0x8A, 0x5C); cBot = ARGB_RGB(0xE8, 0x59, 0x0C); }
    if (pressed) fill_round(x, y + 1.0f, bw, bh, 11.0f, ARGB_RGB(0x9A, 0x38, 0x06));
    grad_round(x, y + dy, bw, bh, 11.0f, 1, (ARGB[]){ cTop, cBot }, (float[]){ 0.0f, 1.0f }, 2);
    wtext(label, x + 22.0f, y + dy + bh / 2.0f, 13.0f, 1, 0, ARGB_RGB(0xFF, 0xFF, 0xFF), 0);
    if (focused) draw_focus_ring(x, y + dy, bw, bh, 11.0f);
    return bp;
}

static float primary_width(const wchar_t *label)
{
    float tw = 0, th = 0;
    wmeasure(label, 13.0f, 1, 0, &tw, &th);
    return tw + 13.0f * 0.10f + 44.0f;
}

/* Ghost / text button. x = left of text content; pad = horizontal padding included in hit rect. */
static float draw_text_button(const wchar_t *label, float textX, float y, float h, int hot, int pressed, int focused, float textPx, float padLeft, float padRight)
{
    float tw = 0, th = 0;
    wmeasure(label, textPx, 0, 0, &tw, &th);
    tw += textPx * 0.08f;
    float rx = textX - padLeft, rw = tw + padLeft + padRight;
    ARGB col = ARGB_RGB(0xA8, 0x91, 0x7F);
    if (pressed) col = ARGB_RGB(0x8C, 0x76, 0x66);
    else if (hot) col = ARGB_RGB(0xFF, 0xD9, 0xC4);
    if (pressed) fill_round(rx, y, rw, h, 9.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x1A));
    else if (hot) fill_round(rx, y, rw, h, 9.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x0E));
    wtext(label, textX, y + h / 2.0f + (pressed ? 0.5f : 0.0f), textPx, 0, 0, col, 0);
    if (focused) draw_focus_ring(rx, y, rw, h, 9.0f);
    return tw;
}

/* second style: small solid button (the "更改…" button) */
static float small_button_width(const wchar_t *label)
{
    float tw = 0, th = 0;
    wmeasure(label, 12.0f, 1, 0, &tw, &th);
    return tw + 12.0f * 0.08f + 24.0f;
}

static void draw_small_button(const wchar_t *label, float x, float y, int hot, int pressed, int focused)
{
    float bw = small_button_width(label), bh = 30.0f;
    ARGB bg = pressed ? ARGB_RGB(0x26, 0x1B, 0x15) : (hot ? ARGB_RGB(0x3B, 0x2A, 0x21) : ARGB_RGB(0x2E, 0x21, 0x1A));
    ARGB bd = pressed ? ARGB_RGB(0x4A, 0x37, 0x2C) : (hot ? ARGB_RGB(0x67, 0x4C, 0x3C) : ARGB_RGB(0x4A, 0x37, 0x2C));
    fill_round(x, y + (pressed ? 1.0f : 0.0f), bw, bh, 8.0f, bg);
    stroke_round(x + 0.5f, y + (pressed ? 1.0f : 0.0f) + 0.5f, bw - 1.0f, bh - 1.0f, 7.5f, bd, 1.0f);
    wtext(label, x + 12.0f, y + (pressed ? 1.0f : 0.0f) + bh / 2.0f, 12.0f, 1, 0, ARGB_RGB(0xF4, 0xEC, 0xE6), 0);
    if (focused) draw_focus_ring(x, y, bw, bh, 8.0f);
}

/* Pill toggle */
static float pill_width(const wchar_t *label)
{
    float tw = 0, th = 0;
    wmeasure(label, 12.0f, 0, 0, &tw, &th);
    return tw + 12.0f * 0.08f + 38.0f;
}

static void draw_pill(const wchar_t *label, float x, float y, int on, int hot, int pressed, int focused)
{
    float w = pill_width(label), h = 32.0f;
    float off = pressed ? 0.5f : 0.0f;
    if (on) {
        fill_round(x, y + off, w, h, 16.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x1F));
        stroke_round(x + 0.5f, y + off + 0.5f, w - 1.0f, h - 1.0f, 15.5f, hot ? ARGB_A(ARGB_RGB(255, 122, 84), 0xB4) : ARGB_A(ARGB_RGB(255, 122, 84), 0x80), 1.0f);
    } else {
        fill_round(x, y + off, w, h, 16.0f, ARGB_RGB(0x1C, 0x15, 0x12));
        stroke_round(x + 0.5f, y + off + 0.5f, w - 1.0f, h - 1.0f, 15.5f, hot ? ARGB_RGB(0x5E, 0x47, 0x3A) : ARGB_RGB(0x3A, 0x2B, 0x23), 1.0f);
    }
    float dcx = x + 12.0f + 3.5f, dcy = y + off + 16.0f;
    if (on) {
        fill_circle(dcx, dcy, 6.5f, ARGB_A(ARGB_RGB(255, 122, 84), 0x2E));
        fill_circle(dcx, dcy, 3.5f, ARGB_RGB(0xFF, 0x7A, 0x54));
    } else {
        fill_circle(dcx, dcy, 3.5f, ARGB_RGB(0x5A, 0x45, 0x38));
    }
    wtext(label, x + 26.0f, y + off + 16.0f, 12.0f, 0, 0, on ? ARGB_RGB(0xFF, 0xD9, 0xC4) : ARGB_RGB(0x9C, 0x86, 0x76), 0);
    if (focused) draw_focus_ring(x, y, w, h, 16.0f);
}

/* Step dots top-right: 4 dots, active is an orange 16px pill */
static void draw_dots(int active)
{
    int i;
    float widths[4], total = 0, x;
    for (i = 0; i < 4; i++) { widths[i] = (i == active) ? 16.0f : 6.0f; total += widths[i]; }
    total += 5.0f * 3.0f;
    x = 560.0f - 24.0f - total;
    for (i = 0; i < 4; i++) {
        fill_round(x, 19.0f, widths[i], 6.0f, 3.0f, (i == active) ? ARGB_RGB(0xFF, 0x7A, 0x54) : ARGB_RGB(0x3C, 0x2E, 0x27));
        x += widths[i] + 5.0f;
    }
}

/* Language switch: [中文][English] segments, top-left corner on every page */
static float lang_seg_width(const wchar_t *label)
{
    float tw = 0, th = 0;
    wmeasure(label, 11.5f, 1, 0, &tw, &th);
    return tw + 11.5f * 0.08f + 22.0f;
}

static void draw_lang_seg(const wchar_t *label, float x, float y, int on, int hot, int pressed, int focused)
{
    float w = lang_seg_width(label), h = 26.0f;
    float off = pressed ? 0.5f : 0.0f;
    if (on) {
        fill_round(x, y + off, w, h, 13.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x24));
        stroke_round(x + 0.5f, y + off + 0.5f, w - 1.0f, h - 1.0f, 12.5f, ARGB_A(ARGB_RGB(255, 122, 84), hot ? 0xB4 : 0x80), 1.0f);
    } else {
        fill_round(x, y + off, w, h, 13.0f, ARGB_RGB(0x1C, 0x15, 0x12));
        stroke_round(x + 0.5f, y + off + 0.5f, w - 1.0f, h - 1.0f, 12.5f, hot ? ARGB_RGB(0x5E, 0x47, 0x3A) : ARGB_RGB(0x3A, 0x2B, 0x23), 1.0f);
    }
    wtext(label, x + 11.0f, y + off + h / 2.0f, 11.5f, 1, 0, on ? ARGB_RGB(0xFF, 0xD9, 0xC4) : ARGB_RGB(0x9C, 0x86, 0x76), 0);
    if (focused) draw_focus_ring(x, y, w, h, 13.0f);
}

static void draw_lang_switch(void)
{
    const wchar_t *lblZh = L"中文";
    const wchar_t *lblEn = L"English";
    float x = 24.0f, y = 14.0f;
    float w1 = lang_seg_width(lblZh), w2 = lang_seg_width(lblEn);
    draw_lang_seg(lblZh, x, y, W.isZh, W.hot == IT_LANG_ZH, W.pressed == IT_LANG_ZH, W.kbd && W.focus == IT_LANG_ZH);
    add_item(IT_LANG_ZH, x, y, w1, 26.0f, 0);
    draw_lang_seg(lblEn, x + w1 + 4.0f, y, !W.isZh, W.hot == IT_LANG_EN, W.pressed == IT_LANG_EN, W.kbd && W.focus == IT_LANG_EN);
    add_item(IT_LANG_EN, x + w1 + 4.0f, y, w2, 26.0f, 0);
}

/* Gradient-filled text (decorative percentage / brand numbers) */
static void draw_grad_text(const wchar_t *s, float x, float cy, float px, ARGB top, ARGB bot)
{
    if (!W.tmpbmp || !W.tmpg) { wtext(s, x, cy, px, 1, 0, ARGB_RGB(255, 255, 255), 0); return; }
    GdipFlush(g_gfx, FlushIntentionSync);
    memset(W.tmpbits, 0, (size_t)W.tpm * W.tpmH * 4);
    GdipResetWorldTransform(W.tmpg);
    GdipSetSmoothingMode(W.tmpg, SmoothingModeAntiAlias);
    GdipSetTextRenderingHint(W.tmpg, TextRenderingHintAntiAlias);
    GdipScaleWorldTransform(W.tmpg, W.scale, W.scale, MatrixOrderAppend);
    GpGraphics *save = g_gfx;
    g_gfx = W.tmpg;
    wtext(s, 0.0f, 60.0f, px, 1, 0, 0xFFFFFFFFu, 0);
    g_gfx = save;
    GdipFlush(W.tmpg, FlushIntentionSync);
    /* composite */
    int px0 = (int)(x * W.scale + 0.5f);
    int py0 = (int)((cy - 60.0f) * W.scale + 0.5f);
    int ty, tx;
    for (ty = 0; ty < W.tpmH; ty++) {
        int dy = py0 + ty;
        if (dy < 0 || dy >= W.ph) continue;
        float designY = (float)dy / W.scale;
        float t = (designY - (cy - px * 0.5f)) / px;
        t = clampf(t, 0.0f, 1.0f);
        float r = (float)((top >> 16) & 0xFF) + ((float)((bot >> 16) & 0xFF) - (float)((top >> 16) & 0xFF)) * t;
        float g = (float)((top >> 8) & 0xFF) + ((float)((bot >> 8) & 0xFF) - (float)((top >> 8) & 0xFF)) * t;
        float b = (float)(top & 0xFF) + ((float)(bot & 0xFF) - (float)(top & 0xFF)) * t;
        unsigned int *src = ((unsigned int *)W.tmpbits) + ty * W.tpm;
        for (tx = 0; tx < W.tpm; tx++) {
            unsigned int sp = src[tx];
            if (!sp) continue;
            float a = (float)((sp >> 24) & 0xFF) / 255.0f;
            blend_px(px0 + tx, dy, (unsigned int)r, (unsigned int)g, (unsigned int)b, a);
        }
    }
}

/* ---------------------------------------------------------------------- */
/* state renderers                                                        */
/* ---------------------------------------------------------------------- */

static void render_welcome(void)
{
    const float cx = 280.0f;
    const float cyArea = 185.0f;
    float w, h, tw, th;
    const wchar_t *tag;

    /* build tagline depending on previous installation */
    wchar_t vLine[160], tagBuf[260];
    wchar_t sz[32];
    /* Wizard.verKind is decided by wizard.nsh with SemverCompare (new / same /
       upgrade / downgrade); fall back to a plain compare when it is absent. */
    {
        const wchar_t *kind = W.verKind[0] ? W.verKind : (W.prevVer[0] ? (lstrcmpW(W.prevVer, W.appVer) == 0 ? L"same" : L"upgrade") : L"new");
        if (lstrcmpW(kind, L"same") == 0) {
            wsprintfW(tagBuf, zh(L"已安装 %s，继续将覆盖重装；频道与设置都会保留。", L"%s is already installed; continuing reinstalls over it. Channels and settings are kept."), W.appVer);
        } else if (lstrcmpW(kind, L"upgrade") == 0) {
            wsprintfW(tagBuf, zh(L"从 %s 更新到 %s；频道与设置都会保留。", L"Updating from %s to %s. Channels and settings are kept."), W.prevVer, W.appVer);
        } else if (lstrcmpW(kind, L"downgrade") == 0) {
            wsprintfW(tagBuf, zh(L"将从 %s 降级到 %s（覆盖安装）；频道与设置都会保留。", L"Downgrading from %s to %s (installs over it). Channels and settings are kept."), W.prevVer, W.appVer);
        } else {
            wcopy(tagBuf, 260, zh(L"频道、节目单、回看，一次装好。", L"Channels, guide and catch-up, installed in one go."));
        }
    }
    if (W.isZh) wsprintfW(vLine, L"%s \u00b7 Windows x64 \u00b7 \u5b89\u88c5\u5305 %s", W.appVer, W.pkgSize);
    else wsprintfW(vLine, L"%s \u00b7 Windows x64 \u00b7 installer %s", W.appVer, W.pkgSize);
    (void)sz;

    const float hLogo = 60.0f, gap = 8.0f, hH3 = 26.0f * 1.2f, hV = 12.0f * 1.55f, hTag = 12.5f * 1.55f, hBtn = 38.0f;
    float blockH = hLogo + (gap + 4.0f) + hH3 + gap + hV + (gap + 2.0f) + hTag + (gap + 14.0f) + hBtn;
    float y = cyArea - blockH / 2.0f;
    float logoY = y;
    y += hLogo;

    /* orange shadow + gradient tile */
    glow(cx, logoY + 30.0f + 11.0f, 50.0f, 34.0f, 232, 89, 12, 0.38f, 1.0f);
    {
        GpPointF p1, p2;
        p1.X = cx - 30.0f; p1.Y = logoY;
        p2.X = cx + 30.0f; p2.Y = logoY + 60.0f;
        ARGB cols[3] = { ARGB_RGB(0xFF, 0x8A, 0x5C), ARGB_RGB(0xE8, 0x59, 0x0C), ARGB_RGB(0xB8, 0x40, 0x0A) };
        REAL pos[3] = { 0.0f, 0.55f, 1.0f };
        GpLineGradient *br = NULL;
        GdipCreateLineBrush(&p1, &p2, cols[0], cols[2], WrapModeTileFlipXY, &br);
        GdipSetLinePresetBlend(br, cols, pos, 3);
        GpPointF pts[4 * (RR_SEG + 1) + 2];
        int n = rr_points(cx - 30.0f, logoY, 60.0f, 60.0f, 16.0f, pts);
        GdipFillPolygon(g_gfx, (GpBrush *)br, pts, n, FillModeWinding);
        GdipDeleteBrush((GpBrush *)br);
    }
    draw_fish(cx, logoY + 30.0f, 34.0f, ARGB_RGB(0xFF, 0xFF, 0xFF), ARGB_RGB(0xE0, 0x54, 0x0A));

    y += gap + 4.0f;
    wtext_c(zh(L"小丑鱼", L"Nemo"), cx, y + hH3 / 2.0f, 26.0f, 1, 0, ARGB_RGB(0xF4, 0xEC, 0xE6), NULL);
    y += hH3 + gap;
    wtext_c(vLine, cx, y + hV / 2.0f, 12.0f, 0, 0, ARGB_RGB(0xC9, 0xB3, 0xA4), NULL);
    y += hV + gap + 2.0f;
    wtext_c(tagBuf, cx, y + hTag / 2.0f, 12.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), NULL);
    y += hTag + gap + 14.0f;

    /* buttons row: [取消][继续安装 →] centred, gap 10 */
    const wchar_t *lblCancel = zh(L"取消", L"Cancel");
    const wchar_t *lblNext = zh(L"继续安装 →", L"Continue →");
    wmeasure(lblCancel, 12.5f, 0, 0, &tw, &th);
    tw += 12.5f * 0.08f;
    float cancelW = tw + 16.0f;
    float nextW = primary_width(lblNext);
    float rowW = cancelW + 10.0f + nextW;
    float bx = cx - rowW / 2.0f;
    draw_text_button(lblCancel, bx + 8.0f, y, 38.0f, W.hot == IT_CANCEL, W.pressed == IT_CANCEL, W.kbd && W.focus == IT_CANCEL, 12.5f, 8.0f, 8.0f);
    add_item(IT_CANCEL, bx, y, cancelW, 38.0f, 0);
    draw_primary(lblNext, bx + cancelW + 10.0f, y, W.hot == IT_NEXT, W.pressed == IT_NEXT, W.kbd && W.focus == IT_NEXT, 0);
    add_item(IT_NEXT, bx + cancelW + 10.0f, y, nextW, 38.0f, 0);
    (void)w; (void)h; (void)tag;
}

static void render_options(void)
{
    const float x0 = 26.0f, x1 = 534.0f, cw = x1 - x0;
    float y = 48.0f;   /* below the language switch (y 14..40) */

    /* title */
    float titleTop = y + 8.0f, hTitle = 20.0f * 1.3f;
    wtext(zh(L"安装到哪个文件夹？", L"Where should Nemo be installed?"), x0, titleTop + hTitle / 2.0f, 20.0f, 1, 0, ARGB_RGB(0xF4, 0xEC, 0xE6), 0);
    y = titleTop + hTitle;

    /* sub: explains the selected scope */
    float subTop = y + 2.0f, hSub = 12.5f * 1.55f;
    wtext(W.mode == MODE_ALL
              ? zh(L"装给这台电脑上的所有用户：需要管理员权限，安装时会弹出系统确认框。",
                   L"For everyone on this PC: needs admin rights \u2014 Windows asks for confirmation.")
              : zh(L"只装给当前用户，不需要管理员权限；升级时会沿用这个位置。",
                   L"For the current user only \u2014 no admin rights needed. Upgrades keep this folder."),
          x0, subTop + hSub / 2.0f, 12.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
    y = subTop + hSub;

    /* who is it for: [仅我使用] [本机所有用户] */
    float modeTop = y + 8.0f, modeH = 32.0f;
    {
        const wchar_t *lblU = zh(L"仅我使用", L"Only me");
        const wchar_t *lblA = zh(L"本机所有用户", L"All users on this PC");
        float px = x0, pw;
        pw = pill_width(lblU);
        draw_pill(lblU, px, modeTop, W.mode == MODE_USER, W.hot == IT_MODE_USER, W.pressed == IT_MODE_USER, W.kbd && W.focus == IT_MODE_USER);
        add_item(IT_MODE_USER, px, modeTop, pw, modeH, 0);
        px += pw + 8.0f;
        pw = pill_width(lblA);
        draw_pill(lblA, px, modeTop, W.mode == MODE_ALL, W.hot == IT_MODE_ALL, W.pressed == IT_MODE_ALL, W.kbd && W.focus == IT_MODE_ALL);
        add_item(IT_MODE_ALL, px, modeTop, pw, modeH, 0);
    }
    y = modeTop + modeH;

    /* path box */
    float boxTop = y + 10.0f, boxH = 42.0f;
    fill_round(x0, boxTop, cw, boxH, 11.0f, ARGB_RGB(0x21, 0x18, 0x14));
    stroke_round(x0 + 0.5f, boxTop + 0.5f, cw - 1.0f, boxH - 1.0f, 10.5f, ARGB_RGB(0x3A, 0x2B, 0x23), 1.0f);
    draw_folder(x0 + 12.0f, boxTop + 21.0f - 8.0f, 16.0f, ARGB_RGB(0xFF, 0x7A, 0x54));
    {
        const wchar_t *lblChange = zh(L"更改…", L"Change…");
        float bw = small_button_width(lblChange);
        float cbx = x1 - 6.0f - bw;
        float cby = boxTop + (boxH - 30.0f) / 2.0f;
        float ptx = x0 + 12.0f + 16.0f + 9.0f;
        float ptw = cbx - 9.0f - ptx;
        wtext_clip(W.instDir, ptx, boxTop + boxH / 2.0f, ptw, 12.0f, 0, 1, ARGB_RGB(0xF4, 0xEC, 0xE6), 1);
        draw_small_button(lblChange, cbx, cby, W.hot == IT_CHANGE, W.pressed == IT_CHANGE, W.kbd && W.focus == IT_CHANGE);
        add_item(IT_CHANGE, cbx, cby, bw, 30.0f, 0);
    }
    y = boxTop + boxH;

    /* meta row */
    float metaTop = y + 8.0f, hMeta = 11.5f * 1.55f, metaCy = metaTop + hMeta / 2.0f;
    {
        float mx = x0, mw, mh;
        wchar_t buf[96];
        const wchar_t *st = W.spaceOk ? zh(L"● 空间充足", L"● Enough space") : zh(L"● 空间不足", L"● Not enough space");
        ARGB stc = W.spaceOk ? ARGB_RGB(0x7D, 0xDC, 0x9A) : ARGB_RGB(0xFF, 0x8A, 0x8A);
        wmeasure(st, 11.5f, 1, 0, &mw, &mh);
        wtext(st, mx, metaCy, 11.5f, 1, 0, stc, 0);
        mx += mw + 11.5f * 0.10f + 12.0f;

        fmt_size(W.requiredBytes, buf);
        if (W.isZh) { wchar_t b2[128]; wsprintfW(b2, L"需要 %s", buf); wcopy(buf, 96, b2); }
        else { wchar_t b2[128]; wsprintfW(b2, L"Requires %s", buf); wcopy(buf, 96, b2); }
        wmeasure(buf, 11.5f, 0, 0, &mw, &mh);
        wtext(buf, mx, metaCy, 11.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
        mx += mw + 11.5f * 0.08f + 12.0f;

        fmt_size(W.freeBytes, buf);
        if (W.isZh) { wchar_t b2[128]; wsprintfW(b2, L"可用 %s", buf); wcopy(buf, 96, b2); }
        else { wchar_t b2[128]; wsprintfW(b2, L"%s free", buf); wcopy(buf, 96, b2); }
        wtext(buf, mx, metaCy, 11.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
    }
    y = metaTop + hMeta;

    /* pills */
    float pillTop = y + 8.0f, pillH = 32.0f;
    {
        const wchar_t *labels[3];
        int states[3], ids[3];
        float px = x0;
        int i;
        labels[0] = zh(L"桌面快捷方式", L"Desktop shortcut");
        labels[1] = zh(L"开始菜单", L"Start menu");
        labels[2] = zh(L"完成后启动", L"Launch when done");
        states[0] = W.optDesk; states[1] = W.optStart; states[2] = W.optRun;
        ids[0] = IT_PILL_DESK; ids[1] = IT_PILL_START; ids[2] = IT_PILL_RUN;
        for (i = 0; i < 3; i++) {
            float pw = pill_width(labels[i]);
            draw_pill(labels[i], px, pillTop, states[i], W.hot == ids[i], W.pressed == ids[i], W.kbd && W.focus == ids[i]);
            add_item(ids[i], px, pillTop, pw, pillH, 0);
            px += pw + 8.0f;
        }
    }

    /* inline notice when the chosen folder is not writable for this user.
     * Not shown for "all users": that install runs elevated after C2, so the
     * current (unelevated) token's write access says nothing about it. */
    if (W.mode == MODE_USER && !W.dirWritable) {
        float wy = pillTop + pillH + 15.0f;
        wtext(zh(L"\u25CF 这个文件夹无法写入（需要管理员权限，小丑鱼只装给当前用户）。",
                 L"\u25CF This folder needs admin rights; Nemo installs per user."),
              x0, wy, 12.0f, 1, 0, ARGB_RGB(0xFF, 0x8A, 0x8A), 0);
        wtext(zh(L"点「开始安装」会自动改装到默认位置，或点「更改…」换一个文件夹。",
                 L"Install switches to the default folder, or click Change\u2026 to pick another."),
              x0, wy + 19.0f, 11.5f, 0, 0, ARGB_RGB(0xE8, 0x9A, 0x8A), 0);
    }

    /* foot pinned to bottom: content bottom = 370 - 20 = 350, buttons h 38 */
    float footY = 350.0f - 38.0f;
    {
        float tw = 0, th = 0;
        const wchar_t *lblBack = zh(L"← 返回", L"← Back");
        const wchar_t *lblInstall = zh(L"开始安装", L"Install");
        wmeasure(lblBack, 12.5f, 0, 0, &tw, &th);
        tw += 12.5f * 0.08f;
        draw_text_button(lblBack, x0, footY, 38.0f, W.hot == IT_BACK, W.pressed == IT_BACK, W.kbd && W.focus == IT_BACK, 12.5f, 8.0f, 8.0f);
        add_item(IT_BACK, x0 - 8.0f, footY, tw + 16.0f, 38.0f, 0);

        float iw = primary_width(lblInstall);
        {
            /* Never a dead button: a folder that is not writable (or a full
             * disk) is explained on click, with a one-click switch to the
             * per-user default folder.  activate() does the checks. */
            draw_primary(lblInstall, x1 - iw, footY, W.hot == IT_INSTALL, W.pressed == IT_INSTALL, W.kbd && W.focus == IT_INSTALL, 0);
            add_item(IT_INSTALL, x1 - iw, footY, iw, 38.0f, 0);
        }
    }
}

static void render_installing(void)
{
    const float x0 = 26.0f, x1 = 534.0f, cw = x1 - x0;
    float y = 48.0f;   /* below the language switch (y 14..40) */
    double pct = clampf((float)W.shownPct, 0.0f, 100.0f);
    int ipct = (int)(pct + 0.5);

    /* sub line */
    float subTop = y + 12.0f, hSub = 12.5f * 1.55f;
    {
        wchar_t buf[128];
        if ((W.targetPct <= 0.01 && W.stage == 0) || W.pctEstimated || W.stage >= 1) {
            /* no reliable percentage -> no time estimate */
            wcopy(buf, 128, zh(L"正在安装…", L"Installing…"));
        } else if (ipct >= 100) {
            wcopy(buf, 128, zh(L"正在安装 · 即将完成", L"Installing · almost done"));
        } else {
            DWORD elapsed = GetTickCount() - W.animStart;
            double rest = 0.0;
            if (W.targetPct > 1.0 && elapsed > 150) rest = ((double)elapsed / pct) * (100.0 - pct) / 1000.0;
            int secs = (int)(rest + 0.5);
            if (secs < 1) secs = 1;
            if (secs > 99) secs = 99;
            if (W.isZh) wsprintfW(buf, L"正在安装 · 约剩 %d 秒", secs);
            else wsprintfW(buf, L"Installing \u00b7 about %d s left", secs);
        }
        wtext(buf, x0, subTop + hSub / 2.0f, 12.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
    }
    y = subTop + hSub;

    /* big percent + status word */
    float pctTop = y + 14.0f, pctH = 54.0f, pctCy = pctTop + pctH / 2.0f;
    {
        wchar_t num[16];
        wsprintfW(num, L"%d%%", ipct);
        float nw = 0, nh = 0;
        wmeasure(num, 54.0f, 1, 0, &nw, &nh);
        const wchar_t *word;
        if (W.stage >= 3) word = zh(L"收尾", L"Finishing");
        else if (W.stage == 2) word = zh(L"创建快捷方式", L"Shortcuts");
        else if (W.stage == 1) word = zh(L"写入注册表", L"Registry");
        else if (!W.curFile[0]) word = zh(L"准备安装", L"Preparing");
        else if (wends(W.curFile, L"mpv-2.dll")) word = zh(L"播放内核", L"Playback engine");
        else if (wends(W.curFile, L"nemo.exe")) word = zh(L"主程序", L"Main app");
        else if (wends(W.curFile, L"LICENSE-GPL-2.0.txt")) word = zh(L"许可文件", L"License");
        else if (wcontains(W.curFile, L"vcruntime") || wcontains(W.curFile, L"msvcp") || wcontains(W.curFile, L"concrt")) word = zh(L"运行库", L"Runtime");
        else if (wcontains(W.curFile, L"web\\")) word = zh(L"界面资源", L"Interface files");
        else word = zh(L"核心组件", L"Core files");
        draw_grad_text(num, x0, pctCy, 54.0f, ARGB_RGB(0xFF, 0xFF, 0xFF), ARGB_RGB(0xFF, 0xB0, 0x8E));
        wtext(word, x0 + nw + 8.0f, pctCy + 15.0f, 14.0f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
    }
    y = pctTop + pctH;

    /* wave: 12 bars */
    float waveTop = y + 14.0f, waveH = 40.0f;
    {
        static const float baseH[12] = { 40, 85, 100, 62, 100, 54, 78, 36, 66, 92, 48, 70 };
        static const int dim[12] = { 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 1 };
        float t = (float)(GetTickCount() - W.animStart) / 1000.0f;
        int i;
        for (i = 0; i < 12; i++) {
            float amp = 0.62f + 0.38f * sinf(t * 7.2f + (float)i * 0.85f);
            if (amp < 0.16f) amp = 0.16f;
            float hh = waveH * (baseH[i] / 100.0f) * amp;
            if (hh < 4.0f) hh = 4.0f;
            float bx = x0 + (float)i * 10.0f;
            float by = waveTop + waveH - hh;
            ARGB c1, c2;
            if (dim[i]) { c1 = ARGB_A(ARGB_RGB(0xFF, 0x8A, 0x5C), 0x47); c2 = ARGB_A(ARGB_RGB(0xB8, 0x40, 0x0A), 0x47); }
            else { c1 = ARGB_RGB(0xFF, 0x8A, 0x5C); c2 = ARGB_RGB(0xB8, 0x40, 0x0A); }
            grad_round(bx, by, 5.0f, hh, 2.5f, 1, (ARGB[]){ c1, c2 }, (float[]){ 0.0f, 1.0f }, 2);
        }
    }
    y = waveTop + waveH;

    /* file line */
    float fileTop = y + 12.0f, hFile = 11.5f * 1.55f;
    {
        wchar_t buf[600];
        wchar_t cnt[80];
        const wchar_t *cf = W.curFile[0] ? W.curFile : zh(L"准备中…", L"Preparing…");
        if (W.isZh) wsprintfW(cnt, L"已写入 %d 个文件", W.filesDone);
        else if (W.filesDone == 1) wcopy(cnt, 80, L"1 file written");
        else wsprintfW(cnt, L"%d files written", W.filesDone);
        wsprintfW(buf, L"%s \u00b7 %s", cf, cnt);
        if (W.kernelDone) {
            wchar_t b2[700];
            wsprintfW(b2, L"%s \u00b7 %s", buf, zh(L"播放内核已就位", L"playback engine in place"));
            wcopy(buf, 600, b2);
        }
        wtext_clip(buf, x0, fileTop + hFile / 2.0f, cw, 11.5f, 0, 1, ARGB_RGB(0xA8, 0x91, 0x7F), 0);
    }

    /* thin progress line above the foot */
    float footY = 350.0f - 38.0f;
    float lineY = footY - 12.0f - 3.0f;
    fill_round(x0, lineY, cw, 3.0f, 1.5f, ARGB_RGB(0x2A, 0x1E, 0x18));
    {
        float fw = cw * (float)(pct / 100.0);
        if (fw > 0.5f) grad_round(x0, lineY, fw, 3.0f, 1.5f, 0, (ARGB[]){ ARGB_RGB(0xFF, 0x8A, 0x5C), ARGB_RGB(0xE8, 0x59, 0x0C) }, (float[]){ 0.0f, 1.0f }, 2);
    }
    /* cancel link */
    {
        const wchar_t *lbl = zh(L"取消安装", L"Cancel install");
        float tw = 0, th = 0;
        wmeasure(lbl, 12.5f, 0, 0, &tw, &th);
        tw += 12.5f * 0.08f;
        draw_text_button(lbl, x0, footY, 38.0f, W.hot == IT_CANCEL_INSTALL, W.pressed == IT_CANCEL_INSTALL, W.kbd && W.focus == IT_CANCEL_INSTALL, 12.5f, 8.0f, 8.0f);
        add_item(IT_CANCEL_INSTALL, x0 - 8.0f, footY, tw + 16.0f, 38.0f, 0);
    }
}

static void render_done(void)
{
    const float cx = 280.0f, cyArea = 186.0f;
    float w, h;
    const float hLogo = 64.0f, gap = 8.0f, hH3 = 22.0f * 1.55f, hS = 12.5f * 1.55f, hBtn = 38.0f;
    float blockH = hLogo + (gap + 4.0f) + hH3 + gap + hS + (gap + 14.0f) + hBtn;
    float y = cyArea - blockH / 2.0f;
    float rcy = y + 32.0f;

    /* halo + ring + check */
    fill_circle(cx, rcy, 40.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x0F));
    fill_circle(cx, rcy, 32.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x1F));
    stroke_circle(cx, rcy, 31.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x8C), 2.0f);
    {
        GpPointF pts[3];
        pts[0].X = cx - 9.5f; pts[0].Y = rcy + 0.5f;
        pts[1].X = cx - 2.8f; pts[1].Y = rcy + 7.2f;
        pts[2].X = cx + 9.5f; pts[2].Y = rcy - 6.8f;
        GpPen *pen = NULL;
        GdipCreatePen1(ARGB_RGB(0xFF, 0x9A, 0x72), 2.8f, UnitPixel, &pen);
        GdipSetPenStartCap(pen, LineCapRound);
        GdipSetPenEndCap(pen, LineCapRound);
        GdipSetPenLineJoin(pen, LineJoinRound);
        GdipDrawLines(g_gfx, pen, pts, 3);
        GdipDeletePen(pen);
    }
    y += hLogo + gap + 4.0f;
    wtext_c(zh(L"一切就绪", L"You're all set"), cx, y + hH3 / 2.0f, 22.0f, 1, 0, ARGB_RGB(0xF4, 0xEC, 0xE6), NULL);
    y += hH3 + gap;
    {
        wchar_t buf[700];
        if (W.isZh) wsprintfW(buf, L"%s %s 已安装到 %s", zh(L"小丑鱼", L"Nemo"), W.appVer, W.instDir);
        else wsprintfW(buf, L"%s %s installed to %s", L"Nemo", W.appVer, W.instDir);
        wmeasure(buf, 12.5f, 0, 0, &w, &h);
        if (w <= 508.0f) wtext_c(buf, cx, y + hS / 2.0f, 12.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), NULL);
        else wtext_clip(buf, 26.0f, y + hS / 2.0f, 508.0f, 12.5f, 0, 0, ARGB_RGB(0xA8, 0x91, 0x7F), 1);
    }
    y += hS + gap + 14.0f;

    /* buttons: [完成][立即启动] or just [完成] when "launch when done" is off */
    {
        const wchar_t *lblDone = zh(L"完成", L"Finish");
        const wchar_t *lblLaunch = zh(L"立即启动", L"Launch now");
        if (W.optRun) {
            float tw = 0, th = 0;
            wmeasure(lblDone, 12.5f, 0, 0, &tw, &th);
            tw += 12.5f * 0.08f;
            float doneW = tw + 16.0f;
            float launchW = primary_width(lblLaunch);
            float bx = cx - (doneW + 10.0f + launchW) / 2.0f;
            draw_text_button(lblDone, bx + 8.0f, y, 38.0f, W.hot == IT_DONE, W.pressed == IT_DONE, W.kbd && W.focus == IT_DONE, 12.5f, 8.0f, 8.0f);
            add_item(IT_DONE, bx, y, doneW, 38.0f, 0);
            draw_primary(lblLaunch, bx + doneW + 10.0f, y, W.hot == IT_LAUNCH, W.pressed == IT_LAUNCH, W.kbd && W.focus == IT_LAUNCH, 0);
            add_item(IT_LAUNCH, bx + doneW + 10.0f, y, launchW, 38.0f, 0);
        } else {
            float dw = primary_width(lblDone);
            draw_primary(lblDone, cx - dw / 2.0f, y, W.hot == IT_DONE, W.pressed == IT_DONE, W.kbd && W.focus == IT_DONE, 0);
            add_item(IT_DONE, cx - dw / 2.0f, y, dw, 38.0f, 0);
        }
    }
}

static void render_error(void)
{
    const float cx = 280.0f, cyArea = 186.0f;
    const wchar_t *detail = W.errDetail[0] ? W.errDetail : zh(L"安装已中止。请关闭此窗口后重新运行安装程序。",
                                                                 L"The installation was stopped. Close this window and run the installer again.");
    const float hLogo = 64.0f, gap = 8.0f, hH3 = 22.0f * 1.55f, hBtn = 38.0f;
    float blockH = hLogo + (gap + 4.0f) + hH3 + gap + 44.0f + (gap + 14.0f) + hBtn;
    float y = cyArea - blockH / 2.0f;
    float rcy = y + 32.0f;

    fill_circle(cx, rcy, 40.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x0C));
    fill_circle(cx, rcy, 32.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x1A));
    stroke_circle(cx, rcy, 31.0f, ARGB_A(ARGB_RGB(255, 122, 84), 0x73), 2.0f);
    line(cx - 9.0f, rcy - 9.0f, cx + 9.0f, rcy + 9.0f, ARGB_RGB(0xFF, 0x9A, 0x72), 2.8f);
    line(cx + 9.0f, rcy - 9.0f, cx - 9.0f, rcy + 9.0f, ARGB_RGB(0xFF, 0x9A, 0x72), 2.8f);
    y += hLogo + gap + 4.0f;
    wtext_c(zh(L"安装未完成", L"Setup didn't finish"), cx, y + hH3 / 2.0f, 22.0f, 1, 0, ARGB_RGB(0xF4, 0xEC, 0xE6), NULL);
    y += hH3 + gap;
    {
        GpFont *f = wfont(12.5f, 0, 0);
        GpStringFormat *fmt = wformat(StringAlignmentCenter, StringAlignmentCenter, 0, StringTrimmingNone);
        RectF r; r.X = 60.0f; r.Y = y; r.Width = 440.0f; r.Height = 44.0f;
        GpSolidFill *br = NULL;
        GdipCreateSolidFill(ARGB_RGB(0xA8, 0x91, 0x7F), &br);
        GdipDrawString(g_gfx, detail, -1, f, &r, fmt, (GpBrush *)br);
        GdipDeleteBrush((GpBrush *)br);
        GdipDeleteStringFormat(fmt);
        GdipDeleteFont(f);
    }
    y += 44.0f + gap + 14.0f;
    {
        const wchar_t *lbl = zh(L"关闭", L"Close");
        float bw = primary_width(lbl);
        draw_primary(lbl, cx - bw / 2.0f, y, W.hot == IT_CLOSE_ERR, W.pressed == IT_CLOSE_ERR, W.kbd && W.focus == IT_CLOSE_ERR, 0);
        add_item(IT_CLOSE_ERR, cx - bw / 2.0f, y, bw, 38.0f, 0);
    }
}

static int g_lastDotsActive = -1;

static void render_all(void)
{
    int dotsActive = 0;
    if (!W.hwnd || !W.bmp) return;
    /* NSIS runs Section Install (Pump/Stage) on a worker thread while the
       window timer repaints from the UI thread: render and publish under the
       lock so the two can never draw into the back buffer at the same time. */
    wiz_lock();
    /* draw glows (manual pixel blending) after resetting to the cached background */
    reset_frame();
    GdipFlush(g_gfx, FlushIntentionSync);

    /* orange glows for the buttons are drawn inside draw_primary(), which needs
       the buffer before shapes; render in two passes is overkill, so draw the
       primary's glow directly there via blend, safe after flush. */
    W.nitems = 0;
    W.primaryId = IT_NONE;

    if (W.state == ST_WELCOME) dotsActive = 0;
    else if (W.state == ST_OPTIONS) dotsActive = 1;
    else if (W.state == ST_INSTALL || W.state == ST_ERROR) dotsActive = 2;
    else dotsActive = 3;
    g_lastDotsActive = dotsActive;
    draw_dots(dotsActive);
    draw_lang_switch();

    switch (W.state) {
    case ST_WELCOME: render_welcome(); break;
    case ST_OPTIONS: render_options(); break;
    case ST_INSTALL: render_installing(); break;
    case ST_DONE: render_done(); break;
    case ST_ERROR: render_error(); break;
    default: break;
    }
    GdipFlush(g_gfx, FlushIntentionSync);
    /* publish the finished frame: paint() (on-screen WM_PAINT as well as
     * WM_PRINTCLIENT from PrintWindow) reads W.front, so it can never see a
     * half-drawn buffer, no matter when the frame is snapshot. */
    memcpy(W.front, W.bits, (size_t)W.pw * W.ph * 4);
    present();
    wiz_unlock();
}

/* ---------------------------------------------------------------------- */
/* painting                                                               */
/* ---------------------------------------------------------------------- */

static void paint(HDC hdc)
{
    /* Blit the published frame with plain GDI (SetDIBitsToDevice): W.front is
     * only written by the memcpy at the end of render_all(), so every snapshot
     * is a complete frame; reading the pixels directly also keeps GDI+ image
     * state (a scan0-backed bitmap that g_gfx draws into) out of the way. */
    BITMAPINFOHEADER bi;
    wiz_lock();
    if (W.front && W.pw > 0 && W.ph > 0) {
        ZeroMemory(&bi, sizeof(bi));
        bi.biSize = sizeof(BITMAPINFOHEADER);
        bi.biWidth = W.pw;
        bi.biHeight = -W.ph;          /* negative height = top-down rows */
        bi.biPlanes = 1;
        bi.biBitCount = 32;
        bi.biCompression = BI_RGB;
        SetDIBitsToDevice(hdc, 0, 0, (DWORD)W.pw, (DWORD)W.ph, 0, 0, 0, (UINT)W.ph,
                          W.front, (BITMAPINFO *)&bi, DIB_RGB_COLORS);
    }
    wiz_unlock();
}

/* ---------------------------------------------------------------------- */
/* install progress                                                       */
/* ---------------------------------------------------------------------- */

static HWND g_instDlg;

static int CALLBACK find_inst_proc(HWND h, LPARAM l)
{
    (void)l;
    if (GetDlgItem(h, 1004) && GetDlgItem(h, 1006)) { g_instDlg = h; return 0; }
    return 1;
}

static HWND find_inst_dlg(void)
{
    if (g_instDlg && IsWindow(g_instDlg) && GetDlgItem(g_instDlg, 1004)) return g_instDlg;
    g_instDlg = NULL;
    if (!W.parent) return NULL;
    EnumChildWindows(W.parent, find_inst_proc, 0);
    return g_instDlg;
}

static void update_progress(void)
{
    double bar = 0.0;
    HWND dlg = find_inst_dlg();
    if (dlg) {
        HWND pb = GetDlgItem(dlg, 1004);
        if (pb) {
            LRESULT pos = SendMessageW(pb, PBM_GETPOS, 0, 0);
            if (pos >= 0 && pos <= 100) bar = (double)pos;
        }
    }
    if (W.stage == 0) {
        /* While files are being extracted the stock instfiles progress bar is
           useless to us: it counts whole instructions, stays near 0..9% for the
           entire copy (a single 120 MB File shows nothing for seconds) and only
           jumps to ~99 when the section is about to end. Drive a smooth
           time-based ramp up to 88% instead; the coarse phases (Stage floors
           92 / 96 / 98.5 and Done 100) take over as soon as extraction ends.
           A ramp is not a measurement, so render_installing shows no time-left
           estimate for it. */
        double t = (double)(GetTickCount() - W.animStart) / 1000.0;
        double ramp = 88.0 * (1.0 - exp(-t / 5.0));
        if (bar > ramp) ramp = bar;
        if (ramp > 88.0) ramp = 88.0;
        if (ramp >= W.targetPct) {
            W.targetPct = ramp;
            W.pctEstimated = 1;
        }
    } else {
        W.targetPct = bar;
        W.pctEstimated = 0;
    }
}

/* ease shownPct towards targetPct on every tick/call */
static void ease_progress(void)
{
    double diff = W.targetPct - W.shownPct;
    if (diff > 0.01) {
        W.shownPct += diff * 0.34;
        if (W.targetPct - W.shownPct < 0.6) W.shownPct = W.targetPct;
    }
}

static void on_timer(void)
{
    if (W.state == ST_INSTALL) {
        update_progress();
        ease_progress();
        render_all();
        render_and_update();
    }
}

/* ---------------------------------------------------------------------- */
/* actions                                                                */
/* ---------------------------------------------------------------------- */

static void click_nsis_button(int id)
{
    HWND b = W.parent ? GetDlgItem(W.parent, id) : NULL;
    if (b) PostMessageW(b, BM_CLICK, 0, 0);
    else if (W.parent) PostMessageW(W.parent, WM_CLOSE, 0, 0);
}

static int pick_folder(wchar_t *out, int cap)
{
    int got = 0;
    HRESULT hr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    int needUninit = SUCCEEDED(hr);
    IFileOpenDialog *dlg = NULL;
    hr = CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void **)&dlg);
    if (SUCCEEDED(hr) && dlg) {
        DWORD opts = 0;
        dlg->lpVtbl->GetOptions(dlg, &opts);
        dlg->lpVtbl->SetOptions(dlg, opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR);
        dlg->lpVtbl->SetTitle(dlg, zh(L"选择安装位置", L"Choose install location"));
        IShellItem *item = NULL;
        /* Open at the current target folder, or at its nearest existing parent
         * on a fresh install (the target does not exist yet).  Without this the
         * dialog silently opens at whatever folder it last remembered (e.g. an
         * old "C:\Program Files\NemoTV" left over from an earlier install),
         * and one click on "Select Folder" lands in a folder this user cannot
         * write to. */
        wchar_t startDir[620];
        existing_ancestor(W.instDir, startDir, 620);
        if (startDir[0] && SUCCEEDED(SHCreateItemFromParsingName(startDir, NULL, &IID_IShellItem, (void **)&item)) && item) {
            dlg->lpVtbl->SetFolder(dlg, item);
            item->lpVtbl->Release(item);
        }
        if (SUCCEEDED(dlg->lpVtbl->Show(dlg, W.hwnd))) {
            IShellItem *res = NULL;
            if (SUCCEEDED(dlg->lpVtbl->GetResult(dlg, &res)) && res) {
                PWSTR psz = NULL;
                if (SUCCEEDED(res->lpVtbl->GetDisplayName(res, SIGDN_FILESYSPATH, &psz)) && psz) {
                    wcopy(out, cap, psz);
                    got = 1;
                    CoTaskMemFree(psz);
                }
                res->lpVtbl->Release(res);
            }
        }
        dlg->lpVtbl->Release(dlg);
    }
    if (needUninit) CoUninitialize();
    return got;
}

/* Recompute free space + writability after the folder or the scope changed.
 * For MODE_ALL the elevated child will do the writing, so the current token's
 * write access is irrelevant: treat the folder as installable. */
static void refresh_dir_state(void)
{
    update_space();
    W.dirWritable = (W.mode == MODE_ALL) ? 1 : dir_writable(W.instDir);
}

/* Switch between "only me" and "all users on this PC".  Each scope starts at
 * its own default folder (%LOCALAPPDATA%\小丑鱼 / C:\Program Files\NemoTV);
 * "更改…" afterwards still allows any other folder for either scope. */
static void set_mode(int m)
{
    if (W.mode == m) return;
    W.mode = m;
    if (m == MODE_ALL) { if (W.sharedDir[0]) wcopy(W.instDir, 600, W.sharedDir); }
    else { if (W.defaultDir[0]) wcopy(W.instDir, 600, W.defaultDir); }
    refresh_dir_state();
}

static void apply_new_dir(const wchar_t *dir)
{
    int n = wlen(dir);
    wchar_t tmp[600];
    if (n <= 0 || n >= 590) return;
    wcopy(tmp, 600, dir);
    while (n > 3 && tmp[n - 1] == L'\\') tmp[--n] = 0;
    if (wlen(tmp) < 3) return;                       /* drive root: refuse */
    if (tmp[1] == L':' && tmp[2] == L'\\' && wlen(tmp) == 3) return;
    wcopy(W.instDir, 600, tmp);
    refresh_dir_state();
}

/* Ask before dropping an install that is already running.  Used by the
 * "取消安装" link, Esc and the window close button during C3. */
static void prompt_cancel_install(void)
{
    int r = MessageBoxW(W.hwnd, zh(L"要取消安装吗？\n已复制的文件会保留，重新运行安装程序即可覆盖修复。",
                                   L"Cancel the installation?\nFiles already copied are kept; run the installer again to repair them."),
                        zh(L"取消安装", L"Cancel setup"), MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2);
    if (r == IDYES) {
        W.pressed = IT_NONE; W.hot = IT_NONE;
        /* NSIS disables its own Cancel button on the instfiles page and a
         * posted IDCANCEL leaves setup hanging halfway through a file, so end
         * the message loop directly: yes really stops the install and closes
         * the process.  Files already copied stay (the prompt says so) and
         * running setup again repairs them. */
        W.live = 0;
        PostQuitMessage(1);
    }
}

/* The close button (X), Alt+F4 or the system menu "Close": quit the wizard
 * the way the user expects instead of leaving the process running. */
static void request_close(void)
{
    if (W.state == ST_INSTALL) { prompt_cancel_install(); return; }
    if (W.state == ST_ERROR) { click_nsis_button(2); return; }
    if (W.state == ST_DONE) wcopy(W.action, 32, L"done");
    else wcopy(W.action, 32, L"cancel");
    W.modal_done = 1;
}

/* X / Alt+F4 on the NSIS parent window.  While one of our page callbacks runs,
 * the modal loop in run_modal() catches these before dispatch; but on the
 * instfiles page (C3 "installing") NSIS runs its own message pump, which simply
 * swallows WM_CLOSE / SC_CLOSE.  Subclassing the parent lets X work there too. */
static LRESULT CALLBACK parent_wnd_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (W.live && W.hwnd && IsWindow(W.hwnd)) {
        if (m == WM_CLOSE || (m == WM_SYSCOMMAND && (w & 0xFFF0) == SC_CLOSE)) {
            request_close();
            return 0;
        }
    }
    return CallWindowProcW((WNDPROC)W.origParentProc, h, m, w, l);
}

/* The close button (X) is a message to the NSIS parent window; NSIS's own
 * dialog procedure cannot act on it while it is blocked inside our page
 * callback, so the modal loop below has to recognise it. */
static int is_parent_close(const MSG *m)
{
    if (!W.parent || m->hwnd != W.parent) return 0;
    if (m->message == WM_CLOSE) return 1;
    if (m->message == WM_SYSCOMMAND && (m->wParam & 0xFFF0) == SC_CLOSE) return 1;
    if (m->message == WM_COMMAND && LOWORD(m->wParam) == IDCANCEL) return 1;
    return 0;
}

/* One-click way out of a folder this user cannot write: offer the per-user
 * default folder and continue installing when accepted. */
static void offer_default_dir(void)
{
    wchar_t msg[1600];
    int r;
    msg[0] = 0;
    wcat(msg, 1600, zh(L"无法安装到这个文件夹：\n", L"Cannot install to this folder:\n"));
    wcat(msg, 1600, W.instDir);
    if (W.defaultDir[0] && lstrcmpW(W.defaultDir, W.instDir) != 0 && dir_writable(W.defaultDir)) {
        wcat(msg, 1600, zh(L"\n\n这个文件夹需要管理员权限才能写入；小丑鱼只装给当前用户，不需要管理员权限。\n\n要改为安装到默认位置吗？\n",
                           L"\n\nThis folder needs administrator rights; Nemo installs for the current user only and never elevates.\n\nInstall to the default folder instead?\n"));
        wcat(msg, 1600, W.defaultDir);
        wcat(msg, 1600, zh(L"\n\n「是」：改装到默认位置并继续安装\n「否」：返回，可点「更改…」另选文件夹",
                           L"\n\nYes: switch to the default folder and continue\nNo: go back and pick another folder"));
        r = MessageBoxW(W.hwnd, msg, zh(L"这个文件夹无法写入", L"Folder not writable"),
                        MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON1);
        if (r == IDYES) {
            wcopy(W.instDir, 600, W.defaultDir);
            update_space();
            W.dirWritable = dir_writable(W.instDir);
            render_all(); render_and_update();
            if (W.dirWritable && W.spaceOk) { wcopy(W.action, 32, L"install"); W.modal_done = 1; }
        }
        return;
    }
    wcat(msg, 1600, zh(L"\n\n这个文件夹需要管理员权限才能写入；小丑鱼只装给当前用户，不需要管理员权限。\n\n请点「更改…」换一个你能写入的文件夹（如「文档」）。",
                       L"\n\nThis folder needs administrator rights; Nemo installs for the current user only and never elevates.\n\nClick Change\u2026 and pick a folder you can write to (e.g. Documents)."));
    MessageBoxW(W.hwnd, msg, zh(L"这个文件夹无法写入", L"Folder not writable"), MB_ICONWARNING | MB_OK);
}

static void activate(int id)
{
    /* language switch works on every page and never touches the flow */
    if (id == IT_LANG_ZH || id == IT_LANG_EN) {
        int wantZh = (id == IT_LANG_ZH) ? 1 : 0;
        if (W.isZh != wantZh) {
            W.isZh = wantZh;
            if (W.hwnd) { render_all(); render_and_update(); }
        }
        return;
    }
    if (W.state == ST_WELCOME) {
        if (id == IT_NEXT) { refresh_dir_state(); enter_state(ST_OPTIONS); render_all(); render_and_update(); }
        else if (id == IT_CANCEL) { wcopy(W.action, 32, L"cancel"); W.modal_done = 1; }
    } else if (W.state == ST_OPTIONS) {
        if (id == IT_BACK) { enter_state(ST_WELCOME); render_all(); render_and_update(); }
        else if (id == IT_MODE_USER) { set_mode(MODE_USER); render_all(); render_and_update(); }
        else if (id == IT_MODE_ALL) { set_mode(MODE_ALL); render_all(); render_and_update(); }
        else if (id == IT_CHANGE) {
            wchar_t picked[600];
            picked[0] = 0;
            if (pick_folder(picked, 600)) {
                apply_new_dir(picked);
                if (!W.hwnd) return;
                render_all(); render_and_update();
            }
        }
        else if (id == IT_PILL_DESK) { W.optDesk = !W.optDesk; render_all(); render_and_update(); }
        else if (id == IT_PILL_START) { W.optStart = !W.optStart; render_all(); render_and_update(); }
        else if (id == IT_PILL_RUN) { W.optRun = !W.optRun; render_all(); render_and_update(); }
        else if (id == IT_INSTALL) {
            if (!W.spaceOk) {
                wchar_t msg[900];
                msg[0] = 0;
                wcat(msg, 900, zh(L"磁盘空间不足，无法安装到：\n", L"Not enough disk space to install to:\n"));
                wcat(msg, 900, W.instDir);
                wcat(msg, 900, zh(L"\n\n请清理磁盘，或点「更改…」换到别的磁盘或文件夹。",
                                  L"\n\nFree some space, or click Change\u2026 to pick another drive or folder."));
                MessageBoxW(W.hwnd, msg, zh(L"空间不足", L"Not enough space"), MB_ICONWARNING | MB_OK);
                return;
            }
            /* All users: the elevated child of setup.exe does the writing after
             * a UAC prompt; the wizard only reports the choice. */
            if (W.mode == MODE_ALL) {
                W.dirWritable = 1;
                wcopy(W.action, 32, L"install");
                W.modal_done = 1;
                return;
            }
            /* Never hand a non-writable folder to Section Install: NSIS would
             * answer every failed File with its stock Abort/Retry/Ignore box.
             * Explain it and offer the per-user default instead of leaving a
             * dead button on the page. */
            if (!dir_writable(W.instDir)) {
                W.dirWritable = 0;
                render_all(); render_and_update();
                offer_default_dir();
                return;
            }
            W.dirWritable = 1;
            wcopy(W.action, 32, L"install");
            W.modal_done = 1;
        }
    } else if (W.state == ST_INSTALL) {
        if (id == IT_CANCEL_INSTALL) prompt_cancel_install();
    } else if (W.state == ST_ERROR) {
        if (id == IT_CLOSE_ERR) click_nsis_button(2);
    } else if (W.state == ST_DONE) {
        if (id == IT_DONE) { wcopy(W.action, 32, L"done"); W.modal_done = 1; }
        else if (id == IT_LAUNCH) { wcopy(W.action, 32, L"launch"); W.modal_done = 1; }
    }
}

/* ---------------------------------------------------------------------- */
/* window procedure                                                       */
/* ---------------------------------------------------------------------- */

static void key_down(WPARAM vk)
{
    int ids[16], n = 0, i;
    focus_list(ids, &n);
    W.kbd = 1;
    if (vk == VK_TAB) {
        int cur = -1;
        for (i = 0; i < n; i++) if (ids[i] == W.focus) cur = i;
        if (cur < 0) cur = 0;
        else cur = (cur + (GetKeyState(VK_SHIFT) < 0 ? n - 1 : 1)) % n;
        W.focus = ids[cur];
        render_all(); render_and_update();
        return;
    }
    if (vk == VK_RETURN) {
        int target = W.focus ? W.focus : W.primaryId;
        if (W.state == ST_INSTALL) return; /* Enter must not cancel an install */
        /* Enter is the page's default action: clicking a pill with the mouse
         * leaves keyboard focus on that pill, and Enter must not just flip
         * the pill back (native dialogs send Enter to the default button). */
        if (W.state == ST_OPTIONS && (target == IT_PILL_DESK || target == IT_PILL_START || target == IT_PILL_RUN
                                      || target == IT_MODE_USER || target == IT_MODE_ALL))
            target = W.primaryId ? W.primaryId : IT_INSTALL;
        activate(target);
        return;
    }
    if (vk == VK_SPACE) {
        if (W.focus) { activate(W.focus); }
        return;
    }
    if (vk == VK_ESCAPE) {
        if (W.state == ST_WELCOME) { wcopy(W.action, 32, L"cancel"); W.modal_done = 1; }
        else if (W.state == ST_OPTIONS) { enter_state(ST_WELCOME); render_all(); render_and_update(); }
        else if (W.state == ST_DONE) { wcopy(W.action, 32, L"done"); W.modal_done = 1; }
        else if (W.state == ST_ERROR) click_nsis_button(2);
        else if (W.state == ST_INSTALL) {
            activate(IT_CANCEL_INSTALL);
        }
        return;
    }
    if (W.state == ST_OPTIONS && (vk == VK_LEFT || vk == VK_RIGHT)) {
        /* left/right walk a segmented choice only when one of its items has focus.
         * The scope pills are a radio pair: walking them also selects, so ←/→
         * alone switches between 仅我使用 and 本机所有用户. */
        if (W.focus == IT_MODE_USER || W.focus == IT_MODE_ALL) {
            int want = (vk == VK_RIGHT) ? MODE_ALL : MODE_USER;
            W.focus = (want == MODE_ALL) ? IT_MODE_ALL : IT_MODE_USER;
            set_mode(want);
            render_all(); render_and_update();
        } else if (W.focus == IT_PILL_DESK || W.focus == IT_PILL_START || W.focus == IT_PILL_RUN) {
            int order[3] = { IT_PILL_DESK, IT_PILL_START, IT_PILL_RUN };
            int cur = (W.focus == IT_PILL_DESK) ? 0 : (W.focus == IT_PILL_START ? 1 : 2);
            cur = (cur + (vk == VK_RIGHT ? 1 : 2)) % 3;
            W.focus = order[cur];
            render_all(); render_and_update();
        }
    }
}

static LRESULT CALLBACK overlay_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    switch (m) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC hdc = BeginPaint(h, &ps);
        paint(hdc);
        EndPaint(h, &ps);
        return 0;
    }
    case WM_GETDLGCODE: return DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTARROWS | DLGC_WANTTAB;
    case WM_PRINTCLIENT:
        /* let PrintWindow / WM_PRINT render the current published frame into the
           caller's DC (only the test harness uses this path; on screen the frame
           is painted via WM_PAINT/BeginPaint). */
        if (w) paint((HDC)w);
        return 0;
    case WM_SYSCOMMAND:
        if ((w & 0xFFF0) == SC_CLOSE) { request_close(); return 0; }
        break;
    case WM_CLOSE:
        request_close();
        return 0;
    case WM_TIMER:
        on_timer();
        return 0;
    case WM_KEYDOWN:
        key_down(w);
        return 0;
    case WM_CHAR:
        return 0;
    case WM_SETFOCUS:
        render_all(); present();
        return 0;
    case WM_KILLFOCUS:
        W.hot = IT_NONE; W.pressed = IT_NONE;
        render_all(); present();
        return 0;
    case WM_MOUSEMOVE: {
        int id = hit_item_client((short)LOWORD(l), (short)HIWORD(l));
        if (!W.tracking) {
            TRACKMOUSEEVENT tme; tme.cbSize = sizeof(tme); tme.dwFlags = TME_LEAVE; tme.hwndTrack = h; tme.dwHoverTime = 0;
            TrackMouseEvent(&tme); W.tracking = 1;
        }
        if (id != W.hot) { W.hot = id; W.kbd = 0; render_all(); present(); }
        return 0;
    }
    case WM_MOUSELEAVE:
        W.tracking = 0;
        if (W.hot != IT_NONE) { W.hot = IT_NONE; render_all(); present(); }
        return 0;
    case WM_LBUTTONDOWN: {
        int id = hit_item_client((short)LOWORD(l), (short)HIWORD(l));
        W.pressed = id; W.kbd = 0;
        if (id != IT_NONE) { W.focus = id; SetCapture(h); }
        render_all(); present();
        return 0;
    }
    case WM_LBUTTONUP: {
        int id = W.pressed;
        if (GetCapture() == h) ReleaseCapture();
        W.pressed = IT_NONE;
        if (id != IT_NONE) {
            render_all(); present();
            int still = hit_item_client((short)LOWORD(l), (short)HIWORD(l));
            if (still == id) activate(id);
            else if (W.hwnd) { render_all(); present(); }
        }
        return 0;
    }
    case WM_RBUTTONDOWN: case WM_RBUTTONUP: case WM_LBUTTONDBLCLK: case WM_MBUTTONDOWN: case WM_MBUTTONUP:
        return 0;
    case WM_SETCURSOR:
        if (LOWORD(l) == HTCLIENT) {
            int id = hit_item_screen((short)LOWORD(GetMessagePos()), (short)HIWORD(GetMessagePos()));
            if (id != IT_NONE) { SetCursor(LoadCursorW(NULL, (LPCWSTR)IDC_HAND)); return TRUE; }
        }
        break;
    case WM_DESTROY:
        W.hwnd = NULL;
        if (!W.modal_done) { wcopy(W.action, 32, L"cancel"); W.modal_done = 1; }
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

/* ---------------------------------------------------------------------- */
/* window setup                                                           */
/* ---------------------------------------------------------------------- */

static void hide_siblings_and_raise(void)
{
    if (!W.hwnd || !W.parent) return;
    HWND c = GetWindow(W.parent, GW_CHILD);
    while (c) {
        HWND nx = GetWindow(c, GW_HWNDNEXT);
        if (c != W.hwnd && GetParent(c) == W.parent && IsWindowVisible(c)) ShowWindow(c, SW_HIDE);
        c = nx;
    }
    SetWindowPos(W.hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

static void dark_titlebar(void)
{
    HMODULE dll = LoadLibraryW(L"dwmapi.dll");
    if (!dll) return;
    typedef HRESULT (WINAPI *PFN_DWM)(HWND, DWORD, LPCVOID, DWORD);
    PFN_DWM fn = (PFN_DWM)(void *)GetProcAddress(dll, "DwmSetWindowAttribute");
    if (fn) {
        BOOL on = TRUE;
        if (fn(W.parent, 20, &on, sizeof(on)) != 0) fn(W.parent, 19, &on, sizeof(on));
        DWORD capColor = 0x00101319;  /* #191310 */
        DWORD txtColor = 0x009CA7B8;  /* #b8a79c */
        DWORD bdColor  = 0x001B202A;  /* #2a201b (COLORREF 0x00BBGGRR) */
        fn(W.parent, 35, &capColor, sizeof(capColor));
        fn(W.parent, 36, &txtColor, sizeof(txtColor));
        fn(W.parent, 34, &bdColor, sizeof(bdColor));
    }
}

static int ensure_window(HWND parent)
{
    if (W.hwnd && IsWindow(W.hwnd)) return 1;
    W.parent = parent;

    /* DPI */
    int dpi = 96;
    {
        HMODULE u32 = GetModuleHandleW(L"user32.dll");
        typedef UINT (WINAPI *PFN_DPI)(HWND);
        PFN_DPI fn = u32 ? (PFN_DPI)(void *)GetProcAddress(u32, "GetDpiForWindow") : NULL;
        if (fn) { UINT d = fn(parent); if (d >= 72 && d <= 480) dpi = (int)d; }
        else {
            HDC dc = GetDC(parent);
            if (dc) { int d2 = GetDeviceCaps(dc, LOGPIXELSX); if (d2 >= 72 && d2 <= 480) dpi = d2; ReleaseDC(parent, dc); }
        }
    }
    W.dpi = dpi;
    W.scale = (float)dpi / 96.0f;

    if (!W.gdipUp) {
        GdiplusStartupInput gsi;
        ZeroMemory(&gsi, sizeof(gsi));
        gsi.GdiplusVersion = 1;
        if (GdiplusStartup(&W.gdipToken, &gsi, NULL) != Ok) return 0;
        W.gdipUp = 1;
        if (GdipCreateFontFamilyFromName(L"Microsoft YaHei UI", NULL, &g_fam_ui) != Ok || !g_fam_ui) {
            if (GdipCreateFontFamilyFromName(L"Microsoft YaHei", NULL, &g_fam_ui) != Ok) g_fam_ui = NULL;
        }
        if (GdipCreateFontFamilyFromName(L"Consolas", NULL, &g_fam_mono) != Ok || !g_fam_mono) {
            if (GdipCreateFontFamilyFromName(L"Cascadia Mono", NULL, &g_fam_mono) != Ok) g_fam_mono = g_fam_ui;
        }
    }
    if (!g_fam_ui) return 0;
    if (!make_buffer()) return 0;

    /* Resize the NSIS window so that its client area is exactly WIZ_W x WIZ_H */
    {
        int cw = (int)(WIZ_W * W.scale + 0.5f), ch = (int)(WIZ_H * W.scale + 0.5f);
        LONG style = GetWindowLongW(parent, GWL_STYLE);
        LONG ex = GetWindowLongW(parent, GWL_EXSTYLE);
        RECT rc; rc.left = 0; rc.top = 0; rc.right = cw; rc.bottom = ch;
        AdjustWindowRectEx(&rc, style, FALSE, ex);
        int ww = rc.right - rc.left, wh = rc.bottom - rc.top;
        RECT wa; SystemParametersInfoW(SPI_GETWORKAREA, 0, &wa, 0);
        int x = wa.left + ((wa.right - wa.left) - ww) / 2;
        int y = wa.top + ((wa.bottom - wa.top) - wh) / 2;
        SetWindowPos(parent, NULL, x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    }

    /* overlay child window */
    {
        static int reg = 0;
        HINSTANCE hi = GetModuleHandleW(NULL);
        if (!reg) {
            WNDCLASSW wc;
            ZeroMemory(&wc, sizeof(wc));
            wc.lpfnWndProc = overlay_proc;
            wc.hInstance = hi;
            wc.lpszClassName = L"NemoWizardOverlay";
            wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
            RegisterClassW(&wc);
            reg = 1;
        }
        W.hwnd = CreateWindowExW(0, L"NemoWizardOverlay", L"", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                                 0, 0, W.pw, W.ph, parent, NULL, hi, NULL);
        if (!W.hwnd) return 0;
    }
    dark_titlebar();
    /* stock NSIS captions are "<Name> Setup"; show the designed title instead */
    {
        wchar_t cap[96];
        if (W.isZh) wsprintfW(cap, L"小丑鱼 %s 安装", W.appVer);
        else wsprintfW(cap, L"Nemo %s Setup", W.appVer);
        SetWindowTextW(W.parent, cap);
    }
    hide_siblings_and_raise();
    SetTimer(W.hwnd, 1, 33, NULL);
    if (!W.parentHooked) {
        LONG_PTR op = SetWindowLongPtrW(parent, GWLP_WNDPROC, (LONG_PTR)parent_wnd_proc);
        if (op) { W.origParentProc = op; W.parentHooked = 1; }
    }
    return 1;
}

/* ---------------------------------------------------------------------- */
/* modal loop                                                             */
/* ---------------------------------------------------------------------- */

static const wchar_t *run_modal(int entering_state)
{
    W.modal_done = 0;
    W.action[0] = 0;
    enter_state(entering_state);
    hide_siblings_and_raise();
    render_all();
    render_and_update();
    /* NSIS creates the wizard window hidden and shows it only after the first
     * page callback returns; we are still inside it, so show it ourselves. */
    if (!IsWindowVisible(W.parent)) {
        ShowWindow(W.parent, SW_SHOWNORMAL);
        SetForegroundWindow(W.parent);
        dark_titlebar();
        hide_siblings_and_raise();
    }
    SetFocus(W.hwnd);

    while (!W.modal_done) {
        MSG msg;
        BOOL r = GetMessageW(&msg, NULL, 0, 0);
        if (r <= 0) break;
        /* X / Alt+F4 / system-menu Close arrive at the NSIS parent window; do
         * not let NSIS swallow them while it waits inside our page callback */
        if (is_parent_close(&msg)) { request_close(); continue; }
        if (msg.message == WM_TIMER && msg.hwnd == W.hwnd) {
            /* keep NSIS's own controls hidden underneath us */
            hide_siblings_and_raise();
            if (W.state == ST_INSTALL) on_timer();
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if (!W.action[0]) wcopy(W.action, 32, L"cancel");
    return W.action;
}

/* ---------------------------------------------------------------------- */
/* exported NSIS plugin functions                                         */
/* ---------------------------------------------------------------------- */

/* NemoWiz::Page1 existingVersion appVersion instDir estimatedKB language versionKind defaultDir sharedDir mode
 *
 * defaultDir: per-user default folder (%LOCALAPPDATA%\小丑鱼)
 * sharedDir : all-users default folder (%ProgramFiles%\NemoTV)
 * mode      : "user"  -> interactive wizard, "仅我使用" preselected
 *             "all"   -> interactive wizard, "本机所有用户" preselected (an
 *                        all-users install already exists in HKLM)
 *             "child" -> elevated /ALLUSERS copy of setup: no C1/C2, attach the
 *                        overlay straight to C3 and report "install" */
__declspec(dllexport) void Page1(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)sz; (void)vars;
    keep_loaded(extra);
    wchar_t sPrev[96], sVer[48], sDir[600], sKb[32], sLang[16], sKind[16], sDefDir[600], sShareDir[600], sMode[16];
    int child;
    pop_str(top, sPrev, 96);
    pop_str(top, sVer, 48);
    pop_str(top, sDir, 600);
    pop_str(top, sKb, 32);
    pop_str(top, sLang, 16);
    pop_str(top, sKind, 16);
    pop_str(top, sDefDir, 600);
    pop_str(top, sShareDir, 600);
    pop_str(top, sMode, 16);

    wcopy(W.prevVer, 64, sPrev);
    wcopy(W.verKind, 16, sKind);
    wcopy(W.appVer, 40, sVer);
    wcopy(W.instDir, 600, sDir);
    wcopy(W.defaultDir, 600, sDefDir);
    wcopy(W.sharedDir, 600, sShareDir);
    child = (lstrcmpW(sMode, L"child") == 0);
    if (child || lstrcmpW(sMode, L"all") == 0) W.mode = MODE_ALL;
    else W.mode = MODE_USER;
    /* Simplified Chinese by default; only an explicit English language id
       starts in English.  The [中文][English] switch flips it at runtime. */
    W.isZh = 1;
    if (lstrcmpW(sLang, L"1033") == 0 || lstrcmpW(sLang, L"en") == 0) W.isZh = 0;
    {
        unsigned long long kb = 0;
        int i;
        for (i = 0; sKb[i] >= L'0' && sKb[i] <= L'9'; i++) kb = kb * 10 + (unsigned long long)(sKb[i] - L'0');
        W.requiredBytes = kb * 1024ULL;
    }
    /* installer package size (decimal MB) */
    {
        wchar_t exe[MAX_PATH * 2];
        DWORD n = GetModuleFileNameW(NULL, exe, MAX_PATH * 2);
        HANDLE f = (n > 0 && n < MAX_PATH * 2) ? CreateFileW(exe, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL) : INVALID_HANDLE_VALUE;
        unsigned long long bytes = 0;
        if (f != INVALID_HANDLE_VALUE) {
            LARGE_INTEGER li;
            if (GetFileSizeEx(f, &li)) bytes = (unsigned long long)li.QuadPart;
            CloseHandle(f);
        }
        if (bytes > 0) {
            unsigned long long t = (bytes * 10ULL + 500000ULL) / 1000000ULL;
            wsprintfW(W.pkgSize, L"%u.%u MB", (unsigned)t / 10, (unsigned)t % 10);
        } else {
            wcopy(W.pkgSize, 32, L"47 MB");
        }
    }
    W.optDesk = 1; W.optStart = 1; W.optRun = 1;
    refresh_dir_state();

    if (child) {
        /* Elevated /ALLUSERS run: skip C1/C2 and show the installing page right
         * away.  The NSIS window is created hidden and only shown after the
         * first page callback returns, so show it here like run_modal() does.
         * wizard.nsh reads the chosen dir/options from its own arguments and
         * calls EnterInstall() next, which resets and renders the first frame. */
        if (!ensure_window(parent)) { push_str(top, L"cancel"); return; }
        W.live = 1;
        W.state = ST_INSTALL;
        render_all();
        render_and_update();
        if (!IsWindowVisible(W.parent)) {
            ShowWindow(W.parent, SW_SHOWNORMAL);
            SetForegroundWindow(W.parent);
            dark_titlebar();
            hide_siblings_and_raise();
        }
        SetFocus(W.hwnd);
        push_str(top, L"install");
        return;
    }

    if (!ensure_window(parent)) { push_str(top, L"cancel"); return; }
    W.live = 1;
    const wchar_t *act = run_modal(ST_WELCOME);
    /* only while the install itself runs does the hook stay armed; every other
     * outcome returns to NSIS, which must be able to close its own window */
    if (lstrcmpW(act, L"install") != 0) W.live = 0;
    push_str(top, act);
}

/* NemoWiz::GetDir -> chosen install directory */
__declspec(dllexport) void GetDir(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    push_str(top, W.instDir);
}

/* NemoWiz::EnterInstall - called from the page leave function */
__declspec(dllexport) void EnterInstall(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)top; (void)extra;
    if (!W.hwnd) return;
    W.state = ST_INSTALL;
    W.filesDone = 0; W.kernelDone = 0; W.stage = 0;
    W.shownPct = 0; W.targetPct = 0; W.pctEstimated = 0;
    W.animStart = GetTickCount();
    W.lastPaint = 0; W.lastPctDrawn = (DWORD)-1; W.lastStageDrawn = -1;
    W.curFile[0] = 0; W.errDetail[0] = 0;
    W.hot = IT_NONE; W.pressed = IT_NONE; W.kbd = 0;
    W.items[0].id = IT_NONE; W.nitems = 0;
    hide_siblings_and_raise();
    render_all();
    render_and_update();
}

/* NemoWiz::Pump "relative file name" - called after every extracted file */
__declspec(dllexport) void Pump(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t name[300];
    pop_str(top, name, 300);
    if (!W.hwnd || W.state != ST_INSTALL) return;
    hide_siblings_and_raise();
    if (name[0]) {
        wcopy(W.curFile, 300, name);
        W.filesDone++;
        if (wends(name, L"mpv-2.dll")) W.kernelDone = 1;
    }
    /* let our own timer / mouse / paint messages through while NSIS is busy */
    {
        MSG msg;
        int guard = 0;
        while (PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE)) {
            if (msg.message == WM_QUIT) { PostQuitMessage((int)msg.wParam); break; }
            if (is_parent_close(&msg)) { request_close(); continue; }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if (++guard > 400) break;
        }
    }
    if (!W.hwnd) return;
    update_progress();
    ease_progress();
    DWORD now = GetTickCount();
    if (now - W.lastPaint >= 30 || (DWORD)(int)W.targetPct != W.lastPctDrawn || W.stage != W.lastStageDrawn || now - W.animStart < 140) {
        W.lastPaint = now; W.lastPctDrawn = (DWORD)(int)W.targetPct; W.lastStageDrawn = W.stage;
        render_all();
        render_and_update();
    }
}

/* NemoWiz::Stage 1|2|3 - coarse install phase for the status word */
__declspec(dllexport) void Stage(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t s[16];
    pop_str(top, s, 16);
    if (!W.hwnd || W.state != ST_INSTALL) return;
    hide_siblings_and_raise();
    int st = 0, i;
    for (i = 0; s[i] >= L'0' && s[i] <= L'9'; i++) st = st * 10 + (s[i] - L'0');
    if (st > 3) st = 3;
    /* The stock instfiles progress bar (read in update_progress) is the primary
       source for the percentage; a coarse phase only sets a floor so the number
       never stalls low while registry / shortcut writes are finishing. Stage 0
       ("extraction just started") must NOT touch the percentage at all. */
    if (st > W.stage) W.stage = st;
    if (st >= 1) {
        static const double floorPct[4] = { 0.0, 92.0, 96.0, 98.5 };
        update_progress();
        if (floorPct[st] > W.targetPct) {
            W.targetPct = floorPct[st];
            W.shownPct = W.targetPct;
        }
        ease_progress();
    }
    render_all();
    render_and_update();
}

/* NemoWiz::Failed - called from .onInstFailed */
__declspec(dllexport) void Failed(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)top; (void)extra;
    if (!W.hwnd) return;
    W.errDetail[0] = 0;
    {
        HWND dlg = find_inst_dlg();
        if (dlg) {
            HWND t = GetDlgItem(dlg, 1006);
            if (t) {
                wchar_t buf[600];
                buf[0] = 0;
                GetWindowTextW(t, buf, 600);
                if (buf[0] && lstrcmpW(buf, L" ") != 0) wcopy(W.errDetail, 600, buf);
            }
        }
    }
    W.state = ST_ERROR;
    W.hot = IT_NONE; W.pressed = IT_NONE;
    enter_state(ST_ERROR);
    hide_siblings_and_raise();
    render_all();
    render_and_update();
}

/* NemoWiz::GetLang -> "2052" (Simplified Chinese) or "1033" (English) */
__declspec(dllexport) void GetLang(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    push_str(top, W.isZh ? L"2052" : L"1033");
}

/* NemoWiz::Done - finish page; pushes "launch" or "done" */
__declspec(dllexport) void Done(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    if (!W.hwnd) { push_str(top, L"done"); return; }
    W.shownPct = 100.0; W.targetPct = 100.0;
    const wchar_t *act = run_modal(ST_DONE);
    W.live = 0;
    push_str(top, act);
}

/* NemoWiz::GetOption desktop|startmenu -> "1" or "0" (empty when not running interactively) */
__declspec(dllexport) void GetOption(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t key[32];
    pop_str(top, key, 32);
    if (!W.hwnd) { push_str(top, L""); return; }
    if (lstrcmpW(key, L"desktop") == 0) push_str(top, W.optDesk ? L"1" : L"0");
    else if (lstrcmpW(key, L"startmenu") == 0) push_str(top, W.optStart ? L"1" : L"0");
    else if (lstrcmpW(key, L"run") == 0) push_str(top, W.optRun ? L"1" : L"0");
    else push_str(top, L"");
}

/* NemoWiz::GetMode -> "user" or "all" (who the install is for) */
__declspec(dllexport) void GetMode(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    push_str(top, W.mode == MODE_ALL ? L"all" : L"user");
}

/* NemoWiz::SetOptions <desktop> <startmenu> <run> - presets the toggles for
 * the elevated child (its choices were made in the parent wizard, /O=xxxx). */
__declspec(dllexport) void SetOptions(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t d[8], s[8], r[8];
    d[0] = s[0] = r[0] = 0;
    pop_str(top, d, 8);
    pop_str(top, s, 8);
    pop_str(top, r, 8);
    W.optDesk = (d[0] == L'1');
    W.optStart = (s[0] == L'1');
    W.optRun = (r[0] == L'1');
}

/* NemoWiz::IsElevated -> "1" when this process has an administrator token */
__declspec(dllexport) void IsElevated(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    push_str(top, is_elevated() ? L"1" : L"0");
}

/* NemoWiz::RunElevated <exe> <params> -> "1" started, "0" declined / failed */
__declspec(dllexport) void RunElevated(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t file[600], params[1024];
    file[0] = params[0] = 0;
    pop_str(top, file, 600);
    pop_str(top, params, 1024);
    push_str(top, run_elevated(file, params, 0, NULL) ? L"1" : L"0");
}

/* NemoWiz::RunElevatedWait <exe> <params> -> "1:<exit code>" when the elevated
 * child ran to completion, "0" when UAC was declined / it could not start */
__declspec(dllexport) void RunElevatedWait(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t file[600], params[1024], res[48];
    DWORD ec = 0;
    file[0] = params[0] = 0;
    pop_str(top, file, 600);
    pop_str(top, params, 1024);
    if (!run_elevated(file, params, 1, &ec)) { push_str(top, L"0"); return; }
    wsprintfW(res, L"1:%lu", (unsigned long)ec);
    push_str(top, res);
}

/* NemoWiz::Info <key> - localised message box (see info_box) */
__declspec(dllexport) void Info(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t key[48];
    key[0] = 0;
    pop_str(top, key, 48);
    info_box(key);
}

/* NemoWiz::DirWritable <dir> -> "1" when this user can create/write <dir>, "0" otherwise.
 * Usable without the overlay window (wizard.nsh pre-flight + silent-install guard). */
__declspec(dllexport) void DirWritable(HWND parent, int sz, wchar_t *vars, void *top, void *extra)
{
    (void)parent; (void)sz; (void)vars; (void)extra;
    wchar_t dir[600];
    dir[0] = 0;
    pop_str(top, dir, 600);
    push_str(top, dir_writable(dir) ? L"1" : L"0");
}
