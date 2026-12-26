// ============================================================================
// External HEIC/HEIF -> JPG Auto-Conversion on Drag-and-Drop (Zero DLL Injection)
//
// Architecture (100% external Win32 + COM OLE + Windows WIC, zero external crates):
//   1. Dedicated Per-Monitor-DPI-Aware STA thread (OleInitialize).
//   2. Listens to EVENT_SYSTEM_CAPTURESTART / EVENT_SYSTEM_CAPTUREEND globally.
//      ONLY activates when an EXTERNAL process captures `CLIPBRDWNDCLASS`
//      (the standard ole32!DoDragDrop capture window — 0% idle CPU, 0% interference
//      with normal clicks, scrolling, text selection, window moves, or internal
//      KakaoTalk drags!).
//   3. When the external OLE drag cursor enters an OLE-drop-enabled KakaoTalk
//      QWindowIcon window (`OleDropTargetInterface` prop present), temporarily places
//      an invisible/layered `RegisterDragDrop` catcher window directly above that
//      target window (respecting Z-order occlusion and main-window crop region).
//   4. On IDropTarget::DragEnter:
//      - No CF_HDROP -> hides immediately, returns DROPEFFECT_NONE, marks drag bypassed.
//      - CF_HDROP with 0 HEIC/HEIF/HIF files -> marks drag bypassed, hides immediately,
//        returns DROPEFFECT_COPY (zero forbidden-cursor flicker); native KakaoTalk
//        receives the very next mouse move seamlessly (and even a 0px-move edge drop
//        replays the original files cleanly).
//      - CF_HDROP with >=1 HEIC/HEIF/HIF files -> keeps the catcher 100% invisible
//        (LWA_ALPHA=1, indistinguishable from stock KakaoTalk — zero custom chrome
//        or visual clutter) and IMMEDIATELY starts parallel background WIC
//        pre-conversion (cached by path+size+mtime with original filename stem) so
//        files are usually ALREADY converted (0ms wait!) by the time the user drops.
//   5. On IDropTarget::Drop:
//      - Hides overlay and returns S_OK to Explorer immediately so Explorer's
//        post-drop COM Release RPCs complete on our free catcher STA thread and
//        Explorer releases CLIPBRDWNDCLASS capture cleanly (<5ms).
//      - Spawns a non-blocking detached worker STA thread (never blocking the catcher
//        STA message pump!) that waits for conversion & Explorer capture release,
//        then delivers converted .jpg paths (preserving original order + mixed
//        non-HEIC files) via official cross-process one-shot `ole32!DoDragDrop`
//        (with full CF_HDROP + Preferred DropEffect + IEnumFORMATETC) directly to
//        KakaoTalk at the exact drop coordinates. Zero clipboard touch, zero focus
//        steal, works on both open chat windows and main-window chatroom list rows!
// ============================================================================

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsStr};
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type HANDLE = *mut c_void;
type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HGLOBAL = *mut c_void;
type HWINEVENTHOOK = *mut c_void;
type DWORD = u32;
type UINT = u32;
type BOOL = i32;
type LONG = i32;
type HRESULT = i32;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_FAIL: HRESULT = -2147467259;         // 0x80004005
const E_NOINTERFACE: HRESULT = -2147467262;  // 0x80004002
const E_NOTIMPL: HRESULT = -2147467263;     // 0x80004001
const E_INVALIDARG: HRESULT = -2147024809;  // 0x80070057
const DV_E_FORMATETC: HRESULT = -2147221404; // 0x80040064
const OLE_E_ADVISENOTSUPPORTED: HRESULT = -2147221501; // 0x80040003
const DRAGDROP_S_DROP: HRESULT = 0x00040100;
const DRAGDROP_S_CANCEL: HRESULT = 0x00040101;
const DRAGDROP_S_USEDEFAULTCURSORS: HRESULT = 0x00040102;

const DROPEFFECT_NONE: DWORD = 0;
const DROPEFFECT_COPY: DWORD = 1;

const CF_HDROP: u16 = 15;
const TYMED_HGLOBAL: DWORD = 1;
const DVASPECT_CONTENT: DWORD = 1;
const DATADIR_GET: DWORD = 1;

const GMEM_MOVEABLE: UINT = 0x0002;
const GMEM_ZEROINIT: UINT = 0x0040;

const CLSCTX_INPROC_SERVER: DWORD = 1;
const COINIT_APARTMENTTHREADED: DWORD = 2;
const GENERIC_READ: DWORD = 0x8000_0000;
const GENERIC_WRITE: DWORD = 0x4000_0000;
const WIC_DECODE_METADATA_CACHE_ON_DEMAND: DWORD = 0;
const WIC_BITMAP_ENCODER_NO_CACHE: DWORD = 2;

const WIC_BITMAP_TRANSFORM_ROTATE0: DWORD = 0;
const WIC_BITMAP_TRANSFORM_ROTATE90: DWORD = 1;
const WIC_BITMAP_TRANSFORM_ROTATE180: DWORD = 2;
const WIC_BITMAP_TRANSFORM_ROTATE270: DWORD = 3;
const WIC_BITMAP_TRANSFORM_FLIP_HORIZONTAL: DWORD = 8;
const WIC_BITMAP_TRANSFORM_FLIP_VERTICAL: DWORD = 16;

const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
const WS_POPUP: DWORD = 0x8000_0000;
const WS_EX_TOPMOST: DWORD = 0x0000_0008;
const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
const WS_EX_LAYERED: DWORD = 0x0008_0000;
const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;
const GWL_EXSTYLE: i32 = -20;

const HWND_TOP: HWND = 0 as HWND;
const HWND_TOPMOST: HWND = (-1isize) as HWND;
const HWND_NOTOPMOST: HWND = (-2isize) as HWND;
const HWND_MESSAGE: HWND = (-3isize) as HWND;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const SWP_NOSIZE: UINT = 0x0001;
const SWP_NOMOVE: UINT = 0x0002;
const SWP_NOACTIVATE: UINT = 0x0010;
const SWP_SHOWWINDOW: UINT = 0x0040;
const LWA_ALPHA: DWORD = 0x0000_0002;

const GW_HWNDPREV: UINT = 3;
const GW_OWNER: UINT = 4;
const GA_ROOT: UINT = 2;
const SIMPLEREGION: i32 = 2;
const COMPLEXREGION: i32 = 3;

const EVENT_SYSTEM_CAPTURESTART: DWORD = 0x0008;
const EVENT_SYSTEM_CAPTUREEND: DWORD = 0x0009;
const WINEVENT_OUTOFCONTEXT: DWORD = 0x0000;

const WM_TIMER: UINT = 0x0113;
const WM_KEYDOWN: UINT = 0x0100;
const WM_MOUSEMOVE: UINT = 0x0200;
const WM_LBUTTONUP: UINT = 0x0202;
const WM_MOUSEACTIVATE: UINT = 0x0021;
const MA_NOACTIVATE: LRESULT = 3;
const MK_LBUTTON: WPARAM = 0x0001;
const VK_LBUTTON: i32 = 0x01;
const VK_RBUTTON: i32 = 0x02;
const VK_ESCAPE: WPARAM = 0x1B;

const WM_APP_HEIC_QUIT: UINT = 0x8021;
const TIMER_ID_DRAG_WATCH: usize = 0x4801;

const JPEG_QUALITY: f32 = 0.93;
const TEMP_SUBDIR_NAME: &str = "KakaoLight_heic";
const TEMP_EXPIRE_SECS: u64 = 2 * 3600;
const MAX_PARALLEL_WIC_WORKERS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct GUID {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_IUNKNOWN: GUID = GUID { d1: 0x00000000, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IENUMFORMATETC: GUID = GUID { d1: 0x00000103, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IDATAOBJECT: GUID = GUID { d1: 0x0000010E, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IDROPSOURCE: GUID = GUID { d1: 0x00000121, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
const IID_IDROPTARGET: GUID = GUID { d1: 0x00000122, d2: 0x0000, d3: 0x0000, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };

const CLSID_WIC_IMAGING_FACTORY: GUID = GUID { d1: 0xCACAF262, d2: 0x9370, d3: 0x4615, d4: [0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A] };
const IID_IWIC_IMAGING_FACTORY: GUID = GUID { d1: 0xEC5EC8A9, d2: 0xC395, d3: 0x4314, d4: [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70] };
const CLSID_WIC_HEIF_DECODER: GUID = GUID { d1: 0xE9A4A80A, d2: 0x44FE, d3: 0x4DE4, d4: [0x89, 0x71, 0x71, 0x50, 0xB1, 0x0A, 0x51, 0x99] };
const GUID_CONTAINER_FORMAT_JPEG: GUID = GUID { d1: 0x19E4A5AA, d2: 0x5662, d3: 0x4FC5, d4: [0xA0, 0xC0, 0x17, 0x58, 0x02, 0x8E, 0x10, 0x57] };
const GUID_WIC_PIXEL_FORMAT_24BPP_BGR: GUID = GUID { d1: 0x6FDDC324, d2: 0x4E03, d3: 0x4BFE, d4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0C] };

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: LONG,
    y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINTL {
    x: LONG,
    y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct RECT {
    left: LONG,
    top: LONG,
    right: LONG,
    bottom: LONG,
}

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
struct WNDCLASSEXW {
    cb_size: UINT,
    style: UINT,
    lpfn_wnd_proc: extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HANDLE,
    h_cursor: HANDLE,
    hbr_background: HANDLE,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: HANDLE,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FORMATETC {
    cf_format: u16,
    ptd: *mut c_void,
    dw_aspect: DWORD,
    lindex: LONG,
    tymed: DWORD,
}

#[repr(C)]
struct STGMEDIUM {
    tymed: DWORD,
    hglobal: HGLOBAL,
    punk_for_release: *mut c_void,
}

#[repr(C)]
struct DROPFILES {
    p_files: DWORD,
    pt: POINT,
    f_nc: BOOL,
    f_wide: BOOL,
}

#[repr(C)]
struct PROPVARIANT {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    data: [u8; 16],
}

#[repr(C)]
struct PROPBAG2 {
    dw_type: DWORD,
    vt: u16,
    cf_type: u16,
    dw_hint: DWORD,
    pstr_name: *mut u16,
    clsid: GUID,
}

#[repr(C)]
struct VARIANT {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    data: [u8; 16],
}

#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(pv: *mut c_void) -> HRESULT;
    fn OleUninitialize();
    fn CoInitializeEx(pv: *mut c_void, coinit: DWORD) -> HRESULT;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const GUID,
        outer: *mut c_void,
        ctx: DWORD,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
    fn RegisterDragDrop(hwnd: HWND, p_drop_target: *mut c_void) -> HRESULT;
    fn RevokeDragDrop(hwnd: HWND) -> HRESULT;
    fn DoDragDrop(
        p_data: *mut c_void,
        p_src: *mut c_void,
        dw_ok: DWORD,
        pdw_eff: *mut DWORD,
    ) -> HRESULT;
    fn ReleaseStgMedium(p_medium: *mut STGMEDIUM);
    fn PropVariantClear(pvar: *mut PROPVARIANT) -> HRESULT;
}

#[link(name = "user32")]
extern "system" {
    fn SetThreadDpiAwarenessContext(value: isize) -> isize;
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
    fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    fn TranslateMessage(msg: *const MSG) -> BOOL;
    fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    fn PostMessageW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> BOOL;
    fn PostQuitMessage(exit_code: i32);
    fn SetTimer(hwnd: HWND, id: usize, elapse: UINT, func: *const c_void) -> usize;
    fn KillTimer(hwnd: HWND, id: usize) -> BOOL;
    fn SetWinEventHook(
        ev_min: DWORD,
        ev_max: DWORD,
        hmod: HANDLE,
        cb: extern "system" fn(HWINEVENTHOOK, DWORD, HWND, LONG, LONG, DWORD, DWORD),
        pid: DWORD,
        tid: DWORD,
        flags: DWORD,
    ) -> HWINEVENTHOOK;
    fn UnhookWinEvent(hook: HWINEVENTHOOK) -> BOOL;
    fn IsWindow(hwnd: HWND) -> BOOL;
    fn IsWindowVisible(hwnd: HWND) -> BOOL;
    fn IsWindowEnabled(hwnd: HWND) -> BOOL;
    fn IsIconic(hwnd: HWND) -> BOOL;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut DWORD) -> DWORD;
    fn GetClassNameW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
    fn GetWindowLongW(hwnd: HWND, index: i32) -> LONG;
    fn GetWindowRect(hwnd: HWND, rc: *mut RECT) -> BOOL;
    fn GetWindowRgnBox(hwnd: HWND, rc: *mut RECT) -> i32;
    fn GetWindow(hwnd: HWND, cmd: UINT) -> HWND;
    fn GetAncestor(hwnd: HWND, flags: UINT) -> HWND;
    fn GetPropW(hwnd: HWND, name: *const u16) -> HANDLE;
    fn WindowFromPoint(pt: POINT) -> HWND;
    fn GetCursorPos(pt: *mut POINT) -> BOOL;
    fn SetCursorPos(x: i32, y: i32) -> BOOL;
    fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> BOOL;
    fn GetForegroundWindow() -> HWND;
    fn AttachThreadInput(id_attach: DWORD, id_attach_to: DWORD, f_attach: BOOL) -> BOOL;
    fn GetAsyncKeyState(vkey: i32) -> i16;
    fn GetGUIThreadInfo(tid: DWORD, gti: *mut GUITHREADINFO) -> BOOL;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
    fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: UINT) -> BOOL;
    fn SetLayeredWindowAttributes(hwnd: HWND, cr_key: DWORD, b_alpha: u8, dw_flags: DWORD) -> BOOL;
    fn RegisterClipboardFormatW(name: *const u16) -> UINT;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    fn GetCurrentProcessId() -> DWORD;
    fn GetCurrentThreadId() -> DWORD;
    fn CreateEventW(sec: *const c_void, manual: BOOL, init: BOOL, name: *const u16) -> HANDLE;
    fn SetEvent(h: HANDLE) -> BOOL;
    fn WaitForSingleObject(h: HANDLE, ms: DWORD) -> DWORD;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn GlobalAlloc(flags: UINT, bytes: usize) -> HGLOBAL;
    fn GlobalLock(h: HGLOBAL) -> *mut c_void;
    fn GlobalUnlock(h: HGLOBAL) -> BOOL;
    fn GlobalFree(h: HGLOBAL) -> HGLOBAL;
}

#[link(name = "shell32")]
extern "system" {
    fn DragQueryFileW(hdrop: HGLOBAL, ifile: UINT, buf: *mut u16, cch: UINT) -> UINT;
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn hwnd_pid(hwnd: HWND) -> DWORD {
    if hwnd.is_null() {
        return 0;
    }
    let mut pid: DWORD = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

fn hwnd_class_name(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), 128) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

unsafe fn com_release(p: *mut c_void) {
    if !p.is_null() {
        let vtbl = *(p as *const *const *const c_void);
        let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        release(p);
    }
}

// ============================================================================
// HEIC / HEIF Classification & WIC Converter (Pure COM, zero external binaries)
// ============================================================================

#[inline]
pub fn is_heic_path(p: &Path) -> bool {
    let ext = match p.extension().and_then(|e| e.to_str()) {
        Some(e) => e,
        None => return false,
    };
    ext.eq_ignore_ascii_case("heic")
        || ext.eq_ignore_ascii_case("heif")
        || ext.eq_ignore_ascii_case("hif")
}

#[inline]
fn wic_orientation_to_transform(orientation: u16) -> DWORD {
    match orientation {
        2 => WIC_BITMAP_TRANSFORM_FLIP_HORIZONTAL,
        3 => WIC_BITMAP_TRANSFORM_ROTATE180,
        4 => WIC_BITMAP_TRANSFORM_FLIP_VERTICAL,
        5 => WIC_BITMAP_TRANSFORM_ROTATE270 | WIC_BITMAP_TRANSFORM_FLIP_HORIZONTAL,
        6 => WIC_BITMAP_TRANSFORM_ROTATE90,
        7 => WIC_BITMAP_TRANSFORM_ROTATE90 | WIC_BITMAP_TRANSFORM_FLIP_HORIZONTAL,
        8 => WIC_BITMAP_TRANSFORM_ROTATE270,
        _ => WIC_BITMAP_TRANSFORM_ROTATE0,
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn cache_root_dir() -> PathBuf {
    std::env::temp_dir().join(TEMP_SUBDIR_NAME)
}

fn deterministic_jpg_cache_path(src: &Path, size: u64, mtime_ns: u128) -> PathBuf {
    let mut key_buf = Vec::with_capacity(256);
    key_buf.extend_from_slice(src.to_string_lossy().as_bytes());
    key_buf.push(b'|');
    key_buf.extend_from_slice(&size.to_le_bytes());
    key_buf.extend_from_slice(&mtime_ns.to_le_bytes());
    let hash = fnv1a64(&key_buf);
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("photo");
    let clean_stem: String = stem
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    cache_root_dir()
        .join(format!("{:016x}", hash))
        .join(format!("{}.jpg", clean_stem))
}

fn cleanup_expired_cache_dirs() {
    let root = cache_root_dir();
    let entries = match fs::read_dir(&root) {
        Ok(e) => e,
        Err(_) => return,
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                if let Ok(age) = now.duration_since(modified) {
                    if age.as_secs() >= TEMP_EXPIRE_SECS {
                        if meta.is_dir() {
                            let _ = fs::remove_dir_all(&path);
                        } else {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
            }
        }
    }
}

/// Fast (<1ms) COM probe verifying Windows HEIF Image Extension WIC decoder is available.
pub fn probe_heif_decoder_available() -> bool {
    unsafe {
        let init_hr = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let did_init = init_hr == S_OK || init_hr == S_FALSE;
        let mut ok = false;
        let mut factory: *mut c_void = ptr::null_mut();
        if CoCreateInstance(
            &CLSID_WIC_IMAGING_FACTORY,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWIC_IMAGING_FACTORY,
            &mut factory,
        ) == S_OK
            && !factory.is_null()
        {
            let f_vtbl = *(factory as *const *const *const c_void);
            // IWICImagingFactory::CreateComponentInfo (vtable idx 6)
            let create_ci: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*f_vtbl.add(6));
            let mut info: *mut c_void = ptr::null_mut();
            if create_ci(factory, &CLSID_WIC_HEIF_DECODER, &mut info) == S_OK && !info.is_null() {
                ok = true;
                com_release(info);
            }
            com_release(factory);
        }
        if did_init {
            CoUninitialize();
        }
        ok
    }
}

/// Convert a single HEIC/HEIF/HIF image to high-quality JPEG via Windows WIC (`Microsoft HEIF Decoder`).
/// Queries only `"System.Photo.Orientation"` so files already auto-rotated by HEIF `irot`
/// (which Microsoft HEIF Decoder normalizes to `1`) are NEVER double-rotated.
fn convert_heic_to_jpg_wic(src: &Path, dst: &Path, quality: f32) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {}", e))?;
    }
    let tmp = dst.with_extension("jpg.tmp");
    let _ = fs::remove_file(&tmp);

    let result = unsafe {
        let mut factory: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_WIC_IMAGING_FACTORY,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWIC_IMAGING_FACTORY,
            &mut factory,
        );
        if hr != S_OK || factory.is_null() {
            return Err(format!("WIC factory failed: 0x{:08X}", hr as u32));
        }

        let res = (|| -> Result<(), String> {
            let f_vtbl = *(factory as *const *const *const c_void);

            // IWICImagingFactory::CreateDecoderFromFilename (idx 3)
            let create_dec: extern "system" fn(*mut c_void, *const u16, *const GUID, DWORD, DWORD, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*f_vtbl.add(3));
            let src_w = to_wide(&src.to_string_lossy());
            let mut decoder: *mut c_void = ptr::null_mut();
            let hr = create_dec(
                factory,
                src_w.as_ptr(),
                ptr::null(),
                GENERIC_READ,
                WIC_DECODE_METADATA_CACHE_ON_DEMAND,
                &mut decoder,
            );
            if hr != S_OK || decoder.is_null() {
                return Err(format!("CreateDecoderFromFilename failed: 0x{:08X}", hr as u32));
            }

            // IWICBitmapDecoder::GetFrame(0) (idx 13)
            let d_vtbl = *(decoder as *const *const *const c_void);
            let get_frame: extern "system" fn(*mut c_void, UINT, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*d_vtbl.add(13));
            let mut frame: *mut c_void = ptr::null_mut();
            let hr = get_frame(decoder, 0, &mut frame);
            com_release(decoder);
            if hr != S_OK || frame.is_null() {
                return Err(format!("GetFrame(0) failed: 0x{:08X}", hr as u32));
            }

            // Read ONLY System.Photo.Orientation (Microsoft HEIF Decoder already applies HEIF irot
            // and normalizes System.Photo.Orientation=1, avoiding double rotation on portrait iPhone HEICs!)
            let fr_vtbl = *(frame as *const *const *const c_void);
            let get_meta: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*fr_vtbl.add(8));
            let mut orientation: u16 = 1;
            let mut reader: *mut c_void = ptr::null_mut();
            if get_meta(frame, &mut reader) == S_OK && !reader.is_null() {
                let r_vtbl = *(reader as *const *const *const c_void);
                // IWICMetadataQueryReader::GetMetadataByName (idx 5)
                let get_by_name: extern "system" fn(*mut c_void, *const u16, *mut PROPVARIANT) -> HRESULT =
                    std::mem::transmute(*r_vtbl.add(5));
                let qw = to_wide("System.Photo.Orientation");
                let mut pv: PROPVARIANT = std::mem::zeroed();
                if get_by_name(reader, qw.as_ptr(), &mut pv) == S_OK {
                    let val = match pv.vt {
                        18 => u16::from_le_bytes([pv.data[0], pv.data[1]]),
                        19 => u32::from_le_bytes([pv.data[0], pv.data[1], pv.data[2], pv.data[3]]) as u16,
                        2 => i16::from_le_bytes([pv.data[0], pv.data[1]]) as u16,
                        3 => i32::from_le_bytes([pv.data[0], pv.data[1], pv.data[2], pv.data[3]]) as u16,
                        _ => 1,
                    };
                    PropVariantClear(&mut pv);
                    if (1..=8).contains(&val) {
                        orientation = val;
                    }
                }
                com_release(reader);
            }

            let transform = wic_orientation_to_transform(orientation);
            let mut source: *mut c_void = frame;
            let mut rotator: *mut c_void = ptr::null_mut();
            if transform != WIC_BITMAP_TRANSFORM_ROTATE0 {
                // IWICImagingFactory::CreateBitmapFlipRotator (idx 13)
                let create_rot: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                    std::mem::transmute(*f_vtbl.add(13));
                if create_rot(factory, &mut rotator) == S_OK && !rotator.is_null() {
                    let rot_vtbl = *(rotator as *const *const *const c_void);
                    // IWICBitmapFlipRotator::Initialize (idx 8)
                    let rot_init: extern "system" fn(*mut c_void, *mut c_void, DWORD) -> HRESULT =
                        std::mem::transmute(*rot_vtbl.add(8));
                    if rot_init(rotator, frame, transform) == S_OK {
                        source = rotator;
                    }
                }
            }

            // IWICImagingFactory::CreateFormatConverter (idx 10) -> 24bppBGR (handles 10-bit/HDR/RGBA safely)
            let create_conv: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*f_vtbl.add(10));
            let mut conv: *mut c_void = ptr::null_mut();
            let hr = create_conv(factory, &mut conv);
            if hr != S_OK || conv.is_null() {
                com_release(rotator);
                com_release(frame);
                return Err(format!("CreateFormatConverter failed: 0x{:08X}", hr as u32));
            }
            let c_vtbl = *(conv as *const *const *const c_void);
            // IWICFormatConverter::Initialize (idx 8)
            let conv_init: extern "system" fn(*mut c_void, *mut c_void, *const GUID, DWORD, *mut c_void, f64, DWORD) -> HRESULT =
                std::mem::transmute(*c_vtbl.add(8));
            let hr = conv_init(conv, source, &GUID_WIC_PIXEL_FORMAT_24BPP_BGR, 0, ptr::null_mut(), 0.0, 0);
            if hr != S_OK {
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("FormatConverter::Initialize failed: 0x{:08X}", hr as u32));
            }

            // IWICBitmapSource::GetSize (idx 3)
            let get_size: extern "system" fn(*mut c_void, *mut UINT, *mut UINT) -> HRESULT =
                std::mem::transmute(*c_vtbl.add(3));
            let (mut w, mut h) = (0u32, 0u32);
            let _ = get_size(conv, &mut w, &mut h);
            if w == 0 || h == 0 {
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err("Decoded HEIC has zero dimensions".to_string());
            }

            // IWICImagingFactory::CreateStream (idx 14) + IWICStream::InitializeFromFilename (idx 15)
            let create_stream: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*f_vtbl.add(14));
            let mut stream: *mut c_void = ptr::null_mut();
            let hr = create_stream(factory, &mut stream);
            if hr != S_OK || stream.is_null() {
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("CreateStream failed: 0x{:08X}", hr as u32));
            }
            let s_vtbl = *(stream as *const *const *const c_void);
            let init_file: extern "system" fn(*mut c_void, *const u16, DWORD) -> HRESULT =
                std::mem::transmute(*s_vtbl.add(15));
            let tmp_w = to_wide(&tmp.to_string_lossy());
            let hr = init_file(stream, tmp_w.as_ptr(), GENERIC_WRITE);
            if hr != S_OK {
                com_release(stream);
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("Stream::InitializeFromFilename failed: 0x{:08X}", hr as u32));
            }

            // IWICImagingFactory::CreateEncoder (idx 8)
            let create_enc: extern "system" fn(*mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*f_vtbl.add(8));
            let mut enc: *mut c_void = ptr::null_mut();
            let hr = create_enc(factory, &GUID_CONTAINER_FORMAT_JPEG, ptr::null(), &mut enc);
            if hr != S_OK || enc.is_null() {
                com_release(stream);
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("CreateEncoder failed: 0x{:08X}", hr as u32));
            }
            let e_vtbl = *(enc as *const *const *const c_void);
            let enc_init: extern "system" fn(*mut c_void, *mut c_void, DWORD) -> HRESULT =
                std::mem::transmute(*e_vtbl.add(3));
            let hr = enc_init(enc, stream, WIC_BITMAP_ENCODER_NO_CACHE);
            if hr != S_OK {
                com_release(enc);
                com_release(stream);
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("Encoder::Initialize failed: 0x{:08X}", hr as u32));
            }

            // IWICBitmapEncoder::CreateNewFrame (idx 10)
            let create_new_frame: extern "system" fn(*mut c_void, *mut *mut c_void, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(*e_vtbl.add(10));
            let mut enc_frame: *mut c_void = ptr::null_mut();
            let mut props: *mut c_void = ptr::null_mut();
            let hr = create_new_frame(enc, &mut enc_frame, &mut props);
            if hr != S_OK || enc_frame.is_null() {
                com_release(props);
                com_release(enc_frame);
                com_release(enc);
                com_release(stream);
                com_release(conv);
                com_release(rotator);
                com_release(frame);
                return Err(format!("CreateNewFrame failed: 0x{:08X}", hr as u32));
            }

            // IPropertyBag2::Write (idx 4) -> ImageQuality = 0.93
            if !props.is_null() {
                let mut name_w = to_wide("ImageQuality");
                let mut pb: PROPBAG2 = std::mem::zeroed();
                pb.pstr_name = name_w.as_mut_ptr();
                let mut var: VARIANT = std::mem::zeroed();
                var.vt = 4; // VT_R4 (f32)
                var.data[0..4].copy_from_slice(&quality.to_le_bytes());
                let p_vtbl = *(props as *const *const *const c_void);
                let pb_write: extern "system" fn(*mut c_void, u32, *mut PROPBAG2, *mut VARIANT) -> HRESULT =
                    std::mem::transmute(*p_vtbl.add(4));
                let _ = pb_write(props, 1, &mut pb, &mut var);
            }

            let ef_vtbl = *(enc_frame as *const *const *const c_void);
            let ef_init: extern "system" fn(*mut c_void, *mut c_void) -> HRESULT = std::mem::transmute(*ef_vtbl.add(3));
            let ef_set_size: extern "system" fn(*mut c_void, UINT, UINT) -> HRESULT = std::mem::transmute(*ef_vtbl.add(4));
            let ef_set_pf: extern "system" fn(*mut c_void, *mut GUID) -> HRESULT = std::mem::transmute(*ef_vtbl.add(6));
            let ef_write_src: extern "system" fn(*mut c_void, *mut c_void, *const c_void) -> HRESULT = std::mem::transmute(*ef_vtbl.add(11));
            let ef_commit: extern "system" fn(*mut c_void) -> HRESULT = std::mem::transmute(*ef_vtbl.add(12));
            let enc_commit: extern "system" fn(*mut c_void) -> HRESULT = std::mem::transmute(*e_vtbl.add(11));

            let mut pf = GUID_WIC_PIXEL_FORMAT_24BPP_BGR;
            let mut step_hr = ef_init(enc_frame, props);
            if step_hr == S_OK { step_hr = ef_set_size(enc_frame, w, h); }
            if step_hr == S_OK { step_hr = ef_set_pf(enc_frame, &mut pf); }
            if step_hr == S_OK { step_hr = ef_write_src(enc_frame, conv, ptr::null()); }
            if step_hr == S_OK { step_hr = ef_commit(enc_frame); }
            if step_hr == S_OK { step_hr = enc_commit(enc); }

            com_release(props);
            com_release(enc_frame);
            com_release(enc);
            com_release(stream);
            com_release(conv);
            com_release(rotator);
            com_release(frame);

            if step_hr != S_OK {
                return Err(format!("Encode/Commit failed: 0x{:08X}", step_hr as u32));
            }
            Ok(())
        })();

        com_release(factory);
        res
    };

    match result {
        Ok(()) => {
            if let Err(e) = fs::rename(&tmp, dst) {
                let _ = fs::remove_file(&tmp);
                // If another worker already populated dst concurrently, treat as cache hit!
                if dst.is_file() {
                    return Ok(());
                }
                return Err(format!("rename tmp->jpg failed: {}", e));
            }
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn convert_or_cached_heic(src: &Path) -> PathBuf {
    if !is_heic_path(src) || !src.is_file() {
        return src.to_path_buf();
    }
    let (size, mtime_ns) = match fs::metadata(src) {
        Ok(m) => {
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            (m.len(), ns)
        }
        Err(_) => return src.to_path_buf(),
    };
    let dst = deterministic_jpg_cache_path(src, size, mtime_ns);
    if dst.is_file() && fs::metadata(&dst).map(|m| m.len() > 16).unwrap_or(false) {
        return dst;
    }
    match convert_heic_to_jpg_wic(src, &dst, JPEG_QUALITY) {
        Ok(()) => dst,
        Err(_) => src.to_path_buf(),
    }
}

struct ConversionJob {
    original_paths: Vec<PathBuf>,
    heic_count: usize,
    started_at: Instant,
    state: Mutex<Option<(Vec<PathBuf>, usize)>>,
    cv: Condvar,
}

impl ConversionJob {
    fn spawn(paths: Vec<PathBuf>) -> Arc<Self> {
        let heic_count = paths.iter().filter(|p| is_heic_path(p) && p.is_file()).count();
        let job = Arc::new(Self {
            original_paths: paths.clone(),
            heic_count,
            started_at: Instant::now(),
            state: Mutex::new(None),
            cv: Condvar::new(),
        });
        if heic_count == 0 {
            if let Ok(mut g) = job.state.lock() {
                *g = Some((paths, 0));
                job.cv.notify_all();
            }
            return job;
        }
        let job_bg = Arc::clone(&job);
        thread::spawn(move || {
            let n = paths.len();
            let results: Arc<Mutex<Vec<Option<PathBuf>>>> = Arc::new(Mutex::new(vec![None; n]));
            let next_idx = Arc::new(AtomicUsize::new(0));
            let converted_ok = Arc::new(AtomicUsize::new(0));
            let worker_count = heic_count.min(MAX_PARALLEL_WIC_WORKERS).max(1);
            let paths_arc = Arc::new(paths);

            let mut handles = Vec::with_capacity(worker_count);
            for _ in 0..worker_count {
                let p_arc = Arc::clone(&paths_arc);
                let r_arc = Arc::clone(&results);
                let idx_arc = Arc::clone(&next_idx);
                let ok_arc = Arc::clone(&converted_ok);
                handles.push(thread::spawn(move || {
                    unsafe {
                        let init_hr = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
                        let did_init = init_hr == S_OK || init_hr == S_FALSE;
                        loop {
                            let i = idx_arc.fetch_add(1, Ordering::AcqRel);
                            if i >= p_arc.len() {
                                break;
                            }
                            let src = &p_arc[i];
                            let was_heic = is_heic_path(src) && src.is_file();
                            let out = convert_or_cached_heic(src);
                            if was_heic && out != *src {
                                ok_arc.fetch_add(1, Ordering::Relaxed);
                            }
                            if let Ok(mut g) = r_arc.lock() {
                                g[i] = Some(out);
                            }
                        }
                        if did_init {
                            CoUninitialize();
                        }
                    }
                }));
            }
            for h in handles {
                let _ = h.join();
            }
            let final_paths: Vec<PathBuf> = results
                .lock()
                .map(|g| {
                    g.iter()
                        .enumerate()
                        .map(|(i, opt)| opt.clone().unwrap_or_else(|| paths_arc[i].clone()))
                        .collect()
                })
                .unwrap_or_else(|_| (*paths_arc).clone());
            let ok_cnt = converted_ok.load(Ordering::Relaxed);
            if let Ok(mut g) = job_bg.state.lock() {
                *g = Some((final_paths, ok_cnt));
                job_bg.cv.notify_all();
            }
        });
        job
    }

    fn wait_timeout(&self, timeout: Duration) -> (Vec<PathBuf>, usize) {
        let deadline = Instant::now() + timeout;
        if let Ok(mut g) = self.state.lock() {
            while g.is_none() {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return (self.original_paths.clone(), 0);
                }
                match self.cv.wait_timeout(g, rem) {
                    Ok((guard, _)) => g = guard,
                    Err(_) => return (self.original_paths.clone(), 0),
                }
            }
            if let Some(ref res) = *g {
                return res.clone();
            }
        }
        (self.original_paths.clone(), 0)
    }
}

// ============================================================================
// Pure Rust Heap-Refcounted COM: IEnumFORMATETC, IDataObject, IDropSource
// ============================================================================

static CF_PREFERRED_DROP_EFFECT: AtomicU32 = AtomicU32::new(0);

fn preferred_drop_effect_cf() -> u16 {
    let cached = CF_PREFERRED_DROP_EFFECT.load(Ordering::Relaxed);
    if cached != 0 {
        return cached as u16;
    }
    let w = to_wide("Preferred DropEffect");
    let cf = unsafe { RegisterClipboardFormatW(w.as_ptr()) };
    CF_PREFERRED_DROP_EFFECT.store(cf, Ordering::Relaxed);
    cf as u16
}

fn build_hdrop_hglobal(paths: &[PathBuf]) -> HGLOBAL {
    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        wide_chars.extend(p.as_os_str().encode_wide());
        wide_chars.push(0);
    }
    wide_chars.push(0); // double-NUL terminator
    let hdr_sz = std::mem::size_of::<DROPFILES>();
    let total = hdr_sz + wide_chars.len() * 2;
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total);
        if h.is_null() {
            return ptr::null_mut();
        }
        let ptr_mem = GlobalLock(h) as *mut u8;
        if ptr_mem.is_null() {
            GlobalFree(h);
            return ptr::null_mut();
        }
        let df = ptr_mem as *mut DROPFILES;
        (*df).p_files = hdr_sz as DWORD;
        (*df).pt = POINT { x: 0, y: 0 };
        (*df).f_nc = 0;
        (*df).f_wide = 1;
        ptr::copy_nonoverlapping(
            wide_chars.as_ptr() as *const u8,
            ptr_mem.add(hdr_sz),
            wide_chars.len() * 2,
        );
        GlobalUnlock(h);
        h
    }
}

fn build_dword_hglobal(val: DWORD) -> HGLOBAL {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, std::mem::size_of::<DWORD>());
        if h.is_null() {
            return ptr::null_mut();
        }
        let p = GlobalLock(h) as *mut DWORD;
        if p.is_null() {
            GlobalFree(h);
            return ptr::null_mut();
        }
        *p = val;
        GlobalUnlock(h);
        h
    }
}

fn extract_hdrop_paths(p_data: *mut c_void) -> Option<Vec<PathBuf>> {
    if p_data.is_null() {
        return None;
    }
    unsafe {
        let vtbl = *(p_data as *const *const DataObjectVtbl);
        let fe = FORMATETC {
            cf_format: CF_HDROP,
            ptd: ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        };
        if ((*vtbl).query_get_data)(p_data, &fe) != S_OK {
            return None;
        }
        let mut stg = STGMEDIUM {
            tymed: 0,
            hglobal: ptr::null_mut(),
            punk_for_release: ptr::null_mut(),
        };
        if ((*vtbl).get_data)(p_data, &fe, &mut stg) != S_OK {
            return None;
        }
        let mut out = Vec::new();
        if stg.tymed == TYMED_HGLOBAL && !stg.hglobal.is_null() {
            let count = DragQueryFileW(stg.hglobal, 0xFFFF_FFFF, ptr::null_mut(), 0);
            for i in 0..count {
                let len = DragQueryFileW(stg.hglobal, i, ptr::null_mut(), 0);
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    let got = DragQueryFileW(stg.hglobal, i, buf.as_mut_ptr(), len + 1) as usize;
                    if got > 0 {
                        out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got])));
                    }
                }
            }
        }
        ReleaseStgMedium(&mut stg);
        if out.is_empty() { None } else { Some(out) }
    }
}

#[repr(C)]
struct EnumFormatEtcVtbl {
    qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    addref: extern "system" fn(*mut c_void) -> u32,
    release: extern "system" fn(*mut c_void) -> u32,
    next: extern "system" fn(*mut c_void, u32, *mut FORMATETC, *mut u32) -> HRESULT,
    skip: extern "system" fn(*mut c_void, u32) -> HRESULT,
    reset: extern "system" fn(*mut c_void) -> HRESULT,
    clone: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct EnumFormatEtcObj {
    vtbl: *const EnumFormatEtcVtbl,
    refs: AtomicU32,
    index: AtomicUsize,
    formats: [FORMATETC; 2],
    count: usize,
}

impl EnumFormatEtcObj {
    fn new_raw(index: usize) -> *mut c_void {
        let cf_pref = preferred_drop_effect_cf();
        let formats = [
            FORMATETC {
                cf_format: CF_HDROP,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            },
            FORMATETC {
                cf_format: cf_pref,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            },
        ];
        let count = if cf_pref != 0 { 2 } else { 1 };
        Box::into_raw(Box::new(Self {
            vtbl: &ENUM_FE_VTBL,
            refs: AtomicU32::new(1),
            index: AtomicUsize::new(index),
            formats,
            count,
        })) as *mut c_void
    }
}

extern "system" fn efe_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IENUMFORMATETC {
            *ppv = this;
            efe_addref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}
extern "system" fn efe_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *mut EnumFormatEtcObj)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
extern "system" fn efe_release(this: *mut c_void) -> u32 {
    unsafe {
        let prev = (*(this as *mut EnumFormatEtcObj)).refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(this as *mut EnumFormatEtcObj));
            0
        } else {
            prev - 1
        }
    }
}
extern "system" fn efe_next(this: *mut c_void, celt: u32, rgelt: *mut FORMATETC, fetched: *mut u32) -> HRESULT {
    if rgelt.is_null() && celt > 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let obj = &*(this as *const EnumFormatEtcObj);
        let mut got = 0u32;
        while got < celt {
            let i = obj.index.load(Ordering::Acquire);
            if i >= obj.count {
                break;
            }
            *rgelt.add(got as usize) = obj.formats[i];
            obj.index.store(i + 1, Ordering::Release);
            got += 1;
        }
        if !fetched.is_null() {
            *fetched = got;
        }
        if got == celt { S_OK } else { S_FALSE }
    }
}
extern "system" fn efe_skip(this: *mut c_void, celt: u32) -> HRESULT {
    unsafe {
        let obj = &*(this as *const EnumFormatEtcObj);
        let cur = obj.index.load(Ordering::Acquire);
        let next = cur.saturating_add(celt as usize);
        if next <= obj.count {
            obj.index.store(next, Ordering::Release);
            S_OK
        } else {
            obj.index.store(obj.count, Ordering::Release);
            S_FALSE
        }
    }
}
extern "system" fn efe_reset(this: *mut c_void) -> HRESULT {
    unsafe {
        (*(this as *const EnumFormatEtcObj)).index.store(0, Ordering::Release);
    }
    S_OK
}
extern "system" fn efe_clone(this: *mut c_void, ppenum: *mut *mut c_void) -> HRESULT {
    if ppenum.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let cur = (*(this as *const EnumFormatEtcObj)).index.load(Ordering::Acquire);
        *ppenum = EnumFormatEtcObj::new_raw(cur);
    }
    S_OK
}

static ENUM_FE_VTBL: EnumFormatEtcVtbl = EnumFormatEtcVtbl {
    qi: efe_qi,
    addref: efe_addref,
    release: efe_release,
    next: efe_next,
    skip: efe_skip,
    reset: efe_reset,
    clone: efe_clone,
};

#[repr(C)]
struct DataObjectVtbl {
    qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    addref: extern "system" fn(*mut c_void) -> u32,
    release: extern "system" fn(*mut c_void) -> u32,
    get_data: extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    query_get_data: extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    get_canon: extern "system" fn(*mut c_void, *const FORMATETC, *mut FORMATETC) -> HRESULT,
    set_data: extern "system" fn(*mut c_void, *const FORMATETC, *const STGMEDIUM, BOOL) -> HRESULT,
    enum_fe: extern "system" fn(*mut c_void, DWORD, *mut *mut c_void) -> HRESULT,
    dadvise: extern "system" fn(*mut c_void, *const FORMATETC, DWORD, *mut c_void, *mut DWORD) -> HRESULT,
    dunadvise: extern "system" fn(*mut c_void, DWORD) -> HRESULT,
    enum_dadvise: extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct FileDataObject {
    vtbl: *const DataObjectVtbl,
    refs: AtomicU32,
    paths: Vec<PathBuf>,
}

impl FileDataObject {
    fn new_raw(paths: Vec<PathBuf>) -> *mut c_void {
        Box::into_raw(Box::new(Self {
            vtbl: &FILE_DO_VTBL,
            refs: AtomicU32::new(1),
            paths,
        })) as *mut c_void
    }
}

fn is_supported_formatetc(fe: &FORMATETC) -> Option<u16> {
    if (fe.tymed & TYMED_HGLOBAL) == 0 || fe.dw_aspect != DVASPECT_CONTENT || (fe.lindex != -1 && fe.lindex != 0) {
        return None;
    }
    if fe.cf_format == CF_HDROP {
        return Some(CF_HDROP);
    }
    let cf_pref = preferred_drop_effect_cf();
    if cf_pref != 0 && fe.cf_format == cf_pref {
        return Some(cf_pref);
    }
    None
}

extern "system" fn fdo_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IDATAOBJECT {
            *ppv = this;
            fdo_addref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}
extern "system" fn fdo_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *mut FileDataObject)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
extern "system" fn fdo_release(this: *mut c_void) -> u32 {
    unsafe {
        let prev = (*(this as *mut FileDataObject)).refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(this as *mut FileDataObject));
            0
        } else {
            prev - 1
        }
    }
}
extern "system" fn fdo_get_data(this: *mut c_void, fe: *const FORMATETC, stg: *mut STGMEDIUM) -> HRESULT {
    if fe.is_null() || stg.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let obj = &*(this as *const FileDataObject);
        match is_supported_formatetc(&*fe) {
            Some(CF_HDROP) => {
                let h = build_hdrop_hglobal(&obj.paths);
                if h.is_null() {
                    return DV_E_FORMATETC;
                }
                (*stg).tymed = TYMED_HGLOBAL;
                (*stg).hglobal = h;
                (*stg).punk_for_release = ptr::null_mut();
                S_OK
            }
            Some(_) => {
                let h = build_dword_hglobal(DROPEFFECT_COPY);
                if h.is_null() {
                    return DV_E_FORMATETC;
                }
                (*stg).tymed = TYMED_HGLOBAL;
                (*stg).hglobal = h;
                (*stg).punk_for_release = ptr::null_mut();
                S_OK
            }
            None => DV_E_FORMATETC,
        }
    }
}
extern "system" fn fdo_qgd(_this: *mut c_void, fe: *const FORMATETC) -> HRESULT {
    if fe.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if is_supported_formatetc(&*fe).is_some() { S_OK } else { DV_E_FORMATETC }
    }
}
extern "system" fn fdo_enum_fe(_this: *mut c_void, dir: DWORD, ppenum: *mut *mut c_void) -> HRESULT {
    if ppenum.is_null() {
        return E_INVALIDARG;
    }
    if dir == DATADIR_GET {
        unsafe { *ppenum = EnumFormatEtcObj::new_raw(0); }
        S_OK
    } else {
        unsafe { *ppenum = ptr::null_mut(); }
        E_NOTIMPL
    }
}
extern "system" fn fdo_get_data_here(_: *mut c_void, _: *const FORMATETC, _: *mut STGMEDIUM) -> HRESULT { E_NOTIMPL }
extern "system" fn fdo_get_canon(_: *mut c_void, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
    if !out.is_null() {
        unsafe { (*out).ptd = ptr::null_mut(); }
    }
    0x00040140 // DATA_S_SAMEFORMATETC
}
extern "system" fn fdo_set_data(_: *mut c_void, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> HRESULT { E_NOTIMPL }
extern "system" fn fdo_dadvise(_: *mut c_void, _: *const FORMATETC, _: DWORD, _: *mut c_void, _: *mut DWORD) -> HRESULT { OLE_E_ADVISENOTSUPPORTED }
extern "system" fn fdo_dunadvise(_: *mut c_void, _: DWORD) -> HRESULT { OLE_E_ADVISENOTSUPPORTED }
extern "system" fn fdo_enum_dadvise(_: *mut c_void, p: *mut *mut c_void) -> HRESULT {
    if !p.is_null() { unsafe { *p = ptr::null_mut(); } }
    OLE_E_ADVISENOTSUPPORTED
}

static FILE_DO_VTBL: DataObjectVtbl = DataObjectVtbl {
    qi: fdo_qi,
    addref: fdo_addref,
    release: fdo_release,
    get_data: fdo_get_data,
    get_data_here: fdo_get_data_here,
    query_get_data: fdo_qgd,
    get_canon: fdo_get_canon,
    set_data: fdo_set_data,
    enum_fe: fdo_enum_fe,
    dadvise: fdo_dadvise,
    dunadvise: fdo_dunadvise,
    enum_dadvise: fdo_enum_dadvise,
};

#[repr(C)]
struct DropSourceVtbl {
    qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    addref: extern "system" fn(*mut c_void) -> u32,
    release: extern "system" fn(*mut c_void) -> u32,
    query_continue: extern "system" fn(*mut c_void, BOOL, DWORD) -> HRESULT,
    give_feedback: extern "system" fn(*mut c_void, DWORD) -> HRESULT,
}

#[repr(C)]
struct OneShotDropSource {
    vtbl: *const DropSourceVtbl,
    refs: AtomicU32,
    saw_enter: AtomicBool,
}

impl OneShotDropSource {
    fn new_raw() -> *mut c_void {
        Box::into_raw(Box::new(Self {
            vtbl: &ONE_SHOT_DS_VTBL,
            refs: AtomicU32::new(1),
            saw_enter: AtomicBool::new(false),
        })) as *mut c_void
    }
}

extern "system" fn ds_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IDROPSOURCE {
            *ppv = this;
            ds_addref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}
extern "system" fn ds_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *mut OneShotDropSource)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
extern "system" fn ds_release(this: *mut c_void) -> u32 {
    unsafe {
        let prev = (*(this as *mut OneShotDropSource)).refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(this as *mut OneShotDropSource));
            0
        } else {
            prev - 1
        }
    }
}
extern "system" fn ds_qcd(this: *mut c_void, esc: BOOL, grf_key_state: DWORD) -> HRESULT {
    if esc != 0 {
        return DRAGDROP_S_CANCEL;
    }
    let obj = unsafe { &*(this as *const OneShotDropSource) };
    if (grf_key_state & (MK_LBUTTON as DWORD)) != 0 {
        obj.saw_enter.store(true, Ordering::Release);
        S_OK
    } else if obj.saw_enter.load(Ordering::Acquire) {
        DRAGDROP_S_DROP
    } else {
        // First call before our WM_MOUSEMOVE(MK_LBUTTON) arrives -> keep alive one tick
        obj.saw_enter.store(true, Ordering::Release);
        S_OK
    }
}
extern "system" fn ds_gf(_this: *mut c_void, _eff: DWORD) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

static ONE_SHOT_DS_VTBL: DropSourceVtbl = DropSourceVtbl {
    qi: ds_qi,
    addref: ds_addref,
    release: ds_release,
    query_continue: ds_qcd,
    give_feedback: ds_gf,
};

/// Execute an official cross-process one-shot OLE `DoDragDrop` delivering `paths`
/// to whichever OLE drop target sits at the current cursor position (typically the
/// target KakaoTalk window). Must run on a dedicated STA thread (NOT the catcher STA
/// thread, which must stay free to pump Explorer's post-drop COM Release RPCs).
/// Never touches clipboard or steals focus.
fn replay_ole_drop_at_cursor(paths: Vec<PathBuf>, target_hwnd: HWND) -> (HRESULT, DWORD) {
    let data_obj = FileDataObject::new_raw(paths);
    let tid = unsafe { GetCurrentThreadId() };
    let target_tid = if !target_hwnd.is_null() {
        unsafe { GetWindowThreadProcessId(target_hwnd, ptr::null_mut()) }
    } else {
        0
    };

    let mut last_hr: HRESULT = E_FAIL;
    let mut last_eff: DWORD = DROPEFFECT_NONE;

    for attempt in 0..6u32 {
        // ole32!DoDragDrop calls SetCapture() internally on CLIPBRDWNDCLASS, which fails with
        // E_FAIL (0x80004005) if the calling background process does not share input state with
        // the foreground thread OR if the previous drag's CLIPBRDWNDCLASS hasn't released capture.
        let fg_tid = unsafe {
            let fg = GetForegroundWindow();
            if !fg.is_null() {
                GetWindowThreadProcessId(fg, ptr::null_mut())
            } else {
                0
            }
        };
        let attach_tid = if attempt < 4 && fg_tid != 0 {
            fg_tid
        } else if target_tid != 0 {
            target_tid
        } else {
            fg_tid
        };

        // If the foreground thread still holds mouse capture (e.g., Explorer finishing ReleaseCapture),
        // wait briefly before attempting DoDragDrop.
        if attach_tid != 0 {
            let still_cap = unsafe {
                let mut gti: GUITHREADINFO = std::mem::zeroed();
                gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
                GetGUIThreadInfo(attach_tid, &mut gti) != 0 && !gti.hwnd_capture.is_null()
            };
            if still_cap {
                thread::sleep(Duration::from_millis(20));
                continue;
            }
        }

        let mut attached_tid: DWORD = 0;
        if attach_tid != 0 && attach_tid != tid {
            if unsafe { AttachThreadInput(tid, attach_tid, 1) != 0 } {
                attached_tid = attach_tid;
            } else if target_tid != 0 && target_tid != tid && target_tid != attach_tid {
                if unsafe { AttachThreadInput(tid, target_tid, 1) != 0 } {
                    attached_tid = target_tid;
                }
            }
        }

        let drop_src = OneShotDropSource::new_raw();
        let done = Arc::new(AtomicBool::new(false));
        let done_bg = Arc::clone(&done);

        thread::spawn(move || {
            let mut cap: HWND = ptr::null_mut();
            for _ in 0..40 {
                if done_bg.load(Ordering::Acquire) {
                    return;
                }
                thread::sleep(Duration::from_millis(4));
                unsafe {
                    let mut gti: GUITHREADINFO = std::mem::zeroed();
                    gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
                    if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwnd_capture.is_null() {
                        cap = gti.hwnd_capture;
                        let mut pt = POINT::default();
                        GetCursorPos(&mut pt);
                        let mut cpt = pt;
                        ScreenToClient(cap, &mut cpt);
                        let lp = ((cpt.x as u16 as usize) | ((cpt.y as u16 as usize) << 16)) as LPARAM;
                        PostMessageW(cap, WM_MOUSEMOVE, MK_LBUTTON, lp);
                        thread::sleep(Duration::from_millis(40));
                        if !done_bg.load(Ordering::Acquire) {
                            PostMessageW(cap, WM_LBUTTONUP, 0, lp);
                        }
                        break;
                    }
                }
            }
            // Safety watchdog: ensure modal DoDragDrop can NEVER hang
            if !cap.is_null() {
                let start = Instant::now();
                while !done_bg.load(Ordering::Acquire) && start.elapsed() < Duration::from_millis(450) {
                    thread::sleep(Duration::from_millis(15));
                }
                if !done_bg.load(Ordering::Acquire) {
                    unsafe {
                        PostMessageW(cap, WM_KEYDOWN, VK_ESCAPE, 0);
                    }
                }
            }
        });

        let mut eff: DWORD = DROPEFFECT_NONE;
        let hr = unsafe { DoDragDrop(data_obj, drop_src, DROPEFFECT_COPY, &mut eff) };
        done.store(true, Ordering::Release);
        if attached_tid != 0 {
            unsafe { AttachThreadInput(tid, attached_tid, 0); }
        }
        unsafe { com_release(drop_src); }

        last_hr = hr;
        last_eff = eff;
        if hr != E_FAIL {
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }

    unsafe { com_release(data_obj); }
    (last_hr, last_eff)
}

// ============================================================================
// STA Drop Interceptor Controller & IDropTarget (100% Invisible Native UX)
// ============================================================================

struct HeicDropShared {
    kakao_pid: DWORD,
    self_pid: DWORD,
    base_dir: PathBuf,
    ctrl_hwnd: AtomicUsize,
    ready_event: AtomicUsize,
    active_drag_cap: AtomicUsize,
    is_replaying: AtomicBool,
    replay_lock: Mutex<()>,
}

struct ReplayGuard<'a>(&'a AtomicBool);
impl<'a> ReplayGuard<'a> {
    fn enter(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Release);
        Self(flag)
    }
}
impl Drop for ReplayGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct HeicUiState {
    ctrl_hwnd: HWND,
    overlay_hwnd: HWND,
    overlay_visible: bool,
    overlay_topmost: bool,
    overlay_target: HWND,
    last_target: HWND,
    overlay_rect: RECT,
    active_drag_cap: HWND,
    bypassed_drag_cap: HWND,
    buttons_up_since: Option<Instant>,
    watch_timer_armed: bool,
    active_job: Option<Arc<ConversionJob>>,
    active_job_paths: Vec<PathBuf>,
}

impl Default for HeicUiState {
    fn default() -> Self {
        Self {
            ctrl_hwnd: ptr::null_mut(),
            overlay_hwnd: ptr::null_mut(),
            overlay_visible: false,
            overlay_topmost: false,
            overlay_target: ptr::null_mut(),
            last_target: ptr::null_mut(),
            overlay_rect: RECT::default(),
            active_drag_cap: ptr::null_mut(),
            bypassed_drag_cap: ptr::null_mut(),
            buttons_up_since: None,
            watch_timer_armed: false,
            active_job: None,
            active_job_paths: Vec::new(),
        }
    }
}

thread_local! {
    static HEIC_SHARED_ARC: RefCell<Option<Arc<HeicDropShared>>> = const { RefCell::new(None) };
    static HEIC_UI_STATE: Cell<*mut HeicUiState> = const { Cell::new(ptr::null_mut()) };
}

fn clone_heic_shared() -> Option<Arc<HeicDropShared>> {
    HEIC_SHARED_ARC.with(|c| c.borrow().clone())
}

fn with_heic_state<R>(f: impl FnOnce(&mut HeicUiState) -> R) -> Option<R> {
    let p = HEIC_UI_STATE.with(|c| c.get());
    if p.is_null() { None } else { Some(f(unsafe { &mut *p })) }
}

fn hide_overlay(st: &mut HeicUiState) {
    if st.overlay_visible && !st.overlay_hwnd.is_null() {
        unsafe {
            ShowWindow(st.overlay_hwnd, SW_HIDE);
        }
        st.overlay_visible = false;
    }
    st.overlay_target = ptr::null_mut();
    st.overlay_rect = RECT::default();
}

fn stop_drag_watch(st: &mut HeicUiState, shared: Option<&HeicDropShared>) {
    if st.watch_timer_armed && !st.ctrl_hwnd.is_null() {
        unsafe {
            KillTimer(st.ctrl_hwnd, TIMER_ID_DRAG_WATCH);
        }
        st.watch_timer_armed = false;
    }
    st.active_drag_cap = ptr::null_mut();
    st.bypassed_drag_cap = ptr::null_mut();
    st.buttons_up_since = None;
    if let Some(s) = shared {
        s.active_drag_cap.store(0, Ordering::Release);
    }
    hide_overlay(st);
}

fn has_ole_drop_target_prop(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let prop_name = to_wide("OleDropTargetInterface");
    unsafe { !GetPropW(hwnd, prop_name.as_ptr()).is_null() }
}

fn visible_kakao_rect(hwnd: HWND) -> Option<RECT> {
    let mut win_rc = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut win_rc) } == 0 {
        return None;
    }
    let mut rgn_rc = RECT::default();
    let rgn_kind = unsafe { GetWindowRgnBox(hwnd, &mut rgn_rc) };
    let vis = if rgn_kind == SIMPLEREGION || rgn_kind == COMPLEXREGION {
        RECT {
            left: (win_rc.left + rgn_rc.left).max(win_rc.left),
            top: (win_rc.top + rgn_rc.top).max(win_rc.top),
            right: (win_rc.left + rgn_rc.right).min(win_rc.right),
            bottom: (win_rc.top + rgn_rc.bottom).min(win_rc.bottom),
        }
    } else {
        win_rc
    };
    if vis.right - vis.left >= 200 && vis.bottom - vis.top >= 180 {
        Some(vis)
    } else {
        None
    }
}

fn find_kakao_drop_target_at(pt: POINT, shared: &HeicDropShared, overlay_hwnd: HWND) -> Option<(HWND, RECT)> {
    unsafe {
        let raw = WindowFromPoint(pt);
        if raw.is_null() || raw == overlay_hwnd {
            return None;
        }
        let mut root = GetAncestor(raw, GA_ROOT);
        if root.is_null() {
            root = raw;
        }
        let mut rpid = hwnd_pid(root);
        // If cursor is crossing our own KakaoLightBannerCover crop grip, resolve its KakaoTalk owner!
        if rpid == shared.self_pid {
            let cls = hwnd_class_name(root);
            if cls == "KakaoLightBannerCover" {
                let owner = GetWindow(root, GW_OWNER);
                if !owner.is_null() && hwnd_pid(owner) == shared.kakao_pid {
                    root = owner;
                    rpid = shared.kakao_pid;
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }
        if rpid != shared.kakao_pid {
            return None;
        }
        if IsWindowVisible(root) == 0 || IsIconic(root) != 0 || IsWindowEnabled(root) == 0 {
            return None;
        }
        let cls = hwnd_class_name(root);
        if !cls.contains("QWindowIcon") {
            return None;
        }
        if !has_ole_drop_target_prop(root) && !has_ole_drop_target_prop(raw) {
            return None;
        }
        let rc = visible_kakao_rect(root)?;
        if pt.x < rc.left || pt.x >= rc.right || pt.y < rc.top || pt.y >= rc.bottom {
            return None;
        }
        Some((root, rc))
    }
}

fn position_overlay_above_target(st: &mut HeicUiState, target: HWND, rc: RECT, self_pid: DWORD) {
    if st.overlay_hwnd.is_null() {
        return;
    }
    let w = (rc.right - rc.left).max(1);
    let h = (rc.bottom - rc.top).max(1);
    let target_topmost = unsafe { (GetWindowLongW(target, GWL_EXSTYLE) as DWORD & WS_EX_TOPMOST) != 0 };

    if !target_topmost && st.overlay_topmost {
        unsafe {
            SetWindowPos(
                st.overlay_hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        st.overlay_topmost = false;
    }

    let insert_after = if target_topmost {
        st.overlay_topmost = true;
        HWND_TOPMOST
    } else {
        // Walk up past our own overlay & crop grip to find the window directly ABOVE target
        // so other apps sitting in front of KakaoTalk still occlude our overlay naturally!
        let mut prev = unsafe { GetWindow(target, GW_HWNDPREV) };
        let mut steps = 0;
        while !prev.is_null() && steps < 8 {
            if prev != st.overlay_hwnd && hwnd_pid(prev) != self_pid {
                break;
            }
            prev = unsafe { GetWindow(prev, GW_HWNDPREV) };
            steps += 1;
        }
        if prev.is_null() { HWND_TOP } else { prev }
    };

    unsafe {
        // Show without activating first, THEN position + promote Z-order with full rect + SWP_SHOWWINDOW
        // (Win32 ignores HWND_TOPMOST promotion when SWP_NOMOVE|SWP_NOSIZE or hidden-only SWP is used).
        ShowWindow(st.overlay_hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            st.overlay_hwnd,
            insert_after,
            rc.left,
            rc.top,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    st.overlay_visible = true;
    st.overlay_target = target;
    st.last_target = target;
    st.overlay_rect = rc;
}

// ---- IDropTarget on KakaoLightHeicDropCatcher ----

#[repr(C)]
struct DropTargetVtbl {
    qi: extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    addref: extern "system" fn(*mut c_void) -> u32,
    release: extern "system" fn(*mut c_void) -> u32,
    drag_enter: extern "system" fn(*mut c_void, *mut c_void, DWORD, POINTL, *mut DWORD) -> HRESULT,
    drag_over: extern "system" fn(*mut c_void, DWORD, POINTL, *mut DWORD) -> HRESULT,
    drag_leave: extern "system" fn(*mut c_void) -> HRESULT,
    drop: extern "system" fn(*mut c_void, *mut c_void, DWORD, POINTL, *mut DWORD) -> HRESULT,
}

#[repr(C)]
struct CatcherDropTarget {
    vtbl: *const DropTargetVtbl,
    refs: AtomicU32,
}

impl CatcherDropTarget {
    fn new_raw() -> *mut c_void {
        Box::into_raw(Box::new(Self {
            vtbl: &CATCHER_DT_VTBL,
            refs: AtomicU32::new(1),
        })) as *mut c_void
    }
}

extern "system" fn cdt_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if riid.is_null() || ppv.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let g = *riid;
        if g == IID_IUNKNOWN || g == IID_IDROPTARGET {
            *ppv = this;
            cdt_addref(this);
            S_OK
        } else {
            *ppv = ptr::null_mut();
            E_NOINTERFACE
        }
    }
}
extern "system" fn cdt_addref(this: *mut c_void) -> u32 {
    unsafe { (*(this as *mut CatcherDropTarget)).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
extern "system" fn cdt_release(this: *mut c_void) -> u32 {
    unsafe {
        let prev = (*(this as *mut CatcherDropTarget)).refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            drop(Box::from_raw(this as *mut CatcherDropTarget));
            0
        } else {
            prev - 1
        }
    }
}

extern "system" fn cdt_drag_enter(
    _this: *mut c_void,
    p_data: *mut c_void,
    _grf_key_state: DWORD,
    _pt: POINTL,
    pdw_effect: *mut DWORD,
) -> HRESULT {
    let mut eff = DROPEFFECT_NONE;
    let paths_opt = extract_hdrop_paths(p_data);

    with_heic_state(|st| {
        match paths_opt {
            None => {
                // Non-file drag (e.g. text/URL): bypass for entire drag session immediately!
                st.bypassed_drag_cap = st.active_drag_cap;
                hide_overlay(st);
                eff = DROPEFFECT_NONE;
            }
            Some(paths) => {
                let heic_cnt = paths.iter().filter(|p| is_heic_path(p) && p.is_file()).count();
                if heic_cnt == 0 {
                    // Normal non-HEIC file drop (.jpg, .pdf, etc.): bypass immediately with zero forbidden-cursor flicker!
                    st.bypassed_drag_cap = st.active_drag_cap;
                    st.active_job = Some(ConversionJob::spawn(paths.clone()));
                    st.active_job_paths = paths;
                    hide_overlay(st);
                    eff = DROPEFFECT_COPY;
                } else {
                    // Contains HEIC/HEIF! Stay 100% invisible (native stock UX) & immediately start background WIC pre-conversion!
                    let reuse = st.active_job.is_some() && st.active_job_paths == paths;
                    if !reuse {
                        st.active_job = Some(ConversionJob::spawn(paths.clone()));
                        st.active_job_paths = paths;
                    }
                    eff = DROPEFFECT_COPY;
                }
            }
        }
    });

    if !pdw_effect.is_null() {
        unsafe { *pdw_effect = eff; }
    }
    S_OK
}

extern "system" fn cdt_drag_over(
    _this: *mut c_void,
    _grf_key_state: DWORD,
    _pt: POINTL,
    pdw_effect: *mut DWORD,
) -> HRESULT {
    let mut eff = DROPEFFECT_NONE;
    with_heic_state(|st| {
        if (st.overlay_visible || !st.last_target.is_null())
            && st.active_job.is_some()
            && st.bypassed_drag_cap != st.active_drag_cap
        {
            eff = DROPEFFECT_COPY;
        }
    });
    if !pdw_effect.is_null() {
        unsafe { *pdw_effect = eff; }
    }
    S_OK
}

extern "system" fn cdt_drag_leave(_this: *mut c_void) -> HRESULT {
    with_heic_state(|st| {
        hide_overlay(st);
    });
    S_OK
}

extern "system" fn cdt_drop(
    _this: *mut c_void,
    p_data: *mut c_void,
    _grf_key_state: DWORD,
    pt: POINTL,
    pdw_effect: *mut DWORD,
) -> HRESULT {
    let mut eff = DROPEFFECT_NONE;
    let mut launch: Option<(usize, POINT, Arc<ConversionJob>)> = None;

    with_heic_state(|st| {
        let target = if !st.overlay_target.is_null() { st.overlay_target } else { st.last_target };
        hide_overlay(st);
        let job_opt = st.active_job.take().or_else(|| {
            extract_hdrop_paths(p_data).map(ConversionJob::spawn)
        });
        st.active_job_paths.clear();

        if let Some(job) = job_opt {
            if !target.is_null() && unsafe { IsWindow(target) != 0 } {
                launch = Some((target as usize, POINT { x: pt.x, y: pt.y }, job));
                eff = DROPEFFECT_COPY;
            }
        }
    });

    if let (Some((target_usize, drop_pt, job)), Some(shared)) = (launch, clone_heic_shared()) {
        // Spawn a detached worker STA thread immediately and return S_OK WITHOUT blocking
        // our catcher STA thread! Explorer's ole32!DoDragDrop sends synchronous post-drop
        // COM RemRelease RPCs to this STA thread before releasing CLIPBRDWNDCLASS capture.
        spawn_detached_replay(shared, target_usize, drop_pt, job);
    }

    if !pdw_effect.is_null() {
        unsafe { *pdw_effect = eff; }
    }
    S_OK
}

static CATCHER_DT_VTBL: DropTargetVtbl = DropTargetVtbl {
    qi: cdt_qi,
    addref: cdt_addref,
    release: cdt_release,
    drag_enter: cdt_drag_enter,
    drag_over: cdt_drag_over,
    drag_leave: cdt_drag_leave,
    drop: cdt_drop,
};

// ============================================================================
// WinEvent Hook & STA Message Loop
// ============================================================================

extern "system" fn heic_capture_event_cb(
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
    let shared = match clone_heic_shared() {
        Some(s) => s,
        None => return,
    };
    if shared.is_replaying.load(Ordering::Acquire) {
        return;
    }

    if event == EVENT_SYSTEM_CAPTURESTART {
        if hwnd.is_null() {
            return;
        }
        let pid = hwnd_pid(hwnd);
        if pid == 0 || pid == shared.self_pid || pid == shared.kakao_pid {
            return;
        }
        // Only activate for genuine external OLE DoDragDrop capture (`CLIPBRDWNDCLASS`)!
        if hwnd_class_name(hwnd) != "CLIPBRDWNDCLASS" {
            return;
        }
        shared.active_drag_cap.store(hwnd as usize, Ordering::Release);
        with_heic_state(|st| {
            st.active_drag_cap = hwnd;
            st.bypassed_drag_cap = ptr::null_mut();
            st.buttons_up_since = None;
            st.last_target = ptr::null_mut();
            if !st.watch_timer_armed && !st.ctrl_hwnd.is_null() {
                unsafe {
                    SetTimer(st.ctrl_hwnd, TIMER_ID_DRAG_WATCH, 15, ptr::null());
                }
                st.watch_timer_armed = true;
            }
            // Immediate check so even ultra-fast drags over KakaoTalk are caught on frame 0
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) != 0 } {
                if let Some((target, rc)) = find_kakao_drop_target_at(pt, &shared, st.overlay_hwnd) {
                    position_overlay_above_target(st, target, rc, shared.self_pid);
                }
            }
        });
    } else if event == EVENT_SYSTEM_CAPTUREEND {
        with_heic_state(|st| {
            if !st.active_drag_cap.is_null() && (hwnd.is_null() || hwnd == st.active_drag_cap) {
                stop_drag_watch(st, Some(&shared));
            }
        });
    }
}

extern "system" fn overlay_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

extern "system" fn heic_ctrl_wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wparam == TIMER_ID_DRAG_WATCH => {
            if let Some(shared) = clone_heic_shared() {
                with_heic_state(|st| {
                    if st.active_drag_cap.is_null() {
                        stop_drag_watch(st, Some(&shared));
                        return;
                    }
                    let cap_dead = unsafe {
                        if IsWindow(st.active_drag_cap) == 0 {
                            true
                        } else {
                            let cap_tid = GetWindowThreadProcessId(st.active_drag_cap, ptr::null_mut());
                            let mut gti: GUITHREADINFO = std::mem::zeroed();
                            gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
                            GetGUIThreadInfo(cap_tid, &mut gti) != 0 && gti.hwnd_capture != st.active_drag_cap
                        }
                    };
                    let buttons_up = unsafe { GetAsyncKeyState(VK_LBUTTON) >= 0 && GetAsyncKeyState(VK_RBUTTON) >= 0 };
                    // Never hide on the exact millisecond LBUTTON goes up — ole32 still needs
                    // ~1-50ms to dispatch cross-process IDropTarget::Drop before capture ends!
                    let stale_buttons_up = if buttons_up {
                        let since = *st.buttons_up_since.get_or_insert_with(Instant::now);
                        since.elapsed() >= Duration::from_millis(350)
                    } else {
                        st.buttons_up_since = None;
                        false
                    };
                    if cap_dead || stale_buttons_up {
                        stop_drag_watch(st, Some(&shared));
                        return;
                    }
                    if st.bypassed_drag_cap == st.active_drag_cap {
                        if st.overlay_visible {
                            hide_overlay(st);
                        }
                        return;
                    }
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) } == 0 {
                        return;
                    }
                    if st.overlay_visible {
                        // Keep overlay up while cursor stays inside overlay_rect, not occluded by another app, and target is alive
                        let inside = pt.x >= st.overlay_rect.left
                            && pt.x < st.overlay_rect.right
                            && pt.y >= st.overlay_rect.top
                            && pt.y < st.overlay_rect.bottom;
                        let target_ok = !st.overlay_target.is_null()
                            && unsafe { IsWindow(st.overlay_target) != 0 && IsWindowVisible(st.overlay_target) != 0 };
                        let under = unsafe { WindowFromPoint(pt) };
                        let occluded = !under.is_null()
                            && under != st.overlay_hwnd
                            && hwnd_pid(under) != shared.kakao_pid
                            && hwnd_pid(under) != shared.self_pid;
                        if !inside || !target_ok || occluded {
                            hide_overlay(st);
                        }
                        return;
                    }
                    if let Some((target, rc)) = find_kakao_drop_target_at(pt, &shared, st.overlay_hwnd) {
                        position_overlay_above_target(st, target, rc, shared.self_pid);
                    }
                });
            }
            0
        }
        WM_APP_HEIC_QUIT => {
            unsafe { PostQuitMessage(0); }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn resolve_root_or_grip_owner(pt: POINT, self_pid: DWORD, kakao_pid: DWORD) -> HWND {
    unsafe {
        let w = WindowFromPoint(pt);
        if w.is_null() {
            return ptr::null_mut();
        }
        let mut root = GetAncestor(w, GA_ROOT);
        if root.is_null() {
            root = w;
        }
        if hwnd_pid(root) == self_pid && hwnd_class_name(root) == "KakaoLightBannerCover" {
            let owner = GetWindow(root, GW_OWNER);
            if !owner.is_null() && hwnd_pid(owner) == kakao_pid {
                return owner;
            }
        }
        root
    }
}

fn spawn_detached_replay(
    shared: Arc<HeicDropShared>,
    target_usize: usize,
    drop_pt: POINT,
    job: Arc<ConversionJob>,
) {
    thread::spawn(move || {
        let _serial = shared.replay_lock.lock();
        let target_hwnd = target_usize as HWND;

        // 1. Wait for background WIC pre-conversion (usually already done since DragEnter!)
        let (converted_paths, ok_cnt) = job.wait_timeout(Duration::from_secs(30));
        if converted_paths.is_empty() {
            return;
        }

        // 2. Wait briefly for Explorer's DoDragDrop to complete its post-drop RemRelease RPCs
        //    (pumped freely on our catcher STA thread!) and release CLIPBRDWNDCLASS capture.
        let cap_wait_start = Instant::now();
        while cap_wait_start.elapsed() < Duration::from_millis(350) {
            let cap_hwnd = shared.active_drag_cap.load(Ordering::Acquire) as HWND;
            let cap_alive = if cap_hwnd.is_null() {
                false
            } else {
                unsafe {
                    if IsWindow(cap_hwnd) == 0 {
                        false
                    } else {
                        let cap_tid = GetWindowThreadProcessId(cap_hwnd, ptr::null_mut());
                        let mut gti: GUITHREADINFO = std::mem::zeroed();
                        gti.cb_size = std::mem::size_of::<GUITHREADINFO>() as DWORD;
                        GetGUIThreadInfo(cap_tid, &mut gti) != 0 && gti.hwnd_capture == cap_hwnd
                    }
                }
            };
            let btn_down = unsafe { GetAsyncKeyState(VK_LBUTTON) < 0 || GetAsyncKeyState(VK_RBUTTON) < 0 };
            if !cap_alive && !btn_down {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        // Small grace so Explorer finishes unwinding ole32!DoDragDrop completely
        thread::sleep(Duration::from_millis(20));

        if unsafe { IsWindow(target_hwnd) == 0 || IsWindowVisible(target_hwnd) == 0 || IsIconic(target_hwnd) != 0 } {
            return;
        }

        // 3. Initialize a clean dedicated STA apartment for our one-shot OLE replay
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if OleInitialize(ptr::null_mut()) < 0 {
                return;
            }
        }

        // 4. Only temporarily warp cursor if user moved off target_hwnd during a long batch conversion
        let mut saved_pt = POINT::default();
        unsafe { GetCursorPos(&mut saved_pt); }
        let cur_root = resolve_root_or_grip_owner(saved_pt, shared.self_pid, shared.kakao_pid);
        let mut warped = false;
        if cur_root != target_hwnd {
            let drop_root = resolve_root_or_grip_owner(drop_pt, shared.self_pid, shared.kakao_pid);
            if drop_root == target_hwnd {
                unsafe { SetCursorPos(drop_pt.x, drop_pt.y); }
                warped = true;
            }
        }

        let (hr, eff) = {
            let _guard = ReplayGuard::enter(&shared.is_replaying);
            replay_ole_drop_at_cursor(converted_paths, target_hwnd)
        };

        if warped {
            unsafe { SetCursorPos(saved_pt.x, saved_pt.y); }
        }
        unsafe { OleUninitialize(); }

        if job.heic_count > 0 || hr != DRAGDROP_S_DROP {
            let elapsed_ms = job.started_at.elapsed().as_millis();
            crate::log_line(
                &shared.base_dir,
                &format!(
                    "HEIC->JPG auto-convert drop: {}/{} converted, replay hr=0x{:08X} eff={} ({}ms)",
                    ok_cnt,
                    job.heic_count,
                    hr as u32,
                    eff,
                    elapsed_ms
                ),
            );
        }

        // 5. Opportunistically clean old cache subdirs (>2h)
        cleanup_expired_cache_dirs();
    });
}

// ============================================================================
// Public Handle
// ============================================================================

pub struct HeicDropHandle {
    shared: Arc<HeicDropShared>,
    join: Option<thread::JoinHandle<()>>,
}

impl HeicDropHandle {
    pub fn spawn(kakao_pid: DWORD, base_dir: &Path) -> Option<Self> {
        if !probe_heif_decoder_available() {
            crate::log_line(
                base_dir,
                "HEIC->JPG auto-convert skipped: Windows HEIF Image Extension decoder not installed",
            );
            return None;
        }

        // Clean stale temp JPGs on startup in background
        thread::spawn(cleanup_expired_cache_dirs);

        let ready_event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if ready_event.is_null() {
            return None;
        }

        let shared = Arc::new(HeicDropShared {
            kakao_pid,
            self_pid: unsafe { GetCurrentProcessId() },
            base_dir: base_dir.to_path_buf(),
            ctrl_hwnd: AtomicUsize::new(0),
            ready_event: AtomicUsize::new(ready_event as usize),
            active_drag_cap: AtomicUsize::new(0),
            is_replaying: AtomicBool::new(false),
            replay_lock: Mutex::new(()),
        });
        let s_clone = Arc::clone(&shared);

        let join = thread::spawn(move || {
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                if OleInitialize(ptr::null_mut()) < 0 {
                    let ev = s_clone.ready_event.load(Ordering::Acquire) as HANDLE;
                    if !ev.is_null() { SetEvent(ev); }
                    return;
                }
            }

            let mut ui_state = Box::new(HeicUiState::default());
            HEIC_SHARED_ARC.with(|c| *c.borrow_mut() = Some(Arc::clone(&s_clone)));
            HEIC_UI_STATE.with(|c| c.set(&mut *ui_state as *mut HeicUiState));

            let hinst = unsafe { GetModuleHandleW(ptr::null()) };
            let ctrl_cls = to_wide("KakaoLightHeicCtrl");
            let over_cls = to_wide("KakaoLightHeicDropCatcher");

            unsafe {
                let wc_ctrl = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                    style: 0,
                    lpfn_wnd_proc: heic_ctrl_wnd_proc,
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

                let wc_over = WNDCLASSEXW {
                    cb_size: std::mem::size_of::<WNDCLASSEXW>() as UINT,
                    style: 0,
                    lpfn_wnd_proc: overlay_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: ptr::null_mut(),
                    h_cursor: ptr::null_mut(),
                    hbr_background: ptr::null_mut(),
                    lpsz_menu_name: ptr::null(),
                    lpsz_class_name: over_cls.as_ptr(),
                    h_icon_sm: ptr::null_mut(),
                };
                RegisterClassExW(&wc_over);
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

            let overlay_hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
                    over_cls.as_ptr(),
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
            if !overlay_hwnd.is_null() {
                // Alpha=1/255: completely invisible to the eye (indistinguishable from stock KakaoTalk),
                // yet 100% hit-testable by WindowFromPoint & ole32!DoDragDrop with zero DIB allocation!
                unsafe { SetLayeredWindowAttributes(overlay_hwnd, 0, 1, LWA_ALPHA); }
            }

            ui_state.ctrl_hwnd = ctrl_hwnd;
            ui_state.overlay_hwnd = overlay_hwnd;
            s_clone.ctrl_hwnd.store(ctrl_hwnd as usize, Ordering::Release);

            let drop_target = CatcherDropTarget::new_raw();
            let reg_ok = !overlay_hwnd.is_null()
                && unsafe { RegisterDragDrop(overlay_hwnd, drop_target) == S_OK };

            let hook = if reg_ok {
                unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_CAPTURESTART,
                        EVENT_SYSTEM_CAPTUREEND,
                        ptr::null_mut(),
                        heic_capture_event_cb,
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                }
            } else {
                ptr::null_mut()
            };

            let ev = s_clone.ready_event.load(Ordering::Acquire) as HANDLE;
            if !ev.is_null() {
                unsafe { SetEvent(ev); }
            }

            if reg_ok && !ctrl_hwnd.is_null() && !hook.is_null() {
                unsafe {
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            if !hook.is_null() {
                unsafe { UnhookWinEvent(hook); }
            }
            stop_drag_watch(&mut ui_state, Some(&s_clone));
            if reg_ok && !overlay_hwnd.is_null() {
                unsafe { RevokeDragDrop(overlay_hwnd); }
            }
            unsafe { com_release(drop_target); }
            if !overlay_hwnd.is_null() {
                unsafe { DestroyWindow(overlay_hwnd); }
            }
            if !ctrl_hwnd.is_null() {
                unsafe { DestroyWindow(ctrl_hwnd); }
            }
            s_clone.ctrl_hwnd.store(0, Ordering::Release);
            HEIC_UI_STATE.with(|c| c.set(ptr::null_mut()));
            HEIC_SHARED_ARC.with(|c| *c.borrow_mut() = None);
            unsafe { OleUninitialize(); }
        });

        unsafe {
            WaitForSingleObject(ready_event, 2000);
            CloseHandle(ready_event);
        }
        shared.ready_event.store(0, Ordering::Release);
        if shared.ctrl_hwnd.load(Ordering::Acquire) == 0 {
            let _ = join.join();
            return None;
        }
        Some(Self {
            shared,
            join: Some(join),
        })
    }

    pub fn stop(mut self) {
        let ctrl = self.shared.ctrl_hwnd.load(Ordering::Acquire) as HWND;
        if !ctrl.is_null() {
            unsafe { PostMessageW(ctrl, WM_APP_HEIC_QUIT, 0, 0); }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_heic_path_extensions() {
        assert!(is_heic_path(Path::new(r"C:\Photos\IMG_1234.HEIC")));
        assert!(is_heic_path(Path::new(r"C:\Photos\IMG_1234.heic")));
        assert!(is_heic_path(Path::new(r"C:\Photos\sample.HeIf")));
        assert!(is_heic_path(Path::new(r"C:\Photos\canon.HIF")));
        assert!(!is_heic_path(Path::new(r"C:\Photos\IMG_1234.JPG")));
        assert!(!is_heic_path(Path::new(r"C:\Photos\IMG_1234.png")));
        assert!(!is_heic_path(Path::new(r"C:\Photos\doc.pdf")));
        assert!(!is_heic_path(Path::new(r"C:\Photos\heic_folder")));
    }

    #[test]
    fn test_deterministic_jpg_cache_path_preserves_stem_and_isolates_dirs() {
        let p1 = deterministic_jpg_cache_path(Path::new(r"C:\A\IMG_0001.HEIC"), 1024, 999);
        let p2 = deterministic_jpg_cache_path(Path::new(r"C:\B\IMG_0001.HEIC"), 1024, 999);
        let p3 = deterministic_jpg_cache_path(Path::new(r"C:\A\IMG_0001.HEIC"), 2048, 999);
        assert_eq!(p1.file_name().unwrap(), "IMG_0001.jpg");
        assert_eq!(p2.file_name().unwrap(), "IMG_0001.jpg");
        assert_ne!(p1, p2, "same filename in different folders must not collide");
        assert_ne!(p1, p3, "modified file size must produce fresh cache entry");
    }

    #[test]
    fn test_wic_orientation_mapping() {
        assert_eq!(wic_orientation_to_transform(1), WIC_BITMAP_TRANSFORM_ROTATE0);
        assert_eq!(wic_orientation_to_transform(3), WIC_BITMAP_TRANSFORM_ROTATE180);
        assert_eq!(wic_orientation_to_transform(6), WIC_BITMAP_TRANSFORM_ROTATE90);
        assert_eq!(wic_orientation_to_transform(8), WIC_BITMAP_TRANSFORM_ROTATE270);
        assert_eq!(wic_orientation_to_transform(0), WIC_BITMAP_TRANSFORM_ROTATE0);
    }

    #[test]
    fn test_file_data_object_hdrop_and_enum_formatetc() {
        let paths = vec![
            PathBuf::from(r"C:\Temp\한글사진_01.jpg"),
            PathBuf::from(r"C:\Temp\IMG_2927.jpg"),
        ];
        let dobj = FileDataObject::new_raw(paths.clone());

        // Round-trip extract_hdrop_paths (exercises QueryGetData + GetData + ReleaseStgMedium)
        let got = extract_hdrop_paths(dobj).expect("CF_HDROP roundtrip must succeed");
        assert_eq!(got, paths);

        // Exercise EnumFormatEtc (required by Qt6 QWindowsOleDropTarget!)
        unsafe {
            let vtbl = *(dobj as *const *const DataObjectVtbl);
            let mut enum_p: *mut c_void = ptr::null_mut();
            assert_eq!(((*vtbl).enum_fe)(dobj, DATADIR_GET, &mut enum_p), S_OK);
            assert!(!enum_p.is_null());

            let evtbl = *(enum_p as *const *const EnumFormatEtcVtbl);
            let mut fe_arr = [
                FORMATETC { cf_format: 0, ptd: ptr::null_mut(), dw_aspect: 0, lindex: 0, tymed: 0 },
                FORMATETC { cf_format: 0, ptd: ptr::null_mut(), dw_aspect: 0, lindex: 0, tymed: 0 },
            ];
            let mut fetched = 0u32;
            let hr = ((*evtbl).next)(enum_p, 2, fe_arr.as_mut_ptr(), &mut fetched);
            assert!(hr == S_OK || hr == S_FALSE);
            assert!(fetched >= 1);
            assert_eq!(fe_arr[0].cf_format, CF_HDROP);
            assert_eq!(fe_arr[0].tymed, TYMED_HGLOBAL);

            // Reset & Clone
            assert_eq!(((*evtbl).reset)(enum_p), S_OK);
            let mut cloned: *mut c_void = ptr::null_mut();
            assert_eq!(((*evtbl).clone)(enum_p, &mut cloned), S_OK);
            assert!(!cloned.is_null());
            com_release(cloned);
            com_release(enum_p);
            com_release(dobj);
        }
    }

    #[test]
    fn test_probe_heif_decoder_does_not_crash() {
        let _avail = probe_heif_decoder_available();
    }
}
