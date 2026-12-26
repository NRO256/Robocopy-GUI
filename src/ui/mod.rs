pub(crate) mod dialogs;
pub(crate) mod menu;
pub(crate) mod theme;
pub(crate) mod uia;
pub(crate) mod window;

use std::ptr::null_mut;

use crate::app::AppState;
use crate::domain::profile::WindowGeometry;
use crate::infra::storage::{PortablePaths, load_and_cleanup_handoff, load_config};
use crate::infra::system::is_process_elevated;
use crate::infra::win32_ffi::*;

use window::{APP_STATE, main_wnd_proc};

pub const WINDOW_CLASS_NAME: &str = "RobocopyGuiMainWindowClass";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 保存済みウィンドウ矩形を接続モニターの作業領域内へ安全にクランプする。
pub(crate) fn clamp_window_rect_to_work_area(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    work: RECT,
    min_w: i32,
    min_h: i32,
) -> (i32, i32, i32, i32) {
    let work_w = (work.right - work.left).max(320);
    let work_h = (work.bottom - work.top).max(240);
    let eff_min_w = min_w.min(work_w);
    let eff_min_h = min_h.min(work_h);
    let clamped_w = w.clamp(eff_min_w, work_w);
    let clamped_h = h.clamp(eff_min_h, work_h);
    let max_x = (work.right - clamped_w).max(work.left);
    let max_y = (work.bottom - clamped_h).max(work.top);
    let clamped_x = x.clamp(work.left, max_x);
    let clamped_y = y.clamp(work.top, max_y);
    (clamped_x, clamped_y, clamped_w, clamped_h)
}

fn resolve_initial_window_bounds(
    geom: &WindowGeometry,
    sys_dpi: u32,
) -> (i32, i32, i32, i32, bool) {
    let default_w = scale_dpi(1020, sys_dpi);
    let default_h = scale_dpi(760, sys_dpi);
    let min_w = scale_dpi(920, sys_dpi);
    let min_h = scale_dpi(680, sys_dpi);

    if let (Some(x), Some(y), Some(w), Some(h)) = (geom.x, geom.y, geom.width, geom.height)
        && w > 0
        && h > 0
    {
        let probe = RECT {
            left: x,
            top: y,
            right: x.saturating_add(w),
            bottom: y.saturating_add(h),
        };
        let mon = unsafe { MonitorFromRect(&raw const probe, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO::default();
        if mon != 0 && unsafe { GetMonitorInfoW(mon, &raw mut mi) } != 0 {
            let (cx, cy, cw, ch) =
                clamp_window_rect_to_work_area(x, y, w, h, mi.rcWork, min_w, min_h);
            return (cx, cy, cw, ch, geom.maximized);
        }
    }

    (
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        default_w,
        default_h,
        geom.maximized,
    )
}

pub fn run_gui(handoff_path: Option<std::path::PathBuf>, is_restarted: bool) -> Result<(), String> {
    let is_handoff = is_restarted || handoff_path.is_some();
    let mutex_name = to_wide("Local\\RobocopyGuiSingleInstanceMutex");
    let h_mutex = unsafe { CreateMutexW(null_mut(), 0, mutex_name.as_ptr()) };
    let _mutex_guard = HandleGuard(h_mutex);

    // 昇格再起動（--handoff）でない通常起動時は既存ウィンドウを前面化する。
    if !is_handoff && h_mutex != 0 && unsafe { GetLastError() == ERROR_ALREADY_EXISTS } {
        let cls = to_wide(WINDOW_CLASS_NAME);
        let existing = unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) };
        if existing != 0 {
            unsafe {
                let popup = GetLastActivePopup(existing);
                let target = if popup != 0 { popup } else { existing };
                if IsIconic(existing) != 0 {
                    ShowWindow(existing, SW_RESTORE);
                }
                SetForegroundWindow(target);
            }
            return Ok(());
        }
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as DWORD,
            dwICC: ICC_STANDARD_CLASSES
                | ICC_LISTVIEW_CLASSES
                | ICC_TAB_CLASSES
                | ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&raw const icc);
    }

    let paths = PortablePaths::resolve();
    let (config, load_warn) = if let Some(hp) = handoff_path.as_deref() {
        if let Some(handoff_cfg) = load_and_cleanup_handoff(hp) {
            (handoff_cfg, None)
        } else {
            load_config(&paths.config_path)
        }
    } else {
        load_config(&paths.config_path)
    };

    let elevated = is_process_elevated();
    let title = if elevated {
        format!("Robocopy-GUI v{APP_VERSION} [管理者]")
    } else {
        format!("Robocopy-GUI v{APP_VERSION}")
    };

    let saved_window = config.window;
    APP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(AppState::new(config, paths, elevated));
    });

    let h_inst = unsafe { GetModuleHandleW(null_mut()) };
    let class_w = to_wide(WINDOW_CLASS_NAME);
    let title_w = to_wide(&title);
    let app_icons = IconPairGuard::load_app_icons();
    let h_icon = if app_icons.large != 0 {
        app_icons.large
    } else {
        unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) }
    };
    let h_icon_sm = if app_icons.small != 0 {
        app_icons.small
    } else {
        unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) }
    };

    let wc = WNDCLASSEXW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: h_inst,
        hIcon: h_icon,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
        lpszClassName: class_w.as_ptr(),
        hIconSm: h_icon_sm,
        ..Default::default()
    };

    if unsafe { RegisterClassExW(&raw const wc) } == 0 {
        return Err("ウィンドウクラスの登録に失敗しました。".to_string());
    }

    let sys_dpi = unsafe { GetDpiForSystem() }.max(96);
    let (init_x, init_y, init_w, init_h, start_maximized) =
        resolve_initial_window_bounds(&saved_window, sys_dpi);

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            init_x,
            init_y,
            init_w,
            init_h,
            0,
            0,
            h_inst,
            null_mut(),
        )
    };

    if hwnd == 0 {
        return Err("メインウィンドウの作成に失敗しました。".to_string());
    }

    apply_rounded_corners(hwnd);
    // アイコンは WM_CREATE 内で UiHandles が DPI に応じて設定・保持するため、ここでは二重設定しない。
    drop(app_icons);

    unsafe {
        ShowWindow(
            hwnd,
            if start_maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOW
            },
        );
        UpdateWindow(hwnd);
    }

    if let Some(warn) = load_warn {
        dialogs::show_warning_box(hwnd, "設定読み込みの注意", &warn);
    }

    let mut msg = MSG::default();
    loop {
        let gm = unsafe { GetMessageW(&raw mut msg, 0, 0, 0) };
        if gm <= 0 {
            break;
        }
        if msg.message == WM_KEYDOWN
            && unsafe { IsWindowEnabled(hwnd) } != 0
            && unsafe { GetKeyState(VK_CONTROL) } < 0
            && unsafe { GetKeyState(VK_MENU) } >= 0
        {
            let no_shift = unsafe { GetKeyState(VK_SHIFT) } >= 0;
            if msg.wParam == VK_TAB {
                let forward = usize::from(no_shift);
                unsafe {
                    PostMessageW(hwnd, window::WM_APP_CYCLE_TAB, forward, 0);
                }
                continue;
            }
            if no_shift {
                match msg.wParam {
                    w if w == b'A' as WPARAM => {
                        let focused = unsafe { GetFocus() };
                        if get_window_class_name(focused).eq_ignore_ascii_case("Edit") {
                            unsafe {
                                SendMessageW(focused, EM_SETSEL, 0, -1);
                            }
                            continue;
                        }
                    }
                    w if w == b'S' as WPARAM => {
                        unsafe {
                            PostMessageW(hwnd, WM_COMMAND, menu::IDM_FILE_SAVE as WPARAM, 0);
                        }
                        continue;
                    }
                    w if w == b'E' as WPARAM => {
                        unsafe {
                            PostMessageW(hwnd, WM_COMMAND, menu::IDM_FILE_EXPORT_BAT as WPARAM, 0);
                        }
                        continue;
                    }
                    w if (b'1' as WPARAM..=b'3' as WPARAM).contains(&w) => {
                        let tab_idx = w - (b'1' as WPARAM);
                        unsafe {
                            PostMessageW(hwnd, window::WM_APP_SWITCH_TAB, tab_idx, 0);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
        }
        if msg.message == WM_KEYDOWN || msg.message == WM_CHAR {
            let target = if msg.message == WM_KEYDOWN {
                unsafe { GetFocus() }
            } else {
                msg.hwnd
            };
            if is_multiline_readonly_edit(target) {
                let ctrl_down = unsafe { GetKeyState(VK_CONTROL) } < 0;
                let alt_down = unsafe { GetKeyState(VK_MENU) } < 0;
                let shift_down = unsafe { GetKeyState(VK_SHIFT) } < 0;
                match classify_multiline_readonly_edit_key(
                    msg.message,
                    msg.wParam,
                    ctrl_down,
                    alt_down,
                    shift_down,
                ) {
                    MultilineReadOnlyEditAction::CycleFocus { backward } => {
                        let next = unsafe {
                            GetNextDlgTabItem(hwnd, target, if backward { TRUE } else { FALSE })
                        };
                        if next != 0 && next != target {
                            unsafe {
                                SetFocus(next);
                            }
                        }
                        continue;
                    }
                    MultilineReadOnlyEditAction::Consume => continue,
                    MultilineReadOnlyEditAction::None => {}
                }
            }
        }
        if unsafe { IsDialogMessageW(hwnd, &raw const msg) } == 0 {
            unsafe {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    }

    Ok(())
}

/// 致命的エラー時のシンプルなメッセージボックス表示。
pub fn show_fatal_error(title: &str, message: &str) {
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(0, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MultilineReadOnlyEditAction {
    None,
    CycleFocus { backward: bool },
    Consume,
}

fn classify_multiline_readonly_edit_key(
    message: UINT,
    wparam: WPARAM,
    ctrl_down: bool,
    alt_down: bool,
    shift_down: bool,
) -> MultilineReadOnlyEditAction {
    if message == WM_KEYDOWN && !ctrl_down && !alt_down {
        if wparam == VK_TAB {
            return MultilineReadOnlyEditAction::CycleFocus {
                backward: shift_down,
            };
        }
        if wparam == VK_ESCAPE {
            return MultilineReadOnlyEditAction::Consume;
        }
    } else if message == WM_CHAR && (wparam == VK_TAB || wparam == VK_ESCAPE) {
        return MultilineReadOnlyEditAction::Consume;
    }
    MultilineReadOnlyEditAction::None
}

fn is_multiline_readonly_edit(ctrl: HWND) -> bool {
    if ctrl == 0 || !get_window_class_name(ctrl).eq_ignore_ascii_case("Edit") {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(ctrl, GWL_STYLE) } as DWORD;
    (style & (ES_MULTILINE | ES_READONLY)) == (ES_MULTILINE | ES_READONLY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_readonly_edit_tab_moves_focus_forward_and_backward() {
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_KEYDOWN, VK_TAB, false, false, false),
            MultilineReadOnlyEditAction::CycleFocus { backward: false }
        );
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_KEYDOWN, VK_TAB, false, false, true),
            MultilineReadOnlyEditAction::CycleFocus { backward: true }
        );
    }

    #[test]
    fn multiline_readonly_edit_ctrl_tab_is_not_intercepted() {
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_KEYDOWN, VK_TAB, true, false, false),
            MultilineReadOnlyEditAction::None
        );
    }

    #[test]
    fn multiline_readonly_edit_escape_and_chars_are_consumed() {
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_KEYDOWN, VK_ESCAPE, false, false, false),
            MultilineReadOnlyEditAction::Consume
        );
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_CHAR, VK_TAB, false, false, false),
            MultilineReadOnlyEditAction::Consume
        );
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_CHAR, VK_ESCAPE, false, false, false),
            MultilineReadOnlyEditAction::Consume
        );
        assert_eq!(
            classify_multiline_readonly_edit_key(WM_KEYDOWN, b'A' as WPARAM, false, false, false),
            MultilineReadOnlyEditAction::None
        );
    }

    #[test]
    fn clamp_window_rect_keeps_window_within_work_area_and_minimum_size() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(
            clamp_window_rect_to_work_area(-500, -300, 1020, 760, work, 920, 680),
            (0, 0, 1020, 760)
        );
        assert_eq!(
            clamp_window_rect_to_work_area(1800, 900, 1020, 760, work, 920, 680),
            (900, 280, 1020, 760)
        );
        assert_eq!(
            clamp_window_rect_to_work_area(100, 100, 300, 200, work, 920, 680),
            (100, 100, 920, 680)
        );
        // 狭小ワークエリアでもパニックしないこと
        let tiny = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        assert_eq!(
            clamp_window_rect_to_work_area(50, 50, 1200, 900, tiny, 920, 680),
            (0, 0, 800, 600)
        );
    }
}
