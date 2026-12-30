#![windows_subsystem = "windows"]

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod game_guard;
mod heic_drop;
mod silent_send;
mod sync_guard;

type HANDLE = *mut c_void;
type HWND = *mut c_void;
type HKEY = *mut c_void;
type HINSTANCE = *mut c_void;
type HDC = *mut c_void;
type HBRUSH = *mut c_void;
type HRGN = *mut c_void;
type HWINEVENTHOOK = *mut c_void;
type DWORD = u32;
type UINT = u32;
type BOOL = i32;
type LONG = i32;
type HRESULT = i32;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

const VERSION_STR: &str = "3.0.0";

const CREATE_NO_WINDOW: DWORD = 0x0800_0000;
const ATTACH_PARENT_PROCESS: DWORD = 0xFFFF_FFFF;

const PROCESS_QUERY_INFORMATION: DWORD = 0x0400;
const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
const PROCESS_SET_INFORMATION: DWORD = 0x0200;
const PROCESS_SET_QUOTA: DWORD = 0x0100;
const PROCESS_TERMINATE: DWORD = 0x0001;
const SYNCHRONIZE: DWORD = 0x0010_0000;
const WAIT_OBJECT_0: DWORD = 0x0000_0000;
const QS_ALLINPUT: DWORD = 0x04FF;
const PM_REMOVE: UINT = 0x0001;
const TH32CS_SNAPPROCESS: DWORD = 0x0000_0002;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const SW_SHOW: i32 = 5;
const SW_SHOWMINNOACTIVE: i32 = 7;
const SW_SHOWNA: i32 = 8;
const SW_RESTORE: i32 = 9;
const SW_FORCEMINIMIZE: i32 = 11;

const PROCESS_POWER_THROTTLING: i32 = 4;
const PROCESS_POWER_THROTTLING_CURRENT_VERSION: DWORD = 1;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: DWORD = 0x1;

const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002usize as HKEY;
const KEY_READ: DWORD = 0x20019;
const KEY_WRITE: DWORD = 0x20006;
const KEY_NOTIFY: DWORD = 0x0010;
const REG_SZ: DWORD = 1;
const REG_DWORD: DWORD = 4;
const REG_NOTIFY_CHANGE_NAME: DWORD = 0x0000_0001;
const REG_NOTIFY_CHANGE_LAST_SET: DWORD = 0x0000_0004;
const ERROR_ALREADY_EXISTS: DWORD = 183;

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
const DWMWA_NCRENDERING_POLICY: DWORD = 2;
const DWMNCRP_USEWINDOWSTYLE: i32 = 0;
const DWMNCRP_DISABLED: i32 = 1;
const DWMWA_TRANSITIONS_FORCEDISABLED: DWORD = 3;
const DWMWA_EXTENDED_FRAME_BOUNDS: DWORD = 9;
const DWMWA_CLOAKED: DWORD = 14;
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWORD = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: DWORD = 33;
const DWMWA_BORDER_COLOR: DWORD = 34;
const DWMWA_BORDER_MARGINS: DWORD = 40;
const DWMWCP_DEFAULT: i32 = 0;
const DWMWCP_DONOTROUND: i32 = 1;
const DWMWA_COLOR_NONE: DWORD = 0xFFFF_FFFE;
const DWMWA_COLOR_DEFAULT: DWORD = 0xFFFF_FFFF;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;

const WS_POPUP: DWORD = 0x8000_0000;
const WS_CHILD: DWORD = 0x4000_0000;
const WS_CLIPSIBLINGS: DWORD = 0x0400_0000;
const WS_CAPTION: DWORD = 0x00C0_0000;
const WS_SYSMENU: DWORD = 0x0008_0000;
const WS_THICKFRAME: DWORD = 0x0004_0000;
const WS_BORDER: DWORD = 0x0080_0000;
const DWM_FRAME_WINDOW_STYLES: DWORD = WS_CAPTION | WS_THICKFRAME;
const WS_EX_TOPMOST: DWORD = 0x0000_0008;
const WS_EX_TRANSPARENT: DWORD = 0x0000_0020;
const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
const WS_EX_APPWINDOW: DWORD = 0x0004_0000;
const WS_EX_LAYERED: DWORD = 0x0008_0000;
const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;
const LWA_ALPHA: DWORD = 0x0000_0002;
const STASHED_CHAT_EX_MASK: DWORD = WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;

const HWND_TOP: HWND = 0 as HWND;
const HWND_TOPMOST: HWND = (-1isize) as HWND;
const HWND_NOTOPMOST: HWND = (-2isize) as HWND;
const HWND_MESSAGE: HWND = (-3isize) as HWND;

const SWP_NOSIZE: UINT = 0x0001;
const SWP_NOMOVE: UINT = 0x0002;
const SWP_NOZORDER: UINT = 0x0004;
const SWP_NOACTIVATE: UINT = 0x0010;
const SWP_FRAMECHANGED: UINT = 0x0020;
const SWP_SHOWWINDOW: UINT = 0x0040;
const SWP_NOOWNERZORDER: UINT = 0x0200;
const WPF_SETMINPOSITION: UINT = 0x0001;
const WPF_RESTORETOMAXIMIZED: UINT = 0x0002;

const WDA_EXCLUDEFROMCAPTURE: DWORD = 0x0000_0011;

const WM_NULL: UINT = 0x0000;
const WM_PAINT: UINT = 0x000F;
const WM_CLOSE: UINT = 0x0010;
const WM_ERASEBKGND: UINT = 0x0014;
const WM_SETTINGCHANGE: UINT = 0x001A;
const WM_CANCELMODE: UINT = 0x001F;
const WM_SETCURSOR: UINT = 0x0020;
const WM_MOUSEACTIVATE: UINT = 0x0021;
const WM_NCLBUTTONDOWN: UINT = 0x00A1;
const WM_KEYDOWN: UINT = 0x0100;
const WM_KEYUP: UINT = 0x0101;
const WM_CHAR: UINT = 0x0102;
const WM_SYSKEYDOWN: UINT = 0x0104;
const WM_SYSKEYUP: UINT = 0x0105;
const WM_SYSCHAR: UINT = 0x0106;
const WM_SYSCOMMAND: UINT = 0x0112;
const WM_TIMER: UINT = 0x0113;
const TIMER_ID_CROP_REFRESH: usize = 1;
const TIMER_ID_FLASH_FOLLOWUP: usize = 2;
const RDW_INVALIDATE: UINT = 0x0001;
const RDW_ALLCHILDREN: UINT = 0x0080;
const RDW_FRAME: UINT = 0x0400;
const SC_KEYMENU: WPARAM = 0xF100;
const WM_MOUSEMOVE: UINT = 0x0200;
const WM_LBUTTONDOWN: UINT = 0x0201;
const WM_LBUTTONUP: UINT = 0x0202;
const WM_LBUTTONDBLCLK: UINT = 0x0203;
const WM_RBUTTONDOWN: UINT = 0x0204;
const WM_RBUTTONUP: UINT = 0x0205;
const WM_MOUSEWHEEL: UINT = 0x020A;
const WM_MOUSEHWHEEL: UINT = 0x020E;
const WM_CAPTURECHANGED: UINT = 0x0215;
const WM_POWERBROADCAST: UINT = 0x0218;
const PBT_APMSUSPEND: WPARAM = 0x0004;
const PBT_APMRESUMESUSPEND: WPARAM = 0x0007;
const PBT_APMRESUMEAUTOMATIC: WPARAM = 0x0012;
const WM_WTSSESSION_CHANGE: UINT = 0x02B1;
const WTS_SESSION_UNLOCK: WPARAM = 0x0008;
const NOTIFY_FOR_THIS_SESSION: DWORD = 0;
const WM_DPICHANGED: UINT = 0x02E0;
const VK_ESCAPE: i32 = 0x1B;
const WM_HOTKEY: UINT = 0x0312;
const WM_APP_SYNC: UINT = 0x8001;
const WM_APP_QUIT: UINT = 0x8002;
const WM_APP_TRAY: UINT = 0x8003;
const WM_APP_SHOW_FORCE: UINT = 0x8004;
const QT_NOTIFYICON_MSG: UINT = 0x8065; // Qt 6 QWindowsSystemTrayIcon MYWM_NOTIFYICON (WM_APP + 101)
const HSHELL_FLASH: DWORD = 0x8006;
const FLASHW_STOP: DWORD = 0x0000_0000;
const MOD_ALT: UINT = 0x0001;
const MOD_CONTROL: UINT = 0x0002;
const MOD_SHIFT: UINT = 0x0004;
const MOD_WIN: UINT = 0x0008;
const MOD_NOREPEAT: UINT = 0x4000;
const HOTKEY_ID_TOGGLE: i32 = 1;
const ASFW_ANY: DWORD = 0xFFFF_FFFF;
const MA_ACTIVATE: LRESULT = 1;
const MA_NOACTIVATE: LRESULT = 3;

const NIM_ADD: DWORD = 0x0000_0000;
const NIM_MODIFY: DWORD = 0x0000_0001;
const NIM_DELETE: DWORD = 0x0000_0002;
const NIF_MESSAGE: UINT = 0x0000_0001;
const NIF_ICON: UINT = 0x0000_0002;
const NIF_TIP: UINT = 0x0000_0004;
const NIF_STATE: UINT = 0x0000_0008;
const NIS_HIDDEN: DWORD = 0x0000_0001;

const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;
const SM_CXSMICON: i32 = 49;
const SM_CYSMICON: i32 = 50;
const IMAGE_ICON: UINT = 1;
const LR_LOADFROMFILE: UINT = 0x0010;
const IDI_APPLICATION: usize = 32512;

const MF_STRING: UINT = 0x0000;
const MF_UNCHECKED: UINT = 0x0000;
const MF_CHECKED: UINT = 0x0008;
const MF_POPUP: UINT = 0x0010;
const MF_SEPARATOR: UINT = 0x0800;
const TPM_RIGHTBUTTON: UINT = 0x0002;
const TPM_BOTTOMALIGN: UINT = 0x0020;
const TPM_NONOTIFY: UINT = 0x0080;
const TPM_RETURNCMD: UINT = 0x0100;
const MB_OK: UINT = 0x0000_0000;
const MB_ICONWARNING: UINT = 0x0000_0030;
const MB_TOPMOST: UINT = 0x0004_0000;
const DT_CENTER: UINT = 0x0000_0001;
const DT_VCENTER: UINT = 0x0000_0004;
const DT_WORDBREAK: UINT = 0x0000_0010;
const DT_SINGLELINE: UINT = 0x0000_0020;
const TRANSPARENT: i32 = 1;
const MAPVK_VSC_TO_VK: UINT = 1;

const HTCLIENT: isize = 1;
const HTLEFT: isize = 10;
const HTRIGHT: isize = 11;
const HTTOP: isize = 12;
const HTTOPLEFT: isize = 13;
const HTTOPRIGHT: isize = 14;
const HTBOTTOM: isize = 15;
const HTBOTTOMLEFT: isize = 16;
const HTBOTTOMRIGHT: isize = 17;

const IDC_ARROW: usize = 32512;
const IDC_SIZENWSE: usize = 32642;
const IDC_SIZENESW: usize = 32643;
const IDC_SIZEWE: usize = 32644;
const IDC_SIZENS: usize = 32645;

const RGN_OR: i32 = 2;
const RGN_DIFF: i32 = 4;
const SRCCOPY: DWORD = 0x00CC_0020;
const BI_RGB: DWORD = 0;
const DIB_RGB_COLORS: UINT = 0;

const EVENT_SYSTEM_FOREGROUND: DWORD = 0x0003;
const EVENT_SYSTEM_MOVESIZESTART: DWORD = 0x000A;
const EVENT_SYSTEM_MOVESIZEEND: DWORD = 0x000B;
const EVENT_SYSTEM_MINIMIZESTART: DWORD = 0x0016;
const EVENT_SYSTEM_MINIMIZEEND: DWORD = 0x0017;
const EVENT_OBJECT_CREATE: DWORD = 0x8000;
const EVENT_OBJECT_DESTROY: DWORD = 0x8001;
const EVENT_OBJECT_SHOW: DWORD = 0x8002;
const EVENT_OBJECT_HIDE: DWORD = 0x8003;
const EVENT_OBJECT_LOCATIONCHANGE: DWORD = 0x800B;
const WINEVENT_OUTOFCONTEXT: DWORD = 0x0000;

const COINIT_APARTMENTTHREADED: DWORD = 0x2;
const CLSCTX_INPROC_SERVER: DWORD = 0x1;

static INSTANT_WAKE_REQUESTED: AtomicBool = AtomicBool::new(false);

#[repr(C)]
#[derive(Clone, Copy)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

// Verified against Windows 10.0.22621.0 SDK ShObjIdl_core.h (ITaskbarList)
const CLSID_TASKBAR_LIST: GUID = GUID {
    data1: 0x56FD_F344,
    data2: 0xFD6D,
    data3: 0x11D0,
    data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
};

const IID_ITASKBAR_LIST: GUID = GUID {
    data1: 0x56FD_F342,
    data2: 0xFD6D,
    data3: 0x11D0,
    data4: [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90],
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct RECT {
    left: LONG,
    top: LONG,
    right: LONG,
    bottom: LONG,
}

// Verified against Windows 11 SDK WinUser.h FRAME_MARGIN (8 bytes, 4 x i16) for DWMWA_BORDER_MARGINS (40)
#[repr(C)]
struct FRAME_MARGIN {
    left: i16,
    right: i16,
    top: i16,
    bottom: i16,
}
const _: () = assert!(std::mem::size_of::<FRAME_MARGIN>() == 8);

#[repr(C)]
#[derive(Clone, Copy)]
struct POINT {
    x: LONG,
    y: LONG,
}

#[repr(C)]
struct WINDOWPLACEMENT {
    length: UINT,
    flags: UINT,
    show_cmd: UINT,
    pt_min_position: POINT,
    pt_max_position: POINT,
    rc_normal_position: RECT,
}
const _: () = assert!(std::mem::size_of::<WINDOWPLACEMENT>() == 44);

#[repr(C)]
struct GUITHREADINFO {
    cb_size: DWORD,
    flags: DWORD,
    hwnd_active: HWND,
    hwnd_focus: HWND,
    hwnd_capture: HWND,
    hwnd_menu_owner: HWND,
    hwnd_move_size: HWND,
    hwnd_caret: HWND,
    rc_caret: RECT,
}
const _: () = assert!(std::mem::size_of::<GUITHREADINFO>() == 72);

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    time: DWORD,
    pt: POINT,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: HDC,
    f_erase: BOOL,
    rc_paint: RECT,
    f_restore: BOOL,
    f_inc_update: BOOL,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: UINT,
    style: UINT,
    lpfn_wnd_proc: extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HANDLE,
    h_cursor: HANDLE,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: HANDLE,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    bi_size: DWORD,
    bi_width: LONG,
    bi_height: LONG,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: DWORD,
    bi_size_image: DWORD,
    bi_x_pels_per_meter: LONG,
    bi_y_pels_per_meter: LONG,
    bi_clr_used: DWORD,
    bi_clr_important: DWORD,
}

#[repr(C)]
struct BITMAPINFO {
    bmi_header: BITMAPINFOHEADER,
    bmi_colors: [DWORD; 1],
}

#[repr(C)]
struct PROCESS_POWER_THROTTLING_STATE {
    version: DWORD,
    control_mask: DWORD,
    state_mask: DWORD,
}

#[repr(C)]
struct FLASHWINFO {
    cb_size: UINT,
    hwnd: HWND,
    dw_flags: DWORD,
    u_count: UINT,
    dw_timeout: DWORD,
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cb_size: DWORD,
    hwnd: HWND,
    u_id: UINT,
    u_flags: UINT,
    u_callback_message: UINT,
    h_icon: HANDLE,
    sz_tip: [u16; 128],
    dw_state: DWORD,
    dw_state_mask: DWORD,
    sz_info: [u16; 256],
    u_version: UINT,
    sz_info_title: [u16; 64],
    dw_info_flags: DWORD,
    guid_item: GUID,
    h_balloon_icon: HANDLE,
}

#[repr(C)]
struct NOTIFYICONIDENTIFIER {
    cb_size: DWORD,
    hwnd: HWND,
    u_id: UINT,
    guid_item: GUID,
}
const _: () = assert!(std::mem::size_of::<NOTIFYICONIDENTIFIER>() == 40);

#[repr(C)]
struct PROCESSENTRY32W {
    dw_size: DWORD,
    cnt_usage: DWORD,
    th32_process_id: DWORD,
    th32_default_heap_id: usize,
    th32_module_id: DWORD,
    cnt_threads: DWORD,
    th32_parent_process_id: DWORD,
    pc_pri_class_base: LONG,
    dw_flags: DWORD,
    sz_exe_file: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(dw_process_id: DWORD) -> BOOL;
    fn OpenProcess(access: DWORD, inherit: BOOL, pid: DWORD) -> HANDLE;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn WaitForSingleObject(h: HANDLE, ms: DWORD) -> DWORD;
    fn GetCurrentProcess() -> HANDLE;
    fn GetCurrentProcessId() -> DWORD;
    fn GetCurrentThreadId() -> DWORD;
    fn GetTickCount64() -> u64;
    fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    fn GetLastError() -> DWORD;
    fn CreateMutexW(attrs: *const c_void, initial_owner: BOOL, name: *const u16) -> HANDLE;
    fn CreateEventW(attrs: *const c_void, manual_reset: BOOL, initial_state: BOOL, name: *const u16) -> HANDLE;
    fn SetEvent(h_event: HANDLE) -> BOOL;
    fn ResetEvent(h_event: HANDLE) -> BOOL;
    fn SetProcessInformation(h: HANDLE, info_class: i32, info: *const c_void, info_size: DWORD) -> BOOL;
    fn CreateToolhelp32Snapshot(flags: DWORD, pid: DWORD) -> HANDLE;
    fn Process32FirstW(snap: HANDLE, entry: *mut PROCESSENTRY32W) -> BOOL;
    fn Process32NextW(snap: HANDLE, entry: *mut PROCESSENTRY32W) -> BOOL;
    fn TerminateProcess(h: HANDLE, exit_code: u32) -> BOOL;
}

#[link(name = "psapi")]
extern "system" {
    fn EmptyWorkingSet(h: HANDLE) -> BOOL;
    fn EnumProcesses(lpid_process: *mut DWORD, cb: DWORD, lpcb_needed: *mut DWORD) -> BOOL;
}

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(h_wnd: HWND, dw_flags: DWORD) -> BOOL;
    fn WTSUnRegisterSessionNotification(h_wnd: HWND) -> BOOL;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: HWND, attr: DWORD, pv: *mut c_void, cb: DWORD) -> LONG;
    fn DwmSetWindowAttribute(hwnd: HWND, attr: DWORD, pv: *const c_void, cb: DWORD) -> LONG;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: DWORD) -> HBRUSH;
    fn DeleteObject(obj: HANDLE) -> BOOL;
    fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> HRGN;
    fn CreateRoundRectRgn(x1: i32, y1: i32, x2: i32, y2: i32, w: i32, h: i32) -> HRGN;
    fn CombineRgn(dest: HRGN, src1: HRGN, src2: HRGN, mode: i32) -> i32;
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> BOOL;
    fn SelectObject(hdc: HDC, obj: HANDLE) -> HANDLE;
    fn CreateDIBSection(hdc: HDC, pbmi: *const BITMAPINFO, usage: UINT, ppv_bits: *mut *mut c_void, h_section: HANDLE, offset: DWORD) -> HANDLE;
    fn BitBlt(hdc_dest: HDC, x: i32, y: i32, cx: i32, cy: i32, hdc_src: HDC, x1: i32, y1: i32, rop: DWORD) -> BOOL;
    fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    fn SetTextColor(hdc: HDC, color: DWORD) -> DWORD;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: DWORD,
        underline: DWORD,
        strikeout: DWORD,
        charset: DWORD,
        out_prec: DWORD,
        clip_prec: DWORD,
        quality: DWORD,
        pitch_and_family: DWORD,
        face_name: *const u16,
    ) -> HANDLE;
}

#[link(name = "user32")]
extern "system" {
    fn SetProcessDpiAwarenessContext(value: isize) -> BOOL;
    fn SetThreadDpiAwarenessContext(value: isize) -> isize;
    fn GetDpiForWindow(hwnd: HWND) -> UINT;
    fn EnumWindows(cb: extern "system" fn(HWND, LPARAM) -> BOOL, lparam: LPARAM) -> BOOL;
    fn EnumChildWindows(parent: HWND, cb: extern "system" fn(HWND, LPARAM) -> BOOL, lparam: LPARAM) -> BOOL;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut DWORD) -> DWORD;
    fn IsWindow(hwnd: HWND) -> BOOL;
    fn IsWindowVisible(hwnd: HWND) -> BOOL;
    fn IsWindowEnabled(hwnd: HWND) -> BOOL;
    fn IsIconic(hwnd: HWND) -> BOOL;
    fn IsZoomed(hwnd: HWND) -> BOOL;
    fn GetWindowLongW(hwnd: HWND, index: i32) -> LONG;
    fn SetWindowLongW(hwnd: HWND, index: i32, new_long: LONG) -> LONG;
    fn GetWindowPlacement(hwnd: HWND, lpwndpl: *mut WINDOWPLACEMENT) -> BOOL;
    fn SetWindowPlacement(hwnd: HWND, lpwndpl: *const WINDOWPLACEMENT) -> BOOL;
    fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> BOOL;
    fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> BOOL;
    fn GetCursorPos(pt: *mut POINT) -> BOOL;
    fn WindowFromPoint(pt: POINT) -> HWND;
    fn SetLayeredWindowAttributes(hwnd: HWND, cr_key: DWORD, b_alpha: u8, dw_flags: DWORD) -> BOOL;
    fn SetParent(hwnd_child: HWND, hwnd_new_parent: HWND) -> HWND;
    fn GetParent(hwnd: HWND) -> HWND;
    fn GetClassNameW(hwnd: HWND, buf: *mut u16, max_count: i32) -> i32;
    fn GetWindowTextW(hwnd: HWND, buf: *mut u16, max_count: i32) -> i32;
    fn GetForegroundWindow() -> HWND;
    fn GetShellWindow() -> HWND;
    fn GetGUIThreadInfo(id_thread: DWORD, pgui: *mut GUITHREADINFO) -> BOOL;
    fn GetDC(hwnd: HWND) -> HDC;
    fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
    fn ShowWindowAsync(hwnd: HWND, cmd: i32) -> BOOL;
    fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    fn BringWindowToTop(hwnd: HWND) -> BOOL;
    fn SetActiveWindow(hwnd: HWND) -> HWND;
    fn AttachThreadInput(id_attach: DWORD, id_attach_to: DWORD, f_attach: BOOL) -> BOOL;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> HWND;
    fn AllowSetForegroundWindow(dw_process_id: DWORD) -> BOOL;
    fn SetCapture(hwnd: HWND) -> HWND;
    fn GetCapture() -> HWND;
    fn ReleaseCapture() -> BOOL;
    fn GetAsyncKeyState(vkey: i32) -> i16;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn LoadImageW(hinst: HINSTANCE, name: *const u16, img_type: UINT, cx: i32, cy: i32, load: UINT) -> HANDLE;
    fn LoadIconW(hinst: HINSTANCE, icon_name: *const u16) -> HANDLE;
    fn DestroyIcon(hicon: HANDLE) -> BOOL;
    fn LoadCursorW(hinst: HINSTANCE, cursor_name: *const u16) -> HANDLE;
    fn SetCursor(hcursor: HANDLE) -> HANDLE;
    fn RegisterWindowMessageW(name: *const u16) -> UINT;
    fn RegisterShellHookWindow(hwnd: HWND) -> BOOL;
    fn DeregisterShellHookWindow(hwnd: HWND) -> BOOL;
    fn FlashWindowEx(pfwi: *const FLASHWINFO) -> BOOL;
    fn RegisterHotKey(hwnd: HWND, id: i32, fs_modifiers: UINT, vk: UINT) -> BOOL;
    fn UnregisterHotKey(hwnd: HWND, id: i32) -> BOOL;
    fn GetKeyState(n_virt_key: i32) -> i16;
    fn MapVirtualKeyW(u_code: UINT, u_map_type: UINT) -> UINT;
    fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, utype: UINT) -> i32;
    fn DrawTextW(hdc: HDC, text: *const u16, cch: i32, rc: *mut RECT, format: UINT) -> i32;
    fn FrameRect(hdc: HDC, rc: *const RECT, brush: HBRUSH) -> i32;
    fn CreatePopupMenu() -> HANDLE;
    fn AppendMenuW(hmenu: HANDLE, flags: UINT, id_new_item: usize, new_item: *const u16) -> BOOL;
    fn SetMenuDefaultItem(hmenu: HANDLE, item: UINT, by_pos: UINT) -> BOOL;
    fn TrackPopupMenuEx(hmenu: HANDLE, flags: UINT, x: i32, y: i32, hwnd: HWND, lptpm: *const c_void) -> BOOL;
    fn DestroyMenu(hmenu: HANDLE) -> BOOL;
    fn PostMessageW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> BOOL;
    fn PostQuitMessage(exit_code: i32);
    fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(
        ex_style: DWORD,
        class_name: *const u16,
        window_name: *const u16,
        style: DWORD,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HANDLE,
        inst: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DestroyWindow(hwnd: HWND) -> BOOL;
    fn DefWindowProcW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: UINT) -> BOOL;
    fn SetWindowRgn(hwnd: HWND, rgn: HRGN, redraw: BOOL) -> i32;
    fn GetWindowRgnBox(hwnd: HWND, lprc: *mut RECT) -> i32;
    fn SetWindowDisplayAffinity(hwnd: HWND, affinity: DWORD) -> BOOL;
    fn InvalidateRect(hwnd: HWND, rect: *const RECT, erase: BOOL) -> BOOL;
    fn RedrawWindow(hwnd: HWND, rect: *const RECT, hrgn: HRGN, flags: UINT) -> BOOL;
    fn SetTimer(hwnd: HWND, id: usize, elapse: UINT, func: *const c_void) -> usize;
    fn KillTimer(hwnd: HWND, id: usize) -> BOOL;
    fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    fn FillRect(hdc: HDC, rc: *const RECT, brush: HBRUSH) -> i32;
    fn SetWinEventHook(
        ev_min: DWORD,
        ev_max: DWORD,
        hmod: HANDLE,
        cb: extern "system" fn(HWINEVENTHOOK, DWORD, HWND, LONG, LONG, DWORD, DWORD),
        id_proc: DWORD,
        id_thread: DWORD,
        flags: DWORD,
    ) -> HWINEVENTHOOK;
    fn UnhookWinEvent(hook: HWINEVENTHOOK) -> BOOL;
    fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT, remove: UINT) -> BOOL;
    fn TranslateMessage(msg: *const MSG) -> BOOL;
    fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    fn MsgWaitForMultipleObjects(count: DWORD, handles: *const HANDLE, wait_all: BOOL, ms: DWORD, wake_mask: DWORD) -> DWORD;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        hkey: HKEY,
        subkey: *const u16,
        reserved: DWORD,
        class: *const u16,
        options: DWORD,
        sam: DWORD,
        sec: *const c_void,
        result: *mut HKEY,
        disp: *mut DWORD,
    ) -> LONG;
    fn RegOpenKeyExW(hkey: HKEY, subkey: *const u16, options: DWORD, sam: DWORD, result: *mut HKEY) -> LONG;
    fn RegQueryValueExW(
        hkey: HKEY,
        val_name: *const u16,
        reserved: *mut DWORD,
        val_type: *mut DWORD,
        data: *mut u8,
        data_len: *mut DWORD,
    ) -> LONG;
    fn RegSetValueExW(
        hkey: HKEY,
        val_name: *const u16,
        reserved: DWORD,
        val_type: DWORD,
        data: *const u8,
        cb_data: DWORD,
    ) -> LONG;
    fn RegNotifyChangeKeyValue(
        hkey: HKEY,
        watch_subtree: BOOL,
        notify_filter: DWORD,
        h_event: HANDLE,
        asynchronous: BOOL,
    ) -> LONG;
    fn RegCloseKey(hkey: HKEY) -> LONG;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dw_message: DWORD, lp_data: *const NOTIFYICONDATAW) -> BOOL;
    fn Shell_NotifyIconGetRect(identifier: *const NOTIFYICONIDENTIFIER, icon_location: *mut RECT) -> HRESULT;
    fn ExtractIconExW(file: *const u16, idx: i32, large: *mut HANDLE, small: *mut HANDLE, n_icons: UINT) -> UINT;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, dw_coinit: DWORD) -> HRESULT;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const GUID,
        p_unk_outer: *mut c_void,
        dw_cls_context: DWORD,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end]).to_string_lossy().into_owned()
}

// ============================================================================
// Pure-Rust FIPS 180-4 SHA-256 (Zero dependencies, tracks KakaoTalkUI updates)
// ============================================================================
fn sha256_file_hex(path: &Path) -> Option<String> {
    let data = fs::read(path).ok()?;
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data;
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in &h {
        out.push_str(&format!("{:08x}", word));
    }
    Some(out)
}

// ============================================================================
// Configuration (Safe defaults + Tier 1/2 knobs, dangerous QSG flags guarded)
// ============================================================================
struct Config {
    kakao_exe_path: String, // Optional custom path to KakaoTalkUI.exe (empty = auto-detect)
    block_webview2: bool,
    webview2_diet_args: String,
    font_engine: String,
    disable_qml_distancefield: bool,
    rhi_backend: String,
    render_loop: String,
    transient_images: bool,
    no_depth_buffer: bool,
    no_stencil_buffer: bool,
    no_vblank_thread: bool,
    atlas_width: u32,
    atlas_height: u32,
    atlas_size_limit: u32,
    // mimalloc 3.3.2 real v3 options
    mimalloc_arena_reserve: u64, // 0 = mimalloc default
    mimalloc_purge_delay: u64,
    mimalloc_reset_delay: u64,
    mimalloc_arena_purge_mult: u64,
    mimalloc_page_commit_on_demand: bool,
    mimalloc_page_reclaim_on_free: bool,
    mimalloc_abandoned_reclaim_on_free: bool,
    // Banner cover v2.1
    cover_bottom_banner: bool,
    cover_mode: String, // "crop" | "child" | "popup"
    crop_ghost_resize: bool, // Ghost outline resize on crop grip (0 resize flicker!)
    dismiss_emoticon_promo: bool, // Auto-dismiss sidebar Emoticon Shop promo bubble via UIA
    banner_height_dip: u32,
    sidebar_width_dip: u32,
    exclude_from_capture: bool,
    // Custom proxy tray icon v2.2
    tray_icon_enabled: bool,
    tray_icon_path: String,
    tray_toggle_chats: bool,
    start_hidden: bool,
    solo_chat_on_notify: bool,
    minimize_to_tray: bool,
    suppress_taskbar_flash: bool,
    hide_original_tray: bool,
    toggle_hotkey: String,
    silent_send_default: bool,
    auto_convert_heic_drop: bool,
    disable_window_animations: bool,
    // Fullscreen game guard v3.0 ("auto" [zero-kill] | "exclusive" | "off")
    fullscreen_game_pause: String,
    fullscreen_two_point_assist: bool,
    fullscreen_pause_delay_sec: u64,
    fullscreen_resume_delay_sec: u64,
    // Sync freeze / zombie LOCO auto-recovery guard v2.9
    sync_guard_enabled: bool,
    // Idle memory lifecycle (gentler defaults)
    idle_trim_enabled: bool,
    idle_trim_delay_sec: u64,
    idle_trim_reapply_sec: u64,
    // Update survival & hygiene
    auto_repair_hooks: bool,
    clean_webview2_bloat: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            kakao_exe_path: String::new(),
            block_webview2: false,
            webview2_diet_args: "--disable-gpu --renderer-process-limit=1 --disable-component-update --disable-background-networking --disable-extensions --disable-sync --no-pings --disable-speech-api --disable-features=Translate,OptimizationHints,MediaRouter,SpareRendererForSitePerProcess,BackForwardCache --js-flags=--max-old-space-size=32".to_string(),
            font_engine: "directwrite".to_string(),
            disable_qml_distancefield: false,
            rhi_backend: String::new(),
            render_loop: String::new(),
            transient_images: false,
            no_depth_buffer: false,
            no_stencil_buffer: false,
            no_vblank_thread: false,
            atlas_width: 0,
            atlas_height: 0,
            atlas_size_limit: 0,
            mimalloc_arena_reserve: 33_554_432,
            mimalloc_purge_delay: 0,
            mimalloc_reset_delay: 0,
            mimalloc_arena_purge_mult: 1,
            mimalloc_page_commit_on_demand: true,
            mimalloc_page_reclaim_on_free: true,
            mimalloc_abandoned_reclaim_on_free: true,
            cover_bottom_banner: false,
            cover_mode: "crop".to_string(),
            crop_ghost_resize: true,
            dismiss_emoticon_promo: true,
            banner_height_dip: 100,
            sidebar_width_dip: 68,
            exclude_from_capture: false,
            tray_icon_enabled: true,
            tray_icon_path: "tray.ico".to_string(),
            tray_toggle_chats: true,
            start_hidden: true,
            solo_chat_on_notify: true,
            minimize_to_tray: true,
            suppress_taskbar_flash: true,
            hide_original_tray: true,
            toggle_hotkey: "Alt+`".to_string(),
            silent_send_default: false,
            auto_convert_heic_drop: true,
            disable_window_animations: true,
            fullscreen_game_pause: "auto".to_string(),
            fullscreen_two_point_assist: true,
            fullscreen_pause_delay_sec: 4,
            fullscreen_resume_delay_sec: 3,
            sync_guard_enabled: true,
            idle_trim_enabled: true,
            idle_trim_delay_sec: 45,
            idle_trim_reapply_sec: 600,
            auto_repair_hooks: false,
            clean_webview2_bloat: false,
        }
    }
}

fn parse_flat_json(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw_line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = raw_line.trim().trim_end_matches(',');
        if let Some(colon) = line.find(':') {
            let k = line[..colon].trim().trim_matches('"');
            let v = line[colon + 1..].trim();
            if !k.is_empty() && !v.is_empty() {
                let unquoted = if v.starts_with('"') && v.ends_with('"') && v.len() >= 2 {
                    v[1..v.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
                } else {
                    v.to_string()
                };
                map.insert(k.to_string(), unquoted);
            }
        }
    }
    map
}

fn load_config(base_dir: &Path) -> Config {
    let mut cfg = Config::default();
    let p = base_dir.join("config.json");
    if let Ok(text) = fs::read_to_string(&p) {
        let m = parse_flat_json(&text);
        if let Some(v) = m.get("kakao_exe_path") { cfg.kakao_exe_path = v.clone(); }
        if let Some(v) = m.get("block_webview2") { cfg.block_webview2 = v == "true"; }
        if let Some(v) = m.get("webview2_diet_args") { cfg.webview2_diet_args = v.clone(); }
        if let Some(v) = m.get("font_engine") { cfg.font_engine = v.clone(); }
        if let Some(v) = m.get("disable_qml_distancefield") { cfg.disable_qml_distancefield = v == "true"; }
        if let Some(v) = m.get("rhi_backend") { cfg.rhi_backend = v.clone(); }
        if let Some(v) = m.get("render_loop") { cfg.render_loop = v.clone(); }
        if let Some(v) = m.get("transient_images") { cfg.transient_images = v == "true"; }
        if let Some(v) = m.get("no_depth_buffer") { cfg.no_depth_buffer = v == "true"; }
        if let Some(v) = m.get("no_stencil_buffer") { cfg.no_stencil_buffer = v == "true"; }
        if let Some(v) = m.get("no_vblank_thread") { cfg.no_vblank_thread = v == "true"; }
        if let Some(v) = m.get("atlas_width").and_then(|x| x.parse().ok()) { cfg.atlas_width = v; }
        if let Some(v) = m.get("atlas_height").and_then(|x| x.parse().ok()) { cfg.atlas_height = v; }
        if let Some(v) = m.get("atlas_size_limit").and_then(|x| x.parse().ok()) { cfg.atlas_size_limit = v; }
        if let Some(v) = m.get("mimalloc_arena_reserve").and_then(|x| x.parse().ok()) { cfg.mimalloc_arena_reserve = v; }
        if let Some(v) = m.get("mimalloc_purge_delay").and_then(|x| x.parse().ok()) { cfg.mimalloc_purge_delay = v; }
        if let Some(v) = m.get("mimalloc_reset_delay").and_then(|x| x.parse().ok()) { cfg.mimalloc_reset_delay = v; }
        if let Some(v) = m.get("mimalloc_arena_purge_mult").and_then(|x| x.parse().ok()) { cfg.mimalloc_arena_purge_mult = v; }
        if let Some(v) = m.get("mimalloc_page_commit_on_demand") { cfg.mimalloc_page_commit_on_demand = v == "true"; }
        if let Some(v) = m.get("mimalloc_page_reclaim_on_free") { cfg.mimalloc_page_reclaim_on_free = v == "true"; }
        if let Some(v) = m.get("mimalloc_abandoned_reclaim_on_free") { cfg.mimalloc_abandoned_reclaim_on_free = v == "true"; }
        if let Some(v) = m.get("cover_bottom_banner") { cfg.cover_bottom_banner = v == "true"; }
        if let Some(v) = m.get("cover_mode") { cfg.cover_mode = v.clone(); }
        if let Some(v) = m.get("crop_ghost_resize") { cfg.crop_ghost_resize = v == "true"; }
        if let Some(v) = m.get("dismiss_emoticon_promo") { cfg.dismiss_emoticon_promo = v == "true"; }
        if let Some(v) = m.get("banner_height_dip").and_then(|x| x.parse().ok()) { cfg.banner_height_dip = v; }
        if let Some(v) = m.get("sidebar_width_dip").and_then(|x| x.parse().ok()) { cfg.sidebar_width_dip = v; }
        if let Some(v) = m.get("exclude_from_capture") { cfg.exclude_from_capture = v == "true"; }
        if let Some(v) = m.get("tray_icon_enabled") { cfg.tray_icon_enabled = v == "true"; }
        if let Some(v) = m.get("tray_icon_path") { cfg.tray_icon_path = v.clone(); }
        if let Some(v) = m.get("tray_toggle_chats") { cfg.tray_toggle_chats = v == "true"; }
        if let Some(v) = m.get("start_hidden") { cfg.start_hidden = v == "true"; }
        if let Some(v) = m.get("solo_chat_on_notify") { cfg.solo_chat_on_notify = v == "true"; }
        if let Some(v) = m.get("minimize_to_tray") { cfg.minimize_to_tray = v == "true"; }
        if let Some(v) = m.get("suppress_taskbar_flash") { cfg.suppress_taskbar_flash = v == "true"; }
        if let Some(v) = m.get("hide_original_tray") { cfg.hide_original_tray = v == "true"; }
        if let Some(v) = m.get("toggle_hotkey") { cfg.toggle_hotkey = v.clone(); }
        if let Some(v) = m.get("silent_send_default") { cfg.silent_send_default = v == "true"; }
        if let Some(v) = m.get("auto_convert_heic_drop") { cfg.auto_convert_heic_drop = v == "true"; }
        if let Some(v) = m.get("disable_window_animations") { cfg.disable_window_animations = v == "true"; }
        if let Some(v) = m.get("fullscreen_game_pause") { cfg.fullscreen_game_pause = v.clone(); }
        if let Some(v) = m.get("fullscreen_two_point_assist") { cfg.fullscreen_two_point_assist = v == "true"; }
        if let Some(v) = m.get("fullscreen_pause_delay_sec").and_then(|x| x.parse().ok()) { cfg.fullscreen_pause_delay_sec = v; }
        if let Some(v) = m.get("fullscreen_resume_delay_sec").and_then(|x| x.parse().ok()) { cfg.fullscreen_resume_delay_sec = v; }
        if let Some(v) = m.get("sync_guard_enabled") { cfg.sync_guard_enabled = v == "true"; }
        if let Some(v) = m.get("idle_trim_enabled") { cfg.idle_trim_enabled = v == "true"; }
        if let Some(v) = m.get("idle_trim_delay_sec").and_then(|x| x.parse().ok()) { cfg.idle_trim_delay_sec = v; }
        if let Some(v) = m.get("idle_trim_reapply_sec").and_then(|x| x.parse().ok()) { cfg.idle_trim_reapply_sec = v; }
        if let Some(v) = m.get("auto_repair_hooks") { cfg.auto_repair_hooks = v == "true"; }
        if let Some(v) = m.get("clean_webview2_bloat") { cfg.clean_webview2_bloat = v == "true"; }
    }
    cfg
}

fn save_config_string_field(base_dir: &Path, key: &str, value: &str) {
    let p = base_dir.join("config.json");
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    let key_pat = format!("\"{}\"", key);

    let new_content = if let Ok(existing) = fs::read_to_string(&p) {
        let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
        let clean = existing.trim_start_matches('\u{FEFF}');
        let mut lines: Vec<String> = clean.lines().map(|l| l.to_string()).collect();
        let mut replaced = false;
        for line in &mut lines {
            let trimmed = line.trim_start();
            if trimmed.starts_with(&key_pat) && trimmed[key_pat.len()..].trim_start().starts_with(':') {
                let indent_len = line.len() - trimmed.len();
                let indent = &line[..indent_len];
                let trailing_comma = if line.trim_end().ends_with(',') { "," } else { "" };
                *line = format!("{}\"{}\": \"{}\"{}", indent, key, escaped, trailing_comma);
                replaced = true;
                break;
            }
        }
        if !replaced {
            if let Some(close_idx) = lines.iter().rposition(|l| l.trim() == "}") {
                for prev in lines[..close_idx].iter_mut().rev() {
                    let t = prev.trim();
                    if !t.is_empty() && t != "{" {
                        if !t.ends_with(',') {
                            prev.push(',');
                        }
                        break;
                    }
                }
                lines.insert(close_idx, format!("  \"{}\": \"{}\"", key, escaped));
            } else {
                lines.push(format!("  \"{}\": \"{}\"", key, escaped));
            }
        }
        lines.join(eol) + eol
    } else {
        format!("{{\n  \"{}\": \"{}\"\n}}\n", key, escaped)
    };

    let _ = fs::write(&p, new_content);
}

fn save_config_bool_field(base_dir: &Path, key: &str, value: bool) {
    let p = base_dir.join("config.json");
    let val_str = if value { "true" } else { "false" };
    let key_pat = format!("\"{}\"", key);

    let new_content = if let Ok(existing) = fs::read_to_string(&p) {
        let eol = if existing.contains("\r\n") { "\r\n" } else { "\n" };
        let clean = existing.trim_start_matches('\u{FEFF}');
        let mut lines: Vec<String> = clean.lines().map(|l| l.to_string()).collect();
        let mut replaced = false;
        for line in &mut lines {
            let trimmed = line.trim_start();
            if trimmed.starts_with(&key_pat) && trimmed[key_pat.len()..].trim_start().starts_with(':') {
                let indent_len = line.len() - trimmed.len();
                let indent = &line[..indent_len];
                let trailing_comma = if line.trim_end().ends_with(',') { "," } else { "" };
                *line = format!("{}\"{}\": {}{}", indent, key, val_str, trailing_comma);
                replaced = true;
                break;
            }
        }
        if !replaced {
            if let Some(close_idx) = lines.iter().rposition(|l| l.trim() == "}") {
                for prev in lines[..close_idx].iter_mut().rev() {
                    let t = prev.trim();
                    if !t.is_empty() && t != "{" {
                        if !t.ends_with(',') {
                            prev.push(',');
                        }
                        break;
                    }
                }
                lines.insert(close_idx, format!("  \"{}\": {}", key, val_str));
            } else {
                lines.push(format!("  \"{}\": {}", key, val_str));
            }
        }
        lines.join(eol) + eol
    } else {
        format!("{{\n  \"{}\": {}\n}}\n", key, val_str)
    };

    let _ = fs::write(&p, new_content);
}

fn log_line(base_dir: &Path, msg: &str) {
    let p = base_dir.join("kakaolight.log");
    if let Ok(meta) = fs::metadata(&p) {
        if meta.len() > 131_072 {
            let _ = fs::remove_file(&p);
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&p) {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{}] {}", secs, msg);
    }
}

fn save_state_journal(base_dir: &Path, kakao_exe: &Path, sha256: &str) {
    let size = fs::metadata(kakao_exe).map(|m| m.len()).unwrap_or(0);
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let content = format!(
        "{{\n  \"kakaolight_version\": \"{}\",\n  \"kakao_exe\": \"{}\",\n  \"kakao_exe_size\": {},\n  \"kakao_exe_sha256\": \"{}\",\n  \"updated_unix\": {}\n}}\n",
        VERSION_STR,
        kakao_exe.to_string_lossy().replace('\\', "\\\\"),
        size,
        sha256,
        ts
    );
    let _ = fs::write(base_dir.join("state.json"), content);
}

// ============================================================================
// Registry Helpers
// ============================================================================
fn reg_read_sz_root(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(root, sk.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let vn = to_wide(name);
        let mut typ: DWORD = 0;
        let mut len: DWORD = 0;
        let rc = RegQueryValueExW(hkey, vn.as_ptr(), ptr::null_mut(), &mut typ, ptr::null_mut(), &mut len);
        if rc != 0 || len == 0 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let rc2 = RegQueryValueExW(hkey, vn.as_ptr(), ptr::null_mut(), &mut typ, buf.as_mut_ptr(), &mut len);
        RegCloseKey(hkey);
        if rc2 != 0 {
            return None;
        }
        let u16s: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(from_wide_nul(&u16s))
    }
}

fn reg_read_sz(subkey: &str, name: &str) -> Option<String> {
    reg_read_sz_root(HKEY_CURRENT_USER, subkey, name)
}

fn reg_read_dword(subkey: &str, name: &str) -> Option<DWORD> {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let vn = to_wide(name);
        let mut typ: DWORD = 0;
        let mut val: DWORD = 0;
        let mut len: DWORD = 4;
        let rc = RegQueryValueExW(hkey, vn.as_ptr(), ptr::null_mut(), &mut typ, &mut val as *mut DWORD as *mut u8, &mut len);
        RegCloseKey(hkey);
        if rc == 0 && typ == REG_DWORD { Some(val) } else { None }
    }
}

fn reg_write_sz(subkey: &str, name: &str, value: &str) -> bool {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sk = to_wide(subkey);
        let mut disp: DWORD = 0;
        if RegCreateKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, ptr::null(), 0, KEY_WRITE, ptr::null(), &mut hkey, &mut disp) != 0 {
            return false;
        }
        let vn = to_wide(name);
        let vw = to_wide(value);
        let bytes = std::slice::from_raw_parts(vw.as_ptr() as *const u8, vw.len() * 2);
        let rc = RegSetValueExW(hkey, vn.as_ptr(), 0, REG_SZ, bytes.as_ptr(), bytes.len() as DWORD);
        RegCloseKey(hkey);
        rc == 0
    }
}

// ============================================================================
// Theme Resolution: talkSetting.db (in-app override) -> Windows AppsUseLightTheme
// ============================================================================
fn is_windows_dark_mode() -> bool {
    reg_read_dword(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme")
        .map(|v| v == 0)
        .unwrap_or(true)
}

fn read_inapp_theme_setting() -> Option<String> {
    let local_app = env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    let db_path = local_app.join(r"Kakao\Talk\talkSetting.db");
    let wal_path = local_app.join(r"Kakao\Talk\talkSetting.db-wal");
    // Check WAL first (most recent uncommitted page), then main DB
    for p in [&wal_path, &db_path] {
        if let Ok(bytes) = fs::read(p) {
            let needle = b"talk_theme";
            for (pos, w) in bytes.windows(needle.len()).enumerate().rev() {
                if w == needle {
                    let tail = &bytes[pos + needle.len()..];
                    if tail.starts_with(b"DARK") || tail.starts_with(b"dark") {
                        return Some("DARK".to_string());
                    }
                    if tail.starts_with(b"LIGHT") || tail.starts_with(b"light") {
                        return Some("LIGHT".to_string());
                    }
                    if tail.starts_with(b"AUTO") || tail.starts_with(b"auto") {
                        return Some("AUTO".to_string());
                    }
                }
            }
        }
    }
    None
}

fn resolve_effective_dark_mode() -> bool {
    match read_inapp_theme_setting().as_deref() {
        Some("DARK") => true,
        Some("LIGHT") => false,
        _ => is_windows_dark_mode(),
    }
}

fn is_kakao_logged_in() -> bool {
    let local_app = match env::var_os("LOCALAPPDATA") {
        Some(v) => PathBuf::from(v),
        None => return false,
    };
    let users_dir = local_app.join(r"Kakao\Talk\users");
    if let Ok(entries) = fs::read_dir(&users_dir) {
        for e in entries.flatten() {
            if e.path().join("talkUser.edb-shm").exists() {
                return true;
            }
        }
    }
    false
}

fn derive_kakao_root(exe: &Path) -> PathBuf {
    if let Some(parent) = exe.parent() {
        if parent
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.eq_ignore_ascii_case("bin"))
            .unwrap_or(false)
        {
            if let Some(root) = parent.parent() {
                return root.to_path_buf();
            }
        }
        return parent.to_path_buf();
    }
    PathBuf::from(".")
}

fn resolve_kakao_exe_candidate(raw: &Path) -> Option<PathBuf> {
    let lower = raw.to_string_lossy().to_ascii_lowercase();
    if lower.contains("kakaolight") {
        return None;
    }
    if raw.is_file() {
        let is_ui = raw
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.eq_ignore_ascii_case("KakaoTalkUI.exe"))
            .unwrap_or(false);
        if is_ui {
            return Some(raw.to_path_buf());
        }
        // e.g. DisplayIcon pointing to KakaoTalk.exe in root -> check sibling bin\KakaoTalkUI.exe
        if let Some(parent) = raw.parent() {
            let ui_in_bin = parent.join(r"bin\KakaoTalkUI.exe");
            if ui_in_bin.is_file() {
                return Some(ui_in_bin);
            }
            let ui_same = parent.join("KakaoTalkUI.exe");
            if ui_same.is_file() {
                return Some(ui_same);
            }
        }
    } else if raw.is_dir() {
        let ui_in_bin = raw.join(r"bin\KakaoTalkUI.exe");
        if ui_in_bin.is_file() {
            return Some(ui_in_bin);
        }
        let ui_same = raw.join("KakaoTalkUI.exe");
        if ui_same.is_file() {
            return Some(ui_same);
        }
    }
    None
}

fn extract_path_from_reg_value(val: &str) -> Option<PathBuf> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim()
    } else {
        // Strip ",0" icon index suffix or trailing CLI args
        let no_icon_idx = trimmed.split(',').next().unwrap_or(trimmed).trim();
        if let Some(pos) = no_icon_idx.to_ascii_lowercase().find(".exe") {
            &no_icon_idx[..pos + 4]
        } else {
            no_icon_idx
        }
    };
    if candidate.is_empty() {
        None
    } else {
        Some(PathBuf::from(candidate))
    }
}

fn kakao_paths(configured_exe: &str) -> (PathBuf, PathBuf) {
    // 1. Explicit config.json override (file or install root dir)
    let cfg_trim = configured_exe.trim();
    if !cfg_trim.is_empty() {
        let p = PathBuf::from(cfg_trim);
        if let Some(found) = resolve_kakao_exe_candidate(&p) {
            return (derive_kakao_root(&found), found);
        }
        if p.is_file() {
            return (derive_kakao_root(&p), p);
        }
    }

    // 2. Standard per-user & system-wide Qt6 KakaoTalk install locations
    let mut std_candidates: Vec<PathBuf> = Vec::new();
    if let Some(local_app) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        std_candidates.push(local_app.join(r"Programs\Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
    } else if let Some(prof) = env::var_os("USERPROFILE").map(PathBuf::from) {
        std_candidates.push(prof.join(r"AppData\Local\Programs\Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
    }
    if let Some(pf86) = env::var_os("ProgramFiles(x86)").map(PathBuf::from) {
        std_candidates.push(pf86.join(r"Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
    }
    if let Some(pf) = env::var_os("ProgramFiles").map(PathBuf::from) {
        std_candidates.push(pf.join(r"Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
    }
    for cand in &std_candidates {
        if cand.is_file() {
            return (derive_kakao_root(cand), cand.clone());
        }
    }

    // 3. Registry auto-discovery (HKCU & HKLM: protocol, Run, Uninstall)
    let reg_probes: [(HKEY, &str, &str); 10] = [
        (HKEY_CURRENT_USER, r"Software\Classes\kakaotalk\shell\open\command", ""),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run", "Talk"),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "InstallLocation"),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "DisplayIcon"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "InstallLocation"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "DisplayIcon"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "InstallLocation"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\KakaoTalk", "DisplayIcon"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Classes\kakaotalk\shell\open\command", ""),
        (HKEY_CURRENT_USER, r"Software\Kakao\KakaoTalk", "InstallPath"),
    ];
    for &(root_key, subkey, val_name) in &reg_probes {
        if let Some(raw_val) = reg_read_sz_root(root_key, subkey, val_name) {
            if let Some(path) = extract_path_from_reg_value(&raw_val) {
                if let Some(found) = resolve_kakao_exe_candidate(&path) {
                    return (derive_kakao_root(&found), found);
                }
            }
        }
    }

    // 4. Default expected path (never hardcodes any personal username)
    let default_exe = std_candidates.into_iter().next().unwrap_or_else(|| {
        PathBuf::from(r"C:\Program Files (x86)\Kakao\KakaoTalk\bin\KakaoTalkUI.exe")
    });
    (derive_kakao_root(&default_exe), default_exe)
}

// ============================================================================
// Pure Win32 COM IShellLinkW + IPersistFile (ZERO powershell.exe spawns!)
// Verified vtable indices against Windows 10.0.22621.0 SDK ShObjIdl_core.h / objidl.h
// ============================================================================
unsafe fn com_vtable_fn<T>(obj: *mut c_void, index: usize) -> T {
    let vtbl = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*vtbl.add(index))
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let release: extern "system" fn(*mut c_void) -> u32 = com_vtable_fn(obj, 2);
        release(obj);
    }
}

fn read_shortcut_target_args(lnk_path: &Path) -> Option<(String, String)> {
    if !lnk_path.exists() {
        return None;
    }
    unsafe {
        let hr_init = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let need_uninit = hr_init == 0 || hr_init == 1; // S_OK or S_FALSE

        let mut psl: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut psl,
        );
        if hr != 0 || psl.is_null() {
            if need_uninit { CoUninitialize(); }
            return None;
        }

        let qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT = com_vtable_fn(psl, 0);
        let mut ppf: *mut c_void = ptr::null_mut();
        let mut out = None;
        if qi(psl, &IID_IPERSIST_FILE, &mut ppf) == 0 && !ppf.is_null() {
            let load: extern "system" fn(*mut c_void, *const u16, DWORD) -> HRESULT = com_vtable_fn(ppf, 5);
            let w_lnk = to_wide(&lnk_path.to_string_lossy());
            if load(ppf, w_lnk.as_ptr(), 0) == 0 {
                let get_path: extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, DWORD) -> HRESULT = com_vtable_fn(psl, 3);
                let get_args: extern "system" fn(*mut c_void, *mut u16, i32) -> HRESULT = com_vtable_fn(psl, 10);
                let mut pbuf = [0u16; 1024];
                let mut abuf = [0u16; 1024];
                let _ = get_path(psl, pbuf.as_mut_ptr(), 1024, ptr::null_mut(), 0);
                let _ = get_args(psl, abuf.as_mut_ptr(), 1024);
                out = Some((from_wide_nul(&pbuf), from_wide_nul(&abuf)));
            }
            com_release(ppf);
        }
        com_release(psl);
        if need_uninit { CoUninitialize(); }
        out
    }
}

fn write_shortcut_native(lnk_path: &Path, target: &str, args: &str, workdir: &str, icon_path: &str, icon_idx: i32) -> bool {
    unsafe {
        let hr_init = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let need_uninit = hr_init == 0 || hr_init == 1;

        let mut psl: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut psl,
        );
        if hr != 0 || psl.is_null() {
            if need_uninit { CoUninitialize(); }
            return false;
        }

        let set_path: extern "system" fn(*mut c_void, *const u16) -> HRESULT = com_vtable_fn(psl, 20);
        let set_args: extern "system" fn(*mut c_void, *const u16) -> HRESULT = com_vtable_fn(psl, 11);
        let set_wd: extern "system" fn(*mut c_void, *const u16) -> HRESULT = com_vtable_fn(psl, 9);
        let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT = com_vtable_fn(psl, 17);
        let qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT = com_vtable_fn(psl, 0);

        let w_target = to_wide(target);
        let w_args = to_wide(args);
        let w_wd = to_wide(workdir);
        let w_icon = to_wide(icon_path);
        let w_lnk = to_wide(&lnk_path.to_string_lossy());

        let _ = set_path(psl, w_target.as_ptr());
        let _ = set_args(psl, w_args.as_ptr());
        let _ = set_wd(psl, w_wd.as_ptr());
        let _ = set_icon(psl, w_icon.as_ptr(), icon_idx);

        let mut ppf: *mut c_void = ptr::null_mut();
        let mut ok = false;
        if qi(psl, &IID_IPERSIST_FILE, &mut ppf) == 0 && !ppf.is_null() {
            let save: extern "system" fn(*mut c_void, *const u16, BOOL) -> HRESULT = com_vtable_fn(ppf, 6);
            ok = save(ppf, w_lnk.as_ptr(), 1) == 0;
            com_release(ppf);
        }

        com_release(psl);
        if need_uninit { CoUninitialize(); }
        ok
    }
}

fn ensure_shortcut(lnk_path: &Path, target: &str, args: &str, workdir: &str, icon_path: &str, create_if_missing: bool) -> bool {
    if !lnk_path.exists() && !create_if_missing {
        return false;
    }
    if let Some((cur_target, cur_args)) = read_shortcut_target_args(lnk_path) {
        if cur_target.eq_ignore_ascii_case(target) && cur_args == args {
            return false; // Already accurate -> no disk write!
        }
    }
    write_shortcut_native(lnk_path, target, args, workdir, icon_path, 0)
}

const HOOKED_PROTOCOLS: [&str; 3] = [
    r"Software\Classes\kakaotalk\shell\open\command",
    r"Software\Classes\kakaoopen\shell\open\command",
    r"Software\Classes\kakaobzm\shell\open\command",
];

#[inline]
fn is_kakao_shortcut_target(target_path: &str) -> bool {
    let fname = Path::new(target_path.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    fname.eq_ignore_ascii_case("kakaotalkui.exe") || fname.eq_ignore_ascii_case("kakaotalk.exe")
}

#[inline]
fn is_kakaolight_shortcut_target(target_path: &str) -> bool {
    let fname = Path::new(target_path.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    fname.eq_ignore_ascii_case("kakaolight.exe")
}

fn taskbar_pinned_dir(roaming: &Path) -> PathBuf {
    roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
}

fn repair_hooks(self_exe: &Path, base_dir: &Path, kakao_root: &Path, kakao_exe: &Path) -> bool {
    let self_str = self_exe.to_string_lossy();
    let run_val = format!("\"{}\" -bystartup", self_str);
    let proto_val = format!("\"{}\" \"%1\"", self_str);
    let mut changed = false;

    if reg_read_sz(r"Software\Microsoft\Windows\CurrentVersion\Run", "Talk").as_deref() != Some(run_val.as_str()) {
        if reg_write_sz(r"Software\Microsoft\Windows\CurrentVersion\Run", "Talk", &run_val) {
            changed = true;
        }
    }
    for proto in &HOOKED_PROTOCOLS {
        if reg_read_sz(proto, "").as_deref() != Some(proto_val.as_str()) {
            if reg_write_sz(proto, "", &proto_val) {
                changed = true;
            }
        }
    }

    let icon_path = kakao_exe.to_string_lossy().into_owned();
    let wd = kakao_root.to_string_lossy().into_owned();
    if let Some(roaming) = env::var_os("APPDATA").map(PathBuf::from) {
        let start_dir = roaming.join(r"Microsoft\Windows\Start Menu\Programs");
        for name in ["카카오톡.lnk", "KakaoTalk.lnk"] {
            let main_lnk = start_dir.join(name);
            if ensure_shortcut(&main_lnk, &self_str, "", &wd, &icon_path, false) {
                changed = true;
            }
        }
        let wv_lnk = start_dir.join("카카오톡 (WebView2 포함).lnk");
        if ensure_shortcut(&wv_lnk, &self_str, "--with-webview", &wd, &icon_path, true) {
            changed = true;
        }
        // Also hook pinned Taskbar shortcuts (e.g. when user pinned running KakaoTalkUI.exe to Taskbar)
        // so clicking the pinned taskbar icon while hidden wakes KakaoTalk in <2ms!
        let tb_dir = taskbar_pinned_dir(&roaming);
        if let Ok(entries) = fs::read_dir(&tb_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                    if let Some((cur_target, cur_args)) = read_shortcut_target_args(&p) {
                        if is_kakao_shortcut_target(&cur_target) && cur_args.trim().is_empty() {
                            if ensure_shortcut(&p, &self_str, "", &wd, &icon_path, false) {
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }
    if let Some(prof) = env::var_os("USERPROFILE").map(PathBuf::from) {
        for name in ["카카오톡.lnk", "KakaoTalk.lnk"] {
            let desk_lnk = prof.join("Desktop").join(name);
            if ensure_shortcut(&desk_lnk, &self_str, "", &wd, &icon_path, false) {
                changed = true;
            }
        }
    }

    if changed {
        log_line(base_dir, "Repaired launch hooks (Run/3 Protocols/Shortcuts via native COM) -> KakaoLight v2");
    }
    changed
}

fn uninstall_hooks(base_dir: &Path, kakao_root: &Path, kakao_exe: &Path) {
    let k_str = kakao_exe.to_string_lossy();
    let run_val = format!("\"{}\" -bystartup", k_str);
    let proto_val = format!("\"{}\" \"%1\"", k_str);
    let _ = reg_write_sz(r"Software\Microsoft\Windows\CurrentVersion\Run", "Talk", &run_val);
    for proto in &HOOKED_PROTOCOLS {
        let _ = reg_write_sz(proto, "", &proto_val);
    }

    let wd = kakao_root.to_string_lossy().into_owned();
    if let Some(roaming) = env::var_os("APPDATA").map(PathBuf::from) {
        let start_dir = roaming.join(r"Microsoft\Windows\Start Menu\Programs");
        for name in ["카카오톡.lnk", "KakaoTalk.lnk"] {
            let main_lnk = start_dir.join(name);
            if main_lnk.exists() {
                let _ = write_shortcut_native(&main_lnk, &k_str, "", &wd, &k_str, 0);
            }
        }
        let _ = fs::remove_file(start_dir.join("카카오톡 (WebView2 포함).lnk"));
        let tb_dir = taskbar_pinned_dir(&roaming);
        if let Ok(entries) = fs::read_dir(&tb_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                    if let Some((cur_target, cur_args)) = read_shortcut_target_args(&p) {
                        if is_kakaolight_shortcut_target(&cur_target) && cur_args.trim().is_empty() {
                            let _ = write_shortcut_native(&p, &k_str, "", &wd, &k_str, 0);
                        }
                    }
                }
            }
        }
    }
    if let Some(prof) = env::var_os("USERPROFILE").map(PathBuf::from) {
        for name in ["카카오톡.lnk", "KakaoTalk.lnk"] {
            let desk_lnk = prof.join("Desktop").join(name);
            if desk_lnk.exists() {
                let _ = write_shortcut_native(&desk_lnk, &k_str, "", &wd, &k_str, 0);
            }
        }
    }
    let _ = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", "KakaoLightAutoRepair", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    log_line(base_dir, "Uninstalled KakaoLight hooks -> restored original KakaoTalkUI.exe");
}

// ============================================================================
// Argument Whitelist Validation (Blocks arbitrary CLI injection via URLs)
// ============================================================================
fn is_safe_forward_arg(arg: &str) -> bool {
    if arg.is_empty() || arg.len() > 2048 || arg.contains('\0') || arg.contains('\r') || arg.contains('\n') {
        return false;
    }
    let lower = arg.to_ascii_lowercase();
    if matches!(lower.as_str(), "-bystartup" | "-silent" | "-minimized" | "/bystartup") {
        return true;
    }
    if lower.starts_with("kakaotalk://") || lower.starts_with("kakaoopen://") || lower.starts_with("kakaobzm://") {
        return true;
    }
    false
}

// ============================================================================
// Process & Window Enumeration
// ============================================================================
fn list_processes_by_name(target_lower: &str) -> Vec<(DWORD, DWORD)> {
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == (-1isize as HANDLE) || snap.is_null() {
            return out;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as DWORD;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let name = from_wide_nul(&pe.sz_exe_file).to_ascii_lowercase();
                if name == target_lower {
                    out.push((pe.th32_process_id, pe.th32_parent_process_id));
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

fn find_descendant_wv2_pids(root_pid: DWORD) -> Vec<DWORD> {
    let wvs = list_processes_by_name("msedgewebview2.exe");
    let mut result = Vec::new();
    let mut frontier = vec![root_pid];
    for _ in 0..3 {
        let mut next = Vec::new();
        for &(pid, ppid) in &wvs {
            if frontier.contains(&ppid) && !result.contains(&pid) {
                result.push(pid);
                next.push(pid);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    result
}

/// Zero-page-fault PID watcher using psapi!EnumProcesses (8 KB stack buffer, ~15us/poll).
/// Replaces repeated CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS) calls in the hot watcher
/// loop (which allocated/mapped ~1-2 MB per poll and caused ~550 page faults/sec while idle!).
/// Only queries QueryFullProcessImageNameW for brand-new PIDs not seen on the previous tick.
struct FastPidWatcher {
    known_pids: HashSet<DWORD>,
    cur_pids: HashSet<DWORD>,
    kakao_pids: Vec<DWORD>,
    initialized: bool,
}

impl FastPidWatcher {
    fn new() -> Self {
        Self {
            known_pids: HashSet::with_capacity(512),
            cur_pids: HashSet::with_capacity(512),
            kakao_pids: Vec::with_capacity(4),
            initialized: false,
        }
    }

    fn reset(&mut self) {
        self.known_pids.clear();
        self.cur_pids.clear();
        self.kakao_pids.clear();
        self.initialized = false;
    }

    fn poll_kakao_pids(&mut self) -> &[DWORD] {
        let mut buf = [0u32; 2048];
        let mut needed: DWORD = 0;
        let ok = unsafe {
            EnumProcesses(
                buf.as_mut_ptr(),
                (buf.len() * std::mem::size_of::<DWORD>()) as DWORD,
                &mut needed,
            ) != 0
        };
        if !ok {
            self.kakao_pids.clear();
            for (p, _) in list_processes_by_name("kakaotalkui.exe") {
                self.kakao_pids.push(p);
            }
            return &self.kakao_pids;
        }
        let count = ((needed as usize) / std::mem::size_of::<DWORD>()).min(buf.len());
        let slice = &buf[..count];
        self.cur_pids.clear();

        if !self.initialized {
            self.known_pids.clear();
            self.kakao_pids.clear();
            for &p in slice {
                if p == 0 {
                    continue;
                }
                self.cur_pids.insert(p);
                if self.known_pids.insert(p) && game_guard::process_exe_basename_lower(p) == "kakaotalkui.exe" {
                    self.kakao_pids.push(p);
                }
            }
            self.initialized = true;
            return &self.kakao_pids;
        }

        for &p in slice {
            if p == 0 {
                continue;
            }
            self.cur_pids.insert(p);
            if !self.known_pids.contains(&p) {
                self.known_pids.insert(p);
                if game_guard::process_exe_basename_lower(p) == "kakaotalkui.exe" && !self.kakao_pids.contains(&p) {
                    self.kakao_pids.push(p);
                }
            }
        }
        let cur = &self.cur_pids;
        self.known_pids.retain(|p| cur.contains(p));
        self.kakao_pids.retain(|p| cur.contains(p));
        &self.kakao_pids
    }
}

struct WindowScan {
    pid: DWORD,
    any_active_visible: bool,
    exact_main_hwnd: Option<HWND>,
    prefix_main_hwnd: Option<HWND>,
    qt_tray_hwnd: Option<HWND>,
    loading_toast_hwnd: Option<HWND>,
    all_hwnds: Vec<HWND>,
    z_counter: usize,
    visible_user_windows: Vec<(HWND, usize)>,
    hidden_iconic_windows: Vec<HWND>,
}

fn is_exact_main_title(ttl: &str) -> bool {
    ttl == "카카오톡" || ttl == "KakaoTalk"
}

fn is_prefix_main_title(ttl: &str) -> bool {
    ttl.starts_with("카카오톡 ") || ttl.starts_with("카카오톡(")
        || ttl.starts_with("KakaoTalk ") || ttl.starts_with("KakaoTalk(")
}

extern "system" fn enum_win_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let scan = &mut *(lparam as *mut WindowScan);
        let z = scan.z_counter;
        scan.z_counter += 1;

        let mut pid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != scan.pid {
            return 1;
        }
        scan.all_hwnds.push(hwnd);

        let mut cls_buf = [0u16; 128];
        let clen = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 128);
        let cls = if clen > 0 { from_wide_nul(&cls_buf[..clen as usize]) } else { String::new() };
        if cls.contains("TrayIconMessageWindowClass") {
            scan.qt_tray_hwnd = Some(hwnd);
            return 1;
        }
        if !cls.contains("QWindow") {
            return 1;
        }
        let mut ttl_buf = [0u16; 128];
        let tlen = GetWindowTextW(hwnd, ttl_buf.as_mut_ptr(), 128);
        let ttl = if tlen > 0 { from_wide_nul(&ttl_buf[..tlen as usize]) } else { String::new() };

        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let has_rect = GetWindowRect(hwnd, &mut r) != 0;
        let w = if has_rect { r.right - r.left } else { 0 };
        let h = if has_rect { r.bottom - r.top } else { 0 };

        if is_exact_main_title(&ttl) && (w > 200 && h > 300 || scan.exact_main_hwnd.is_none()) {
            scan.exact_main_hwnd = Some(hwnd);
        } else if is_prefix_main_title(&ttl) && (w > 200 && h > 300 || scan.prefix_main_hwnd.is_none()) {
            scan.prefix_main_hwnd = Some(hwnd);
        }

        let vis = IsWindowVisible(hwnd) != 0;
        let iconic = IsIconic(hwnd) != 0;
        if vis
            && !iconic
            && scan.loading_toast_hwnd.is_none()
            && cls.contains("QWindowToolSaveBits")
            && ttl == "KakaoTalkUI"
            && (120..=700).contains(&w)
            && (20..=120).contains(&h)
        {
            scan.loading_toast_hwnd = Some(hwnd);
        }
        if vis && !iconic && w > 180 && h > 150 {
            scan.any_active_visible = true;
            let style = GetWindowLongW(hwnd, GWL_STYLE) as DWORD;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
            let is_main_candidate = is_exact_main_title(&ttl) || is_prefix_main_title(&ttl);
            if cls.contains("QWindowIcon")
                && (ex & WS_EX_TOOLWINDOW) == 0
                && ((style & WS_CAPTION) != 0 || is_main_candidate)
                && !ttl.is_empty()
                && ttl != "KakaoTalkUI"
                && w >= 220
                && h >= 200
            {
                scan.visible_user_windows.push((hwnd, z));
            }
        } else if iconic {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as DWORD;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
            let is_our_cloaked = vis && (ex & STASHED_CHAT_EX_MASK) == STASHED_CHAT_EX_MASK;
            let is_legacy_hidden = !vis && (ex & WS_EX_TOOLWINDOW) == 0;
            if (is_our_cloaked || is_legacy_hidden)
                && cls.contains("QWindowIcon")
                && (style & WS_CAPTION) != 0
                && !ttl.is_empty()
                && ttl != "KakaoTalkUI"
            {
                scan.hidden_iconic_windows.push(hwnd);
            }
        }
        1
    }
}

fn scan_kakao_windows(pid: DWORD) -> WindowScan {
    let mut scan = WindowScan {
        pid,
        any_active_visible: false,
        exact_main_hwnd: None,
        prefix_main_hwnd: None,
        qt_tray_hwnd: None,
        loading_toast_hwnd: None,
        all_hwnds: Vec::new(),
        z_counter: 0,
        visible_user_windows: Vec::new(),
        hidden_iconic_windows: Vec::new(),
    };
    unsafe {
        EnumWindows(enum_win_cb, &mut scan as *mut WindowScan as LPARAM);
    }
    scan
}

impl WindowScan {
    fn main_hwnd(&self) -> Option<HWND> {
        self.exact_main_hwnd.or(self.prefix_main_hwnd)
    }

    fn visible_chats(&self) -> Vec<HWND> {
        let mh = self.main_hwnd();
        self.visible_user_windows
            .iter()
            .filter_map(|&(h, _)| if Some(h) != mh { Some(h) } else { None })
            .collect()
    }

    fn hidden_iconic_chats(&self) -> Vec<HWND> {
        let mh = self.main_hwnd();
        self.hidden_iconic_windows
            .iter()
            .copied()
            .filter(|&h| Some(h) != mh)
            .collect()
    }

    fn main_is_above_chats(&self) -> bool {
        let mh = match self.main_hwnd() {
            Some(h) => h,
            None => return false,
        };
        let main_z = self.visible_user_windows.iter().find(|&&(h, _)| h == mh).map(|&(_, z)| z);
        let first_chat_z = self.visible_user_windows.iter().find(|&&(h, _)| h != mh).map(|&(_, z)| z);
        match (main_z, first_chat_z) {
            (Some(mz), Some(cz)) => mz < cz,
            (Some(_), None) => true,
            _ => false,
        }
    }
}

fn set_eco_qos(pid: DWORD, enable: bool) {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if !h.is_null() {
            let state = PROCESS_POWER_THROTTLING_STATE {
                version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                state_mask: if enable { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
            };
            SetProcessInformation(
                h,
                PROCESS_POWER_THROTTLING,
                &state as *const _ as *const c_void,
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as DWORD,
            );
            CloseHandle(h);
        }
    }
}

fn trim_working_set(pid: DWORD) {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
        if !h.is_null() {
            EmptyWorkingSet(h);
            CloseHandle(h);
        }
    }
}

fn trim_self() {
    unsafe {
        EmptyWorkingSet(GetCurrentProcess());
    }
}

fn clean_webview2_bloat_dirs(base_dir: &Path) {
    let local_app = match env::var_os("LOCALAPPDATA") {
        Some(v) => PathBuf::from(v),
        None => return,
    };
    let users_dir = local_app.join(r"Kakao\Talk\users");
    let entries = match fs::read_dir(&users_dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let targets = ["Subresource Filter", "component_crx_cache", "Speech Recognition", "hyphen-data"];
    for entry in entries.flatten() {
        let eb = entry.path().join(r"wv\EBWebView");
        if eb.is_dir() {
            for t in &targets {
                let p = eb.join(t);
                if p.is_dir() && fs::remove_dir_all(&p).is_ok() {
                    log_line(base_dir, &format!("Cleaned WebView2 bloat dir: {}", p.display()));
                }
            }
        }
    }
}

// Graceful SQLCipher WAL-safe shutdown: WM_CLOSE -> wait 4s -> TerminateProcess fallback + settle
fn stop_existing_kakao_gracefully(base_dir: &Path) {
    let mut stopped_any = false;
    for (pid, _) in list_processes_by_name("kakaotalkui.exe") {
        stopped_any = true;
        let scan = scan_kakao_windows(pid);
        for hwnd in &scan.all_hwnds {
            unsafe {
                PostMessageW(*hwnd, WM_CLOSE, 0, 0);
            }
        }
        unsafe {
            let h = OpenProcess(SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                let wr = WaitForSingleObject(h, 4000);
                if wr != WAIT_OBJECT_0 {
                    log_line(base_dir, &format!("KakaoTalkUI (pid={}) did not exit within 4s after WM_CLOSE; terminating", pid));
                    for wv in find_descendant_wv2_pids(pid) {
                        let hw = OpenProcess(PROCESS_TERMINATE, 0, wv);
                        if !hw.is_null() {
                            TerminateProcess(hw, 0);
                            CloseHandle(hw);
                        }
                    }
                    TerminateProcess(h, 0);
                    WaitForSingleObject(h, 2500);
                } else {
                    log_line(base_dir, &format!("Gracefully closed KakaoTalkUI (pid={}) via WM_CLOSE", pid));
                }
                CloseHandle(h);
            }
        }
    }
    if stopped_any {
        // Brief settle window so SQLCipher WAL/SHM locks, single-instance mutex, and any
        // WER shutdown teardown finish cleanly before a replacement KakaoTalkUI spawns.
        let settle_start = Instant::now();
        thread::sleep(Duration::from_millis(450));
        while settle_start.elapsed() < Duration::from_millis(2000) {
            if list_processes_by_name("kakaotalkui.exe").is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

// Strict graceful-only close for opt-in legacy ExclusivePause mode:
// Sends WM_CLOSE ONLY to the tracked KakaoTalkUI PID and NEVER escalates to TerminateProcess.
fn stop_tracked_kakao_wm_close_only(base_dir: &Path, target_pid: DWORD) -> bool {
    if target_pid == 0 {
        return false;
    }
    let scan = scan_kakao_windows(target_pid);
    if scan.all_hwnds.is_empty() {
        return false;
    }
    for hwnd in &scan.all_hwnds {
        unsafe {
            PostMessageW(*hwnd, WM_CLOSE, 0, 0);
        }
    }
    let exited = unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, target_pid);
        if h.is_null() {
            return false;
        }
        let wr = WaitForSingleObject(h, 4000);
        CloseHandle(h);
        wr == WAIT_OBJECT_0
    };
    if exited {
        log_line(base_dir, &format!("Gracefully closed tracked KakaoTalkUI (pid={}) via WM_CLOSE", target_pid));
        thread::sleep(Duration::from_millis(450));
        true
    } else {
        log_line(
            base_dir,
            &format!("Tracked KakaoTalkUI (pid={}) did not exit within 4s after WM_CLOSE; aborting pause without TerminateProcess", target_pid),
        );
        false
    }
}

// ============================================================================
// Semi-In-App Bottom Banner Cover v2.1 (WS_CHILD locked to parent + Dedicated UI Thread!)
// - Dedicated Normal-priority UI thread (zero file/reg/sleep I/O -> no cross-process input stall)
// - WS_CHILD parented to KakaoTalk QWindow: 100% frame-locked 0-lag movement, native Z-order & animations
// - Zero RefCell on UI thread (Copy Cell state + re-entrancy guard -> eliminates 0xc0000409 panic)
// - Native bottom/side resize-edge forwarding from inside cover strip
// - Watcher-side single-BitBlt sidebar probe (~15x less DWM readback than 1.2s x6 GetPixel)
// - Automatic fallback to owned WS_POPUP mode (or explicit config cover_mode="popup")
// ============================================================================
const CS_VREDRAW: UINT = 0x0001;
const CS_HREDRAW: UINT = 0x0002;
const WM_DESTROY: UINT = 0x0002;

struct CoverShared {
    kakao_pid: DWORD,
    banner_dip: u32,
    sidebar_dip: u32,
    exclude_from_capture: bool,
    prefer_child: bool,
    block_webview2: bool,
    crop_ghost_resize: bool,
    enabled: AtomicBool,
    crop_mode: AtomicBool,
    main_curtain_active: AtomicBool,
    crop_active: AtomicBool,
    crop_rgn_left: AtomicI32,
    crop_rgn_top: AtomicI32,
    crop_rgn_right: AtomicI32,
    crop_rgn_bottom: AtomicI32,
    crop_corner_d: AtomicI32,
    crop_border_mode: AtomicI32, // 1=dwm_margins, 2=ncrp_disabled
    crop_ad_collapsed: AtomicBool,
    suppress_initial_show: AtomicBool,
    solo_chat_on_notify: AtomicBool,
    minimize_to_tray: AtomicBool,
    disable_window_animations: AtomicBool,
    qt_needs_sync: AtomicBool,
    self_hiding_until_ms: AtomicU64,
    self_restoring_until_ms: AtomicU64,
    allow_main_until_ms: AtomicU64,
    woken_chat_hwnd: AtomicUsize,
    has_stashed_chats: AtomicBool,
    stashed_hwnds: Mutex<Vec<usize>>,
    solo_suppressed_count: AtomicUsize,
    owner_hwnd: AtomicUsize,
    logged_in: AtomicBool,
    dark_mode: AtomicBool,
    has_sidebar: AtomicBool,
    probe_requested: AtomicBool,
    cover_ready: AtomicBool,
    actual_child_mode: AtomicBool,
    ctrl_hwnd: AtomicUsize,
    wake_event: AtomicUsize,
    ready_event: AtomicUsize,
}

impl CoverShared {
    fn sync_stashed_hwnds(&self, list: &[HWND]) {
        if let Ok(mut g) = self.stashed_hwnds.lock() {
            g.clear();
            for &h in list {
                if !h.is_null() {
                    let v = h as usize;
                    if !g.contains(&v) {
                        g.push(v);
                    }
                }
            }
            self.has_stashed_chats.store(!g.is_empty(), Ordering::Release);
        }
    }

    fn unregister_stashed_hwnd(&self, h: HWND) -> bool {
        if h.is_null() || !self.has_stashed_chats.load(Ordering::Acquire) {
            return false;
        }
        if let Ok(mut g) = self.stashed_hwnds.lock() {
            let v = h as usize;
            let before = g.len();
            g.retain(|&x| x != v);
            self.has_stashed_chats.store(!g.is_empty(), Ordering::Release);
            return g.len() != before;
        }
        false
    }

    fn is_tracked_stashed_hwnd(&self, h: HWND) -> bool {
        if h.is_null() || !self.has_stashed_chats.load(Ordering::Acquire) {
            return false;
        }
        let v = h as usize;
        self.stashed_hwnds.lock().map(|g| g.contains(&v)).unwrap_or(false)
    }
}

#[derive(Clone, Copy)]
struct CoverUiState {
    owner_hwnd: HWND,
    cover_hwnd: HWND,
    ctrl_hwnd: HWND,
    is_child: bool,
    cover_is_grip: bool,
    visible: bool,
    dark_mode: bool,
    topmost: bool,
    zoomed: bool,
    sidebar_px: i32,
    scale_x1000: i32,
    last_client_w: i32,
    last_client_h: i32,
    last_dpi: UINT,
    last_rect: RECT,
    grip_in: RECT,
    in_sync: bool,
    sync_pending: bool,
    in_movesize: bool,
    main_was_hidden: bool,
    main_auto_shown_ms: u64,
    last_chat_shown_ms: u64,
    last_chat_hwnd: HWND,
    suppress_main_until_ms: u64,
    // Main-window bottom ad crop mode state
    crop_active: bool,
    crop_border_mode: u8, // 0=unknown, 1=dwm_margins(40), 2=ncrp_disabled(2)
    crop_ad_hwnd: HWND,
    crop_measured_ad_h: i32,
    crop_measured_in_client_pad: i32,
    crop_measured_dpi: UINT,
    crop_applied_w: i32,
    crop_applied_h: i32,
    crop_applied_rgn: RECT,
    crop_applied_dpi: UINT,
    crop_applied_zoomed: bool,
    crop_recheck_count: u8,
    crop_last_ad_scan_ms: u64,
}

impl Default for CoverUiState {
    fn default() -> Self {
        Self {
            owner_hwnd: ptr::null_mut(),
            cover_hwnd: ptr::null_mut(),
            ctrl_hwnd: ptr::null_mut(),
            is_child: false,
            cover_is_grip: false,
            visible: false,
            dark_mode: true,
            topmost: false,
            zoomed: false,
            sidebar_px: 119,
            scale_x1000: 1000,
            last_client_w: 0,
            last_client_h: 0,
            last_dpi: 0,
            last_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            grip_in: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            in_sync: false,
            sync_pending: false,
            in_movesize: false,
            main_was_hidden: true,
            main_auto_shown_ms: 0,
            last_chat_shown_ms: 0,
            last_chat_hwnd: ptr::null_mut(),
            suppress_main_until_ms: 0,
            crop_active: false,
            crop_border_mode: 0,
            crop_ad_hwnd: ptr::null_mut(),
            crop_measured_ad_h: 0,
            crop_measured_in_client_pad: 0,
            crop_measured_dpi: 0,
            crop_applied_w: 0,
            crop_applied_h: 0,
            crop_applied_rgn: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            crop_applied_dpi: 0,
            crop_applied_zoomed: false,
            crop_recheck_count: 0,
            crop_last_ad_scan_ms: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct GhostResizeState {
    ghost_hwnd: HWND,
    active: bool,
    committing: bool,
    ht: isize,
    start_pt: POINT,
    start_vis: RECT,
    last_vis: RECT,
    last_win: RECT,
    nc_left: i32,
    nc_top: i32,
    nc_right: i32,
    extra_bottom: i32,
    min_vis_w: i32,
    min_vis_h: i32,
    corner_d: i32,
    border_px: i32,
}

impl Default for GhostResizeState {
    fn default() -> Self {
        let z = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        Self {
            ghost_hwnd: ptr::null_mut(),
            active: false,
            committing: false,
            ht: HTCLIENT,
            start_pt: POINT { x: 0, y: 0 },
            start_vis: z,
            last_vis: z,
            last_win: z,
            nc_left: 0,
            nc_top: 0,
            nc_right: 0,
            extra_bottom: 0,
            min_vis_w: 360,
            min_vis_h: 480,
            corner_d: 16,
            border_px: 2,
        }
    }
}

thread_local! {
    static COVER_UI: Cell<CoverUiState> = Cell::new(CoverUiState::default());
    static COVER_SHARED_PTR: Cell<*const CoverShared> = Cell::new(ptr::null());
    static GHOST_RESIZE: Cell<GhostResizeState> = Cell::new(GhostResizeState::default());
}

fn cover_shared_ref<'a>() -> Option<&'a CoverShared> {
    let p = COVER_SHARED_PTR.with(|c| c.get());
    if p.is_null() { None } else { Some(unsafe { &*p }) }
}

fn signal_watcher_wake(shared: &CoverShared) {
    let h = shared.wake_event.load(Ordering::Acquire) as HANDLE;
    if !h.is_null() {
        unsafe { SetEvent(h); }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> DWORD {
    (r as DWORD) | ((g as DWORD) << 8) | ((b as DWORD) << 16)
}

fn rgb_l1_dist_bgra(c1: u32, c2: u32) -> i32 {
    let b1 = (c1 & 0xFF) as i32;
    let g1 = ((c1 >> 8) & 0xFF) as i32;
    let r1 = ((c1 >> 16) & 0xFF) as i32;
    let b2 = (c2 & 0xFF) as i32;
    let g2 = ((c2 >> 8) & 0xFF) as i32;
    let r2 = ((c2 >> 16) & 0xFF) as i32;
    (r1 - r2).abs() + (g1 - g2).abs() + (b1 - b2).abs()
}

// Single-BitBlt sidebar distinction probe (runs on watcher thread ONLY!).
// Lock Mode / QR / Login screens have NO 68 DIP left sidebar -> uniform color across sidebar boundary.
// Uses actual client-rect screen coordinates (immune to DWMNCRP_DISABLED frame-bound differences)
// and WindowFromPoint occlusion filtering so overlapping popups/off-screen edges never trigger false clears!
fn probe_foreground_has_sidebar(owner: HWND, banner_dip: u32, sidebar_dip: u32) -> Option<bool> {
    unsafe {
        if owner.is_null() || IsWindow(owner) == 0 || IsWindowVisible(owner) == 0 || IsIconic(owner) != 0 {
            return None;
        }
        if GetForegroundWindow() != owner {
            return None;
        }
        let mut crc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetClientRect(owner, &mut crc) == 0 || crc.right < 100 || crc.bottom < 200 {
            return None;
        }
        let mut pt0 = POINT { x: 0, y: 0 };
        let mut pt1 = POINT { x: crc.right, y: crc.bottom };
        if ClientToScreen(owner, &mut pt0) == 0 || ClientToScreen(owner, &mut pt1) == 0 {
            return None;
        }
        let dpi = GetDpiForWindow(owner);
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        let sep_h = (scale * 1.5).round().max(1.0) as i32;
        let banner_h = (banner_dip as f64 * scale).round() as i32 + sep_h;
        let side_px = (sidebar_dip as f64 * scale).round() as i32;
        let target_top = pt1.y - banner_h;

        // Sample pure background margins on both sides of the 68 DIP sidebar seam (avoids icons & avatars)
        let x_side = pt0.x + (4.0 * scale).round().max(2.0) as i32;
        let x_main = pt0.x + side_px + (2.0 * scale).round().max(2.0) as i32;
        let raw_ys = [
            pt0.y + (50.0 * scale).round() as i32,
            pt0.y + (140.0 * scale).round() as i32,
            pt0.y + (240.0 * scale).round() as i32,
            target_top - (20.0 * scale).round() as i32,
        ];
        let is_owner_hit = |x: i32, y: i32| -> bool {
            let hit = WindowFromPoint(POINT { x, y });
            !hit.is_null() && (hit == owner || GetParent(hit) == owner)
        };
        let mut ys = [0i32; 4];
        let mut y_count = 0usize;
        for &y in &raw_ys {
            if y > pt0.y + 24 && y < target_top - 6 && is_owner_hit(x_side, y) && is_owner_hit(x_main, y) {
                ys[y_count] = y;
                y_count += 1;
            }
        }
        if y_count < 2 || x_main <= x_side {
            return None;
        }
        let mut min_y = ys[0];
        let mut max_y = ys[0];
        for &y in &ys[1..y_count] {
            if y < min_y { min_y = y; }
            if y > max_y { max_y = y; }
        }
        let bw = x_main - x_side + 1;
        let bh = max_y - min_y + 1;
        if bw < 4 || bw > 512 || bh < 4 || bh > 4096 {
            return None;
        }

        let screen_dc = GetDC(ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(ptr::null_mut(), screen_dc);
            return None;
        }
        let bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as DWORD,
                bi_width: bw,
                bi_height: -bh, // top-down DIB
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let hbmp = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        let mut result = None;
        if !hbmp.is_null() && !bits.is_null() {
            let old = SelectObject(mem_dc, hbmp);
            if BitBlt(mem_dc, 0, 0, bw, bh, screen_dc, x_side, min_y, SRCCOPY) != 0 {
                let pixels = bits as *const u32;
                let dx = (x_main - x_side) as usize;
                let stride = bw as usize;
                let total = stride * (bh as usize);
                let mut distinct_pairs = 0;
                for &y in &ys[..y_count] {
                    let row = (y - min_y) as usize;
                    let idx1 = row * stride;
                    let idx2 = idx1 + dx;
                    if idx2 < total {
                        let c1 = *pixels.add(idx1);
                        let c2 = *pixels.add(idx2);
                        if rgb_l1_dist_bgra(c1, c2) >= 12 {
                            distinct_pairs += 1;
                        }
                    }
                }
                result = Some(distinct_pairs >= 2);
            }
            SelectObject(mem_dc, old);
            DeleteObject(hbmp);
        }
        DeleteDC(mem_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);
        result
    }
}

fn hit_test_grip_point_in(px: i32, py: i32, w: i32, h: i32, inner: RECT, scale: f64) -> isize {
    if w <= 0 || h <= 0 {
        return HTCLIENT;
    }
    let corner = (14.0 * scale).round().max(10.0) as i32;
    let c_l = inner.left + corner;
    let c_r = inner.right - corner;
    let c_t = inner.top + corner;
    let c_b = inner.bottom - corner;

    if py >= inner.bottom {
        if px <= c_l {
            HTBOTTOMLEFT
        } else if px >= c_r {
            HTBOTTOMRIGHT
        } else {
            HTBOTTOM
        }
    } else if py < inner.top {
        if px <= c_l {
            HTTOPLEFT
        } else if px >= c_r {
            HTTOPRIGHT
        } else {
            HTTOP
        }
    } else if px < inner.left {
        if py <= c_t {
            HTTOPLEFT
        } else if py >= c_b {
            HTBOTTOMLEFT
        } else {
            HTLEFT
        }
    } else if px >= inner.right {
        if py <= c_t {
            HTTOPRIGHT
        } else if py >= c_b {
            HTBOTTOMRIGHT
        } else {
            HTRIGHT
        }
    } else {
        HTCLIENT
    }
}

fn hit_test_cover_resize_edge(hwnd: HWND, st: CoverUiState) -> isize {
    if (!st.is_child && !st.cover_is_grip) || st.zoomed {
        return HTCLIENT;
    }
    unsafe {
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetClientRect(hwnd, &mut rc) == 0 {
            return HTCLIENT;
        }
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) == 0 || ScreenToClient(hwnd, &mut pt) == 0 {
            return HTCLIENT;
        }
        let w = rc.right;
        let h = rc.bottom;
        let scale = (st.scale_x1000 as f64) / 1000.0;
        if st.cover_is_grip {
            return hit_test_grip_point_in(pt.x, pt.y, w, h, st.grip_in, scale);
        }
        let edge = (5.0 * scale).round().max(4.0) as i32;
        let corner = (12.0 * scale).round().max(8.0) as i32;
        if pt.y >= h - edge {
            if pt.x <= corner {
                HTBOTTOMLEFT
            } else if pt.x >= w - corner {
                HTBOTTOMRIGHT
            } else {
                HTBOTTOM
            }
        } else if pt.x <= edge {
            HTLEFT
        } else if pt.x >= w - edge {
            HTRIGHT
        } else {
            HTCLIENT
        }
    }
}

fn apply_bottom_rounded_rgn(hwnd: HWND, w: i32, h: i32, radius_px: i32, zoomed: bool) {
    unsafe {
        if zoomed {
            SetWindowRgn(hwnd, ptr::null_mut(), 0);
            return;
        }
        let r = radius_px.max(2).min(h / 2).min(w / 2);
        let rgn_round = CreateRoundRectRgn(0, 0, w + 1, h + 1, r * 2, r * 2);
        let rgn_top = CreateRectRgn(0, 0, w + 1, (h - r).max(1));
        let rgn_out = CreateRectRgn(0, 0, 1, 1);
        CombineRgn(rgn_out, rgn_round, rgn_top, RGN_OR);
        DeleteObject(rgn_round);
        DeleteObject(rgn_top);
        // redraw = 0 -> never triggers synchronous re-entrant WM_PAINT; caller invalidates cleanly
        if SetWindowRgn(hwnd, rgn_out, 0) == 0 {
            DeleteObject(rgn_out);
        }
    }
}

// ============================================================================
// Qt6 Main-Window Bottom Ad Crop Engine (cover_mode = "crop")
// - Finds & collapses WebView2 ad container (child OR owned Qt6 popup, MOMENT/AdFit)
// - NEVER strips WS_CAPTION|WS_THICKFRAME (preserves 100% native titlebar move,
//   resize borders, Qt6 DXGI SwapChain alignment, Aero Snap, and maximize!)
// - Tries DWMWA_BORDER_MARGINS (40) first, otherwise uses DWMWA_NCRENDERING_POLICY
//   (DWMNCRP_DISABLED) + client-aligned CreateRoundRectRgn (zero white top bar,
//   zero floating bottom border, zero ghost shadow, zero bottom white ad leak!)
// - Attaches a 100%-transparent hollow-frame owned WS_POPUP|WS_EX_LAYERED resize grip
//   (alpha=1, center + top-right buttons carved out via RGN_DIFF) covering both the outer
//   WS_THICKFRAME border and inner edge so all 8 resize edges & corners work with 0 flicker!
// - Fast-path GetWindowRgnBox verification + debounce recheck + watcher self-heal
//   guarantee Qt6 resize/show region resets never leave the bottom white banner exposed.
// ============================================================================
fn scale_dpi_i32(val: i32, from_dpi: UINT, to_dpi: UINT) -> i32 {
    if val <= 0 || from_dpi == 0 || to_dpi == 0 || from_dpi == to_dpi {
        return val;
    }
    (((val as i64) * (to_dpi as i64) + (from_dpi as i64) / 2) / (from_dpi as i64)) as i32
}

fn hwnd_class_name(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(h, buf.as_mut_ptr(), 128) };
    if len > 0 { from_wide_nul(&buf[..len as usize]) } else { String::new() }
}

fn hwnd_window_text(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 128) };
    if len > 0 { from_wide_nul(&buf[..len as usize]) } else { String::new() }
}

fn is_qt6_window_icon_class(cls: &str) -> bool {
    cls.starts_with("Qt6") && cls.ends_with("QWindowIcon")
}

fn set_dwm_border_margins(hwnd: HWND, left: i32, right: i32, top: i32, bottom: i32) -> bool {
    let clamp16 = |v: i32| v.clamp(0, i16::MAX as i32) as i16;
    let margins = if left > 0 && right > 0 && top > 0 && bottom > 0 {
        FRAME_MARGIN {
            left: clamp16(left),
            right: clamp16(right),
            top: clamp16(top),
            bottom: clamp16(bottom),
        }
    } else {
        FRAME_MARGIN { left: 0, right: 0, top: 0, bottom: 0 }
    };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_MARGINS,
            &margins as *const FRAME_MARGIN as *const c_void,
            std::mem::size_of::<FRAME_MARGIN>() as DWORD,
        ) >= 0
    }
}

fn set_dwm_corner_preference(hwnd: HWND, do_not_round: bool) -> bool {
    let pref = if do_not_round { DWMWCP_DONOTROUND } else { DWMWCP_DEFAULT };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as DWORD,
        ) >= 0
    }
}

fn set_dwm_border_hidden(hwnd: HWND, hidden: bool) -> bool {
    let color = if hidden { DWMWA_COLOR_NONE } else { DWMWA_COLOR_DEFAULT };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &color as *const DWORD as *const c_void,
            std::mem::size_of::<DWORD>() as DWORD,
        ) >= 0
    }
}

fn set_dwm_nc_rendering_disabled(hwnd: HWND, disabled: bool) -> bool {
    let policy = if disabled { DWMNCRP_DISABLED } else { DWMNCRP_USEWINDOWSTYLE };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as DWORD,
        ) >= 0
    }
}

fn ensure_dwm_frame_styles_intact(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return false;
    }
    unsafe {
        let cur = GetWindowLongW(hwnd, GWL_STYLE) as DWORD;
        if (cur & DWM_FRAME_WINDOW_STYLES) != DWM_FRAME_WINDOW_STYLES {
            let restored = cur | DWM_FRAME_WINDOW_STYLES;
            SetWindowLongW(hwnd, GWL_STYLE, restored as LONG);
            set_dwm_corner_preference(hwnd, false);
            set_dwm_border_hidden(hwnd, false);
            refresh_window_frame_crop(hwnd);
            return true;
        }
    }
    false
}

fn compute_crop_region_rect(
    main_w: i32,
    main_h: i32,
    nc_left: i32,
    nc_top: i32,
    nc_right: i32,
    client_bottom_in_win: i32,
    ad_crop_in_client: i32,
    border_mode: u8,
    zoomed: bool,
    dpi: UINT,
) -> Option<(RECT, i32)> {
    if main_w < 1 || main_h < 1 || ad_crop_in_client < 1 {
        return None;
    }
    let rgn_bottom = client_bottom_in_win - ad_crop_in_client;
    let total_cut = main_h - rgn_bottom;
    if rgn_bottom <= nc_top + 100 || total_cut < 1 || total_cut * 100 > main_h * 40 {
        return None;
    }
    let (rgn_left, rgn_top, rgn_right, corner_d) = if zoomed {
        (nc_left.max(0), nc_top.max(0), main_w - nc_right.max(0), 0)
    } else if border_mode == 2 {
        // Under DWMNCRP_DISABLED, clip strictly to the client rect (nc_left, nc_top, main_w - nc_right)
        // so Windows Aero Basic light/blue non-client borders never appear on top/left/right edges!
        // All 8 resize edges are handled seamlessly by the transparent hollow-frame owned WS_POPUP grip.
        (
            nc_left.max(0),
            nc_top.max(0),
            main_w - nc_right.max(0),
            scale_dpi_i32(16, 144, dpi),
        )
    } else {
        (0, 0, main_w, scale_dpi_i32(16, 144, dpi))
    };
    if rgn_right <= rgn_left || rgn_bottom <= rgn_top {
        return None;
    }
    Some((
        RECT {
            left: rgn_left,
            top: rgn_top,
            right: rgn_right,
            bottom: rgn_bottom,
        },
        corner_d,
    ))
}

fn apply_crop_rgn_rect(hwnd: HWND, rc: RECT, corner_d: i32, redraw: BOOL) -> bool {
    if hwnd.is_null()
        || rc.right <= rc.left
        || rc.bottom <= rc.top
        || unsafe { IsWindow(hwnd) == 0 }
    {
        return false;
    }
    unsafe {
        // GDI CreateRoundRectRgn produces (w-1)x(h-1) unless +1 is passed; CreateRectRgn is exact.
        let rgn = if corner_d > 0 {
            CreateRoundRectRgn(rc.left, rc.top, rc.right + 1, rc.bottom + 1, corner_d, corner_d)
        } else {
            CreateRectRgn(rc.left, rc.top, rc.right, rc.bottom)
        };
        if rgn.is_null() {
            return false;
        }
        if SetWindowRgn(hwnd, rgn, redraw) == 0 {
            DeleteObject(rgn);
            return false;
        }
        true
    }
}

fn read_client_insets_in_win(owner: HWND, main_rc: &RECT) -> (i32, i32, i32, i32, i32, i32, i32) {
    let main_w = main_rc.right - main_rc.left;
    let main_h = main_rc.bottom - main_rc.top;
    let mut crc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetClientRect(owner, &mut crc) != 0 } && crc.right > 0 && crc.bottom > 0 {
        let mut pt0 = POINT { x: 0, y: 0 };
        let mut pt1 = POINT { x: crc.right, y: crc.bottom };
        if unsafe { ClientToScreen(owner, &mut pt0) != 0 && ClientToScreen(owner, &mut pt1) != 0 } {
            let nc_left = (pt0.x - main_rc.left).max(0).min(48);
            let nc_top = (pt0.y - main_rc.top).max(0).min(48);
            let nc_right = (main_rc.right - pt1.x).max(0).min(48);
            let nc_bottom = (main_rc.bottom - pt1.y).max(0).min(48);
            let client_bottom_in_win = (pt1.y - main_rc.top).clamp(1, main_h);
            return (nc_left, nc_top, nc_right, nc_bottom, pt1.y, client_bottom_in_win, crc.right);
        }
    }
    (0, 0, 0, 0, main_rc.bottom, main_h, main_w)
}

// Compute screen bounds & local hollow-frame cutout for the owned WS_POPUP resize grip.
// Covers BOTH the entire invisible outer WS_THICKFRAME hit-test margin (win_rc.left..vis_l,
// vis_r..win_rc.right, win_rc.top..vis_t, plus below the cropped bottom) AND a thin 2-4 DIP
// inner edge so Windows 11 win32k NEVER leaks edge drags into the owner's flashing native resize!
fn compute_popup_grip_geometry(main_rc: RECT, target_rgn: RECT, scale: f64) -> (RECT, RECT, RECT) {
    let vis_l = main_rc.left + target_rgn.left;
    let vis_t = main_rc.top + target_rgn.top;
    let vis_r = main_rc.left + target_rgn.right;
    let vis_b = main_rc.top + target_rgn.bottom;

    let out_side = (7.0 * scale).round().max(6.0) as i32;
    let out_top = (5.0 * scale).round().max(4.0) as i32;
    let out_bot = (6.0 * scale).round().max(5.0) as i32;

    let pop = RECT {
        left: main_rc.left.min(vis_l - out_side),
        top: main_rc.top.min(vis_t - out_top),
        right: main_rc.right.max(vis_r + out_side),
        bottom: vis_b + out_bot,
    };
    let pw = (pop.right - pop.left).max(1);
    let ph = (pop.bottom - pop.top).max(1);

    let in_pad_l = (4.5 * scale).round().max(3.0) as i32;
    let in_pad_r = (3.0 * scale).round().max(2.0) as i32;
    let in_pad_t = (3.5 * scale).round().max(2.0) as i32;
    let in_pad_b = (5.0 * scale).round().max(4.0) as i32;

    let in_l = ((vis_l - pop.left) + in_pad_l).clamp(1, pw / 2);
    let in_t = ((vis_t - pop.top) + in_pad_t).clamp(1, ph / 2);
    let in_r = ((vis_r - pop.left) - in_pad_r).clamp(in_l, pw);
    let in_b = ((vis_b - pop.top) - in_pad_b).clamp(in_t, ph);
    let inner = RECT { left: in_l, top: in_t, right: in_r, bottom: in_b };

    // Carve out the top-right window control buttons (-, [], X) inside visible client area
    // while keeping the outer top/right margins above/outside the buttons active for resize!
    let btn_w = (105.0 * scale).round() as i32;
    let btn_h = (32.0 * scale).round() as i32;
    let vis_r_loc = (vis_r - pop.left).clamp(in_l, pw);
    let vis_t_loc = (vis_t - pop.top).clamp(0, in_b);
    let btn_guard = RECT {
        left: (vis_r_loc - btn_w).max(in_l),
        top: vis_t_loc,
        right: vis_r_loc,
        bottom: (vis_t_loc + btn_h).min(in_b),
    };
    (pop, inner, btn_guard)
}

fn apply_hollow_grip_rgn(hwnd: HWND, w: i32, h: i32, inner: RECT, btn_guard: RECT) {
    if hwnd.is_null() || w <= 0 || h <= 0 {
        return;
    }
    unsafe {
        let r_outer = CreateRectRgn(0, 0, w, h);
        if r_outer.is_null() {
            return;
        }
        let r_frame = CreateRectRgn(0, 0, 1, 1);
        if r_frame.is_null() {
            DeleteObject(r_outer);
            return;
        }
        let r_inner = CreateRectRgn(inner.left, inner.top, inner.right, inner.bottom);
        if !r_inner.is_null() {
            CombineRgn(r_frame, r_outer, r_inner, RGN_DIFF);
            DeleteObject(r_inner);
        } else {
            CombineRgn(r_frame, r_outer, ptr::null_mut(), 5);
        }
        DeleteObject(r_outer);

        if btn_guard.right > btn_guard.left && btn_guard.bottom > btn_guard.top {
            let r_btn = CreateRectRgn(btn_guard.left, btn_guard.top, btn_guard.right, btn_guard.bottom);
            if !r_btn.is_null() {
                CombineRgn(r_frame, r_frame, r_btn, RGN_DIFF);
                DeleteObject(r_btn);
            }
        }
        if SetWindowRgn(hwnd, r_frame, 0) == 0 {
            DeleteObject(r_frame);
        }
    }
}

fn ensure_crop_grip_window_ui(st: &mut CoverUiState, desired_owner: HWND, shared: &CoverShared) {
    let need_recreate = !st.cover_is_grip
        || st.owner_hwnd != desired_owner
        || (!st.cover_hwnd.is_null() && unsafe { IsWindow(st.cover_hwnd) == 0 })
        || (st.cover_hwnd.is_null() && !desired_owner.is_null());

    if !need_recreate {
        return;
    }

    detach_and_destroy_cover(st);
    st.owner_hwnd = desired_owner;
    if desired_owner.is_null() || unsafe { IsWindow(desired_owner) == 0 } {
        return;
    }

    let cls_name = to_wide("KakaoLightBannerCover");
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    // Owned WS_POPUP (NOT WS_CHILD) so the grip sits strictly above owner in Z-order and covers
    // owner's entire outer invisible WS_THICKFRAME border (left/right/top 12px) + cropped bottom!
    // Omit WS_EX_NOACTIVATE so clicking an edge activates our own thread for 100% reliable SetCapture.
    let pop = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            cls_name.as_ptr(),
            ptr::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            desired_owner,
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        )
    };
    if !pop.is_null() {
        unsafe {
            SetLayeredWindowAttributes(pop, 0, 1, LWA_ALPHA);
            if shared.exclude_from_capture {
                SetWindowDisplayAffinity(pop, WDA_EXCLUDEFROMCAPTURE);
            }
        }
        st.cover_hwnd = pop;
        st.is_child = false;
        st.cover_is_grip = true;
        st.visible = false;
        st.topmost = false;
        st.last_client_w = 0;
        st.last_client_h = 0;
        st.last_dpi = 0;
        st.last_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        st.grip_in = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        st.zoomed = false;
        COVER_UI.with(|c| c.set(*st));
    }
}

fn sync_crop_grip_ui(st: &mut CoverUiState, owner: HWND, shared: &CoverShared, main_rc: RECT, target_rgn: RECT, dpi: UINT, zoomed: bool) {
    if zoomed || (target_rgn.right - target_rgn.left) < 60 || (target_rgn.bottom - target_rgn.top) < 60 {
        if st.cover_is_grip && st.visible && !st.cover_hwnd.is_null() && unsafe { IsWindow(st.cover_hwnd) != 0 } {
            let g = st.cover_hwnd;
            st.visible = false;
            st.zoomed = zoomed;
            COVER_UI.with(|c| c.set(*st));
            unsafe { ShowWindow(g, SW_HIDE); }
        }
        return;
    }

    ensure_crop_grip_window_ui(st, owner, shared);
    let grip = st.cover_hwnd;
    if grip.is_null() || !st.cover_is_grip || unsafe { IsWindow(grip) == 0 } {
        return;
    }

    let owner_topmost = unsafe { (GetWindowLongW(owner, GWL_EXSTYLE) as DWORD & WS_EX_TOPMOST) != 0 };
    if owner_topmost != st.topmost {
        st.topmost = owner_topmost;
        COVER_UI.with(|c| c.set(*st));
        unsafe {
            SetWindowPos(
                grip,
                if owner_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    let (pop, inner, btn_guard) = compute_popup_grip_geometry(main_rc, target_rgn, scale);
    let pw = (pop.right - pop.left).max(1);
    let ph = (pop.bottom - pop.top).max(1);
    let prev_w = st.last_rect.right - st.last_rect.left;
    let prev_h = st.last_rect.bottom - st.last_rect.top;

    if st.visible
        && pop == st.last_rect
        && inner == st.grip_in
        && dpi == st.last_dpi
        && !st.zoomed
    {
        return;
    }

    let pure_move = st.visible
        && pw == prev_w
        && ph == prev_h
        && inner == st.grip_in
        && dpi == st.last_dpi
        && !st.zoomed;

    st.scale_x1000 = (scale * 1000.0).round() as i32;
    st.last_rect = pop;
    st.grip_in = inner;
    st.last_dpi = dpi;
    st.zoomed = false;
    st.visible = true;
    COVER_UI.with(|c| c.set(*st));

    if pure_move {
        unsafe {
            SetWindowPos(
                grip,
                ptr::null_mut(),
                pop.left,
                pop.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        return;
    }

    unsafe {
        SetWindowPos(
            grip,
            ptr::null_mut(),
            pop.left,
            pop.top,
            pw,
            ph,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    apply_hollow_grip_rgn(grip, pw, ph, inner, btn_guard);
    unsafe { InvalidateRect(grip, ptr::null(), 0); }
}

fn refresh_window_frame_crop(hwnd: HWND) {
    unsafe {
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

extern "system" fn collect_child_hwnds_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = unsafe { &mut *(lparam as *mut Vec<HWND>) };
    list.push(hwnd);
    1
}

fn enum_child_hwnds(parent: HWND) -> Vec<HWND> {
    let mut out = Vec::new();
    unsafe {
        EnumChildWindows(parent, collect_child_hwnds_cb, &mut out as *mut Vec<HWND> as LPARAM);
    }
    out
}

struct OwnedQtEnumCtx {
    pid: DWORD,
    owner: HWND,
    out: Vec<HWND>,
}

fn recover_collapsed_ad_rect(ad_win: HWND, rect: &mut RECT) -> bool {
    if rect.left != rect.right || rect.top != rect.bottom {
        return false;
    }
    let mut rgn_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetWindowRgnBox(ad_win, &mut rgn_rc) } <= 1 {
        return false;
    }
    rect.left += rgn_rc.left;
    rect.top += rgn_rc.top;
    rect.right += rgn_rc.right;
    rect.bottom += rgn_rc.bottom;
    true
}

extern "system" fn collect_owned_qt_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam as *mut OwnedQtEnumCtx);
        let mut wpid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut wpid);
        if wpid == ctx.pid && GetParent(hwnd) == ctx.owner {
            let cls = hwnd_class_name(hwnd);
            if is_qt6_window_icon_class(&cls) {
                if IsWindowVisible(hwnd) != 0 {
                    ctx.out.push(hwnd);
                } else if hwnd_window_text(hwnd) == "KakaoTalkUI" {
                    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    if GetWindowRect(hwnd, &mut rc) != 0 && recover_collapsed_ad_rect(hwnd, &mut rc) {
                        ctx.out.push(hwnd);
                    }
                }
            }
        }
        1
    }
}

fn belongs_to_main_window(main_hwnd: HWND, handle: HWND) -> bool {
    let mut cur = unsafe { GetParent(handle) };
    let mut depth = 0u8;
    while !cur.is_null() && depth < 16 {
        if cur == main_hwnd {
            return true;
        }
        cur = unsafe { GetParent(cur) };
        depth += 1;
    }
    false
}

fn is_ad_webview_title(ttl: &str) -> bool {
    ttl == "MOMENT 광고" || ttl == "AdFit NAS Advertisement"
}

fn has_ad_renderer_surface(hwnd: HWND) -> bool {
    for ch in enum_child_hwnds(hwnd) {
        if hwnd_window_text(ch) == "Chrome Legacy Window" || hwnd_class_name(ch) == "Intermediate D3D Window" {
            return true;
        }
    }
    false
}

fn find_qt6_ad_container(main_hwnd: HWND, kakao_pid: DWORD) -> Option<HWND> {
    let mut candidates = enum_child_hwnds(main_hwnd);
    let mut ctx = OwnedQtEnumCtx {
        pid: kakao_pid,
        owner: main_hwnd,
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(collect_owned_qt_cb, &mut ctx as *mut OwnedQtEnumCtx as LPARAM);
    }
    for owned in ctx.out {
        candidates.push(owned);
        candidates.extend(enum_child_hwnds(owned));
    }

    for h in candidates {
        if hwnd_class_name(h) != "Chrome_WidgetWin_1" || !is_ad_webview_title(&hwnd_window_text(h)) {
            continue;
        }
        if !has_ad_renderer_surface(h) {
            continue;
        }
        let chrome_host = unsafe { GetParent(h) };
        if chrome_host.is_null() || hwnd_class_name(chrome_host) != "Chrome_WidgetWin_0" {
            continue;
        }
        let mut ad_win = unsafe { GetParent(chrome_host) };
        if ad_win.is_null()
            || !is_qt6_window_icon_class(&hwnd_class_name(ad_win))
            || hwnd_window_text(ad_win) != "KakaoTalkUI"
        {
            continue;
        }
        // Walk up any nested "KakaoTalkUI" Qt wrapper popup owned by main_hwnd
        let mut depth = 0u8;
        while depth < 8 {
            let parent = unsafe { GetParent(ad_win) };
            if parent.is_null() || parent == main_hwnd {
                break;
            }
            if !is_qt6_window_icon_class(&hwnd_class_name(parent)) || hwnd_window_text(parent) != "KakaoTalkUI" {
                break;
            }
            ad_win = parent;
            depth += 1;
        }
        if belongs_to_main_window(main_hwnd, ad_win) {
            return Some(ad_win);
        }
    }
    None
}

fn measure_ad_container(main_rc: &RECT, client_bottom_screen: i32, ad_rc: &RECT) -> Option<(i32, i32)> {
    let main_w = main_rc.right - main_rc.left;
    let main_h = main_rc.bottom - main_rc.top;
    let ad_w = ad_rc.right - ad_rc.left;
    let ad_h = ad_rc.bottom - ad_rc.top;
    let bottom_inset = main_rc.bottom - ad_rc.bottom;
    let horiz_overlap = main_rc.right.min(ad_rc.right) - main_rc.left.max(ad_rc.left);
    if main_w < 1 || main_h < 1 || ad_w < 1 || ad_h < 1 {
        return None;
    }
    if ad_h >= main_h / 2 || bottom_inset < 0 || bottom_inset >= main_h / 3 {
        return None;
    }
    if horiz_overlap < main_w / 2 {
        return None;
    }
    let in_client_pad = (client_bottom_screen - ad_rc.bottom).max(0).min(ad_h / 2);
    Some((ad_h, in_client_pad))
}

fn collapse_ad_window(ad_win: HWND) {
    if ad_win.is_null() || unsafe { IsWindow(ad_win) == 0 } {
        return;
    }
    unsafe {
        ShowWindow(ad_win, SW_HIDE);
        if IsWindow(ad_win) != 0 {
            SetWindowPos(
                ad_win,
                ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn clear_main_crop_ui(st: &mut CoverUiState, shared: &CoverShared, restore_ad: bool) {
    cancel_ghost_resize_ui();
    let owner = st.owner_hwnd;
    let prev_border_mode = st.crop_border_mode;
    let was_active = st.crop_active || prev_border_mode != 0;
    let ad_hwnd = st.crop_ad_hwnd;

    if st.cover_is_grip && !st.cover_hwnd.is_null() {
        detach_and_destroy_cover(st);
    }

    st.crop_active = false;
    st.crop_border_mode = 0;
    st.crop_applied_w = 0;
    st.crop_applied_h = 0;
    st.crop_applied_rgn = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    st.crop_applied_dpi = 0;
    st.crop_applied_zoomed = false;
    st.crop_recheck_count = 0;
    st.in_movesize = false;
    shared.crop_active.store(false, Ordering::Release);
    shared.crop_rgn_left.store(0, Ordering::Release);
    shared.crop_rgn_top.store(0, Ordering::Release);
    shared.crop_rgn_right.store(0, Ordering::Release);
    shared.crop_rgn_bottom.store(0, Ordering::Release);
    shared.crop_corner_d.store(0, Ordering::Release);
    shared.crop_border_mode.store(0, Ordering::Release);

    if restore_ad {
        st.crop_ad_hwnd = ptr::null_mut();
        st.crop_measured_ad_h = 0;
        st.crop_measured_in_client_pad = 0;
        st.crop_measured_dpi = 0;
        shared.crop_ad_collapsed.store(false, Ordering::Release);
    }

    if !owner.is_null() && unsafe { IsWindow(owner) != 0 } {
        let style_repaired = ensure_dwm_frame_styles_intact(owner);
        if was_active || style_repaired {
            if !shared.main_curtain_active.load(Ordering::Acquire) {
                unsafe { SetWindowRgn(owner, ptr::null_mut(), 1); }
            }
            if prev_border_mode == 1 {
                set_dwm_border_margins(owner, 0, 0, 0, 0);
            }
            set_dwm_nc_rendering_disabled(owner, false);
            set_dwm_border_hidden(owner, false);
            set_dwm_corner_preference(owner, false);
            refresh_window_frame_crop(owner);
            unsafe {
                RedrawWindow(
                    owner,
                    ptr::null(),
                    ptr::null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_FRAME,
                );
            }
        }
    }

    if restore_ad && !ad_hwnd.is_null() && unsafe { IsWindow(ad_hwnd) != 0 } {
        unsafe { ShowWindow(ad_hwnd, SW_SHOWNA); }
    }

    COVER_UI.with(|c| c.set(*st));
}

fn sync_main_crop_ui(st: &mut CoverUiState, owner: HWND, shared: &CoverShared, force_geometry: bool) {
    if owner.is_null() || unsafe { IsWindow(owner) == 0 } {
        return;
    }
    // Never fight restore_windows_atomic while it holds the 0x0 curtain on main_h!
    if shared.main_curtain_active.load(Ordering::Acquire) {
        return;
    }

    // Self-heal if an older KakaoLight run left WS_CAPTION | WS_THICKFRAME stripped!
    let style_repaired = ensure_dwm_frame_styles_intact(owner);

    let mut main_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetWindowRect(owner, &mut main_rc) == 0 } {
        return;
    }
    let main_w = main_rc.right - main_rc.left;
    let main_h = main_rc.bottom - main_rc.top;
    if main_w < 1 || main_h < 1 {
        return;
    }

    let dpi = {
        let d = unsafe { GetDpiForWindow(owner) };
        if d > 0 { d } else { 96 }
    };
    let scale = dpi as f64 / 96.0;
    let zoomed = unsafe { IsZoomed(owner) != 0 };

    // Safeguard: never crop tiny/login/dialog windows
    let w_dip = main_w as f64 / scale;
    let h_dip = main_h as f64 / scale;
    if w_dip < 340.0 || h_dip < 480.0 {
        clear_main_crop_ui(st, shared, false);
        return;
    }

    let (nc_left, nc_top, nc_right, nc_bottom, client_bottom_screen, client_bottom_in_win, _client_w) =
        read_client_insets_in_win(owner, &main_rc);

    // Detect & collapse WebView2 ad container (skipped when block_webview2=true -> 0 overhead!)
    if !shared.block_webview2 {
        let cached_valid = !st.crop_ad_hwnd.is_null()
            && unsafe { IsWindow(st.crop_ad_hwnd) != 0 }
            && belongs_to_main_window(owner, st.crop_ad_hwnd);

        let now_ms = unsafe { GetTickCount64() };
        let ad_opt = if cached_valid {
            Some(st.crop_ad_hwnd)
        } else if force_geometry
            || (!shared.crop_ad_collapsed.load(Ordering::Acquire)
                && now_ms.saturating_sub(st.crop_last_ad_scan_ms) >= 500)
        {
            st.crop_last_ad_scan_ms = now_ms;
            find_qt6_ad_container(owner, shared.kakao_pid)
        } else {
            None
        };

        if let Some(ad_win) = ad_opt {
            st.crop_ad_hwnd = ad_win;
            let mut ad_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let mut measured_now = false;
            if unsafe { GetWindowRect(ad_win, &mut ad_rc) != 0 } {
                if st.crop_measured_ad_h == 0 {
                    let _ = recover_collapsed_ad_rect(ad_win, &mut ad_rc);
                }
                if let Some((ad_h, in_client_pad)) = measure_ad_container(&main_rc, client_bottom_screen, &ad_rc) {
                    st.crop_measured_ad_h = ad_h;
                    st.crop_measured_in_client_pad = in_client_pad;
                    st.crop_measured_dpi = dpi;
                    measured_now = true;
                }
            }
            if measured_now || unsafe { IsWindowVisible(ad_win) != 0 } {
                collapse_ad_window(ad_win);
            }
            shared.crop_ad_collapsed.store(true, Ordering::Release);
        }
    }

    let sep_h = (scale * 1.5).round().max(1.0) as i32;
    let ad_crop_in_client = if st.crop_measured_ad_h > 0 && st.crop_measured_dpi > 0 {
        let ad_h = scale_dpi_i32(st.crop_measured_ad_h, st.crop_measured_dpi, dpi);
        let pad = scale_dpi_i32(st.crop_measured_in_client_pad, st.crop_measured_dpi, dpi);
        ad_h + pad + sep_h
    } else {
        let banner_px = (shared.banner_dip as f64 * scale).round() as i32;
        banner_px + sep_h
    };
    let dwm_bottom_crop = ad_crop_in_client + nc_bottom;

    // Resolve border mode once (try 8-byte FRAME_MARGIN DWMWA_BORDER_MARGINS=40 first, else DWMNCRP_DISABLED=2).
    // Note: on Windows 11 Build 26200, cross-process attribute 40 returns E_ACCESSDENIED (0x80070005),
    // cleanly selecting DWMNCRP_DISABLED while keeping WS_CAPTION|WS_THICKFRAME 100% intact!
    let mut dwm_updated = false;
    if st.crop_border_mode == 0 {
        if set_dwm_border_margins(
            owner,
            nc_left.max(1),
            nc_right.max(1),
            nc_top.max(1),
            dwm_bottom_crop.max(1),
        ) {
            st.crop_border_mode = 1;
            dwm_updated = true;
        } else {
            set_dwm_border_hidden(owner, false);
            set_dwm_corner_preference(owner, false);
            let _ = set_dwm_nc_rendering_disabled(owner, true);
            st.crop_border_mode = 2;
            dwm_updated = true;
        }
    }

    let (target_rgn, corner_d) = match compute_crop_region_rect(
        main_w,
        main_h,
        nc_left,
        nc_top,
        nc_right,
        client_bottom_in_win,
        ad_crop_in_client,
        st.crop_border_mode,
        zoomed,
        dpi,
    ) {
        Some(v) => v,
        None => return,
    };

    // Verify actual OS window region box (~1us GDI call) so any Qt6/DWM resize/show reset
    // is caught and healed immediately even when main_w/main_h haven't changed!
    let mut rgn_mismatch = false;
    if st.crop_active {
        let mut cur_rgn = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let rtype = unsafe { GetWindowRgnBox(owner, &mut cur_rgn) };
        if rtype <= 1 || cur_rgn != target_rgn {
            rgn_mismatch = true;
        }
    }

    let size_or_state_changed = !st.crop_active
        || style_repaired
        || dwm_updated
        || st.crop_applied_w != main_w
        || st.crop_applied_h != main_h
        || st.crop_applied_rgn != target_rgn
        || st.crop_applied_dpi != dpi
        || st.crop_applied_zoomed != zoomed;

    let geometry_changed = size_or_state_changed || force_geometry || rgn_mismatch;

    // FAST PATH during pure drag/move (exact same size, region, DPI, zoomed state -> only move invisible grip!)
    if !geometry_changed {
        sync_crop_grip_ui(st, owner, shared, main_rc, target_rgn, dpi, zoomed);
        st.crop_recheck_count = 0;
        COVER_UI.with(|c| c.set(*st));
        return;
    }

    if !st.in_movesize {
        if st.crop_border_mode == 1 && size_or_state_changed {
            let _ = set_dwm_border_margins(
                owner,
                nc_left.max(1),
                nc_right.max(1),
                nc_top.max(1),
                dwm_bottom_crop.max(1),
            );
            refresh_window_frame_crop(owner);
        } else if st.crop_border_mode == 2 && (dwm_updated || style_repaired || rgn_mismatch) {
            // Ensure DWM NC rendering stays disabled (required so Qt6/DWM never discards SetWindowRgn!)
            let _ = set_dwm_nc_rendering_disabled(owner, true);
        }
    }

    // Ultra-low-latency region re-application: NEVER call synchronous cross-process
    // RedrawWindow(RDW_UPDATENOW | RDW_FRAME) here — that stalled the cover UI thread 5-15ms!
    if !shared.main_curtain_active.load(Ordering::Acquire) {
        if !apply_crop_rgn_rect(owner, target_rgn, corner_d, 1) {
            return;
        }
    }

    st.crop_active = true;
    st.crop_applied_w = main_w;
    st.crop_applied_h = main_h;
    st.crop_applied_rgn = target_rgn;
    st.crop_applied_dpi = dpi;
    st.crop_applied_zoomed = zoomed;

    shared.crop_rgn_left.store(target_rgn.left, Ordering::Release);
    shared.crop_rgn_top.store(target_rgn.top, Ordering::Release);
    shared.crop_rgn_right.store(target_rgn.right, Ordering::Release);
    shared.crop_rgn_bottom.store(target_rgn.bottom, Ordering::Release);
    shared.crop_corner_d.store(corner_d, Ordering::Release);
    shared.crop_border_mode.store(st.crop_border_mode as i32, Ordering::Release);
    shared.crop_active.store(true, Ordering::Release);
    shared.cover_ready.store(true, Ordering::Release);

    // During an active OS movesize loop, defer grip reposition & follow-up timers until MOVESIZEEND
    // so SetWindowRgn repair runs on the shortest possible path (<0.1ms)!
    if st.in_movesize {
        COVER_UI.with(|c| c.set(*st));
        return;
    }

    // Sync transparent hollow-frame owned WS_POPUP resize grip (covers outer 12px border + 8 edges!)
    sync_crop_grip_ui(st, owner, shared, main_rc, target_rgn, dpi, zoomed);

    // Bounded 2-stage follow-up timer (16ms first -> 50ms second) to catch async Qt6 SetWindowRgn resets
    let need_recheck = size_or_state_changed || force_geometry || (rgn_mismatch && st.crop_recheck_count < 2);
    let delay_ms = if size_or_state_changed || force_geometry {
        st.crop_recheck_count = 0;
        16
    } else if rgn_mismatch {
        st.crop_recheck_count = st.crop_recheck_count.saturating_add(1);
        50
    } else {
        50
    };
    COVER_UI.with(|c| c.set(*st));
    if need_recheck && !st.ctrl_hwnd.is_null() {
        unsafe { SetTimer(st.ctrl_hwnd, TIMER_ID_CROP_REFRESH, delay_ms, ptr::null()); }
    }
}

fn detach_and_destroy_cover(st: &mut CoverUiState) {
    let cover = st.cover_hwnd;
    let was_child = st.is_child;
    st.cover_hwnd = ptr::null_mut();
    st.visible = false;
    st.is_child = false;
    st.cover_is_grip = false;
    st.last_client_w = 0;
    st.last_client_h = 0;
    st.last_dpi = 0;
    st.last_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    COVER_UI.with(|c| c.set(*st));
    if !cover.is_null() && unsafe { IsWindow(cover) } != 0 {
        unsafe {
            ShowWindow(cover, SW_HIDE);
            if was_child {
                // Detach cross-process child before destroying so input queue detaches cleanly
                SetParent(cover, HWND_MESSAGE);
            }
            DestroyWindow(cover);
        }
    }
}

fn ensure_cover_window_ui(st: &mut CoverUiState, desired_owner: HWND, shared: &CoverShared) {
    let need_recreate = st.cover_is_grip
        || st.owner_hwnd != desired_owner
        || (!st.cover_hwnd.is_null() && unsafe { IsWindow(st.cover_hwnd) } == 0)
        || (st.cover_hwnd.is_null() && !desired_owner.is_null());

    if !need_recreate {
        return;
    }

    detach_and_destroy_cover(st);
    st.owner_hwnd = desired_owner;
    st.topmost = false;
    st.zoomed = false;
    COVER_UI.with(|c| c.set(*st));

    if desired_owner.is_null() || unsafe { IsWindow(desired_owner) } == 0 {
        return;
    }

    let cls_name = to_wide("KakaoLightBannerCover");
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };

    let mut hwnd: HWND = ptr::null_mut();
    let mut is_child = false;

    if shared.prefer_child {
        let ch = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                cls_name.as_ptr(),
                ptr::null(),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                desired_owner,
                ptr::null_mut(),
                hinst,
                ptr::null_mut(),
            )
        };
        if !ch.is_null() && unsafe { GetParent(ch) } == desired_owner {
            hwnd = ch;
            is_child = true;
        } else if !ch.is_null() {
            unsafe { DestroyWindow(ch); }
        }
    }

    if hwnd.is_null() {
        hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                cls_name.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                desired_owner,
                ptr::null_mut(),
                hinst,
                ptr::null_mut(),
            )
        };
        is_child = false;
        if !hwnd.is_null() && shared.exclude_from_capture {
            unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE); }
        }
    }

    shared.actual_child_mode.store(is_child, Ordering::Release);
    shared.cover_ready.store(!hwnd.is_null(), Ordering::Release);
    st.cover_hwnd = hwnd;
    st.is_child = is_child;
    st.visible = false;
    st.last_client_w = 0;
    st.last_client_h = 0;
    st.last_dpi = 0;
    st.last_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    st.main_was_hidden = unsafe { IsWindowVisible(desired_owner) == 0 || IsIconic(desired_owner) != 0 };
    st.main_auto_shown_ms = 0;
    st.suppress_main_until_ms = 0;
    COVER_UI.with(|c| c.set(*st));
}

fn sync_cover_ui(force_geometry: bool) {
    let shared = match cover_shared_ref() {
        Some(s) => s,
        None => return,
    };

    let mut st = COVER_UI.with(|c| c.get());
    if st.in_sync {
        st.sync_pending = true;
        COVER_UI.with(|c| c.set(st));
        return;
    }
    st.in_sync = true;
    st.sync_pending = false;
    COVER_UI.with(|c| c.set(st));

    let desired_owner = shared.owner_hwnd.load(Ordering::Acquire) as HWND;
    let cover_enabled = shared.enabled.load(Ordering::Acquire);
    let is_crop_mode = shared.crop_mode.load(Ordering::Acquire);

    if st.owner_hwnd != desired_owner && (st.crop_active || st.crop_border_mode != 0) {
        clear_main_crop_ui(&mut st, shared, true);
    }

    if !cover_enabled {
        if !st.cover_hwnd.is_null() {
            detach_and_destroy_cover(&mut st);
        }
        shared.cover_ready.store(false, Ordering::Release);
        if st.crop_active || st.crop_border_mode != 0 {
            clear_main_crop_ui(&mut st, shared, true);
        }
        if st.owner_hwnd != desired_owner {
            st.owner_hwnd = desired_owner;
            st.main_was_hidden = desired_owner.is_null()
                || unsafe { IsWindowVisible(desired_owner) == 0 || IsIconic(desired_owner) != 0 };
            st.main_auto_shown_ms = 0;
            st.suppress_main_until_ms = 0;
            COVER_UI.with(|c| c.set(st));
        }
    } else if is_crop_mode {
        // Destroy opaque banner cover when switching into crop mode; keep crop's transparent grip intact!
        if !st.cover_hwnd.is_null() && !st.cover_is_grip {
            detach_and_destroy_cover(&mut st);
        }
        if st.owner_hwnd != desired_owner {
            if !st.cover_hwnd.is_null() {
                detach_and_destroy_cover(&mut st);
            }
            st.owner_hwnd = desired_owner;
            st.main_was_hidden = desired_owner.is_null()
                || unsafe { IsWindowVisible(desired_owner) == 0 || IsIconic(desired_owner) != 0 };
            st.main_auto_shown_ms = 0;
            st.suppress_main_until_ms = 0;
            COVER_UI.with(|c| c.set(st));
        }
    } else {
        if st.crop_active || st.crop_border_mode != 0 {
            clear_main_crop_ui(&mut st, shared, false);
        }
        ensure_cover_window_ui(&mut st, desired_owner, shared);
    }

    let owner = st.owner_hwnd;
    let cover = st.cover_hwnd;

    if !owner.is_null() {
        let owner_shown = unsafe {
            IsWindow(owner) != 0 && IsWindowVisible(owner) != 0 && IsIconic(owner) == 0
        };
        if !owner_shown {
            st.main_was_hidden = true;
            COVER_UI.with(|c| c.set(st));
        }

        if cover_enabled && is_crop_mode {
            let logged = shared.logged_in.load(Ordering::Acquire);
            let has_sb = shared.has_sidebar.load(Ordering::Acquire);
            if !logged || !has_sb {
                if st.crop_active || st.crop_border_mode != 0 || st.cover_is_grip {
                    clear_main_crop_ui(&mut st, shared, false);
                }
            } else if owner_shown {
                sync_main_crop_ui(&mut st, owner, shared, force_geometry);
            } else if st.cover_is_grip && st.visible && !st.cover_hwnd.is_null() {
                let g = st.cover_hwnd;
                st.visible = false;
                COVER_UI.with(|c| c.set(st));
                unsafe { ShowWindow(g, SW_HIDE); }
            }
            // When !owner_shown (hidden to tray / minimized): keep crop DWM policy & region intact for 0-churn restore!
        } else if !cover.is_null() && unsafe { IsWindow(cover) } != 0 {
            let should_show = cover_enabled
                && owner_shown
                && shared.logged_in.load(Ordering::Acquire)
                && shared.has_sidebar.load(Ordering::Acquire);

            if !should_show {
                if st.visible {
                    st.visible = false;
                    COVER_UI.with(|c| c.set(st));
                    unsafe { ShowWindow(cover, SW_HIDE); }
                }
            } else {
            let mut client_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let has_client = unsafe { GetClientRect(owner, &mut client_rc) } != 0;
            let dpi = unsafe { GetDpiForWindow(owner) };
            let zoomed = unsafe { IsZoomed(owner) != 0 };
            let dark = shared.dark_mode.load(Ordering::Acquire);

            // FAST PATH for WS_CHILD during pure drag/move:
            // Parent & child move atomically in win32k/DWM -> 0 mutating Win32 calls!
            let fast_noop = st.is_child
                && st.visible
                && !force_geometry
                && has_client
                && client_rc.right == st.last_client_w
                && client_rc.bottom == st.last_client_h
                && dpi == st.last_dpi
                && zoomed == st.zoomed
                && dark == st.dark_mode;

            if !fast_noop {
                let mut frame = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                let ok = unsafe {
                    DwmGetWindowAttribute(
                        owner,
                        DWMWA_EXTENDED_FRAME_BOUNDS,
                        &mut frame as *mut RECT as *mut c_void,
                        std::mem::size_of::<RECT>() as DWORD,
                    ) == 0
                };
                if ok || unsafe { GetWindowRect(owner, &mut frame) } != 0 {
                    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
                    let win_w = frame.right - frame.left;
                    let win_h = frame.bottom - frame.top;

                    let border = if zoomed { 0 } else { (scale * 1.15).round() as i32 };
                    let sep_h = (scale * 1.15).round() as i32;
                    let banner_h = (shared.banner_dip as f64 * scale).round() as i32 + sep_h;
                    let side_px_abs = (shared.sidebar_dip as f64 * scale).round() as i32;
                    let corner_r = (6.0 * scale).round() as i32;

                    let w_dip = win_w as f64 / scale;
                    let h_dip = win_h as f64 / scale;
                    if w_dip < 340.0 || h_dip < 480.0 || banner_h * 100 > win_h * 35 {
                        if st.visible {
                            st.visible = false;
                            COVER_UI.with(|c| c.set(st));
                            unsafe { ShowWindow(cover, SW_HIDE); }
                        }
                    } else {
                        let screen_left = frame.left + border;
                        let screen_top = frame.bottom - border - banner_h;
                        let screen_right = frame.right - border;
                        let screen_bottom = frame.bottom - border;

                        let (target, rel_side_px) = if st.is_child && has_client {
                            let cw = client_rc.right.max(1);
                            let ch = client_rc.bottom.max(1);
                            let top = (ch - banner_h).max(0);
                            (
                                RECT {
                                    left: 0,
                                    top,
                                    right: cw,
                                    bottom: ch,
                                },
                                side_px_abs.min(cw),
                            )
                        } else {
                            let side = (side_px_abs - border).max(0);
                            (
                                RECT {
                                    left: screen_left,
                                    top: screen_top,
                                    right: screen_right,
                                    bottom: screen_bottom,
                                },
                                side,
                            )
                        };

                        let w = (target.right - target.left).max(1);
                        let h = (target.bottom - target.top).max(1);

                        if !st.is_child {
                            let owner_topmost = unsafe {
                                (GetWindowLongW(owner, GWL_EXSTYLE) as DWORD & WS_EX_TOPMOST) != 0
                            };
                            if owner_topmost != st.topmost {
                                st.topmost = owner_topmost;
                                COVER_UI.with(|c| c.set(st));
                                unsafe {
                                    SetWindowPos(
                                        cover,
                                        if owner_topmost { HWND_TOPMOST } else { HWND_NOTOPMOST },
                                        0,
                                        0,
                                        0,
                                        0,
                                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                    );
                                }
                            }
                        }

                        let mut need_repaint = false;
                        if dark != st.dark_mode {
                            st.dark_mode = dark;
                            need_repaint = true;
                        }
                        if rel_side_px != st.sidebar_px {
                            st.sidebar_px = rel_side_px;
                            need_repaint = true;
                        }
                        st.scale_x1000 = (scale * 1000.0).round() as i32;

                        let was_visible = st.visible;
                        let size_changed = (target.right - target.left) != (st.last_rect.right - st.last_rect.left)
                            || (target.bottom - target.top) != (st.last_rect.bottom - st.last_rect.top)
                            || zoomed != st.zoomed;
                        let need_move = target != st.last_rect || !was_visible || zoomed != st.zoomed;

                        st.last_client_w = client_rc.right;
                        st.last_client_h = client_rc.bottom;
                        st.last_dpi = dpi;
                        st.last_rect = target;
                        st.zoomed = zoomed;
                        st.visible = true;
                        // Commit state BEFORE calling Win32 APIs so synchronous WM_PAINT reads fresh values!
                        COVER_UI.with(|c| c.set(st));

                        if need_move {
                            unsafe {
                                if st.is_child {
                                    SetWindowPos(
                                        cover,
                                        HWND_TOP,
                                        target.left,
                                        target.top,
                                        w,
                                        h,
                                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                    );
                                } else {
                                    SetWindowPos(
                                        cover,
                                        ptr::null_mut(),
                                        target.left,
                                        target.top,
                                        w,
                                        h,
                                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                                    );
                                }
                            }
                            if size_changed || !was_visible {
                                apply_bottom_rounded_rgn(cover, w, h, corner_r, zoomed);
                                need_repaint = true;
                            }
                        }
                        if need_repaint {
                            unsafe { InvalidateRect(cover, ptr::null(), 0); }
                        }
                    }
                }
            }
        }
        }
    }

    let mut fin = COVER_UI.with(|c| c.get());
    fin.in_sync = false;
    let replay = fin.sync_pending;
    fin.sync_pending = false;
    let ctrl = fin.ctrl_hwnd;
    COVER_UI.with(|c| c.set(fin));
    if replay && !ctrl.is_null() {
        unsafe { PostMessageW(ctrl, WM_APP_SYNC, 0, 0); }
    }
}

fn compute_ghost_resize_rects(
    start_vis: RECT,
    ht: isize,
    dx: i32,
    dy: i32,
    min_vis_w: i32,
    min_vis_h: i32,
    nc_left: i32,
    nc_top: i32,
    nc_right: i32,
    extra_bottom: i32,
) -> (RECT, RECT) {
    let mut vis = start_vis;
    let min_w = min_vis_w.max(120);
    let min_h = min_vis_h.max(160);
    match ht {
        HTLEFT | HTTOPLEFT | HTBOTTOMLEFT => {
            vis.left = (start_vis.left + dx).min(start_vis.right - min_w);
        }
        HTRIGHT | HTTOPRIGHT | HTBOTTOMRIGHT => {
            vis.right = (start_vis.right + dx).max(start_vis.left + min_w);
        }
        _ => {}
    }
    match ht {
        HTTOP | HTTOPLEFT | HTTOPRIGHT => {
            vis.top = (start_vis.top + dy).min(start_vis.bottom - min_h);
        }
        HTBOTTOM | HTBOTTOMLEFT | HTBOTTOMRIGHT => {
            vis.bottom = (start_vis.bottom + dy).max(start_vis.top + min_h);
        }
        _ => {}
    }
    let win = RECT {
        left: vis.left - nc_left,
        top: vis.top - nc_top,
        right: vis.right + nc_right,
        bottom: vis.bottom + extra_bottom,
    };
    (vis, win)
}

fn cursor_for_hit_test(ht: isize) -> usize {
    match ht {
        HTTOP | HTBOTTOM => IDC_SIZENS,
        HTTOPLEFT | HTBOTTOMRIGHT => IDC_SIZENWSE,
        HTTOPRIGHT | HTBOTTOMLEFT => IDC_SIZENESW,
        HTLEFT | HTRIGHT => IDC_SIZEWE,
        _ => IDC_ARROW,
    }
}

extern "system" fn ghost_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut rc);
                let dark = COVER_UI.with(|c| c.get().dark_mode);
                let col = if dark { rgb(126, 178, 255) } else { rgb(42, 114, 218) };
                let b = CreateSolidBrush(col);
                FillRect(hdc, &rc, b);
                DeleteObject(b);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_DESTROY => {
            let mut gs = GHOST_RESIZE.with(|c| c.get());
            if gs.ghost_hwnd == hwnd {
                gs.ghost_hwnd = ptr::null_mut();
                GHOST_RESIZE.with(|c| c.set(gs));
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn ensure_ghost_window_ui() -> HWND {
    let mut gs = GHOST_RESIZE.with(|c| c.get());
    if !gs.ghost_hwnd.is_null() && unsafe { IsWindow(gs.ghost_hwnd) != 0 } {
        return gs.ghost_hwnd;
    }
    let cls_name = to_wide("KakaoLightGhostFrame");
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let h = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            cls_name.as_ptr(),
            ptr::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        )
    };
    if !h.is_null() {
        unsafe {
            SetLayeredWindowAttributes(h, 0, 215, LWA_ALPHA);
        }
        gs.ghost_hwnd = h;
        GHOST_RESIZE.with(|c| c.set(gs));
    }
    h
}

fn apply_ghost_ring_rgn(hwnd: HWND, w: i32, h: i32, thick: i32, corner_d: i32) {
    if hwnd.is_null() || w <= 0 || h <= 0 {
        return;
    }
    let t = thick.clamp(2, (w / 4).min(h / 4).max(2));
    unsafe {
        let r_outer = if corner_d > 0 {
            CreateRoundRectRgn(0, 0, w + 1, h + 1, corner_d, corner_d)
        } else {
            CreateRectRgn(0, 0, w, h)
        };
        if r_outer.is_null() {
            return;
        }
        let r_ring = CreateRectRgn(0, 0, 1, 1);
        if r_ring.is_null() {
            DeleteObject(r_outer);
            return;
        }
        let inner_cd = (corner_d - t * 2).max(0);
        let r_inner = if inner_cd > 0 {
            CreateRoundRectRgn(t, t, (w - t) + 1, (h - t) + 1, inner_cd, inner_cd)
        } else {
            CreateRectRgn(t, t, w - t, h - t)
        };
        if !r_inner.is_null() {
            CombineRgn(r_ring, r_outer, r_inner, RGN_DIFF);
            DeleteObject(r_inner);
        } else {
            CombineRgn(r_ring, r_outer, ptr::null_mut(), 5);
        }
        DeleteObject(r_outer);
        if SetWindowRgn(hwnd, r_ring, 0) == 0 {
            DeleteObject(r_ring);
        }
    }
}

fn update_ghost_overlay_ui(owner: HWND, vis: RECT, thick: i32, corner_d: i32) {
    let ghost = ensure_ghost_window_ui();
    if ghost.is_null() {
        return;
    }
    let w = (vis.right - vis.left).max(1);
    let h = (vis.bottom - vis.top).max(1);
    let owner_topmost = !owner.is_null()
        && unsafe { (GetWindowLongW(owner, GWL_EXSTYLE) as DWORD & WS_EX_TOPMOST) != 0 };
    let z_after = if owner_topmost { HWND_TOPMOST } else { HWND_TOP };
    unsafe {
        SetWindowPos(
            ghost,
            z_after,
            vis.left,
            vis.top,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    apply_ghost_ring_rgn(ghost, w, h, thick, corner_d);
    unsafe { InvalidateRect(ghost, ptr::null(), 0); }
}

fn hide_ghost_overlay_ui() {
    let ghost = GHOST_RESIZE.with(|c| c.get().ghost_hwnd);
    if !ghost.is_null() && unsafe { IsWindow(ghost) != 0 } {
        unsafe { ShowWindow(ghost, SW_HIDE); }
    }
}

fn destroy_ghost_window_ui() {
    cancel_ghost_resize_ui();
    let mut gs = GHOST_RESIZE.with(|c| c.get());
    let ghost = gs.ghost_hwnd;
    gs.ghost_hwnd = ptr::null_mut();
    GHOST_RESIZE.with(|c| c.set(gs));
    if !ghost.is_null() && unsafe { IsWindow(ghost) != 0 } {
        unsafe {
            ShowWindow(ghost, SW_HIDE);
            DestroyWindow(ghost);
        }
    }
}

fn hit_test_grip_nearest_edge_in(px: i32, py: i32, w: i32, h: i32, inner: RECT, scale: f64) -> isize {
    let ht = hit_test_grip_point_in(px, py, w, h, inner, scale);
    if ht != HTCLIENT || w <= 0 || h <= 0 {
        return ht;
    }
    // WM_LBUTTONDOWN arrived inside the hollow-frame grip region itself -> snap 1px rounding boundary
    // to the nearest resize edge so rapid clicks never fall through to HTCLIENT!
    let corner = (14.0 * scale).round().max(10.0) as i32;
    let c_l = inner.left + corner;
    let c_r = inner.right - corner;
    let c_t = inner.top + corner;
    let c_b = inner.bottom - corner;
    let dl = (px - inner.left).abs();
    let dr = (inner.right - 1 - px).abs();
    let dt = (py - inner.top).abs();
    let db = (inner.bottom - 1 - py).abs();
    let min_d = dl.min(dr).min(dt).min(db);
    if min_d == db {
        if px <= c_l { HTBOTTOMLEFT } else if px >= c_r { HTBOTTOMRIGHT } else { HTBOTTOM }
    } else if min_d == dt {
        if px <= c_l { HTTOPLEFT } else if px >= c_r { HTTOPRIGHT } else { HTTOP }
    } else if min_d == dl {
        if py <= c_t { HTTOPLEFT } else if py >= c_b { HTBOTTOMLEFT } else { HTLEFT }
    } else {
        if py <= c_t { HTTOPRIGHT } else if py >= c_b { HTBOTTOMRIGHT } else { HTRIGHT }
    }
}

fn begin_ghost_resize_ui(grip_hwnd: HWND, owner: HWND, ht: isize, start_pt: POINT) -> bool {
    if grip_hwnd.is_null() || owner.is_null() || unsafe { IsWindow(owner) == 0 || IsZoomed(owner) != 0 || IsIconic(owner) != 0 } {
        return false;
    }
    let mut win_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if unsafe { GetWindowRect(owner, &mut win_rc) == 0 } {
        return false;
    }
    let win_w = win_rc.right - win_rc.left;
    let win_h = win_rc.bottom - win_rc.top;
    if win_w < 100 || win_h < 100 {
        return false;
    }
    let dpi = {
        let d = unsafe { GetDpiForWindow(owner) };
        if d > 0 { d } else { 96 }
    };
    let scale = dpi as f64 / 96.0;

    // Resolve exact visible crop region: prefer live cropped rgn, else fall back to expected crop
    // geometry (so a transient Qt6 full-window rgn reset never fails ghost resize into white fallback!).
    let mut cur_rgn = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let rtype = unsafe { GetWindowRgnBox(owner, &mut cur_rgn) };
    let rgn_looks_valid = rtype > 1
        && cur_rgn.right > cur_rgn.left
        && cur_rgn.bottom > cur_rgn.top
        && cur_rgn.bottom < win_h - 40;
    let crop_rgn = if rgn_looks_valid {
        cur_rgn
    } else {
        let (nc_l, nc_t, nc_r, _nc_b, _cb_scr, cb_win, _cw) = read_client_insets_in_win(owner, &win_rc);
        let banner_dip = cover_shared_ref().map(|s| s.banner_dip).unwrap_or(100);
        let sep_h = (scale * 1.5).round().max(1.0) as i32;
        let ad_crop = (banner_dip as f64 * scale).round() as i32 + sep_h;
        let bmode = COVER_UI.with(|c| c.get().crop_border_mode).max(2);
        match compute_crop_region_rect(win_w, win_h, nc_l, nc_t, nc_r, cb_win, ad_crop, bmode, false, dpi) {
            Some((r, _)) => r,
            None => return false,
        }
    };

    // Owned WS_POPUP grip already received MA_ACTIVATE on our own thread before WM_LBUTTONDOWN ->
    // keep our thread foreground during drag so SetCapture succeeds 100% with zero cross-process races!
    unsafe {
        SetCapture(grip_hwnd);
        if GetCapture() != grip_hwnd {
            return false;
        }
    }

    let start_vis = RECT {
        left: win_rc.left + crop_rgn.left,
        top: win_rc.top + crop_rgn.top,
        right: win_rc.left + crop_rgn.right,
        bottom: win_rc.top + crop_rgn.bottom,
    };
    let corner_d = scale_dpi_i32(16, 144, dpi);
    let border_px = (2.0 * scale).round().clamp(2.0, 4.0) as i32;

    let mut gs = GHOST_RESIZE.with(|c| c.get());
    gs.active = true;
    gs.committing = false;
    gs.ht = ht;
    gs.start_pt = start_pt;
    gs.start_vis = start_vis;
    gs.last_vis = start_vis;
    gs.last_win = win_rc;
    gs.nc_left = crop_rgn.left;
    gs.nc_top = crop_rgn.top;
    gs.nc_right = win_w - crop_rgn.right;
    gs.extra_bottom = win_h - crop_rgn.bottom;
    gs.min_vis_w = (360.0 * scale).round() as i32;
    gs.min_vis_h = (480.0 * scale).round() as i32;
    gs.corner_d = corner_d;
    gs.border_px = border_px;
    GHOST_RESIZE.with(|c| c.set(gs));

    update_ghost_overlay_ui(owner, start_vis, border_px, corner_d);
    unsafe {
        let hcur = LoadCursorW(ptr::null_mut(), cursor_for_hit_test(ht) as *const u16);
        if !hcur.is_null() {
            SetCursor(hcur);
        }
    }
    true
}

fn cancel_ghost_resize_ui() {
    let mut gs = GHOST_RESIZE.with(|c| c.get());
    if !gs.active {
        return;
    }
    gs.active = false;
    gs.committing = false;
    GHOST_RESIZE.with(|c| c.set(gs));
    hide_ghost_overlay_ui();
    unsafe {
        let st = COVER_UI.with(|c| c.get());
        if !st.cover_hwnd.is_null() && GetCapture() == st.cover_hwnd {
            ReleaseCapture();
        }
        if st.cover_is_grip
            && !st.cover_hwnd.is_null()
            && !st.owner_hwnd.is_null()
            && GetForegroundWindow() == st.cover_hwnd
            && IsWindow(st.owner_hwnd) != 0
            && IsWindowVisible(st.owner_hwnd) != 0
            && IsIconic(st.owner_hwnd) == 0
        {
            SetForegroundWindow(st.owner_hwnd);
        }
    }
}

fn step_ghost_resize_ui(owner: HWND) {
    let mut gs = GHOST_RESIZE.with(|c| c.get());
    if !gs.active {
        return;
    }
    if owner.is_null()
        || unsafe { IsWindow(owner) == 0 || IsWindowVisible(owner) == 0 || IsIconic(owner) != 0 || IsZoomed(owner) != 0 }
        || unsafe { (GetAsyncKeyState(VK_ESCAPE) as u16 & 0x8000) != 0 }
    {
        cancel_ghost_resize_ui();
        return;
    }
    let mut cur = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut cur) == 0 } {
        return;
    }
    let dx = cur.x - gs.start_pt.x;
    let dy = cur.y - gs.start_pt.y;
    let (vis, win) = compute_ghost_resize_rects(
        gs.start_vis,
        gs.ht,
        dx,
        dy,
        gs.min_vis_w,
        gs.min_vis_h,
        gs.nc_left,
        gs.nc_top,
        gs.nc_right,
        gs.extra_bottom,
    );
    if vis != gs.last_vis {
        gs.last_vis = vis;
        gs.last_win = win;
        GHOST_RESIZE.with(|c| c.set(gs));
        update_ghost_overlay_ui(owner, vis, gs.border_px, gs.corner_d);
    }
    unsafe {
        let hcur = LoadCursorW(ptr::null_mut(), cursor_for_hit_test(gs.ht) as *const u16);
        if !hcur.is_null() {
            SetCursor(hcur);
        }
    }
}

fn commit_ghost_resize_ui(grip_hwnd: HWND, owner: HWND) {
    let mut gs = GHOST_RESIZE.with(|c| c.get());
    if !gs.active {
        return;
    }
    // Re-sample final cursor position right before releasing capture
    let mut cur = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut cur) != 0 } {
        let (vis, win) = compute_ghost_resize_rects(
            gs.start_vis,
            gs.ht,
            cur.x - gs.start_pt.x,
            cur.y - gs.start_pt.y,
            gs.min_vis_w,
            gs.min_vis_h,
            gs.nc_left,
            gs.nc_top,
            gs.nc_right,
            gs.extra_bottom,
        );
        gs.last_vis = vis;
        gs.last_win = win;
    }
    let changed = gs.last_vis != gs.start_vis;
    let target_win = gs.last_win;

    // Transition to Committing BEFORE ReleaseCapture so WM_CAPTURECHANGED does not cancel!
    gs.active = false;
    gs.committing = true;
    GHOST_RESIZE.with(|c| c.set(gs));

    hide_ghost_overlay_ui();
    unsafe {
        if GetCapture() == grip_hwnd {
            ReleaseCapture();
        }
    }

    if changed && !owner.is_null() && unsafe { IsWindow(owner) != 0 && IsIconic(owner) == 0 && IsZoomed(owner) == 0 } {
        let w = (target_win.right - target_win.left).max(100);
        let h = (target_win.bottom - target_win.top).max(100);
        unsafe {
            SetWindowPos(
                owner,
                ptr::null_mut(),
                target_win.left,
                target_win.top,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            );
        }
        // Immediately re-read actual post-clamp geometry, re-apply crop region, and update grip once!
        sync_cover_ui(true);
        if let Some(shared) = cover_shared_ref() {
            shared.probe_requested.store(true, Ordering::Release);
            signal_watcher_wake(shared);
        }
    }

    if !owner.is_null() && unsafe { IsWindow(owner) != 0 && IsWindowVisible(owner) != 0 && IsIconic(owner) == 0 } {
        unsafe { SetForegroundWindow(owner); }
    }

    let mut fin = GHOST_RESIZE.with(|c| c.get());
    fin.committing = false;
    GHOST_RESIZE.with(|c| c.set(fin));
}

extern "system" fn cover_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => {
            let st = COVER_UI.with(|c| c.get());
            if st.cover_is_grip { MA_ACTIVATE } else { MA_NOACTIVATE }
        }
        WM_SETCURSOR => {
            let gs = GHOST_RESIZE.with(|c| c.get());
            let ht = if gs.active {
                gs.ht
            } else {
                let st = COVER_UI.with(|c| c.get());
                hit_test_cover_resize_edge(hwnd, st)
            };
            let idc = cursor_for_hit_test(ht);
            unsafe {
                let hcur = LoadCursorW(ptr::null_mut(), idc as *const u16);
                if !hcur.is_null() {
                    SetCursor(hcur);
                }
            }
            1
        }
        WM_LBUTTONDOWN => {
            let st = COVER_UI.with(|c| c.get());
            let owner = st.owner_hwnd;
            if !owner.is_null() {
                let (ht, start_pt) = if st.cover_is_grip {
                    let cx = (lparam & 0xFFFF) as u16 as i16 as i32;
                    let cy = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                    let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    let mut spt = POINT { x: cx, y: cy };
                    unsafe {
                        GetClientRect(hwnd, &mut rc);
                        if ClientToScreen(hwnd, &mut spt) == 0 {
                            GetCursorPos(&mut spt);
                        }
                    }
                    let scale = (st.scale_x1000 as f64) / 1000.0;
                    (hit_test_grip_nearest_edge_in(cx, cy, rc.right, rc.bottom, st.grip_in, scale), spt)
                } else {
                    let mut spt = POINT { x: 0, y: 0 };
                    unsafe { GetCursorPos(&mut spt); }
                    (hit_test_cover_resize_edge(hwnd, st), spt)
                };
                if ht != HTCLIENT {
                    let use_ghost = st.cover_is_grip
                        && cover_shared_ref().map(|s| s.crop_ghost_resize).unwrap_or(false);
                    if use_ghost {
                        if begin_ghost_resize_ui(hwnd, owner, ht, start_pt) {
                            return 0;
                        }
                        unsafe { SetForegroundWindow(owner); }
                        return 0;
                    }
                    unsafe {
                        let lp = ((start_pt.x as u16 as usize) | ((start_pt.y as u16 as usize) << 16)) as LPARAM;
                        ReleaseCapture();
                        SetForegroundWindow(owner);
                        PostMessageW(owner, WM_NCLBUTTONDOWN, ht as WPARAM, lp);
                    }
                } else {
                    unsafe { SetForegroundWindow(owner); }
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            if GHOST_RESIZE.with(|c| c.get().active) {
                let owner = COVER_UI.with(|c| c.get().owner_hwnd);
                step_ghost_resize_ui(owner);
            }
            0
        }
        WM_LBUTTONUP => {
            if GHOST_RESIZE.with(|c| c.get().active) {
                let owner = COVER_UI.with(|c| c.get().owner_hwnd);
                commit_ghost_resize_ui(hwnd, owner);
            }
            0
        }
        WM_RBUTTONDOWN => {
            if GHOST_RESIZE.with(|c| c.get().active) {
                cancel_ghost_resize_ui();
                return 0;
            }
            let owner = COVER_UI.with(|c| c.get().owner_hwnd);
            if !owner.is_null() {
                unsafe { SetForegroundWindow(owner); }
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as WPARAM && GHOST_RESIZE.with(|c| c.get().active) {
                cancel_ghost_resize_ui();
            }
            0
        }
        WM_CANCELMODE => {
            cancel_ghost_resize_ui();
            0
        }
        WM_CAPTURECHANGED => {
            let gs = GHOST_RESIZE.with(|c| c.get());
            if gs.active && !gs.committing {
                cancel_ghost_resize_ui();
            }
            0
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let st = COVER_UI.with(|c| c.get());
            if st.cover_is_grip && !st.owner_hwnd.is_null() {
                unsafe { PostMessageW(st.owner_hwnd, msg, wparam, lparam); }
            }
            0
        }
        WM_SETTINGCHANGE => {
            if let Some(shared) = cover_shared_ref() {
                shared.probe_requested.store(true, Ordering::Release);
                signal_watcher_wake(shared);
            }
            0
        }
        WM_DPICHANGED => {
            let ctrl = COVER_UI.with(|c| c.get().ctrl_hwnd);
            if !ctrl.is_null() {
                unsafe { PostMessageW(ctrl, WM_APP_SYNC, 1, 0); }
            }
            0
        }
        WM_DESTROY => {
            cancel_ghost_resize_ui();
            let mut st = COVER_UI.with(|c| c.get());
            if st.cover_hwnd == hwnd {
                st.cover_hwnd = ptr::null_mut();
                st.visible = false;
                COVER_UI.with(|c| c.set(st));
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut rc);
                let st = COVER_UI.with(|c| c.get());
                if st.cover_is_grip {
                    let b = CreateSolidBrush(if st.dark_mode { rgb(34, 34, 34) } else { rgb(255, 255, 255) });
                    FillRect(hdc, &rc, b);
                    DeleteObject(b);
                } else {
                    let (c_side, c_main) = if st.dark_mode {
                        (rgb(49, 49, 49), rgb(34, 34, 34)) // KakaoTalk Dark: #313131 & #222222
                    } else {
                        (rgb(236, 236, 237), rgb(255, 255, 255)) // KakaoTalk Light: #ECECED & #FFFFFF
                    };
                    let b_side = CreateSolidBrush(c_side);
                    let b_main = CreateSolidBrush(c_main);
                    let r_side = RECT { left: 0, top: 0, right: st.sidebar_px.min(rc.right), bottom: rc.bottom };
                    let r_main = RECT { left: r_side.right, top: 0, right: rc.right, bottom: rc.bottom };
                    FillRect(hdc, &r_side, b_side);
                    FillRect(hdc, &r_main, b_main);
                    DeleteObject(b_side);
                    DeleteObject(b_main);
                }
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn ctrl_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_SYNC => {
            sync_cover_ui(wparam != 0);
            0
        }
        WM_TIMER => {
            if wparam == TIMER_ID_CROP_REFRESH {
                unsafe { KillTimer(hwnd, TIMER_ID_CROP_REFRESH); }
                sync_cover_ui(false);
            }
            0
        }
        WM_APP_QUIT => {
            unsafe { PostQuitMessage(0); }
            0
        }
        WM_SETTINGCHANGE => {
            if let Some(shared) = cover_shared_ref() {
                shared.probe_requested.store(true, Ordering::Release);
                signal_watcher_wake(shared);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn set_dwm_transitions_disabled(hwnd: HWND, disable: bool) {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return;
    }
    let val: BOOL = if disable { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &val as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as DWORD,
        );
    }
}

fn apply_dwm_no_anim_if_qwindow(hwnd: HWND, disable: bool) {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return;
    }
    let mut cls_buf = [0u16; 64];
    let clen = unsafe { GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 64) };
    if clen > 0 {
        let cls = from_wide_nul(&cls_buf[..clen as usize]);
        if cls.contains("QWindowIcon") {
            set_dwm_transitions_disabled(hwnd, disable);
        }
    }
}

fn apply_dwm_no_anim_all(pid: DWORD, disable: bool) {
    let scan = scan_kakao_windows(pid);
    for h in scan.all_hwnds {
        apply_dwm_no_anim_if_qwindow(h, disable);
    }
}

fn is_kakao_chat_window(hwnd: HWND, owner_hwnd: HWND) -> bool {
    if hwnd.is_null() || hwnd == owner_hwnd {
        return false;
    }
    unsafe {
        let mut cls_buf = [0u16; 64];
        let clen = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 64);
        if clen <= 0 {
            return false;
        }
        let cls = from_wide_nul(&cls_buf[..clen as usize]);
        if !cls.contains("QWindowIcon") {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as DWORD;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
        if (ex & WS_EX_TOOLWINDOW) != 0 || (style & WS_CAPTION) == 0 {
            return false;
        }
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(hwnd, &mut rc) == 0 {
            return false;
        }
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        let w_dip = (rc.right - rc.left) as f64 / scale;
        let h_dip = (rc.bottom - rc.top) as f64 / scale;
        w_dip >= 240.0 && h_dip >= 240.0
    }
}

#[inline]
fn is_stashed_chat_wake_match(
    is_tracked: bool,
    cls: &str,
    style: DWORD,
    ex: DWORD,
    is_iconic: bool,
) -> bool {
    is_tracked
        && !is_iconic
        && cls.contains("QWindowIcon")
        && (style & WS_CAPTION) != 0
        && (ex & STASHED_CHAT_EX_MASK) == STASHED_CHAT_EX_MASK
}

#[inline]
fn should_wake_stashed_chat_event(
    event: DWORD,
    is_tracked: bool,
    cls: &str,
    style: DWORD,
    ex: DWORD,
    is_iconic: bool,
    in_self_transition: bool,
) -> bool {
    if is_stashed_chat_wake_match(is_tracked, cls, style, ex, is_iconic) {
        return true;
    }
    // If a stashed chat still receives explicit foreground activation (e.g. taskbar/Alt+Tab click)
    // while still iconic outside our own hide/restore window, wake & restore it!
    event == EVENT_SYSTEM_FOREGROUND
        && is_iconic
        && !in_self_transition
        && is_stashed_chat_wake_match(is_tracked, cls, style, ex, false)
}

extern "system" fn cover_win_event_cb(
    _hook: HWINEVENTHOOK,
    event: DWORD,
    hwnd: HWND,
    id_object: LONG,
    _id_child: LONG,
    _tid: DWORD,
    _time: DWORD,
) {
    if id_object != 0 {
        return;
    }
    if event == EVENT_OBJECT_CREATE || event == EVENT_OBJECT_DESTROY {
        if event == EVENT_OBJECT_CREATE {
            if let Some(shared) = cover_shared_ref() {
                if shared.disable_window_animations.load(Ordering::Acquire) {
                    apply_dwm_no_anim_if_qwindow(hwnd, true);
                }
            }
        } else if let Some(shared) = cover_shared_ref() {
            shared.unregister_stashed_hwnd(hwnd);
        }
        return;
    }
    if event == EVENT_OBJECT_SHOW {
        if let Some(shared) = cover_shared_ref() {
            if shared.disable_window_animations.load(Ordering::Acquire) {
                apply_dwm_no_anim_if_qwindow(hwnd, true);
            }
            // In Crop mode with WebView2 enabled, arm a short 120ms debounce when a new Qt/ad
            // subwindow appears so newly spawned MOMENT/AdFit containers are collapsed immediately!
            if shared.enabled.load(Ordering::Acquire)
                && shared.crop_mode.load(Ordering::Acquire)
                && !shared.block_webview2
                && !hwnd.is_null()
            {
                let st_cur = COVER_UI.with(|c| c.get());
                if hwnd != st_cur.owner_hwnd && !st_cur.ctrl_hwnd.is_null() {
                    let cls = hwnd_class_name(hwnd);
                    if cls.contains("QWindowIcon") || cls.starts_with("Chrome_WidgetWin") {
                        unsafe { SetTimer(st_cur.ctrl_hwnd, TIMER_ID_CROP_REFRESH, 120, ptr::null()); }
                    }
                }
            }
            if shared.suppress_initial_show.load(Ordering::Acquire)
                && shared.logged_in.load(Ordering::Acquire)
            {
                let mut cls_buf = [0u16; 64];
                let clen = unsafe { GetClassNameW(hwnd, cls_buf.as_mut_ptr(), 64) };
                let cls = if clen > 0 { from_wide_nul(&cls_buf[..clen as usize]) } else { String::new() };
                if cls.contains("QWindowIcon") {
                    let mut ttl_buf = [0u16; 64];
                    let tlen = unsafe { GetWindowTextW(hwnd, ttl_buf.as_mut_ptr(), 64) };
                    let ttl = if tlen > 0 { from_wide_nul(&ttl_buf[..tlen as usize]) } else { String::new() };
                    if is_exact_main_title(&ttl) || is_prefix_main_title(&ttl) {
                        unsafe { ShowWindow(hwnd, SW_HIDE); }
                        return;
                    }
                }
            }
        }
    }
    if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_SHOW || event == EVENT_SYSTEM_MINIMIZEEND {
        INSTANT_WAKE_REQUESTED.store(true, Ordering::Release);
        if let Some(shared) = cover_shared_ref() {
            shared.probe_requested.store(true, Ordering::Release);
            signal_watcher_wake(shared);
        }
    }

    let mut st = COVER_UI.with(|c| c.get());
    let now = unsafe { GetTickCount64() };
    if st.main_auto_shown_ms != 0 && now.saturating_sub(st.main_auto_shown_ms) > 650 {
        st.main_auto_shown_ms = 0;
        st.main_was_hidden = false;
        COVER_UI.with(|c| c.set(st));
    }

    // Auto-uncloak stashed chat windows the instant Qt6 natively restores them (e.g. clicking
    // a bottom-right toast notification or double-clicking the room in KakaoTalk's chat list!).
    // Works for BOTH solo_chat_on_notify=ON (wakes only that chat) and OFF (restores all behind it).
    if let Some(shared) = cover_shared_ref() {
        if !hwnd.is_null() && hwnd != st.owner_hwnd {
            let is_wake_ev = event == EVENT_SYSTEM_MINIMIZEEND
                || event == EVENT_SYSTEM_FOREGROUND
                || event == EVENT_OBJECT_SHOW
                || event == EVENT_OBJECT_LOCATIONCHANGE;
            if is_wake_ev {
                // Only uncloak windows genuinely tracked in our stashed-chat set AND matching
                // real top-level Qt6 chat window invariants (QWindowIcon + WS_CAPTION).
                // Never touch Qt6's own click-through tool/tooltip/drag-drop overlay windows
                // which legitimately carry WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT!
                if shared.is_tracked_stashed_hwnd(hwnd) {
                    let iconic = unsafe { IsIconic(hwnd) != 0 };
                    let in_self_transition = now <= shared.self_hiding_until_ms.load(Ordering::Acquire)
                        || now <= shared.self_restoring_until_ms.load(Ordering::Acquire);
                    let cls = hwnd_class_name(hwnd);
                    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) as DWORD };
                    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD };
                    if should_wake_stashed_chat_event(event, true, &cls, style, ex, iconic, in_self_transition) {
                        shared.unregister_stashed_hwnd(hwnd);
                        if uncloak_stashed_chat_fast(hwnd) {
                            if iconic {
                                unsafe { ShowWindowAsync(hwnd, SW_RESTORE); }
                            }
                            st.last_chat_shown_ms = now;
                            st.last_chat_hwnd = hwnd;
                            COVER_UI.with(|c| c.set(st));
                            if now > shared.self_restoring_until_ms.load(Ordering::Acquire) {
                                shared.woken_chat_hwnd.store(hwnd as usize, Ordering::Release);
                                signal_watcher_wake(shared);
                            }
                        }
                    }
                } else if event == EVENT_OBJECT_SHOW
                    && !shared.solo_chat_on_notify.load(Ordering::Acquire)
                    && st.main_was_hidden
                    && now > shared.self_restoring_until_ms.load(Ordering::Acquire)
                    && now > shared.allow_main_until_ms.load(Ordering::Acquire)
                    && is_kakao_chat_window(hwnd, st.owner_hwnd)
                {
                    // Option A (solo_chat_on_notify=OFF): brand-new chat opened from notification while hidden
                    shared.woken_chat_hwnd.store(hwnd as usize, Ordering::Release);
                    signal_watcher_wake(shared);
                }
            }
        }
    }

    // Solo-chat-on-notification suppression:
    // If main window was hidden and pops up within +/-650ms of an individual chat window
    // without an intentional KakaoLight tray/shortcut open, keep main window hidden!
    if let Some(shared) = cover_shared_ref() {
        if shared.solo_chat_on_notify.load(Ordering::Acquire) && !st.owner_hwnd.is_null() {
            let allow_until = shared.allow_main_until_ms.load(Ordering::Acquire);
            let user_allowed = now <= allow_until;

            if hwnd != st.owner_hwnd {
                if event == EVENT_OBJECT_SHOW || event == EVENT_SYSTEM_FOREGROUND || event == EVENT_SYSTEM_MINIMIZEEND {
                    if is_kakao_chat_window(hwnd, st.owner_hwnd) {
                        st.last_chat_shown_ms = now;
                        st.last_chat_hwnd = hwnd;
                        if !user_allowed && st.main_auto_shown_ms != 0 && now.saturating_sub(st.main_auto_shown_ms) <= 650 {
                            let owner = st.owner_hwnd;
                            let cover = st.cover_hwnd;
                            st.main_auto_shown_ms = 0;
                            st.main_was_hidden = true;
                            st.suppress_main_until_ms = now + 800;
                            st.visible = false;
                            COVER_UI.with(|c| c.set(st));
                            unsafe {
                                if !cover.is_null() {
                                    ShowWindow(cover, SW_HIDE);
                                }
                                ShowWindow(owner, SW_HIDE);
                                SetForegroundWindow(hwnd);
                            }
                            shared.solo_suppressed_count.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        COVER_UI.with(|c| c.set(st));
                    }
                }
                return;
            } else {
                if event == EVENT_OBJECT_HIDE || event == EVENT_SYSTEM_MINIMIZESTART {
                    st.main_was_hidden = true;
                    st.main_auto_shown_ms = 0;
                    COVER_UI.with(|c| c.set(st));
                } else if event == EVENT_OBJECT_SHOW || event == EVENT_SYSTEM_MINIMIZEEND {
                    if user_allowed {
                        st.main_was_hidden = false;
                        st.main_auto_shown_ms = 0;
                        st.suppress_main_until_ms = 0;
                        COVER_UI.with(|c| c.set(st));
                    } else if now <= st.suppress_main_until_ms {
                        let owner = st.owner_hwnd;
                        let cover = st.cover_hwnd;
                        let chat_h = st.last_chat_hwnd;
                        st.visible = false;
                        COVER_UI.with(|c| c.set(st));
                        unsafe {
                            if !cover.is_null() {
                                ShowWindow(cover, SW_HIDE);
                            }
                            ShowWindow(owner, SW_HIDE);
                            if !chat_h.is_null() && IsWindow(chat_h) != 0 {
                                SetForegroundWindow(chat_h);
                            }
                        }
                        return;
                    } else if st.main_was_hidden {
                        let chat_recent = st.last_chat_shown_ms != 0
                            && now.saturating_sub(st.last_chat_shown_ms) <= 650
                            && !st.last_chat_hwnd.is_null()
                            && unsafe { IsWindow(st.last_chat_hwnd) != 0 && IsWindowVisible(st.last_chat_hwnd) != 0 };
                        if chat_recent {
                            let owner = st.owner_hwnd;
                            let cover = st.cover_hwnd;
                            let chat_h = st.last_chat_hwnd;
                            st.main_auto_shown_ms = 0;
                            st.suppress_main_until_ms = now + 800;
                            st.visible = false;
                            COVER_UI.with(|c| c.set(st));
                            unsafe {
                                if !cover.is_null() {
                                    ShowWindow(cover, SW_HIDE);
                                }
                                ShowWindow(owner, SW_HIDE);
                                SetForegroundWindow(chat_h);
                            }
                            shared.solo_suppressed_count.fetch_add(1, Ordering::Relaxed);
                            return;
                        } else {
                            st.main_auto_shown_ms = now;
                            COVER_UI.with(|c| c.set(st));
                        }
                    }
                }
            }
        }
    }

    if st.owner_hwnd.is_null() || st.owner_hwnd != hwnd {
        return;
    }
    if event == EVENT_OBJECT_HIDE || event == EVENT_SYSTEM_MINIMIZESTART {
        cancel_ghost_resize_ui();
        if st.in_movesize {
            st.in_movesize = false;
            COVER_UI.with(|c| c.set(st));
        }
        if st.visible && !st.cover_hwnd.is_null() {
            let cover = st.cover_hwnd;
            st.visible = false;
            COVER_UI.with(|c| c.set(st));
            unsafe { ShowWindow(cover, SW_HIDE); }
        }
        if event == EVENT_OBJECT_HIDE {
            if let Some(shared) = cover_shared_ref() {
                if now > shared.self_hiding_until_ms.load(Ordering::Acquire) {
                    // Hidden by KakaoTalk itself (e.g. user clicked 'X') -> Qt6 set visible=false, need 0x8065 sync on next open
                    shared.qt_needs_sync.store(true, Ordering::Release);
                }
            }
        }
        if event == EVENT_SYSTEM_MINIMIZESTART {
            if let Some(shared) = cover_shared_ref() {
                if shared.minimize_to_tray.load(Ordering::Acquire) {
                    let owner = st.owner_hwnd;
                    st.main_was_hidden = true;
                    st.main_auto_shown_ms = 0;
                    COVER_UI.with(|c| c.set(st));
                    shared.self_hiding_until_ms.store(now + 300, Ordering::Release);
                    unsafe { ShowWindow(owner, SW_HIDE); }
                }
            }
        }
    } else {
        if event == EVENT_SYSTEM_MOVESIZESTART {
            st.in_movesize = true;
            COVER_UI.with(|c| c.set(st));
            return;
        }
        if event == EVENT_SYSTEM_MOVESIZEEND {
            st.in_movesize = false;
            COVER_UI.with(|c| c.set(st));
            if let Some(shared) = cover_shared_ref() {
                shared.probe_requested.store(true, Ordering::Release);
                signal_watcher_wake(shared);
            }
        }
        sync_cover_ui(event == EVENT_SYSTEM_MOVESIZEEND || event == EVENT_SYSTEM_MINIMIZEEND || event == EVENT_OBJECT_SHOW);
    }
}

extern "system" fn idle_wake_event_cb(
    _hook: HWINEVENTHOOK,
    event: DWORD,
    _hwnd: HWND,
    id_object: LONG,
    _id_child: LONG,
    _tid: DWORD,
    _time: DWORD,
) {
    if id_object == 0 && (event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_SHOW || event == EVENT_SYSTEM_MINIMIZEEND) {
        INSTANT_WAKE_REQUESTED.store(true, Ordering::Release);
    }
}

struct CoverThreadHandle {
    shared: Arc<CoverShared>,
    join: Option<thread::JoinHandle<()>>,
}

impl CoverThreadHandle {
    fn spawn(pid: DWORD, cfg: &Config, initial_dark: bool, wake_event: HANDLE, suppress_initial_show: bool) -> Option<Self> {
        let ready_event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if ready_event.is_null() {
            return None;
        }
        let shared = Arc::new(CoverShared {
            kakao_pid: pid,
            banner_dip: cfg.banner_height_dip,
            sidebar_dip: cfg.sidebar_width_dip,
            exclude_from_capture: cfg.exclude_from_capture,
            prefer_child: !cfg.cover_mode.eq_ignore_ascii_case("popup"),
            block_webview2: cfg.block_webview2,
            crop_ghost_resize: cfg.crop_ghost_resize,
            enabled: AtomicBool::new(cfg.cover_bottom_banner),
            crop_mode: AtomicBool::new(cfg.cover_mode.eq_ignore_ascii_case("crop")),
            main_curtain_active: AtomicBool::new(false),
            crop_active: AtomicBool::new(false),
            crop_rgn_left: AtomicI32::new(0),
            crop_rgn_top: AtomicI32::new(0),
            crop_rgn_right: AtomicI32::new(0),
            crop_rgn_bottom: AtomicI32::new(0),
            crop_corner_d: AtomicI32::new(0),
            crop_border_mode: AtomicI32::new(0),
            crop_ad_collapsed: AtomicBool::new(false),
            suppress_initial_show: AtomicBool::new(suppress_initial_show),
            solo_chat_on_notify: AtomicBool::new(cfg.solo_chat_on_notify),
            minimize_to_tray: AtomicBool::new(cfg.minimize_to_tray),
            disable_window_animations: AtomicBool::new(cfg.disable_window_animations),
            qt_needs_sync: AtomicBool::new(true),
            self_hiding_until_ms: AtomicU64::new(0),
            self_restoring_until_ms: AtomicU64::new(0),
            allow_main_until_ms: AtomicU64::new(0),
            woken_chat_hwnd: AtomicUsize::new(0),
            has_stashed_chats: AtomicBool::new(false),
            stashed_hwnds: Mutex::new(Vec::new()),
            solo_suppressed_count: AtomicUsize::new(0),
            owner_hwnd: AtomicUsize::new(0),
            logged_in: AtomicBool::new(false),
            dark_mode: AtomicBool::new(initial_dark),
            has_sidebar: AtomicBool::new(true),
            probe_requested: AtomicBool::new(false),
            cover_ready: AtomicBool::new(false),
            actual_child_mode: AtomicBool::new(false),
            ctrl_hwnd: AtomicUsize::new(0),
            wake_event: AtomicUsize::new(wake_event as usize),
            ready_event: AtomicUsize::new(ready_event as usize),
        });
        let s_clone = Arc::clone(&shared);
        let join = thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
            COVER_SHARED_PTR.with(|c| c.set(Arc::as_ptr(&s_clone)));
            COVER_UI.with(|c| c.set(CoverUiState {
                dark_mode: s_clone.dark_mode.load(Ordering::Acquire),
                ..CoverUiState::default()
            }));

            let hinst = unsafe { GetModuleHandleW(ptr::null()) };
            let ctrl_cls = to_wide("KakaoLightCtrlMsg");
            let cover_cls = to_wide("KakaoLightBannerCover");
            let ghost_cls = to_wide("KakaoLightGhostFrame");
            unsafe {
                let wc_ctrl = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                    style: 0,
                    lpfn_wnd_proc: ctrl_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: ctrl_cls.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                RegisterClassExW(&wc_ctrl);

                let wc_cover = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfn_wnd_proc: cover_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: cover_cls.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                RegisterClassExW(&wc_cover);

                let wc_ghost = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfn_wnd_proc: ghost_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: ghost_cls.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                RegisterClassExW(&wc_ghost);
            }

            let ctrl_hwnd = unsafe {
                CreateWindowExW(
                    0,
                    ctrl_cls.as_ptr(),
                    ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    hinst,
                    ptr::null_mut(),
                )
            };

            let mut st = COVER_UI.with(|c| c.get());
            st.ctrl_hwnd = ctrl_hwnd;
            COVER_UI.with(|c| c.set(st));
            s_clone.ctrl_hwnd.store(ctrl_hwnd as usize, Ordering::Release);

            let mut hooks: Vec<HWINEVENTHOOK> = Vec::new();
            unsafe {
                let h1 = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, ptr::null_mut(), cover_win_event_cb, s_clone.kakao_pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h1.is_null() { hooks.push(h1); }
                let h2 = SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, ptr::null_mut(), cover_win_event_cb, s_clone.kakao_pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h2.is_null() { hooks.push(h2); }
                let h3 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), cover_win_event_cb, s_clone.kakao_pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h3.is_null() { hooks.push(h3); }
                let h4 = SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, ptr::null_mut(), cover_win_event_cb, s_clone.kakao_pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h4.is_null() { hooks.push(h4); }
            }

            let ev = s_clone.ready_event.load(Ordering::Acquire) as HANDLE;
            if !ev.is_null() {
                unsafe { SetEvent(ev); }
            }

            if !ctrl_hwnd.is_null() {
                unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            for hk in hooks {
                unsafe { UnhookWinEvent(hk); }
            }
            let mut st_end = COVER_UI.with(|c| c.get());
            destroy_ghost_window_ui();
            clear_main_crop_ui(&mut st_end, &s_clone, true);
            detach_and_destroy_cover(&mut st_end);
            if !ctrl_hwnd.is_null() {
                unsafe {
                    KillTimer(ctrl_hwnd, TIMER_ID_CROP_REFRESH);
                    DestroyWindow(ctrl_hwnd);
                }
            }
            s_clone.ctrl_hwnd.store(0, Ordering::Release);
            COVER_SHARED_PTR.with(|c| c.set(ptr::null()));
        });

        unsafe {
            WaitForSingleObject(ready_event, 2000);
            CloseHandle(ready_event);
        }
        shared.ready_event.store(0, Ordering::Release);
        Some(Self { shared, join: Some(join) })
    }

    fn notify_sync(&self, force_geometry: bool) {
        let ctrl = self.shared.ctrl_hwnd.load(Ordering::Acquire) as HWND;
        if !ctrl.is_null() {
            unsafe { PostMessageW(ctrl, WM_APP_SYNC, if force_geometry { 1 } else { 0 }, 0); }
        }
    }

    fn stop(mut self) {
        let ctrl = self.shared.ctrl_hwnd.load(Ordering::Acquire) as HWND;
        if !ctrl.is_null() {
            unsafe { PostMessageW(ctrl, WM_APP_QUIT, 0, 0); }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn pump_messages() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        for _ in 0..256 {
            if PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ============================================================================
// Custom Proxy System Tray Icon (Watcher Thread — zero Cover-thread blocking!)
// - Left-click: toggle KakaoTalk Main UI + open chat windows (restores Z-order)
// - Right-click: Toggle / Toggle-Chats / Toggle-Cover / Reload-Icon / Open-Dir / Restart / Quit
// - Explorer restart resilient via TaskbarCreated broadcast
// ============================================================================
const TRAY_ACTION_NONE: u32 = 0;
const TRAY_ACTION_TOGGLE: u32 = 1;
const TRAY_ACTION_MENU: u32 = 2;
const TRAY_ACTION_READD: u32 = 3;
const TRAY_ACTION_SHOW_FORCE: u32 = 4;
const TRAY_ACTION_HOTKEY: u32 = 5;

const IDM_TOGGLE: u32 = 1001;
const IDM_TOGGLE_CHATS: u32 = 1002;
const IDM_RELOAD_ICON: u32 = 1004;
const IDM_OPEN_DIR: u32 = 1005;
const IDM_RESTART: u32 = 1006;
const IDM_QUIT_KAKAO: u32 = 1007;
const IDM_TOGGLE_SOLO_CHAT: u32 = 1008;
const IDM_TOGGLE_MIN_TRAY: u32 = 1009;
const IDM_TOGGLE_NO_FLASH: u32 = 1010;
const IDM_TOGGLE_HIDE_ORIG_TRAY: u32 = 1011;
const IDM_TOGGLE_HOTKEY: u32 = 1012;
const IDM_TOGGLE_SILENT_SEND: u32 = 1013;
const IDM_TOGGLE_NO_ANIM: u32 = 1014;
const IDM_AD_MODE_CROP: u32 = 1015;
const IDM_AD_MODE_COVER: u32 = 1016;
const IDM_AD_MODE_OFF: u32 = 1017;
const IDM_TOGGLE_HEIC_DROP: u32 = 1018;
const IDM_HOTKEY_CUSTOM: u32 = 1020;
const IDM_HOTKEY_DISABLE: u32 = 1021;
const IDM_GAME_GUARD_AUTO: u32 = 1022;
const IDM_GAME_GUARD_EXCLUSIVE: u32 = 1023;
const IDM_GAME_GUARD_OFF: u32 = 1024;
const IDM_TOGGLE_SYNC_GUARD: u32 = 1025;
const IDM_TOGGLE_EMO_PROMO: u32 = 1026;
const IDM_GAME_GUARD_TWO_POINT: u32 = 1027;
const IDM_HOTKEY_PRESET_BASE: u32 = 1100;

const HOTKEY_PRESETS: [&str; 12] = [
    "Alt+`",
    "Alt+K",
    "Alt+Q",
    "Alt+W",
    "Alt+T",
    "Alt+C",
    "Alt+X",
    "Alt+Z",
    "Alt+1",
    "Alt+2",
    "Alt+F1",
    "Alt+F2",
];

static TASKBAR_CREATED_MSG: AtomicUsize = AtomicUsize::new(0);
static SHELL_HOOK_MSG: AtomicUsize = AtomicUsize::new(0);
static SHELL_HOOK_KAKAO_PID: AtomicUsize = AtomicUsize::new(0);
static SUPPRESS_FLASH_ENABLED: AtomicBool = AtomicBool::new(true);
static PENDING_FLASH_HWND: AtomicUsize = AtomicUsize::new(0);
static HOTKEY_CAPTURE_OPEN: AtomicBool = AtomicBool::new(false);
static POWER_SUSPENDED_FLAG: AtomicBool = AtomicBool::new(false);
static POWER_RESUMED_FLAG: AtomicBool = AtomicBool::new(false);
static SESSION_UNLOCKED_FLAG: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TRAY_PENDING_ACTION: Cell<u32> = Cell::new(TRAY_ACTION_NONE);
}

fn is_visible_taskbar_kakao_window(h: HWND) -> bool {
    if h.is_null() || unsafe { IsWindow(h) == 0 || IsWindowVisible(h) == 0 } {
        return false;
    }
    let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) as DWORD };
    if (ex & WS_EX_TOOLWINDOW) != 0 {
        return false;
    }
    let cls = hwnd_class_name(h);
    if !cls.contains("QWindowIcon") {
        return false;
    }
    let ttl = hwnd_window_text(h);
    !ttl.is_empty() && ttl != "KakaoTalkUI"
}

fn stop_window_flash(hwnd: HWND) {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return;
    }
    let fwi = FLASHWINFO {
        cb_size: std::mem::size_of::<FLASHWINFO>() as UINT,
        hwnd,
        dw_flags: FLASHW_STOP,
        u_count: 0,
        dw_timeout: 0,
    };
    unsafe { FlashWindowEx(&fwi); }
}

fn stop_flash_all_kakao_windows(pid: DWORD) {
    let scan = scan_kakao_windows(pid);
    let fg = unsafe { GetForegroundWindow() };
    for &h in &scan.all_hwnds {
        if h != fg && is_visible_taskbar_kakao_window(h) {
            stop_window_flash(h);
        }
    }
}

extern "system" fn tray_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let sh_msg = SHELL_HOOK_MSG.load(Ordering::Relaxed) as UINT;
    // Listen ONLY to HSHELL_FLASH (0x8006) — never HSHELL_REDRAW (0x0006):
    // FlashWindowEx(FLASHW_STOP) emits HSHELL_REDRAW and NEVER HSHELL_FLASH,
    // so self-feedback ping-pong loops are structurally impossible!
    if sh_msg != 0 && msg == sh_msg && (wparam as DWORD) == HSHELL_FLASH {
        if SUPPRESS_FLASH_ENABLED.load(Ordering::Acquire) {
            let target_pid = SHELL_HOOK_KAKAO_PID.load(Ordering::Acquire) as DWORD;
            let fl_hwnd = lparam as HWND;
            if target_pid != 0 && !fl_hwnd.is_null() && unsafe { IsWindowVisible(fl_hwnd) != 0 } {
                let mut fl_pid: DWORD = 0;
                unsafe { GetWindowThreadProcessId(fl_hwnd, &mut fl_pid); }
                if fl_pid == target_pid {
                    stop_window_flash(fl_hwnd);
                    PENDING_FLASH_HWND.store(fl_hwnd as usize, Ordering::Release);
                    // One-shot 60ms confirmation timer (immediately killed on fire, zero polling!)
                    unsafe { SetTimer(hwnd, TIMER_ID_FLASH_FOLLOWUP, 60, ptr::null()); }
                }
            }
        }
        return 0;
    }
    if msg == WM_TIMER && wparam == TIMER_ID_FLASH_FOLLOWUP {
        unsafe { KillTimer(hwnd, TIMER_ID_FLASH_FOLLOWUP); }
        if SUPPRESS_FLASH_ENABLED.load(Ordering::Acquire) {
            let fl_hwnd = PENDING_FLASH_HWND.swap(0, Ordering::AcqRel) as HWND;
            if !fl_hwnd.is_null()
                && unsafe { IsWindow(fl_hwnd) != 0 && IsWindowVisible(fl_hwnd) != 0 && GetForegroundWindow() != fl_hwnd }
            {
                stop_window_flash(fl_hwnd);
            }
        }
        return 0;
    }
    let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed) as UINT;
    if tb_msg != 0 && msg == tb_msg {
        TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_READD));
        return 0;
    }
    if msg == WM_HOTKEY && (wparam as i32) == HOTKEY_ID_TOGGLE {
        unsafe { AllowSetForegroundWindow(ASFW_ANY); }
        TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_HOTKEY));
        return 0;
    }
    if msg == WM_APP_SHOW_FORCE {
        TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_SHOW_FORCE));
        return 0;
    }
    if msg == WM_POWERBROADCAST {
        if wparam == PBT_APMSUSPEND {
            POWER_SUSPENDED_FLAG.store(true, Ordering::Release);
        } else if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
            POWER_RESUMED_FLAG.store(true, Ordering::Release);
        }
        return 1;
    }
    if msg == WM_WTSSESSION_CHANGE {
        if wparam == WTS_SESSION_UNLOCK {
            SESSION_UNLOCKED_FLAG.store(true, Ordering::Release);
        }
        return 0;
    }
    if msg == WM_APP_TRAY {
        if HOTKEY_CAPTURE_OPEN.load(Ordering::Acquire) {
            return 0;
        }
        let ev = (lparam as usize & 0xFFFF) as UINT;
        if ev == WM_LBUTTONUP {
            // Preserve the taskbar click's foreground activation right immediately
            unsafe { AllowSetForegroundWindow(ASFW_ANY); }
            TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_TOGGLE));
        } else if ev == WM_RBUTTONUP {
            TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_MENU));
        }
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn load_tray_icon_handle(base_dir: &Path, icon_cfg: &str, kakao_exe: &Path) -> (HANDLE, bool) {
    unsafe {
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);
        if !icon_cfg.trim().is_empty() {
            let raw = PathBuf::from(icon_cfg.trim());
            let resolved = if raw.is_absolute() { raw } else { base_dir.join(raw) };
            if resolved.is_file() {
                let wp = to_wide(&resolved.to_string_lossy());
                let h = LoadImageW(ptr::null_mut(), wp.as_ptr(), IMAGE_ICON, cx, cy, LR_LOADFROMFILE);
                if !h.is_null() {
                    return (h, true);
                }
            }
        }
        let wk = to_wide(&kakao_exe.to_string_lossy());
        let mut h_small: HANDLE = ptr::null_mut();
        if ExtractIconExW(wk.as_ptr(), 0, ptr::null_mut(), &mut h_small, 1) > 0 && !h_small.is_null() {
            return (h_small, true);
        }
        (LoadIconW(ptr::null_mut(), IDI_APPLICATION as *const u16), false)
    }
}

fn parse_hotkey_spec(spec: &str) -> Option<(UINT, UINT)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods: UINT = 0;
    let mut vk: UINT = 0;
    for raw in trimmed.split('+') {
        let tok = raw.trim().to_ascii_lowercase();
        if tok.is_empty() {
            continue;
        }
        match tok.as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "meta" | "super" => mods |= MOD_WIN,
            "space" => vk = 0x20,
            "tab" => vk = 0x09,
            "esc" | "escape" => vk = 0x1B,
            "ins" | "insert" => vk = 0x2D,
            "del" | "delete" => vk = 0x2E,
            "home" => vk = 0x24,
            "end" => vk = 0x23,
            "pgup" | "pageup" => vk = 0x21,
            "pgdn" | "pagedown" => vk = 0x22,
            "up" => vk = 0x26,
            "down" => vk = 0x28,
            "left" => vk = 0x25,
            "right" => vk = 0x27,
            "`" | "grave" | "tilde" => vk = 0xC0,
            "-" | "minus" => vk = 0xBD,
            "=" | "equal" => vk = 0xBB,
            "[" | "lbracket" => vk = 0xDB,
            "]" | "rbracket" => vk = 0xDD,
            "\\" | "backslash" => vk = 0xDC,
            ";" | "semicolon" => vk = 0xBA,
            "'" | "quote" => vk = 0xDE,
            "," | "comma" => vk = 0xBC,
            "." | "period" => vk = 0xBE,
            "/" | "slash" => vk = 0xBF,
            _ => {
                if tok.len() == 1 {
                    let b = tok.as_bytes()[0];
                    if b.is_ascii_lowercase() {
                        vk = b.to_ascii_uppercase() as UINT;
                    } else if b.is_ascii_digit() {
                        vk = b as UINT;
                    }
                } else if let Some(rest) = tok.strip_prefix('f') {
                    if let Ok(n) = rest.parse::<u32>() {
                        if (1..=24).contains(&n) {
                            vk = 0x6F + n;
                        }
                    }
                }
            }
        }
    }
    if mods != 0 && vk != 0 {
        Some((mods | MOD_NOREPEAT, vk))
    } else {
        None
    }
}

fn vk_to_key_name(vk: UINT) -> Option<String> {
    if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    if (0x70..=0x87).contains(&vk) {
        return Some(format!("F{}", vk - 0x6F));
    }
    let s = match vk {
        0x20 => "Space",
        0x09 => "Tab",
        0x2D => "Insert",
        0x2E => "Delete",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x26 => "Up",
        0x28 => "Down",
        0x25 => "Left",
        0x27 => "Right",
        0xC0 => "`",
        0xBD => "-",
        0xBB => "=",
        0xDB => "[",
        0xDD => "]",
        0xDC => "\\",
        0xBA => ";",
        0xDE => "'",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        _ => return None,
    };
    Some(s.to_string())
}

fn format_hotkey_spec(mods: UINT, vk: UINT) -> Option<String> {
    let key = vk_to_key_name(vk)?;
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if (mods & MOD_CONTROL) != 0 { parts.push("Ctrl"); }
    if (mods & MOD_ALT) != 0 { parts.push("Alt"); }
    if (mods & MOD_SHIFT) != 0 { parts.push("Shift"); }
    if (mods & MOD_WIN) != 0 { parts.push("Win"); }
    if parts.is_empty() {
        return None;
    }
    parts.push(&key);
    Some(parts.join("+"))
}

fn is_modifier_vk(vk: UINT) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

fn is_reserved_system_hotkey(mods: UINT, vk: UINT) -> bool {
    let m = mods & (MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN);
    (m == MOD_ALT && matches!(vk, 0x73 | 0x09 | 0x1B | 0x20))
        || (m == (MOD_CONTROL | MOD_ALT) && vk == 0x2E)
        || (m == MOD_WIN && vk == 0x4C)
}

fn current_modifier_mask() -> UINT {
    let mut mods: UINT = 0;
    unsafe {
        if GetKeyState(0x12) < 0 { mods |= MOD_ALT; }
        if GetKeyState(0x11) < 0 { mods |= MOD_CONTROL; }
        if GetKeyState(0x10) < 0 { mods |= MOD_SHIFT; }
        if GetKeyState(0x5B) < 0 || GetKeyState(0x5C) < 0 { mods |= MOD_WIN; }
    }
    mods
}

struct HotkeyDlgState {
    tray_hwnd: HWND,
    dark: bool,
    preview: String,
    status: String,
    is_error: bool,
    done: bool,
    chosen: Option<(String, UINT, UINT)>,
}

thread_local! {
    static HOTKEY_DLG_STATE: std::cell::RefCell<HotkeyDlgState> = std::cell::RefCell::new(HotkeyDlgState {
        tray_hwnd: ptr::null_mut(),
        dark: true,
        preview: String::new(),
        status: String::new(),
        is_error: false,
        done: false,
        chosen: None,
    });
}

extern "system" fn hotkey_capture_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SYSCOMMAND => {
            if (wparam & 0xFFF0) == SC_KEYMENU {
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR | WM_SYSCHAR => 0,
        WM_KEYUP | WM_SYSKEYUP => {
            let mods = current_modifier_mask();
            let preview = if mods != 0 {
                let mut parts: Vec<&str> = Vec::new();
                if (mods & MOD_CONTROL) != 0 { parts.push("Ctrl"); }
                if (mods & MOD_ALT) != 0 { parts.push("Alt"); }
                if (mods & MOD_SHIFT) != 0 { parts.push("Shift"); }
                if (mods & MOD_WIN) != 0 { parts.push("Win"); }
                format!("{} + ...", parts.join("+"))
            } else {
                "단축키를 누르세요 (예: Alt+`)".to_string()
            };
            HOTKEY_DLG_STATE.with(|s| {
                let mut st = s.borrow_mut();
                if !st.done {
                    st.preview = preview;
                }
            });
            unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let mut vk = wparam as UINT;
            if vk == 0xE5 {
                let sc = ((lparam >> 16) & 0xFF) as UINT;
                vk = unsafe { MapVirtualKeyW(sc, MAPVK_VSC_TO_VK) };
            }
            let mods = current_modifier_mask();
            if vk == 0x1B && mods == 0 {
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.done = true;
                    st.chosen = None;
                });
                unsafe { DestroyWindow(hwnd); }
                return 0;
            }
            if is_modifier_vk(vk) {
                let mut parts: Vec<&str> = Vec::new();
                if (mods & MOD_CONTROL) != 0 { parts.push("Ctrl"); }
                if (mods & MOD_ALT) != 0 { parts.push("Alt"); }
                if (mods & MOD_SHIFT) != 0 { parts.push("Shift"); }
                if (mods & MOD_WIN) != 0 { parts.push("Win"); }
                let preview = if parts.is_empty() {
                    "단축키를 누르세요 (예: Alt+`)".to_string()
                } else {
                    format!("{} + ...", parts.join("+"))
                };
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.preview = preview;
                    st.is_error = false;
                });
                unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
                return 0;
            }
            if mods == 0 {
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.status = "Alt / Ctrl / Shift / Win 조합키와 함께 눌러주세요. (ESC: 취소)".to_string();
                    st.is_error = true;
                });
                unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
                return 0;
            }
            if is_reserved_system_hotkey(mods, vk) {
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.status = "Windows 시스템 예약 키는 사용할 수 없습니다. 다른 키를 눌러주세요.".to_string();
                    st.is_error = true;
                });
                unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
                return 0;
            }
            let spec = match format_hotkey_spec(mods, vk) {
                Some(v) => v,
                None => {
                    HOTKEY_DLG_STATE.with(|s| {
                        let mut st = s.borrow_mut();
                        st.status = "지원하지 않는 키입니다. 영문/숫자/F1~F12/기호 키를 눌러주세요.".to_string();
                        st.is_error = true;
                    });
                    unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
                    return 0;
                }
            };
            let tray_hwnd = HOTKEY_DLG_STATE.with(|s| s.borrow().tray_hwnd);
            let reg_mods = mods | MOD_NOREPEAT;
            let ok = unsafe { RegisterHotKey(tray_hwnd, HOTKEY_ID_TOGGLE, reg_mods, vk) } != 0;
            if ok {
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.done = true;
                    st.chosen = Some((spec, reg_mods, vk));
                });
                unsafe { DestroyWindow(hwnd); }
            } else {
                HOTKEY_DLG_STATE.with(|s| {
                    let mut st = s.borrow_mut();
                    st.preview = spec.clone();
                    st.status = format!("'{}' 는 다른 앱에서 이미 사용 중입니다. 다른 키를 눌러주세요.", spec);
                    st.is_error = true;
                });
                unsafe { InvalidateRect(hwnd, ptr::null(), 0); }
            }
            0
        }
        WM_CLOSE => {
            HOTKEY_DLG_STATE.with(|s| {
                let mut st = s.borrow_mut();
                st.done = true;
                st.chosen = None;
            });
            unsafe { DestroyWindow(hwnd); }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let (dark, preview, status, is_error) = HOTKEY_DLG_STATE.with(|s| {
                let st = s.borrow();
                (st.dark, st.preview.clone(), st.status.clone(), st.is_error)
            });
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut rc);
                let dpi = GetDpiForWindow(hwnd);
                let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
                let s = |v: i32| (v as f64 * scale).round() as i32;

                let (bg_col, box_col, border_col, fg_col, sub_col, err_col) = if dark {
                    (rgb(32, 32, 32), rgb(45, 45, 45), rgb(78, 78, 78), rgb(245, 245, 245), rgb(176, 176, 176), rgb(255, 138, 101))
                } else {
                    (rgb(249, 249, 249), rgb(255, 255, 255), rgb(208, 208, 208), rgb(26, 26, 26), rgb(96, 96, 96), rgb(198, 40, 40))
                };
                let b_bg = CreateSolidBrush(bg_col);
                FillRect(hdc, &rc, b_bg);
                DeleteObject(b_bg);

                let box_rc = RECT {
                    left: s(22),
                    top: s(20),
                    right: rc.right - s(22),
                    bottom: s(78),
                };
                let b_box = CreateSolidBrush(box_col);
                let b_brd = CreateSolidBrush(border_col);
                FillRect(hdc, &box_rc, b_box);
                FrameRect(hdc, &box_rc, b_brd);
                DeleteObject(b_box);
                DeleteObject(b_brd);

                SetBkMode(hdc, TRANSPARENT);
                let font_face = to_wide("Malgun Gothic");
                let f_big = CreateFontW(-s(18), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, font_face.as_ptr());
                let f_sub = CreateFontW(-s(12), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, font_face.as_ptr());

                let old_f = SelectObject(hdc, f_big);
                SetTextColor(hdc, fg_col);
                let mut tr_big = box_rc;
                let w_prev = to_wide(&preview);
                DrawTextW(hdc, w_prev.as_ptr(), -1, &mut tr_big, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

                SelectObject(hdc, f_sub);
                SetTextColor(hdc, if is_error { err_col } else { sub_col });
                let mut tr_sub = RECT {
                    left: s(20),
                    top: s(90),
                    right: rc.right - s(20),
                    bottom: rc.bottom - s(14),
                };
                let w_stat = to_wide(&status);
                DrawTextW(hdc, w_stat.as_ptr(), -1, &mut tr_sub, DT_CENTER | DT_WORDBREAK);

                SelectObject(hdc, old_f);
                DeleteObject(f_big);
                DeleteObject(f_sub);
                EndPaint(hwnd, &ps);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn capture_hotkey_dialog(tray_hwnd: HWND, current_spec: &str) -> Option<(String, UINT, UINT)> {
    HOTKEY_CAPTURE_OPEN.store(true, Ordering::Release);
    let dark = is_windows_dark_mode();
    HOTKEY_DLG_STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.tray_hwnd = tray_hwnd;
        st.dark = dark;
        st.preview = if current_spec.is_empty() {
            "단축키를 누르세요 (예: Alt+`)".to_string()
        } else {
            format!("현재: {}", current_spec)
        };
        st.status = "원하는 조합키(예: Alt+Q, Alt+`, Ctrl+Shift+K)를 누르세요.\n취소하려면 ESC를 누르세요.".to_string();
        st.is_error = false;
        st.done = false;
        st.chosen = None;
    });

    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let cls = to_wide("KakaoLightHotkeyDlg");
        let wc = WNDCLASSEXW {
            cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: hotkey_capture_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: ptr::null_mut(),
            h_cursor: LoadCursorW(ptr::null_mut(), IDC_ARROW as *const u16),
            hbr_background: ptr::null_mut(),
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: cls.as_ptr(),
            h_icon_sm: ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let title = to_wide("KakaoLight - 전역 단축키 설정");
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        let w = 420;
        let h = 180;
        let dlg = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_BORDER,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null_mut(),
        );
        if dlg.is_null() {
            HOTKEY_CAPTURE_OPEN.store(false, Ordering::Release);
            return None;
        }
        let dpi = GetDpiForWindow(dlg);
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        let rw = (400.0 * scale).round() as i32;
        let rh = (176.0 * scale).round() as i32;
        if dark {
            let dark_on: BOOL = 1;
            DwmSetWindowAttribute(dlg, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_on as *const BOOL as *const c_void, 4);
        }
        SetWindowPos(dlg, HWND_TOPMOST, (sw - rw) / 2, (sh - rh) / 2, rw, rh, SWP_SHOWWINDOW);
        SetForegroundWindow(dlg);
        SetActiveWindow(dlg);

        let mut msg: MSG = std::mem::zeroed();
        while !HOTKEY_DLG_STATE.with(|s| s.borrow().done) && IsWindow(dlg) != 0 {
            if GetMessageW(&mut msg, ptr::null_mut(), 0, 0) <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(dlg) != 0 {
            DestroyWindow(dlg);
        }
    }

    HOTKEY_CAPTURE_OPEN.store(false, Ordering::Release);
    TRAY_PENDING_ACTION.with(|c| c.set(TRAY_ACTION_NONE));
    HOTKEY_DLG_STATE.with(|s| s.borrow_mut().chosen.take())
}

struct TrayIcon {
    hwnd: HWND,
    hicon: HANDLE,
    owns_icon: bool,
    added: bool,
    shell_hooked: bool,
    wts_registered: bool,
    hotkey_registered: bool,
    hotkey_spec: String,
    hotkey_parsed: Option<(UINT, UINT)>,
    tooltip: String,
}

impl TrayIcon {
    fn create(
        base_dir: &Path,
        icon_cfg: &str,
        kakao_exe: &Path,
        kakao_pid: DWORD,
        suppress_flash: bool,
        hotkey_spec: &str,
    ) -> Option<Self> {
        unsafe {
            let tb_name = to_wide("TaskbarCreated");
            let tb_msg = RegisterWindowMessageW(tb_name.as_ptr());
            TASKBAR_CREATED_MSG.store(tb_msg as usize, Ordering::Relaxed);

            let sh_name = to_wide("SHELLHOOK");
            let sh_msg = RegisterWindowMessageW(sh_name.as_ptr());
            SHELL_HOOK_MSG.store(sh_msg as usize, Ordering::Relaxed);
            SHELL_HOOK_KAKAO_PID.store(kakao_pid as usize, Ordering::Release);
            SUPPRESS_FLASH_ENABLED.store(suppress_flash, Ordering::Release);

            let hinst = GetModuleHandleW(ptr::null());
            let cls = to_wide("KakaoLightTrayHost");
            let wc = WNDCLASSEXW {
                cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                style: 0,
                lpfn_wnd_proc: tray_wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: ptr::null_mut(),
                h_cursor: ptr::null_mut(),
                hbr_background: ptr::null_mut(),
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: cls.as_ptr(),
                h_icon_sm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            // Top-level hidden WS_POPUP (NOT HWND_MESSAGE) so TaskbarCreated, SHELLHOOK & WM_HOTKEY arrive!
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                cls.as_ptr(),
                ptr::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }
            let shell_hooked = RegisterShellHookWindow(hwnd) != 0;
            if !shell_hooked {
                log_line(base_dir, &format!("Failed to register SHELLHOOK window on create (err={})", GetLastError()));
            }
            let wts_registered = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
            let hotkey_parsed = parse_hotkey_spec(hotkey_spec);
            let mut hotkey_registered = false;
            if let Some((mods, vk)) = hotkey_parsed {
                if RegisterHotKey(hwnd, HOTKEY_ID_TOGGLE, mods, vk) != 0 {
                    hotkey_registered = true;
                    log_line(base_dir, &format!("Registered global toggle hotkey: {}", hotkey_spec));
                } else {
                    log_line(base_dir, &format!("Failed to register hotkey '{}' (err={})", hotkey_spec, GetLastError()));
                }
            }
            let (hicon, owns_icon) = load_tray_icon_handle(base_dir, icon_cfg, kakao_exe);
            let mut tray = Self {
                hwnd,
                hicon,
                owns_icon,
                added: false,
                shell_hooked,
                wts_registered,
                hotkey_registered,
                hotkey_spec: hotkey_spec.trim().to_string(),
                hotkey_parsed,
                tooltip: "KakaoLight".to_string(),
            };
            tray.add_or_modify(NIM_ADD);
            Some(tray)
        }
    }

    fn rehook_shell(&mut self, base_dir: &Path) -> bool {
        if self.hwnd.is_null() {
            return false;
        }
        unsafe {
            if self.shell_hooked {
                DeregisterShellHookWindow(self.hwnd);
                self.shell_hooked = false;
            }
            self.shell_hooked = RegisterShellHookWindow(self.hwnd) != 0;
            if !self.shell_hooked {
                log_line(base_dir, &format!("Failed to re-register SHELLHOOK window (err={})", GetLastError()));
            }
            self.shell_hooked
        }
    }

    fn set_hotkey_enabled(&mut self, enable: bool) -> bool {
        if enable {
            if self.hotkey_registered {
                return true;
            }
            if let Some((mods, vk)) = self.hotkey_parsed {
                if unsafe { RegisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE, mods, vk) } != 0 {
                    self.hotkey_registered = true;
                    return true;
                }
            }
            false
        } else {
            if self.hotkey_registered {
                unsafe { UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE); }
                self.hotkey_registered = false;
            }
            false
        }
    }

    fn change_hotkey(&mut self, base_dir: &Path, new_spec: &str) -> bool {
        let trimmed = new_spec.trim();
        let was_reg = self.hotkey_registered;
        let old_parsed = self.hotkey_parsed;
        let old_spec = self.hotkey_spec.clone();

        if trimmed.is_empty() {
            if was_reg {
                unsafe { UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE); }
            }
            self.hotkey_registered = false;
            self.hotkey_spec.clear();
            self.hotkey_parsed = None;
            save_config_string_field(base_dir, "toggle_hotkey", "");
            log_line(base_dir, "Disabled global toggle hotkey via tray menu");
            return true;
        }

        let (mods, vk) = match parse_hotkey_spec(trimmed) {
            Some(p) => p,
            None => return false,
        };
        if was_reg {
            unsafe { UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE); }
            self.hotkey_registered = false;
        }
        if unsafe { RegisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE, mods, vk) } != 0 {
            let norm = format_hotkey_spec(mods, vk).unwrap_or_else(|| trimmed.to_string());
            self.hotkey_registered = true;
            self.hotkey_spec = norm.clone();
            self.hotkey_parsed = Some((mods, vk));
            save_config_string_field(base_dir, "toggle_hotkey", &norm);
            log_line(base_dir, &format!("Changed global toggle hotkey -> {}", norm));
            true
        } else {
            if was_reg {
                if let Some((om, ov)) = old_parsed {
                    if unsafe { RegisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE, om, ov) } != 0 {
                        self.hotkey_registered = true;
                    }
                }
            }
            let msg = if old_spec.is_empty() {
                format!("'{}' 단축키는 이미 다른 프로그램에서 사용 중입니다.", trimmed)
            } else {
                format!("'{}' 단축키는 이미 다른 프로그램에서 사용 중입니다.\n기존 단축키({})를 유지합니다.", trimmed, old_spec)
            };
            let w_msg = to_wide(&msg);
            let w_cap = to_wide("KakaoLight - 단축키 충돌");
            unsafe { MessageBoxW(ptr::null_mut(), w_msg.as_ptr(), w_cap.as_ptr(), MB_OK | MB_ICONWARNING | MB_TOPMOST); }
            false
        }
    }

    fn capture_and_set_hotkey(&mut self, base_dir: &Path) {
        let was_reg = self.hotkey_registered;
        let old_parsed = self.hotkey_parsed;
        if was_reg {
            unsafe { UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE); }
            self.hotkey_registered = false;
        }
        if let Some((spec, mods, vk)) = capture_hotkey_dialog(self.hwnd, &self.hotkey_spec) {
            self.hotkey_registered = true;
            self.hotkey_spec = spec.clone();
            self.hotkey_parsed = Some((mods, vk));
            save_config_string_field(base_dir, "toggle_hotkey", &spec);
            log_line(base_dir, &format!("Captured and saved global toggle hotkey -> {}", spec));
        } else if was_reg {
            if let Some((om, ov)) = old_parsed {
                if unsafe { RegisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE, om, ov) } != 0 {
                    self.hotkey_registered = true;
                }
            }
        }
    }

    fn build_nid(&self, flags: UINT) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cb_size = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
        nid.hwnd = self.hwnd;
        nid.u_id = 1;
        nid.u_flags = flags;
        nid.u_callback_message = WM_APP_TRAY;
        nid.h_icon = self.hicon;
        let tip = to_wide(&self.tooltip);
        let max_copy = nid.sz_tip.len().saturating_sub(1);
        let copy_len = tip.len().min(max_copy);
        nid.sz_tip[..copy_len].copy_from_slice(&tip[..copy_len]);
        nid.sz_tip[copy_len] = 0;
        nid
    }

    fn set_tooltip(&mut self, text: &str) {
        if self.tooltip == text {
            return;
        }
        self.tooltip = text.to_string();
        if self.added {
            let nid = self.build_nid(NIF_TIP);
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid); }
        }
    }

    fn add_or_modify(&mut self, op: DWORD) {
        let nid = self.build_nid(NIF_MESSAGE | NIF_ICON | NIF_TIP);
        let ok = unsafe { Shell_NotifyIconW(op, &nid) } != 0;
        if op == NIM_ADD && ok {
            self.added = true;
        }
    }

    fn reload_icon(&mut self, base_dir: &Path, icon_cfg: &str, kakao_exe: &Path) {
        let (new_icon, new_owns) = load_tray_icon_handle(base_dir, icon_cfg, kakao_exe);
        if !new_icon.is_null() {
            if self.owns_icon && !self.hicon.is_null() {
                unsafe { DestroyIcon(self.hicon); }
            }
            self.hicon = new_icon;
            self.owns_icon = new_owns;
            self.add_or_modify(if self.added { NIM_MODIFY } else { NIM_ADD });
        }
    }

    fn show_context_menu(
        &self,
        any_shown: bool,
        game_paused: bool,
        game_pause_mode: game_guard::GamePauseMode,
        two_point_assist_enabled: bool,
        sync_guard_enabled: bool,
        toggle_chats: bool,
        solo_chat_on_notify: bool,
        minimize_to_tray: bool,
        suppress_flash: bool,
        hide_orig_tray: bool,
        cover_enabled: bool,
        crop_mode: bool,
        dismiss_emoticon_promo: bool,
        silent_send_default: bool,
        auto_convert_heic_drop: bool,
        disable_window_animations: bool,
    ) -> u32 {
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return 0;
            }
            let toggle_label = if game_paused {
                if !self.hotkey_spec.is_empty() && self.hotkey_registered {
                    format!("카카오톡 즉시 재개 (게임 중 일시정지)\t{}", self.hotkey_spec)
                } else {
                    "카카오톡 즉시 재개 (게임 중 일시정지)".to_string()
                }
            } else if !self.hotkey_spec.is_empty() && self.hotkey_registered {
                if any_shown {
                    format!("카카오톡 숨기기\t{}", self.hotkey_spec)
                } else {
                    format!("카카오톡 열기\t{}", self.hotkey_spec)
                }
            } else if any_shown {
                "카카오톡 숨기기".to_string()
            } else {
                "카카오톡 열기".to_string()
            };
            let w_toggle = to_wide(&toggle_label);
            let w_chats = to_wide("채팅창 함께 토글");
            let w_solo = to_wide("알림 클릭 시 채팅창만 열기");
            let w_min = to_wide("메인창 최소화 시 트레이로");
            let w_flash = to_wide("작업표시줄 깜박임 차단");
            let w_orig_tray = to_wide("원본 카톡 트레이 숨기기");
            let w_hotkey = to_wide(&format!(
                "단축키 사용 ({})",
                if self.hotkey_spec.is_empty() { "없음" } else { &self.hotkey_spec }
            ));
            let w_silent_send = to_wide("기본 조용히 보내기");
            let w_heic_drop = to_wide("HEIC → JPG 자동 변환 (드랍)");
            let w_no_anim = to_wide("창 애니메이션 끄기");
            let w_sync_guard = to_wide("동기화 먹통 자동 복구");
            let w_emo_promo = to_wide("이모티콘 광고 팝업 자동 닫기");
            let w_reload = to_wide("트레이 아이콘 새로고침");
            let w_dir = to_wide("KakaoLight 폴더 열기");
            let w_restart = to_wide("카카오톡 재시작");
            let w_quit = to_wide("카카오톡 종료");

            AppendMenuW(hmenu, MF_STRING, IDM_TOGGLE as usize, w_toggle.as_ptr());
            SetMenuDefaultItem(hmenu, IDM_TOGGLE, 0);
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(
                hmenu,
                MF_STRING | if toggle_chats { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_CHATS as usize,
                w_chats.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if solo_chat_on_notify { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_SOLO_CHAT as usize,
                w_solo.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if minimize_to_tray { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_MIN_TRAY as usize,
                w_min.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if suppress_flash { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_NO_FLASH as usize,
                w_flash.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if hide_orig_tray { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_HIDE_ORIG_TRAY as usize,
                w_orig_tray.as_ptr(),
            );
            if self.hotkey_parsed.is_some() {
                AppendMenuW(
                    hmenu,
                    MF_STRING | if self.hotkey_registered { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_TOGGLE_HOTKEY as usize,
                    w_hotkey.as_ptr(),
                );
            }
            let hsub = CreatePopupMenu();
            if !hsub.is_null() {
                for (idx, preset) in HOTKEY_PRESETS.iter().enumerate() {
                    let is_cur = !self.hotkey_spec.is_empty() && self.hotkey_spec.eq_ignore_ascii_case(preset);
                    let label = if *preset == "Alt+`" {
                        format!("{} (기본)", preset)
                    } else {
                        (*preset).to_string()
                    };
                    let w_item = to_wide(&label);
                    AppendMenuW(
                        hsub,
                        MF_STRING | if is_cur { MF_CHECKED } else { MF_UNCHECKED },
                        (IDM_HOTKEY_PRESET_BASE + idx as u32) as usize,
                        w_item.as_ptr(),
                    );
                }
                AppendMenuW(hsub, MF_SEPARATOR, 0, ptr::null());
                let w_custom = to_wide("직접 키 입력...");
                AppendMenuW(hsub, MF_STRING, IDM_HOTKEY_CUSTOM as usize, w_custom.as_ptr());
                AppendMenuW(hsub, MF_SEPARATOR, 0, ptr::null());
                let w_off = to_wide("단축키 사용 안 함");
                AppendMenuW(
                    hsub,
                    MF_STRING | if self.hotkey_spec.is_empty() { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_HOTKEY_DISABLE as usize,
                    w_off.as_ptr(),
                );
                let w_sub_lbl = to_wide(if self.hotkey_spec.is_empty() {
                    "단축키 설정 (없음)"
                } else {
                    "단축키 변경"
                });
                AppendMenuW(hmenu, MF_POPUP, hsub as usize, w_sub_lbl.as_ptr());
            }
            let hsub_ad = CreatePopupMenu();
            if !hsub_ad.is_null() {
                let w_ad_crop = to_wide("잘라내기 (창 하단 컷팅)");
                let w_ad_cover = to_wide("덮기 (그림자·스냅 유지)");
                let w_ad_off = to_wide("사용 안 함");
                AppendMenuW(
                    hsub_ad,
                    MF_STRING | if cover_enabled && crop_mode { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_AD_MODE_CROP as usize,
                    w_ad_crop.as_ptr(),
                );
                AppendMenuW(
                    hsub_ad,
                    MF_STRING | if cover_enabled && !crop_mode { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_AD_MODE_COVER as usize,
                    w_ad_cover.as_ptr(),
                );
                AppendMenuW(hsub_ad, MF_SEPARATOR, 0, ptr::null());
                AppendMenuW(
                    hsub_ad,
                    MF_STRING | if !cover_enabled { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_AD_MODE_OFF as usize,
                    w_ad_off.as_ptr(),
                );
                let ad_lbl = if !cover_enabled {
                    "하단 광고 제거 (꺼짐)"
                } else if crop_mode {
                    "하단 광고 제거 (잘라내기)"
                } else {
                    "하단 광고 제거 (덮기)"
                };
                let w_ad_lbl = to_wide(ad_lbl);
                AppendMenuW(hmenu, MF_POPUP, hsub_ad as usize, w_ad_lbl.as_ptr());
            }
            AppendMenuW(
                hmenu,
                MF_STRING | if dismiss_emoticon_promo { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_EMO_PROMO as usize,
                w_emo_promo.as_ptr(),
            );
            let hsub_gg = CreatePopupMenu();
            if !hsub_gg.is_null() {
                let w_gg_auto = to_wide("스마트 무종료 (기본 · 로그인 알림 없음)");
                let w_gg_2px = to_wide("  └ 2px 사각지대 보정 (테두리 없는 창모드)");
                let w_gg_excl = to_wide("독점 전체화면만 일시정지 (레거시)");
                let w_gg_off = to_wide("사용 안 함");
                AppendMenuW(
                    hsub_gg,
                    MF_STRING | if game_pause_mode == game_guard::GamePauseMode::Auto { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_GAME_GUARD_AUTO as usize,
                    w_gg_auto.as_ptr(),
                );
                AppendMenuW(
                    hsub_gg,
                    MF_STRING | if two_point_assist_enabled { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_GAME_GUARD_TWO_POINT as usize,
                    w_gg_2px.as_ptr(),
                );
                AppendMenuW(hsub_gg, MF_SEPARATOR, 0, ptr::null());
                AppendMenuW(
                    hsub_gg,
                    MF_STRING | if game_pause_mode == game_guard::GamePauseMode::ExclusivePause { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_GAME_GUARD_EXCLUSIVE as usize,
                    w_gg_excl.as_ptr(),
                );
                AppendMenuW(
                    hsub_gg,
                    MF_STRING | if game_pause_mode == game_guard::GamePauseMode::Off { MF_CHECKED } else { MF_UNCHECKED },
                    IDM_GAME_GUARD_OFF as usize,
                    w_gg_off.as_ptr(),
                );
                let gg_lbl = match game_pause_mode {
                    game_guard::GamePauseMode::Auto => "전체화면 게임 가드 (무종료 스마트)",
                    game_guard::GamePauseMode::ExclusivePause => "전체화면 게임 가드 (독점 일시정지)",
                    game_guard::GamePauseMode::Off => "전체화면 게임 가드 (꺼짐)",
                };
                let w_gg_lbl = to_wide(gg_lbl);
                AppendMenuW(hmenu, MF_POPUP, hsub_gg as usize, w_gg_lbl.as_ptr());
            }
            AppendMenuW(
                hmenu,
                MF_STRING | if silent_send_default { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_SILENT_SEND as usize,
                w_silent_send.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if auto_convert_heic_drop { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_HEIC_DROP as usize,
                w_heic_drop.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if disable_window_animations { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_NO_ANIM as usize,
                w_no_anim.as_ptr(),
            );
            AppendMenuW(
                hmenu,
                MF_STRING | if sync_guard_enabled { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TOGGLE_SYNC_GUARD as usize,
                w_sync_guard.as_ptr(),
            );
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(hmenu, MF_STRING, IDM_RELOAD_ICON as usize, w_reload.as_ptr());
            AppendMenuW(hmenu, MF_STRING, IDM_OPEN_DIR as usize, w_dir.as_ptr());
            AppendMenuW(hmenu, MF_STRING, IDM_RESTART as usize, w_restart.as_ptr());
            AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(hmenu, MF_STRING, IDM_QUIT_KAKAO as usize, w_quit.as_ptr());

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenuEx(
                hmenu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_NONOTIFY | TPM_RETURNCMD,
                pt.x,
                pt.y,
                self.hwnd,
                ptr::null(),
            ) as u32;
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(hmenu);
            cmd
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.hotkey_registered && !self.hwnd.is_null() {
                UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE);
                self.hotkey_registered = false;
            }
            if self.shell_hooked && !self.hwnd.is_null() {
                DeregisterShellHookWindow(self.hwnd);
                self.shell_hooked = false;
            }
            if self.wts_registered && !self.hwnd.is_null() {
                WTSUnRegisterSessionNotification(self.hwnd);
                self.wts_registered = false;
            }
            if self.added {
                let nid = self.build_nid(0);
                Shell_NotifyIconW(NIM_DELETE, &nid);
                self.added = false;
            }
            if !self.hwnd.is_null() {
                KillTimer(self.hwnd, TIMER_ID_FLASH_FOLLOWUP);
                DestroyWindow(self.hwnd);
                self.hwnd = ptr::null_mut();
            }
            if self.owns_icon && !self.hicon.is_null() {
                DestroyIcon(self.hicon);
                self.hicon = ptr::null_mut();
            }
        }
    }
}

fn bring_to_front_with_focus(tray_hwnd: HWND, target: HWND, target_pid: DWORD) {
    unsafe {
        if target.is_null() || IsWindow(target) == 0 {
            return;
        }
        if IsIconic(target) != 0 {
            ShowWindow(target, SW_RESTORE);
        } else {
            ShowWindow(target, SW_SHOW);
        }

        AllowSetForegroundWindow(target_pid);
        if !tray_hwnd.is_null() {
            SetForegroundWindow(tray_hwnd);
        }
        BringWindowToTop(target);
        SetWindowPos(target, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(target);

        if GetForegroundWindow() == target {
            return;
        }

        // AttachThreadInput bridge to reliably overcome Windows Foreground Lock Timeout
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_null() { GetWindowThreadProcessId(fg, ptr::null_mut()) } else { 0 };
        let tgt_tid = GetWindowThreadProcessId(target, ptr::null_mut());

        let att_fg = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        let att_tgt = tgt_tid != 0 && tgt_tid != cur_tid && tgt_tid != fg_tid && AttachThreadInput(cur_tid, tgt_tid, 1) != 0;

        BringWindowToTop(target);
        SetWindowPos(target, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        SetForegroundWindow(target);
        SetActiveWindow(target);

        if att_tgt {
            AttachThreadInput(cur_tid, tgt_tid, 0);
        }
        if att_fg {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }

        if GetForegroundWindow() != target {
            let already_topmost = (GetWindowLongW(target, GWL_EXSTYLE) as DWORD & WS_EX_TOPMOST) != 0;
            if !already_topmost {
                SetWindowPos(target, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
                SetWindowPos(target, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            }
            SetForegroundWindow(target);
        }
    }
}

#[inline]
fn is_tray_rect_visible(hr: HRESULT, rc: &RECT) -> bool {
    // S_OK (0) with a non-empty rect means the icon is visible on the taskbar or overflow (`^`).
    // S_FALSE (1) with (0,0,0,0) means it is hidden via NIS_HIDDEN; E_FAIL means not registered.
    hr == 0 && rc.right > rc.left && rc.bottom > rc.top
}

fn is_original_kakao_tray_visible(qt_tray_hwnd: HWND) -> bool {
    if qt_tray_hwnd.is_null() {
        return false;
    }
    for uid in [0u32, 1u32] {
        let mut nii: NOTIFYICONIDENTIFIER = unsafe { std::mem::zeroed() };
        nii.cb_size = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as DWORD;
        nii.hwnd = qt_tray_hwnd;
        nii.u_id = uid;
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let hr = unsafe { Shell_NotifyIconGetRect(&nii, &mut rc) };
        if is_tray_rect_visible(hr, &rc) {
            return true;
        }
    }
    false
}

// Hide or restore KakaoTalk's own Qt6 system tray icon completely (from both taskbar & overflow `^`)
// via Win32 NIF_STATE + NIS_HIDDEN (preserves Qt6's tray message HWND so native 0x8065 wake keeps working!).
fn set_original_kakao_tray_hidden(qt_tray_hwnd: HWND, hide: bool) -> bool {
    if qt_tray_hwnd.is_null() {
        return false;
    }
    let mut any_ok = false;
    for uid in [0u32, 1u32] {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cb_size = std::mem::size_of::<NOTIFYICONDATAW>() as DWORD;
        nid.hwnd = qt_tray_hwnd;
        nid.u_id = uid;
        nid.u_flags = NIF_STATE;
        nid.dw_state = if hide { NIS_HIDDEN } else { 0 };
        nid.dw_state_mask = NIS_HIDDEN;
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) } != 0 {
            any_ok = true;
        }
    }
    any_ok
}

// Wake KakaoTalk's main QWindow with 0ms sleep!
// Posts Qt6's native tray callback (0x8065 / WM_LBUTTONDBLCLK) asynchronously ONLY when Qt6's internal
// QWindowPrivate::visible may be false (first launch / closed via 'X'), then immediately raises with focus.
fn wake_main_window_qt_native(
    tray_hwnd: HWND,
    qt_tray_hwnd: Option<HWND>,
    mh: HWND,
    pid: DWORD,
    activate: bool,
    behind: HWND,
    qt_needs_sync: bool,
) {
    if qt_needs_sync && unsafe { IsWindowVisible(mh) } == 0 {
        if let Some(qt_tray) = qt_tray_hwnd {
            unsafe {
                AllowSetForegroundWindow(pid);
                PostMessageW(qt_tray, QT_NOTIFYICON_MSG, 0, WM_LBUTTONDBLCLK as LPARAM);
            }
        }
    }
    if activate {
        bring_to_front_with_focus(tray_hwnd, mh, pid);
    } else {
        show_window_behind(mh, behind);
    }
}

// Show/un-minimize a window without stealing focus and anchor it directly behind `after`
// (which is already our foreground window or part of its Z-order chain).
// Anchoring to `after` instead of HWND_TOP before foreground activation prevents Windows from
// burying background-restored windows behind other active desktop applications.
fn show_window_behind(h: HWND, after: HWND) {
    unsafe {
        ShowWindow(h, SW_SHOWNOACTIVATE);
        let insert_after = if !after.is_null() && IsWindow(after) != 0 { after } else { HWND_TOP };
        SetWindowPos(h, insert_after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

// Pure-COM ITaskbarList batched AddTab / DeleteTab (single COM instance for all windows!)
fn taskbar_set_tabs(hwnds: &[HWND], add: bool) {
    let valid: Vec<HWND> = hwnds
        .iter()
        .copied()
        .filter(|&h| !h.is_null() && unsafe { IsWindow(h) != 0 })
        .collect();
    if valid.is_empty() {
        return;
    }
    unsafe {
        let hr_init = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let need_uninit = hr_init == 0 || hr_init == 1;
        let mut ptb: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_TASKBAR_LIST,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ITASKBAR_LIST,
            &mut ptb,
        );
        if hr == 0 && !ptb.is_null() {
            let hr_init_tb: extern "system" fn(*mut c_void) -> HRESULT = com_vtable_fn(ptb, 3);
            if hr_init_tb(ptb) == 0 {
                if add {
                    let add_tab: extern "system" fn(*mut c_void, HWND) -> HRESULT = com_vtable_fn(ptb, 4);
                    for h in valid {
                        let _ = add_tab(ptb, h);
                    }
                } else {
                    let del_tab: extern "system" fn(*mut c_void, HWND) -> HRESULT = com_vtable_fn(ptb, 5);
                    for h in valid {
                        let _ = del_tab(ptb, h);
                    }
                }
            }
            com_release(ptb);
        }
        if need_uninit {
            CoUninitialize();
        }
    }
}

fn taskbar_set_tab(hwnd: HWND, add: bool) {
    taskbar_set_tabs(&[hwnd], add);
}

fn apply_empty_curtain(h: HWND) {
    if h.is_null() || unsafe { IsWindow(h) == 0 } {
        return;
    }
    unsafe {
        let rgn = CreateRectRgn(0, 0, 0, 0);
        if !rgn.is_null() && SetWindowRgn(h, rgn, 0) == 0 {
            DeleteObject(rgn);
        }
    }
}

fn lift_curtain(h: HWND) {
    if h.is_null() || unsafe { IsWindow(h) == 0 } {
        return;
    }
    unsafe {
        SetWindowRgn(h, ptr::null_mut(), 1);
    }
}

fn strip_stashed_exstyle_only(ch: HWND) -> bool {
    if ch.is_null() || unsafe { IsWindow(ch) == 0 } {
        return false;
    }
    unsafe {
        let ex = GetWindowLongW(ch, GWL_EXSTYLE) as DWORD;
        if (ex & STASHED_CHAT_EX_MASK) != STASHED_CHAT_EX_MASK {
            return false;
        }
        SetWindowLongW(ch, GWL_EXSTYLE, (ex & !STASHED_CHAT_EX_MASK) as LONG);
        true
    }
}

fn is_cloaked_stashed_chat(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return false;
    }
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD };
    (ex & STASHED_CHAT_EX_MASK) == STASHED_CHAT_EX_MASK
}

fn is_stashed_chat_window(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return false;
    }
    unsafe {
        let vis = IsWindowVisible(hwnd) != 0;
        let iconic = IsIconic(hwnd) != 0;
        (!vis && iconic) || (vis && iconic && is_cloaked_stashed_chat(hwnd))
    }
}

// Fast Win32-only uncloak (safe to call directly from WinEvent callback on cover UI thread!).
// Restores ExStyle, clears empty window region, and forces frame/client repaint immediately.
fn uncloak_stashed_chat_fast(ch: HWND) -> bool {
    if !strip_stashed_exstyle_only(ch) {
        return false;
    }
    unsafe {
        SetWindowRgn(ch, ptr::null_mut(), 1);
        SetWindowPos(
            ch,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        InvalidateRect(ch, ptr::null(), 1);
        true
    }
}

fn hwnd_pid(hwnd: HWND) -> DWORD {
    if hwnd.is_null() {
        return 0;
    }
    let mut pid: DWORD = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid); }
    pid
}

fn is_window_dwm_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: DWORD = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut DWORD as *mut c_void,
            std::mem::size_of::<DWORD>() as DWORD,
        )
    };
    hr == 0 && cloaked != 0
}

fn is_shell_desktop_or_taskbar_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

#[inline]
fn should_release_foreground_on_hide(
    fg_is_kakao: bool,
    toggle_chats: bool,
    fg_is_main: bool,
) -> bool {
    fg_is_kakao && (toggle_chats || fg_is_main)
}

fn is_hwnd_active_or_focused(hwnd: HWND) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) == 0 } {
        return false;
    }
    unsafe {
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let tid = GetWindowThreadProcessId(hwnd, ptr::null_mut());
        if tid != 0 {
            let mut gti: GUITHREADINFO = std::mem::zeroed();
            gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
            if GetGUIThreadInfo(tid, &mut gti) != 0
                && (gti.hwnd_active == hwnd || gti.hwnd_focus == hwnd)
            {
                return true;
            }
        }
        false
    }
}

fn is_pid_active_or_focused(pid: DWORD, sample_hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.is_null() && hwnd_pid(fg) == pid {
            return true;
        }
        if !sample_hwnd.is_null() && IsWindow(sample_hwnd) != 0 {
            let tid = GetWindowThreadProcessId(sample_hwnd, ptr::null_mut());
            if tid != 0 {
                let mut gti: GUITHREADINFO = std::mem::zeroed();
                gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
                if GetGUIThreadInfo(tid, &mut gti) != 0
                    && (!gti.hwnd_active.is_null() || !gti.hwnd_focus.is_null())
                {
                    return true;
                }
            }
        }
        false
    }
}

struct NextFgSearch {
    exclude_pid: DWORD,
    self_pid: DWORD,
    normal: Vec<HWND>,
    topmost: Vec<HWND>,
}

extern "system" fn enum_next_fg_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        let ctx = &mut *(lparam as *mut NextFgSearch);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || IsWindowEnabled(hwnd) == 0 {
            return 1;
        }
        let mut wpid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut wpid);
        if wpid == 0 || wpid == ctx.exclude_pid || wpid == ctx.self_pid {
            return 1;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as DWORD;
        if (ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)) != 0 {
            return 1;
        }
        if is_window_dwm_cloaked(hwnd) {
            return 1;
        }
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if GetWindowRect(hwnd, &mut rc) == 0 || (rc.right - rc.left) < 50 || (rc.bottom - rc.top) < 50 {
            return 1;
        }
        let cls = hwnd_class_name(hwnd);
        if is_shell_desktop_or_taskbar_class(&cls) {
            return 1;
        }
        if (ex & WS_EX_TOPMOST) != 0 {
            if ctx.topmost.len() < 2 {
                ctx.topmost.push(hwnd);
            }
        } else if ctx.normal.len() < 6 {
            ctx.normal.push(hwnd);
        }
        if ctx.normal.len() >= 6 && ctx.topmost.len() >= 2 {
            return 0;
        }
        1
    }
}

fn collect_next_foreground_candidates(exclude_pid: DWORD) -> Vec<HWND> {
    let mut ctx = NextFgSearch {
        exclude_pid,
        self_pid: unsafe { GetCurrentProcessId() },
        normal: Vec::with_capacity(6),
        topmost: Vec::with_capacity(2),
    };
    unsafe {
        EnumWindows(enum_next_fg_cb, &mut ctx as *mut NextFgSearch as LPARAM);
    }
    let mut out = ctx.normal;
    out.extend(ctx.topmost);
    let shell = unsafe { GetShellWindow() };
    if !shell.is_null() && unsafe { IsWindow(shell) != 0 } && !out.contains(&shell) {
        out.push(shell);
    }
    out
}

fn try_handoff_foreground_to(target: HWND, exclude_pid: DWORD, use_attach: bool) -> bool {
    if target.is_null() || unsafe { IsWindow(target) == 0 } {
        return false;
    }
    unsafe {
        if !use_attach {
            return SetForegroundWindow(target) != 0 && hwnd_pid(GetForegroundWindow()) != exclude_pid;
        }
        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_null() { GetWindowThreadProcessId(fg, ptr::null_mut()) } else { 0 };
        let tgt_tid = GetWindowThreadProcessId(target, ptr::null_mut());
        let att_fg = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
        let att_tgt = tgt_tid != 0 && tgt_tid != cur_tid && tgt_tid != fg_tid && AttachThreadInput(cur_tid, tgt_tid, 1) != 0;
        let ok = SetForegroundWindow(target) != 0;
        if att_tgt {
            AttachThreadInput(cur_tid, tgt_tid, 0);
        }
        if att_fg {
            AttachThreadInput(cur_tid, fg_tid, 0);
        }
        ok && hwnd_pid(GetForegroundWindow()) != exclude_pid
    }
}

// Explicitly hand OS foreground away from KakaoTalk (e.g. on global hotkey hide where WM_HOTKEY
// does not deactivate the foreground 1:1 chat window). Guarantees WM_ACTIVATE(WA_INACTIVE) +
// WM_ACTIVATEAPP(FALSE) + WM_KILLFOCUS reach Qt6 so hidden chats never stay focused/active
// (which would otherwise suppress toast notifications and mark incoming messages read!).
fn release_kakao_foreground(pid: DWORD, force_handoff: bool) -> bool {
    if !force_handoff && hwnd_pid(unsafe { GetForegroundWindow() }) != pid {
        return true;
    }
    let candidates = collect_next_foreground_candidates(pid);
    for &cand in &candidates {
        if try_handoff_foreground_to(cand, pid, false) {
            return true;
        }
    }
    for &cand in &candidates {
        if try_handoff_foreground_to(cand, pid, true) {
            return true;
        }
    }
    hwnd_pid(unsafe { GetForegroundWindow() }) != pid
}

fn wait_until_iconic_and_inactive(hwnd: HWND, max_ms: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(max_ms) {
        unsafe {
            if IsWindow(hwnd) == 0 || (IsIconic(hwnd) != 0 && GetForegroundWindow() != hwnd) {
                return;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
}

// Background phase of hiding a chat window AFTER its 0x0 curtain has already hidden all pixels:
//   2. Minimize (SW_FORCEMINIMIZE if still foreground/active so Windows delivers WM_KILLFOCUS +
//      WM_ACTIVATE(WA_INACTIVE), else SW_SHOWMINNOACTIVE) while keeping WS_VISIBLE=1
//   3. Add WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT -> hidden from Alt+Tab & click-through
//   4. Move ptMinPosition offscreen (-32000,-32000) with show_cmd=SW_SHOWMINNOACTIVE (NEVER
//      SW_SHOWMINIMIZED, which would re-activate the hidden chat!) while preserving rcNormalPosition
//      and WPF_RESTORETOMAXIMIZED.
fn finalize_stashed_chat_after_curtain(ch: HWND, force_deactivate: bool) {
    if ch.is_null() || unsafe { IsWindow(ch) == 0 } {
        return;
    }
    unsafe {
        let ex = GetWindowLongW(ch, GWL_EXSTYLE) as DWORD;
        if force_deactivate {
            ShowWindow(ch, SW_FORCEMINIMIZE);
            wait_until_iconic_and_inactive(ch, 60);
            SetWindowLongW(ch, GWL_EXSTYLE, ((ex | STASHED_CHAT_EX_MASK) & !WS_EX_APPWINDOW) as LONG);
        } else {
            SetWindowLongW(ch, GWL_EXSTYLE, ((ex | STASHED_CHAT_EX_MASK) & !WS_EX_APPWINDOW) as LONG);
            ShowWindow(ch, SW_SHOWMINNOACTIVE);
        }
        let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
        wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as UINT;
        if GetWindowPlacement(ch, &mut wp) != 0 {
            // GetWindowPlacement returns SW_SHOWMINIMIZED (2) for minimized windows; passing
            // SW_SHOWMINIMIZED back into SetWindowPlacement re-activates the stashed chat!
            wp.show_cmd = SW_SHOWMINNOACTIVE as UINT;
            wp.flags |= WPF_SETMINPOSITION;
            wp.pt_min_position = POINT { x: -32000, y: -32000 };
            SetWindowPlacement(ch, &wp);
        }
        SetWindowPos(
            ch,
            ptr::null_mut(),
            -32000,
            -32000,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

// Hide an individual Qt6 chat window WITHOUT clearing WS_VISIBLE (SW_HIDE breaks Qt6's
// QWindowsWindow::setWindowStates -> IsWindowVisible() check, making stashed chatrooms
// un-wakeable when clicking a bottom-right notification toast or chat-list item!):
//   1. Set 0x0 empty window region first -> instant hide with zero minimize animation
//   2-4. finalize_stashed_chat_after_curtain (deactivate if active + ExStyle + offscreen min pos)
//   5. ITaskbarList::DeleteTab -> cleanly hidden from Windows Taskbar without SW_HIDE!
// When user later clicks a toast notification, Qt6 sees IsWindowVisible()==TRUE && WindowMinimized,
// natively calls ShowWindow(SW_RESTORE), firing EVENT_SYSTEM_MINIMIZEEND -> instant auto-uncloak!
fn hide_chat_window_qt_safe(ch: HWND) {
    if ch.is_null() || unsafe { IsWindow(ch) == 0 } {
        return;
    }
    apply_empty_curtain(ch);
    finalize_stashed_chat_after_curtain(ch, is_hwnd_active_or_focused(ch));
    taskbar_set_tab(ch, false);
}

struct MainCurtainGuard<'a>(Option<&'a AtomicBool>);

impl<'a> Drop for MainCurtainGuard<'a> {
    fn drop(&mut self) {
        if let Some(flag) = self.0 {
            flag.store(false, Ordering::Release);
        }
    }
}

fn lift_main_curtain(h: HWND, cover_thread: &Option<CoverThreadHandle>) {
    if h.is_null() || unsafe { IsWindow(h) == 0 } {
        return;
    }
    if let Some(ref ct) = cover_thread {
        if ct.shared.crop_active.load(Ordering::Acquire) {
            let rc = RECT {
                left: ct.shared.crop_rgn_left.load(Ordering::Acquire),
                top: ct.shared.crop_rgn_top.load(Ordering::Acquire),
                right: ct.shared.crop_rgn_right.load(Ordering::Acquire),
                bottom: ct.shared.crop_rgn_bottom.load(Ordering::Acquire),
            };
            let cd = ct.shared.crop_corner_d.load(Ordering::Acquire);
            if rc.right > rc.left && rc.bottom > rc.top && apply_crop_rgn_rect(h, rc, cd, 1) {
                return;
            }
        } else if ct.shared.enabled.load(Ordering::Acquire)
            && ct.shared.crop_mode.load(Ordering::Acquire)
            && ct.shared.logged_in.load(Ordering::Acquire)
            && ct.shared.has_sidebar.load(Ordering::Acquire)
        {
            // First reveal after start_hidden=true: compute crop region on the fly so frame #0 has 0 ad flash!
            let _ = ensure_dwm_frame_styles_intact(h);
            let mut main_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if unsafe { GetWindowRect(h, &mut main_rc) != 0 } {
                let main_w = main_rc.right - main_rc.left;
                let main_h = main_rc.bottom - main_rc.top;
                let dpi = {
                    let d = unsafe { GetDpiForWindow(h) };
                    if d > 0 { d } else { 96 }
                };
                let scale = dpi as f64 / 96.0;
                if (main_w as f64 / scale) >= 340.0 && (main_h as f64 / scale) >= 480.0 {
                    let zoomed = unsafe { IsZoomed(h) != 0 };
                    let (nc_l, nc_t, nc_r, _nc_b, _cb_scr, cb_win, _cw) = read_client_insets_in_win(h, &main_rc);
                    let sep_h = (scale * 1.5).round().max(1.0) as i32;
                    let ad_crop = (ct.shared.banner_dip as f64 * scale).round() as i32 + sep_h;
                    let _ = set_dwm_nc_rendering_disabled(h, true);
                    if let Some((rc, cd)) = compute_crop_region_rect(main_w, main_h, nc_l, nc_t, nc_r, cb_win, ad_crop, 2, zoomed, dpi) {
                        if apply_crop_rgn_rect(h, rc, cd, 1) {
                            return;
                        }
                    }
                }
            }
        }
    }
    lift_curtain(h);
}

// Atomic 0-pixel curtain multi-window restore:
// Eliminates staggered ("staircase") multi-window appearance and Z-order flash by keeping all
// waking windows behind a 0x0 SetWindowRgn curtain while queuing parallel ShowWindowAsync calls,
// waiting until Qt6 un-minimizes/shows all of them, locking exact foreground + Z-order behind the
// curtain, and finally lifting all curtains in one tight burst (~1-4ms, same DWM VSync frame!).
// When main-window crop mode is active, lifts main_h's curtain directly into its exact cropped
// rounded-rect region on frame #0 (0 ad flash, zero conflict with sync_main_crop_ui!).
//
// `ordered`: front-to-back slice of (hwnd, is_main).
// `anchor_behind`: if null, ordered[0] becomes foreground top; if non-null, all windows in
//                  `ordered` are chained directly behind `anchor_behind` without stealing focus.
fn restore_windows_atomic(
    tray_hwnd: HWND,
    qt_tray_hwnd: Option<HWND>,
    pid: DWORD,
    ordered: &[(HWND, bool)],
    anchor_behind: HWND,
    qt_needs_sync: bool,
    cover_thread: &Option<CoverThreadHandle>,
) {
    if ordered.is_empty() {
        return;
    }

    let has_hidden_main = ordered.iter().any(|&(h, is_main)| {
        is_main
            && !h.is_null()
            && unsafe { IsWindow(h) != 0 && (IsWindowVisible(h) == 0 || IsIconic(h) != 0) }
    });
    let main_curtain_guard = if has_hidden_main {
        if let Some(ref ct) = cover_thread {
            ct.shared.main_curtain_active.store(true, Ordering::Release);
            MainCurtainGuard(Some(&ct.shared.main_curtain_active))
        } else {
            MainCurtainGuard(None)
        }
    } else {
        MainCurtainGuard(None)
    };

    let mut curtained: Vec<(HWND, bool)> = Vec::with_capacity(ordered.len());
    let mut stripped_ex: Vec<HWND> = Vec::with_capacity(ordered.len());
    let mut restored_chats: Vec<HWND> = Vec::with_capacity(ordered.len());

    // Phase 1: Ensure 0-pixel curtains and strip STASHED_CHAT_EX_MASK BEFORE ShowWindowAsync
    // so cover_win_event_cb never lifts any single chat's curtain early!
    for &(h, is_main) in ordered {
        if h.is_null() || unsafe { IsWindow(h) == 0 } {
            continue;
        }
        let vis = unsafe { IsWindowVisible(h) != 0 };
        let iconic = unsafe { IsIconic(h) != 0 };
        let cloaked = !is_main && is_cloaked_stashed_chat(h);
        if !is_main {
            restored_chats.push(h);
        }
        if !vis || iconic || cloaked {
            apply_empty_curtain(h);
            curtained.push((h, is_main));
        }
        if cloaked && strip_stashed_exstyle_only(h) {
            stripped_ex.push(h);
        }
    }

    if qt_needs_sync {
        if let Some(qt_tray) = qt_tray_hwnd {
            if let Some(&(mh, _)) = ordered.iter().find(|&&(_, is_main)| is_main) {
                if !mh.is_null() && unsafe { IsWindow(mh) != 0 && IsWindowVisible(mh) == 0 } {
                    unsafe {
                        AllowSetForegroundWindow(pid);
                        PostMessageW(qt_tray, QT_NOTIFYICON_MSG, 0, WM_LBUTTONDBLCLK as LPARAM);
                    }
                }
            }
        }
    }

    // Phase 2: Queue ShowWindowAsync in parallel (back-to-front) so Qt6's single UI thread
    // drains all window restores together instead of serial cross-process roundtrips.
    let mut any_async_shown = false;
    for &(h, _) in ordered.iter().rev() {
        unsafe {
            if h.is_null() || IsWindow(h) == 0 {
                continue;
            }
            if IsIconic(h) != 0 {
                let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
                wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as UINT;
                let restore_max = GetWindowPlacement(h, &mut wp) != 0
                    && (wp.flags & WPF_RESTORETOMAXIMIZED) != 0;
                ShowWindowAsync(h, if restore_max { SW_RESTORE } else { SW_SHOWNOACTIVATE });
                any_async_shown = true;
            } else if IsWindowVisible(h) == 0 {
                ShowWindowAsync(h, SW_SHOWNA);
                any_async_shown = true;
            }
        }
    }

    if any_async_shown {
        let wait_start = Instant::now();
        while wait_start.elapsed() < Duration::from_millis(45) {
            let all_ready = ordered.iter().all(|&(h, _)| unsafe {
                h.is_null() || IsWindow(h) == 0 || (IsWindowVisible(h) != 0 && IsIconic(h) == 0)
            });
            if all_ready {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    // Phase 3: Lock exact foreground focus and front-to-back Z-order chain while still behind
    // the 0x0 curtain (synchronous SetWindowPos also acts as a Qt6 FIFO barrier before reveal).
    let mut anchor: HWND;
    let rest_start: usize;
    if anchor_behind.is_null() {
        let (front_h, _) = ordered[0];
        bring_to_front_with_focus(tray_hwnd, front_h, pid);
        if stripped_ex.contains(&front_h) {
            unsafe {
                SetWindowPos(
                    front_h,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        anchor = front_h;
        rest_start = 1;
    } else {
        anchor = anchor_behind;
        rest_start = 0;
    }

    for &(h, _) in &ordered[rest_start..] {
        unsafe {
            if h.is_null() || IsWindow(h) == 0 {
                continue;
            }
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            } else if IsWindowVisible(h) == 0 {
                ShowWindow(h, SW_SHOWNA);
            }
            let insert_after = if !anchor.is_null() && IsWindow(anchor) != 0 {
                anchor
            } else {
                HWND_TOP
            };
            let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            if stripped_ex.contains(&h) {
                flags |= SWP_FRAMECHANGED;
            }
            SetWindowPos(h, insert_after, 0, 0, 0, 0, flags);
            anchor = h;
        }
    }

    if !anchor_behind.is_null()
        && unsafe { IsWindow(anchor_behind) != 0 && GetForegroundWindow() != anchor_behind }
    {
        bring_to_front_with_focus(tray_hwnd, anchor_behind, pid);
    }

    // Phase 4: Unconditionally lift ALL curtains together in one tight front-to-back burst!
    // (Zero early returns above ensure no window can ever remain stuck behind a 0x0 region.)
    for &(h, is_main) in &curtained {
        if is_main {
            lift_main_curtain(h, cover_thread);
        } else {
            lift_curtain(h);
        }
    }
    drop(main_curtain_guard);
    if has_hidden_main {
        if let Some(ct) = cover_thread {
            ct.notify_sync(true);
        }
    }

    // Phase 5: Re-add taskbar tabs in a single batched COM call AFTER visual reveal!
    taskbar_set_tabs(&restored_chats, true);
}

fn save_stashed_chats(base_dir: &Path, pid: DWORD, stashed: &[HWND]) {
    let p = base_dir.join("stashed_chats.txt");
    if stashed.is_empty() {
        let _ = fs::remove_file(&p);
        return;
    }
    let mut out = format!("pid={}\n", pid);
    for &h in stashed {
        out.push_str(&format!("0x{:X}\n", h as usize));
    }
    let _ = fs::write(&p, out);
}

fn sync_and_save_stashed_chats(
    base_dir: &Path,
    pid: DWORD,
    stashed: &[HWND],
    cover_thread: &Option<CoverThreadHandle>,
) {
    if let Some(ref ct) = cover_thread {
        ct.shared.sync_stashed_hwnds(stashed);
    }
    save_stashed_chats(base_dir, pid, stashed);
}

fn load_stashed_chats(base_dir: &Path, pid: DWORD) -> Vec<HWND> {
    let p = base_dir.join("stashed_chats.txt");
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    let mut lines = text.lines();
    let header = match lines.next() {
        Some(h) => h.trim(),
        None => return Vec::new(),
    };
    let file_pid = header
        .strip_prefix("pid=")
        .and_then(|s| s.parse::<DWORD>().ok())
        .unwrap_or(0);
    if file_pid != pid {
        let _ = fs::remove_file(&p);
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in lines {
        let s = line.trim();
        let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        if let Ok(val) = usize::from_str_radix(hex, 16) {
            let h = val as HWND;
            if !h.is_null() && is_stashed_chat_window(h) {
                let mut wpid: DWORD = 0;
                unsafe { GetWindowThreadProcessId(h, &mut wpid); }
                if wpid == pid && !out.contains(&h) {
                    out.push(h);
                }
            }
        }
    }
    out
}

fn restore_stashed_chats_immediately(
    stashed_chats: &mut Vec<HWND>,
    base_dir: &Path,
    pid: DWORD,
    cover_thread: &Option<CoverThreadHandle>,
) {
    let targets: Vec<HWND> = stashed_chats
        .drain(..)
        .filter(|&h| is_stashed_chat_window(h) || is_cloaked_stashed_chat(h))
        .collect();
    sync_and_save_stashed_chats(base_dir, pid, stashed_chats, cover_thread);
    if targets.is_empty() {
        return;
    }
    let mut stripped: Vec<HWND> = Vec::with_capacity(targets.len());
    for &h in &targets {
        apply_empty_curtain(h);
        if strip_stashed_exstyle_only(h) {
            stripped.push(h);
        }
    }
    for &h in targets.iter().rev() {
        unsafe {
            ShowWindowAsync(h, SW_SHOWNOACTIVATE);
        }
    }
    let wait_start = Instant::now();
    while wait_start.elapsed() < Duration::from_millis(45) {
        if targets.iter().all(|&h| unsafe { IsWindow(h) == 0 || (IsWindowVisible(h) != 0 && IsIconic(h) == 0) }) {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    for &h in &targets {
        unsafe {
            if IsWindow(h) == 0 {
                continue;
            }
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            if stripped.contains(&h) {
                SetWindowPos(
                    h,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    for &h in &targets {
        lift_curtain(h);
    }
    taskbar_set_tabs(&targets, true);
}

fn toggle_kakao_windows(
    pid: DWORD,
    base_dir: &Path,
    tray_hwnd: HWND,
    force_show: bool,
    toggle_chats: bool,
    stashed_chats: &mut Vec<HWND>,
    main_was_front: &mut bool,
    is_throttled: &mut bool,
    hidden_since: &mut Option<Instant>,
    cover_thread: &Option<CoverThreadHandle>,
) {
    let scan = scan_kakao_windows(pid);
    let main_h = scan.main_hwnd();
    let main_shown = main_h
        .map(|h| unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 })
        .unwrap_or(false);
    let visible_chats = scan.visible_chats();

    // Prune stashed chats that were closed or already shown again (e.g. reopened via notification/chat list)
    let prev_stashed_len = stashed_chats.len();
    stashed_chats.retain(|&h| is_stashed_chat_window(h));
    if stashed_chats.len() != prev_stashed_len {
        sync_and_save_stashed_chats(base_dir, pid, stashed_chats, cover_thread);
    }

    let any_shown = main_shown || (toggle_chats && !visible_chats.is_empty());

    if any_shown && !force_show {
        if toggle_chats {
            *main_was_front = scan.main_is_above_chats();
        } else {
            *main_was_front = true;
        }

        let fg_before = unsafe { GetForegroundWindow() };
        let fg_is_kakao = !fg_before.is_null() && hwnd_pid(fg_before) == pid;
        let should_release_fg =
            should_release_foreground_on_hide(fg_is_kakao, toggle_chats, Some(fg_before) == main_h);

        let main_vis = main_h.map(|mh| unsafe { IsWindowVisible(mh) != 0 }).unwrap_or(false);
        if main_vis {
            if let Some(ref ct) = cover_thread {
                ct.shared.self_hiding_until_ms.store(unsafe { GetTickCount64() } + 300, Ordering::Release);
            }
        }

        if toggle_chats && !visible_chats.is_empty() {
            // Phase 1 (simultaneous 1-frame vanish): clip all chats to 0x0 immediately!
            for &ch in &visible_chats {
                apply_empty_curtain(ch);
            }

            let main_was_fg = Some(fg_before) == main_h;
            if main_vis && !main_was_fg {
                if let Some(mh) = main_h {
                    unsafe { ShowWindowAsync(mh, SW_HIDE); }
                }
            }

            // Explicitly release OS foreground + Qt6 focus away from KakaoTalk BEFORE hiding a
            // foreground main window or minimizing chats so:
            //   1) The active 1:1 chat receives WM_ACTIVATE(WA_INACTIVE) + WM_KILLFOCUS immediately
            //      (so incoming messages never get auto-read with suppressed notifications!), AND
            //   2) Hiding main / minimizing the active chat never bounces focus onto another open
            //      background chat window (which could mark unread messages in that room as read!).
            let mut fg_released = !should_release_fg;
            if should_release_fg {
                fg_released = release_kakao_foreground(pid, false);
            }

            if main_vis && main_was_fg && fg_released {
                if let Some(mh) = main_h {
                    unsafe { ShowWindowAsync(mh, SW_HIDE); }
                }
            } else if main_vis && !main_was_fg && !fg_released {
                // Ensure main is synchronously hidden before fallback SW_FORCEMINIMIZE on a chat
                // so Windows cannot bounce activation onto main.
                if let Some(mh) = main_h {
                    unsafe { ShowWindow(mh, SW_HIDE); }
                }
            }

            // Phase 2 (0-pixel background finalize): minimize + stash metadata while completely invisible.
            // Place newly hidden visible chats (already in front-to-back Z-order) AHEAD of
            // previously stashed chats so a chat woken from notification and re-hidden restores on top!
            let mut new_stashed: Vec<HWND> = Vec::with_capacity(visible_chats.len() + stashed_chats.len());
            for &ch in &visible_chats {
                if !new_stashed.contains(&ch) {
                    new_stashed.push(ch);
                }
            }
            for &old in stashed_chats.iter() {
                if !new_stashed.contains(&old) {
                    new_stashed.push(old);
                }
            }

            // Finalize non-foreground chats FIRST so any fallback SW_FORCEMINIMIZE on the
            // previously-foreground chat can never activate another open chat window.
            for &ch in &visible_chats {
                if ch != fg_before {
                    let ch_is_fg = unsafe { GetForegroundWindow() == ch };
                    finalize_stashed_chat_after_curtain(ch, ch_is_fg);
                }
            }
            for &ch in &visible_chats {
                if ch == fg_before {
                    let still_kakao_fg = hwnd_pid(unsafe { GetForegroundWindow() }) == pid;
                    finalize_stashed_chat_after_curtain(ch, still_kakao_fg);
                }
            }

            // Deferred hide for foreground main when initial foreground handoff didn't take:
            // all chats are already stashed, so hiding main can never activate a chat window.
            if main_vis && main_was_fg && !fg_released {
                if let Some(mh) = main_h {
                    let _ = release_kakao_foreground(pid, false);
                    unsafe { ShowWindow(mh, SW_HIDE); }
                }
            }

            *stashed_chats = new_stashed;
            sync_and_save_stashed_chats(base_dir, pid, stashed_chats, cover_thread);

            // Phase 3: Remove all stashed chat taskbar tabs in a single batched COM call!
            taskbar_set_tabs(&visible_chats, false);
        } else if main_vis {
            if should_release_fg {
                let _ = release_kakao_foreground(pid, false);
            }
            if let Some(mh) = main_h {
                unsafe { ShowWindow(mh, SW_HIDE); }
            }
        }

        // Final safety net: after synchronous cross-process ShowWindow barriers have drained Qt6's
        // message queue, verify neither OS foreground nor KakaoTalk's UI thread still holds focus.
        if should_release_fg && is_pid_active_or_focused(pid, fg_before) {
            let _ = release_kakao_foreground(pid, true);
        }

        if let Some(ref ct) = cover_thread {
            ct.notify_sync(false);
        }
    } else {
        if *is_throttled {
            set_eco_qos(pid, false);
            for wv in find_descendant_wv2_pids(pid) {
                set_eco_qos(wv, false);
            }
            *is_throttled = false;
        }
        *hidden_since = None;

        // Tell cover WinEvent hook this main-window show & chat restore is intentional (user clicked tray/shortcut)
        let qt_needs_sync = if let Some(ref ct) = cover_thread {
            let now_ms = unsafe { GetTickCount64() };
            ct.shared.allow_main_until_ms.store(now_ms + 2000, Ordering::Release);
            ct.shared.self_restoring_until_ms.store(now_ms + 700, Ordering::Release);
            ct.shared.qt_needs_sync.swap(false, Ordering::AcqRel)
        } else {
            true
        };

        if toggle_chats {
            // Merge any orphaned hidden-iconic chats (our unique KakaoLight-stashed signature)
            for h in scan.hidden_iconic_chats() {
                if !stashed_chats.contains(&h) {
                    stashed_chats.push(h);
                }
            }
        }

        let restored_chats: Vec<HWND> = if toggle_chats {
            let list: Vec<HWND> = stashed_chats
                .drain(..)
                .filter(|&h| unsafe { IsWindow(h) != 0 })
                .collect();
            sync_and_save_stashed_chats(base_dir, pid, stashed_chats, cover_thread);
            list
        } else {
            Vec::new()
        };

        // Build exact front-to-back restore order (hwnd, is_main) and reveal all windows atomically!
        let mut ordered: Vec<(HWND, bool)> = Vec::with_capacity(restored_chats.len() + 1);
        if *main_was_front || restored_chats.is_empty() {
            if let Some(mh) = main_h {
                ordered.push((mh, true));
            }
            for &ch in &restored_chats {
                ordered.push((ch, false));
            }
        } else {
            for &ch in &restored_chats {
                ordered.push((ch, false));
            }
            if let Some(mh) = main_h {
                ordered.push((mh, true));
            }
        }

        restore_windows_atomic(
            tray_hwnd,
            scan.qt_tray_hwnd,
            pid,
            &ordered,
            ptr::null_mut(),
            qt_needs_sync,
            cover_thread,
        );

        if let Some(ref ct) = cover_thread {
            ct.notify_sync(true);
        }
    }
}

// ============================================================================
// Event-Driven Registry Watcher (RegNotifyChangeKeyValue: 0% CPU, <100ms repair)
// ============================================================================
struct RegWatch {
    hkey: HKEY,
    hevent: HANDLE,
    subtree: BOOL,
}

impl RegWatch {
    fn new(subkey: &str, subtree: bool) -> Option<Self> {
        unsafe {
            let mut hkey: HKEY = ptr::null_mut();
            let sk = to_wide(subkey);
            if RegOpenKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, KEY_NOTIFY, &mut hkey) != 0 {
                return None;
            }
            let hevent = CreateEventW(ptr::null(), 1, 0, ptr::null());
            if hevent.is_null() {
                RegCloseKey(hkey);
                return None;
            }
            let w = Self { hkey, hevent, subtree: if subtree { 1 } else { 0 } };
            w.arm();
            Some(w)
        }
    }

    fn arm(&self) {
        unsafe {
            ResetEvent(self.hevent);
            let _ = RegNotifyChangeKeyValue(
                self.hkey,
                self.subtree,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                self.hevent,
                1,
            );
        }
    }
}

impl Drop for RegWatch {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.hevent);
            RegCloseKey(self.hkey);
        }
    }
}

// ============================================================================
// Shared KakaoTalkUI Process Launcher (used by main() & Game-Guard resume)
// ============================================================================
fn spawn_kakao_process(
    cfg: &Config,
    base_dir: &Path,
    kakao_root: &Path,
    kakao_exe: &Path,
    forward_args: &[String],
    hide_on_start: bool,
    with_webview: bool,
    unsafe_qsg: bool,
) -> std::io::Result<std::process::Child> {
    let mut launch_args = forward_args.to_vec();
    if hide_on_start
        && !launch_args.iter().any(|a| {
            let l = a.to_ascii_lowercase();
            matches!(l.as_str(), "-bystartup" | "-silent" | "-minimized" | "/bystartup")
        })
    {
        launch_args.push("-bystartup".to_string());
    }

    let mut cmd = Command::new(kakao_exe);
    cmd.current_dir(kakao_root).args(&launch_args);

    // Verified mimalloc 3.3.2 real v3 options (no deprecated MIMALLOC_EAGER_COMMIT!)
    cmd.env("MIMALLOC_ARENA_EAGER_COMMIT", "0");
    cmd.env("MIMALLOC_EAGER_REGION_COMMIT", "0");
    cmd.env("MIMALLOC_PURGE_DECOMMITS", "1");
    cmd.env("MIMALLOC_PURGE_DELAY", cfg.mimalloc_purge_delay.to_string());
    cmd.env("MIMALLOC_RESET_DELAY", cfg.mimalloc_reset_delay.to_string());
    cmd.env("MIMALLOC_ARENA_PURGE_MULT", cfg.mimalloc_arena_purge_mult.to_string());
    if cfg.mimalloc_page_commit_on_demand {
        cmd.env("MIMALLOC_PAGE_COMMIT_ON_DEMAND", "1");
    }
    if cfg.mimalloc_page_reclaim_on_free {
        cmd.env("MIMALLOC_PAGE_RECLAIM_ON_FREE", "1");
    }
    if cfg.mimalloc_abandoned_reclaim_on_free {
        cmd.env("MIMALLOC_ABANDONED_RECLAIM_ON_FREE", "1");
    }
    if cfg.mimalloc_arena_reserve > 0 {
        cmd.env("MIMALLOC_ARENA_RESERVE", cfg.mimalloc_arena_reserve.to_string());
    }

    // QML DistanceField toggle (Tier 2 HiDPI sharpness option)
    if cfg.disable_qml_distancefield {
        cmd.env("QML_DISABLE_DISTANCEFIELD", "1");
    }

    // Hard-block crash/regression-prone QSG flags unless --unsafe-qsg is explicitly supplied
    if unsafe_qsg {
        if !cfg.render_loop.is_empty() { cmd.env("QSG_RENDER_LOOP", &cfg.render_loop); }
        if cfg.transient_images { cmd.env("QSG_TRANSIENT_IMAGES", "1"); }
        if !cfg.rhi_backend.is_empty() { cmd.env("QSG_RHI_BACKEND", &cfg.rhi_backend); }
        if cfg.no_depth_buffer { cmd.env("QSG_NO_DEPTH_BUFFER", "1"); }
        if cfg.no_stencil_buffer { cmd.env("QSG_NO_STENCIL_BUFFER", "1"); }
        if cfg.no_vblank_thread { cmd.env("QT_D3D_NO_VBLANK_THREAD", "1"); }
        if cfg.atlas_width > 0 && cfg.atlas_height > 0 {
            cmd.env("QSG_ATLAS_WIDTH", cfg.atlas_width.to_string());
            cmd.env("QSG_ATLAS_HEIGHT", cfg.atlas_height.to_string());
            cmd.env("QSG_ATLAS_SIZE_LIMIT", cfg.atlas_size_limit.to_string());
        }
    }

    // Font engine guard: never allow freetype (degrades HiDPI ClearType) unless --unsafe-qsg
    if !cfg.font_engine.is_empty() && cfg.font_engine != "directwrite" && cfg.font_engine != "native" {
        if cfg.font_engine.eq_ignore_ascii_case("freetype") && !unsafe_qsg {
            log_line(base_dir, "Blocked font_engine=freetype to preserve HiDPI ClearType");
        } else {
            cmd.env("QT_QPA_PLATFORM", format!("windows:fontengine={}", cfg.font_engine));
        }
    }

    if with_webview {
        // Explicit --with-webview: launch 100% stock WebView2 with zero custom flags
        cmd.env_remove("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER");
        cmd.env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    } else if cfg.block_webview2 {
        let empty_dir = base_dir.join("empty_wv2");
        let _ = fs::create_dir_all(&empty_dir);
        cmd.env("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &empty_dir);
        cmd.env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    } else {
        cmd.env_remove("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER");
        if !cfg.webview2_diet_args.is_empty() {
            cmd.env("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", &cfg.webview2_diet_args);
        } else {
            cmd.env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
        }
    }

    cmd.spawn()
}

// ============================================================================
// Watcher Loop
// ============================================================================
fn watch_kakao(
    initial_pid: DWORD,
    cfg: &Config,
    self_exe: &Path,
    base_dir: &Path,
    kakao_root: &Path,
    kakao_exe: &Path,
    hide_on_start: bool,
    with_webview: bool,
    unsafe_qsg: bool,
) {
    let mutex_name = to_wide("Local\\KakaoLight_Watcher_v2");
    let h_mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_name.as_ptr()) };
    if h_mutex.is_null() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if !h_mutex.is_null() {
            unsafe { CloseHandle(h_mutex) };
        }
        return;
    }

    let mut pid: DWORD = initial_pid;
    let mut h_proc = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h_proc.is_null() {
        unsafe { CloseHandle(h_mutex) };
        return;
    }

    let self_pid = unsafe { GetCurrentProcessId() };
    let mut suppress_initial_show = hide_on_start;
    let wake_event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    let mut idle_hooks: Vec<HWINEVENTHOOK> = Vec::new();
    let need_event_thread = cfg.cover_bottom_banner
        || cfg.solo_chat_on_notify
        || cfg.minimize_to_tray
        || cfg.tray_toggle_chats
        || cfg.disable_window_animations
        || suppress_initial_show
        || cfg.tray_icon_enabled;
    let mut cover_thread = if need_event_thread {
        let init_dark = if cfg.cover_bottom_banner { resolve_effective_dark_mode() } else { true };
        CoverThreadHandle::spawn(pid, cfg, init_dark, wake_event, suppress_initial_show)
    } else {
        if cfg.idle_trim_enabled {
            unsafe {
                let h1 = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h1.is_null() { idle_hooks.push(h1); }
                let h2 = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h2.is_null() { idle_hooks.push(h2); }
                let h3 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                if !h3.is_null() { idle_hooks.push(h3); }
            }
        }
        None
    };

    let mut tray_icon = if cfg.tray_icon_enabled {
        TrayIcon::create(base_dir, &cfg.tray_icon_path, kakao_exe, pid, cfg.suppress_taskbar_flash, &cfg.toggle_hotkey)
    } else {
        None
    };

    let reg_proto_watch = if cfg.auto_repair_hooks { RegWatch::new(r"Software\Classes\kakaotalk", true) } else { None };
    let reg_run_watch = if cfg.auto_repair_hooks { RegWatch::new(r"Software\Microsoft\Windows\CurrentVersion\Run", false) } else { None };
    let mut net_watch = sync_guard::NetChangeWatch::new();
    let mut pid_watcher = FastPidWatcher::new();

    trim_self();

    let mut hidden_since: Option<Instant> = None;
    let mut is_throttled = false;
    let mut last_trim = Instant::now();
    let mut last_repair = Instant::now();
    let mut last_tick = Instant::now() - Duration::from_secs(10);
    let mut last_probe = Instant::now() - Duration::from_secs(10);
    let mut last_tray_toggle = Instant::now() - Duration::from_secs(10);
    let mut last_guard_check = Instant::now() - Duration::from_secs(10);
    let mut last_sync_check = Instant::now() - Duration::from_secs(10);
    let mut sync_check_urgent = false;
    let mut follow_up_probe_at: Option<Instant> = None;
    let mut logged_cover_mode = false;
    let mut toggle_chats = cfg.tray_toggle_chats;
    let mut solo_chat_on_notify = cfg.solo_chat_on_notify;
    let mut minimize_to_tray = cfg.minimize_to_tray;
    let mut suppress_flash = cfg.suppress_taskbar_flash;
    let mut hide_orig_tray = cfg.hide_original_tray && cfg.tray_icon_enabled;
    let mut hidden_orig_tray_hwnd: HWND = ptr::null_mut();
    let mut last_orig_tray_hide_at = Instant::now() - Duration::from_secs(60);
    let mut last_orig_tray_rehide_log = Instant::now() - Duration::from_secs(120);
    let mut cover_enabled = cfg.cover_bottom_banner;
    let mut crop_mode = cfg.cover_mode.eq_ignore_ascii_case("crop");
    let mut dismiss_emoticon_promo = cfg.dismiss_emoticon_promo;
    let mut last_emo_promo_check = Instant::now() - Duration::from_secs(60);
    let mut emo_promo_followup_at: Option<Instant> = None;
    let mut prev_main_visible = false;
    let mut silent_send_default = cfg.silent_send_default;
    let mut auto_convert_heic_drop = cfg.auto_convert_heic_drop;
    let mut disable_window_animations = cfg.disable_window_animations;
    let mut game_guard = game_guard::GameGuardMachine::new(
        game_guard::GamePauseMode::from_str(&cfg.fullscreen_game_pause),
        cfg.fullscreen_two_point_assist,
        cfg.fullscreen_pause_delay_sec,
        cfg.fullscreen_resume_delay_sec,
    );
    let two_point_assist = game_guard::TwoPointAssistHandle::spawn();
    let mut last_observed_fs_key: Option<(game_guard::GameKey, game_guard::ScanoutClass)> = None;
    let mut sync_guard = sync_guard::SyncGuardMachine::new(cfg.sync_guard_enabled);
    let mut silent_send: Option<silent_send::SilentSendHandle> = None;
    let mut heic_drop: Option<heic_drop::HeicDropHandle> = None;
    let mut last_solo_suppressed = 0usize;
    let mut stashed_chats: Vec<HWND> = load_stashed_chats(base_dir, pid);
    {
        let init_scan = scan_kakao_windows(pid);
        if disable_window_animations {
            for &h in &init_scan.all_hwnds {
                apply_dwm_no_anim_if_qwindow(h, true);
            }
        }
        if suppress_flash {
            stop_flash_all_kakao_windows(pid);
        }
        if silent_send_default {
            silent_send = silent_send::SilentSendHandle::spawn(
                pid,
                base_dir,
                init_scan.main_hwnd().unwrap_or(ptr::null_mut()),
            );
        }
        if auto_convert_heic_drop {
            heic_drop = heic_drop::HeicDropHandle::spawn(pid, base_dir);
            if heic_drop.is_some() {
                log_line(base_dir, &format!("Enabled HEIC->JPG auto-convert on drop (pid={})", pid));
            }
        }
        for h in init_scan.hidden_iconic_chats() {
            if !stashed_chats.contains(&h) {
                stashed_chats.push(h);
            }
        }
        if !stashed_chats.is_empty() {
            let main_already_shown = init_scan
                .main_hwnd()
                .map(|h| unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 })
                .unwrap_or(false);
            if main_already_shown || !toggle_chats {
                let n = stashed_chats.len();
                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, pid, &cover_thread);
                log_line(base_dir, &format!("Recovered {} orphaned stashed chat window(s) on attach", n));
            } else {
                // Migrate any legacy SW_HIDE+iconic stashed chats in-place to wakeable cloaked-minimized state
                for &h in &stashed_chats {
                    if unsafe { IsWindowVisible(h) == 0 && IsIconic(h) != 0 } {
                        hide_chat_window_qt_safe(h);
                    }
                }
                sync_and_save_stashed_chats(base_dir, pid, &stashed_chats, &cover_thread);
                log_line(base_dir, &format!("Reloaded {} stashed chat window(s) across watcher restart", stashed_chats.len()));
            }
        }
    }
    let mut main_was_front = true;
    let mut skip_post_exit_monitor = false;
    let mut spawn_restart_after_exit = false;
    let mut seen_extra_kakao_pids: Vec<DWORD> = Vec::new();
    let mut last_main_hidden = hide_on_start;
    let mut watch_start = Instant::now();
    let mut pending_manual_show_until: Option<Instant> = None;

    macro_rules! pause_kakao_for_game {
        ($game_key:expr, $game_exe:expr, $reason:expr) => {{
            let paused_pid = pid;
            two_point_assist.deactivate_sync();
            if paused_pid != 0 {
                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, paused_pid, &cover_thread);
                save_stashed_chats(base_dir, paused_pid, &[]);
                if disable_window_animations {
                    apply_dwm_no_anim_all(paused_pid, false);
                }
                if is_throttled {
                    set_eco_qos(paused_pid, false);
                    for wv in find_descendant_wv2_pids(paused_pid) {
                        set_eco_qos(wv, false);
                    }
                    is_throttled = false;
                }
            }
            // Graceful WM_CLOSE ONLY on tracked KakaoTalkUI PID (never TerminateProcess!)
            if stop_tracked_kakao_wm_close_only(base_dir, paused_pid) {
                if let Some(ss) = silent_send.take() {
                    ss.stop();
                }
                if let Some(hd) = heic_drop.take() {
                    hd.stop();
                }
                for hk in idle_hooks.drain(..) {
                    unsafe { UnhookWinEvent(hk); }
                }
                if let Some(ct) = cover_thread.take() {
                    ct.stop();
                }
                SHELL_HOOK_KAKAO_PID.store(0, Ordering::Release);
                if !h_proc.is_null() {
                    unsafe { CloseHandle(h_proc); }
                    h_proc = ptr::null_mut();
                }
                pid = 0;
                hidden_orig_tray_hwnd = ptr::null_mut();
                hidden_since = None;
                follow_up_probe_at = None;
                logged_cover_mode = false;
                seen_extra_kakao_pids.clear();
                let g_key = $game_key;
                let g_exe_log = $game_exe.clone();
                game_guard.on_paused(g_key, $game_exe);
                if let Some(ref mut ti) = tray_icon {
                    let tip = if game_guard.paused_game_exe().is_empty() {
                        "KakaoLight (독점 게임 중 일시정지)".to_string()
                    } else {
                        format!("KakaoLight (독점 게임 중 일시정지: {})", game_guard.paused_game_exe())
                    };
                    ti.set_tooltip(&tip);
                }
                trim_self();
                log_line(
                    base_dir,
                    &format!(
                        "Fullscreen game guard paused KakaoTalkUI (prev_pid={}, game={}, game_pid={}, reason={}, mode={})",
                        paused_pid,
                        g_exe_log,
                        g_key.pid,
                        $reason,
                        game_guard.mode().as_str()
                    ),
                );
            } else {
                // Inhibit repeating failed pause attempts for this game instance
                game_guard.on_paused($game_key, String::new());
                game_guard.on_resumed();
            }
        }};
    }

    macro_rules! resume_kakao_from_pause {
        ($show_window:expr, $ext_pid:expr, $reason:expr) => {{
            let now_ms = unsafe { GetTickCount64() };
            let hide_resume = !$show_window;
            let ext_pid_opt: Option<DWORD> = $ext_pid;
            let new_pid_opt: Option<DWORD> = if let Some(ep) = ext_pid_opt {
                Some(ep)
            } else {
                match spawn_kakao_process(cfg, base_dir, kakao_root, kakao_exe, &[], hide_resume, with_webview, unsafe_qsg) {
                    Ok(child) => Some(child.id()),
                    Err(e) => {
                        log_line(base_dir, &format!("Fullscreen game guard failed to resume KakaoTalkUI: {}", e));
                        None
                    }
                }
            };
            if let Some(new_pid) = new_pid_opt {
                let new_h = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, new_pid) };
                if !new_h.is_null() {
                    pid = new_pid;
                    h_proc = new_h;
                    suppress_initial_show = hide_resume;
                    last_main_hidden = hide_resume;
                    pending_manual_show_until = if $show_window {
                        Some(Instant::now() + Duration::from_secs(12))
                    } else {
                        None
                    };
                    watch_start = Instant::now();
                    hidden_since = None;
                    is_throttled = false;
                    logged_cover_mode = false;
                    hidden_orig_tray_hwnd = ptr::null_mut();
                    last_orig_tray_hide_at = Instant::now() - Duration::from_secs(60);
                    follow_up_probe_at = None;
                    seen_extra_kakao_pids.clear();
                    SHELL_HOOK_KAKAO_PID.store(pid as usize, Ordering::Release);

                    let need_et = cover_enabled
                        || solo_chat_on_notify
                        || minimize_to_tray
                        || toggle_chats
                        || disable_window_animations
                        || suppress_initial_show
                        || tray_icon.is_some();
                    if need_et {
                        let init_dark = if cover_enabled { resolve_effective_dark_mode() } else { true };
                        cover_thread = CoverThreadHandle::spawn(pid, cfg, init_dark, wake_event, suppress_initial_show);
                        if let Some(ref ct) = cover_thread {
                            ct.shared.enabled.store(cover_enabled, Ordering::Release);
                            ct.shared.crop_mode.store(crop_mode, Ordering::Release);
                            ct.shared.solo_chat_on_notify.store(solo_chat_on_notify, Ordering::Release);
                            ct.shared.minimize_to_tray.store(minimize_to_tray, Ordering::Release);
                            ct.shared.disable_window_animations.store(disable_window_animations, Ordering::Release);
                        }
                    } else if cfg.idle_trim_enabled {
                        unsafe {
                            let h1 = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                            if !h1.is_null() { idle_hooks.push(h1); }
                            let h2 = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                            if !h2.is_null() { idle_hooks.push(h2); }
                            let h3 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                            if !h3.is_null() { idle_hooks.push(h3); }
                        }
                    }

                    let init_scan = scan_kakao_windows(pid);
                    if disable_window_animations {
                        for &h in &init_scan.all_hwnds {
                            apply_dwm_no_anim_if_qwindow(h, true);
                        }
                    }
                    if suppress_flash {
                        stop_flash_all_kakao_windows(pid);
                    }
                    if silent_send_default {
                        silent_send = silent_send::SilentSendHandle::spawn(
                            pid,
                            base_dir,
                            init_scan.main_hwnd().unwrap_or(ptr::null_mut()),
                        );
                    }
                    if auto_convert_heic_drop {
                        heic_drop = heic_drop::HeicDropHandle::spawn(pid, base_dir);
                        if heic_drop.is_some() {
                            log_line(base_dir, &format!("Enabled HEIC->JPG auto-convert on drop (pid={})", pid));
                        }
                    }

                    if ext_pid_opt.is_some() {
                        game_guard.on_external_kakao();
                    } else {
                        game_guard.on_resumed();
                    }
                    pid_watcher.reset();
                    sync_guard.on_kakao_restarted(now_ms, false);
                    if let Some(ref mut ti) = tray_icon {
                        ti.set_tooltip("KakaoLight");
                    }
                    log_line(
                        base_dir,
                        &format!(
                            "Fullscreen game guard resumed KakaoTalkUI (pid={}, hidden={}, reason={})",
                            pid,
                            hide_resume,
                            $reason
                        ),
                    );
                }
            }
        }};
    }

    macro_rules! recover_kakao_from_sync_freeze {
        ($show_window:expr, $reason:expr) => {{
            let prev_pid = pid;
            let now_ms = unsafe { GetTickCount64() };
            let hide_recover = !$show_window;
            log_line(
                base_dir,
                &format!(
                    "Sync guard recovering frozen KakaoTalkUI (prev_pid={}, reason={}, restore_visible={})",
                    prev_pid, $reason, $show_window
                ),
            );
            if prev_pid != 0 {
                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, prev_pid, &cover_thread);
                save_stashed_chats(base_dir, prev_pid, &[]);
                if disable_window_animations {
                    apply_dwm_no_anim_all(prev_pid, false);
                }
                if is_throttled {
                    set_eco_qos(prev_pid, false);
                    for wv in find_descendant_wv2_pids(prev_pid) {
                        set_eco_qos(wv, false);
                    }
                    is_throttled = false;
                }
            }
            if let Some(ss) = silent_send.take() {
                ss.stop();
            }
            if let Some(hd) = heic_drop.take() {
                hd.stop();
            }
            for hk in idle_hooks.drain(..) {
                unsafe { UnhookWinEvent(hk); }
            }
            if let Some(ct) = cover_thread.take() {
                ct.stop();
            }
            SHELL_HOOK_KAKAO_PID.store(0, Ordering::Release);
            if !h_proc.is_null() {
                unsafe { CloseHandle(h_proc); }
                h_proc = ptr::null_mut();
            }
            stop_existing_kakao_gracefully(base_dir);
            pid = 0;
            hidden_orig_tray_hwnd = ptr::null_mut();
            hidden_since = None;
            follow_up_probe_at = None;
            logged_cover_mode = false;
            seen_extra_kakao_pids.clear();
            pid_watcher.reset();

            match spawn_kakao_process(cfg, base_dir, kakao_root, kakao_exe, &[], hide_recover, with_webview, unsafe_qsg) {
                Ok(child) => {
                    let new_pid = child.id();
                    let new_h = unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, new_pid) };
                    if !new_h.is_null() {
                        pid = new_pid;
                        h_proc = new_h;
                        suppress_initial_show = hide_recover;
                        last_main_hidden = hide_recover;
                        pending_manual_show_until = if $show_window {
                            Some(Instant::now() + Duration::from_secs(14))
                        } else {
                            None
                        };
                        watch_start = Instant::now();
                        last_orig_tray_hide_at = Instant::now() - Duration::from_secs(60);
                        SHELL_HOOK_KAKAO_PID.store(pid as usize, Ordering::Release);

                        let need_et = cover_enabled
                            || solo_chat_on_notify
                            || minimize_to_tray
                            || toggle_chats
                            || disable_window_animations
                            || suppress_initial_show
                            || tray_icon.is_some();
                        if need_et {
                            let init_dark = if cover_enabled { resolve_effective_dark_mode() } else { true };
                            cover_thread = CoverThreadHandle::spawn(pid, cfg, init_dark, wake_event, suppress_initial_show);
                            if let Some(ref ct) = cover_thread {
                                ct.shared.enabled.store(cover_enabled, Ordering::Release);
                                ct.shared.crop_mode.store(crop_mode, Ordering::Release);
                                ct.shared.solo_chat_on_notify.store(solo_chat_on_notify, Ordering::Release);
                                ct.shared.minimize_to_tray.store(minimize_to_tray, Ordering::Release);
                                ct.shared.disable_window_animations.store(disable_window_animations, Ordering::Release);
                            }
                        } else if cfg.idle_trim_enabled {
                            unsafe {
                                let h1 = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                                if !h1.is_null() { idle_hooks.push(h1); }
                                let h2 = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                                if !h2.is_null() { idle_hooks.push(h2); }
                                let h3 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, ptr::null_mut(), idle_wake_event_cb, pid, 0, WINEVENT_OUTOFCONTEXT);
                                if !h3.is_null() { idle_hooks.push(h3); }
                            }
                        }

                        let init_scan = scan_kakao_windows(pid);
                        if disable_window_animations {
                            for &h in &init_scan.all_hwnds {
                                apply_dwm_no_anim_if_qwindow(h, true);
                            }
                        }
                        if suppress_flash {
                            stop_flash_all_kakao_windows(pid);
                        }
                        if silent_send_default {
                            silent_send = silent_send::SilentSendHandle::spawn(
                                pid,
                                base_dir,
                                init_scan.main_hwnd().unwrap_or(ptr::null_mut()),
                            );
                        }
                        if auto_convert_heic_drop {
                            heic_drop = heic_drop::HeicDropHandle::spawn(pid, base_dir);
                            if heic_drop.is_some() {
                                log_line(base_dir, &format!("Enabled HEIC->JPG auto-convert on drop (pid={})", pid));
                            }
                        }
                        sync_guard.on_kakao_restarted(now_ms, true);
                        log_line(
                            base_dir,
                            &format!(
                                "Sync guard recovered KakaoTalkUI (new_pid={}, hidden={}, reason={}, count={})",
                                pid,
                                hide_recover,
                                $reason,
                                sync_guard.total_recoveries()
                            ),
                        );
                    } else {
                        log_line(base_dir, &format!("Sync guard spawned KakaoTalkUI (pid={}) but OpenProcess failed", new_pid));
                        break;
                    }
                }
                Err(e) => {
                    log_line(base_dir, &format!("Sync guard failed to relaunch KakaoTalkUI: {}", e));
                    break;
                }
            }
        }};
    }

    loop {
        let mut wait_handles: Vec<HANDLE> = Vec::with_capacity(6);
        let proc_idx = if !h_proc.is_null() {
            let i = wait_handles.len() as DWORD;
            wait_handles.push(h_proc);
            Some(i)
        } else {
            None
        };
        let wake_idx = if !wake_event.is_null() {
            let i = wait_handles.len() as DWORD;
            wait_handles.push(wake_event);
            Some(i)
        } else {
            None
        };
        let proto_idx = reg_proto_watch.as_ref().map(|w| { let i = wait_handles.len() as DWORD; wait_handles.push(w.hevent); i });
        let run_idx = reg_run_watch.as_ref().map(|w| { let i = wait_handles.len() as DWORD; wait_handles.push(w.hevent); i });
        let net_route_idx = net_watch.as_ref().and_then(|w| w.route_handle()).map(|h| { let i = wait_handles.len() as DWORD; wait_handles.push(h); i });
        let net_addr_idx = net_watch.as_ref().and_then(|w| w.addr_handle()).map(|h| { let i = wait_handles.len() as DWORD; wait_handles.push(h); i });

        let timeout_ms: DWORD = if game_guard.is_paused() || game_guard.has_pending_transition() {
            300
        } else if suppress_initial_show {
            100
        } else if follow_up_probe_at.is_some() || emo_promo_followup_at.is_some() {
            350
        } else if cover_enabled && watch_start.elapsed() < Duration::from_secs(20) {
            250
        } else if last_main_hidden {
            600
        } else if game_guard.mode() != game_guard::GamePauseMode::Off {
            1000
        } else {
            1500
        };
        let wr = unsafe {
            MsgWaitForMultipleObjects(wait_handles.len() as DWORD, wait_handles.as_ptr(), 0, timeout_ms, QS_ALLINPUT)
        };
        if Some(wr) == proc_idx.map(|i| WAIT_OBJECT_0 + i) {
            break; // KakaoTalkUI exited while not game-paused
        }
        if Some(wr) == wake_idx.map(|i| WAIT_OBJECT_0 + i) {
            unsafe { ResetEvent(wake_event); }
        }
        if Some(wr) == proto_idx.map(|i| WAIT_OBJECT_0 + i) {
            thread::sleep(Duration::from_millis(80));
            repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
            if let Some(ref w) = reg_proto_watch { w.arm(); }
            if let Some(ref w) = reg_run_watch { w.arm(); }
            last_repair = Instant::now();
        } else if Some(wr) == run_idx.map(|i| WAIT_OBJECT_0 + i) {
            thread::sleep(Duration::from_millis(80));
            repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
            if let Some(ref w) = reg_run_watch { w.arm(); }
            if let Some(ref w) = reg_proto_watch { w.arm(); }
            last_repair = Instant::now();
        }
        if Some(wr) == net_route_idx.map(|i| WAIT_OBJECT_0 + i) {
            if let Some(ref mut nw) = net_watch {
                nw.arm_route();
            }
            sync_check_urgent = true;
            if pid != 0 && is_throttled {
                set_eco_qos(pid, false);
                for wv in find_descendant_wv2_pids(pid) {
                    set_eco_qos(wv, false);
                }
                is_throttled = false;
            }
            hidden_since = None;
        }
        if Some(wr) == net_addr_idx.map(|i| WAIT_OBJECT_0 + i) {
            if let Some(ref mut nw) = net_watch {
                nw.arm_addr();
            }
            sync_check_urgent = true;
            if pid != 0 && is_throttled {
                set_eco_qos(pid, false);
                for wv in find_descendant_wv2_pids(pid) {
                    set_eco_qos(wv, false);
                }
                is_throttled = false;
            }
            hidden_since = None;
        }

        pump_messages();

        // Handle OS power suspend/resume & session unlock events (unthrottle KakaoTalkUI during reconnect!)
        if POWER_SUSPENDED_FLAG.swap(false, Ordering::AcqRel) {
            sync_guard.on_power_suspend(unsafe { GetTickCount64() });
        }
        if POWER_RESUMED_FLAG.swap(false, Ordering::AcqRel) {
            let now_ms = unsafe { GetTickCount64() };
            sync_guard.on_power_resume(now_ms);
            sync_check_urgent = true;
            if pid != 0 && is_throttled {
                set_eco_qos(pid, false);
                for wv in find_descendant_wv2_pids(pid) {
                    set_eco_qos(wv, false);
                }
                is_throttled = false;
            }
            hidden_since = None;
        }
        if SESSION_UNLOCKED_FLAG.swap(false, Ordering::AcqRel) {
            sync_check_urgent = true;
            if pid != 0 && is_throttled {
                set_eco_qos(pid, false);
                for wv in find_descendant_wv2_pids(pid) {
                    set_eco_qos(wv, false);
                }
                is_throttled = false;
            }
            hidden_since = None;
        }

        // Handle pending custom proxy tray icon actions
        let tray_act = TRAY_PENDING_ACTION.with(|c| c.replace(TRAY_ACTION_NONE));
        let tray_hwnd_cur = tray_icon.as_ref().map(|t| t.hwnd).unwrap_or(ptr::null_mut());
        if tray_act != TRAY_ACTION_NONE {
            match tray_act {
                TRAY_ACTION_READD => {
                    if let Some(ref mut ti) = tray_icon {
                        ti.add_or_modify(NIM_ADD);
                        ti.rehook_shell(base_dir);
                    }
                    if pid != 0 {
                        if suppress_flash {
                            stop_flash_all_kakao_windows(pid);
                        }
                        // After Explorer restarts, Qt6 re-adds its own tray icon shortly -> reset tracker to re-hide
                        hidden_orig_tray_hwnd = ptr::null_mut();
                        // Also re-hide any stashed chat taskbar tabs on the fresh Explorer taskbar
                        let valid_stashed: Vec<HWND> = stashed_chats
                            .iter()
                            .copied()
                            .filter(|&ch| is_stashed_chat_window(ch))
                            .collect();
                        taskbar_set_tabs(&valid_stashed, false);
                    }
                }
                TRAY_ACTION_SHOW_FORCE => {
                    if two_point_assist.is_active() || game_guard.is_assist_active() {
                        two_point_assist.deactivate_sync();
                        game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                        if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                    }
                    if game_guard.is_paused() {
                        resume_kakao_from_pause!(true, None, "manual_show_force");
                    } else {
                        suppress_initial_show = false;
                        if let Some(ref ct) = cover_thread {
                            ct.shared.suppress_initial_show.store(false, Ordering::Release);
                        }
                        toggle_kakao_windows(
                            pid,
                            base_dir,
                            tray_hwnd_cur,
                            true,
                            toggle_chats,
                            &mut stashed_chats,
                            &mut main_was_front,
                            &mut is_throttled,
                            &mut hidden_since,
                            &cover_thread,
                        );
                    }
                    last_tray_toggle = Instant::now();
                }
                TRAY_ACTION_HOTKEY => {
                    if two_point_assist.is_active() || game_guard.is_assist_active() {
                        two_point_assist.deactivate_sync();
                        game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                        if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                    }
                    if game_guard.is_paused() {
                        resume_kakao_from_pause!(true, None, "manual_hotkey");
                    } else {
                        // 0ms debounce on global hotkey (MOD_NOREPEAT already blocks key-hold repeat!)
                        suppress_initial_show = false;
                        if let Some(ref ct) = cover_thread {
                            ct.shared.suppress_initial_show.store(false, Ordering::Release);
                        }
                        toggle_kakao_windows(
                            pid,
                            base_dir,
                            tray_hwnd_cur,
                            false,
                            toggle_chats,
                            &mut stashed_chats,
                            &mut main_was_front,
                            &mut is_throttled,
                            &mut hidden_since,
                            &cover_thread,
                        );
                    }
                }
                TRAY_ACTION_TOGGLE => {
                    if last_tray_toggle.elapsed() >= Duration::from_millis(150) {
                        if two_point_assist.is_active() || game_guard.is_assist_active() {
                            two_point_assist.deactivate_sync();
                            game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                            if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                        }
                        if game_guard.is_paused() {
                            resume_kakao_from_pause!(true, None, "manual_tray_click");
                        } else {
                            suppress_initial_show = false;
                            if let Some(ref ct) = cover_thread {
                                ct.shared.suppress_initial_show.store(false, Ordering::Release);
                            }
                            toggle_kakao_windows(
                                pid,
                                base_dir,
                                tray_hwnd_cur,
                                false,
                                toggle_chats,
                                &mut stashed_chats,
                                &mut main_was_front,
                                &mut is_throttled,
                                &mut hidden_since,
                                &cover_thread,
                            );
                        }
                        last_tray_toggle = Instant::now();
                    }
                }
                TRAY_ACTION_MENU => {
                    let cmd = if let Some(ref ti) = tray_icon {
                        let any_shown = if game_guard.is_paused() || pid == 0 {
                            false
                        } else {
                            let scan = scan_kakao_windows(pid);
                            let main_shown = scan
                                .main_hwnd()
                                .map(|h| unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 })
                                .unwrap_or(false);
                            main_shown || (toggle_chats && !scan.visible_chats().is_empty())
                        };
                        ti.show_context_menu(
                            any_shown,
                            game_guard.is_paused(),
                            game_guard.mode(),
                            game_guard.two_point_assist_enabled(),
                            sync_guard.is_enabled(),
                            toggle_chats,
                            solo_chat_on_notify,
                            minimize_to_tray,
                            suppress_flash,
                            hide_orig_tray,
                            cover_enabled,
                            crop_mode,
                            dismiss_emoticon_promo,
                            silent_send_default,
                            auto_convert_heic_drop,
                            disable_window_animations,
                        )
                    } else {
                        0
                    };
                    match cmd {
                        IDM_TOGGLE => {
                            if two_point_assist.is_active() || game_guard.is_assist_active() {
                                two_point_assist.deactivate_sync();
                                game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                                if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                            }
                            if game_guard.is_paused() {
                                resume_kakao_from_pause!(true, None, "manual_menu_resume");
                            } else {
                                suppress_initial_show = false;
                                if let Some(ref ct) = cover_thread {
                                    ct.shared.suppress_initial_show.store(false, Ordering::Release);
                                }
                                toggle_kakao_windows(
                                    pid,
                                    base_dir,
                                    tray_hwnd_cur,
                                    false,
                                    toggle_chats,
                                    &mut stashed_chats,
                                    &mut main_was_front,
                                    &mut is_throttled,
                                    &mut hidden_since,
                                    &cover_thread,
                                );
                            }
                            last_tray_toggle = Instant::now();
                        }
                        IDM_TOGGLE_CHATS => {
                            toggle_chats = !toggle_chats;
                            if !toggle_chats && pid != 0 {
                                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, pid, &cover_thread);
                            }
                        }
                        IDM_TOGGLE_SOLO_CHAT => {
                            solo_chat_on_notify = !solo_chat_on_notify;
                            if let Some(ref ct) = cover_thread {
                                ct.shared.solo_chat_on_notify.store(solo_chat_on_notify, Ordering::Release);
                            }
                        }
                        IDM_TOGGLE_MIN_TRAY => {
                            minimize_to_tray = !minimize_to_tray;
                            if let Some(ref ct) = cover_thread {
                                ct.shared.minimize_to_tray.store(minimize_to_tray, Ordering::Release);
                            }
                        }
                        IDM_TOGGLE_NO_FLASH => {
                            suppress_flash = !suppress_flash;
                            SUPPRESS_FLASH_ENABLED.store(suppress_flash, Ordering::Release);
                            save_config_bool_field(base_dir, "suppress_taskbar_flash", suppress_flash);
                            if suppress_flash {
                                if let Some(ref mut ti) = tray_icon {
                                    ti.rehook_shell(base_dir);
                                }
                                if pid != 0 {
                                    stop_flash_all_kakao_windows(pid);
                                }
                            }
                        }
                        IDM_TOGGLE_HIDE_ORIG_TRAY => {
                            hide_orig_tray = !hide_orig_tray;
                            if pid != 0 {
                                let scan = scan_kakao_windows(pid);
                                if let Some(qt_tray) = scan.qt_tray_hwnd {
                                    if set_original_kakao_tray_hidden(qt_tray, hide_orig_tray) {
                                        hidden_orig_tray_hwnd = if hide_orig_tray { qt_tray } else { ptr::null_mut() };
                                        if hide_orig_tray {
                                            last_orig_tray_hide_at = Instant::now();
                                        }
                                    }
                                }
                            }
                        }
                        IDM_TOGGLE_HOTKEY => {
                            if let Some(ref mut ti) = tray_icon {
                                let next = !ti.hotkey_registered;
                                ti.set_hotkey_enabled(next);
                            }
                        }
                        IDM_HOTKEY_CUSTOM => {
                            if let Some(ref mut ti) = tray_icon {
                                ti.capture_and_set_hotkey(base_dir);
                            }
                        }
                        IDM_HOTKEY_DISABLE => {
                            if let Some(ref mut ti) = tray_icon {
                                ti.change_hotkey(base_dir, "");
                            }
                        }
                        c if c >= IDM_HOTKEY_PRESET_BASE && (c - IDM_HOTKEY_PRESET_BASE) < HOTKEY_PRESETS.len() as u32 => {
                            let preset = HOTKEY_PRESETS[(c - IDM_HOTKEY_PRESET_BASE) as usize];
                            if let Some(ref mut ti) = tray_icon {
                                ti.change_hotkey(base_dir, preset);
                            }
                        }
                        IDM_AD_MODE_CROP | IDM_AD_MODE_COVER | IDM_AD_MODE_OFF => {
                            let new_enabled = cmd != IDM_AD_MODE_OFF;
                            let new_crop = cmd == IDM_AD_MODE_CROP;
                            cover_enabled = new_enabled;
                            if new_enabled {
                                crop_mode = new_crop;
                                let mode_str = if new_crop {
                                    "crop"
                                } else if cfg.cover_mode.eq_ignore_ascii_case("popup") {
                                    "popup"
                                } else {
                                    "child"
                                };
                                save_config_string_field(base_dir, "cover_mode", mode_str);
                            }
                            save_config_bool_field(base_dir, "cover_bottom_banner", cover_enabled);

                            if pid != 0 {
                                if cover_enabled && cover_thread.is_none() {
                                    cover_thread = CoverThreadHandle::spawn(pid, cfg, resolve_effective_dark_mode(), wake_event, false);
                                }
                                if let Some(ref ct) = cover_thread {
                                    if cover_enabled {
                                        let scan = scan_kakao_windows(pid);
                                        let mh = scan.main_hwnd().map(|h| h as usize).unwrap_or(0);
                                        ct.shared.owner_hwnd.store(mh, Ordering::Release);
                                        ct.shared.logged_in.store(is_kakao_logged_in(), Ordering::Release);
                                        ct.shared.dark_mode.store(resolve_effective_dark_mode(), Ordering::Release);
                                        ct.shared.probe_requested.store(true, Ordering::Release);
                                        ct.shared.cover_ready.store(false, Ordering::Release);
                                        logged_cover_mode = false;
                                    }
                                    ct.shared.crop_mode.store(crop_mode, Ordering::Release);
                                    ct.shared.enabled.store(cover_enabled, Ordering::Release);
                                    ct.notify_sync(true);
                                }
                            }
                        }
                        IDM_GAME_GUARD_AUTO | IDM_GAME_GUARD_EXCLUSIVE | IDM_GAME_GUARD_OFF => {
                            let new_mode = match cmd {
                                IDM_GAME_GUARD_EXCLUSIVE => game_guard::GamePauseMode::ExclusivePause,
                                IDM_GAME_GUARD_OFF => game_guard::GamePauseMode::Off,
                                _ => game_guard::GamePauseMode::Auto,
                            };
                            if new_mode != game_guard::GamePauseMode::Auto
                                && (two_point_assist.is_active() || game_guard.is_assist_active())
                            {
                                two_point_assist.deactivate_sync();
                                game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                                if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                            }
                            game_guard.set_mode(new_mode);
                            save_config_string_field(base_dir, "fullscreen_game_pause", new_mode.as_str());
                            log_line(base_dir, &format!("Changed fullscreen game guard mode -> {}", new_mode.as_str()));
                            if new_mode != game_guard::GamePauseMode::ExclusivePause && game_guard.is_paused() {
                                resume_kakao_from_pause!(false, None, "guard_mode_changed_menu");
                            }
                        }
                        IDM_GAME_GUARD_TWO_POINT => {
                            let next = !game_guard.two_point_assist_enabled();
                            if !next && (two_point_assist.is_active() || game_guard.is_assist_active()) {
                                two_point_assist.deactivate_sync();
                                game_guard.on_assist_released(unsafe { GetTickCount64() }, false);
                                if let Some(ref mut ti) = tray_icon { ti.set_tooltip("KakaoLight"); }
                            }
                            game_guard.set_two_point_assist_enabled(next);
                            save_config_bool_field(base_dir, "fullscreen_two_point_assist", next);
                            log_line(base_dir, &format!("Changed fullscreen 2px blindspot assist -> {}", next));
                        }
                        IDM_TOGGLE_SILENT_SEND => {
                            silent_send_default = !silent_send_default;
                            save_config_bool_field(base_dir, "silent_send_default", silent_send_default);
                            if pid != 0 {
                                if silent_send_default {
                                    if silent_send.is_none() {
                                        let scan = scan_kakao_windows(pid);
                                        silent_send = silent_send::SilentSendHandle::spawn(
                                            pid,
                                            base_dir,
                                            scan.main_hwnd().unwrap_or(ptr::null_mut()),
                                        );
                                    }
                                } else if let Some(ss) = silent_send.take() {
                                    ss.stop();
                                }
                            }
                        }
                        IDM_TOGGLE_HEIC_DROP => {
                            auto_convert_heic_drop = !auto_convert_heic_drop;
                            save_config_bool_field(base_dir, "auto_convert_heic_drop", auto_convert_heic_drop);
                            if pid != 0 {
                                if auto_convert_heic_drop {
                                    if heic_drop.is_none() {
                                        heic_drop = heic_drop::HeicDropHandle::spawn(pid, base_dir);
                                        if heic_drop.is_some() {
                                            log_line(base_dir, &format!("Enabled HEIC->JPG auto-convert on drop (pid={})", pid));
                                        }
                                    }
                                } else if let Some(hd) = heic_drop.take() {
                                    hd.stop();
                                    log_line(base_dir, "Disabled HEIC->JPG auto-convert on drop");
                                }
                            }
                        }
                        IDM_TOGGLE_NO_ANIM => {
                            disable_window_animations = !disable_window_animations;
                            save_config_bool_field(base_dir, "disable_window_animations", disable_window_animations);
                            if let Some(ref ct) = cover_thread {
                                ct.shared.disable_window_animations.store(disable_window_animations, Ordering::Release);
                            }
                            if pid != 0 {
                                apply_dwm_no_anim_all(pid, disable_window_animations);
                            }
                        }
                        IDM_TOGGLE_SYNC_GUARD => {
                            let next = !sync_guard.is_enabled();
                            sync_guard.set_enabled(next);
                            save_config_bool_field(base_dir, "sync_guard_enabled", next);
                            log_line(base_dir, &format!("Changed sync freeze auto-recovery guard -> {}", next));
                        }
                        IDM_TOGGLE_EMO_PROMO => {
                            dismiss_emoticon_promo = !dismiss_emoticon_promo;
                            save_config_bool_field(base_dir, "dismiss_emoticon_promo", dismiss_emoticon_promo);
                            log_line(base_dir, &format!("Changed emoticon promo auto-dismiss -> {}", dismiss_emoticon_promo));
                            if dismiss_emoticon_promo && pid != 0 {
                                let sc = scan_kakao_windows(pid);
                                if let Some(mh) = sc.main_hwnd() {
                                    if unsafe { IsWindowVisible(mh) != 0 && IsIconic(mh) == 0 } {
                                        silent_send::dismiss_emoticon_promo_async(mh, base_dir);
                                        last_emo_promo_check = Instant::now();
                                    }
                                }
                            }
                        }
                        IDM_RELOAD_ICON => {
                            if let Some(ref mut ti) = tray_icon {
                                let fresh = load_config(base_dir);
                                ti.reload_icon(base_dir, &fresh.tray_icon_path, kakao_exe);
                            }
                        }
                        IDM_OPEN_DIR => {
                            let _ = Command::new("explorer.exe").arg(base_dir).spawn();
                        }
                        IDM_RESTART => {
                            if pid != 0 {
                                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, pid, &cover_thread);
                            }
                            skip_post_exit_monitor = true;
                            spawn_restart_after_exit = true;
                            break;
                        }
                        IDM_QUIT_KAKAO => {
                            if pid != 0 {
                                restore_stashed_chats_immediately(&mut stashed_chats, base_dir, pid, &cover_thread);
                            }
                            skip_post_exit_monitor = true;
                            if let Some(ss) = silent_send.take() {
                                ss.stop();
                            }
                            if let Some(hd) = heic_drop.take() {
                                hd.stop();
                            }
                            drop(tray_icon.take());
                            if let Some(ct) = cover_thread.take() {
                                ct.stop();
                            }
                            if pid != 0 {
                                stop_existing_kakao_gracefully(base_dir);
                            }
                            break;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        // Instant 0ms emoticon promo dismissal right after hotkey/tray/show reveal (no 550ms tick wait!)
        if dismiss_emoticon_promo
            && pid != 0
            && matches!(tray_act, TRAY_ACTION_HOTKEY | TRAY_ACTION_TOGGLE | TRAY_ACTION_SHOW_FORCE)
        {
            if let Some(mh) = scan_kakao_windows(pid).main_hwnd() {
                if unsafe { IsWindowVisible(mh) != 0 && IsIconic(mh) == 0 } {
                    silent_send::dismiss_emoticon_promo_async(mh, base_dir);
                    last_emo_promo_check = Instant::now();
                    emo_promo_followup_at = Some(Instant::now() + Duration::from_millis(550));
                    prev_main_visible = true;
                }
            }
        }

        // Fullscreen Game Guard v3.0 evaluation (kernel D3DKMT + zero-kill 2px borderless blindspot assist)
        let guard_interval = if game_guard.is_paused() || game_guard.has_pending_transition() {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(950)
        };
        if (game_guard.is_paused()
            || game_guard.is_assist_active()
            || game_guard.mode() != game_guard::GamePauseMode::Off)
            && last_guard_check.elapsed() >= guard_interval
        {
            last_guard_check = Instant::now();
            if game_guard.is_paused() {
                // If user or a kakaotalk:// URL externally launched KakaoTalkUI while paused, re-attach seamlessly!
                let ext_pid = pid_watcher.poll_kakao_pids().first().copied();
                if let Some(ep) = ext_pid {
                    resume_kakao_from_pause!(true, Some(ep), "external_launch_while_paused");
                } else {
                    let now_ms = unsafe { GetTickCount64() };
                    let sample = game_guard::probe_fullscreen_env(0, self_pid, ptr::null_mut());
                    let game_alive = game_guard::is_process_instance_alive(
                        game_guard.paused_game_pid(),
                        game_guard.paused_game_created_ft(),
                    );
                    if let game_guard::GuardAction::ResumeKakao { show_window, reason } =
                        game_guard.step(now_ms, &sample, game_alive, false, false)
                    {
                        resume_kakao_from_pause!(show_window, None, reason);
                    }
                }
            } else if pid != 0 {
                let now_ms = unsafe { GetTickCount64() };
                let assist_hwnd = two_point_assist.active_hwnd();
                let was_assist_state = game_guard.is_assist_active();
                let assist_running = two_point_assist.is_active();
                let assist_aborted = two_point_assist.take_aborted_flag();
                let sample = game_guard::probe_fullscreen_env(pid, self_pid, assist_hwnd);

                // Log kernel-confirmed FSE/FSO transitions once per (GameKey, ScanoutClass) for diagnostics
                if sample.coherent
                    && !sample.fg_is_kakao_or_self
                    && !game_guard::is_excluded_non_game_exe(&sample.fg_exe)
                    && matches!(
                        sample.scanout,
                        game_guard::ScanoutClass::Exclusive | game_guard::ScanoutClass::Emulated
                    )
                {
                    let obs = (sample.game_key(), sample.scanout);
                    if last_observed_fs_key != Some(obs) {
                        last_observed_fs_key = Some(obs);
                        log_line(
                            base_dir,
                            &format!(
                                "Fullscreen game guard observed {} (game={}, pid={}, kmt_owner={:?}, quns={:?}, stock_sees={}; zero-kill/no-overlay)",
                                sample.scanout.as_str(),
                                sample.fg_exe,
                                sample.fg_pid,
                                sample.kmt_owner,
                                sample.quns,
                                sample.kakao_sees_fs
                            ),
                        );
                    }
                } else if !sample.fg_covers_monitor {
                    last_observed_fs_key = None;
                }

                let act = game_guard.step(now_ms, &sample, false, assist_running, assist_aborted);
                if was_assist_state && !game_guard.is_assist_active() {
                    if let Some(ref mut ti) = tray_icon {
                        ti.set_tooltip("KakaoLight");
                    }
                    log_line(
                        base_dir,
                        &format!(
                            "Fullscreen game guard 2px assist self-released by watchdog (occluded={})",
                            assist_aborted
                        ),
                    );
                }

                match act {
                    game_guard::GuardAction::ActivateAssist {
                        key,
                        game_exe,
                        monitor_rc,
                        reason,
                    } => {
                        if two_point_assist.activate(monitor_rc, key.pid, key.hwnd) {
                            let tip_exe = game_exe.clone();
                            game_guard.on_assist_activated(key, game_exe);
                            if let Some(ref mut ti) = tray_icon {
                                ti.set_tooltip(&format!("KakaoLight (무종료 게임 보정: {})", tip_exe));
                            }
                            log_line(
                                base_dir,
                                &format!(
                                    "Fullscreen game guard activated 2px zero-kill assist (game={}, pid={}, kmt_owner={:?}, quns={:?}, reason={})",
                                    tip_exe, key.pid, sample.kmt_owner, sample.quns, reason
                                ),
                            );
                        } else {
                            game_guard.on_assist_failed(now_ms, key);
                            log_line(
                                base_dir,
                                &format!(
                                    "Fullscreen game guard 2px assist skipped/aborted during activation (game={}, pid={})",
                                    game_exe, key.pid
                                ),
                            );
                        }
                    }
                    game_guard::GuardAction::ReleaseAssist { reason } => {
                        let prev_exe = game_guard.active_assist_exe().to_string();
                        two_point_assist.deactivate_sync();
                        game_guard.on_assist_released(now_ms, reason == "assist_occluded");
                        if let Some(ref mut ti) = tray_icon {
                            ti.set_tooltip("KakaoLight");
                        }
                        log_line(
                            base_dir,
                            &format!(
                                "Fullscreen game guard released 2px zero-kill assist (game={}, reason={})",
                                prev_exe, reason
                            ),
                        );
                    }
                    game_guard::GuardAction::PauseKakao { key, game_exe, reason } => {
                        pause_kakao_for_game!(key, game_exe, reason);
                    }
                    game_guard::GuardAction::ResumeKakao { show_window, reason } => {
                        resume_kakao_from_pause!(show_window, None, reason);
                    }
                    game_guard::GuardAction::None => {}
                }
            }
        }

        if game_guard.is_paused() || pid == 0 {
            if cfg.auto_repair_hooks && last_repair.elapsed() >= Duration::from_secs(900) {
                repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
                last_repair = Instant::now();
            }
            continue;
        }

        // Instant EcoQoS lift on foreground/show WinEvent (<1ms latency!)
        if is_throttled && INSTANT_WAKE_REQUESTED.swap(false, Ordering::Acquire) {
            set_eco_qos(pid, false);
            for wv in find_descendant_wv2_pids(pid) {
                set_eco_qos(wv, false);
            }
            is_throttled = false;
            hidden_since = None;
        }

        // Handle stashed/new chat window natively woken by KakaoTalk (notification toast click or chat-list open)
        if let Some(ref ct) = cover_thread {
            let woken = ct.shared.woken_chat_hwnd.swap(0, Ordering::AcqRel) as HWND;
            if !woken.is_null() && unsafe { IsWindow(woken) != 0 } {
                let was_stashed = stashed_chats.contains(&woken);
                if solo_chat_on_notify && !was_stashed {
                    // Defense-in-depth: solo-wake path is strictly for genuinely stashed chat windows.
                } else {
                    if is_throttled {
                        set_eco_qos(pid, false);
                        for wv in find_descendant_wv2_pids(pid) {
                            set_eco_qos(wv, false);
                        }
                        is_throttled = false;
                    }
                    hidden_since = None;

                    if was_stashed {
                        uncloak_stashed_chat_fast(woken);
                        taskbar_set_tab(woken, true);
                    }
                    let prev_len = stashed_chats.len();
                    stashed_chats.retain(|&h| h != woken && is_stashed_chat_window(h));
                    if stashed_chats.len() != prev_len {
                        sync_and_save_stashed_chats(base_dir, pid, &stashed_chats, &cover_thread);
                    }

                    if solo_chat_on_notify {
                        // Option A (solo_chat_on_notify=ON): keep main window & other stashed chats hidden;
                        // bring ONLY the woken chat window cleanly to foreground with focus!
                        if unsafe { GetForegroundWindow() } != woken {
                            bring_to_front_with_focus(tray_hwnd_cur, woken, pid);
                        }
                        log_line(
                            base_dir,
                            &format!("Woke stashed chat window on notification/open (hwnd=0x{:X}, solo=true)", woken as usize),
                        );
                    } else {
                        // Option A (solo_chat_on_notify=OFF): restore hidden main window & other stashed chats
                        // behind the woken chat window, keeping the clicked chat frontmost with focus!
                        let scan_wake = scan_kakao_windows(pid);
                        let main_h = scan_wake.main_hwnd();
                        let main_hidden = main_h
                            .map(|h| unsafe { IsWindowVisible(h) == 0 || IsIconic(h) != 0 })
                            .unwrap_or(false);
                        if main_hidden || !stashed_chats.is_empty() {
                            let now_ms = unsafe { GetTickCount64() };
                            ct.shared.allow_main_until_ms.store(now_ms + 2000, Ordering::Release);
                            ct.shared.self_restoring_until_ms.store(now_ms + 700, Ordering::Release);
                            let qt_needs_sync = ct.shared.qt_needs_sync.swap(false, Ordering::AcqRel);

                            if unsafe { GetForegroundWindow() } != woken {
                                bring_to_front_with_focus(tray_hwnd_cur, woken, pid);
                            }
                            let others: Vec<HWND> = stashed_chats
                                .drain(..)
                                .filter(|&h| h != woken && unsafe { IsWindow(h) != 0 })
                                .collect();
                            sync_and_save_stashed_chats(base_dir, pid, &stashed_chats, &cover_thread);
                            let mut behind_list: Vec<(HWND, bool)> = Vec::with_capacity(others.len() + 1);
                            for ch in others {
                                behind_list.push((ch, false));
                            }
                            if let Some(mh) = main_h {
                                if main_hidden {
                                    behind_list.push((mh, true));
                                }
                            }
                            restore_windows_atomic(
                                tray_hwnd_cur,
                                scan_wake.qt_tray_hwnd,
                                pid,
                                &behind_list,
                                woken,
                                qt_needs_sync,
                                &cover_thread,
                            );
                            ct.notify_sync(true);
                            log_line(
                                base_dir,
                                &format!("Woke chat & restored KakaoTalk windows behind it (hwnd=0x{:X}, solo=false)", woken as usize),
                            );
                        }
                    }
                }
            }
        }

        // Fast event-driven theme & sidebar probe (off the cover UI thread; zero BitBlt when cover is off!)
        if let Some(ref ct) = cover_thread {
            let probe_req = ct.shared.probe_requested.swap(false, Ordering::AcqRel);
            if cover_enabled {
                let follow_due = follow_up_probe_at.map(|t| Instant::now() >= t).unwrap_or(false);
                if probe_req || follow_due {
                    if probe_req {
                        follow_up_probe_at = Some(Instant::now() + Duration::from_millis(350));
                    } else {
                        follow_up_probe_at = None;
                    }
                    let owner = ct.shared.owner_hwnd.load(Ordering::Acquire) as HWND;
                    let mut changed = false;
                    let logged = is_kakao_logged_in();
                    if ct.shared.logged_in.swap(logged, Ordering::AcqRel) != logged {
                        changed = true;
                    }
                    let dark = resolve_effective_dark_mode();
                    if ct.shared.dark_mode.swap(dark, Ordering::AcqRel) != dark {
                        changed = true;
                    }
                    if !owner.is_null() {
                        if let Some(has_sb) = probe_foreground_has_sidebar(owner, cfg.banner_height_dip, cfg.sidebar_width_dip) {
                            if ct.shared.has_sidebar.swap(has_sb, Ordering::AcqRel) != has_sb {
                                changed = true;
                            }
                        }
                    }
                    last_probe = Instant::now();
                    if changed {
                        ct.notify_sync(false);
                    }
                }
            } else {
                follow_up_probe_at = None;
            }
        }

        let min_interval = if suppress_initial_show {
            Duration::from_millis(100)
        } else if watch_start.elapsed() < Duration::from_secs(20) {
            Duration::from_millis(200)
        } else if last_main_hidden {
            Duration::from_millis(550)
        } else {
            Duration::from_millis(1200)
        };
        if last_tick.elapsed() < min_interval {
            continue;
        }
        last_tick = Instant::now();

        let scan = scan_kakao_windows(pid);
        let logged_now = is_kakao_logged_in();
        let main_visible_now = scan
            .main_hwnd()
            .map(|h| unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 })
            .unwrap_or(false);
        last_main_hidden = !main_visible_now;

        // Auto-dismiss sidebar Emoticon Shop promo bubble ONLY when main window is actually
        // visible (zero focus steal while hidden, zero idle polling!).
        if dismiss_emoticon_promo && logged_now && main_visible_now {
            if let Some(mh) = scan.main_hwnd() {
                let just_revealed = !prev_main_visible;
                let followup_due = emo_promo_followup_at.map(|t| Instant::now() >= t).unwrap_or(false);
                if just_revealed {
                    silent_send::dismiss_emoticon_promo_async(mh, base_dir);
                    last_emo_promo_check = Instant::now();
                    emo_promo_followup_at = Some(Instant::now() + Duration::from_millis(550));
                } else if followup_due {
                    silent_send::dismiss_emoticon_promo_async(mh, base_dir);
                    last_emo_promo_check = Instant::now();
                    emo_promo_followup_at = None;
                } else if last_emo_promo_check.elapsed() >= Duration::from_secs(30) {
                    silent_send::dismiss_emoticon_promo_async(mh, base_dir);
                    last_emo_promo_check = Instant::now();
                }
            }
        } else {
            emo_promo_followup_at = None;
        }
        prev_main_visible = main_visible_now;

        // Detect external 2nd KakaoTalkUI.exe launch via zero-page-fault EnumProcesses diff!
        // (e.g. clicking a pinned Taskbar icon pointing to stock KakaoTalkUI.exe while main is hidden)
        if watch_start.elapsed() >= Duration::from_secs(3)
            && hwnd_pid(unsafe { GetForegroundWindow() }) != pid
        {
            let running_k = pid_watcher.poll_kakao_pids();
            seen_extra_kakao_pids.retain(|ep| running_k.contains(ep));
            let mut new_extra: Option<DWORD> = None;
            for &rp in running_k {
                if rp != pid && !seen_extra_kakao_pids.contains(&rp) {
                    seen_extra_kakao_pids.push(rp);
                    new_extra = Some(rp);
                }
            }
            if let Some(extra_pid) = new_extra {
                suppress_initial_show = false;
                if let Some(ref ct) = cover_thread {
                    ct.shared.suppress_initial_show.store(false, Ordering::Release);
                }
                toggle_kakao_windows(
                    pid,
                    base_dir,
                    tray_hwnd_cur,
                    true,
                    toggle_chats,
                    &mut stashed_chats,
                    &mut main_was_front,
                    &mut is_throttled,
                    &mut hidden_since,
                    &cover_thread,
                );
                last_main_hidden = false;
                log_line(
                    base_dir,
                    &format!("Detected external KakaoTalkUI launch (pid={}) -> woke KakaoTalk to foreground", extra_pid),
                );
                if cfg.auto_repair_hooks {
                    repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
                    last_repair = Instant::now();
                }
            }
        }

        // Safety net: ensure no un-minimized chat window ever stays cloaked or stale in stashed_chats
        {
            let mut stashed_changed = false;
            stashed_chats.retain(|&h| {
                if unsafe { IsWindow(h) == 0 } {
                    stashed_changed = true;
                    return false;
                }
                if unsafe { IsIconic(h) == 0 && IsWindowVisible(h) != 0 } {
                    let _ = uncloak_stashed_chat_fast(h);
                    taskbar_set_tab(h, true);
                    stashed_changed = true;
                    return false;
                }
                true
            });
            if stashed_changed {
                sync_and_save_stashed_chats(base_dir, pid, &stashed_chats, &cover_thread);
            }
        }

        if let Some(ref ss) = silent_send {
            ss.set_owner_hwnd(scan.main_hwnd().unwrap_or(ptr::null_mut()));
        }

        // Hide original KakaoTalk tray icon from taskbar & overflow (`^`) once Qt6 registers it,
        // AND automatically re-hide it whenever Qt6 re-adds or clears NIS_HIDDEN on the SAME HWND
        // (e.g. post-login icon refresh, badge update, sleep/wake, or Explorer startup settle).
        if hide_orig_tray {
            if let Some(qt_tray) = scan.qt_tray_hwnd {
                let is_new_hwnd = qt_tray != hidden_orig_tray_hwnd;
                let reappeared = !is_new_hwnd
                    && last_orig_tray_hide_at.elapsed() >= Duration::from_millis(1500)
                    && is_original_kakao_tray_visible(qt_tray);
                if is_new_hwnd || reappeared {
                    if set_original_kakao_tray_hidden(qt_tray, true) {
                        hidden_orig_tray_hwnd = qt_tray;
                        last_orig_tray_hide_at = Instant::now();
                        if is_new_hwnd {
                            log_line(base_dir, &format!("Hidden original KakaoTalk tray icon (hwnd=0x{:X}, NIS_HIDDEN)", qt_tray as usize));
                        } else if last_orig_tray_rehide_log.elapsed() >= Duration::from_secs(60) {
                            last_orig_tray_rehide_log = Instant::now();
                            log_line(base_dir, &format!("Re-hidden original KakaoTalk tray icon after Qt6/Explorer reset (hwnd=0x{:X}, NIS_HIDDEN)", qt_tray as usize));
                        }
                    }
                }
            }
        }

        // Manual resume wake guard: once newly resumed KakaoTalk finishes login, ensure main window comes to front
        if let Some(until) = pending_manual_show_until {
            if Instant::now() >= until {
                pending_manual_show_until = None;
            } else if logged_now {
                if let Some(mh) = scan.main_hwnd() {
                    if unsafe { IsWindowVisible(mh) == 0 || IsIconic(mh) != 0 } {
                        wake_main_window_qt_native(tray_hwnd_cur, scan.qt_tray_hwnd, mh, pid, true, ptr::null_mut(), true);
                    } else if unsafe { GetForegroundWindow() } != mh {
                        bring_to_front_with_focus(tray_hwnd_cur, mh, pid);
                    }
                    pending_manual_show_until = None;
                }
            }
        }

        // Start-hidden guard: hide auto-opened main window during initial launch (never hides login screen!)
        if suppress_initial_show {
            if watch_start.elapsed() >= Duration::from_secs(18) {
                suppress_initial_show = false;
                if let Some(ref ct) = cover_thread {
                    ct.shared.suppress_initial_show.store(false, Ordering::Release);
                }
            } else if logged_now {
                if let Some(mh) = scan.main_hwnd() {
                    if unsafe { IsWindowVisible(mh) != 0 } {
                        unsafe { ShowWindow(mh, SW_HIDE); }
                    }
                }
            }
        }

        if let Some(ref ct) = cover_thread {
            let new_owner = scan.main_hwnd().map(|h| h as usize).unwrap_or(0);
            let prev_owner = ct.shared.owner_hwnd.swap(new_owner, Ordering::AcqRel);
            let logged = logged_now;
            let prev_logged = ct.shared.logged_in.swap(logged, Ordering::AcqRel);
            let mut need_sync = prev_owner != new_owner || prev_logged != logged;

            // Periodic theme & Lock-Mode check only every 3s when cover is enabled (zero BitBlt when disabled)
            if cover_enabled && (last_probe.elapsed() >= Duration::from_secs(3) || prev_owner != new_owner) {
                let dark = resolve_effective_dark_mode();
                if ct.shared.dark_mode.swap(dark, Ordering::AcqRel) != dark {
                    need_sync = true;
                }
                if new_owner != 0 {
                    if let Some(has_sb) = probe_foreground_has_sidebar(new_owner as HWND, cfg.banner_height_dip, cfg.sidebar_width_dip) {
                        if ct.shared.has_sidebar.swap(has_sb, Ordering::AcqRel) != has_sb {
                            need_sync = true;
                        }
                    }
                }
                last_probe = Instant::now();
            }

            if cover_enabled
                && crop_mode
                && new_owner != 0
                && !ct.shared.main_curtain_active.load(Ordering::Acquire)
                && unsafe { IsWindowVisible(new_owner as HWND) != 0 && IsIconic(new_owner as HWND) == 0 }
            {
                if !cfg.block_webview2 && !ct.shared.crop_ad_collapsed.load(Ordering::Acquire) {
                    need_sync = true;
                } else if ct.shared.crop_active.load(Ordering::Acquire) {
                    // Self-heal if Qt6/DWM ever reset SetWindowRgn between events (~1us GDI check)
                    let mut cur_rgn = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                    let rtype = unsafe { GetWindowRgnBox(new_owner as HWND, &mut cur_rgn) };
                    let exp_b = ct.shared.crop_rgn_bottom.load(Ordering::Acquire);
                    if rtype <= 1 || (exp_b > 0 && cur_rgn.bottom != exp_b) {
                        need_sync = true;
                    }
                }
            }

            if need_sync {
                ct.notify_sync(prev_owner != new_owner);
            }
            if cover_enabled && !logged_cover_mode && ct.shared.cover_ready.load(Ordering::Acquire) {
                if crop_mode {
                    let bmode = match ct.shared.crop_border_mode.load(Ordering::Acquire) {
                        1 => "dwm_margins",
                        2 => "ncrp_disabled",
                        _ => "unknown",
                    };
                    log_line(
                        base_dir,
                        &format!(
                            "Activated bottom banner crop (border_mode={}, wv2_blocked={}, owner=0x{:X})",
                            bmode,
                            cfg.block_webview2,
                            new_owner
                        ),
                    );
                } else {
                    let is_child = ct.shared.actual_child_mode.load(Ordering::Acquire);
                    log_line(
                        base_dir,
                        &format!(
                            "Attached bottom banner cover (mode={}, requested={}, owner=0x{:X})",
                            if is_child { "WS_CHILD" } else { "WS_POPUP" },
                            cfg.cover_mode,
                            new_owner
                        ),
                    );
                }
                logged_cover_mode = true;
            }
            let cur_sup = ct.shared.solo_suppressed_count.load(Ordering::Relaxed);
            if cur_sup != last_solo_suppressed {
                log_line(base_dir, &format!("Suppressed auto-opened main window on notification chat (count={})", cur_sup));
                last_solo_suppressed = cur_sup;
            }
        }

        // Sync Freeze / Zombie LOCO Guardian evaluation:
        // - 1s while a candidate toast is visible
        // - 3s while an anomaly/transition timer is armed
        // - 10s in calm steady-state (instant wake on NotifyRouteChange / NotifyAddrChange / Power / Unlock)
        let sync_interval = if scan.loading_toast_hwnd.is_some() {
            Duration::from_millis(1000)
        } else if sync_guard.has_active_watch() {
            Duration::from_secs(3)
        } else {
            Duration::from_secs(10)
        };
        if sync_check_urgent || last_sync_check.elapsed() >= sync_interval {
            sync_check_urgent = false;
            last_sync_check = Instant::now();
            let now_ms = unsafe { GetTickCount64() };
            let net = sync_guard::probe_network_env();
            let tcp_sockets = sync_guard::probe_kakao_tcp(pid);
            let fg_is_kakao = hwnd_pid(unsafe { GetForegroundWindow() }) == pid;
            let sample = sync_guard::SyncSample {
                kakao_uptime_ms: watch_start.elapsed().as_millis() as u64,
                kakao_logged_in: logged_now,
                kakao_call_active: game_guard::is_kakao_call_active(pid),
                kakao_any_visible: scan.any_active_visible,
                kakao_is_foreground: fg_is_kakao,
                has_internet_route: net.has_internet_route,
                best_if_index: net.best_if_index,
                active_local_ips: net.active_local_ips,
                tcp_sockets,
                loading_toast_hwnd: scan.loading_toast_hwnd.map(|h| h as usize),
            };
            match sync_guard.step(now_ms, &sample) {
                sync_guard::SyncAction::None => {}
                sync_guard::SyncAction::ProbeToastText(toast_h) => {
                    let is_loading = silent_send::probe_window_uia_texts_with_timeout(toast_h as HWND, 800)
                        .map(|texts| texts.iter().any(|t| sync_guard::is_loading_toast_text(t)))
                        .unwrap_or(false);
                    sync_guard.on_toast_probe_result(toast_h, is_loading);
                    if is_loading {
                        log_line(
                            base_dir,
                            &format!("Sync guard detected persistent loading toast (hwnd=0x{:X}), monitoring for stall", toast_h),
                        );
                    }
                }
                sync_guard::SyncAction::RecoverKakao {
                    reason,
                    restore_visible,
                    require_reachability,
                } => {
                    let reachable = !require_reachability || sync_guard::verify_kakao_server_reachable();
                    if reachable {
                        recover_kakao_from_sync_freeze!(restore_visible, reason);
                        continue;
                    } else {
                        log_line(
                            base_dir,
                            &format!("Sync guard deferred recovery (reason={}): Kakao servers currently unreachable", reason),
                        );
                    }
                }
            }
        }

        if cfg.idle_trim_enabled {
            if scan.any_active_visible {
                hidden_since = None;
                if is_throttled {
                    set_eco_qos(pid, false);
                    for wv in find_descendant_wv2_pids(pid) {
                        set_eco_qos(wv, false);
                    }
                    is_throttled = false;
                }
            } else {
                let now = Instant::now();
                let start = *hidden_since.get_or_insert(now);
                let idle_secs = now.duration_since(start).as_secs();
                if idle_secs >= cfg.idle_trim_delay_sec {
                    if !is_throttled {
                        set_eco_qos(pid, true);
                        trim_working_set(pid);
                        for wv in find_descendant_wv2_pids(pid) {
                            set_eco_qos(wv, true);
                            trim_working_set(wv);
                        }
                        trim_self();
                        is_throttled = true;
                        last_trim = now;
                    } else if now.duration_since(last_trim).as_secs() >= cfg.idle_trim_reapply_sec {
                        trim_working_set(pid);
                        for wv in find_descendant_wv2_pids(pid) {
                            trim_working_set(wv);
                        }
                        trim_self();
                        last_trim = now;
                    }
                }
            }
        }

        if cfg.auto_repair_hooks && last_repair.elapsed() >= Duration::from_secs(900) {
            repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
            last_repair = Instant::now();
        }
    }

    if !spawn_restart_after_exit && pid != 0 {
        // KakaoTalkUI exited (or watcher exiting cleanly) -> clear stale stashed chat journal
        save_stashed_chats(base_dir, pid, &[]);
    }
    if disable_window_animations && pid != 0 {
        apply_dwm_no_anim_all(pid, false);
    }
    if let Some(ss) = silent_send.take() {
        ss.stop();
    }
    if let Some(hd) = heic_drop.take() {
        hd.stop();
    }
    drop(tray_icon);
    drop(net_watch);
    drop(reg_proto_watch);
    drop(reg_run_watch);
    for hk in idle_hooks {
        unsafe { UnhookWinEvent(hk); }
    }
    if let Some(ct) = cover_thread {
        ct.stop();
    }
    if !wake_event.is_null() {
        unsafe { CloseHandle(wake_event); }
    }
    if !h_proc.is_null() {
        unsafe { CloseHandle(h_proc); }
    }

    if spawn_restart_after_exit {
        unsafe { CloseHandle(h_mutex) };
        let _ = Command::new(self_exe).arg("--restart").spawn();
        return;
    }

    // Extended 90s post-exit monitor to survive slow KakaoTalk self-updates!
    if cfg.auto_repair_hooks && !skip_post_exit_monitor {
        for _ in 0..30 {
            thread::sleep(Duration::from_secs(3));
            repair_hooks(self_exe, base_dir, kakao_root, kakao_exe);
            let newer = list_processes_by_name("kakaotalkui.exe");
            if !newer.is_empty() && newer[0].0 != pid {
                if let Some(sha) = sha256_file_hex(kakao_exe) {
                    save_state_journal(base_dir, kakao_exe, &sha);
                }
                log_line(base_dir, &format!("Detected post-update/restarted KakaoTalkUI (pid={}), re-attaching watcher with fresh config", newer[0].0));
                let fresh_cfg = load_config(base_dir);
                unsafe { CloseHandle(h_mutex) };
                watch_kakao(newer[0].0, &fresh_cfg, self_exe, base_dir, kakao_root, kakao_exe, fresh_cfg.start_hidden, with_webview, unsafe_qsg);
                return;
            }
        }
    }

    unsafe { CloseHandle(h_mutex) };
}

// ============================================================================
// --doctor Self-Diagnostic Command (Non-destructive full health report)
// ============================================================================
fn run_doctor(self_exe: &Path, base_dir: &Path, kakao_exe: &Path, cfg: &Config) {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("=== KakaoLight v{} --doctor ===", VERSION_STR));
    lines.push(format!("Self EXE   : {}", self_exe.display()));
    lines.push(format!("Kakao EXE  : {} (exists={})", kakao_exe.display(), kakao_exe.exists()));
    if kakao_exe.exists() {
        let sz = fs::metadata(kakao_exe).map(|m| m.len()).unwrap_or(0);
        let sha = sha256_file_hex(kakao_exe).unwrap_or_else(|| "ERR".to_string());
        lines.push(format!("Kakao Size : {} bytes | SHA-256: {}", sz, sha));
        save_state_journal(base_dir, kakao_exe, &sha);
    }
    let self_str = self_exe.to_string_lossy();
    let miss_tag = if cfg.auto_repair_hooks { "DRIFT" } else { "PORTABLE" };
    let run_val = reg_read_sz(r"Software\Microsoft\Windows\CurrentVersion\Run", "Talk").unwrap_or_else(|| "<MISSING>".to_string());
    lines.push(format!("Run\\Talk   : {} [{}]", run_val, if run_val.contains(self_str.as_ref()) { "OK" } else { miss_tag }));
    for proto in &HOOKED_PROTOCOLS {
        let v = reg_read_sz(proto, "").unwrap_or_else(|| "<MISSING>".to_string());
        let short = proto.split('\\').nth(2).unwrap_or(proto);
        lines.push(format!("Proto {:9}: {} [{}]", short, v, if v.contains(self_str.as_ref()) { "OK" } else { miss_tag }));
    }
    if let Some(roaming) = env::var_os("APPDATA").map(PathBuf::from) {
        let start_dir = roaming.join(r"Microsoft\Windows\Start Menu\Programs");
        let main_lnk = ["카카오톡.lnk", "KakaoTalk.lnk"]
            .iter()
            .map(|n| start_dir.join(n))
            .find(|p| p.exists())
            .unwrap_or_else(|| start_dir.join("카카오톡.lnk"));
        let t = read_shortcut_target_args(&main_lnk).map(|(p, a)| format!("{} {}", p, a)).unwrap_or_else(|| "<MISSING>".to_string());
        lines.push(format!("StartMenu  : {} [{}]", t.trim(), if t.to_ascii_lowercase().contains("kakaolight") { "OK" } else { miss_tag }));
        let tb_dir = taskbar_pinned_dir(&roaming);
        if let Ok(entries) = fs::read_dir(&tb_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
                    if let Some((cur_target, cur_args)) = read_shortcut_target_args(&p) {
                        if is_kakao_shortcut_target(&cur_target) || is_kakaolight_shortcut_target(&cur_target) {
                            let full = format!("{} {}", cur_target, cur_args);
                            lines.push(format!(
                                "TaskBar    : {} -> {} [{}]",
                                p.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
                                full.trim(),
                                if is_kakaolight_shortcut_target(&cur_target) { "OK" } else { miss_tag }
                            ));
                        }
                    }
                }
            }
        }
    }
    if let Some(prof) = env::var_os("USERPROFILE").map(PathBuf::from) {
        let desk_lnk = ["카카오톡.lnk", "KakaoTalk.lnk"]
            .iter()
            .map(|n| prof.join("Desktop").join(n))
            .find(|p| p.exists())
            .unwrap_or_else(|| prof.join(r"Desktop\카카오톡.lnk"));
        let t = read_shortcut_target_args(&desk_lnk).map(|(p, a)| format!("{} {}", p, a)).unwrap_or_else(|| "<MISSING>".to_string());
        lines.push(format!("Desktop    : {} [{}]", t.trim(), if t.to_ascii_lowercase().contains("kakaolight") { "OK" } else { miss_tag }));
    }
    let pdb_present = base_dir.join("KakaoLight.pdb").exists();
    lines.push(format!("PDB Clean  : {}", if !pdb_present { "OK (no .pdb)" } else { "WARN (.pdb present)" }));
    let inapp = read_inapp_theme_setting().unwrap_or_else(|| "UNKNOWN".to_string());
    lines.push(format!("Theme      : talkSetting.db={} | WinDark={} | EffectiveDark={}", inapp, is_windows_dark_mode(), resolve_effective_dark_mode()));
    lines.push(format!(
        "Config     : wv2_block={} | font={} | disable_df={} | cover={}({}) | emo_promo={} | tray={}(chats={}, start_hidden={}, solo_notify={}, min_tray={}, no_flash={}, hide_orig={}, hotkey={}, silent_send={}, heic_drop={}, no_anim={}) | game_guard={}(2px_assist={}, {}s/{}s) | sync_guard={} | idle={}s/{}s | auto_hooks={} | mi_reserve={} | mi_pod={}",
        cfg.block_webview2, cfg.font_engine, cfg.disable_qml_distancefield, cfg.cover_bottom_banner, cfg.cover_mode, cfg.dismiss_emoticon_promo,
        cfg.tray_icon_enabled, cfg.tray_toggle_chats, cfg.start_hidden, cfg.solo_chat_on_notify, cfg.minimize_to_tray, cfg.suppress_taskbar_flash, cfg.hide_original_tray, cfg.toggle_hotkey, cfg.silent_send_default, cfg.auto_convert_heic_drop, cfg.disable_window_animations,
        cfg.fullscreen_game_pause, cfg.fullscreen_two_point_assist, cfg.fullscreen_pause_delay_sec, cfg.fullscreen_resume_delay_sec,
        cfg.sync_guard_enabled,
        cfg.idle_trim_delay_sec, cfg.idle_trim_reapply_sec, cfg.auto_repair_hooks, cfg.mimalloc_arena_reserve, cfg.mimalloc_page_commit_on_demand
    ));
    let cur_quns = game_guard::query_user_notification_state();
    let gg_sample = game_guard::probe_fullscreen_env(0, unsafe { GetCurrentProcessId() }, ptr::null_mut());
    lines.push(format!(
        "Game Guard : D3DKMT={} | QUNS={} ({}) | scanout={} (owner={:?}, global={}, matched={}) | kakao_sees_fs={}",
        if game_guard::is_d3dkmt_available() { "OK" } else { "UNAVAILABLE" },
        cur_quns,
        game_guard::quns_name(cur_quns),
        gg_sample.scanout.as_str(),
        gg_sample.kmt_owner,
        gg_sample.kmt_any_exclusive,
        gg_sample.kmt_output_matched,
        game_guard::check_kakao_sees_fullscreen()
    ));
    let net_diag = sync_guard::probe_network_env();
    lines.push(format!(
        "HEIF Codec : {}",
        if heic_drop::probe_heif_decoder_available() { "OK (Microsoft HEIF WIC Decoder)" } else { "MISSING (install HEIF Image Extension)" }
    ));
    let running = list_processes_by_name("kakaotalkui.exe");
    let loco_desc = if let Some(&(kpid, _)) = running.first() {
        let eps = sync_guard::probe_kakao_tcp(kpid);
        let loco_eps: Vec<String> = eps
            .iter()
            .filter(|e| e.remote_port == 995)
            .map(|e| {
                let live = net_diag.active_local_ips.contains(&e.local_addr);
                format!(
                    "{}:{}->{}:995({})",
                    sync_guard::format_ipv4(e.local_addr),
                    e.local_port,
                    sync_guard::format_ipv4(e.remote_addr),
                    if live { "OK" } else { "DEAD_IP!" }
                )
            })
            .collect();
        if loco_eps.is_empty() {
            format!("none (443_estab={})", eps.len())
        } else {
            loco_eps.join(", ")
        }
    } else {
        "not_running".to_string()
    };
    lines.push(format!(
        "Sync Guard : enabled={} | route_if={} ({}) | loco={} | dual_nic={}",
        cfg.sync_guard_enabled,
        net_diag.best_if_index,
        if net_diag.best_if_desc.is_empty() { "NONE" } else { &net_diag.best_if_desc },
        loco_desc,
        if net_diag.dual_nic_conflict {
            format!("WARN ({})", net_diag.dual_nic_summary)
        } else {
            "OK (single primary)".to_string()
        }
    ));
    lines.push(format!("Running    : KakaoTalkUI count={}", running.len()));

    let report = lines.join("\n") + "\n";
    let _ = fs::write(base_dir.join("kakaolight_doctor.txt"), &report);
    print!("{}", report);
    let _ = std::io::stdout().flush();
}

fn print_help() {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
    println!("KakaoLight v{} - External Zero-Modification Optimizer & UX Launcher for Qt6 KakaoTalk", VERSION_STR);
    println!();
    println!("Usage: KakaoLight.exe [OPTIONS]");
    println!("  (no args)        Launch KakaoTalk with KakaoLight, or attach/focus if already running");
    println!("  --install        Hook startup (Run\\Talk), kakaotalk:// URLs, and Start Menu/Desktop shortcuts");
    println!("  --uninstall      Restore 100% stock KakaoTalk registry entries & shortcuts");
    println!("  --repair         Silently re-apply launch hooks (useful after KakaoTalk updates)");
    println!("  --restart        Gracefully close KakaoTalk (WM_CLOSE) and relaunch with current config.json");
    println!("  --attach         Attach watcher/tray/UX features to an already running KakaoTalkUI.exe");
    println!("  --with-webview   Relaunch temporarily with WebView2 enabled (when block_webview2=true)");
    println!("  --doctor         Print non-destructive health & configuration report (kakaolight_doctor.txt)");
    println!("  --version, -V    Print version");
    println!("  --help, -h       Print this help message");
    let _ = std::io::stdout().flush();
}

// ============================================================================
// Entry Point
// ============================================================================
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let self_exe = env::current_exe().unwrap_or_else(|_| PathBuf::from("KakaoLight.exe"));
    let base_dir = self_exe.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let cfg = load_config(&base_dir);
    let (kakao_root, kakao_exe) = kakao_paths(&cfg.kakao_exe_path);

    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut with_webview = false;
    let mut force_restart = false;
    let mut install_only = false;
    let mut repair_only = false;
    let mut uninstall = false;
    let mut attach_only = false;
    let mut doctor_only = false;
    let mut show_help = false;
    let mut show_version = false;
    let mut unsafe_qsg = false;
    let mut forward_args: Vec<String> = Vec::new();

    for a in &raw_args {
        match a.as_str() {
            "--with-webview" => { with_webview = true; force_restart = true; }
            "--restart" => { force_restart = true; }
            "--install" => { install_only = true; }
            "--repair" => { repair_only = true; }
            "--uninstall" => { uninstall = true; }
            "--attach" => { attach_only = true; }
            "--doctor" => { doctor_only = true; }
            "--help" | "-h" | "/?" => { show_help = true; }
            "--version" | "-V" => { show_version = true; }
            "--unsafe-qsg" => { unsafe_qsg = true; }
            _ => {
                if is_safe_forward_arg(a) {
                    forward_args.push(a.clone());
                } else {
                    log_line(&base_dir, &format!("Blocked unsafe/unknown CLI arg: {}", a));
                }
            }
        }
    }

    if show_help {
        print_help();
        return;
    }

    if show_version {
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
        println!("KakaoLight v{}", VERSION_STR);
        let _ = std::io::stdout().flush();
        return;
    }

    if doctor_only {
        run_doctor(&self_exe, &base_dir, &kakao_exe, &cfg);
        return;
    }

    if uninstall {
        uninstall_hooks(&base_dir, &kakao_root, &kakao_exe);
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
        println!("KakaoLight: restored stock KakaoTalk launch hooks -> {}", kakao_exe.display());
        let _ = std::io::stdout().flush();
        return;
    }

    if install_only {
        if !kakao_exe.exists() {
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
            println!("KakaoLight: KakaoTalkUI.exe not found at {}", kakao_exe.display());
            println!("Set \"kakao_exe_path\" in config.json if installed in a custom folder.");
            let _ = std::io::stdout().flush();
            return;
        }
        let changed = repair_hooks(&self_exe, &base_dir, &kakao_root, &kakao_exe);
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS); }
        println!(
            "KakaoLight v{}: launch hooks {} (Run\\Talk, URL protocols, Start Menu/Desktop shortcuts).",
            VERSION_STR,
            if changed { "installed" } else { "already up to date" }
        );
        println!("Tip: Set \"auto_repair_hooks\": true in config.json to auto-maintain hooks across KakaoTalk updates.");
        println!("Run \"KakaoLight.exe --uninstall\" at any time to restore 100% stock KakaoTalk.");
        let _ = std::io::stdout().flush();
        return;
    }

    if repair_only {
        repair_hooks(&self_exe, &base_dir, &kakao_root, &kakao_exe);
        return;
    }

    if cfg.auto_repair_hooks {
        repair_hooks(&self_exe, &base_dir, &kakao_root, &kakao_exe);
    }

    if !kakao_exe.exists() {
        log_line(&base_dir, &format!("KakaoTalkUI.exe not found at {}", kakao_exe.display()));
        return;
    }

    let existing = list_processes_by_name("kakaotalkui.exe");
    if attach_only {
        if !existing.is_empty() {
            log_line(&base_dir, &format!("Attached KakaoLight v{} watcher to running KakaoTalkUI (pid={})", VERSION_STR, existing[0].0));
            watch_kakao(existing[0].0, &cfg, &self_exe, &base_dir, &kakao_root, &kakao_exe, false, with_webview, unsafe_qsg);
        }
        return;
    }

    if force_restart && !existing.is_empty() {
        stop_existing_kakao_gracefully(&base_dir);
    } else if !existing.is_empty() {
        let existing_pid = existing[0].0;
        let is_bystartup = forward_args.iter().any(|x| x.eq_ignore_ascii_case("-bystartup"));
        let has_protocol_arg = forward_args.iter().any(|x| x.contains("://"));

        if is_bystartup {
            watch_kakao(existing_pid, &cfg, &self_exe, &base_dir, &kakao_root, &kakao_exe, false, with_webview, unsafe_qsg);
            return;
        }

        if !has_protocol_arg {
            // If our running KakaoLight watcher has a tray host, ask it to wake & restore main+chats with focus
            let tray_cls = to_wide("KakaoLightTrayHost");
            let tray_host = unsafe { FindWindowW(tray_cls.as_ptr(), ptr::null()) };
            if !tray_host.is_null() {
                unsafe {
                    AllowSetForegroundWindow(ASFW_ANY);
                    PostMessageW(tray_host, WM_APP_SHOW_FORCE, 0, 0);
                }
                log_line(&base_dir, "Fast-woke running KakaoTalkUI via KakaoLightTrayHost (<2ms)");
                return;
            }

            set_eco_qos(existing_pid, false);
            for wv in find_descendant_wv2_pids(existing_pid) {
                set_eco_qos(wv, false);
            }
            let scan = scan_kakao_windows(existing_pid);
            if let Some(hwnd) = scan.main_hwnd() {
                wake_main_window_qt_native(ptr::null_mut(), scan.qt_tray_hwnd, hwnd, existing_pid, true, ptr::null_mut(), true);
                std::thread::sleep(Duration::from_millis(60));
                if unsafe { IsWindowVisible(hwnd) } != 0 {
                    log_line(&base_dir, "Fast-woke running KakaoTalkUI (<2ms, skipped 2nd launch) and attaching watcher if none active");
                    watch_kakao(existing_pid, &cfg, &self_exe, &base_dir, &kakao_root, &kakao_exe, false, with_webview, unsafe_qsg);
                    return;
                }
            }
        }
        let _ = Command::new(&kakao_exe).current_dir(&kakao_root).args(&forward_args).spawn();
        return;
    } else if !force_restart {
        // KakaoTalkUI is not currently running — check if a KakaoLight watcher is alive in Game-Pause standby!
        let is_bystartup = forward_args.iter().any(|x| x.eq_ignore_ascii_case("-bystartup"));
        let has_protocol_arg = forward_args.iter().any(|x| x.contains("://"));
        let tray_cls = to_wide("KakaoLightTrayHost");
        let tray_host = unsafe { FindWindowW(tray_cls.as_ptr(), ptr::null()) };
        if !tray_host.is_null() {
            if is_bystartup {
                return;
            }
            if !has_protocol_arg {
                unsafe {
                    AllowSetForegroundWindow(ASFW_ANY);
                    PostMessageW(tray_host, WM_APP_SHOW_FORCE, 0, 0);
                }
                log_line(&base_dir, "Requested resume of game-paused KakaoTalkUI via KakaoLightTrayHost");
                return;
            }
            // Protocol link while game-paused: launch KakaoTalkUI with the protocol arg; running watcher auto-attaches!
            let _ = spawn_kakao_process(&cfg, &base_dir, &kakao_root, &kakao_exe, &forward_args, false, with_webview, unsafe_qsg);
            return;
        }
    }

    if cfg.clean_webview2_bloat {
        clean_webview2_bloat_dirs(&base_dir);
    }

    let has_protocol_arg = forward_args.iter().any(|x| x.contains("://"));
    let hide_on_start = cfg.start_hidden && !has_protocol_arg;

    match spawn_kakao_process(&cfg, &base_dir, &kakao_root, &kakao_exe, &forward_args, hide_on_start, with_webview, unsafe_qsg) {
        Ok(child) => {
            let pid = child.id();
            log_line(
                &base_dir,
                &format!(
                    "Launched KakaoTalkUI via KakaoLight v{} (pid={}, font={}, disable_df={}, wv2_blocked={}, cover={}, game_guard={})",
                    VERSION_STR,
                    pid,
                    cfg.font_engine,
                    cfg.disable_qml_distancefield,
                    cfg.block_webview2 && !with_webview,
                    cfg.cover_bottom_banner,
                    cfg.fullscreen_game_pause
                ),
            );
            if let Some(sha) = sha256_file_hex(&kakao_exe) {
                save_state_journal(&base_dir, &kakao_exe, &sha);
            }
            watch_kakao(pid, &cfg, &self_exe, &base_dir, &kakao_root, &kakao_exe, hide_on_start, with_webview, unsafe_qsg);
        }
        Err(e) => {
            log_line(&base_dir, &format!("Failed to launch KakaoTalkUI: {}", e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_release_foreground_on_hide() {
        // Non-Kakao foreground (e.g. tray click activated Shell_TrayWnd or another app) -> never steal
        assert!(!should_release_foreground_on_hide(false, true, false));
        assert!(!should_release_foreground_on_hide(false, true, true));
        assert!(!should_release_foreground_on_hide(false, false, true));

        // Hotkey hide with toggle_chats=true: both 1:1 chat foreground & main foreground release focus
        assert!(should_release_foreground_on_hide(true, true, false));
        assert!(should_release_foreground_on_hide(true, true, true));

        // Hotkey hide with toggle_chats=false: release if main is foreground, keep if chat stays open
        assert!(should_release_foreground_on_hide(true, false, true));
        assert!(!should_release_foreground_on_hide(true, false, false));
    }

    #[test]
    fn test_shell_desktop_or_taskbar_class_filter() {
        assert!(is_shell_desktop_or_taskbar_class("Progman"));
        assert!(is_shell_desktop_or_taskbar_class("WorkerW"));
        assert!(is_shell_desktop_or_taskbar_class("Shell_TrayWnd"));
        assert!(is_shell_desktop_or_taskbar_class("Shell_SecondaryTrayWnd"));
        assert!(!is_shell_desktop_or_taskbar_class("Chrome_WidgetWin_1"));
        assert!(!is_shell_desktop_or_taskbar_class("CabinetWClass"));
        assert!(!is_shell_desktop_or_taskbar_class("Qt6103QWindowIcon"));
    }

    #[test]
    fn test_collect_next_foreground_candidates_excludes_self_and_returns_shell_fallback() {
        let self_pid = unsafe { GetCurrentProcessId() };
        let cands = collect_next_foreground_candidates(0);
        assert!(!cands.is_empty(), "Expected at least GetShellWindow() fallback candidate");
        for &h in &cands {
            assert_ne!(hwnd_pid(h), self_pid);
        }
    }

    #[test]
    fn test_is_tray_rect_visible() {
        let vis_rc = RECT { left: 3388, top: 2165, right: 3444, bottom: 2235 };
        let empty_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        assert!(is_tray_rect_visible(0, &vis_rc));       // S_OK + non-empty rect -> visible
        assert!(!is_tray_rect_visible(1, &empty_rc));    // S_FALSE + empty rect -> NIS_HIDDEN
        assert!(!is_tray_rect_visible(1, &vis_rc));      // S_FALSE -> hidden
        assert!(!is_tray_rect_visible(0, &empty_rc));    // S_OK + empty rect -> not visible
        assert!(!is_tray_rect_visible(-2147467259, &vis_rc)); // E_FAIL -> not registered
    }

    #[test]
    fn test_compute_crop_region_rect() {
        // Real KakaoTalk 26.11 geometry at 168 DPI (175%): 773x1276 win, nc=(12,2,12,12), client_bottom_in_win=1264, banner=175+3=178
        // Strictly clipped to client bounds so Aero Basic light non-client borders never appear on top/left/right!
        let (rc, cd) = compute_crop_region_rect(773, 1276, 12, 2, 12, 1264, 178, 2, false, 168).unwrap();
        assert_eq!(rc.left, 12);
        assert_eq!(rc.top, 2);
        assert_eq!(rc.right, 761);
        assert_eq!(rc.bottom, 1086);
        assert!(cd >= 16);

        // Maximized: crop strictly to client area with square corners (corner_d = 0)
        let (zrc, zcd) = compute_crop_region_rect(2584, 1424, 12, 12, 12, 1412, 178, 2, true, 168).unwrap();
        assert_eq!(zrc.left, 12);
        assert_eq!(zrc.top, 12);
        assert_eq!(zrc.right, 2572);
        assert_eq!(zrc.bottom, 1234);
        assert_eq!(zcd, 0);

        // Standard 96 DPI (100%): 440x730 win, nc=(7,1,7,7), client_bottom_in_win=723, banner=100+2=102
        let (rc96, cd96) = compute_crop_region_rect(440, 730, 7, 1, 7, 723, 102, 2, false, 96).unwrap();
        assert_eq!(rc96.left, 7);
        assert_eq!(rc96.top, 1);
        assert_eq!(rc96.right, 433);
        assert_eq!(rc96.bottom, 621);
        assert!(cd96 >= 10);
    }

    #[test]
    fn test_hit_test_grip_point() {
        // Real 168 DPI geometry: main=(2880,756,3653,2032), rgn=(12,2,761,1086)
        let main_rc = RECT { left: 2880, top: 756, right: 3653, bottom: 2032 };
        let rgn = RECT { left: 12, top: 2, right: 761, bottom: 1086 };
        let scale = 1.75;
        let (pop, inner, btn_guard) = compute_popup_grip_geometry(main_rc, rgn, scale);
        let pw = pop.right - pop.left;
        let ph = pop.bottom - pop.top;

        // Popup covers entire outer WS_THICKFRAME border on left/right/top + below cropped bottom
        assert!(pop.left <= main_rc.left);
        assert!(pop.right >= main_rc.right);
        assert!(pop.top <= main_rc.top);
        assert!(pop.bottom > main_rc.top + rgn.bottom);

        // Outer margins & inner strips hit the expected straight edges and corners
        assert_eq!(hit_test_grip_point_in(pw / 2, ph - 3, pw, ph, inner, scale), HTBOTTOM);
        assert_eq!(hit_test_grip_point_in(4, ph - 3, pw, ph, inner, scale), HTBOTTOMLEFT);
        assert_eq!(hit_test_grip_point_in(pw - 4, ph - 3, pw, ph, inner, scale), HTBOTTOMRIGHT);
        assert_eq!(hit_test_grip_point_in(4, ph / 2, pw, ph, inner, scale), HTLEFT);
        assert_eq!(hit_test_grip_point_in(inner.left - 1, ph / 2, pw, ph, inner, scale), HTLEFT);
        assert_eq!(hit_test_grip_point_in(pw - 4, ph / 2, pw, ph, inner, scale), HTRIGHT);
        assert_eq!(hit_test_grip_point_in(inner.right, ph / 2, pw, ph, inner, scale), HTRIGHT);
        assert_eq!(hit_test_grip_point_in(pw / 2, 2, pw, ph, inner, scale), HTTOP);
        assert_eq!(hit_test_grip_point_in(4, 2, pw, ph, inner, scale), HTTOPLEFT);
        assert_eq!(hit_test_grip_point_in(pw - 4, 2, pw, ph, inner, scale), HTTOPRIGHT);

        // Interior returns HTCLIENT; nearest-edge fallback snaps boundary pixel to edge
        assert_eq!(hit_test_grip_point_in(pw / 2, ph / 2, pw, ph, inner, scale), HTCLIENT);
        assert_eq!(hit_test_grip_nearest_edge_in(inner.left, ph / 2, pw, ph, inner, scale), HTLEFT);
        assert_eq!(hit_test_grip_nearest_edge_in(inner.right - 1, ph / 2, pw, ph, inner, scale), HTRIGHT);

        // Top-right button guard carves out (-, [], X) inside visible client while leaving outer top/right margins active
        let vis_t_loc = (main_rc.top + rgn.top) - pop.top;
        let vis_r_loc = (main_rc.left + rgn.right) - pop.left;
        assert_eq!(btn_guard.top, vis_t_loc);
        assert_eq!(btn_guard.right, vis_r_loc);
        assert!(btn_guard.top > 0, "outer top margin above X button stays active");
        assert!(btn_guard.right < pw, "outer right margin beside X button stays active");
    }

    #[test]
    fn test_compute_ghost_resize_rects() {
        // Real 168 DPI geometry: win=(2880,756,3653,2032), vis=(2892,758,3641,1842)
        // nc=(12,2,12), extra_bottom=2032-1842=190 (ncB 12 + ad 178)
        let start_vis = RECT { left: 2892, top: 758, right: 3641, bottom: 1842 };
        let (vis0, win0) = compute_ghost_resize_rects(start_vis, HTBOTTOMRIGHT, 0, 0, 630, 840, 12, 2, 12, 190);
        assert_eq!(vis0, start_vis);
        assert_eq!(win0, RECT { left: 2880, top: 756, right: 3653, bottom: 2032 });

        // Drag bottom-right by (+40, +60): top-left fixed, bottom-right expands, extra_bottom NOT double-counted
        let (vis1, win1) = compute_ghost_resize_rects(start_vis, HTBOTTOMRIGHT, 40, 60, 630, 840, 12, 2, 12, 190);
        assert_eq!(vis1, RECT { left: 2892, top: 758, right: 3681, bottom: 1902 });
        assert_eq!(win1, RECT { left: 2880, top: 756, right: 3693, bottom: 2092 });

        // Drag top-left far inward past min size: bottom-right stays fixed and clamps to min_vis_w x min_vis_h
        let (vis2, win2) = compute_ghost_resize_rects(start_vis, HTTOPLEFT, 500, 500, 630, 840, 12, 2, 12, 190);
        assert_eq!(vis2.right, 3641);
        assert_eq!(vis2.bottom, 1842);
        assert_eq!(vis2.right - vis2.left, 630);
        assert_eq!(vis2.bottom - vis2.top, 840);
        assert_eq!(win2.right, 3653);
        assert_eq!(win2.bottom, 2032);
    }

    #[test]
    fn test_is_stashed_chat_wake_match_rejects_qt_overlays() {
        let chat_style = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU;
        let overlay_style = WS_POPUP;
        let clickthrough_tool_ex = WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE;

        // Genuine tracked stashed Qt6 chat window waking from minimized -> match
        assert!(is_stashed_chat_wake_match(
            true,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            false,
        ));

        // Still minimized -> must NOT uncloak
        assert!(!is_stashed_chat_wake_match(
            true,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            true,
        ));

        // Untracked Qt6 drag-drop overlay / tooltip / toast carrying WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT -> MUST REJECT!
        assert!(!is_stashed_chat_wake_match(
            false,
            "Qt6103QWindowToolSaveBits",
            overlay_style,
            clickthrough_tool_ex,
            false,
        ));
        assert!(!is_stashed_chat_wake_match(
            false,
            "Qt6103QWindowIcon",
            chat_style,
            clickthrough_tool_ex,
            false,
        ));

        // Even on hypothetical HWND handle-slot reuse after close: frameless / non-QWindowIcon -> MUST REJECT!
        assert!(!is_stashed_chat_wake_match(
            true,
            "Qt6103QWindowToolTipSaveBits",
            overlay_style,
            clickthrough_tool_ex,
            false,
        ));
        assert!(!is_stashed_chat_wake_match(
            true,
            "Qt6103QWindowIcon",
            overlay_style,
            clickthrough_tool_ex,
            false,
        ));

        // Missing STASHED_CHAT_EX_MASK -> reject
        assert!(!is_stashed_chat_wake_match(
            true,
            "Qt6103QWindowIcon",
            chat_style,
            WS_EX_TOOLWINDOW,
            false,
        ));
    }

    #[test]
    fn test_should_wake_stashed_chat_event_handles_iconic_foreground_safely() {
        let chat_style = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU;
        // Normal iconic LOCATIONCHANGE while stashed -> must NOT wake
        assert!(!should_wake_stashed_chat_event(
            EVENT_OBJECT_LOCATIONCHANGE,
            true,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            true,
            false,
        ));
        // Explicit FOREGROUND activation on iconic stashed chat outside self transition -> wake!
        assert!(should_wake_stashed_chat_event(
            EVENT_SYSTEM_FOREGROUND,
            true,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            true,
            false,
        ));
        // During self-hide/self-restore transition -> must NOT double-trigger
        assert!(!should_wake_stashed_chat_event(
            EVENT_SYSTEM_FOREGROUND,
            true,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            true,
            true,
        ));
        // Untracked window -> MUST reject even on FOREGROUND
        assert!(!should_wake_stashed_chat_event(
            EVENT_SYSTEM_FOREGROUND,
            false,
            "Qt6103QWindowIcon",
            chat_style,
            STASHED_CHAT_EX_MASK,
            true,
            false,
        ));
    }

    #[test]
    fn test_taskbar_shortcut_target_matchers() {
        assert!(is_kakao_shortcut_target(r"C:\Program Files (x86)\Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
        assert!(is_kakao_shortcut_target(r"C:\Users\u\AppData\Local\Programs\Kakao\KakaoTalk\KakaoTalk.exe"));
        assert!(!is_kakao_shortcut_target(r"C:\Users\u\AppData\Local\KakaoLight\KakaoLight.exe"));
        assert!(!is_kakao_shortcut_target(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(is_kakaolight_shortcut_target(r"C:\Users\u\AppData\Local\KakaoLight\KakaoLight.exe"));
        assert!(!is_kakaolight_shortcut_target(r"C:\Program Files (x86)\Kakao\KakaoTalk\bin\KakaoTalkUI.exe"));
    }

    #[test]
    fn test_fast_pid_watcher_smoke_and_sync_guard_default() {
        assert!(Config::default().sync_guard_enabled);
        let mut w = FastPidWatcher::new();
        let p1 = w.poll_kakao_pids().to_vec();
        let p2 = w.poll_kakao_pids().to_vec();
        assert_eq!(p1, p2);
        assert!(w.initialized);
        assert!(!w.known_pids.is_empty());
    }
}
