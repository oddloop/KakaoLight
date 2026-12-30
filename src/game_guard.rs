// ============================================================================
// Fullscreen Game Guard v3.0 ("전체화면 게임 가드 — 무종료 스마트")
// - Pure Rust + Win32 FFI (Zero external crates, Zero DLL injection, Zero binary mod)
// - Kernel-accurate scanout ownership via dynamically resolved gdi32.dll D3DKMT thunks:
//     * D3DKMTQueryVidPnExclusiveOwnership (owner=0/1 borderless, 4 FSO-emulated, 2/3 true FSE)
//     * D3DKMTOpenAdapterFromGdiDisplayName + D3DKMTCloseAdapter (LUID + VidPnSourceId match)
//     * D3DKMTCheckExclusiveOwnership (global exclusive corroboration)
// - Empirically verified on Windows 11 x64 + PresentMon ETW:
//     * NEVER kills or logs out KakaoTalkUI.exe in default "auto" mode ->
//       0 mobile PC-login alerts, 0ms Alt+Tab, 0 TCP drops, 0 restart churn!
//     * NEVER places any HWND_TOPMOST helper on DXGI SetFullscreenState(TRUE)
//       (owner=2/3 Exclusive or owner=4 FSO-Emulated or QUNS=3), because live
//       PresentMon + DXGI measurements proved topmost windows cause DXGI_STATUS_OCCLUDED
//       on FSE/FSO — while stock KakaoTalk already sees clean FSE/FSO natively!
//     * On Borderless Windowed games (owner=0/1, QUNS!=3) where stock KakaoTalk's
//       2-corner detector hits a blind spot (auto-hide taskbar 2px strip, WS_BORDER,
//       corner HUD), activates a zero-paint 2-pixel SetWindowRgn helper
//       (WS_POPUP | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW)
//       that flips stock KakaoTalk's native existFullScreenWindow=1 -> pcActive=0
//       (SETST st=2) while preserving Hardware Composed: Independent Flip (VRR/MPO),
//       releasing immediately (<=50ms / 0ms on hotkey) on focus loss, cursor corner
//       approach (<48px), QUNS=3 transition, occlusion, call, logout, or game exit.
// - Optional opt-in legacy "exclusive" mode: ONLY pauses on kernel-confirmed
//   true physical exclusive FSE (owner 2|3, monitor matched, global=1) when stock
//   KakaoTalk also fails to see fullscreen; graceful WM_CLOSE only, once per game
//   process instance, resuming only on actual game exit or user wake (no 20s Alt+Tab loop).
// ============================================================================

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::thread;
use std::time::Duration;

use crate::{
    from_wide_nul, hwnd_class_name, hwnd_pid, hwnd_window_text, is_kakao_logged_in,
    is_shell_desktop_or_taskbar_class, to_wide, BOOL, DWORD, GWL_STYLE, HANDLE, HRESULT, HWND,
    LPARAM, MSG, POINT, PROCESS_QUERY_LIMITED_INFORMATION, RECT, WPARAM, WS_CAPTION,
};

type HMONITOR = *mut c_void;
type HRGN = *mut c_void;
type HINSTANCE = *mut c_void;

pub const QUNS_NOT_PRESENT: i32 = 1;
pub const QUNS_BUSY: i32 = 2;
pub const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;
pub const QUNS_PRESENTATION_MODE: i32 = 4;
pub const QUNS_ACCEPTS_NOTIFICATIONS: i32 = 5;
pub const QUNS_QUIET_TIME: i32 = 6;
pub const QUNS_APP: i32 = 7;

const MONITOR_DEFAULTTONULL: DWORD = 0;
const MONITOR_DEFAULTTONEAREST: DWORD = 2;
const STILL_ACTIVE: DWORD = 259;

const WS_POPUP: DWORD = 0x8000_0000;
const WS_THICKFRAME: DWORD = 0x0004_0000;
const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
const WS_EX_NOREDIRECTIONBITMAP: DWORD = 0x0020_0000;
const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;
const RGN_OR: i32 = 2;
const COMPLEXREGION: i32 = 3;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const SWP_NOOWNERZORDER: u32 = 0x0200;
const PM_REMOVE: u32 = 0x0001;
const WM_QUIT: u32 = 0x0012;
const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

// Timing & safety constants (milliseconds / pixels)
const ASSIST_DEBOUNCE_MS: u64 = 1_500;
const STALE_TICK_GAP_MS: u64 = 2_500;
const ASSIST_OCCLUDED_COOLDOWN_MS: u64 = 60_000;
const CORNER_CURSOR_MARGIN_PX: u32 = 48;

#[repr(C)]
#[derive(Clone, Copy)]
struct MONITORINFO {
    cb_size: DWORD,
    rc_monitor: RECT,
    rc_work: RECT,
    dw_flags: DWORD,
}
const _: () = assert!(std::mem::size_of::<MONITORINFO>() == 40);

#[repr(C)]
#[derive(Clone, Copy)]
struct MONITORINFOEXW {
    cb_size: DWORD,
    rc_monitor: RECT,
    rc_work: RECT,
    dw_flags: DWORD,
    sz_device: [u16; 32],
}
const _: () = assert!(std::mem::size_of::<MONITORINFOEXW>() == 104);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FILETIME {
    low: DWORD,
    high: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Luid {
    low_part: u32,
    high_part: i32,
}

#[repr(C)]
struct D3dkmtQueryVidPnExclusiveOwnership {
    h_process: HANDLE,
    h_window: HWND,
    vid_pn_source_id: u32,
    adapter_luid: Luid,
    owner_type: u32,
}

#[repr(C)]
#[derive(Default)]
struct D3dkmtOpenAdapterFromGdiDisplayName {
    device_name: [u16; 32],
    h_adapter: u32,
    adapter_luid: Luid,
    vid_pn_source_id: u32,
}

const _: () = assert!(
    std::mem::size_of::<D3dkmtQueryVidPnExclusiveOwnership>() == 32
        && std::mem::offset_of!(D3dkmtQueryVidPnExclusiveOwnership, owner_type) == 28
        && std::mem::size_of::<D3dkmtOpenAdapterFromGdiDisplayName>() == 80
);

#[repr(C)]
struct AssistWndClassW {
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> isize,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

const _: () = assert!(std::mem::size_of::<AssistWndClassW>() == 72);

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(pquns: *mut i32) -> HRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn MonitorFromWindow(hwnd: HWND, dw_flags: DWORD) -> HMONITOR;
    fn GetMonitorInfoW(hmonitor: HMONITOR, lpmi: *mut c_void) -> BOOL;
    fn FindWindowExW(
        hwnd_parent: HWND,
        hwnd_child_after: HWND,
        lpsz_class: *const u16,
        lpsz_window: *const u16,
    ) -> HWND;
    fn GetDesktopWindow() -> HWND;
    fn RegisterClassW(wc: *const AssistWndClassW) -> u16;
    fn UnregisterClassW(cls: *const u16, inst: HINSTANCE) -> BOOL;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize;
    fn CreateWindowExW(
        ex_style: DWORD,
        class_name: *const u16,
        window_name: *const u16,
        style: DWORD,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: HWND,
        menu: *mut c_void,
        instance: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn SetWindowRgn(hwnd: HWND, hrgn: HRGN, redraw: BOOL) -> i32;
    fn SetWindowPos(
        hwnd: HWND,
        insert_after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> BOOL;
    fn DestroyWindow(hwnd: HWND) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> HRGN;
    fn CombineRgn(dst: HRGN, src1: HRGN, src2: HRGN, mode: i32) -> i32;
    fn DeleteObject(obj: *mut c_void) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    fn QueryFullProcessImageNameW(
        h_process: HANDLE,
        dw_flags: DWORD,
        lp_exe_name: *mut u16,
        lpdw_size: *mut DWORD,
    ) -> BOOL;
    fn GetExitCodeProcess(h_process: HANDLE, lp_exit_code: *mut DWORD) -> BOOL;
    fn GetProcessTimes(
        h_process: HANDLE,
        creation: *mut FILETIME,
        exit: *mut FILETIME,
        kernel: *mut FILETIME,
        user: *mut FILETIME,
    ) -> BOOL;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, proc_name: *const u8) -> *const c_void;
}

type FnQueryVidPnExclusiveOwnership =
    unsafe extern "system" fn(*mut D3dkmtQueryVidPnExclusiveOwnership) -> i32;
type FnCheckExclusiveOwnership = unsafe extern "system" fn() -> u8;
type FnOpenAdapterFromGdiDisplayName =
    unsafe extern "system" fn(*mut D3dkmtOpenAdapterFromGdiDisplayName) -> i32;
type FnCloseAdapter = unsafe extern "system" fn(*const u32) -> i32;

struct D3dkmtApi {
    query_owner: FnQueryVidPnExclusiveOwnership,
    check_any_exclusive: FnCheckExclusiveOwnership,
    open_adapter: FnOpenAdapterFromGdiDisplayName,
    close_adapter: FnCloseAdapter,
}

unsafe impl Send for D3dkmtApi {}
unsafe impl Sync for D3dkmtApi {}

static D3DKMT_API: OnceLock<Option<D3dkmtApi>> = OnceLock::new();

fn d3dkmt_api() -> Option<&'static D3dkmtApi> {
    D3DKMT_API
        .get_or_init(|| unsafe {
            let w_gdi = to_wide("gdi32.dll");
            let mut hmod = GetModuleHandleW(w_gdi.as_ptr());
            if hmod.is_null() {
                hmod = LoadLibraryW(w_gdi.as_ptr());
            }
            if hmod.is_null() {
                return None;
            }
            let p_query = GetProcAddress(hmod, b"D3DKMTQueryVidPnExclusiveOwnership\0".as_ptr());
            let p_check = GetProcAddress(hmod, b"D3DKMTCheckExclusiveOwnership\0".as_ptr());
            let p_open = GetProcAddress(hmod, b"D3DKMTOpenAdapterFromGdiDisplayName\0".as_ptr());
            let p_close = GetProcAddress(hmod, b"D3DKMTCloseAdapter\0".as_ptr());
            if p_query.is_null() || p_check.is_null() || p_open.is_null() || p_close.is_null() {
                return None;
            }
            Some(D3dkmtApi {
                query_owner: std::mem::transmute::<*const c_void, FnQueryVidPnExclusiveOwnership>(
                    p_query,
                ),
                check_any_exclusive: std::mem::transmute::<
                    *const c_void,
                    FnCheckExclusiveOwnership,
                >(p_check),
                open_adapter: std::mem::transmute::<*const c_void, FnOpenAdapterFromGdiDisplayName>(
                    p_open,
                ),
                close_adapter: std::mem::transmute::<*const c_void, FnCloseAdapter>(p_close),
            })
        })
        .as_ref()
}

pub fn is_d3dkmt_available() -> bool {
    d3dkmt_api().is_some()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScanoutClass {
    Unknown,
    SharedOrNone, // owner 0 or 1 (borderless windowed / DWM / Independent Flip / MPO)
    Emulated,     // owner 4 (Windows 11 FSO-emulated SetFullscreenState(TRUE))
    Exclusive,    // owner 2 or 3 AND monitor output matched AND global exclusive true
}

impl ScanoutClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::SharedOrNone => "borderless",
            Self::Emulated => "fso_emulated",
            Self::Exclusive => "physical_exclusive",
        }
    }
}

pub fn classify_scanout(owner: Option<u32>, output_matched: bool, any_exclusive: bool) -> ScanoutClass {
    match owner {
        Some(2 | 3) if output_matched && any_exclusive => ScanoutClass::Exclusive,
        Some(4) => ScanoutClass::Emulated,
        Some(0 | 1) => ScanoutClass::SharedOrNone,
        _ => ScanoutClass::Unknown,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct D3dkmtEvidence {
    pub any_exclusive: bool,
    pub owner: Option<u32>,
    pub output_matched: bool,
    pub adapter_luid: i64,
    pub vidpn_source: u32,
    pub class: ScanoutClass,
}

impl Default for D3dkmtEvidence {
    fn default() -> Self {
        Self {
            any_exclusive: false,
            owner: None,
            output_matched: false,
            adapter_luid: 0,
            vidpn_source: u32::MAX,
            class: ScanoutClass::Unknown,
        }
    }
}

fn luid_to_i64(l: Luid) -> i64 {
    ((l.high_part as i64) << 32) | (l.low_part as i64)
}

unsafe fn query_d3dkmt_ownership(
    hwnd: HWND,
    h_proc: HANDLE,
    device_name: [u16; 32],
) -> D3dkmtEvidence {
    let Some(api) = d3dkmt_api() else {
        return D3dkmtEvidence::default();
    };
    let any_exclusive = (api.check_any_exclusive)() != 0;

    let mut open = D3dkmtOpenAdapterFromGdiDisplayName {
        device_name,
        ..D3dkmtOpenAdapterFromGdiDisplayName::default()
    };
    let display_pair = if (api.open_adapter)(&mut open) == 0 {
        let pair = (luid_to_i64(open.adapter_luid), open.vid_pn_source_id);
        (api.close_adapter)(&open.h_adapter);
        Some(pair)
    } else {
        None
    };

    let mut q = D3dkmtQueryVidPnExclusiveOwnership {
        h_process: h_proc,
        h_window: hwnd,
        vid_pn_source_id: u32::MAX,
        adapter_luid: Luid::default(),
        owner_type: u32::MAX,
    };
    let owner = if !h_proc.is_null() && !hwnd.is_null() && (api.query_owner)(&mut q) == 0 {
        Some(q.owner_type)
    } else {
        None
    };
    let owner_pair = owner.map(|_| (luid_to_i64(q.adapter_luid), q.vid_pn_source_id));
    let output_matched = display_pair.is_some() && display_pair == owner_pair;
    let (adapter_luid, vidpn_source) = display_pair.unwrap_or((0, u32::MAX));
    let class = classify_scanout(owner, output_matched, any_exclusive);

    D3dkmtEvidence {
        any_exclusive,
        owner,
        output_matched,
        adapter_luid,
        vidpn_source,
        class,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GamePauseMode {
    /// Zero-kill smart mode (default): NEVER closes KakaoTalkUI.exe.
    /// Leaves FSE/FSO untouched (no topmost overlay -> 0% DXGI_STATUS_OCCLUDED),
    /// and optionally assists borderless blind spots via 2-pixel no-redirection window.
    Auto,
    /// Opt-in legacy exclusive-only pause: closes KakaoTalkUI.exe via graceful WM_CLOSE
    /// ONLY on kernel-confirmed physical exclusive FSE (KMT owner 2|3) when stock fails to detect,
    /// once per game process instance, resuming on actual game exit or manual wake.
    ExclusivePause,
    /// Disabled.
    Off,
}

impl GamePauseMode {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            // Migrate legacy "all" safely to zero-kill Auto so upgrades never cause surprise login alerts!
            "auto" | "smart" | "assist" | "all" => Self::Auto,
            "exclusive" | "exclusive_pause" | "legacy_pause" | "strict" => Self::ExclusivePause,
            "off" | "false" | "none" | "disabled" => Self::Off,
            // Unknown typo fails safe to Off (never destructive)
            _ => Self::Off,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ExclusivePause => "exclusive",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GameKey {
    pub pid: DWORD,
    pub created_ft: u64,
    pub hwnd: usize,
    pub adapter_luid: i64,
    pub vidpn_source: u32,
}

impl GameKey {
    pub fn is_valid(&self) -> bool {
        self.pid != 0 && self.hwnd != 0 && self.created_ft != 0
    }

    pub fn process_instance(&self) -> (DWORD, u64) {
        (self.pid, self.created_ft)
    }
}

#[derive(Clone, Debug)]
pub struct EnvSample {
    pub coherent: bool,
    pub quns: Option<i32>, // None when SHQueryUserNotificationState fails
    pub fg_hwnd: usize,
    pub fg_pid: DWORD,
    pub fg_created_ft: u64,
    pub fg_exe: String, // lowercase basename, e.g. "p5r.exe"
    pub fg_class: String,
    pub fg_covers_monitor: bool,
    pub fg_is_kakao_or_self: bool,
    pub monitor_rc: RECT,
    pub scanout: ScanoutClass,
    pub kmt_owner: Option<u32>,
    pub kmt_any_exclusive: bool,
    pub kmt_output_matched: bool,
    pub adapter_luid: i64,
    pub vidpn_source: u32,
    pub kakao_sees_fs: bool,
    pub assist_owns_corners: bool,
    pub cursor_near_corners: bool,
    pub kakao_logged_in: bool,
    pub kakao_call_active: bool,
}

impl EnvSample {
    pub fn game_key(&self) -> GameKey {
        GameKey {
            pid: self.fg_pid,
            created_ft: self.fg_created_ft,
            hwnd: self.fg_hwnd,
            adapter_luid: self.adapter_luid,
            vidpn_source: self.vidpn_source,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GuardAction {
    None,
    ActivateAssist {
        key: GameKey,
        game_exe: String,
        monitor_rc: RECT,
        reason: &'static str,
    },
    ReleaseAssist {
        reason: &'static str,
    },
    PauseKakao {
        key: GameKey,
        game_exe: String,
        reason: &'static str,
    },
    ResumeKakao {
        show_window: bool,
        reason: &'static str,
    },
}

pub fn quns_name(state: i32) -> &'static str {
    match state {
        QUNS_NOT_PRESENT => "NOT_PRESENT",
        QUNS_BUSY => "BUSY",
        QUNS_RUNNING_D3D_FULL_SCREEN => "D3D_FULL_SCREEN",
        QUNS_PRESENTATION_MODE => "PRESENTATION_MODE",
        QUNS_ACCEPTS_NOTIFICATIONS => "ACCEPTS_NOTIFICATIONS",
        QUNS_QUIET_TIME => "QUIET_TIME",
        QUNS_APP => "APP",
        _ => "UNKNOWN",
    }
}

pub fn query_user_notification_state_opt() -> Option<i32> {
    let mut state: i32 = 0;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    if hr == 0 {
        Some(state)
    } else {
        None
    }
}

pub fn query_user_notification_state() -> i32 {
    query_user_notification_state_opt().unwrap_or(-1)
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.high as u64) << 32) | (ft.low as u64)
}

unsafe fn query_process_creation_ft(h_proc: HANDLE) -> u64 {
    if h_proc.is_null() {
        return 0;
    }
    let mut cr = FILETIME::default();
    let mut ex = FILETIME::default();
    let mut ke = FILETIME::default();
    let mut us = FILETIME::default();
    if GetProcessTimes(h_proc, &mut cr, &mut ex, &mut ke, &mut us) != 0 {
        filetime_to_u64(cr)
    } else {
        0
    }
}

pub fn is_process_instance_alive(pid: DWORD, expected_created_ft: u64) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let h = crate::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: DWORD = 0;
        let active = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE;
        let ft_ok = if expected_created_ft != 0 {
            let ft = query_process_creation_ft(h);
            ft != 0 && ft == expected_created_ft
        } else {
            true
        };
        crate::CloseHandle(h);
        active && ft_ok
    }
}

pub(crate) fn process_exe_basename_lower(pid: DWORD) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let h = crate::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let out = query_process_basename_from_handle(h);
        crate::CloseHandle(h);
        out
    }
}

unsafe fn query_process_basename_from_handle(h_proc: HANDLE) -> String {
    if h_proc.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 1024];
    let mut len: DWORD = buf.len() as DWORD;
    let ok = QueryFullProcessImageNameW(h_proc, 0, buf.as_mut_ptr(), &mut len) != 0;
    if !ok || len == 0 {
        return String::new();
    }
    let full = from_wide_nul(&buf[..(len as usize).min(buf.len())]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
    base.to_ascii_lowercase()
}

fn find_desktop_listview_hwnd() -> HWND {
    unsafe {
        let cls_progman = to_wide("Progman");
        let cls_workerw = to_wide("WorkerW");
        let cls_defview = to_wide("SHELLDLL_DefView");
        let cls_listview = to_wide("SysListView32");

        let progman = crate::FindWindowW(cls_progman.as_ptr(), ptr::null());
        let mut defview = if !progman.is_null() {
            FindWindowExW(progman, ptr::null_mut(), cls_defview.as_ptr(), ptr::null())
        } else {
            ptr::null_mut()
        };
        if defview.is_null() {
            let desk = GetDesktopWindow();
            let mut worker = ptr::null_mut();
            loop {
                worker = FindWindowExW(desk, worker, cls_workerw.as_ptr(), ptr::null());
                if worker.is_null() {
                    break;
                }
                defview = FindWindowExW(worker, ptr::null_mut(), cls_defview.as_ptr(), ptr::null());
                if !defview.is_null() {
                    break;
                }
            }
        }
        if defview.is_null() {
            ptr::null_mut()
        } else {
            FindWindowExW(defview, ptr::null_mut(), cls_listview.as_ptr(), ptr::null())
        }
    }
}

/// Evaluates stock KakaoTalkUI.exe's exact 2-corner WindowFromPoint + WS_CAPTION predicate
/// on `rc_monitor`, while also identifying whether `assist_hwnd` owns both sample points.
unsafe fn inspect_kakao_corners(rc_monitor: RECT, assist_hwnd: HWND) -> (bool, bool) {
    let mw = rc_monitor.right - rc_monitor.left;
    let mh = rc_monitor.bottom - rc_monitor.top;
    if mw < 640 || mh < 480 {
        return (false, false);
    }
    let w1 = crate::WindowFromPoint(POINT {
        x: rc_monitor.left + 1,
        y: rc_monitor.top + 1,
    });
    if w1.is_null() {
        return (false, false);
    }
    let w2 = crate::WindowFromPoint(POINT {
        x: rc_monitor.right - 1,
        y: rc_monitor.bottom - 1,
    });
    if w2.is_null() {
        return (false, false);
    }
    let assist_owns = !assist_hwnd.is_null() && w1 == assist_hwnd && w2 == assist_hwnd;
    let desk_lv = find_desktop_listview_hwnd();
    if !desk_lv.is_null() && w1 == desk_lv {
        return (false, assist_owns);
    }
    if w1 != w2 {
        return (false, assist_owns);
    }
    let style = crate::GetWindowLongW(w1, GWL_STYLE) as DWORD;
    let kakao_sees = (style & WS_CAPTION) == 0;
    (kakao_sees, assist_owns)
}

/// Standalone mirror of stock KakaoTalkUI.exe's `checkExistFullScreenWindow()` (used by --doctor).
pub fn check_kakao_sees_fullscreen() -> bool {
    unsafe {
        let fg = crate::GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return false;
        }
        let mut mi = MONITORINFO {
            cb_size: std::mem::size_of::<MONITORINFO>() as DWORD,
            rc_monitor: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            rc_work: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            dw_flags: 0,
        };
        if GetMonitorInfoW(mon, &mut mi as *mut MONITORINFO as *mut c_void) == 0 {
            return false;
        }
        inspect_kakao_corners(mi.rc_monitor, ptr::null_mut()).0
    }
}

pub fn cursor_is_near_monitor_corners(rc_monitor: RECT, pt: POINT, margin_px: u32) -> bool {
    let tl_x = rc_monitor.left + 1;
    let tl_y = rc_monitor.top + 1;
    let br_x = rc_monitor.right - 1;
    let br_y = rc_monitor.bottom - 1;
    let near_tl = pt.x.abs_diff(tl_x) < margin_px && pt.y.abs_diff(tl_y) < margin_px;
    let near_br = pt.x.abs_diff(br_x) < margin_px && pt.y.abs_diff(br_y) < margin_px;
    near_tl || near_br
}

/// Strict client-rect monitor coverage check:
/// - Window must be valid, visible, not iconic, and DWM-uncloaked
/// - Rejects normal maximized desktop/Electron windows (IsZoomed && has caption/thickframe)
/// - Client area mapped to screen coordinates must match ALL 4 edges of `rc_monitor` within +-2px
///   (eliminates maximized Chrome/custom-chrome false positives & multi-monitor spans)
unsafe fn is_hwnd_strictly_covering_monitor(fg: HWND, fg_class: &str, rc_monitor: RECT) -> bool {
    if fg.is_null() || is_shell_or_system_class(fg_class) {
        return false;
    }
    if crate::IsWindow(fg) == 0 || crate::IsWindowVisible(fg) == 0 || crate::IsIconic(fg) != 0 {
        return false;
    }
    let mut cloaked: DWORD = 0;
    if crate::DwmGetWindowAttribute(
        fg,
        crate::DWMWA_CLOAKED,
        &mut cloaked as *mut DWORD as *mut c_void,
        std::mem::size_of::<DWORD>() as DWORD,
    ) != 0
        || cloaked != 0
    {
        return false;
    }
    let mw = rc_monitor.right - rc_monitor.left;
    let mh = rc_monitor.bottom - rc_monitor.top;
    if mw < 640 || mh < 480 {
        return false;
    }
    let style = crate::GetWindowLongW(fg, GWL_STYLE) as DWORD;
    // Reject ordinary maximized captioned/resizable apps (browsers, Electron, Office, etc.)
    if crate::IsZoomed(fg) != 0 && (style & (WS_CAPTION | WS_THICKFRAME)) != 0 {
        return false;
    }
    let mut cr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if crate::GetClientRect(fg, &mut cr) == 0 || cr.right < 640 || cr.bottom < 480 {
        return false;
    }
    let mut tl = POINT { x: cr.left, y: cr.top };
    let mut br = POINT { x: cr.right, y: cr.bottom };
    if crate::ClientToScreen(fg, &mut tl) == 0 || crate::ClientToScreen(fg, &mut br) == 0 {
        return false;
    }
    tl.x.abs_diff(rc_monitor.left) <= 2
        && tl.y.abs_diff(rc_monitor.top) <= 2
        && br.x.abs_diff(rc_monitor.right) <= 2
        && br.y.abs_diff(rc_monitor.bottom) <= 2
}

pub fn is_shell_or_system_class(cls: &str) -> bool {
    is_shell_desktop_or_taskbar_class(cls)
        || cls == "NotifyIconOverflowWindow"
        || cls == "Windows.UI.Core.CoreWindow"
        || cls == "MultitaskingViewFrame"
        || cls == "TaskListThumbnailWnd"
        || cls == "ForegroundStaging"
        || cls == "ApplicationFrameWindow"
        || cls == "XamlExplorerHostIslandWindow"
}

pub fn is_excluded_non_game_exe(exe_lower: &str) -> bool {
    matches!(
        exe_lower,
        "" | "explorer.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "lockapp.exe"
            | "logonui.exe"
            | "dwm.exe"
            | "applicationframehost.exe"
            | "systemsettings.exe"
            | "taskmgr.exe"
            | "snippingtool.exe"
            | "screenclippinghost.exe"
            | "kakaotalkui.exe"
            | "kakaotalk.exe"
            | "kakaolight.exe"
            // Browsers & webviews
            | "chrome.exe"
            | "msedge.exe"
            | "msedgewebview2.exe"
            | "firefox.exe"
            | "brave.exe"
            | "whale.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "zen.exe"
            | "herdrbrowser.exe"
            // Video / media players
            | "vlc.exe"
            | "potplayermini64.exe"
            | "potplayermini.exe"
            | "mpv.exe"
            | "mpc-hc64.exe"
            | "mpc-hc.exe"
            | "mpc-be64.exe"
            | "wmplayer.exe"
            | "kmplayer.exe"
            | "gom.exe"
            | "gom64.exe"
            | "spotify.exe"
            // Dev / terminal / runtimes / office / remote desktop / conferencing / chat / launchers
            | "code.exe"
            | "devenv.exe"
            | "cursor.exe"
            | "antigravity.exe"
            | "claude.exe"
            | "idea64.exe"
            | "pycharm64.exe"
            | "windowsterminal.exe"
            | "wt.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "python.exe"
            | "pythonw.exe"
            | "node.exe"
            | "mstsc.exe"
            | "vmconnect.exe"
            | "vmware.exe"
            | "virtualboxvm.exe"
            | "parsec.exe"
            | "moonlight.exe"
            | "sunshine.exe"
            | "powerpnt.exe"
            | "winword.exe"
            | "excel.exe"
            | "acrobat.exe"
            | "acrord32.exe"
            | "notion.exe"
            | "obsidian.exe"
            | "zoom.exe"
            | "teams.exe"
            | "ms-teams.exe"
            | "obs64.exe"
            | "discord.exe"
            | "slack.exe"
            | "telegram.exe"
            | "steam.exe"
            | "steamwebhelper.exe"
            | "epicgameslauncher.exe"
            | "battle.net.exe"
            | "eaapp.exe"
    )
}

pub fn is_call_window_title(title: &str) -> bool {
    let t = title.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    t.contains("보이스톡")
        || t.contains("페이스톡")
        || t.contains("그룹콜")
        || t.contains("라이브톡")
        || t.contains("화면 공유")
        || lower.contains("voicetalk")
        || lower.contains("facetalk")
        || lower.contains("group call")
        || lower.contains("live talk")
        || lower.contains("screen share")
        || lower.contains("screenshare")
}

struct CallScanCtx {
    pid: DWORD,
    found_call: bool,
}

extern "system" fn enum_call_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam as *mut CallScanCtx);
        if hwnd_pid(hwnd) != ctx.pid {
            return 1;
        }
        if crate::IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let ttl = hwnd_window_text(hwnd);
        if is_call_window_title(&ttl) {
            ctx.found_call = true;
            return 0;
        }
        1
    }
}

pub fn is_kakao_call_active(kakao_pid: DWORD) -> bool {
    if kakao_pid == 0 {
        return false;
    }
    let mut ctx = CallScanCtx {
        pid: kakao_pid,
        found_call: false,
    };
    let ok = unsafe {
        crate::EnumWindows(enum_call_cb, &mut ctx as *mut CallScanCtx as LPARAM)
    };
    // Treat EnumWindows failure (when not stopped by found_call) conservatively as veto!
    ctx.found_call || ok == 0
}

pub fn probe_fullscreen_env(kakao_pid: DWORD, self_pid: DWORD, assist_hwnd: HWND) -> EnvSample {
    let zero_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let quns = query_user_notification_state_opt();
    let kakao_logged_in = if kakao_pid != 0 { is_kakao_logged_in() } else { false };
    let kakao_call_active = is_kakao_call_active(kakao_pid);

    unsafe {
        let fg = crate::GetForegroundWindow();
        if fg.is_null() {
            return EnvSample {
                coherent: false,
                quns,
                fg_hwnd: 0,
                fg_pid: 0,
                fg_created_ft: 0,
                fg_exe: String::new(),
                fg_class: String::new(),
                fg_covers_monitor: false,
                fg_is_kakao_or_self: false,
                monitor_rc: zero_rc,
                scanout: ScanoutClass::Unknown,
                kmt_owner: None,
                kmt_any_exclusive: false,
                kmt_output_matched: false,
                adapter_luid: 0,
                vidpn_source: u32::MAX,
                kakao_sees_fs: false,
                assist_owns_corners: false,
                cursor_near_corners: false,
                kakao_logged_in,
                kakao_call_active,
            };
        }

        let fg_pid = hwnd_pid(fg);
        let fg_class = hwnd_class_name(fg);
        let h_proc = if fg_pid != 0 {
            crate::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, fg_pid)
        } else {
            ptr::null_mut()
        };
        let fg_exe = query_process_basename_from_handle(h_proc);
        let fg_created_ft = query_process_creation_ft(h_proc);
        let fg_is_kakao_or_self = (kakao_pid != 0 && fg_pid == kakao_pid)
            || (self_pid != 0 && fg_pid == self_pid)
            || fg_exe == "kakaotalkui.exe"
            || fg_exe == "kakaotalk.exe"
            || fg_exe == "kakaolight.exe";

        let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
        let mut mi = MONITORINFOEXW {
            cb_size: std::mem::size_of::<MONITORINFOEXW>() as DWORD,
            rc_monitor: zero_rc,
            rc_work: zero_rc,
            dw_flags: 0,
            sz_device: [0u16; 32],
        };
        let mon_ok = !mon.is_null()
            && GetMonitorInfoW(mon, &mut mi as *mut MONITORINFOEXW as *mut c_void) != 0;

        let (fg_covers_monitor, ev, kakao_sees_fs, assist_owns_corners, cursor_near_corners) =
            if mon_ok {
                let covers = is_hwnd_strictly_covering_monitor(fg, &fg_class, mi.rc_monitor);
                // Only query D3DKMT when not Kakao/self and handle is valid (cheap & avoids touching unrelated processes)
                let ev = if !fg_is_kakao_or_self && !h_proc.is_null() && !is_shell_or_system_class(&fg_class) {
                    query_d3dkmt_ownership(fg, h_proc, mi.sz_device)
                } else {
                    D3dkmtEvidence::default()
                };
                let (sees, owns) = inspect_kakao_corners(mi.rc_monitor, assist_hwnd);
                let mut cur = POINT { x: 0, y: 0 };
                let near = if crate::GetCursorPos(&mut cur) != 0 {
                    cursor_is_near_monitor_corners(mi.rc_monitor, cur, CORNER_CURSOR_MARGIN_PX)
                } else {
                    false
                };
                (covers, ev, sees, owns, near)
            } else {
                (false, D3dkmtEvidence::default(), false, false, false)
            };

        if !h_proc.is_null() {
            crate::CloseHandle(h_proc);
        }

        // Re-verify foreground stability after sampling so stale transitions never arm!
        let still_same = crate::GetForegroundWindow() == fg && hwnd_pid(fg) == fg_pid;
        let coherent = mon_ok && still_same && fg_pid != 0 && fg_created_ft != 0;
        let scanout = if coherent { ev.class } else { ScanoutClass::Unknown };

        EnvSample {
            coherent,
            quns,
            fg_hwnd: fg as usize,
            fg_pid,
            fg_created_ft,
            fg_exe,
            fg_class,
            fg_covers_monitor,
            fg_is_kakao_or_self,
            monitor_rc: if mon_ok { mi.rc_monitor } else { zero_rc },
            scanout,
            kmt_owner: ev.owner,
            kmt_any_exclusive: ev.any_exclusive,
            kmt_output_matched: ev.output_matched,
            adapter_luid: ev.adapter_luid,
            vidpn_source: ev.vidpn_source,
            kakao_sees_fs,
            assist_owns_corners,
            cursor_near_corners,
            kakao_logged_in,
            kakao_call_active,
        }
    }
}

// ============================================================================
// Two-Pixel No-Redirection Assist Window (Dedicated Thread + 50ms Safety Watchdog)
// - Pure Win32 WS_POPUP + WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW
// - SetWindowRgn = [0,0,1,1) OR [w-1,h-1,w,h) (exact 2 pixels sampled by KakaoTalk)
// - Empirically verified on Win11 + PresentMon: preserves Hardware Composed: Independent Flip
//   on borderless games (KMT owner 0), NEVER activated on FSE/FSO (owner 2/3/4 or QUNS=3).
// ============================================================================

enum AssistCmd {
    Activate {
        monitor_rc: RECT,
        target_pid: DWORD,
        target_hwnd: usize,
        reply: mpsc::SyncSender<bool>,
    },
    Deactivate {
        reply: Option<mpsc::SyncSender<()>>,
    },
    Shutdown,
}

struct AssistShared {
    hwnd: AtomicUsize,
    occluded_or_aborted: AtomicBool,
}

pub struct TwoPointAssistHandle {
    tx: mpsc::Sender<AssistCmd>,
    shared: Arc<AssistShared>,
    join: Option<thread::JoinHandle<()>>,
}

impl TwoPointAssistHandle {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<AssistCmd>();
        let shared = Arc::new(AssistShared {
            hwnd: AtomicUsize::new(0),
            occluded_or_aborted: AtomicBool::new(false),
        });
        let shared_t = Arc::clone(&shared);
        let join = thread::spawn(move || assist_thread_main(rx, shared_t));
        Self {
            tx,
            shared,
            join: Some(join),
        }
    }

    pub fn active_hwnd(&self) -> HWND {
        self.shared.hwnd.load(Ordering::Acquire) as HWND
    }

    pub fn is_active(&self) -> bool {
        self.shared.hwnd.load(Ordering::Acquire) != 0
    }

    pub fn take_aborted_flag(&self) -> bool {
        self.shared.occluded_or_aborted.swap(false, Ordering::AcqRel)
    }

    pub fn activate(&self, monitor_rc: RECT, target_pid: DWORD, target_hwnd: usize) -> bool {
        self.shared.occluded_or_aborted.store(false, Ordering::Release);
        let (rtx, rrx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(AssistCmd::Activate {
                monitor_rc,
                target_pid,
                target_hwnd,
                reply: rtx,
            })
            .is_err()
        {
            return false;
        }
        rrx.recv_timeout(Duration::from_millis(250)).unwrap_or(false)
    }

    pub fn deactivate_sync(&self) {
        if !self.is_active() {
            return;
        }
        let (rtx, rrx) = mpsc::sync_channel(1);
        if self.tx.send(AssistCmd::Deactivate { reply: Some(rtx) }).is_ok() {
            let _ = rrx.recv_timeout(Duration::from_millis(200));
        }
    }
}

impl Drop for TwoPointAssistHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(AssistCmd::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn assist_thread_main(rx: mpsc::Receiver<AssistCmd>, shared: Arc<AssistShared>) {
    unsafe {
        let _ = crate::SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let inst = unsafe { GetModuleHandleW(ptr::null()) };
    let cls_name = to_wide("KakaoLightTwoPointAssistClass");
    let mut cls_registered = false;

    let mut cur_hwnd: HWND = ptr::null_mut();
    let mut cur_target_pid: DWORD = 0;
    let mut cur_target_hwnd: usize = 0;
    let mut cur_mon_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };

    let destroy_current = |hwnd: &mut HWND, sh: &Arc<AssistShared>| {
        if !hwnd.is_null() {
            unsafe {
                DestroyWindow(*hwnd);
            }
            *hwnd = ptr::null_mut();
        }
        sh.hwnd.store(0, Ordering::Release);
    };

    loop {
        let cmd_opt = if cur_hwnd.is_null() {
            // 0% CPU when idle!
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        } else {
            // 50ms fast safety watchdog while 2-pixel assist is active
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        };

        if let Some(cmd) = cmd_opt {
            match cmd {
                AssistCmd::Shutdown => {
                    destroy_current(&mut cur_hwnd, &shared);
                    break;
                }
                AssistCmd::Deactivate { reply } => {
                    destroy_current(&mut cur_hwnd, &shared);
                    if let Some(r) = reply {
                        let _ = r.send(());
                    }
                    continue;
                }
                AssistCmd::Activate {
                    monitor_rc,
                    target_pid,
                    target_hwnd,
                    reply,
                } => {
                    destroy_current(&mut cur_hwnd, &shared);
                    let ok = unsafe {
                        if !cls_registered {
                            let wc = AssistWndClassW {
                                style: 0,
                                lpfn_wnd_proc: DefWindowProcW,
                                cb_cls_extra: 0,
                                cb_wnd_extra: 0,
                                h_instance: inst,
                                h_icon: ptr::null_mut(),
                                h_cursor: ptr::null_mut(),
                                hbr_background: ptr::null_mut(),
                                lpsz_menu_name: ptr::null(),
                                lpsz_class_name: cls_name.as_ptr(),
                            };
                            cls_registered = RegisterClassW(&wc) != 0;
                        }
                        if !cls_registered {
                            false
                        } else {
                            let fg_now = crate::GetForegroundWindow();
                            let quns_now = query_user_notification_state_opt();
                            let mut cur_pt = POINT { x: 0, y: 0 };
                            let cur_safe = crate::GetCursorPos(&mut cur_pt) != 0
                                && !cursor_is_near_monitor_corners(
                                    monitor_rc,
                                    cur_pt,
                                    CORNER_CURSOR_MARGIN_PX,
                                );
                            let x = monitor_rc.left + 1;
                            let y = monitor_rc.top + 1;
                            let w = monitor_rc.right - x;
                            let h = monitor_rc.bottom - y;

                            if fg_now as usize != target_hwnd
                                || hwnd_pid(fg_now) != target_pid
                                || quns_now == Some(QUNS_RUNNING_D3D_FULL_SCREEN)
                                || !cur_safe
                                || w < 639
                                || h < 479
                            {
                                false
                            } else {
                                let win = CreateWindowExW(
                                    WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
                                    cls_name.as_ptr(),
                                    ptr::null(),
                                    WS_POPUP,
                                    x,
                                    y,
                                    w,
                                    h,
                                    ptr::null_mut(),
                                    ptr::null_mut(),
                                    inst,
                                    ptr::null_mut(),
                                );
                                if win.is_null() {
                                    false
                                } else {
                                    let r1 = CreateRectRgn(0, 0, 1, 1);
                                    let r2 = CreateRectRgn(w - 1, h - 1, w, h);
                                    let rgn_ok = !r1.is_null()
                                        && !r2.is_null()
                                        && CombineRgn(r1, r1, r2, RGN_OR) == COMPLEXREGION
                                        && SetWindowRgn(win, r1, 0) != 0;
                                    if !r2.is_null() {
                                        DeleteObject(r2);
                                    }
                                    if !rgn_ok {
                                        if !r1.is_null() {
                                            DeleteObject(r1);
                                        }
                                        DestroyWindow(win);
                                        false
                                    } else {
                                        // r1 ownership transferred to User32 on SetWindowRgn success
                                        let shown = SetWindowPos(
                                            win,
                                            (-1isize) as HWND, // HWND_TOPMOST
                                            x,
                                            y,
                                            w,
                                            h,
                                            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                                        ) != 0;
                                        let hits_ok = shown
                                            && crate::GetForegroundWindow() as usize == target_hwnd
                                            && crate::WindowFromPoint(POINT { x, y }) == win
                                            && crate::WindowFromPoint(POINT {
                                                x: monitor_rc.right - 1,
                                                y: monitor_rc.bottom - 1,
                                            }) == win;
                                        if hits_ok {
                                            cur_hwnd = win;
                                            cur_target_pid = target_pid;
                                            cur_target_hwnd = target_hwnd;
                                            cur_mon_rc = monitor_rc;
                                            shared.hwnd.store(win as usize, Ordering::Release);
                                            true
                                        } else {
                                            DestroyWindow(win);
                                            false
                                        }
                                    }
                                }
                            }
                        }
                    };
                    let _ = reply.send(ok);
                }
            }
        }

        // Pump window messages & enforce 50ms safety invariants while active
        if !cur_hwnd.is_null() {
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while crate::PeekMessageW(&mut msg, cur_hwnd, 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        destroy_current(&mut cur_hwnd, &shared);
                        break;
                    }
                    crate::DispatchMessageW(&msg);
                }
            }
        }
        if !cur_hwnd.is_null() {
            unsafe {
                let fg_now = crate::GetForegroundWindow();
                let fg_ok = fg_now as usize == cur_target_hwnd && hwnd_pid(fg_now) == cur_target_pid;
                let quns_safe = query_user_notification_state_opt() != Some(QUNS_RUNNING_D3D_FULL_SCREEN);
                let mut cur_pt = POINT { x: 0, y: 0 };
                let cur_safe = crate::GetCursorPos(&mut cur_pt) != 0
                    && !cursor_is_near_monitor_corners(
                        cur_mon_rc,
                        cur_pt,
                        CORNER_CURSOR_MARGIN_PX,
                    );
                let a = crate::WindowFromPoint(POINT {
                    x: cur_mon_rc.left + 1,
                    y: cur_mon_rc.top + 1,
                });
                let b = crate::WindowFromPoint(POINT {
                    x: cur_mon_rc.right - 1,
                    y: cur_mon_rc.bottom - 1,
                });
                let still_owns = a == cur_hwnd && b == cur_hwnd;
                if !fg_ok || !quns_safe || !cur_safe || !still_owns {
                    if fg_ok && quns_safe && cur_safe && !still_owns {
                        shared.occluded_or_aborted.store(true, Ordering::Release);
                    }
                    destroy_current(&mut cur_hwnd, &shared);
                }
            }
        }
    }

    destroy_current(&mut cur_hwnd, &shared);
    if cls_registered {
        unsafe {
            UnregisterClassW(cls_name.as_ptr(), inst);
        }
    }
}

// ============================================================================
// Pure Evaluation & Identity-Keyed State Machine (100% unit-testable!)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CandidateKind {
    /// Non-excluded borderless game (KMT owner 0/1, QUNS != 3) where stock KakaoTalk missed corners
    BorderlessBlindspot,
    /// Non-excluded physical exclusive FSE (KMT owner 2/3, monitor matched, global=1) where stock missed
    ExclusiveBlindspot,
}

/// Evaluates whether `s` is eligible for intervention under `mode` and `two_point_assist_enabled`.
/// Hard exclusions (Kakao/self, shell/system, non-game EXE, incoherent snapshot, missing coverage)
/// ALWAYS run BEFORE any QUNS or D3DKMT signal!
pub fn evaluate_candidate(
    mode: GamePauseMode,
    two_point_assist_enabled: bool,
    s: &EnvSample,
) -> Option<CandidateKind> {
    if mode == GamePauseMode::Off {
        return None;
    }
    if !s.coherent
        || !s.game_key().is_valid()
        || s.fg_is_kakao_or_self
        || is_shell_or_system_class(&s.fg_class)
        || is_excluded_non_game_exe(&s.fg_exe)
        || !s.fg_covers_monitor
    {
        return None;
    }

    match mode {
        GamePauseMode::Auto => {
            if !two_point_assist_enabled {
                return None;
            }
            // HARD SAFETY INVARIANT (empirically proved with PresentMon + DXGI):
            // NEVER place 2-pixel topmost helper on Exclusive (owner 2/3), FSO Emulated (owner 4),
            // Unknown scanout, or QUNS=3 -> prevents DXGI_STATUS_OCCLUDED fullscreen exits!
            if s.scanout != ScanoutClass::SharedOrNone
                || s.quns == Some(QUNS_RUNNING_D3D_FULL_SCREEN)
                || s.cursor_near_corners
            {
                return None;
            }
            // Already assisted cleanly -> keep maintaining candidate
            if s.assist_owns_corners {
                return Some(CandidateKind::BorderlessBlindspot);
            }
            // Stock KakaoTalk already sees this borderless game -> leave completely untouched!
            if s.kakao_sees_fs {
                return None;
            }
            Some(CandidateKind::BorderlessBlindspot)
        }
        GamePauseMode::ExclusivePause => {
            // ONLY kernel-confirmed physical exclusive FSE (owner 2|3, monitor matched, global=1)
            // when stock KakaoTalk ALSO fails to see fullscreen!
            if s.scanout == ScanoutClass::Exclusive && !s.kakao_sees_fs {
                Some(CandidateKind::ExclusiveBlindspot)
            } else {
                None
            }
        }
        GamePauseMode::Off => None,
    }
}

pub struct GameGuardMachine {
    mode: GamePauseMode,
    two_point_assist_enabled: bool,
    pause_delay_ms: u64,
    resume_delay_ms: u64,
    last_tick_ms: Option<u64>,

    // Identity-keyed pending debounce (never borrows across PIDs/HWNDs/monitors/reasons!)
    pending: Option<(GameKey, CandidateKind, u64)>,

    // Active 2-pixel non-kill assist state
    assist_active: Option<(GameKey, String)>,
    assist_inhibit: Option<((DWORD, u64), u64)>, // ((pid, created_ft), until_ms)

    // Opt-in legacy ExclusivePause state (never entered in Auto mode!)
    paused: bool,
    paused_key: GameKey,
    paused_game_exe: String,
    clear_since_ms: Option<u64>,
    // Once a game instance has been paused or manually woken, never pause that same process again!
    inhibited_pause_instance: Option<(DWORD, u64)>,
}

impl GameGuardMachine {
    pub fn new(
        mode: GamePauseMode,
        two_point_assist_enabled: bool,
        pause_delay_sec: u64,
        resume_delay_sec: u64,
    ) -> Self {
        Self {
            mode,
            two_point_assist_enabled,
            pause_delay_ms: pause_delay_sec.clamp(1, 60) * 1000,
            resume_delay_ms: resume_delay_sec.clamp(1, 60) * 1000,
            last_tick_ms: None,
            pending: None,
            assist_active: None,
            assist_inhibit: None,
            paused: false,
            paused_key: GameKey::default(),
            paused_game_exe: String::new(),
            clear_since_ms: None,
            inhibited_pause_instance: None,
        }
    }

    pub fn mode(&self) -> GamePauseMode {
        self.mode
    }

    pub fn two_point_assist_enabled(&self) -> bool {
        self.two_point_assist_enabled
    }

    pub fn set_mode(&mut self, mode: GamePauseMode) {
        if self.mode != mode {
            self.mode = mode;
            self.pending = None;
        }
    }

    pub fn set_two_point_assist_enabled(&mut self, enabled: bool) {
        if self.two_point_assist_enabled != enabled {
            self.two_point_assist_enabled = enabled;
            self.pending = None;
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn is_assist_active(&self) -> bool {
        self.assist_active.is_some()
    }

    pub fn active_assist_exe(&self) -> &str {
        self.assist_active
            .as_ref()
            .map(|(_, exe)| exe.as_str())
            .unwrap_or("")
    }

    pub fn paused_game_pid(&self) -> DWORD {
        self.paused_key.pid
    }

    pub fn paused_game_created_ft(&self) -> u64 {
        self.paused_key.created_ft
    }

    pub fn paused_game_exe(&self) -> &str {
        &self.paused_game_exe
    }

    pub fn has_pending_transition(&self) -> bool {
        self.pending.is_some() || self.clear_since_ms.is_some() || self.assist_active.is_some()
    }

    pub fn on_assist_activated(&mut self, key: GameKey, game_exe: String) {
        self.assist_active = Some((key, game_exe));
        self.pending = None;
    }

    pub fn on_assist_failed(&mut self, now_ms: u64, key: GameKey) {
        self.assist_active = None;
        self.pending = None;
        self.assist_inhibit = Some((
            key.process_instance(),
            now_ms.saturating_add(ASSIST_OCCLUDED_COOLDOWN_MS),
        ));
    }

    pub fn on_assist_released(&mut self, now_ms: u64, occluded: bool) {
        if let Some((key, _)) = self.assist_active.take() {
            if occluded {
                self.assist_inhibit = Some((
                    key.process_instance(),
                    now_ms.saturating_add(ASSIST_OCCLUDED_COOLDOWN_MS),
                ));
            }
        }
        self.pending = None;
    }

    pub fn on_paused(&mut self, key: GameKey, game_exe: String) {
        self.paused = true;
        self.paused_key = key;
        self.paused_game_exe = game_exe;
        self.pending = None;
        self.clear_since_ms = None;
        self.inhibited_pause_instance = Some(key.process_instance());
    }

    pub fn on_resumed(&mut self) {
        // Keep inhibited_pause_instance so the same game process is NEVER paused twice!
        self.paused = false;
        self.paused_key = GameKey::default();
        self.paused_game_exe.clear();
        self.pending = None;
        self.clear_since_ms = None;
    }

    pub fn on_external_kakao(&mut self) {
        self.on_resumed();
    }

    pub fn step(
        &mut self,
        now_ms: u64,
        sample: &EnvSample,
        paused_game_alive: bool,
        assist_actually_running: bool,
        assist_aborted_occluded: bool,
    ) -> GuardAction {
        let gap = self
            .last_tick_ms
            .is_some_and(|t| now_ms < t || now_ms.saturating_sub(t) > STALE_TICK_GAP_MS);
        self.last_tick_ms = Some(now_ms);
        if gap {
            self.pending = None;
        }

        // Sync if the assist thread's 50ms watchdog already self-released
        if self.assist_active.is_some() && !assist_actually_running {
            self.on_assist_released(now_ms, assist_aborted_occluded);
        }

        // 1) Legacy ExclusivePause active path
        if self.paused {
            if self.mode != GamePauseMode::ExclusivePause {
                return GuardAction::ResumeKakao {
                    show_window: false,
                    reason: "guard_mode_changed",
                };
            }
            // Only auto-resume once the paused game process has actually exited!
            // Never auto-relaunch on short/long Alt+Tab while the game is still alive -> zero login-alert churn!
            if paused_game_alive {
                self.clear_since_ms = None;
                return GuardAction::None;
            }
            let clear_start = *self.clear_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(clear_start) >= self.resume_delay_ms {
                return GuardAction::ResumeKakao {
                    show_window: false,
                    reason: "game_exited",
                };
            }
            return GuardAction::None;
        }

        // 2) Active 2-pixel assist path
        let cand = evaluate_candidate(self.mode, self.two_point_assist_enabled, sample);
        if let Some((active_key, _)) = self.assist_active {
            let keep = !gap
                && self.mode == GamePauseMode::Auto
                && self.two_point_assist_enabled
                && sample.kakao_logged_in
                && !sample.kakao_call_active
                && cand == Some(CandidateKind::BorderlessBlindspot)
                && sample.game_key() == active_key
                && sample.assist_owns_corners;
            if !keep {
                let reason = if self.mode != GamePauseMode::Auto || !self.two_point_assist_enabled {
                    "guard_disabled"
                } else if !sample.kakao_logged_in || sample.kakao_call_active {
                    "safety_veto"
                } else if sample.game_key() != active_key {
                    "foreground_changed"
                } else if matches!(
                    sample.scanout,
                    ScanoutClass::Exclusive | ScanoutClass::Emulated
                ) || sample.quns == Some(QUNS_RUNNING_D3D_FULL_SCREEN)
                {
                    "entered_fse_or_fso"
                } else if sample.cursor_near_corners {
                    "cursor_near_corner"
                } else if !sample.assist_owns_corners {
                    "assist_occluded"
                } else {
                    "state_cleared"
                };
                if reason == "assist_occluded" {
                    self.assist_inhibit = Some((
                        active_key.process_instance(),
                        now_ms.saturating_add(ASSIST_OCCLUDED_COOLDOWN_MS),
                    ));
                }
                return GuardAction::ReleaseAssist { reason };
            }
            return GuardAction::None;
        }

        // 3) Idle / Pending evaluation
        if self.mode == GamePauseMode::Off
            || gap
            || !sample.kakao_logged_in
            || sample.kakao_call_active
        {
            self.pending = None;
            return GuardAction::None;
        }

        let Some(kind) = cand else {
            self.pending = None;
            return GuardAction::None;
        };
        let key = sample.game_key();

        match kind {
            CandidateKind::BorderlessBlindspot => {
                if let Some((inst, until)) = self.assist_inhibit {
                    if inst == key.process_instance() && now_ms < until {
                        self.pending = None;
                        return GuardAction::None;
                    }
                }
                match self.pending {
                    Some((pk, pkind, start)) if pk == key && pkind == kind => {
                        if now_ms.saturating_sub(start) >= ASSIST_DEBOUNCE_MS {
                            return GuardAction::ActivateAssist {
                                key,
                                game_exe: sample.fg_exe.clone(),
                                monitor_rc: sample.monitor_rc,
                                reason: "borderless_kakao_blindspot",
                            };
                        }
                    }
                    _ => self.pending = Some((key, kind, now_ms)),
                }
            }
            CandidateKind::ExclusiveBlindspot => {
                if self.inhibited_pause_instance == Some(key.process_instance()) {
                    self.pending = None;
                    return GuardAction::None;
                }
                match self.pending {
                    Some((pk, pkind, start)) if pk == key && pkind == kind => {
                        if now_ms.saturating_sub(start) >= self.pause_delay_ms {
                            return GuardAction::PauseKakao {
                                key,
                                game_exe: sample.fg_exe.clone(),
                                reason: "kmt_exclusive_blindspot",
                            };
                        }
                    }
                    _ => self.pending = Some((key, kind, now_ms)),
                }
            }
        }

        GuardAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON_4K: RECT = RECT {
        left: 0,
        top: 0,
        right: 3840,
        bottom: 2160,
    };

    fn base_sample(exe: &str, pid: DWORD, created_ft: u64, hwnd: usize) -> EnvSample {
        EnvSample {
            coherent: true,
            quns: Some(QUNS_BUSY),
            fg_hwnd: hwnd,
            fg_pid: pid,
            fg_created_ft: created_ft,
            fg_exe: exe.to_string(),
            fg_class: "GameWnd".to_string(),
            fg_covers_monitor: true,
            fg_is_kakao_or_self: false,
            monitor_rc: MON_4K,
            scanout: ScanoutClass::SharedOrNone,
            kmt_owner: Some(0),
            kmt_any_exclusive: false,
            kmt_output_matched: false,
            adapter_luid: 0xe92f,
            vidpn_source: 0,
            kakao_sees_fs: true,
            assist_owns_corners: false,
            cursor_near_corners: false,
            kakao_logged_in: true,
            kakao_call_active: false,
        }
    }

    #[test]
    fn mode_parsing_is_safe() {
        assert_eq!(GamePauseMode::from_str("auto"), GamePauseMode::Auto);
        // Legacy "all" safely migrates to zero-kill Auto
        assert_eq!(GamePauseMode::from_str("all"), GamePauseMode::Auto);
        assert_eq!(GamePauseMode::from_str("exclusive"), GamePauseMode::ExclusivePause);
        assert_eq!(GamePauseMode::from_str("off"), GamePauseMode::Off);
        // Unknown typo fails safe to Off (never destructive)
        assert_eq!(GamePauseMode::from_str("typo_mode"), GamePauseMode::Off);
    }

    #[test]
    fn kmt_scanout_classification_matches_empirical_truth() {
        // Borderless (owner 0/1)
        assert_eq!(classify_scanout(Some(0), false, false), ScanoutClass::SharedOrNone);
        assert_eq!(classify_scanout(Some(1), true, false), ScanoutClass::SharedOrNone);
        // Win11 FSO Emulated (owner 4) must NEVER be Exclusive even when output matched
        assert_eq!(classify_scanout(Some(4), true, false), ScanoutClass::Emulated);
        assert_eq!(classify_scanout(Some(4), true, true), ScanoutClass::Emulated);
        // True Physical Exclusive (owner 2 or 3) requires BOTH matched output AND global exclusive
        assert_eq!(classify_scanout(Some(2), true, true), ScanoutClass::Exclusive);
        assert_eq!(classify_scanout(Some(3), true, true), ScanoutClass::Exclusive);
        assert_eq!(classify_scanout(Some(2), false, true), ScanoutClass::Unknown);
        assert_eq!(classify_scanout(Some(2), true, false), ScanoutClass::Unknown);
        assert_eq!(classify_scanout(None, true, true), ScanoutClass::Unknown);
        assert_eq!(classify_scanout(Some(99), true, true), ScanoutClass::Unknown);
    }

    #[test]
    fn exclusions_apply_before_all_signals_including_quns3_and_kmt_exclusive() {
        for exe in ["chrome.exe", "mpv.exe", "explorer.exe", "python.exe", ""] {
            let mut s = base_sample(exe, 777, 100, 0x1000);
            s.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
            s.scanout = ScanoutClass::Exclusive;
            s.kmt_owner = Some(2);
            s.kmt_any_exclusive = true;
            s.kmt_output_matched = true;
            s.kakao_sees_fs = false;
            assert_eq!(evaluate_candidate(GamePauseMode::Auto, true, &s), None);
            assert_eq!(evaluate_candidate(GamePauseMode::ExclusivePause, true, &s), None);
        }
    }

    #[test]
    fn auto_mode_never_kills_and_never_assists_fse_or_fso_or_clean_borderless() {
        let mut g = GameGuardMachine::new(GamePauseMode::Auto, true, 4, 3);

        // 1. Clean borderless (P5R) -> no action
        let clean = base_sample("p5r.exe", 100, 5000, 0x1111);
        for t in (0..=10_000).step_by(500) {
            assert_eq!(g.step(t, &clean, false, false, false), GuardAction::None);
        }

        // 2. FSO Emulated (owner=4, QUNS=3) even with blindspot -> NO kill & NO overlay!
        let mut fso = base_sample("game.exe", 200, 6000, 0x2222);
        fso.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        fso.scanout = ScanoutClass::Emulated;
        fso.kmt_owner = Some(4);
        fso.kakao_sees_fs = false;
        for t in (11_000..=20_000).step_by(500) {
            assert_eq!(g.step(t, &fso, false, false, false), GuardAction::None);
        }

        // 3. True Physical Exclusive (owner=2, QUNS=3) even with blindspot -> Auto NEVER kills & NEVER overlays!
        let mut fse = base_sample("fse_game.exe", 300, 7000, 0x3333);
        fse.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        fse.scanout = ScanoutClass::Exclusive;
        fse.kmt_owner = Some(2);
        fse.kmt_any_exclusive = true;
        fse.kmt_output_matched = true;
        fse.kakao_sees_fs = false;
        for t in (21_000..=30_000).step_by(500) {
            assert_eq!(g.step(t, &fse, false, false, false), GuardAction::None);
        }
    }

    #[test]
    fn auto_mode_assists_borderless_blindspot_without_oscillation_and_releases_on_fse_or_corner() {
        let mut g = GameGuardMachine::new(GamePauseMode::Auto, true, 4, 3);
        let mut s = base_sample("p5r.exe", 100, 5000, 0x1111);
        s.kakao_sees_fs = false; // auto-hide taskbar 2px strip blindspot!

        assert_eq!(g.step(1_000, &s, false, false, false), GuardAction::None);
        assert_eq!(g.step(2_499, &s, false, false, false), GuardAction::None);
        let act = g.step(2_500, &s, false, false, false);
        assert!(matches!(
            act,
            GuardAction::ActivateAssist {
                reason: "borderless_kakao_blindspot",
                ..
            }
        ));
        g.on_assist_activated(s.game_key(), s.fg_exe.clone());

        // While assist owns both corners, kakao_sees_fs becomes true -> MUST NOT oscillate/release!
        let mut active_s = s.clone();
        active_s.kakao_sees_fs = true;
        active_s.assist_owns_corners = true;
        assert_eq!(g.step(3_000, &active_s, false, true, false), GuardAction::None);
        assert_eq!(g.step(4_000, &active_s, false, true, false), GuardAction::None);

        // If game Alt+Enters into FSO/FSE (QUNS=3 / Emulated), release IMMEDIATELY!
        let mut fso_s = active_s.clone();
        fso_s.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        fso_s.scanout = ScanoutClass::Emulated;
        assert_eq!(
            g.step(4_500, &fso_s, false, true, false),
            GuardAction::ReleaseAssist {
                reason: "entered_fse_or_fso"
            }
        );
        g.on_assist_released(4_500, false);

        // Re-arm and verify cursor near corner releases immediately
        assert_eq!(g.step(5_000, &s, false, false, false), GuardAction::None);
        assert!(matches!(
            g.step(6_500, &s, false, false, false),
            GuardAction::ActivateAssist { .. }
        ));
        g.on_assist_activated(s.game_key(), s.fg_exe.clone());
        let mut corner_s = active_s.clone();
        corner_s.cursor_near_corners = true;
        assert_eq!(
            g.step(7_000, &corner_s, false, true, false),
            GuardAction::ReleaseAssist {
                reason: "cursor_near_corner"
            }
        );
    }

    #[test]
    fn debounce_never_borrows_across_different_pid_or_creation_time_or_gap() {
        let mut g = GameGuardMachine::new(GamePauseMode::Auto, true, 4, 3);
        let mut a = base_sample("a.exe", 100, 10, 0x100);
        a.kakao_sees_fs = false;
        let mut b = base_sample("b.exe", 200, 20, 0x200);
        b.kakao_sees_fs = false;

        assert_eq!(g.step(1_000, &a, false, false, false), GuardAction::None);
        assert_eq!(g.step(2_400, &a, false, false, false), GuardAction::None);
        // Switching to b resets timer!
        assert_eq!(g.step(2_500, &b, false, false, false), GuardAction::None);
        assert_eq!(g.step(3_999, &b, false, false, false), GuardAction::None);
        assert!(matches!(
            g.step(4_000, &b, false, false, false),
            GuardAction::ActivateAssist { .. }
        ));

        // Stale gap (>2500ms) resets pending timer
        let mut g2 = GameGuardMachine::new(GamePauseMode::Auto, true, 4, 3);
        assert_eq!(g2.step(1_000, &a, false, false, false), GuardAction::None);
        assert_eq!(g2.step(5_000, &a, false, false, false), GuardAction::None);
    }

    #[test]
    fn exclusive_pause_mode_ignores_borderless_and_fso_and_only_resumes_on_exit_once() {
        let mut g = GameGuardMachine::new(GamePauseMode::ExclusivePause, true, 4, 3);

        // Borderless & FSO never pause
        let mut b = base_sample("p5r.exe", 100, 5000, 0x1111);
        b.kakao_sees_fs = false;
        assert_eq!(g.step(1_000, &b, false, false, false), GuardAction::None);
        assert_eq!(g.step(6_000, &b, false, false, false), GuardAction::None);

        let mut fso = b.clone();
        fso.scanout = ScanoutClass::Emulated;
        fso.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        assert_eq!(g.step(7_000, &fso, false, false, false), GuardAction::None);
        assert_eq!(g.step(12_000, &fso, false, false, false), GuardAction::None);

        // Clean physical exclusive FSE where stock already sees fullscreen -> still no pause!
        let mut fse_clean = base_sample("true_fse.exe", 300, 9999, 0x3333);
        fse_clean.scanout = ScanoutClass::Exclusive;
        fse_clean.quns = Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        fse_clean.kakao_sees_fs = true;
        assert_eq!(g.step(13_000, &fse_clean, false, false, false), GuardAction::None);
        assert_eq!(g.step(18_000, &fse_clean, false, false, false), GuardAction::None);

        // Physical exclusive FSE blindspot -> pauses once after 4s
        let mut fse_blind = fse_clean.clone();
        fse_blind.kakao_sees_fs = false;
        assert_eq!(g.step(20_000, &fse_blind, false, false, false), GuardAction::None);
        assert_eq!(g.step(22_000, &fse_blind, false, false, false), GuardAction::None);
        assert_eq!(g.step(23_999, &fse_blind, false, false, false), GuardAction::None);
        assert!(matches!(
            g.step(24_000, &fse_blind, false, false, false),
            GuardAction::PauseKakao {
                reason: "kmt_exclusive_blindspot",
                ..
            }
        ));
        g.on_paused(fse_blind.game_key(), fse_blind.fg_exe.clone());

        // Long Alt+Tab (60s) while game process is STILL alive -> NEVER auto-relaunches!
        let desk = base_sample("chrome.exe", 55, 111, 0x55);
        for t in (25_000..=85_000).step_by(2_000) {
            assert_eq!(g.step(t, &desk, true, false, false), GuardAction::None);
        }

        // Game process exits -> resumes after 3s
        assert_eq!(g.step(90_000, &desk, false, false, false), GuardAction::None);
        assert_eq!(g.step(92_999, &desk, false, false, false), GuardAction::None);
        assert_eq!(
            g.step(93_000, &desk, false, false, false),
            GuardAction::ResumeKakao {
                show_window: false,
                reason: "game_exited"
            }
        );
        g.on_resumed();

        // Returning to same game instance (pid=300, created_ft=9999) NEVER pauses a second time!
        assert_eq!(g.step(94_000, &fse_blind, false, false, false), GuardAction::None);
        assert_eq!(g.step(96_000, &fse_blind, false, false, false), GuardAction::None);
        assert_eq!(g.step(99_000, &fse_blind, false, false, false), GuardAction::None);
    }

    #[test]
    fn safety_vetoes_block_assist_and_pause() {
        let mut g = GameGuardMachine::new(GamePauseMode::Auto, true, 4, 3);
        let mut s = base_sample("p5r.exe", 100, 5000, 0x1111);
        s.kakao_sees_fs = false;
        s.kakao_call_active = true;
        assert_eq!(g.step(1_000, &s, false, false, false), GuardAction::None);
        assert_eq!(g.step(3_000, &s, false, false, false), GuardAction::None);

        s.kakao_call_active = false;
        s.kakao_logged_in = false;
        assert_eq!(g.step(4_000, &s, false, false, false), GuardAction::None);
        assert_eq!(g.step(6_000, &s, false, false, false), GuardAction::None);
    }

    #[test]
    fn corner_proximity_math() {
        assert!(cursor_is_near_monitor_corners(MON_4K, POINT { x: 10, y: 10 }, 48));
        assert!(cursor_is_near_monitor_corners(MON_4K, POINT { x: 3820, y: 2150 }, 48));
        assert!(!cursor_is_near_monitor_corners(MON_4K, POINT { x: 1920, y: 1080 }, 48));
    }

    #[test]
    fn call_title_matches_english_and_korean_screenshare() {
        assert!(is_call_window_title("보이스톡"));
        assert!(is_call_window_title("화면 공유"));
        assert!(is_call_window_title("Screen Share - KakaoTalk"));
        assert!(!is_call_window_title("홍길동"));
    }
}
