//! UI Automation ライブ通知モジュール（System32 限定動的ロード・RAII 管理）。

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::infra::win32_ffi::*;

const NOTIFICATION_KIND_ACTION_COMPLETED: i32 = 4;
const NOTIFICATION_PROCESSING_MOST_RECENT: i32 = 3;
const MAX_ANNOUNCE_CHARS: usize = 300;
const ALERT_MIN_INTERVAL_MS: u64 = 250;
const ALERT_DEDUP_INTERVAL_MS: u64 = 3_000;

/// 連続・重複発火を抑止する UIA 通知レート制限器。
pub(crate) struct UiaAlertLimiter {
    min_interval: Duration,
    dedup_interval: Duration,
    last_announced_at: Option<Instant>,
    last_text: String,
}

impl UiaAlertLimiter {
    pub(crate) fn new() -> Self {
        Self::with_intervals(
            Duration::from_millis(ALERT_MIN_INTERVAL_MS),
            Duration::from_millis(ALERT_DEDUP_INTERVAL_MS),
        )
    }

    pub(crate) fn with_intervals(min_interval: Duration, dedup_interval: Duration) -> Self {
        Self {
            min_interval,
            dedup_interval,
            last_announced_at: None,
            last_text: String::new(),
        }
    }

    pub(crate) fn should_announce(&mut self, text: &str, now: Instant) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        if let Some(prev) = self.last_announced_at {
            let elapsed = now.saturating_duration_since(prev);
            if elapsed < self.min_interval {
                return false;
            }
            if self.last_text == trimmed && elapsed < self.dedup_interval {
                return false;
            }
        }
        self.last_announced_at = Some(now);
        self.last_text.clear();
        self.last_text.push_str(trimmed);
        true
    }
}

impl Default for UiaAlertLimiter {
    fn default() -> Self {
        Self::new()
    }
}

type UiaClientsAreListeningFn = unsafe extern "system" fn() -> i32;
type UiaHostProviderFromHwndFn =
    unsafe extern "system" fn(hwnd: HWND, pp_provider: *mut *mut c_void) -> i32;
type UiaRaiseNotificationEventFn = unsafe extern "system" fn(
    provider: *mut c_void,
    notification_kind: i32,
    notification_processing: i32,
    display_string: *const u16,
    activity_id: *const u16,
) -> i32;

struct UiaApi {
    clients_are_listening: UiaClientsAreListeningFn,
    host_provider_from_hwnd: UiaHostProviderFromHwndFn,
    raise_notification_event: UiaRaiseNotificationEventFn,
}

static UIA_API: OnceLock<Option<UiaApi>> = OnceLock::new();

fn load_uia_api() -> Option<&'static UiaApi> {
    UIA_API
        .get_or_init(|| {
            let dll_w = to_wide("UIAutomationCore.dll");
            let hmod = unsafe { LoadLibraryExW(dll_w.as_ptr(), 0, LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if hmod == 0 {
                return None;
            }
            unsafe {
                let p_listening =
                    GetProcAddress(hmod, c"UiaClientsAreListening".as_ptr().cast::<u8>());
                let p_host = GetProcAddress(hmod, c"UiaHostProviderFromHwnd".as_ptr().cast::<u8>());
                let p_raise =
                    GetProcAddress(hmod, c"UiaRaiseNotificationEvent".as_ptr().cast::<u8>());
                if p_listening.is_null() || p_host.is_null() || p_raise.is_null() {
                    return None;
                }
                Some(UiaApi {
                    clients_are_listening: std::mem::transmute::<
                        *const c_void,
                        UiaClientsAreListeningFn,
                    >(p_listening),
                    host_provider_from_hwnd: std::mem::transmute::<
                        *const c_void,
                        UiaHostProviderFromHwndFn,
                    >(p_host),
                    raise_notification_event: std::mem::transmute::<
                        *const c_void,
                        UiaRaiseNotificationEventFn,
                    >(p_raise),
                })
            }
        })
        .as_ref()
}

#[repr(C)]
struct ComUnknown {
    vtbl: *const *const c_void,
}

struct ProviderGuard(*mut c_void);

impl Drop for ProviderGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let unk = self.0.cast::<ComUnknown>();
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*(*unk).vtbl.add(2));
                release(self.0);
            }
        }
    }
}

struct BstrGuard(*mut u16);

impl BstrGuard {
    fn new(s: &str) -> Self {
        let wide = to_wide(s);
        let ptr = unsafe { SysAllocString(wide.as_ptr()) };
        Self(ptr)
    }

    fn as_ptr(&self) -> *const u16 {
        if self.0.is_null() {
            null()
        } else {
            self.0.cast_const()
        }
    }
}

impl Drop for BstrGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                SysFreeString(self.0);
            }
        }
    }
}

thread_local! {
    static ALERT_LIMITER: RefCell<UiaAlertLimiter> = RefCell::new(UiaAlertLimiter::new());
}

fn sanitize_notification_text(text: &str) -> String {
    let mut out = String::new();
    let mut char_count = 0usize;
    for ch in text.trim().chars() {
        if char_count >= MAX_ANNOUNCE_CHARS {
            out.push('…');
            break;
        }
        if matches!(ch, '\r' | '\n' | '\t') {
            if !out.ends_with(' ') {
                out.push(' ');
                char_count += 1;
            }
        } else if (ch as u32) >= 0x20 {
            out.push(ch);
            char_count += 1;
        }
    }
    out.trim().to_string()
}

/// スクリーンリーダー等の UI Automation クライアントが待機中の場合のみ、ライブ通知を発行する。
pub(crate) fn announce(hwnd: HWND, text: &str) {
    if hwnd == 0 {
        return;
    }
    let clean = sanitize_notification_text(text);
    if clean.is_empty() {
        return;
    }

    let should_emit = ALERT_LIMITER
        .try_with(|cell| {
            cell.try_borrow_mut()
                .map(|mut lim| lim.should_announce(&clean, Instant::now()))
                .unwrap_or(false)
        })
        .unwrap_or(false);
    if !should_emit {
        return;
    }

    let Some(api) = load_uia_api() else {
        return;
    };
    unsafe {
        if (api.clients_are_listening)() == 0 {
            return;
        }
        let mut raw_provider: *mut c_void = null_mut();
        let hr = (api.host_provider_from_hwnd)(hwnd, &raw mut raw_provider);
        if hr < 0 || raw_provider.is_null() {
            return;
        }
        let _provider = ProviderGuard(raw_provider);
        let msg_bstr = BstrGuard::new(&clean);
        let act_bstr = BstrGuard::new("RobocopyGui.Notify");
        if msg_bstr.as_ptr().is_null() || act_bstr.as_ptr().is_null() {
            return;
        }
        let _ = (api.raise_notification_event)(
            raw_provider,
            NOTIFICATION_KIND_ACTION_COMPLETED,
            NOTIFICATION_PROCESSING_MOST_RECENT,
            msg_bstr.as_ptr(),
            act_bstr.as_ptr(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uia_alert_limiter_enforces_rate_and_dedup() {
        let mut lim =
            UiaAlertLimiter::with_intervals(Duration::from_millis(250), Duration::from_secs(3));
        let t0 = Instant::now();
        assert!(lim.should_announce("テスト実行が完了しました", t0));
        assert!(!lim.should_announce("別のメッセージ", t0 + Duration::from_millis(100)));
        assert!(lim.should_announce("別のメッセージ", t0 + Duration::from_millis(300)));
        assert!(!lim.should_announce("別のメッセージ", t0 + Duration::from_secs(1)));
        assert!(lim.should_announce("別のメッセージ", t0 + Duration::from_secs(4)));
        assert!(!lim.should_announce("   ", t0 + Duration::from_secs(5)));
    }

    #[test]
    fn sanitize_notification_text_strips_controls_and_truncates() {
        assert_eq!(
            sanitize_notification_text("  コピー\r\n完了  "),
            "コピー 完了"
        );
        let long = "あ".repeat(400);
        let s = sanitize_notification_text(&long);
        assert_eq!(s.chars().count(), MAX_ANNOUNCE_CHARS + 1);
        assert!(s.ends_with('…'));
    }
}
