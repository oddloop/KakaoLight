// ============================================================================
// Fullscreen Game Guard ("전체화면 게임 가드")
// - Pure Rust + Win32 FFI (Zero external crates, Zero DLL injection, Zero binary mod)
// - Monitors Windows Shell/DXGI notification state (SHQueryUserNotificationState)
//   + foreground monitor coverage + exact mirror of stock KakaoTalkUI's own
//   2-corner WindowFromPoint + WS_CAPTION fullscreen detector!
// - Three modes ("auto" | "all" | "off"):
//   * "auto" (Smart Hybrid, default):
//       1) Direct3D Exclusive Fullscreen (QUNS_RUNNING_D3D_FULL_SCREEN) -> auto-pause
//          KakaoTalk so PC popups NEVER minimize the game and mobile gets 100% pushes!
//       2) Fullscreen Blind-Spot (non-browser/non-office fullscreen app covering monitor
//          while stock KakaoTalk's 2-corner+WS_CAPTION detector returns false, e.g.
//          WS_BORDER/FSO-promoted FSE or corner overlay) -> auto-pause!
//       3) Borderless windowed game cleanly detected by stock KakaoTalk -> keep
//          KakaoTalk alive (instant Alt+Tab, zero relaunch churn; stock KakaoTalk
//          already sends LOCO SETST { st: 2 }!).
//   * "all" (Strict):
//       Auto-pause on ANY fullscreen game (both Exclusive Fullscreen and Borderless
//       Windowed, excluding browsers, media players, IDEs, office, and shell) so
//       mobile notifications are guaranteed 100% regardless of in-app settings,
//       overlays, Sunshine streaming, or LOCO reconnect edge cases!
//   * "off": Disabled.
// - Safety invariants:
//   * NEVER auto-pause when logged out (!is_kakao_logged_in) or during active
//     VoiceTalk / FaceTalk / Group Call / LiveTalk / Screen Share!
//   * NEVER auto-pause while KakaoTalk or KakaoLight is in the foreground!
//   * Fast silent resume (default 3s) when the game exits; gentle Alt+Tab grace
//     window (20s) when the game process is still alive to prevent relaunch churn;
//     instant 0ms manual resume on hotkey / tray click / launcher wake!
// ============================================================================

use std::ffi::c_void;
use std::ptr;

use crate::{
    from_wide_nul, hwnd_class_name, hwnd_pid, hwnd_window_text, is_kakao_logged_in,
    is_shell_desktop_or_taskbar_class, to_wide, BOOL, DWORD, GWL_STYLE, HANDLE, HRESULT, HWND,
    LPARAM, POINT, PROCESS_QUERY_LIMITED_INFORMATION, RECT, WS_CAPTION,
};

type HMONITOR = *mut c_void;

pub const QUNS_NOT_PRESENT: i32 = 1;
pub const QUNS_BUSY: i32 = 2;
pub const QUNS_RUNNING_D3D_FULL_SCREEN: i32 = 3;
pub const QUNS_PRESENTATION_MODE: i32 = 4;
pub const QUNS_ACCEPTS_NOTIFICATIONS: i32 = 5;
pub const QUNS_QUIET_TIME: i32 = 6;
pub const QUNS_APP: i32 = 7;

const MONITOR_DEFAULTTONEAREST: DWORD = 2;
const STILL_ACTIVE: DWORD = 259;

// Anti-churn timings (milliseconds)
const ALT_TAB_RESUME_GRACE_MS: u64 = 20_000;
const REPAUSE_COOLDOWN_MS: u64 = 10_000;
const MANUAL_RESUME_GRACE_MS: u64 = 20_000;

#[repr(C)]
#[derive(Clone, Copy)]
struct MONITORINFO {
    cb_size: DWORD,
    rc_monitor: RECT,
    rc_work: RECT,
    dw_flags: DWORD,
}
const _: () = assert!(std::mem::size_of::<MONITORINFO>() == 40);

#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(pquns: *mut i32) -> HRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn MonitorFromWindow(hwnd: HWND, dw_flags: DWORD) -> HMONITOR;
    fn GetMonitorInfoW(hmonitor: HMONITOR, lpmi: *mut MONITORINFO) -> BOOL;
    fn FindWindowExW(
        hwnd_parent: HWND,
        hwnd_child_after: HWND,
        lpsz_class: *const u16,
        lpsz_window: *const u16,
    ) -> HWND;
    fn GetDesktopWindow() -> HWND;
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GamePauseMode {
    Auto,
    All,
    Off,
}

impl GamePauseMode {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "strict" | "always" => Self::All,
            "off" | "false" | "none" | "disabled" => Self::Off,
            _ => Self::Auto,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::All => "all",
            Self::Off => "off",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EnvSample {
    pub quns: i32,
    pub fg_pid: DWORD,
    pub fg_exe: String, // lowercase basename, e.g. "p5r.exe"
    pub fg_class: String,
    pub fg_covers_monitor: bool,
    pub fg_is_kakao_or_self: bool,
    pub kakao_sees_fs: bool,
    pub kakao_logged_in: bool,
    pub kakao_call_active: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GuardAction {
    None,
    PauseKakao {
        game_pid: DWORD,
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

pub fn query_user_notification_state() -> i32 {
    let mut state: i32 = QUNS_ACCEPTS_NOTIFICATIONS;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    if hr == 0 {
        state
    } else {
        QUNS_ACCEPTS_NOTIFICATIONS
    }
}

pub fn is_process_alive(pid: DWORD) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let h = crate::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: DWORD = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        crate::CloseHandle(h);
        ok && code == STILL_ACTIVE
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
        let mut buf = [0u16; 520];
        let mut len: DWORD = buf.len() as DWORD;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        crate::CloseHandle(h);
        if !ok || len == 0 {
            return String::new();
        }
        let full = from_wide_nul(&buf[..(len as usize).min(buf.len())]);
        let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
        base.to_ascii_lowercase()
    }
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

/// Exact mirror of stock KakaoTalkUI.exe's internal `checkExistFullScreenWindow()`.
/// KakaoLight is Per-Monitor DPI Aware v2, matching Qt6 KakaoTalkUI's exact coordinate space.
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
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let w1 = crate::WindowFromPoint(POINT {
            x: mi.rc_monitor.left + 1,
            y: mi.rc_monitor.top + 1,
        });
        if w1.is_null() {
            return false;
        }
        let w2 = crate::WindowFromPoint(POINT {
            x: mi.rc_monitor.right - 1,
            y: mi.rc_monitor.bottom - 1,
        });
        if w2.is_null() {
            return false;
        }
        let desk_lv = find_desktop_listview_hwnd();
        if !desk_lv.is_null() && w1 == desk_lv {
            return false;
        }
        if w1 != w2 {
            return false;
        }
        let style = crate::GetWindowLongW(w1, GWL_STYLE) as DWORD;
        (style & WS_CAPTION) == 0
    }
}

fn is_hwnd_covering_monitor(fg: HWND, fg_class: &str) -> bool {
    if fg.is_null() || is_shell_or_system_class(fg_class) {
        return false;
    }
    unsafe {
        if crate::IsWindow(fg) == 0 || crate::IsWindowVisible(fg) == 0 || crate::IsIconic(fg) != 0 {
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
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let mw = mi.rc_monitor.right - mi.rc_monitor.left;
        let mh = mi.rc_monitor.bottom - mi.rc_monitor.top;
        if mw < 640 || mh < 480 {
            return false;
        }
        let mut wr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if crate::GetWindowRect(fg, &mut wr) == 0 {
            return false;
        }
        // Allow 2px tolerance for borderless / DPI rounding
        wr.left <= mi.rc_monitor.left + 2
            && wr.top <= mi.rc_monitor.top + 2
            && wr.right >= mi.rc_monitor.right - 2
            && wr.bottom >= mi.rc_monitor.bottom - 2
    }
}

pub fn is_shell_or_system_class(cls: &str) -> bool {
    is_shell_desktop_or_taskbar_class(cls)
        || cls == "NotifyIconOverflowWindow"
        || cls == "Windows.UI.Core.CoreWindow"
        || cls == "MultitaskingViewFrame"
        || cls == "TaskListThumbnailWnd"
        || cls == "ForegroundStaging"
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
            | "kakaotalkui.exe"
            | "kakaotalk.exe"
            | "kakaolight.exe"
            // Browsers
            | "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "whale.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "zen.exe"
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
            // Dev / terminal / office / remote desktop / conferencing
            | "code.exe"
            | "devenv.exe"
            | "cursor.exe"
            | "idea64.exe"
            | "pycharm64.exe"
            | "windowsterminal.exe"
            | "wt.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "mstsc.exe"
            | "vmconnect.exe"
            | "vmware.exe"
            | "virtualboxvm.exe"
            | "powerpnt.exe"
            | "winword.exe"
            | "excel.exe"
            | "acrobat.exe"
            | "acrord32.exe"
            | "zoom.exe"
            | "teams.exe"
            | "ms-teams.exe"
            | "obs64.exe"
            | "discord.exe"
            | "slack.exe"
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
    unsafe {
        crate::EnumWindows(enum_call_cb, &mut ctx as *mut CallScanCtx as LPARAM);
    }
    ctx.found_call
}

pub fn probe_fullscreen_env(kakao_pid: DWORD, self_pid: DWORD) -> EnvSample {
    let quns = query_user_notification_state();
    let fg = unsafe { crate::GetForegroundWindow() };
    let fg_pid = hwnd_pid(fg);
    let fg_class = if fg.is_null() {
        String::new()
    } else {
        hwnd_class_name(fg)
    };
    let fg_exe = process_exe_basename_lower(fg_pid);
    let fg_covers_monitor = is_hwnd_covering_monitor(fg, &fg_class);
    let fg_is_kakao_or_self = (kakao_pid != 0 && fg_pid == kakao_pid)
        || (self_pid != 0 && fg_pid == self_pid)
        || fg_exe == "kakaotalkui.exe"
        || fg_exe == "kakaolight.exe";
    let kakao_sees_fs = check_kakao_sees_fullscreen();
    let kakao_logged_in = if kakao_pid != 0 { is_kakao_logged_in() } else { false };
    let kakao_call_active = is_kakao_call_active(kakao_pid);

    EnvSample {
        quns,
        fg_pid,
        fg_exe,
        fg_class,
        fg_covers_monitor,
        fg_is_kakao_or_self,
        kakao_sees_fs,
        kakao_logged_in,
        kakao_call_active,
    }
}

/// Evaluates whether the current environment sample satisfies the pause trigger for `mode`.
/// Returns `Some(reason)` when pause should be armed/maintained, or `None` when clear.
pub fn evaluate_trigger(mode: GamePauseMode, s: &EnvSample) -> Option<&'static str> {
    if mode == GamePauseMode::Off {
        return None;
    }
    if s.fg_is_kakao_or_self || is_shell_or_system_class(&s.fg_class) {
        return None;
    }

    // Signal 1: True Direct3D Exclusive Fullscreen (OS kernel/DXGI reported) -> ALWAYS trigger!
    if s.quns == QUNS_RUNNING_D3D_FULL_SCREEN {
        return Some("d3d_exclusive_fullscreen");
    }

    // Signal 2: Non-excluded fullscreen game/app (Borderless or FSO-promoted FSE)
    let is_fullscreen_game_app =
        (s.quns == QUNS_BUSY || s.fg_covers_monitor) && s.fg_covers_monitor && !is_excluded_non_game_exe(&s.fg_exe);

    if !is_fullscreen_game_app {
        return None;
    }

    match mode {
        GamePauseMode::Auto => {
            // Only pause borderless/FSO games in Auto mode when stock KakaoTalk's own
            // 2-corner + WS_CAPTION fullscreen detector FAILS (blind spot)!
            if !s.kakao_sees_fs {
                Some("fullscreen_kakao_blindspot")
            } else {
                None
            }
        }
        GamePauseMode::All => Some("fullscreen_game_all"),
        GamePauseMode::Off => None,
    }
}

pub struct GameGuardMachine {
    mode: GamePauseMode,
    pause_delay_ms: u64,
    resume_delay_ms: u64,
    paused: bool,
    paused_game_pid: DWORD,
    paused_game_exe: String,
    trigger_since_ms: Option<u64>,
    clear_since_ms: Option<u64>,
    suppress_pause_until_ms: u64,
}

impl GameGuardMachine {
    pub fn new(mode: GamePauseMode, pause_delay_sec: u64, resume_delay_sec: u64) -> Self {
        Self {
            mode,
            pause_delay_ms: pause_delay_sec.clamp(1, 60) * 1000,
            resume_delay_ms: resume_delay_sec.clamp(1, 60) * 1000,
            paused: false,
            paused_game_pid: 0,
            paused_game_exe: String::new(),
            trigger_since_ms: None,
            clear_since_ms: None,
            suppress_pause_until_ms: 0,
        }
    }

    pub fn mode(&self) -> GamePauseMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: GamePauseMode) {
        self.mode = mode;
        if mode == GamePauseMode::Off {
            self.trigger_since_ms = None;
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn paused_game_pid(&self) -> DWORD {
        self.paused_game_pid
    }

    pub fn paused_game_exe(&self) -> &str {
        &self.paused_game_exe
    }

    pub fn has_pending_transition(&self) -> bool {
        self.trigger_since_ms.is_some() || self.clear_since_ms.is_some()
    }

    pub fn on_paused(&mut self, _now_ms: u64, game_pid: DWORD, game_exe: String) {
        self.paused = true;
        self.paused_game_pid = game_pid;
        self.paused_game_exe = game_exe;
        self.trigger_since_ms = None;
        self.clear_since_ms = None;
    }

    pub fn on_resumed(&mut self, now_ms: u64, manual: bool) {
        self.paused = false;
        self.paused_game_pid = 0;
        self.paused_game_exe.clear();
        self.trigger_since_ms = None;
        self.clear_since_ms = None;
        let grace = if manual {
            MANUAL_RESUME_GRACE_MS
        } else {
            REPAUSE_COOLDOWN_MS
        };
        self.suppress_pause_until_ms = now_ms.saturating_add(grace);
    }

    pub fn on_external_kakao(&mut self, now_ms: u64) {
        self.on_resumed(now_ms, true);
    }

    pub fn step(&mut self, now_ms: u64, sample: &EnvSample, paused_game_alive: bool) -> GuardAction {
        let trigger = evaluate_trigger(self.mode, sample);

        if !self.paused {
            self.clear_since_ms = None;
            if self.mode == GamePauseMode::Off
                || now_ms < self.suppress_pause_until_ms
                || !sample.kakao_logged_in
                || sample.kakao_call_active
            {
                self.trigger_since_ms = None;
                return GuardAction::None;
            }
            if let Some(reason) = trigger {
                let start = *self.trigger_since_ms.get_or_insert(now_ms);
                if now_ms.saturating_sub(start) >= self.pause_delay_ms {
                    return GuardAction::PauseKakao {
                        game_pid: sample.fg_pid,
                        game_exe: sample.fg_exe.clone(),
                        reason,
                    };
                }
            } else {
                self.trigger_since_ms = None;
            }
            GuardAction::None
        } else {
            // Currently paused
            if self.mode == GamePauseMode::Off {
                return GuardAction::ResumeKakao {
                    show_window: false,
                    reason: "guard_disabled",
                };
            }
            // If trigger is active again (or user returned to the paused game), reset clear timer
            if trigger.is_some()
                || (self.paused_game_pid != 0 && sample.fg_pid == self.paused_game_pid && sample.fg_covers_monitor)
            {
                self.clear_since_ms = None;
                return GuardAction::None;
            }
            // No longer in a triggered fullscreen game -> start resume debounce!
            let clear_start = *self.clear_since_ms.get_or_insert(now_ms);
            // If the game process already exited -> fast resume (resume_delay_ms, default 3s).
            // If the game process is still alive (user briefly Alt+Tabbed to wiki/desktop) ->
            // use a gentler grace window (20s) to avoid kill/relaunch churn!
            let needed_ms = if paused_game_alive {
                self.resume_delay_ms.max(ALT_TAB_RESUME_GRACE_MS)
            } else {
                self.resume_delay_ms
            };
            if now_ms.saturating_sub(clear_start) >= needed_ms {
                let reason = if paused_game_alive {
                    "desktop_alt_tab_timeout"
                } else {
                    "game_exited"
                };
                return GuardAction::ResumeKakao {
                    show_window: false,
                    reason,
                };
            }
            GuardAction::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop_sample() -> EnvSample {
        EnvSample {
            quns: QUNS_ACCEPTS_NOTIFICATIONS,
            fg_pid: 1000,
            fg_exe: "explorer.exe".to_string(),
            fg_class: "CabinetWClass".to_string(),
            fg_covers_monitor: false,
            fg_is_kakao_or_self: false,
            kakao_sees_fs: false,
            kakao_logged_in: true,
            kakao_call_active: false,
        }
    }

    fn fse_game_sample(exe: &str, pid: DWORD, kakao_sees_fs: bool) -> EnvSample {
        EnvSample {
            quns: QUNS_RUNNING_D3D_FULL_SCREEN,
            fg_pid: pid,
            fg_exe: exe.to_string(),
            fg_class: "GameWndClass".to_string(),
            fg_covers_monitor: true,
            fg_is_kakao_or_self: false,
            kakao_sees_fs,
            kakao_logged_in: true,
            kakao_call_active: false,
        }
    }

    fn borderless_game_sample(exe: &str, pid: DWORD, kakao_sees_fs: bool) -> EnvSample {
        EnvSample {
            quns: QUNS_BUSY,
            fg_pid: pid,
            fg_exe: exe.to_string(),
            fg_class: "GameWndClass".to_string(),
            fg_covers_monitor: true,
            fg_is_kakao_or_self: false,
            kakao_sees_fs,
            kakao_logged_in: true,
            kakao_call_active: false,
        }
    }

    #[test]
    fn test_auto_mode_pauses_on_d3d_fse_after_debounce() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        let fse = fse_game_sample("p5r.exe", 5555, true);

        assert_eq!(gm.step(10_000, &fse, false), GuardAction::None);
        assert!(gm.has_pending_transition());
        assert_eq!(gm.step(13_500, &fse, false), GuardAction::None);
        assert_eq!(
            gm.step(14_000, &fse, false),
            GuardAction::PauseKakao {
                game_pid: 5555,
                game_exe: "p5r.exe".to_string(),
                reason: "d3d_exclusive_fullscreen",
            }
        );
    }

    #[test]
    fn test_auto_mode_keeps_kakao_alive_on_clean_borderless_but_pauses_on_blindspot() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);

        // Borderless game cleanly seen by stock KakaoTalk -> keep alive!
        let clean_bl = borderless_game_sample("p5r.exe", 5555, true);
        assert_eq!(gm.step(1_000, &clean_bl, false), GuardAction::None);
        assert_eq!(gm.step(20_000, &clean_bl, false), GuardAction::None);
        assert!(!gm.has_pending_transition());

        // Same borderless game, but overlay/WS_BORDER causes stock KakaoTalk to return false -> Pause!
        let blind_bl = borderless_game_sample("p5r.exe", 5555, false);
        assert_eq!(gm.step(30_000, &blind_bl, false), GuardAction::None);
        assert_eq!(
            gm.step(34_000, &blind_bl, false),
            GuardAction::PauseKakao {
                game_pid: 5555,
                game_exe: "p5r.exe".to_string(),
                reason: "fullscreen_kakao_blindspot",
            }
        );
    }

    #[test]
    fn test_all_mode_pauses_both_fse_and_borderless_games_but_excludes_browsers_and_players() {
        let mut gm = GameGuardMachine::new(GamePauseMode::All, 4, 3);

        // Chrome F11 YouTube (even if kakao_sees_fs=false) -> NEVER pause!
        let mut chrome = borderless_game_sample("chrome.exe", 2222, false);
        assert_eq!(gm.step(1_000, &chrome, false), GuardAction::None);
        assert_eq!(gm.step(20_000, &chrome, false), GuardAction::None);

        // VLC fullscreen movie -> NEVER pause!
        chrome.fg_exe = "vlc.exe".to_string();
        assert_eq!(gm.step(25_000, &chrome, false), GuardAction::None);
        assert_eq!(gm.step(40_000, &chrome, false), GuardAction::None);

        // Borderless game in All mode -> pauses after 4s even when kakao_sees_fs=true!
        let clean_bl = borderless_game_sample("so2r.exe", 7777, true);
        assert_eq!(gm.step(50_000, &clean_bl, false), GuardAction::None);
        assert_eq!(
            gm.step(54_000, &clean_bl, false),
            GuardAction::PauseKakao {
                game_pid: 7777,
                game_exe: "so2r.exe".to_string(),
                reason: "fullscreen_game_all",
            }
        );
    }

    #[test]
    fn test_safety_guards_block_pause_when_logged_out_or_in_call() {
        let mut gm = GameGuardMachine::new(GamePauseMode::All, 4, 3);

        let mut fse_out = fse_game_sample("p5r.exe", 5555, false);
        fse_out.kakao_logged_in = false;
        assert_eq!(gm.step(1_000, &fse_out, false), GuardAction::None);
        assert_eq!(gm.step(10_000, &fse_out, false), GuardAction::None);

        let mut fse_call = fse_game_sample("p5r.exe", 5555, false);
        fse_call.kakao_call_active = true;
        assert_eq!(gm.step(11_000, &fse_call, false), GuardAction::None);
        assert_eq!(gm.step(20_000, &fse_call, false), GuardAction::None);
    }

    #[test]
    fn test_resume_fast_on_game_exit_and_graceful_on_alt_tab() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        gm.on_paused(10_000, 5555, "p5r.exe".to_string());
        let desk = desktop_sample();

        // Brief Alt+Tab while game PID 5555 is STILL alive -> stays paused up to 20s!
        assert_eq!(gm.step(11_000, &desk, true), GuardAction::None);
        assert_eq!(gm.step(25_000, &desk, true), GuardAction::None);
        assert_eq!(
            gm.step(31_000, &desk, true),
            GuardAction::ResumeKakao {
                show_window: false,
                reason: "desktop_alt_tab_timeout",
            }
        );

        // Now test fast resume when game PID exits!
        let mut gm2 = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        gm2.on_paused(10_000, 5555, "p5r.exe".to_string());
        assert_eq!(gm2.step(11_000, &desk, false), GuardAction::None);
        assert_eq!(gm2.step(13_500, &desk, false), GuardAction::None);
        assert_eq!(
            gm2.step(14_000, &desk, false),
            GuardAction::ResumeKakao {
                show_window: false,
                reason: "game_exited",
            }
        );
    }

    #[test]
    fn test_manual_resume_cooldown_prevents_immediate_repause() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        gm.on_paused(10_000, 5555, "p5r.exe".to_string());
        gm.on_resumed(15_000, true); // manual wake -> 20s grace until 35_000

        let fse = fse_game_sample("p5r.exe", 5555, false);
        assert_eq!(gm.step(20_000, &fse, false), GuardAction::None);
        assert_eq!(gm.step(34_000, &fse, false), GuardAction::None);
        // After grace ends (35_000), full 4s debounce starts -> pauses at 39_000
        assert_eq!(gm.step(35_000, &fse, false), GuardAction::None);
        assert_eq!(
            gm.step(39_000, &fse, false),
            GuardAction::PauseKakao {
                game_pid: 5555,
                game_exe: "p5r.exe".to_string(),
                reason: "d3d_exclusive_fullscreen",
            }
        );
    }

    #[test]
    fn test_splash_flicker_resets_debounce() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        let fse = fse_game_sample("p5r.exe", 5555, false);
        let desk = desktop_sample();

        assert_eq!(gm.step(1_000, &fse, false), GuardAction::None);
        assert_eq!(gm.step(3_500, &fse, false), GuardAction::None);
        // Splash vanishes for 1 tick -> timer resets!
        assert_eq!(gm.step(4_000, &desk, false), GuardAction::None);
        assert!(!gm.has_pending_transition());
        assert_eq!(gm.step(4_500, &fse, false), GuardAction::None);
        assert_eq!(gm.step(7_500, &fse, false), GuardAction::None);
        assert_eq!(
            gm.step(8_500, &fse, false),
            GuardAction::PauseKakao {
                game_pid: 5555,
                game_exe: "p5r.exe".to_string(),
                reason: "d3d_exclusive_fullscreen",
            }
        );
    }

    #[test]
    fn test_disabling_guard_while_paused_resumes_immediately() {
        let mut gm = GameGuardMachine::new(GamePauseMode::Auto, 4, 3);
        gm.on_paused(10_000, 5555, "p5r.exe".to_string());
        gm.set_mode(GamePauseMode::Off);
        let fse = fse_game_sample("p5r.exe", 5555, false);
        assert_eq!(
            gm.step(11_000, &fse, true),
            GuardAction::ResumeKakao {
                show_window: false,
                reason: "guard_disabled",
            }
        );
    }

    #[test]
    fn test_call_window_title_detection() {
        assert!(is_call_window_title("홍길동 - 보이스톡"));
        assert!(is_call_window_title("페이스톡"));
        assert!(is_call_window_title("그룹콜 (3)"));
        assert!(is_call_window_title("VoiceTalk"));
        assert!(!is_call_window_title("카카오톡"));
        assert!(!is_call_window_title("가족방"));
    }
}
