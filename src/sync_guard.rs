// ============================================================================
// Sync Freeze / Zombie LOCO Guardian ("동기화 먹통 자동 복구")
// - Pure Rust + Win32 FFI (Zero external crates, Zero DLL injection, Zero binary mod)
// - Event-driven Windows route/IP change notifications via iphlpapi!NotifyRouteChange
//   + NotifyAddrChange (0% idle CPU, integrates directly into MsgWaitForMultipleObjects).
// - Detects & cleanly recovers Qt6 KakaoTalkUI.exe when its LOCO chat-sync pipeline
//   becomes wedged (e.g. after dual-NIC Wi-Fi<->Ethernet route failover, sleep/wake,
//   or silent NAT timeout where the UI stays responsive but chat sync halts):
//     1) stuck_loading_toast:
//          A visible Qt6 toast ("대화내용을 불러오는 중 입니다.") stays continuously
//          stuck on screen for >= 15s (zero continuous UIA polling: 1-shot bounded
//          UIA confirmation only after the exact same QWindowToolSaveBits HWND has
//          remained continuously visible for >= 8s).
//     2) dead_local_ip_socket:
//          An ESTABLISHED KakaoTalkUI port 995/443 TCP socket is bound to a local
//          IPv4 address that is no longer active on any operational network interface
//          for >= 25s while the host has an active internet route.
//     3) loco_disconnected:
//          Logged-in KakaoTalkUI (uptime >= 60s) has 0 ESTABLISHED port 995/443
//          sockets for >= 60s while the host is online and Kakao LOCO is reachable.
//     4) network_switch_stale_loco / sleep_resume_stale_loco:
//          After a real default-route interface switch (best_if_index A -> B) or
//          real OS sleep resume (>= 120s suspended), stock KakaoTalk gets 35s to
//          replace its old port-995 LOCO socket. If it cleanly reconnects (new
//          local_port or remote_addr), Sync Guard cancels immediately. If the exact
//          same pre-transition port-995 socket remains unchanged, Sync Guard waits
//          until KakaoTalk is background/hidden (zero active-chat disruption!) and
//          performs a clean WAL-safe recovery restart.
// - Hard safety invariants:
//     * NEVER recovers when disabled, logged out, game-paused, or during active
//       VoiceTalk / FaceTalk / Group Call / LiveTalk / Screen Share.
//     * NEVER recovers for network-loss triggers when Kakao servers are genuinely
//       unreachable (ISP/router/server outage guard).
//     * Strict 300s cooldown + max 3 recoveries/hour anti-loop guard.
// ============================================================================

use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::ptr;
use std::time::Duration;

use crate::{BOOL, DWORD, HANDLE};

const AF_INET: DWORD = 2;
const TCP_TABLE_OWNER_PID_ALL: DWORD = 5;
const MIB_TCP_STATE_ESTAB: DWORD = 5;
const ERROR_IO_PENDING: DWORD = 997;

const IF_TYPE_ETHERNET_CSMACD: DWORD = 6;
const IF_TYPE_IEEE80211: DWORD = 71;
const IF_OPER_STATUS_CONNECTED: DWORD = 4;
const IF_OPER_STATUS_OPERATIONAL: DWORD = 5;

const TOAST_UIA_PROBE_DELAY_MS: u64 = 8_000;
const TOAST_STUCK_RECOVER_MS: u64 = 15_000;
const DEAD_LOCAL_IP_RECOVER_MS: u64 = 25_000;
const LOCO_DISCONNECTED_MIN_UPTIME_MS: u64 = 60_000;
const LOCO_DISCONNECTED_RECOVER_MS: u64 = 60_000;
const POST_TRANSITION_GRACE_MS: u64 = 35_000;
const POST_TRANSITION_EXPIRE_MS: u64 = 900_000; // 15 min max wait for user to hide/unfocus
const MIN_RECOVERY_UPTIME_MS: u64 = 25_000;
const RECOVERY_COOLDOWN_MS: u64 = 300_000; // 5 min minimum between auto-recoveries
const MAX_RECOVERIES_PER_HOUR: usize = 3;
const ONE_HOUR_MS: u64 = 3_600_000;

// Kakao LOCO / API probe IPv4 destination (211.249.242.141 in network byte order = little-endian u32 on x86)
const KAKAO_ROUTE_PROBE_IPV4: DWORD = u32::from_ne_bytes([211, 249, 242, 141]);

#[repr(C)]
struct OVERLAPPED {
    internal: usize,
    internal_high: usize,
    offset: DWORD,
    offset_high: DWORD,
    h_event: HANDLE,
}
const _: () = assert!(std::mem::size_of::<OVERLAPPED>() == 32);

#[repr(C)]
struct MIB_TCPROW_OWNER_PID {
    dw_state: DWORD,
    dw_local_addr: DWORD,
    dw_local_port: DWORD,
    dw_remote_addr: DWORD,
    dw_remote_port: DWORD,
    dw_owning_pid: DWORD,
}
const _: () = assert!(std::mem::size_of::<MIB_TCPROW_OWNER_PID>() == 24);

#[repr(C)]
struct MIB_IPADDRROW {
    dw_addr: DWORD,
    dw_index: DWORD,
    dw_mask: DWORD,
    dw_bcast_addr: DWORD,
    dw_reasm_size: DWORD,
    unused1: u16,
    w_type: u16,
}
const _: () = assert!(std::mem::size_of::<MIB_IPADDRROW>() == 24);

#[repr(C)]
struct MIB_IFROW {
    wsz_name: [u16; 256],
    dw_index: DWORD,
    dw_type: DWORD,
    dw_mtu: DWORD,
    dw_speed: DWORD,
    dw_phys_addr_len: DWORD,
    b_phys_addr: [u8; 8],
    dw_admin_status: DWORD,
    dw_oper_status: DWORD,
    dw_last_change: DWORD,
    dw_in_octets: DWORD,
    dw_in_ucast_pkts: DWORD,
    dw_in_nucast_pkts: DWORD,
    dw_in_discards: DWORD,
    dw_in_errors: DWORD,
    dw_in_unknown_protos: DWORD,
    dw_out_octets: DWORD,
    dw_out_ucast_pkts: DWORD,
    dw_out_nucast_pkts: DWORD,
    dw_out_discards: DWORD,
    dw_out_errors: DWORD,
    dw_out_qlen: DWORD,
    dw_descr_len: DWORD,
    b_descr: [u8; 256],
}
const _: () = assert!(std::mem::size_of::<MIB_IFROW>() == 860);

#[link(name = "iphlpapi")]
extern "system" {
    fn GetExtendedTcpTable(
        p_tcp_table: *mut c_void,
        pdw_size: *mut DWORD,
        b_order: BOOL,
        ul_af: DWORD,
        table_class: DWORD,
        reserved: DWORD,
    ) -> DWORD;
    fn GetBestInterface(dw_dest_addr: DWORD, pdw_best_if_index: *mut DWORD) -> DWORD;
    fn GetIpAddrTable(p_ip_addr_table: *mut c_void, pdw_size: *mut DWORD, b_order: BOOL) -> DWORD;
    fn GetIfEntry(p_if_row: *mut MIB_IFROW) -> DWORD;
    fn NotifyRouteChange(handle: *mut HANDLE, overlapped: *mut OVERLAPPED) -> DWORD;
    fn NotifyAddrChange(handle: *mut HANDLE, overlapped: *mut OVERLAPPED) -> DWORD;
    fn CancelIPChangeNotify(notify_overlapped: *mut OVERLAPPED) -> BOOL;
}

// ============================================================================
// Event-Driven Route & IP Address Change Watcher (0% CPU, MsgWaitForMultipleObjects)
// ============================================================================
pub struct NetChangeWatch {
    route_ev: HANDLE,
    addr_ev: HANDLE,
    route_ov: Box<OVERLAPPED>,
    addr_ov: Box<OVERLAPPED>,
    route_armed: bool,
    addr_armed: bool,
}

impl NetChangeWatch {
    pub fn new() -> Option<Self> {
        unsafe {
            let route_ev = crate::CreateEventW(ptr::null(), 1, 0, ptr::null());
            if route_ev.is_null() {
                return None;
            }
            let addr_ev = crate::CreateEventW(ptr::null(), 1, 0, ptr::null());
            if addr_ev.is_null() {
                crate::CloseHandle(route_ev);
                return None;
            }
            let mut w = Self {
                route_ev,
                addr_ev,
                route_ov: Box::new(OVERLAPPED {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: route_ev,
                }),
                addr_ov: Box::new(OVERLAPPED {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: addr_ev,
                }),
                route_armed: false,
                addr_armed: false,
            };
            w.arm_route();
            w.arm_addr();
            if !w.route_armed && !w.addr_armed {
                return None;
            }
            Some(w)
        }
    }

    pub fn route_handle(&self) -> Option<HANDLE> {
        if self.route_armed { Some(self.route_ev) } else { None }
    }

    pub fn addr_handle(&self) -> Option<HANDLE> {
        if self.addr_armed { Some(self.addr_ev) } else { None }
    }

    pub fn arm_route(&mut self) {
        unsafe {
            crate::ResetEvent(self.route_ev);
            self.route_ov.internal = 0;
            self.route_ov.internal_high = 0;
            self.route_ov.offset = 0;
            self.route_ov.offset_high = 0;
            self.route_ov.h_event = self.route_ev;
            let mut h: HANDLE = ptr::null_mut();
            let rc = NotifyRouteChange(&mut h, self.route_ov.as_mut());
            self.route_armed = rc == ERROR_IO_PENDING || rc == 0;
        }
    }

    pub fn arm_addr(&mut self) {
        unsafe {
            crate::ResetEvent(self.addr_ev);
            self.addr_ov.internal = 0;
            self.addr_ov.internal_high = 0;
            self.addr_ov.offset = 0;
            self.addr_ov.offset_high = 0;
            self.addr_ov.h_event = self.addr_ev;
            let mut h: HANDLE = ptr::null_mut();
            let rc = NotifyAddrChange(&mut h, self.addr_ov.as_mut());
            self.addr_armed = rc == ERROR_IO_PENDING || rc == 0;
        }
    }
}

impl Drop for NetChangeWatch {
    fn drop(&mut self) {
        unsafe {
            if self.route_armed {
                CancelIPChangeNotify(self.route_ov.as_mut());
            }
            if self.addr_armed {
                CancelIPChangeNotify(self.addr_ov.as_mut());
            }
            if !self.route_ev.is_null() {
                crate::CloseHandle(self.route_ev);
            }
            if !self.addr_ev.is_null() {
                crate::CloseHandle(self.addr_ev);
            }
        }
    }
}

// ============================================================================
// Live Network & TCP Probes (Lightweight, Read-Only, No Privileges Required)
// ============================================================================
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TcpEndpoint {
    pub local_addr: u32,
    pub local_port: u16,
    pub remote_addr: u32,
    pub remote_port: u16,
}

#[derive(Clone, Debug)]
pub struct NetworkProbe {
    pub has_internet_route: bool,
    pub best_if_index: u32,
    pub best_if_desc: String,
    pub active_local_ips: Vec<u32>,
    pub dual_nic_conflict: bool,
    pub dual_nic_summary: String,
}

pub fn format_ipv4(addr_ne: u32) -> String {
    let b = addr_ne.to_ne_bytes();
    format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3])
}

fn is_loopback_or_link_local_ipv4(addr_ne: u32) -> bool {
    let b = addr_ne.to_ne_bytes();
    b[0] == 0 || b[0] == 127 || (b[0] == 169 && b[1] == 254)
}

fn is_virtual_adapter_descr(desc: &str) -> bool {
    let l = desc.to_ascii_lowercase();
    l.contains("hyper-v")
        || l.contains("virtual")
        || l.contains("vmware")
        || l.contains("vbox")
        || l.contains("wsl")
        || l.contains("tap-")
        || l.contains("bluetooth")
        || l.contains("loopback")
}

fn if_row_descr(ifr: &MIB_IFROW) -> String {
    let len = (ifr.dw_descr_len as usize).min(ifr.b_descr.len());
    let raw = &ifr.b_descr[..len];
    let trimmed_len = raw.iter().position(|&c| c == 0).unwrap_or(len);
    String::from_utf8_lossy(&raw[..trimmed_len]).trim().to_string()
}

pub fn probe_network_env() -> NetworkProbe {
    let mut best_if_index: u32 = 0;
    let has_internet_route = unsafe { GetBestInterface(KAKAO_ROUTE_PROBE_IPV4, &mut best_if_index) == 0 && best_if_index != 0 };
    let mut best_if_desc = String::new();
    let mut active_local_ips: Vec<u32> = Vec::new();
    let mut phys_eth_ips: Vec<(u32, String)> = Vec::new();
    let mut phys_wifi_ips: Vec<(u32, String)> = Vec::new();

    unsafe {
        if has_internet_route {
            let mut best_ifr: MIB_IFROW = std::mem::zeroed();
            best_ifr.dw_index = best_if_index;
            if GetIfEntry(&mut best_ifr) == 0 {
                best_if_desc = if_row_descr(&best_ifr);
            }
        }

        let mut sz: DWORD = 0;
        GetIpAddrTable(ptr::null_mut(), &mut sz, 0);
        if sz >= 4 && sz <= 512 * 1024 {
            let mut buf = vec![0u8; sz as usize];
            if GetIpAddrTable(buf.as_mut_ptr() as *mut c_void, &mut sz, 0) == 0 {
                let num = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                let row_sz = std::mem::size_of::<MIB_IPADDRROW>();
                for i in 0..num {
                    let off = 4 + i * row_sz;
                    if off + row_sz > buf.len() {
                        break;
                    }
                    let row = ptr::read_unaligned(buf.as_ptr().add(off) as *const MIB_IPADDRROW);
                    if row.dw_addr == 0 {
                        continue;
                    }
                    let mut ifr: MIB_IFROW = std::mem::zeroed();
                    ifr.dw_index = row.dw_index;
                    let oper_ok = if GetIfEntry(&mut ifr) == 0 {
                        ifr.dw_oper_status == IF_OPER_STATUS_OPERATIONAL
                            || ifr.dw_oper_status == IF_OPER_STATUS_CONNECTED
                    } else {
                        true
                    };
                    if !oper_ok {
                        continue;
                    }
                    if !active_local_ips.contains(&row.dw_addr) {
                        active_local_ips.push(row.dw_addr);
                    }
                    if !is_loopback_or_link_local_ipv4(row.dw_addr) {
                        let desc = if_row_descr(&ifr);
                        if !is_virtual_adapter_descr(&desc) {
                            if ifr.dw_type == IF_TYPE_ETHERNET_CSMACD {
                                phys_eth_ips.push((row.dw_addr, desc));
                            } else if ifr.dw_type == IF_TYPE_IEEE80211 {
                                phys_wifi_ips.push((row.dw_addr, desc));
                            }
                        }
                    }
                }
            }
        }
    }

    let dual_nic_conflict = !phys_eth_ips.is_empty() && !phys_wifi_ips.is_empty();
    let dual_nic_summary = if dual_nic_conflict {
        format!(
            "Ethernet={} ({}) + Wi-Fi={} ({})",
            format_ipv4(phys_eth_ips[0].0),
            phys_eth_ips[0].1,
            format_ipv4(phys_wifi_ips[0].0),
            phys_wifi_ips[0].1
        )
    } else {
        String::new()
    };

    NetworkProbe {
        has_internet_route,
        best_if_index,
        best_if_desc,
        active_local_ips,
        dual_nic_conflict,
        dual_nic_summary,
    }
}

pub fn probe_kakao_tcp(pid: DWORD) -> Vec<TcpEndpoint> {
    let mut out = Vec::new();
    if pid == 0 {
        return out;
    }
    unsafe {
        let mut sz: DWORD = 0;
        GetExtendedTcpTable(ptr::null_mut(), &mut sz, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
        if sz < 4 || sz > 4 * 1024 * 1024 {
            return out;
        }
        // Small headroom in case new sockets appeared between sizing and fetch
        sz = sz.saturating_add(4096);
        let mut buf = vec![0u8; sz as usize];
        if GetExtendedTcpTable(buf.as_mut_ptr() as *mut c_void, &mut sz, 0, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0) != 0 {
            return out;
        }
        let num = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        let row_sz = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
        for i in 0..num {
            let off = 4 + i * row_sz;
            if off + row_sz > buf.len() {
                break;
            }
            let row = ptr::read_unaligned(buf.as_ptr().add(off) as *const MIB_TCPROW_OWNER_PID);
            if row.dw_owning_pid == pid && row.dw_state == MIB_TCP_STATE_ESTAB {
                let lp = u16::from_be((row.dw_local_port & 0xFFFF) as u16);
                let rp = u16::from_be((row.dw_remote_port & 0xFFFF) as u16);
                if rp == 995 || rp == 443 {
                    out.push(TcpEndpoint {
                        local_addr: row.dw_local_addr,
                        local_port: lp,
                        remote_addr: row.dw_remote_addr,
                        remote_port: rp,
                    });
                }
            }
        }
    }
    out
}

/// Fast independent TCP connect reachability check to Kakao servers (ONLY called right
/// before triggering a network/LOCO recovery restart, never polled periodically).
pub fn verify_kakao_server_reachable() -> bool {
    const PROBES: [([u8; 4], u16); 3] = [
        ([211, 249, 242, 141], 995),
        ([203, 133, 186, 83], 995),
        ([211, 249, 222, 161], 443),
    ];
    let timeout = Duration::from_millis(1500);
    for (oct, port) in PROBES {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::from(oct)), port);
        if TcpStream::connect_timeout(&addr, timeout).is_ok() {
            return true;
        }
    }
    false
}

pub fn is_loading_toast_text(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    t.contains("대화내용을 불러오는 중")
        || t.contains("대화 내용을 불러오는 중")
        || t.contains("메시지를 불러오는 중")
        || t.contains("채팅방을 불러오는 중")
        || lower.contains("loading chat")
        || lower.contains("loading message")
}

// ============================================================================
// Pure Deterministic Sync Guard State Machine (100% Unit-Testable)
// ============================================================================
#[derive(Clone, Debug)]
pub struct SyncSample {
    pub kakao_uptime_ms: u64,
    pub kakao_logged_in: bool,
    pub kakao_call_active: bool,
    pub kakao_any_visible: bool,
    pub kakao_is_foreground: bool,
    pub has_internet_route: bool,
    pub best_if_index: u32,
    pub active_local_ips: Vec<u32>,
    pub tcp_sockets: Vec<TcpEndpoint>,
    pub loading_toast_hwnd: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncAction {
    None,
    /// Ask watcher to run a 1-shot bounded UIA text check on this persistent toast HWND.
    ProbeToastText(usize),
    /// Perform a clean WAL-safe recovery restart of KakaoTalkUI.
    RecoverKakao {
        reason: &'static str,
        restore_visible: bool,
        require_reachability: bool,
    },
}

#[derive(Clone, Debug)]
struct PendingTransition {
    reason: &'static str,
    armed_at_ms: u64,
    pre_best_if: u32,
    require_if_diff: bool,
    pre_loco_sockets: Vec<TcpEndpoint>,
}

pub struct SyncGuardMachine {
    enabled: bool,
    last_best_if: u32,
    last_loco_sockets: Vec<TcpEndpoint>,
    suspend_at_ms: Option<u64>,
    // Toast tracking (0 UIA calls until >= 8s continuous visibility)
    toast_hwnd: usize,
    toast_first_seen_ms: u64,
    toast_probed: bool,
    toast_confirmed_loading: bool,
    // Dead local IP socket tracking
    dead_ip_since_ms: Option<u64>,
    // 0-socket LOCO disconnected tracking
    disconnected_since_ms: Option<u64>,
    // Post-route-switch / post-sleep stale LOCO tracking
    pending_transition: Option<PendingTransition>,
    // Cooldown & hourly anti-loop tracking
    last_recovery_ms: Option<u64>,
    recovery_timestamps_ms: Vec<u64>,
    total_recoveries: u32,
}

impl SyncGuardMachine {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            last_best_if: 0,
            last_loco_sockets: Vec::new(),
            suspend_at_ms: None,
            toast_hwnd: 0,
            toast_first_seen_ms: 0,
            toast_probed: false,
            toast_confirmed_loading: false,
            dead_ip_since_ms: None,
            disconnected_since_ms: None,
            pending_transition: None,
            last_recovery_ms: None,
            recovery_timestamps_ms: Vec::new(),
            total_recoveries: 0,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.clear_runtime_timers();
        }
    }

    pub fn total_recoveries(&self) -> u32 {
        self.total_recoveries
    }

    pub fn has_active_watch(&self) -> bool {
        self.toast_hwnd != 0
            || self.dead_ip_since_ms.is_some()
            || self.disconnected_since_ms.is_some()
            || self.pending_transition.is_some()
    }

    pub fn clear_runtime_timers(&mut self) {
        self.toast_hwnd = 0;
        self.toast_first_seen_ms = 0;
        self.toast_probed = false;
        self.toast_confirmed_loading = false;
        self.dead_ip_since_ms = None;
        self.disconnected_since_ms = None;
        self.pending_transition = None;
    }

    pub fn on_kakao_restarted(&mut self, now_ms: u64, is_auto_recovery: bool) {
        self.clear_runtime_timers();
        self.last_loco_sockets.clear();
        if is_auto_recovery {
            self.last_recovery_ms = Some(now_ms);
            self.recovery_timestamps_ms.retain(|&t| now_ms.saturating_sub(t) < ONE_HOUR_MS);
            self.recovery_timestamps_ms.push(now_ms);
            self.total_recoveries = self.total_recoveries.saturating_add(1);
        }
    }

    pub fn on_power_suspend(&mut self, now_ms: u64) {
        self.suspend_at_ms = Some(now_ms);
    }

    pub fn on_power_resume(&mut self, now_ms: u64) {
        let slept_ms = self.suspend_at_ms.take().map(|s| now_ms.saturating_sub(s)).unwrap_or(0);
        // Only arm stale-LOCO check if OS actually slept >= 2 minutes and we had a known LOCO socket
        if self.enabled && slept_ms >= 120_000 && !self.last_loco_sockets.is_empty() {
            self.pending_transition = Some(PendingTransition {
                reason: "sleep_resume_stale_loco",
                armed_at_ms: now_ms,
                pre_best_if: self.last_best_if,
                require_if_diff: false,
                pre_loco_sockets: self.last_loco_sockets.clone(),
            });
        }
    }

    pub fn on_toast_probe_result(&mut self, hwnd: usize, is_loading: bool) {
        if hwnd != 0 && hwnd == self.toast_hwnd {
            self.toast_probed = true;
            self.toast_confirmed_loading = is_loading;
        }
    }

    fn can_recover_now(&mut self, now_ms: u64) -> bool {
        if let Some(last) = self.last_recovery_ms {
            if now_ms.saturating_sub(last) < RECOVERY_COOLDOWN_MS {
                return false;
            }
        }
        self.recovery_timestamps_ms.retain(|&t| now_ms.saturating_sub(t) < ONE_HOUR_MS);
        self.recovery_timestamps_ms.len() < MAX_RECOVERIES_PER_HOUR
    }

    pub fn step(&mut self, now_ms: u64, s: &SyncSample) -> SyncAction {
        let cur_loco: Vec<TcpEndpoint> = s
            .tcp_sockets
            .iter()
            .copied()
            .filter(|ep| ep.remote_port == 995)
            .collect();

        // Detect default-route interface switch (e.g. Wi-Fi 2 -> Ethernet 2) even before gating
        let prev_if = self.last_best_if;
        if s.has_internet_route && s.best_if_index != 0 {
            if prev_if != 0 && prev_if != s.best_if_index && self.enabled && !self.last_loco_sockets.is_empty() {
                if self.pending_transition.is_none() {
                    self.pending_transition = Some(PendingTransition {
                        reason: "network_switch_stale_loco",
                        armed_at_ms: now_ms,
                        pre_best_if: prev_if,
                        require_if_diff: true,
                        pre_loco_sockets: self.last_loco_sockets.clone(),
                    });
                }
            }
            self.last_best_if = s.best_if_index;
        }

        if !cur_loco.is_empty() {
            self.last_loco_sockets = cur_loco.clone();
        }

        if !self.enabled {
            return SyncAction::None;
        }

        // Global safety invariants: never disrupt logged-out, freshly launched, or active-call sessions
        if !s.kakao_logged_in || s.kakao_call_active || s.kakao_uptime_ms < MIN_RECOVERY_UPTIME_MS {
            self.clear_runtime_timers();
            return SyncAction::None;
        }

        // --------------------------------------------------------------------
        // Trigger 1: Stuck "대화내용을 불러오는 중 입니다." Toast (highest priority)
        // --------------------------------------------------------------------
        match s.loading_toast_hwnd {
            Some(h) if h != 0 => {
                if h != self.toast_hwnd {
                    self.toast_hwnd = h;
                    self.toast_first_seen_ms = now_ms;
                    self.toast_probed = false;
                    self.toast_confirmed_loading = false;
                } else {
                    let elapsed = now_ms.saturating_sub(self.toast_first_seen_ms);
                    if !self.toast_probed && elapsed >= TOAST_UIA_PROBE_DELAY_MS {
                        self.toast_probed = true;
                        return SyncAction::ProbeToastText(h);
                    }
                    if self.toast_confirmed_loading && elapsed >= TOAST_STUCK_RECOVER_MS {
                        if self.can_recover_now(now_ms) {
                            return SyncAction::RecoverKakao {
                                reason: "stuck_loading_toast",
                                restore_visible: true,
                                require_reachability: false,
                            };
                        }
                    }
                }
            }
            _ => {
                self.toast_hwnd = 0;
                self.toast_first_seen_ms = 0;
                self.toast_probed = false;
                self.toast_confirmed_loading = false;
            }
        }

        // Network-based triggers require an active host internet route
        if !s.has_internet_route {
            self.dead_ip_since_ms = None;
            self.disconnected_since_ms = None;
            return SyncAction::None;
        }

        // --------------------------------------------------------------------
        // Trigger 2: ESTABLISHED LOCO/443 socket bound to a dead/vanished local IP
        // --------------------------------------------------------------------
        let has_dead_local_ip = !s.active_local_ips.is_empty()
            && s.tcp_sockets
                .iter()
                .any(|ep| ep.local_addr != 0 && !s.active_local_ips.contains(&ep.local_addr));
        if has_dead_local_ip {
            let start = *self.dead_ip_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(start) >= DEAD_LOCAL_IP_RECOVER_MS && self.can_recover_now(now_ms) {
                return SyncAction::RecoverKakao {
                    reason: "dead_local_ip_socket",
                    restore_visible: s.kakao_any_visible,
                    require_reachability: true,
                };
            }
        } else {
            self.dead_ip_since_ms = None;
        }

        // --------------------------------------------------------------------
        // Trigger 3: 0 ESTABLISHED port-995/443 sockets while online & logged in
        // --------------------------------------------------------------------
        if s.kakao_uptime_ms >= LOCO_DISCONNECTED_MIN_UPTIME_MS && s.tcp_sockets.is_empty() {
            let start = *self.disconnected_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(start) >= LOCO_DISCONNECTED_RECOVER_MS && self.can_recover_now(now_ms) {
                return SyncAction::RecoverKakao {
                    reason: "loco_disconnected",
                    restore_visible: s.kakao_any_visible,
                    require_reachability: true,
                };
            }
        } else {
            self.disconnected_since_ms = None;
        }

        // --------------------------------------------------------------------
        // Trigger 4: Post-route-switch / post-sleep stale pre-transition LOCO socket
        // --------------------------------------------------------------------
        if let Some(pt) = self.pending_transition.clone() {
            let elapsed = now_ms.saturating_sub(pt.armed_at_ms);
            if elapsed >= POST_TRANSITION_EXPIRE_MS {
                self.pending_transition = None;
            } else if pt.require_if_diff && s.best_if_index == pt.pre_best_if {
                // Brief flap returned back to original interface -> cancel cleanly!
                self.pending_transition = None;
            } else {
                // Did stock KakaoTalk cleanly open ANY brand-new port-995 LOCO socket?
                let has_fresh_loco = cur_loco.iter().any(|ep| !pt.pre_loco_sockets.contains(ep));
                if has_fresh_loco {
                    self.pending_transition = None;
                } else if elapsed >= POST_TRANSITION_GRACE_MS && !cur_loco.is_empty() {
                    // Exact same pre-transition LOCO socket is still stuck -> wait until
                    // KakaoTalk is NOT foreground so silent background recovery never interrupts typing!
                    if !s.kakao_is_foreground && self.can_recover_now(now_ms) {
                        return SyncAction::RecoverKakao {
                            reason: pt.reason,
                            restore_visible: false,
                            require_reachability: true,
                        };
                    }
                }
            }
        }

        SyncAction::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(local: [u8; 4], lport: u16, remote: [u8; 4], rport: u16) -> TcpEndpoint {
        TcpEndpoint {
            local_addr: u32::from_ne_bytes(local),
            local_port: lport,
            remote_addr: u32::from_ne_bytes(remote),
            remote_port: rport,
        }
    }

    fn base_sample() -> SyncSample {
        SyncSample {
            kakao_uptime_ms: 120_000,
            kakao_logged_in: true,
            kakao_call_active: false,
            kakao_any_visible: false,
            kakao_is_foreground: false,
            has_internet_route: true,
            best_if_index: 4,
            active_local_ips: vec![u32::from_ne_bytes([192, 168, 1, 49])],
            tcp_sockets: vec![ep([192, 168, 1, 49], 56258, [203, 133, 184, 91], 995)],
            loading_toast_hwnd: None,
        }
    }

    #[test]
    fn loading_toast_text_matcher() {
        assert!(is_loading_toast_text("대화내용을 불러오는 중 입니다."));
        assert!(is_loading_toast_text("대화 내용을 불러오는 중..."));
        assert!(is_loading_toast_text("Loading chat history"));
        assert!(!is_loading_toast_text("복사되었습니다."));
        assert!(!is_loading_toast_text(""));
    }

    #[test]
    fn stuck_loading_toast_probes_at_8s_and_recovers_at_15s() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.kakao_any_visible = true;
        s.kakao_is_foreground = true;
        s.loading_toast_hwnd = Some(0x4E04F8);

        assert_eq!(m.step(1_000, &s), SyncAction::None);
        assert_eq!(m.step(8_999, &s), SyncAction::None);
        assert_eq!(m.step(9_000, &s), SyncAction::ProbeToastText(0x4E04F8));

        // Even while waiting for confirmation, never re-probes or fires early
        assert_eq!(m.step(16_000, &s), SyncAction::None);

        // Confirm it's the real loading toast -> triggers recovery immediately (15s+ elapsed)
        m.on_toast_probe_result(0x4E04F8, true);
        assert_eq!(
            m.step(16_500, &s),
            SyncAction::RecoverKakao {
                reason: "stuck_loading_toast",
                restore_visible: true,
                require_reachability: false,
            }
        );
    }

    #[test]
    fn non_loading_toast_never_triggers_recovery() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.loading_toast_hwnd = Some(0x1234);

        assert_eq!(m.step(1_000, &s), SyncAction::None);
        assert_eq!(m.step(9_000, &s), SyncAction::ProbeToastText(0x1234));
        m.on_toast_probe_result(0x1234, false);
        assert_eq!(m.step(30_000, &s), SyncAction::None);
    }

    #[test]
    fn dead_local_ip_socket_recovers_after_25s() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        // Socket still bound to old Wi-Fi IP 192.168.0.218 while only Ethernet 192.168.1.49 is active
        s.tcp_sockets = vec![ep([192, 168, 0, 218], 64028, [211, 249, 242, 141], 995)];

        assert_eq!(m.step(10_000, &s), SyncAction::None);
        assert_eq!(m.step(34_999, &s), SyncAction::None);
        assert_eq!(
            m.step(35_000, &s),
            SyncAction::RecoverKakao {
                reason: "dead_local_ip_socket",
                restore_visible: false,
                require_reachability: true,
            }
        );
    }

    #[test]
    fn loco_disconnected_recovers_after_60s_when_online() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.tcp_sockets.clear();

        assert_eq!(m.step(1_000, &s), SyncAction::None);
        assert_eq!(m.step(60_999, &s), SyncAction::None);
        assert_eq!(
            m.step(61_000, &s),
            SyncAction::RecoverKakao {
                reason: "loco_disconnected",
                restore_visible: false,
                require_reachability: true,
            }
        );
    }

    #[test]
    fn network_switch_stale_loco_recovers_silently_when_background() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        // Initially Wi-Fi (if=27) was winning default route
        s.best_if_index = 27;
        assert_eq!(m.step(1_000, &s), SyncAction::None);

        // Wi-Fi drops -> Ethernet (if=4) becomes winning route; old port 56258 stays unchanged!
        s.best_if_index = 4;
        assert_eq!(m.step(2_000, &s), SyncAction::None);
        // Before 35s grace -> wait
        assert_eq!(m.step(36_999, &s), SyncAction::None);
        // If user is foreground at 37s -> defer until background!
        s.kakao_is_foreground = true;
        assert_eq!(m.step(37_500, &s), SyncAction::None);
        // User hides / switches away -> silent background recovery!
        s.kakao_is_foreground = false;
        assert_eq!(
            m.step(38_000, &s),
            SyncAction::RecoverKakao {
                reason: "network_switch_stale_loco",
                restore_visible: false,
                require_reachability: true,
            }
        );
    }

    #[test]
    fn network_switch_cancels_when_stock_kakao_reconnects_fresh_socket() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.best_if_index = 27;
        assert_eq!(m.step(1_000, &s), SyncAction::None);

        // Switch to Ethernet (if=4)
        s.best_if_index = 4;
        assert_eq!(m.step(2_000, &s), SyncAction::None);

        // Stock KakaoTalk reconnects with a brand-new local_port 61111 after 5s!
        s.tcp_sockets = vec![ep([192, 168, 1, 49], 61111, [203, 133, 184, 91], 995)];
        assert_eq!(m.step(7_000, &s), SyncAction::None);
        // Past 35s grace -> stays clean, no recovery!
        assert_eq!(m.step(60_000, &s), SyncAction::None);
    }

    #[test]
    fn brief_route_flap_returning_to_same_interface_cancels() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.best_if_index = 4;
        assert_eq!(m.step(1_000, &s), SyncAction::None);

        s.best_if_index = 16;
        assert_eq!(m.step(2_000, &s), SyncAction::None);

        // Returns back to if=4 before grace elapses -> cancels!
        s.best_if_index = 4;
        assert_eq!(m.step(10_000, &s), SyncAction::None);
        assert_eq!(m.step(60_000, &s), SyncAction::None);
    }

    #[test]
    fn call_active_and_cooldown_and_hourly_cap_prevent_disruption() {
        let mut m = SyncGuardMachine::new(true);
        let mut s = base_sample();
        s.tcp_sockets.clear();

        // Active call blocks ALL recovery
        s.kakao_call_active = true;
        assert_eq!(m.step(1_000, &s), SyncAction::None);
        assert_eq!(m.step(120_000, &s), SyncAction::None);

        // End call -> 3 recoveries allowed across 5-min cooldowns, 4th blocked within 1 hour
        s.kakao_call_active = false;
        let mut t = 200_000u64;
        for i in 0..3 {
            if i == 0 {
                assert_eq!(m.step(t, &s), SyncAction::None);
                t += 61_000;
            }
            assert!(matches!(m.step(t, &s), SyncAction::RecoverKakao { .. }));
            m.on_kakao_restarted(t, true);
            // Inside 5-min cooldown -> blocked even after 60s+ of continuous disconnect
            assert_eq!(m.step(t + 10_000, &s), SyncAction::None);
            assert_eq!(m.step(t + 80_000, &s), SyncAction::None);
            t += RECOVERY_COOLDOWN_MS + 1_000;
        }
        // 4th within same hour -> capped!
        assert_eq!(m.step(t, &s), SyncAction::None);
        assert_eq!(m.step(t + 65_000, &s), SyncAction::None);
    }

    #[test]
    fn sleep_resume_stale_loco_triggers_only_after_real_sleep() {
        let mut m = SyncGuardMachine::new(true);
        let s = base_sample();
        assert_eq!(m.step(10_000, &s), SyncAction::None);

        // Short 30s suspend -> does NOT arm
        m.on_power_suspend(20_000);
        m.on_power_resume(50_000);
        assert_eq!(m.step(100_000, &s), SyncAction::None);

        // Real 5-minute sleep -> arms, and if old socket stays stuck for 35s -> recovers silently!
        m.on_power_suspend(200_000);
        m.on_power_resume(500_000);
        assert_eq!(m.step(534_999, &s), SyncAction::None);
        assert_eq!(
            m.step(535_000, &s),
            SyncAction::RecoverKakao {
                reason: "sleep_resume_stale_loco",
                restore_visible: false,
                require_reachability: true,
            }
        );
    }
}
