// ============================================================================
// Default Silent Send ("기본 조용히 보내기")
// - Pure Rust + Win32 / COM IUIAutomation FFI (Zero external crates, Zero DLL injection)
// - Default OFF; hooks & COM UIA thread are ONLY active while enabled!
// - Intercepts unmodified Enter (in chat TextObjectTextArea) & Send button left-click
//   to send silently via Send Options -> 조용히 보내기
// - 1-time normal send WITH notification escape hatches:
//   * Ctrl+Enter (keyboard, in chat TextObjectTextArea; Shift+Enter remains newline)
//   * Shift+Click on Send button (mouse)
// - Cloaks Qt6 MenuWindow at EVENT_OBJECT_CREATE (~15ms BEFORE ShowWindow!) via
//   WS_EX_LAYERED(alpha=0) + WS_EX_TRANSPARENT + empty SetWindowRgn + offscreen SetWindowPos
//   -> 0 visible pixels, 0 focus steal (WS_EX_NOACTIVATE), ~25-35ms roundtrip
// - Commits active Korean/CJK IME preedit before invoking Send Options -> 조용히 보내기
// - Buffers rapid-fire keystrokes during the ~30ms transaction and replays them cleanly
// ============================================================================

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::{
    com_release, com_vtable_fn, from_wide_nul, is_kakao_chat_window, is_modifier_vk, log_line,
    BOOL, CLSCTX_INPROC_SERVER, DWORD, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, GUID, GWL_EXSTYLE, HANDLE, HRESULT,
    HWINEVENTHOOK, HWND, LPARAM, LRESULT, MSG, POINT, RECT, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, UINT, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_KEYUP,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WPARAM,
};

type HHOOK = *mut c_void;

const WH_KEYBOARD_LL: i32 = 13;
const WH_MOUSE_LL: i32 = 14;
const HC_ACTION: i32 = 0;

const EVENT_OBJECT_CREATE: DWORD = 0x8000;
const COINIT_MULTITHREADED: DWORD = 0x0;

const WS_EX_TRANSPARENT: DWORD = 0x0000_0020;
const WS_EX_LAYERED: DWORD = 0x0008_0000;
const LWA_ALPHA: DWORD = 0x0000_0002;
const GA_ROOT: UINT = 2;

const INPUT_KEYBOARD: DWORD = 1;
const KEYEVENTF_EXTENDEDKEY: DWORD = 0x0001;
const KEYEVENTF_KEYUP: DWORD = 0x0002;
const LLKHF_EXTENDED: DWORD = 0x0001;

const VK_RETURN: UINT = 0x0D;
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_ESCAPE: UINT = 0x1B;
const VK_RIGHT: UINT = 0x27;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;
const VK_LCONTROL: i32 = 0xA2;
const VK_RCONTROL: i32 = 0xA3;

const WM_QUIT: UINT = 0x0012;

// Tag placed in dwExtraInfo so our own SendInput passes straight through our LL hooks
const KAKAOLIGHT_INJECT_TAG: usize = 0x4B4C_5353; // "KLSS"

const TREE_SCOPE_CHILDREN: i32 = 0x2;
const TREE_SCOPE_DESCENDANTS: i32 = 0x4;
const UIA_INVOKE_PATTERN_ID: i32 = 10000;

// Verified against Windows 10.0.22621.0 SDK UIAutomationClient.h
const CLSID_CUI_AUTOMATION: GUID = GUID {
    data1: 0xFF48_DBA4,
    data2: 0x60EF,
    data3: 0x4201,
    data4: [0xAA, 0x87, 0x54, 0x10, 0x3E, 0xEF, 0x59, 0x4E],
};

const IID_IUI_AUTOMATION: GUID = GUID {
    data1: 0x30CB_E57D,
    data2: 0xD9D0,
    data3: 0x452A,
    data4: [0xAB, 0x13, 0x7A, 0xC5, 0xAC, 0x48, 0x25, 0xEE],
};

const IID_IUI_AUTOMATION_INVOKE_PATTERN: GUID = GUID {
    data1: 0xFB37_7FBE,
    data2: 0x8EA6,
    data3: 0x46D5,
    data4: [0x9C, 0x73, 0x64, 0x99, 0x64, 0x2D, 0x30, 0x59],
};

#[repr(C)]
struct KBDLLHOOKSTRUCT {
    vk_code: DWORD,
    scan_code: DWORD,
    flags: DWORD,
    time: DWORD,
    dw_extra_info: usize,
}

#[repr(C)]
struct MSLLHOOKSTRUCT {
    pt: POINT,
    mouse_data: DWORD,
    flags: DWORD,
    time: DWORD,
    dw_extra_info: usize,
}

// Windows x64 INPUT struct (exact size = 40 bytes: 4 type + 4 pad + 32 union)
#[repr(C)]
struct KEYBDINPUT_RAW {
    type_: DWORD,
    _pad0: DWORD,
    w_vk: u16,
    w_scan: u16,
    dw_flags: DWORD,
    time: DWORD,
    _pad1: DWORD,
    dw_extra_info: usize,
    _union_pad: u64,
}
const _: () = assert!(std::mem::size_of::<KEYBDINPUT_RAW>() == 40);
const _: () = assert!(std::mem::size_of::<KBDLLHOOKSTRUCT>() == 24);
const _: () = assert!(std::mem::size_of::<MSLLHOOKSTRUCT>() == 32);

#[link(name = "user32")]
extern "system" {
    fn SetWindowsHookExW(
        id_hook: i32,
        lpfn: extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
        hmod: *mut c_void,
        dw_thread_id: DWORD,
    ) -> HHOOK;
    fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;
    fn CallNextHookEx(hhk: HHOOK, n_code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn GetAsyncKeyState(v_key: i32) -> i16;
    fn SendInput(c_inputs: UINT, p_inputs: *const KEYBDINPUT_RAW, cb_size: i32) -> UINT;
    fn SetWindowLongW(hwnd: HWND, n_index: i32, dw_new_long: i32) -> i32;
    fn SetLayeredWindowAttributes(hwnd: HWND, cr_key: DWORD, b_alpha: u8, dw_flags: DWORD) -> BOOL;
    fn WindowFromPoint(pt: POINT) -> HWND;
    fn GetAncestor(hwnd: HWND, ga_flags: UINT) -> HWND;
    fn PostThreadMessageW(id_thread: DWORD, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> BOOL;
}

#[link(name = "oleaut32")]
extern "system" {
    fn SysFreeString(bstr: *mut u16);
    fn SysStringLen(bstr: *mut u16) -> UINT;
}

// ============================================================================
// Safe RAII wrappers for COM IUnknown & BSTR
// ============================================================================
struct ComPtr(*mut c_void);

impl ComPtr {
    fn new(p: *mut c_void) -> Option<Self> {
        if p.is_null() { None } else { Some(Self(p)) }
    }
    fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { com_release(self.0); }
            self.0 = ptr::null_mut();
        }
    }
}

fn bstr_take_to_string(bstr: *mut u16) -> String {
    if bstr.is_null() {
        return String::new();
    }
    unsafe {
        let len = SysStringLen(bstr) as usize;
        let slice = std::slice::from_raw_parts(bstr, len);
        let s = String::from_utf16_lossy(slice);
        SysFreeString(bstr);
        s
    }
}

// ============================================================================
// Pure-Rust COM IUIAutomation Client (Zero Crates)
// Vtable indices verified against Windows 10.0.22621.0 SDK UIAutomationClient.h
// ============================================================================
struct UiaClient {
    uia: ComPtr,
    true_cond: ComPtr,
}

impl UiaClient {
    fn create() -> Option<Self> {
        unsafe {
            let mut raw_uia: *mut c_void = ptr::null_mut();
            let hr = crate::CoCreateInstance(
                &CLSID_CUI_AUTOMATION,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IUI_AUTOMATION,
                &mut raw_uia,
            );
            if hr != 0 || raw_uia.is_null() {
                return None;
            }
            let uia = ComPtr(raw_uia);
            let create_true: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(uia.as_ptr(), 21);
            let mut raw_cond: *mut c_void = ptr::null_mut();
            if create_true(uia.as_ptr(), &mut raw_cond) != 0 || raw_cond.is_null() {
                return None;
            }
            Some(Self {
                uia,
                true_cond: ComPtr(raw_cond),
            })
        }
    }

    fn element_from_handle(&self, hwnd: HWND) -> Option<UiaElem> {
        unsafe {
            let f: extern "system" fn(*mut c_void, HWND, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(self.uia.as_ptr(), 6);
            let mut out: *mut c_void = ptr::null_mut();
            if f(self.uia.as_ptr(), hwnd, &mut out) == 0 {
                ComPtr::new(out).map(UiaElem)
            } else {
                None
            }
        }
    }

    fn get_focused_element(&self) -> Option<UiaElem> {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(self.uia.as_ptr(), 8);
            let mut out: *mut c_void = ptr::null_mut();
            if f(self.uia.as_ptr(), &mut out) == 0 {
                ComPtr::new(out).map(UiaElem)
            } else {
                None
            }
        }
    }

    fn find_all(&self, elem: &UiaElem, scope: i32) -> Vec<UiaElem> {
        let mut out = Vec::new();
        unsafe {
            let find_all: extern "system" fn(*mut c_void, i32, *mut c_void, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(elem.0.as_ptr(), 6);
            let mut arr_raw: *mut c_void = ptr::null_mut();
            if find_all(elem.0.as_ptr(), scope, self.true_cond.as_ptr(), &mut arr_raw) != 0 || arr_raw.is_null() {
                return out;
            }
            let arr = ComPtr(arr_raw);
            let get_len: extern "system" fn(*mut c_void, *mut i32) -> HRESULT =
                com_vtable_fn(arr.as_ptr(), 3);
            let get_el: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(arr.as_ptr(), 4);
            let mut len: i32 = 0;
            if get_len(arr.as_ptr(), &mut len) == 0 && len > 0 {
                let cap = (len as usize).min(512);
                out.reserve(cap);
                for i in 0..cap as i32 {
                    let mut child: *mut c_void = ptr::null_mut();
                    if get_el(arr.as_ptr(), i, &mut child) == 0 {
                        if let Some(cp) = ComPtr::new(child) {
                            out.push(UiaElem(cp));
                        }
                    }
                }
            }
        }
        out
    }
}

struct UiaElem(ComPtr);

impl UiaElem {
    fn process_id(&self) -> i32 {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut i32) -> HRESULT = com_vtable_fn(self.0.as_ptr(), 20);
            let mut v = 0i32;
            if f(self.0.as_ptr(), &mut v) == 0 { v } else { 0 }
        }
    }

    fn name(&self) -> String {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT = com_vtable_fn(self.0.as_ptr(), 23);
            let mut bstr: *mut u16 = ptr::null_mut();
            if f(self.0.as_ptr(), &mut bstr) == 0 {
                bstr_take_to_string(bstr)
            } else {
                String::new()
            }
        }
    }

    fn is_enabled(&self) -> bool {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT = com_vtable_fn(self.0.as_ptr(), 28);
            let mut v: BOOL = 0;
            f(self.0.as_ptr(), &mut v) == 0 && v != 0
        }
    }

    fn class_name(&self) -> String {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT = com_vtable_fn(self.0.as_ptr(), 30);
            let mut bstr: *mut u16 = ptr::null_mut();
            if f(self.0.as_ptr(), &mut bstr) == 0 {
                bstr_take_to_string(bstr)
            } else {
                String::new()
            }
        }
    }

    fn bounding_rect(&self) -> Option<RECT> {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut RECT) -> HRESULT = com_vtable_fn(self.0.as_ptr(), 43);
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if f(self.0.as_ptr(), &mut r) == 0 { Some(r) } else { None }
        }
    }

    fn invoke(&self) -> bool {
        unsafe {
            let get_pat: extern "system" fn(*mut c_void, i32, *const GUID, *mut *mut c_void) -> HRESULT =
                com_vtable_fn(self.0.as_ptr(), 14);
            let mut pat_raw: *mut c_void = ptr::null_mut();
            if get_pat(
                self.0.as_ptr(),
                UIA_INVOKE_PATTERN_ID,
                &IID_IUI_AUTOMATION_INVOKE_PATTERN,
                &mut pat_raw,
            ) != 0
                || pat_raw.is_null()
            {
                return false;
            }
            let pat = ComPtr(pat_raw);
            let inv: extern "system" fn(*mut c_void) -> HRESULT = com_vtable_fn(pat.as_ptr(), 3);
            inv(pat.as_ptr()) == 0
        }
    }
}

// ============================================================================
// Shared State & Hook Coordination
// ============================================================================
#[derive(Clone, Copy)]
struct CachedFooter {
    win_rect: RECT,
    send_btn_rect: RECT,
    footer_found: bool,
    has_send_btn: bool,
    has_send_opt: bool,
}

#[derive(Clone, Copy)]
struct BufferedKey {
    vk: u16,
    scan: u16,
    extended: bool,
    key_up: bool,
    enter_trigger: Option<SendTrigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendTrigger {
    Enter { extended: bool },
    CtrlEnter { extended: bool },
    Click,
}

enum WorkerJob {
    RefreshCache(usize),
    Send { hwnd: usize, trigger: SendTrigger },
    Stop,
}

struct SilentShared {
    kakao_pid: DWORD,
    owner_hwnd: AtomicUsize,
    base_dir: PathBuf,
    armed: AtomicBool,
    in_flight: AtomicBool,
    in_flight_since_ms: AtomicU64,
    active_chat_hwnd: AtomicUsize,
    swallowed_enter: AtomicBool,
    swallowed_lbutton: AtomicBool,
    phys_lctrl_down: AtomicBool,
    phys_rctrl_down: AtomicBool,
    suppress_ctrl_down: AtomicBool,
    popup_hwnd: AtomicUsize,
    popup_ready_event: AtomicUsize,
    hook_thread_id: AtomicUsize,
    cache: Mutex<HashMap<usize, CachedFooter>>,
    buffered_keys: Mutex<VecDeque<BufferedKey>>,
    tx: Mutex<Option<mpsc::Sender<WorkerJob>>>,
}

static SILENT_SHARED_PTR: AtomicUsize = AtomicUsize::new(0);

fn silent_shared<'a>() -> Option<&'a SilentShared> {
    let p = SILENT_SHARED_PTR.load(Ordering::Acquire) as *const SilentShared;
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

fn is_send_btn_name(name: &str) -> bool {
    name == "전송" || name.eq_ignore_ascii_case("Send")
}

fn is_send_opt_btn_name(name: &str) -> bool {
    name == "전송 옵션"
        || name.eq_ignore_ascii_case("Send options")
        || name.eq_ignore_ascii_case("Send option")
}

fn is_silent_menu_item_name(name: &str) -> bool {
    if name == "조용히 보내기" || name == "알림 없이 보내기" || name == "알림 없이 전송" {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    name.contains("조용히")
        || name.contains("알림 없이")
        || lower.contains("silently")
        || lower.contains("without notification")
        || lower.contains("quiet")
}

fn cloak_popup_hwnd(hwnd: HWND) {
    unsafe {
        if hwnd.is_null() || crate::IsWindow(hwnd) == 0 {
            return;
        }
        let ex = crate::GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED | WS_EX_TRANSPARENT) as i32);
        SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
        let rgn = crate::CreateRectRgn(0, 0, 0, 0);
        if !rgn.is_null() && crate::SetWindowRgn(hwnd, rgn, 0) == 0 {
            crate::DeleteObject(rgn);
        }
        crate::SetWindowPos(
            hwnd,
            ptr::null_mut(),
            -32000,
            -32000,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn send_tagged_key(vk: u16, scan: u16, extended: bool, key_up: bool) {
    let mut flags: DWORD = 0;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    let inp = KEYBDINPUT_RAW {
        type_: INPUT_KEYBOARD,
        _pad0: 0,
        w_vk: vk,
        w_scan: scan,
        dw_flags: flags,
        time: 0,
        _pad1: 0,
        dw_extra_info: KAKAOLIGHT_INJECT_TAG,
        _union_pad: 0,
    };
    unsafe {
        SendInput(1, &inp, std::mem::size_of::<KEYBDINPUT_RAW>() as i32);
    }
}

fn send_tagged_key_tap(vk: UINT, extended: bool) {
    let scan = unsafe { crate::MapVirtualKeyW(vk, 0) } as u16;
    send_tagged_key(vk as u16, scan, extended, false);
    send_tagged_key(vk as u16, scan, extended, true);
}

fn shift_down() -> bool {
    unsafe { GetAsyncKeyState(VK_SHIFT) < 0 }
}

fn alt_or_win_down() -> bool {
    unsafe {
        GetAsyncKeyState(VK_MENU) < 0
            || GetAsyncKeyState(VK_LWIN) < 0
            || GetAsyncKeyState(VK_RWIN) < 0
    }
}

fn effective_ctrl_down(shared: &SilentShared) -> bool {
    if shared.suppress_ctrl_down.load(Ordering::Acquire) {
        shared.phys_lctrl_down.load(Ordering::Acquire)
            || shared.phys_rctrl_down.load(Ordering::Acquire)
    } else {
        unsafe { GetAsyncKeyState(VK_CONTROL) < 0 }
    }
}

/// Classifies an Enter keypress by modifier state:
/// - `Some(false)` = unmodified Enter -> Silent send
/// - `Some(true)`  = Ctrl-only + Enter -> Normal send (with notification)
/// - `None`        = Shift+Enter (newline), Alt+Enter, Ctrl+Shift+Enter, Win+Enter, etc. -> pass through
#[inline]
fn classify_enter_modifiers(shift: bool, ctrl: bool, alt_or_win: bool) -> Option<bool> {
    if alt_or_win || shift {
        None
    } else if ctrl {
        Some(true)
    } else {
        Some(false)
    }
}

#[inline]
fn classify_enter_eff(shared: &SilentShared) -> Option<bool> {
    classify_enter_modifiers(shift_down(), effective_ctrl_down(shared), alt_or_win_down())
}

fn non_shift_modifier_down() -> bool {
    unsafe {
        GetAsyncKeyState(VK_CONTROL) < 0
            || GetAsyncKeyState(VK_MENU) < 0
            || GetAsyncKeyState(VK_LWIN) < 0
            || GetAsyncKeyState(VK_RWIN) < 0
    }
}

struct CtrlSuppressGuard<'a> {
    shared: &'a SilentShared,
    released_lctrl: bool,
    released_rctrl: bool,
    ctrl_scan: u16,
}

impl<'a> CtrlSuppressGuard<'a> {
    fn acquire_and_release_ctrl(shared: &'a SilentShared) -> Self {
        shared.suppress_ctrl_down.store(true, Ordering::Release);
        let l_down = unsafe { GetAsyncKeyState(VK_LCONTROL) < 0 };
        let r_down = unsafe { GetAsyncKeyState(VK_RCONTROL) < 0 };
        let generic_down = !l_down && !r_down && unsafe { GetAsyncKeyState(VK_CONTROL) < 0 };
        // Use VK_CONTROL scan code (0x1D) because MapVirtualKeyW(VK_RCONTROL, 0) returns 0 on Korean layouts
        let ctrl_scan = unsafe { crate::MapVirtualKeyW(VK_CONTROL as UINT, 0) } as u16;
        if l_down {
            send_tagged_key(VK_LCONTROL as u16, ctrl_scan, false, true);
        }
        if r_down {
            send_tagged_key(VK_RCONTROL as u16, ctrl_scan, true, true);
        }
        if generic_down {
            send_tagged_key(VK_CONTROL as u16, ctrl_scan, false, true);
        }
        if l_down || r_down || generic_down {
            // Allow foreground Qt6 window to dequeue WM_KEYUP(VK_CONTROL) before IME commit / fallback Enter
            thread::sleep(Duration::from_millis(5));
        }
        Self {
            shared,
            released_lctrl: l_down,
            released_rctrl: r_down,
            ctrl_scan,
        }
    }
}

impl Drop for CtrlSuppressGuard<'_> {
    fn drop(&mut self) {
        self.shared.suppress_ctrl_down.store(false, Ordering::Release);
        if self.released_lctrl && self.shared.phys_lctrl_down.load(Ordering::Acquire) {
            send_tagged_key(VK_LCONTROL as u16, self.ctrl_scan, false, false);
            // RIT FIFO self-healing check: if physical KEYUP raced right before SendInput,
            // release immediately so Left Ctrl can NEVER remain stuck down.
            if !self.shared.phys_lctrl_down.load(Ordering::Acquire) {
                send_tagged_key(VK_LCONTROL as u16, self.ctrl_scan, false, true);
            }
        }
        if self.released_rctrl && self.shared.phys_rctrl_down.load(Ordering::Acquire) {
            send_tagged_key(VK_RCONTROL as u16, self.ctrl_scan, true, false);
            if !self.shared.phys_rctrl_down.load(Ordering::Acquire) {
                send_tagged_key(VK_RCONTROL as u16, self.ctrl_scan, true, true);
            }
        }
    }
}

struct BlockingPopupProbe {
    kakao_pid: DWORD,
    found_blocking: bool,
    found_popup_hwnd: HWND,
}

extern "system" fn enum_blocking_popup_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let probe = &mut *(lparam as *mut BlockingPopupProbe);
        if crate::IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid: DWORD = 0;
        crate::GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != probe.kakao_pid {
            return 1;
        }
        let mut cls_buf = [0u16; 96];
        let clen = crate::GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 96);
        if clen <= 0 {
            return 1;
        }
        let cls = from_wide_nul(&cls_buf[..clen as usize]);

        // Visible IME candidate list (e.g., Hanja / Japanese / Chinese candidate popup)
        if cls == "MSCTFIME UI" || cls.contains("Cand") {
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if crate::GetWindowRect(hwnd, &mut r) != 0 && (r.right - r.left) > 12 && (r.bottom - r.top) > 12 {
                probe.found_blocking = true;
                return 0;
            }
            return 1;
        }

        // Visible KakaoTalk Qt6 Popup (context menu, @mention/command popup, etc.)
        if cls.contains("Popup") {
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if crate::GetWindowRect(hwnd, &mut r) != 0 && (r.right - r.left) > 20 && (r.bottom - r.top) > 20 {
                probe.found_blocking = true;
                probe.found_popup_hwnd = hwnd;
                return 0;
            }
        }
        1
    }
}

fn has_blocking_popup_visible(kakao_pid: DWORD) -> bool {
    let mut probe = BlockingPopupProbe {
        kakao_pid,
        found_blocking: false,
        found_popup_hwnd: ptr::null_mut(),
    };
    unsafe {
        crate::EnumWindows(enum_blocking_popup_cb, &mut probe as *mut BlockingPopupProbe as LPARAM);
    }
    probe.found_blocking
}

fn find_visible_qt_popup(kakao_pid: DWORD) -> HWND {
    let mut probe = BlockingPopupProbe {
        kakao_pid,
        found_blocking: false,
        found_popup_hwnd: ptr::null_mut(),
    };
    unsafe {
        crate::EnumWindows(enum_blocking_popup_cb, &mut probe as *mut BlockingPopupProbe as LPARAM);
    }
    probe.found_popup_hwnd
}

fn send_job(shared: &SilentShared, job: WorkerJob) {
    if let Ok(guard) = shared.tx.try_lock() {
        if let Some(ref tx) = *guard {
            let _ = tx.send(job);
        }
    }
}

// ============================================================================
// Hook Thread Callbacks (Strict <0.1ms budget, ZERO COM/UIA calls!)
// ============================================================================
extern "system" fn silent_win_event_cb(
    _hook: HWINEVENTHOOK,
    event: DWORD,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _tid: DWORD,
    _time: DWORD,
) {
    if id_object != 0 || hwnd.is_null() {
        return;
    }
    let shared = match silent_shared() {
        Some(s) => s,
        None => return,
    };

    if event == EVENT_OBJECT_CREATE || event == EVENT_OBJECT_SHOW {
        if shared.armed.load(Ordering::Acquire) {
            let mut cls_buf = [0u16; 96];
            let clen = unsafe { crate::GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 96) };
            if clen > 0 {
                let cls = from_wide_nul(&cls_buf[..clen as usize]);
                if cls.contains("Popup") {
                    if event == EVENT_OBJECT_CREATE {
                        if shared
                            .popup_hwnd
                            .compare_exchange(0, hwnd as usize, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                        {
                            cloak_popup_hwnd(hwnd);
                        }
                    } else if event == EVENT_OBJECT_SHOW {
                        let cur = shared.popup_hwnd.load(Ordering::Acquire);
                        if cur == 0 || cur == hwnd as usize {
                            shared.popup_hwnd.store(hwnd as usize, Ordering::Release);
                            cloak_popup_hwnd(hwnd);
                            let ev = shared.popup_ready_event.load(Ordering::Acquire) as HANDLE;
                            if !ev.is_null() {
                                unsafe { crate::SetEvent(ev); }
                            }
                        }
                    }
                    return;
                }
            }
        }
    }

    if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_SYSTEM_MOVESIZEEND || event == EVENT_OBJECT_SHOW {
        let owner = shared.owner_hwnd.load(Ordering::Acquire) as HWND;
        if is_kakao_chat_window(hwnd, owner) {
            send_job(shared, WorkerJob::RefreshCache(hwnd as usize));
        }
    }
}

extern "system" fn low_level_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION && lparam != 0 {
        if let Some(shared) = silent_shared() {
            let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            if kb.dw_extra_info == KAKAOLIGHT_INJECT_TAG {
                return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
            }
            let msg = wparam as UINT;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let vk = kb.vk_code;
            let extended = (kb.flags & LLKHF_EXTENDED) != 0;

            // Always track true physical Ctrl state (tagged synthetic SendInput already bypassed above)
            if is_down || is_up {
                if vk == VK_LCONTROL as UINT {
                    shared.phys_lctrl_down.store(is_down, Ordering::Release);
                    if is_down && shared.suppress_ctrl_down.load(Ordering::Acquire) {
                        return 1;
                    }
                } else if vk == VK_RCONTROL as UINT {
                    shared.phys_rctrl_down.store(is_down, Ordering::Release);
                    if is_down && shared.suppress_ctrl_down.load(Ordering::Acquire) {
                        return 1;
                    }
                } else if vk == VK_CONTROL as UINT
                    && is_down
                    && shared.suppress_ctrl_down.load(Ordering::Acquire)
                {
                    return 1;
                }
            }

            // Watchdog for in_flight (~20-35ms normally; force-release after 400ms so input can NEVER stall)
            let mut in_flight = shared.in_flight.load(Ordering::Acquire);
            if in_flight {
                let since = shared.in_flight_since_ms.load(Ordering::Acquire);
                let now = unsafe { crate::GetTickCount64() };
                if now.saturating_sub(since) > 400 {
                    shared.in_flight.store(false, Ordering::Release);
                    shared.suppress_ctrl_down.store(false, Ordering::Release);
                    in_flight = false;
                }
            }

            if in_flight {
                if vk == VK_RETURN {
                    // Consume key-up of the Enter/Ctrl+Enter that initiated this send
                    if is_up && shared.swallowed_enter.swap(false, Ordering::AcqRel) {
                        return 1;
                    }
                    // Swallow OS auto-repeat while that Enter key is still physically held
                    if is_down && shared.swallowed_enter.load(Ordering::Acquire) {
                        return 1;
                    }
                    // Rapid-fire follow-up Enter (silent) or Ctrl+Enter (normal) queued with exact mode
                    if is_down {
                        if let Some(ctrl_enter) = classify_enter_eff(shared) {
                            let active = shared.active_chat_hwnd.load(Ordering::Acquire) as HWND;
                            let fg = unsafe { crate::GetForegroundWindow() };
                            if !active.is_null() && fg == active {
                                if let Ok(mut q) = shared.buffered_keys.try_lock() {
                                    if q.len() < 64 {
                                        if ctrl_enter && !shared.suppress_ctrl_down.load(Ordering::Acquire) {
                                            shared.phys_lctrl_down.store(
                                                unsafe { GetAsyncKeyState(VK_LCONTROL) < 0 },
                                                Ordering::Release,
                                            );
                                            shared.phys_rctrl_down.store(
                                                unsafe { GetAsyncKeyState(VK_RCONTROL) < 0 },
                                                Ordering::Release,
                                            );
                                        }
                                        shared.swallowed_enter.store(true, Ordering::Release);
                                        let trigger = if ctrl_enter {
                                            SendTrigger::CtrlEnter { extended }
                                        } else {
                                            SendTrigger::Enter { extended }
                                        };
                                        q.push_back(BufferedKey {
                                            vk: vk as u16,
                                            scan: kb.scan_code as u16,
                                            extended,
                                            key_up: false,
                                            enter_trigger: Some(trigger),
                                        });
                                        return 1;
                                    }
                                }
                            }
                        }
                    }
                }
                // Buffer rapid-fire typing keys (never buffer modifiers, ESC, or active Ctrl/Alt/Win combos)
                if (is_down || is_up)
                    && !is_modifier_vk(vk)
                    && vk != VK_ESCAPE
                    && !non_shift_modifier_down()
                {
                    let active = shared.active_chat_hwnd.load(Ordering::Acquire) as HWND;
                    let fg = unsafe { crate::GetForegroundWindow() };
                    if !active.is_null() && fg == active {
                        if let Ok(mut q) = shared.buffered_keys.try_lock() {
                            if q.len() < 64 {
                                q.push_back(BufferedKey {
                                    vk: vk as u16,
                                    scan: kb.scan_code as u16,
                                    extended,
                                    key_up: is_up,
                                    enter_trigger: None,
                                });
                                return 1;
                            }
                        }
                    }
                }
                return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
            }

            if vk == VK_RETURN {
                if is_up {
                    if shared.swallowed_enter.swap(false, Ordering::AcqRel) {
                        return 1;
                    }
                } else if is_down {
                    if let Some(ctrl_enter) = classify_enter_eff(shared) {
                        let plain_enter = !ctrl_enter;
                        let fg = unsafe { crate::GetForegroundWindow() };
                        if !fg.is_null() {
                            let mut fpid: DWORD = 0;
                            unsafe { crate::GetWindowThreadProcessId(fg, &mut fpid); }
                            if fpid == shared.kakao_pid {
                                let owner = shared.owner_hwnd.load(Ordering::Acquire) as HWND;
                                if is_kakao_chat_window(fg, owner) {
                                    // For plain Enter, fast-skip rooms positively verified to have a footer
                                    // with NO '전송 옵션' (e.g. 나와의 채팅). For Ctrl+Enter, ALWAYS intercept
                                    // so Ctrl+Enter consistently performs normal send in every chat room.
                                    let known_no_opt = if plain_enter {
                                        shared
                                            .cache
                                            .try_lock()
                                            .ok()
                                            .and_then(|m| {
                                                m.get(&(fg as usize))
                                                    .map(|c| c.footer_found && c.has_send_btn && !c.has_send_opt)
                                            })
                                            .unwrap_or(false)
                                    } else {
                                        false
                                    };
                                    if !known_no_opt && !has_blocking_popup_visible(shared.kakao_pid) {
                                        if ctrl_enter {
                                            // Sync physical Ctrl state with OS ground truth (heals any missed UAC key-up)
                                            shared.phys_lctrl_down.store(
                                                unsafe { GetAsyncKeyState(VK_LCONTROL) < 0 },
                                                Ordering::Release,
                                            );
                                            shared.phys_rctrl_down.store(
                                                unsafe { GetAsyncKeyState(VK_RCONTROL) < 0 },
                                                Ordering::Release,
                                            );
                                        }
                                        let now = unsafe { crate::GetTickCount64() };
                                        shared.swallowed_enter.store(true, Ordering::Release);
                                        shared.active_chat_hwnd.store(fg as usize, Ordering::Release);
                                        shared.in_flight_since_ms.store(now, Ordering::Release);
                                        shared.in_flight.store(true, Ordering::Release);
                                        let trigger = if ctrl_enter {
                                            SendTrigger::CtrlEnter { extended }
                                        } else {
                                            SendTrigger::Enter { extended }
                                        };
                                        send_job(
                                            shared,
                                            WorkerJob::Send {
                                                hwnd: fg as usize,
                                                trigger,
                                            },
                                        );
                                        return 1;
                                    }
                                }
                            }
                        }
                    }
                    // Clear any stale swallowed_enter when passing a non-swallowed Enter down
                    shared.swallowed_enter.store(false, Ordering::Release);
                }
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
}

extern "system" fn low_level_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION && lparam != 0 {
        if let Some(shared) = silent_shared() {
            let ms = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            if ms.dw_extra_info == KAKAOLIGHT_INJECT_TAG {
                return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
            }
            let msg = wparam as UINT;
            if msg == WM_LBUTTONUP {
                if shared.swallowed_lbutton.swap(false, Ordering::AcqRel) {
                    return 1;
                }
            } else if msg == WM_LBUTTONDOWN {
                // Explicit 1-time normal send escape hatch: Shift + Click on Send button!
                if unsafe { GetAsyncKeyState(VK_SHIFT) } < 0 {
                    return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
                }
                let pt = &ms.pt;
                let under = unsafe { WindowFromPoint(POINT { x: pt.x, y: pt.y }) };
                if !under.is_null() {
                    let root = unsafe { GetAncestor(under, GA_ROOT) };
                    if !root.is_null() {
                        let mut rpid: DWORD = 0;
                        unsafe { crate::GetWindowThreadProcessId(root, &mut rpid); }
                        if rpid == shared.kakao_pid {
                            let owner = shared.owner_hwnd.load(Ordering::Acquire) as HWND;
                            if is_kakao_chat_window(root, owner) {
                                let hit = if let Ok(m) = shared.cache.try_lock() {
                                    if let Some(entry) = m.get(&(root as usize)) {
                                        if entry.has_send_btn && entry.has_send_opt {
                                            let mut cur_win = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                                            if unsafe { crate::GetWindowRect(root, &mut cur_win) } != 0 {
                                                // Bottom-right anchored offset tracks drag/resize pixel-accurately!
                                                let dx = cur_win.right - entry.win_rect.right;
                                                let dy = cur_win.bottom - entry.win_rect.bottom;
                                                let l = entry.send_btn_rect.left + dx;
                                                let t = entry.send_btn_rect.top + dy;
                                                let r = entry.send_btn_rect.right + dx;
                                                let b = entry.send_btn_rect.bottom + dy;
                                                pt.x >= l && pt.x <= r && pt.y >= t && pt.y <= b
                                            } else {
                                                false
                                            }
                                        } else {
                                            false
                                        }
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };

                                if hit {
                                    shared.swallowed_lbutton.store(true, Ordering::Release);
                                    if !shared.in_flight.load(Ordering::Acquire) {
                                        let now = unsafe { crate::GetTickCount64() };
                                        shared.active_chat_hwnd.store(root as usize, Ordering::Release);
                                        shared.in_flight_since_ms.store(now, Ordering::Release);
                                        shared.in_flight.store(true, Ordering::Release);
                                        send_job(
                                            shared,
                                            WorkerJob::Send {
                                                hwnd: root as usize,
                                                trigger: SendTrigger::Click,
                                            },
                                        );
                                    }
                                    return 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
}

// ============================================================================
// Worker Thread (COM MTA + IUIAutomation)
// ============================================================================
struct FooterButtons {
    footer_found: bool,
    send_btn: Option<UiaElem>,
    opt_btn: Option<UiaElem>,
}

fn find_footer_and_update_cache(uia: &UiaClient, shared: &SilentShared, hwnd: HWND) -> FooterButtons {
    let mut footer_found = false;
    let mut send_btn: Option<UiaElem> = None;
    let mut opt_btn: Option<UiaElem> = None;

    if let Some(win_el) = uia.element_from_handle(hwnd) {
        let children = uia.find_all(&win_el, TREE_SCOPE_CHILDREN);
        for ch in children {
            let cls = ch.class_name();
            if cls.starts_with("ChatViewFooter") {
                footer_found = true;
                let fchildren = uia.find_all(&ch, TREE_SCOPE_CHILDREN);
                for fc in fchildren {
                    let n = fc.name();
                    if send_btn.is_none() && is_send_btn_name(&n) {
                        send_btn = Some(fc);
                    } else if opt_btn.is_none() && is_send_opt_btn_name(&n) {
                        opt_btn = Some(fc);
                    }
                }
                break;
            }
        }
    }

    let mut win_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if footer_found && unsafe { crate::GetWindowRect(hwnd, &mut win_rect) } != 0 {
        let send_rect = send_btn
            .as_ref()
            .and_then(|b| b.bounding_rect())
            .unwrap_or(RECT { left: 0, top: 0, right: 0, bottom: 0 });
        let entry = CachedFooter {
            win_rect,
            send_btn_rect: send_rect,
            footer_found,
            has_send_btn: send_btn.is_some() && (send_rect.right > send_rect.left),
            has_send_opt: opt_btn.is_some(),
        };
        if let Ok(mut m) = shared.cache.lock() {
            if m.len() > 64 {
                m.retain(|&h, _| unsafe { crate::IsWindow(h as HWND) != 0 });
            }
            m.insert(hwnd as usize, entry);
        }
    }

    FooterButtons { footer_found, send_btn, opt_btn }
}

fn dismiss_popup_escape(pop: HWND) {
    unsafe {
        if !pop.is_null() && crate::IsWindow(pop) != 0 {
            crate::PostMessageW(pop, WM_KEYDOWN, VK_ESCAPE as WPARAM, 0);
            crate::PostMessageW(pop, WM_KEYUP, VK_ESCAPE as WPARAM, 0);
        }
    }
}

fn wait_popup_closed(pop: HWND, max_ms: u64) {
    let steps = (max_ms / 5).max(1);
    for _ in 0..steps {
        if unsafe { crate::IsWindow(pop) == 0 || crate::IsWindowVisible(pop) == 0 } {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn is_focused_in_chat_input(uia: &UiaClient, kakao_pid: DWORD) -> bool {
    if let Some(foc) = uia.get_focused_element() {
        let fpid = foc.process_id() as DWORD;
        let cls = foc.class_name();
        fpid == kakao_pid && (cls.starts_with("TextObjectTextArea") || cls.starts_with("ChatInput"))
    } else {
        false
    }
}

fn execute_single_normal_send(uia: &UiaClient, shared: &SilentShared, hwnd: HWND, extended: bool) {
    if hwnd.is_null() || unsafe { crate::IsWindow(hwnd) == 0 } {
        return;
    }

    // 1. Verify keyboard focus is actually inside ChatInput TextObjectTextArea!
    if !is_focused_in_chat_input(uia, shared.kakao_pid) {
        // Focus is in search bar (Ctrl+F), rename dialog, list, etc. -> replay native Enter (with Ctrl intact)!
        send_tagged_key_tap(VK_RETURN, extended);
        return;
    }

    if unsafe { crate::GetForegroundWindow() } != hwnd {
        return;
    }

    // 2. Temporarily release Ctrl (RAII-restored if still physically held) so IME commit & fallback Enter
    //    are never misinterpreted as Ctrl+Right or Ctrl+Enter (newline).
    let _ctrl_guard = CtrlSuppressGuard::acquire_and_release_ctrl(shared);

    // 3. Commit active Korean/CJK IME preedit before checking/invoking Send
    if unsafe { crate::GetForegroundWindow() } == hwnd {
        send_tagged_key_tap(VK_RIGHT, true);
        thread::sleep(Duration::from_millis(10));
    }

    // 4. Invoke native '전송' button directly (sends WITH notification, zero popup!)
    let btns = find_footer_and_update_cache(uia, shared, hwnd);
    if let Some(ref sb) = btns.send_btn {
        if sb.is_enabled() {
            if sb.invoke() {
                return;
            }
        } else {
            // Input is empty (Send button disabled) -> do nothing (never leak newline)
            return;
        }
    }

    // Fallback if UIA couldn't locate/invoke the Send button -> send clean unmodified Enter
    log_line(
        &shared.base_dir,
        &format!(
            "NormalSend (Ctrl+Enter) fallback (footer={}, has_send={}) -> native Enter",
            btns.footer_found,
            btns.send_btn.is_some()
        ),
    );
    if unsafe { crate::GetForegroundWindow() } == hwnd {
        send_tagged_key_tap(VK_RETURN, extended);
        // Wait briefly before CtrlSuppressGuard::drop restores Ctrl so Qt6 dequeues unmodified Enter
        thread::sleep(Duration::from_millis(12));
    }
}

fn execute_single_silent_send(uia: &UiaClient, shared: &SilentShared, hwnd: HWND, trigger: SendTrigger) {
    if hwnd.is_null() || unsafe { crate::IsWindow(hwnd) == 0 } {
        return;
    }
    let trig_name = match trigger {
        SendTrigger::Enter { .. } => "Enter",
        SendTrigger::CtrlEnter { .. } => "CtrlEnter",
        SendTrigger::Click => "Click",
    };

    // 1. For Enter, verify keyboard focus is actually inside ChatInput TextObjectTextArea!
    if let SendTrigger::Enter { extended } = trigger {
        if !is_focused_in_chat_input(uia, shared.kakao_pid) {
            // Focus is in search bar (Ctrl+F), rename dialog, list, etc. -> replay native Enter!
            send_tagged_key_tap(VK_RETURN, extended);
            return;
        }
    }

    // 2. Commit active Korean/CJK IME preedit before checking/invoking Send Options
    if unsafe { crate::GetForegroundWindow() } == hwnd {
        send_tagged_key_tap(VK_RIGHT, true);
        thread::sleep(Duration::from_millis(10));
    }

    // 3. Locate footer buttons & refresh cache
    let btns = find_footer_and_update_cache(uia, shared, hwnd);
    let opt = match btns.opt_btn {
        Some(o) => o,
        None => {
            // Room does not support '전송 옵션' (e.g., 나와의 채팅) -> fallback to normal send
            match trigger {
                SendTrigger::Enter { extended } | SendTrigger::CtrlEnter { extended } => {
                    send_tagged_key_tap(VK_RETURN, extended);
                }
                SendTrigger::Click => {
                    if let Some(ref sb) = btns.send_btn {
                        if sb.is_enabled() {
                            let _ = sb.invoke();
                        }
                    }
                }
            }
            return;
        }
    };

    if !opt.is_enabled() {
        // Input empty (or only normal Send is enabled for a special attachment)
        if let Some(ref sb) = btns.send_btn {
            if sb.is_enabled() {
                let _ = sb.invoke();
            }
        }
        return;
    }

    // 4. Armed 0-pixel cloaked transaction: Invoke '전송 옵션' -> wait -> Invoke '조용히 보내기'
    let ready_ev = shared.popup_ready_event.load(Ordering::Acquire) as HANDLE;
    shared.popup_hwnd.store(0, Ordering::Release);
    if !ready_ev.is_null() {
        unsafe { crate::ResetEvent(ready_ev); }
    }
    shared.armed.store(true, Ordering::Release);

    let opt_invoked = opt.invoke();
    if opt_invoked && !ready_ev.is_null() {
        unsafe { crate::WaitForSingleObject(ready_ev, 180); }
    }
    shared.armed.store(false, Ordering::Release);

    let mut pop = shared.popup_hwnd.load(Ordering::Acquire) as HWND;
    if pop.is_null() {
        let fallback_pop = find_visible_qt_popup(shared.kakao_pid);
        if !fallback_pop.is_null() {
            cloak_popup_hwnd(fallback_pop);
            pop = fallback_pop;
        }
    }

    let mut sent_silently = false;
    let mut item_count = 0usize;
    if !pop.is_null() && unsafe { crate::IsWindow(pop) != 0 } {
        if let Some(pop_el) = uia.element_from_handle(pop) {
            let items = uia.find_all(&pop_el, TREE_SCOPE_DESCENDANTS);
            item_count = items.len();
            for it in items {
                let nm = it.name();
                if is_silent_menu_item_name(&nm) && it.is_enabled() {
                    if it.invoke() {
                        sent_silently = true;
                    }
                    break;
                }
            }
        }
        if sent_silently {
            wait_popup_closed(pop, 55);
        } else {
            dismiss_popup_escape(pop);
            wait_popup_closed(pop, 45);
        }
    }

    if !sent_silently {
        // Fallback: never drop the user's message if the popup lacked '조용히 보내기' or timed out
        log_line(
            &shared.base_dir,
            &format!(
                "SilentSend fallback (trigger={}, opt_invoked={}, pop=0x{:X}, items={}) -> normal send",
                trig_name, opt_invoked, pop as usize, item_count
            ),
        );
        if let Some(ref sb) = btns.send_btn {
            if sb.is_enabled() {
                let _ = sb.invoke();
            }
        }
    }
}

fn drain_buffered_until_next_trigger(
    q: &mut VecDeque<BufferedKey>,
) -> (Vec<BufferedKey>, Option<SendTrigger>) {
    let mut next_trigger: Option<SendTrigger> = None;
    let mut to_replay: Vec<BufferedKey> = Vec::new();
    while let Some(k) = q.pop_front() {
        if let Some(trig) = k.enter_trigger {
            next_trigger = Some(trig);
            break;
        }
        to_replay.push(k);
    }
    (to_replay, next_trigger)
}

fn handle_send_with_replay(uia: &UiaClient, shared: &SilentShared, hwnd: HWND, initial: SendTrigger) {
    let mut cur_trigger = initial;
    let mut chain_count = 0u32;

    loop {
        shared
            .in_flight_since_ms
            .store(unsafe { crate::GetTickCount64() }, Ordering::Release);
        match cur_trigger {
            SendTrigger::CtrlEnter { extended } => {
                execute_single_normal_send(uia, shared, hwnd, extended);
            }
            SendTrigger::Enter { .. } | SendTrigger::Click => {
                execute_single_silent_send(uia, shared, hwnd, cur_trigger);
            }
        }

        // Drain keys typed during the ~20-35ms send transaction up to the next Enter / Ctrl+Enter trigger
        let (to_replay, next_trigger) = if let Ok(mut q) = shared.buffered_keys.lock() {
            drain_buffered_until_next_trigger(&mut q)
        } else {
            (Vec::new(), None)
        };

        for k in &to_replay {
            send_tagged_key(k.vk, k.scan, k.extended, k.key_up);
        }

        if let Some(trig) = next_trigger {
            if chain_count < 8 && unsafe { crate::GetForegroundWindow() } == hwnd {
                chain_count += 1;
                if !to_replay.is_empty() {
                    thread::sleep(Duration::from_millis(16));
                }
                cur_trigger = trig;
                continue;
            }
        }
        break;
    }

    // Safety drain any leftover keys before releasing in_flight
    let leftovers: Vec<BufferedKey> = shared
        .buffered_keys
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default();
    shared.in_flight.store(false, Ordering::Release);
    for k in leftovers {
        if k.enter_trigger.is_none() {
            send_tagged_key(k.vk, k.scan, k.extended, k.key_up);
        }
    }
}

// ============================================================================
// Public Handle Owned by Watcher Loop
// ============================================================================
pub struct SilentSendHandle {
    shared: Arc<SilentShared>,
    hook_join: Option<thread::JoinHandle<()>>,
    worker_join: Option<thread::JoinHandle<()>>,
}

impl SilentSendHandle {
    pub fn spawn(kakao_pid: DWORD, base_dir: &Path, initial_owner: HWND) -> Option<Self> {
        let ready_ev = unsafe { crate::CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if ready_ev.is_null() {
            return None;
        }
        let hook_ready_ev = unsafe { crate::CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if hook_ready_ev.is_null() {
            unsafe { crate::CloseHandle(ready_ev); }
            return None;
        }

        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let shared = Arc::new(SilentShared {
            kakao_pid,
            owner_hwnd: AtomicUsize::new(initial_owner as usize),
            base_dir: base_dir.to_path_buf(),
            armed: AtomicBool::new(false),
            in_flight: AtomicBool::new(false),
            in_flight_since_ms: AtomicU64::new(0),
            active_chat_hwnd: AtomicUsize::new(0),
            swallowed_enter: AtomicBool::new(false),
            swallowed_lbutton: AtomicBool::new(false),
            phys_lctrl_down: AtomicBool::new(false),
            phys_rctrl_down: AtomicBool::new(false),
            suppress_ctrl_down: AtomicBool::new(false),
            popup_hwnd: AtomicUsize::new(0),
            popup_ready_event: AtomicUsize::new(ready_ev as usize),
            hook_thread_id: AtomicUsize::new(0),
            cache: Mutex::new(HashMap::new()),
            buffered_keys: Mutex::new(VecDeque::new()),
            tx: Mutex::new(Some(tx)),
        });

        SILENT_SHARED_PTR.store(Arc::as_ptr(&shared) as usize, Ordering::Release);

        // Worker thread: COM MTA + IUIAutomation
        let s_worker = Arc::clone(&shared);
        let worker_join = thread::spawn(move || {
            let hr_init = unsafe { crate::CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
            let need_uninit = hr_init == 0 || hr_init == 1;
            let uia = UiaClient::create();
            if uia.is_none() {
                log_line(&s_worker.base_dir, "SilentSend worker failed to initialize IUIAutomation");
            }

            // Pre-warm cache for any currently visible chat windows
            if let Some(ref u) = uia {
                let scan = crate::scan_kakao_windows(s_worker.kakao_pid);
                for ch in scan.visible_chats() {
                    let _ = find_footer_and_update_cache(u, &s_worker, ch);
                }
            }

            let mut tried_retry: HashSet<usize> = HashSet::new();

            while let Ok(job) = rx.recv() {
                match job {
                    WorkerJob::Stop => break,
                    WorkerJob::RefreshCache(h) => {
                        if let Some(ref u) = uia {
                            let hwnd = h as HWND;
                            if !hwnd.is_null() && unsafe { crate::IsWindow(hwnd) != 0 } {
                                let res = find_footer_and_update_cache(u, &s_worker, hwnd);
                                if res.footer_found {
                                    tried_retry.remove(&h);
                                } else if tried_retry.insert(h) {
                                    // Newly opened QML chat window may still be mounting its footer
                                    if tried_retry.len() > 64 {
                                        tried_retry.retain(|&x| unsafe { crate::IsWindow(x as HWND) != 0 });
                                    }
                                    thread::sleep(Duration::from_millis(180));
                                    if unsafe { crate::IsWindow(hwnd) != 0 } {
                                        let _ = find_footer_and_update_cache(u, &s_worker, hwnd);
                                    }
                                }
                            }
                        }
                    }
                    WorkerJob::Send { hwnd, trigger } => {
                        if let Some(ref u) = uia {
                            handle_send_with_replay(u, &s_worker, hwnd as HWND, trigger);
                        } else {
                            // UIA unavailable -> replay native Enter cleanly
                            s_worker.in_flight.store(false, Ordering::Release);
                            match trigger {
                                SendTrigger::Enter { extended } => {
                                    send_tagged_key_tap(VK_RETURN, extended);
                                }
                                SendTrigger::CtrlEnter { extended } => {
                                    let _ctrl_guard =
                                        CtrlSuppressGuard::acquire_and_release_ctrl(&s_worker);
                                    send_tagged_key_tap(VK_RETURN, extended);
                                    thread::sleep(Duration::from_millis(12));
                                }
                                SendTrigger::Click => {}
                            }
                        }
                    }
                }
            }

            drop(uia);
            if need_uninit {
                unsafe { crate::CoUninitialize(); }
            }
        });

        // Hook + Popup Cloak thread: dedicated Win32 message loop (ZERO COM/UIA!)
        let s_hook = Arc::clone(&shared);
        let hook_ready_addr = hook_ready_ev as usize;
        let hook_join = thread::spawn(move || {
            let tid = unsafe { crate::GetCurrentThreadId() };
            s_hook.hook_thread_id.store(tid as usize, Ordering::Release);

            // Force message queue creation before signaling ready
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe { crate::PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, 0); }

            let mut we_hooks: Vec<HWINEVENTHOOK> = Vec::new();
            let kb_hook: HHOOK;
            let ms_hook: HHOOK;
            unsafe {
                let h1 = crate::SetWinEventHook(
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_HIDE,
                    ptr::null_mut(),
                    silent_win_event_cb,
                    s_hook.kakao_pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if !h1.is_null() { we_hooks.push(h1); }
                let h2 = crate::SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    ptr::null_mut(),
                    silent_win_event_cb,
                    s_hook.kakao_pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if !h2.is_null() { we_hooks.push(h2); }
                let h3 = crate::SetWinEventHook(
                    EVENT_SYSTEM_MOVESIZEEND,
                    EVENT_SYSTEM_MOVESIZEEND,
                    ptr::null_mut(),
                    silent_win_event_cb,
                    s_hook.kakao_pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                if !h3.is_null() { we_hooks.push(h3); }

                let hinst = crate::GetModuleHandleW(ptr::null());
                kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, low_level_keyboard_proc, hinst, 0);
                ms_hook = SetWindowsHookExW(WH_MOUSE_LL, low_level_mouse_proc, hinst, 0);
                if kb_hook.is_null() || ms_hook.is_null() {
                    log_line(
                        &s_hook.base_dir,
                        &format!(
                            "SilentSend hook warning (kb={}, ms={}, we={})",
                            !kb_hook.is_null(),
                            !ms_hook.is_null(),
                            we_hooks.len()
                        ),
                    );
                }

                crate::SetEvent(hook_ready_addr as HANDLE);

                while crate::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    crate::TranslateMessage(&msg);
                    crate::DispatchMessageW(&msg);
                }

                if !kb_hook.is_null() { UnhookWindowsHookEx(kb_hook); }
                if !ms_hook.is_null() { UnhookWindowsHookEx(ms_hook); }
                for hk in we_hooks {
                    crate::UnhookWinEvent(hk);
                }
            }
            s_hook.hook_thread_id.store(0, Ordering::Release);
        });

        unsafe {
            crate::WaitForSingleObject(hook_ready_ev, 2000);
            crate::CloseHandle(hook_ready_ev);
        }

        log_line(
            base_dir,
            &format!("Enabled default silent send (pid={})", kakao_pid),
        );

        Some(Self {
            shared,
            hook_join: Some(hook_join),
            worker_join: Some(worker_join),
        })
    }

    pub fn set_owner_hwnd(&self, owner: HWND) {
        self.shared.owner_hwnd.store(owner as usize, Ordering::Release);
    }

    pub fn stop(mut self) {
        // 1. Stop Hook thread first so no callbacks ever fire after shutdown begins
        let tid = self.shared.hook_thread_id.load(Ordering::Acquire) as DWORD;
        if tid != 0 {
            unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0); }
        }
        if let Some(j) = self.hook_join.take() {
            let _ = j.join();
        }

        // 2. Wake & stop Worker thread
        let ev = self.shared.popup_ready_event.load(Ordering::Acquire) as HANDLE;
        if !ev.is_null() {
            unsafe { crate::SetEvent(ev); }
        }
        if let Ok(mut guard) = self.shared.tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(WorkerJob::Stop);
            }
        }
        if let Some(j) = self.worker_join.take() {
            let _ = j.join();
        }

        // 3. Clear global pointer ONLY AFTER both threads have completely exited
        SILENT_SHARED_PTR.store(0, Ordering::Release);

        let ev_close = self.shared.popup_ready_event.swap(0, Ordering::AcqRel) as HANDLE;
        if !ev_close.is_null() {
            unsafe { crate::CloseHandle(ev_close); }
        }

        log_line(&self.shared.base_dir, "Disabled default silent send");
    }
}

/// One-shot bounded UIA text reader for tiny popup/toast windows (e.g. stuck loading toast).
/// Runs on a short-lived MTA worker thread with a hard timeout so a genuinely hung target
/// window can NEVER block the watcher main thread.
pub(crate) fn probe_window_uia_texts_with_timeout(hwnd: HWND, timeout_ms: u64) -> Option<Vec<String>> {
    let hwnd_val = hwnd as usize;
    if hwnd_val == 0 {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("kl_uia_probe".to_string())
        .spawn(move || {
            let hr_init = unsafe { crate::CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
            let mut texts = Vec::new();
            if hr_init == 0 || hr_init == 1 {
                if let Some(uia) = UiaClient::create() {
                    if let Some(root) = uia.element_from_handle(hwnd_val as HWND) {
                        let root_name = root.name();
                        if !root_name.trim().is_empty() {
                            texts.push(root_name);
                        }
                        for el in uia.find_all(&root, TREE_SCOPE_DESCENDANTS).into_iter().take(24) {
                            let n = el.name();
                            if !n.trim().is_empty() {
                                texts.push(n);
                            }
                        }
                    }
                }
                unsafe { crate::CoUninitialize(); }
            }
            let _ = tx.send(texts);
        });
    rx.recv_timeout(Duration::from_millis(timeout_ms)).ok()
}

static EMO_PROMO_DISMISS_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Strict structural + DPI-normalized geometric validator for KakaoTalk's sidebar
/// Emoticon Shop promotional popup bubble (`MainWindow -> QQuickPopupItem -> FlatIconButton`).
/// Rejects dialogs, context menus, settings panels, or any multi-control popup.
pub(crate) fn is_emoticon_promo_popup(
    main_rect: RECT,
    popup_cls: &str,
    popup_name: &str,
    popup_rect: RECT,
    child_count: usize,
    btn_cls: &str,
    btn_name: &str,
    btn_rect: RECT,
    emo_btn_rect: Option<RECT>,
    scale: f64,
) -> bool {
    let sc = if scale.is_finite() && scale >= 0.5 { scale } else { 1.0 };
    if popup_cls != "QQuickPopupItem" || !popup_name.trim().is_empty() {
        return false;
    }
    if child_count != 1 || !btn_cls.starts_with("FlatIconButton") || !btn_name.trim().is_empty() {
        return false;
    }
    let pw = (popup_rect.right - popup_rect.left) as f64 / sc;
    let ph = (popup_rect.bottom - popup_rect.top) as f64 / sc;
    if !(90.0..=340.0).contains(&pw) || !(24.0..=110.0).contains(&ph) || pw < ph * 1.5 {
        return false;
    }
    let main_h = (main_rect.bottom - main_rect.top) as f64;
    if main_h < 200.0 {
        return false;
    }
    let left_off_dip = (popup_rect.left - main_rect.left) as f64 / sc;
    if !(20.0..=150.0).contains(&left_off_dip) {
        return false;
    }
    if (popup_rect.top as f64) < (main_rect.top as f64) + main_h * 0.45
        || (popup_rect.bottom as f64) > (main_rect.bottom as f64) + 16.0 * sc
    {
        return false;
    }
    let bw = (btn_rect.right - btn_rect.left) as f64 / sc;
    let bh = (btn_rect.bottom - btn_rect.top) as f64 / sc;
    if !(8.0..=40.0).contains(&bw) || !(8.0..=40.0).contains(&bh) {
        return false;
    }
    let popup_w_px = (popup_rect.right - popup_rect.left) as f64;
    if (btn_rect.left as f64) < (popup_rect.left as f64) + popup_w_px * 0.60
        || (btn_rect.right as f64) > (popup_rect.right as f64) + 6.0 * sc
        || (btn_rect.top as f64) < (popup_rect.top as f64) - 6.0 * sc
        || (btn_rect.bottom as f64) > (popup_rect.bottom as f64) + 6.0 * sc
    {
        return false;
    }
    if let Some(er) = emo_btn_rect {
        let gap_dip = ((popup_rect.left - er.right) as f64 / sc).abs();
        let v_overlap = popup_rect.top < er.bottom && popup_rect.bottom > er.top;
        if gap_dip > 28.0 || !v_overlap {
            return false;
        }
    }
    true
}

/// Non-blocking 1-shot UIA dismissal of KakaoTalk's sidebar emoticon shop promo popup.
/// Only runs when `main_hwnd` is actually visible (never steals focus while hidden in tray!)
/// and inspects ONLY direct children of `MainWindow` (~1-3 items, never touches chat lists).
pub(crate) fn dismiss_emoticon_promo_async(main_hwnd: HWND, base_dir: &Path) {
    let hwnd_val = main_hwnd as usize;
    if hwnd_val == 0 {
        return;
    }
    if EMO_PROMO_DISMISS_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return;
    }
    let base_dir_owned = base_dir.to_path_buf();
    let spawn_res = thread::Builder::new()
        .name("kl_emo_dismiss".to_string())
        .spawn(move || {
            struct FlightGuard;
            impl Drop for FlightGuard {
                fn drop(&mut self) {
                    EMO_PROMO_DISMISS_IN_FLIGHT.store(false, Ordering::Release);
                }
            }
            let _guard = FlightGuard;
            let h = hwnd_val as HWND;
            if unsafe { crate::IsWindow(h) == 0 || crate::IsWindowVisible(h) == 0 || crate::IsIconic(h) != 0 } {
                return;
            }
            let hr_init = unsafe { crate::CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
            if hr_init != 0 && hr_init != 1 {
                return;
            }
            if let Some(uia) = UiaClient::create() {
                if let Some(root) = uia.element_from_handle(h) {
                    if let Some(main_rect) = root.bounding_rect() {
                        let dpi = unsafe { crate::GetDpiForWindow(h) };
                        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
                        let direct = uia.find_all(&root, TREE_SCOPE_CHILDREN);
                        let popups: Vec<&UiaElem> = direct
                            .iter()
                            .filter(|el| el.class_name() == "QQuickPopupItem")
                            .collect();
                        if !popups.is_empty() {
                            // Optional anchor lookup: only scan StackView's direct children (~12 items)
                            let mut emo_btn_rect: Option<RECT> = None;
                            for el in &direct {
                                if el.class_name().starts_with("StackView") {
                                    for ch in uia.find_all(el, TREE_SCOPE_CHILDREN) {
                                        if ch.class_name() == "BottomIconButton" {
                                            let nm = ch.name();
                                            let lower = nm.to_ascii_lowercase();
                                            if nm.contains("이모티콘") || lower.contains("emoticon") {
                                                emo_btn_rect = ch.bounding_rect();
                                                break;
                                            }
                                        }
                                    }
                                    break;
                                }
                            }
                            for popup in popups {
                                let p_name = popup.name();
                                let p_rect = match popup.bounding_rect() {
                                    Some(r) => r,
                                    None => continue,
                                };
                                let p_children = uia.find_all(popup, TREE_SCOPE_CHILDREN);
                                if p_children.len() != 1 {
                                    continue;
                                }
                                let btn = &p_children[0];
                                let b_cls = btn.class_name();
                                let b_name = btn.name();
                                let b_rect = match btn.bounding_rect() {
                                    Some(r) => r,
                                    None => continue,
                                };
                                if is_emoticon_promo_popup(
                                    main_rect,
                                    "QQuickPopupItem",
                                    &p_name,
                                    p_rect,
                                    p_children.len(),
                                    &b_cls,
                                    &b_name,
                                    b_rect,
                                    emo_btn_rect,
                                    scale,
                                ) && btn.invoke()
                                {
                                    log_line(
                                        &base_dir_owned,
                                        &format!("Auto-dismissed emoticon shop promo popup (main=0x{:X})", hwnd_val),
                                    );
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            unsafe { crate::CoUninitialize(); }
        });
    if spawn_res.is_err() {
        EMO_PROMO_DISMISS_IN_FLIGHT.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_shared() -> SilentShared {
        SilentShared {
            kakao_pid: 0,
            owner_hwnd: AtomicUsize::new(0),
            base_dir: PathBuf::from("."),
            armed: AtomicBool::new(false),
            in_flight: AtomicBool::new(false),
            in_flight_since_ms: AtomicU64::new(0),
            active_chat_hwnd: AtomicUsize::new(0),
            swallowed_enter: AtomicBool::new(false),
            swallowed_lbutton: AtomicBool::new(false),
            phys_lctrl_down: AtomicBool::new(false),
            phys_rctrl_down: AtomicBool::new(false),
            suppress_ctrl_down: AtomicBool::new(false),
            popup_hwnd: AtomicUsize::new(0),
            popup_ready_event: AtomicUsize::new(0),
            hook_thread_id: AtomicUsize::new(0),
            cache: Mutex::new(HashMap::new()),
            buffered_keys: Mutex::new(VecDeque::new()),
            tx: Mutex::new(None),
        }
    }

    #[test]
    fn test_classify_enter_modifiers() {
        // Plain Enter -> silent send (false)
        assert_eq!(classify_enter_modifiers(false, false, false), Some(false));
        // Ctrl+Enter -> normal send (true)
        assert_eq!(classify_enter_modifiers(false, true, false), Some(true));
        // Shift+Enter -> newline pass-through (None)
        assert_eq!(classify_enter_modifiers(true, false, false), None);
        // Ctrl+Shift+Enter -> pass-through (None)
        assert_eq!(classify_enter_modifiers(true, true, false), None);
        // Alt+Enter / Win+Enter / Ctrl+Alt+Enter -> pass-through (None)
        assert_eq!(classify_enter_modifiers(false, false, true), None);
        assert_eq!(classify_enter_modifiers(false, true, true), None);
        assert_eq!(classify_enter_modifiers(true, false, true), None);
        assert_eq!(classify_enter_modifiers(true, true, true), None);
    }

    #[test]
    fn test_effective_ctrl_down_during_suppress() {
        let s = make_test_shared();
        s.suppress_ctrl_down.store(true, Ordering::Release);
        assert!(!effective_ctrl_down(&s));

        s.phys_lctrl_down.store(true, Ordering::Release);
        assert!(effective_ctrl_down(&s));

        s.phys_lctrl_down.store(false, Ordering::Release);
        s.phys_rctrl_down.store(true, Ordering::Release);
        assert!(effective_ctrl_down(&s));

        s.phys_rctrl_down.store(false, Ordering::Release);
        assert!(!effective_ctrl_down(&s));
    }

    #[test]
    fn test_drain_buffered_preserves_silent_normal_and_shift_newline() {
        let mut q = VecDeque::new();
        // Rapid typing "a" + Shift+Enter (literal, enter_trigger=None) + "b" + Ctrl+Enter (normal)
        // + "c" + Enter (silent) + trailing "d"
        q.push_back(BufferedKey { vk: b'A' as u16, scan: 0, extended: false, key_up: false, enter_trigger: None });
        q.push_back(BufferedKey { vk: VK_RETURN as u16, scan: 0, extended: false, key_up: false, enter_trigger: None });
        q.push_back(BufferedKey { vk: VK_RETURN as u16, scan: 0, extended: false, key_up: true, enter_trigger: None });
        q.push_back(BufferedKey { vk: b'B' as u16, scan: 0, extended: false, key_up: false, enter_trigger: None });
        q.push_back(BufferedKey {
            vk: VK_RETURN as u16,
            scan: 0,
            extended: false,
            key_up: false,
            enter_trigger: Some(SendTrigger::CtrlEnter { extended: false }),
        });
        q.push_back(BufferedKey { vk: b'C' as u16, scan: 0, extended: false, key_up: false, enter_trigger: None });
        q.push_back(BufferedKey {
            vk: VK_RETURN as u16,
            scan: 0,
            extended: true,
            key_up: false,
            enter_trigger: Some(SendTrigger::Enter { extended: true }),
        });
        q.push_back(BufferedKey { vk: b'D' as u16, scan: 0, extended: false, key_up: false, enter_trigger: None });

        let (seg1, trig1) = drain_buffered_until_next_trigger(&mut q);
        assert_eq!(seg1.len(), 4); // A, literal Enter down/up (Shift+Enter), B
        assert_eq!(trig1, Some(SendTrigger::CtrlEnter { extended: false }));

        let (seg2, trig2) = drain_buffered_until_next_trigger(&mut q);
        assert_eq!(seg2.len(), 1); // C
        assert_eq!(seg2[0].vk, b'C' as u16);
        assert_eq!(trig2, Some(SendTrigger::Enter { extended: true }));

        let (seg3, trig3) = drain_buffered_until_next_trigger(&mut q);
        assert_eq!(seg3.len(), 1); // D
        assert_eq!(seg3[0].vk, b'D' as u16);
        assert_eq!(trig3, None);
        assert!(q.is_empty());
    }

    #[test]
    #[ignore] // Live Win32 WH_KEYBOARD_LL + SendInput verification (run explicitly with -- --ignored)
    fn test_live_ctrl_suppress_guard_win32() {
        fn send_untagged_key(vk: u16, scan: u16, extended: bool, key_up: bool) {
            let mut flags: DWORD = 0;
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if key_up {
                flags |= KEYEVENTF_KEYUP;
            }
            let inp = KEYBDINPUT_RAW {
                type_: INPUT_KEYBOARD,
                _pad0: 0,
                w_vk: vk,
                w_scan: scan,
                dw_flags: flags,
                time: 0,
                _pad1: 0,
                dw_extra_info: 0,
                _union_pad: 0,
            };
            unsafe {
                SendInput(1, &inp, std::mem::size_of::<KEYBDINPUT_RAW>() as i32);
            }
        }

        let shared = Arc::new(make_test_shared());
        SILENT_SHARED_PTR.store(Arc::as_ptr(&shared) as usize, Ordering::Release);

        let ready_ev = unsafe { crate::CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        let ready_addr = ready_ev as usize;
        let s_hook = Arc::clone(&shared);
        let hook_join = thread::spawn(move || {
            let tid = unsafe { crate::GetCurrentThreadId() };
            s_hook.hook_thread_id.store(tid as usize, Ordering::Release);
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe {
                crate::PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, 0);
                let hinst = crate::GetModuleHandleW(ptr::null());
                let kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, low_level_keyboard_proc, hinst, 0);
                assert!(!kb_hook.is_null(), "SetWindowsHookExW failed");
                crate::SetEvent(ready_addr as HANDLE);
                while crate::GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    crate::TranslateMessage(&msg);
                    crate::DispatchMessageW(&msg);
                }
                UnhookWindowsHookEx(kb_hook);
            }
        });

        unsafe {
            crate::WaitForSingleObject(ready_ev, 2000);
            crate::CloseHandle(ready_ev);
        }

        let ctrl_scan = unsafe { crate::MapVirtualKeyW(VK_CONTROL as UINT, 0) } as u16;
        assert_ne!(ctrl_scan, 0, "VK_CONTROL scan code should be non-zero");

        // Ensure clean starting state
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "Ctrl must not be physically held during test");

        // --- Case 1: Left Ctrl held throughout + hardware key-repeat swallowed ---
        send_untagged_key(VK_LCONTROL as u16, ctrl_scan, false, false);
        thread::sleep(Duration::from_millis(15));
        assert!(unsafe { GetAsyncKeyState(VK_LCONTROL) < 0 });
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) < 0 });
        assert!(shared.phys_lctrl_down.load(Ordering::Acquire));

        {
            let _guard = CtrlSuppressGuard::acquire_and_release_ctrl(&shared);
            assert!(shared.suppress_ctrl_down.load(Ordering::Acquire));
            assert!(unsafe { GetAsyncKeyState(VK_LCONTROL) >= 0 }, "OS LCtrl must be UP inside guard");
            assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "OS Ctrl must be UP inside guard");
            assert!(effective_ctrl_down(&shared), "effective_ctrl_down must still reflect physical LCtrl");

            // Simulate hardware auto-repeat of LCtrl down while guard is active
            send_untagged_key(VK_LCONTROL as u16, ctrl_scan, false, false);
            thread::sleep(Duration::from_millis(10));
            assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "auto-repeat LCtrl down must be swallowed");
        }
        thread::sleep(Duration::from_millis(10));
        assert!(!shared.suppress_ctrl_down.load(Ordering::Acquire));
        assert!(unsafe { GetAsyncKeyState(VK_LCONTROL) < 0 }, "LCtrl must be restored while still physically held");

        send_untagged_key(VK_LCONTROL as u16, ctrl_scan, false, true);
        thread::sleep(Duration::from_millis(15));
        assert!(!shared.phys_lctrl_down.load(Ordering::Acquire));
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "LCtrl must be cleanly UP after release");

        // --- Case 2: Left Ctrl physically released MID-GUARD (must NEVER stick down!) ---
        send_untagged_key(VK_LCONTROL as u16, ctrl_scan, false, false);
        thread::sleep(Duration::from_millis(15));
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) < 0 });
        {
            let _guard = CtrlSuppressGuard::acquire_and_release_ctrl(&shared);
            assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 });
            // User releases Left Ctrl during the ~15ms send window
            send_untagged_key(VK_LCONTROL as u16, ctrl_scan, false, true);
            thread::sleep(Duration::from_millis(10));
            assert!(!shared.phys_lctrl_down.load(Ordering::Acquire));
        }
        thread::sleep(Duration::from_millis(10));
        assert!(unsafe { GetAsyncKeyState(VK_LCONTROL) >= 0 }, "LCtrl must NOT stick down after mid-guard release");
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "Ctrl must NOT stick down after mid-guard release");

        // --- Case 3: Right Ctrl (extended key on Korean layout) ---
        send_untagged_key(VK_RCONTROL as u16, ctrl_scan, true, false);
        thread::sleep(Duration::from_millis(15));
        assert!(unsafe { GetAsyncKeyState(VK_RCONTROL) < 0 });
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) < 0 });
        assert!(shared.phys_rctrl_down.load(Ordering::Acquire));
        {
            let _guard = CtrlSuppressGuard::acquire_and_release_ctrl(&shared);
            assert!(unsafe { GetAsyncKeyState(VK_RCONTROL) >= 0 }, "OS RCtrl must be UP inside guard");
            assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "OS Ctrl must be UP inside guard");
            assert!(effective_ctrl_down(&shared));
        }
        thread::sleep(Duration::from_millis(10));
        assert!(unsafe { GetAsyncKeyState(VK_RCONTROL) < 0 }, "RCtrl must be restored while still physically held");
        send_untagged_key(VK_RCONTROL as u16, ctrl_scan, true, true);
        thread::sleep(Duration::from_millis(15));
        assert!(!shared.phys_rctrl_down.load(Ordering::Acquire));
        assert!(unsafe { GetAsyncKeyState(VK_CONTROL) >= 0 }, "RCtrl must be cleanly UP after release");

        // Teardown hook thread cleanly
        let tid = shared.hook_thread_id.load(Ordering::Acquire) as DWORD;
        unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0); }
        let _ = hook_join.join();
        SILENT_SHARED_PTR.store(0, Ordering::Release);
    }

    #[test]
    fn test_is_emoticon_promo_popup_matches_real_capture_and_rejects_legit_popups() {
        // Real 175% DPI capture from Qt6 KakaoTalkUI 26.11.0
        let mr = RECT { left: 2892, top: 758, right: 3641, bottom: 2020 };
        let er = RECT { left: 2924, top: 1615, right: 2980, bottom: 1671 };
        let pr = RECT { left: 2980, top: 1603, right: 3253, bottom: 1680 };
        let br = RECT { left: 3216, top: 1610, right: 3248, bottom: 1642 };

        assert!(is_emoticon_promo_popup(
            mr,
            "QQuickPopupItem",
            "",
            pr,
            1,
            "FlatIconButton_QMLTYPE_34",
            "",
            br,
            Some(er),
            1.75,
        ));
        // Also matches without emo_btn_rect fallback
        assert!(is_emoticon_promo_popup(
            mr,
            "QQuickPopupItem",
            "",
            pr,
            1,
            "FlatIconButton_QMLTYPE_67",
            "",
            br,
            None,
            1.75,
        ));

        // Reject multi-child popups (dialogs, menus, settings)
        assert!(!is_emoticon_promo_popup(mr, "QQuickPopupItem", "", pr, 2, "FlatIconButton_QMLTYPE_34", "", br, Some(er), 1.75));
        // Reject named button or non-FlatIconButton
        assert!(!is_emoticon_promo_popup(mr, "QQuickPopupItem", "", pr, 1, "FlatIconButton_QMLTYPE_34", "확인", br, Some(er), 1.75));
        assert!(!is_emoticon_promo_popup(mr, "QQuickPopupItem", "", pr, 1, "AbstractButton_QMLTYPE_27", "", br, Some(er), 1.75));
        // Reject popup in upper half of window (e.g. chat list menu / folder menu)
        let upper_pr = RECT { left: 2980, top: 860, right: 3253, bottom: 937 };
        let upper_br = RECT { left: 3216, top: 867, right: 3248, bottom: 899 };
        assert!(!is_emoticon_promo_popup(mr, "QQuickPopupItem", "", upper_pr, 1, "FlatIconButton_QMLTYPE_34", "", upper_br, Some(er), 1.75));
        // Reject popup far from emoticon button anchor
        let shifted_er = RECT { left: 2924, top: 1850, right: 2980, bottom: 1906 };
        assert!(!is_emoticon_promo_popup(mr, "QQuickPopupItem", "", pr, 1, "FlatIconButton_QMLTYPE_34", "", br, Some(shifted_er), 1.75));
    }
}
