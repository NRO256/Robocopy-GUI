use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver};

use crate::app::{AppState, RunPhase};
use crate::domain::command::{
    append_exclusion_token, build_bat_script, has_exclusion_token, toggle_exclusion_token,
};
use crate::domain::profile::{BackupPrivilegeMode, BackupProfile, CopyMode};
use crate::domain::queue::ExecutionPlan;
use crate::domain::validator::{FocusField, validate_execution_plan};
use crate::infra::storage::{
    export_bat_file, reject_if_elevated_reparse, save_config, write_handoff_config,
};
use crate::infra::system::{
    Win32PathInspector, describe_paths_status, detect_mapped_drives, execute_system_shutdown,
    is_unc_path, open_folder_or_parent_in_explorer, restart_as_admin,
};
use crate::infra::win32_ffi::*;

use super::dialogs::{
    ShutdownDialogOutcome, confirm_pre_execution, confirm_yes_no, pick_folder, pick_save_bat_path,
    prompt_preset_name, show_about_dialog, show_error_box, show_exit_code_help, show_info_box,
    show_shutdown_countdown_dialog, show_warning_box,
};
use super::menu::*;
use super::theme::ThemeFonts;

mod actions;
mod events;
mod layout;
mod sync;

use actions::*;
use events::*;
use layout::*;
use sync::*;

pub const WM_APP_RUNNER_EVENT: UINT = WM_APP + 1;
pub const WM_APP_SWITCH_TAB: UINT = WM_APP + 2;
pub const WM_APP_CYCLE_TAB: UINT = WM_APP + 3;
pub const WM_APP_PATH_STATUS: UINT = WM_APP + 4;
const TIMER_ID_STATUS: usize = 1;
const TIMER_ID_CLOSE_WAIT: usize = 2;
const TIMER_ID_PATH_CHECK: usize = 3;
const MAX_GUI_LOG_LINES: i32 = 2000;
const MAX_GUI_LOG_CHARS: u32 = 1_048_576;
const MAX_DROPPED_FILES: u32 = 64;

thread_local! {
    pub static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static UI_HANDLES: RefCell<Option<UiHandles>> = const { RefCell::new(None) };
    static IN_PANIC_DIALOG: Cell<bool> = const { Cell::new(false) };
    static PANIC_DIALOG_SHOWN: Cell<bool> = const { Cell::new(false) };
}

fn with_ui<R>(f: impl FnOnce(&UiHandles) -> R) -> Option<R> {
    UI_HANDLES.with(|cell| cell.try_borrow().ok().and_then(|g| g.as_ref().map(f)))
}

fn with_ui_mut<R>(f: impl FnOnce(&mut UiHandles) -> R) -> Option<R> {
    UI_HANDLES.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut g| g.as_mut().map(f))
    })
}

fn with_state<R>(f: impl FnOnce(&AppState) -> R) -> Option<R> {
    APP_STATE.with(|cell| cell.try_borrow().ok().and_then(|g| g.as_ref().map(f)))
}

fn with_state_mut<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP_STATE.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut g| g.as_mut().map(f))
    })
}

fn with_ui_and_state<R>(f: impl FnOnce(&UiHandles, &AppState) -> R) -> Option<R> {
    with_ui(|h| with_state(|s| f(h, s))).flatten()
}

fn with_ui_and_state_mut<R>(f: impl FnOnce(&mut UiHandles, &mut AppState) -> R) -> Option<R> {
    with_ui_mut(|h| with_state_mut(|s| f(h, s))).flatten()
}

// コントロールID定義
const IDC_COMBO_PRESET: usize = 2001;
const IDC_BTN_PRESET_NEW: usize = 2002;
const IDC_BTN_PRESET_SAVE: usize = 2003;
const IDC_BTN_PRESET_DEL: usize = 2004;
const IDC_EDIT_SRC: usize = 2005;
const IDC_BTN_BROWSE_SRC: usize = 2006;
const IDC_EDIT_DST: usize = 2007;
const IDC_BTN_BROWSE_DST: usize = 2008;
const IDC_BTN_SWAP: usize = 2009;
const IDC_TAB_MAIN: usize = 2010;
const IDC_EDIT_JOB_NAME: usize = 2011;
const IDC_BTN_OPEN_SRC: usize = 2012;
const IDC_BTN_OPEN_DST: usize = 2013;

// Tab 0: 基本・除外設定
const IDC_RADIO_MODE_E: usize = 2101;
const IDC_RADIO_MODE_S: usize = 2102;
const IDC_RADIO_MODE_MIR: usize = 2103;
const IDC_RADIO_MODE_MOVE: usize = 2104;
const IDC_CHK_XJ: usize = 2105;
const IDC_CHK_FFT: usize = 2106;
const IDC_CHK_Z: usize = 2107;
const IDC_COMBO_BACKUP_PRIV: usize = 2108;
const IDC_CHK_SEC: usize = 2109;
const IDC_EDIT_XD: usize = 2110;
const IDC_BTN_XD_BROWSE: usize = 2111;
const IDC_BTN_XD_GIT: usize = 2112;
const IDC_BTN_XD_NODE: usize = 2113;
const IDC_BTN_XD_TARGET: usize = 2114;
const IDC_BTN_XD_RECYCLE: usize = 2115;
const IDC_EDIT_XF: usize = 2116;
const IDC_BTN_XF_TMP: usize = 2117;
const IDC_BTN_XF_BAK: usize = 2118;
const IDC_BTN_XF_THUMBS: usize = 2119;
const IDC_CHK_XA_H: usize = 2120;
const IDC_CHK_XA_S: usize = 2121;
const IDC_CHK_MT: usize = 2122;
const IDC_EDIT_MT: usize = 2123;
const IDC_EDIT_RETRY: usize = 2124;
const IDC_EDIT_WAIT: usize = 2125;
const IDC_CHK_AUTOLOG: usize = 2126;
const IDC_CHK_NP: usize = 2127;
const IDC_CHK_VERBOSE: usize = 2128;
const IDC_EDIT_EXTRA_ARGS: usize = 2129;
const IDC_BTN_FORM_Q_ADD: usize = 2130;
const IDC_BTN_FORM_Q_UPDATE: usize = 2131;

// Tab 1: バックアップキュー
const IDC_LV_QUEUE: usize = 2201;
const IDC_BTN_Q_NEW: usize = 2202;
const IDC_BTN_Q_EDIT: usize = 2203;
const IDC_BTN_Q_DUP: usize = 2204;
const IDC_BTN_Q_UP: usize = 2205;
const IDC_BTN_Q_DOWN: usize = 2206;
const IDC_BTN_Q_DEL: usize = 2207;
const IDC_CHK_Q_CONTINUE: usize = 2208;
const IDC_BTN_Q_CLEAR: usize = 2209;
const IDC_BTN_Q_TOGGLE_ALL: usize = 2210;

// キュー右クリックメニュー
const IDM_Q_EDIT: u32 = 3101;
const IDM_Q_RUN: u32 = 3102;
const IDM_Q_DRY: u32 = 3103;
const IDM_Q_UP: u32 = 3104;
const IDM_Q_DOWN: u32 = 3105;
const IDM_Q_DEL: u32 = 3106;
const IDM_Q_CLEAR: u32 = 3107;

// Tab 2: 実行ログ
const IDC_EDIT_LOG: usize = 2301;
const IDC_BTN_LOG_CLEAR: usize = 2302;
const IDC_BTN_LOG_COPY: usize = 2303;
const IDC_BTN_LOG_OPEN_DIR: usize = 2304;

// 下部アクション領域
const IDC_EDIT_PREVIEW: usize = 2401;
const IDC_BTN_COPY_CMD: usize = 2402;
const IDC_BTN_EXPORT_BAT: usize = 2403;
const IDC_CHK_SHUTDOWN: usize = 2404;
const IDC_BTN_RUN_SINGLE_DRY: usize = 2405;
const IDC_BTN_RUN_SINGLE: usize = 2406;
const IDC_BTN_RUN_Q_DRY: usize = 2407;
const IDC_BTN_RUN_Q: usize = 2408;
const IDC_BTN_STOP: usize = 2409;

struct UiHandles {
    menus: MenuHandles,
    fonts: ThemeFonts,
    app_icons: IconPairGuard,
    active_tab: usize,
    _tooltip: HWND,
    mode_is_destructive: Cell<bool>,
    path_info_is_warn: Cell<bool>,
    path_info_is_ok: Cell<bool>,
    path_check_gen: Cell<u64>,
    pending_paths: RefCell<(String, String)>,
    path_check_rx: RefCell<Option<Receiver<(u64, String, bool)>>>,

    // 上部
    lbl_preset: HWND,
    combo_preset: HWND,
    btn_preset_new: HWND,
    btn_preset_save: HWND,
    btn_preset_del: HWND,
    lbl_job_name: HWND,
    edit_job_name: HWND,
    grp_paths: HWND,
    lbl_src: HWND,
    edit_src: HWND,
    btn_browse_src: HWND,
    btn_open_src: HWND,
    lbl_dst: HWND,
    edit_dst: HWND,
    btn_browse_dst: HWND,
    btn_open_dst: HWND,
    btn_swap: HWND,
    lbl_path_info: HWND,
    tab_main: HWND,

    // Tab 0
    grp_mode: HWND,
    radio_e: HWND,
    radio_s: HWND,
    radio_mir: HWND,
    radio_move: HWND,
    lbl_mode_warn: HWND,
    grp_aux: HWND,
    chk_xj: HWND,
    chk_fft: HWND,
    chk_z: HWND,
    lbl_priv: HWND,
    combo_priv: HWND,
    chk_sec: HWND,
    grp_excl: HWND,
    lbl_xd: HWND,
    edit_xd: HWND,
    btn_xd_browse: HWND,
    btn_xd_git: HWND,
    btn_xd_node: HWND,
    btn_xd_target: HWND,
    btn_xd_recycle: HWND,
    lbl_xf: HWND,
    edit_xf: HWND,
    btn_xf_tmp: HWND,
    btn_xf_bak: HWND,
    btn_xf_thumbs: HWND,
    lbl_xa: HWND,
    chk_xa_h: HWND,
    chk_xa_s: HWND,
    chk_mt: HWND,
    edit_mt: HWND,
    lbl_mt_hint: HWND,
    lbl_retry: HWND,
    edit_retry: HWND,
    lbl_wait: HWND,
    edit_wait: HWND,
    chk_autolog: HWND,
    chk_np: HWND,
    chk_verbose: HWND,
    lbl_extra: HWND,
    edit_extra: HWND,
    btn_form_q_add: HWND,
    btn_form_q_update: HWND,

    // Tab 1
    lv_queue: HWND,
    btn_q_edit: HWND,
    btn_q_dup: HWND,
    btn_q_up: HWND,
    btn_q_down: HWND,
    btn_q_del: HWND,
    btn_q_clear: HWND,
    btn_q_toggle_all: HWND,
    btn_q_new: HWND,
    chk_q_continue: HWND,

    // Tab 2
    edit_log: HWND,
    btn_log_copy: HWND,
    btn_log_open_dir: HWND,
    btn_log_clear: HWND,

    // 下部
    lbl_preview: HWND,
    edit_preview: HWND,
    btn_copy_cmd: HWND,
    btn_export_bat: HWND,
    chk_shutdown: HWND,
    btn_single_dry: HWND,
    btn_single_run: HWND,
    btn_q_dry: HWND,
    btn_q_run: HWND,
    btn_stop: HWND,
    lbl_status: HWND,
    prog_bar: HWND,
}

impl UiHandles {
    fn tab0_controls(&self) -> [HWND; 43] {
        [
            self.grp_mode,
            self.radio_e,
            self.radio_s,
            self.radio_mir,
            self.radio_move,
            self.lbl_mode_warn,
            self.grp_aux,
            self.chk_xj,
            self.chk_fft,
            self.chk_z,
            self.lbl_priv,
            self.combo_priv,
            self.chk_sec,
            self.grp_excl,
            self.lbl_xd,
            self.edit_xd,
            self.btn_xd_browse,
            self.btn_xd_git,
            self.btn_xd_node,
            self.btn_xd_target,
            self.btn_xd_recycle,
            self.lbl_xf,
            self.edit_xf,
            self.btn_xf_tmp,
            self.btn_xf_bak,
            self.btn_xf_thumbs,
            self.lbl_xa,
            self.chk_xa_h,
            self.chk_xa_s,
            self.chk_mt,
            self.edit_mt,
            self.lbl_mt_hint,
            self.lbl_retry,
            self.edit_retry,
            self.lbl_wait,
            self.edit_wait,
            self.chk_autolog,
            self.chk_np,
            self.chk_verbose,
            self.lbl_extra,
            self.edit_extra,
            self.btn_form_q_add,
            self.btn_form_q_update,
        ]
    }

    fn tab1_controls(&self) -> [HWND; 10] {
        [
            self.lv_queue,
            self.btn_q_edit,
            self.btn_q_dup,
            self.btn_q_up,
            self.btn_q_down,
            self.btn_q_del,
            self.btn_q_clear,
            self.btn_q_toggle_all,
            self.btn_q_new,
            self.chk_q_continue,
        ]
    }

    fn tab2_controls(&self) -> [HWND; 4] {
        [
            self.edit_log,
            self.btn_log_copy,
            self.btn_log_open_dir,
            self.btn_log_clear,
        ]
    }

    fn is_tab_interior_bg(&self, ctrl: HWND) -> bool {
        [
            self.grp_mode,
            self.radio_e,
            self.radio_s,
            self.radio_mir,
            self.radio_move,
            self.lbl_mode_warn,
            self.grp_aux,
            self.chk_xj,
            self.chk_fft,
            self.chk_z,
            self.lbl_priv,
            self.chk_sec,
            self.grp_excl,
            self.lbl_xd,
            self.btn_xd_browse,
            self.btn_xd_git,
            self.btn_xd_node,
            self.btn_xd_target,
            self.btn_xd_recycle,
            self.lbl_xf,
            self.btn_xf_tmp,
            self.btn_xf_bak,
            self.btn_xf_thumbs,
            self.lbl_xa,
            self.chk_xa_h,
            self.chk_xa_s,
            self.chk_mt,
            self.lbl_mt_hint,
            self.lbl_retry,
            self.lbl_wait,
            self.chk_autolog,
            self.chk_np,
            self.chk_verbose,
            self.lbl_extra,
            self.btn_form_q_add,
            self.btn_form_q_update,
            self.chk_q_continue,
            self.btn_q_edit,
            self.btn_q_dup,
            self.btn_q_up,
            self.btn_q_down,
            self.btn_q_del,
            self.btn_q_clear,
            self.btn_q_toggle_all,
            self.btn_q_new,
            self.btn_log_copy,
            self.btn_log_open_dir,
            self.btn_log_clear,
        ]
        .contains(&ctrl)
    }

    fn all_input_and_action_controls(&self) -> [HWND; 43] {
        [
            self.combo_preset,
            self.btn_preset_new,
            self.btn_preset_save,
            self.btn_preset_del,
            self.edit_job_name,
            self.edit_src,
            self.btn_browse_src,
            self.edit_dst,
            self.btn_browse_dst,
            self.btn_swap,
            self.radio_e,
            self.radio_s,
            self.radio_mir,
            self.radio_move,
            self.chk_xj,
            self.chk_fft,
            self.chk_z,
            self.combo_priv,
            self.chk_sec,
            self.edit_xd,
            self.btn_xd_browse,
            self.btn_xd_git,
            self.btn_xd_node,
            self.btn_xd_target,
            self.btn_xd_recycle,
            self.edit_xf,
            self.btn_xf_tmp,
            self.btn_xf_bak,
            self.btn_xf_thumbs,
            self.chk_xa_h,
            self.chk_xa_s,
            self.chk_mt,
            self.edit_mt,
            self.edit_retry,
            self.edit_wait,
            self.chk_autolog,
            self.chk_np,
            self.chk_verbose,
            self.edit_extra,
            self.btn_form_q_add,
            self.btn_form_q_update,
            self.lv_queue,
            self.btn_q_new,
        ]
    }
}

pub unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| unsafe {
        main_wnd_proc_inner(hwnd, msg, wparam, lparam)
    }));
    match res {
        Ok(val) => val,
        Err(payload) => {
            let detail = if let Some(s) = payload.downcast_ref::<&str>() {
                *s
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.as_str()
            } else {
                "詳細不明"
            };
            let skip_dialog = matches!(
                msg,
                WM_PAINT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT
            ) || IN_PANIC_DIALOG.get()
                || PANIC_DIALOG_SHOWN.get();
            if !skip_dialog {
                IN_PANIC_DIALOG.set(true);
                PANIC_DIALOG_SHOWN.set(true);
                show_error_box(
                    hwnd,
                    "内部エラー",
                    &format!("予期しないパニックが発生しましたが継続保護しました:\n{detail}"),
                );
                IN_PANIC_DIALOG.set(false);
            }
            0
        }
    }
}

unsafe fn main_wnd_proc_inner(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let h_inst = unsafe { GetModuleHandleW(null_mut()) };
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let is_elevated = APP_STATE.with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| s.is_elevated))
                    .unwrap_or(false)
            });

            let menus = build_main_menu(hwnd, is_elevated);
            let fonts = ThemeFonts::for_dpi(dpi);

            let tt_cls = to_wide("tooltips_class32");
            let h_tooltip = unsafe {
                CreateWindowExW(
                    0,
                    tt_cls.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    hwnd,
                    0,
                    h_inst,
                    null_mut(),
                )
            };
            if h_tooltip != 0 {
                unsafe {
                    SendMessageW(
                        h_tooltip,
                        TTM_SETMAXTIPWIDTH,
                        0,
                        scale_dpi(360, dpi) as LPARAM,
                    );
                }
            }

            let tab_main = create_ctrl(
                "SysTabControl32",
                "",
                WS_TABSTOP,
                0,
                IDC_TAB_MAIN,
                hwnd,
                h_inst,
            );
            for (idx, label) in ["基本・除外設定", "バックアップキュー", "実行ログ"]
                .iter()
                .enumerate()
            {
                let mut w = to_wide(label);
                let item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: w.as_mut_ptr(),
                    ..Default::default()
                };
                unsafe {
                    SendMessageW(tab_main, TCM_INSERTITEMW, idx, (&raw const item) as LPARAM);
                }
            }

            let combo_priv = create_ctrl(
                "COMBOBOX",
                "",
                CBS_DROPDOWNLIST | WS_TABSTOP | WS_VSCROLL,
                0,
                IDC_COMBO_BACKUP_PRIV,
                hwnd,
                h_inst,
            );
            for mode in [
                BackupPrivilegeMode::None,
                BackupPrivilegeMode::RestartableFallback,
                BackupPrivilegeMode::BackupOnly,
            ] {
                let w = to_wide(mode.label());
                unsafe {
                    SendMessageW(combo_priv, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
                }
            }

            let lv_queue = create_ctrl(
                "SysListView32",
                "",
                LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | WS_BORDER | WS_TABSTOP,
                WS_EX_CLIENTEDGE,
                IDC_LV_QUEUE,
                hwnd,
                h_inst,
            );
            init_queue_listview(lv_queue, dpi);

            let prog_bar = create_ctrl("msctls_progress32", "", PBS_SMOOTH, 0, 0, hwnd, h_inst);
            unsafe {
                SendMessageW(prog_bar, PBM_SETRANGE32, 0, 100);
                SendMessageW(prog_bar, PBM_SETPOS, 0, 0);
            }

            let handles = UiHandles {
                menus,
                fonts,
                app_icons: IconPairGuard::load_app_icons_for_dpi(dpi),
                active_tab: 0,
                _tooltip: h_tooltip,
                mode_is_destructive: Cell::new(false),
                path_info_is_warn: Cell::new(false),
                path_info_is_ok: Cell::new(false),
                path_check_gen: Cell::new(0),
                pending_paths: RefCell::new((String::new(), String::new())),
                path_check_rx: RefCell::new(None),
                lbl_preset: create_ctrl("STATIC", "プリセット(&P):", SS_LEFT, 0, 0, hwnd, h_inst),
                combo_preset: create_ctrl(
                    "COMBOBOX",
                    "",
                    CBS_DROPDOWNLIST | WS_TABSTOP | WS_VSCROLL,
                    0,
                    IDC_COMBO_PRESET,
                    hwnd,
                    h_inst,
                ),
                btn_preset_new: create_ctrl(
                    "BUTTON",
                    "新規保存(&N)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_PRESET_NEW,
                    hwnd,
                    h_inst,
                ),
                btn_preset_save: create_ctrl(
                    "BUTTON",
                    "上書き保存(&M)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_PRESET_SAVE,
                    hwnd,
                    h_inst,
                ),
                btn_preset_del: create_ctrl(
                    "BUTTON",
                    "削除(&X)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_PRESET_DEL,
                    hwnd,
                    h_inst,
                ),
                lbl_job_name: create_ctrl("STATIC", "ジョブ名(&J):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_job_name: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_JOB_NAME,
                    hwnd,
                    h_inst,
                ),
                grp_paths: create_ctrl("BUTTON", "フォルダ指定", BS_GROUPBOX, 0, 0, hwnd, h_inst),
                lbl_src: create_ctrl("STATIC", "コピー元(&S):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_src: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_SRC,
                    hwnd,
                    h_inst,
                ),
                btn_browse_src: create_ctrl(
                    "BUTTON",
                    "参照...(&1)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_BROWSE_SRC,
                    hwnd,
                    h_inst,
                ),
                btn_open_src: create_ctrl(
                    "BUTTON",
                    "開く(&O)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_OPEN_SRC,
                    hwnd,
                    h_inst,
                ),
                lbl_dst: create_ctrl("STATIC", "コピー先(&D):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_dst: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_DST,
                    hwnd,
                    h_inst,
                ),
                btn_browse_dst: create_ctrl(
                    "BUTTON",
                    "参照...(&2)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_BROWSE_DST,
                    hwnd,
                    h_inst,
                ),
                btn_open_dst: create_ctrl(
                    "BUTTON",
                    "開く(&K)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_OPEN_DST,
                    hwnd,
                    h_inst,
                ),
                btn_swap: create_ctrl(
                    "BUTTON",
                    "入れ替え(&W)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_SWAP,
                    hwnd,
                    h_inst,
                ),
                lbl_path_info: create_ctrl("STATIC", "", SS_LEFT | SS_NOPREFIX, 0, 0, hwnd, h_inst),
                tab_main,

                grp_mode: create_ctrl("BUTTON", "コピーモード", BS_GROUPBOX, 0, 0, hwnd, h_inst),
                radio_e: create_ctrl(
                    "BUTTON",
                    "差分コピー: 空フォルダ含む (/E)",
                    BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP,
                    0,
                    IDC_RADIO_MODE_E,
                    hwnd,
                    h_inst,
                ),
                radio_s: create_ctrl(
                    "BUTTON",
                    "差分コピー: 空フォルダ除外 (/S)",
                    BS_AUTORADIOBUTTON | WS_TABSTOP,
                    0,
                    IDC_RADIO_MODE_S,
                    hwnd,
                    h_inst,
                ),
                radio_mir: create_ctrl(
                    "BUTTON",
                    "ミラーリング: 先の余分を削除 (/MIR)",
                    BS_AUTORADIOBUTTON | WS_TABSTOP,
                    0,
                    IDC_RADIO_MODE_MIR,
                    hwnd,
                    h_inst,
                ),
                radio_move: create_ctrl(
                    "BUTTON",
                    "移動: コピー後に元を削除 (/MOVE)",
                    BS_AUTORADIOBUTTON | WS_TABSTOP,
                    0,
                    IDC_RADIO_MODE_MOVE,
                    hwnd,
                    h_inst,
                ),
                lbl_mode_warn: create_ctrl(
                    "STATIC",
                    "",
                    SS_LEFT | SS_NOPREFIX | WS_GROUP,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),

                grp_aux: create_ctrl(
                    "BUTTON",
                    "補助・権限オプション",
                    BS_GROUPBOX | WS_GROUP,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                chk_xj: create_ctrl(
                    "BUTTON",
                    "ジャンクション・リンク除外 (/XJ)",
                    BS_AUTOCHECKBOX | WS_GROUP | WS_TABSTOP,
                    0,
                    IDC_CHK_XJ,
                    hwnd,
                    h_inst,
                ),
                chk_fft: create_ctrl(
                    "BUTTON",
                    "NAS/FAT 2秒比較 (/FFT)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_FFT,
                    hwnd,
                    h_inst,
                ),
                chk_z: create_ctrl(
                    "BUTTON",
                    "再開可能モード (/Z)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_Z,
                    hwnd,
                    h_inst,
                ),
                lbl_priv: create_ctrl("STATIC", "権限モード:", SS_LEFT, 0, 0, hwnd, h_inst),
                combo_priv,
                chk_sec: create_ctrl(
                    "BUTTON",
                    "セキュリティ属性もコピー (/SEC)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_SEC,
                    hwnd,
                    h_inst,
                ),

                grp_excl: create_ctrl(
                    "BUTTON",
                    "除外・パフォーマンス・ログ設定",
                    BS_GROUPBOX,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                lbl_xd: create_ctrl(
                    "STATIC",
                    "除外フォルダ(/XD ;区切):",
                    SS_LEFT,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                edit_xd: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_XD,
                    hwnd,
                    h_inst,
                ),
                btn_xd_browse: create_ctrl(
                    "BUTTON",
                    "追加...",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XD_BROWSE,
                    hwnd,
                    h_inst,
                ),
                btn_xd_git: create_ctrl(
                    "BUTTON",
                    "+.git",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XD_GIT,
                    hwnd,
                    h_inst,
                ),
                btn_xd_node: create_ctrl(
                    "BUTTON",
                    "+node_modules",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XD_NODE,
                    hwnd,
                    h_inst,
                ),
                btn_xd_target: create_ctrl(
                    "BUTTON",
                    "+target",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XD_TARGET,
                    hwnd,
                    h_inst,
                ),
                btn_xd_recycle: create_ctrl(
                    "BUTTON",
                    "+$RECYCLE.BIN",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XD_RECYCLE,
                    hwnd,
                    h_inst,
                ),
                lbl_xf: create_ctrl("STATIC", "除外ファイル(/XF):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_xf: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_XF,
                    hwnd,
                    h_inst,
                ),
                btn_xf_tmp: create_ctrl(
                    "BUTTON",
                    "+*.tmp",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XF_TMP,
                    hwnd,
                    h_inst,
                ),
                btn_xf_bak: create_ctrl(
                    "BUTTON",
                    "+*.bak",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XF_BAK,
                    hwnd,
                    h_inst,
                ),
                btn_xf_thumbs: create_ctrl(
                    "BUTTON",
                    "+Thumbs.db",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_XF_THUMBS,
                    hwnd,
                    h_inst,
                ),
                lbl_xa: create_ctrl("STATIC", "除外属性(/XA):", SS_LEFT, 0, 0, hwnd, h_inst),
                chk_xa_h: create_ctrl(
                    "BUTTON",
                    "隠しファイル(H)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_XA_H,
                    hwnd,
                    h_inst,
                ),
                chk_xa_s: create_ctrl(
                    "BUTTON",
                    "システム(S)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_XA_S,
                    hwnd,
                    h_inst,
                ),
                chk_mt: create_ctrl(
                    "BUTTON",
                    "マルチスレッド(/MT):",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_MT,
                    hwnd,
                    h_inst,
                ),
                edit_mt: create_ctrl(
                    "EDIT",
                    "8",
                    ES_NUMBER | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_MT,
                    hwnd,
                    h_inst,
                ),
                lbl_mt_hint: create_ctrl(
                    "STATIC",
                    "目安: 外付HDD/NASは1〜8推奨、SSD間は8〜16推奨",
                    SS_LEFT,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                lbl_retry: create_ctrl("STATIC", "リトライ(/R):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_retry: create_ctrl(
                    "EDIT",
                    "3",
                    ES_NUMBER | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_RETRY,
                    hwnd,
                    h_inst,
                ),
                lbl_wait: create_ctrl("STATIC", "待機(/W):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_wait: create_ctrl(
                    "EDIT",
                    "5",
                    ES_NUMBER | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_WAIT,
                    hwnd,
                    h_inst,
                ),
                chk_autolog: create_ctrl(
                    "BUTTON",
                    "logs/へ自動保存",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_AUTOLOG,
                    hwnd,
                    h_inst,
                ),
                chk_np: create_ctrl(
                    "BUTTON",
                    "進捗%抑止 (/NP)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_NP,
                    hwnd,
                    h_inst,
                ),
                chk_verbose: create_ctrl(
                    "BUTTON",
                    "スキップ詳細 (/V)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_VERBOSE,
                    hwnd,
                    h_inst,
                ),
                lbl_extra: create_ctrl(
                    "STATIC",
                    "追加引数(&O /REG禁止):",
                    SS_LEFT,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                edit_extra: create_ctrl(
                    "EDIT",
                    "",
                    ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_EXTRA_ARGS,
                    hwnd,
                    h_inst,
                ),
                btn_form_q_add: create_ctrl(
                    "BUTTON",
                    "キューへ追加(&A)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_FORM_Q_ADD,
                    hwnd,
                    h_inst,
                ),
                btn_form_q_update: create_ctrl(
                    "BUTTON",
                    "編集中ジョブを更新(&J)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_FORM_Q_UPDATE,
                    hwnd,
                    h_inst,
                ),

                lv_queue,
                btn_q_edit: create_ctrl(
                    "BUTTON",
                    "フォームへ読込(&E)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_EDIT,
                    hwnd,
                    h_inst,
                ),
                btn_q_dup: create_ctrl(
                    "BUTTON",
                    "複製(&P)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_DUP,
                    hwnd,
                    h_inst,
                ),
                btn_q_up: create_ctrl(
                    "BUTTON",
                    "↑ 上へ(&U)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_UP,
                    hwnd,
                    h_inst,
                ),
                btn_q_down: create_ctrl(
                    "BUTTON",
                    "↓ 下へ(&D)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_DOWN,
                    hwnd,
                    h_inst,
                ),
                btn_q_del: create_ctrl(
                    "BUTTON",
                    "削除(&X)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_DEL,
                    hwnd,
                    h_inst,
                ),
                btn_q_clear: create_ctrl(
                    "BUTTON",
                    "全消去(&C)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_CLEAR,
                    hwnd,
                    h_inst,
                ),
                btn_q_toggle_all: create_ctrl(
                    "BUTTON",
                    "全選択/解除(&A)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_TOGGLE_ALL,
                    hwnd,
                    h_inst,
                ),
                btn_q_new: create_ctrl(
                    "BUTTON",
                    "現在の設定を追加(&Q)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_Q_NEW,
                    hwnd,
                    h_inst,
                ),
                chk_q_continue: create_ctrl(
                    "BUTTON",
                    "途中ジョブでエラーが発生しても残りのキューを続行する",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_Q_CONTINUE,
                    hwnd,
                    h_inst,
                ),

                edit_log: create_ctrl(
                    "EDIT",
                    "",
                    ES_MULTILINE
                        | ES_READONLY
                        | ES_AUTOVSCROLL
                        | WS_VSCROLL
                        | WS_HSCROLL
                        | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_LOG,
                    hwnd,
                    h_inst,
                ),
                btn_log_copy: create_ctrl(
                    "BUTTON",
                    "ログをコピー(&Y)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_LOG_COPY,
                    hwnd,
                    h_inst,
                ),
                btn_log_open_dir: create_ctrl(
                    "BUTTON",
                    "ログフォルダを開く(&O)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_LOG_OPEN_DIR,
                    hwnd,
                    h_inst,
                ),
                btn_log_clear: create_ctrl(
                    "BUTTON",
                    "ログクリア",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_LOG_CLEAR,
                    hwnd,
                    h_inst,
                ),

                lbl_preview: create_ctrl("STATIC", "コマンド(&V):", SS_LEFT, 0, 0, hwnd, h_inst),
                edit_preview: create_ctrl(
                    "EDIT",
                    "",
                    ES_READONLY | ES_AUTOHSCROLL | WS_TABSTOP,
                    WS_EX_CLIENTEDGE,
                    IDC_EDIT_PREVIEW,
                    hwnd,
                    h_inst,
                ),
                btn_copy_cmd: create_ctrl(
                    "BUTTON",
                    "コピー(&C)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_COPY_CMD,
                    hwnd,
                    h_inst,
                ),
                btn_export_bat: create_ctrl(
                    "BUTTON",
                    ".bat出力(&B)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_EXPORT_BAT,
                    hwnd,
                    h_inst,
                ),
                chk_shutdown: create_ctrl(
                    "BUTTON",
                    "バックアップ完了後にPCをシャットダウンする（今回のみ・非永続）(&Z)",
                    BS_AUTOCHECKBOX | WS_TABSTOP,
                    0,
                    IDC_CHK_SHUTDOWN,
                    hwnd,
                    h_inst,
                ),
                btn_single_dry: create_ctrl(
                    "BUTTON",
                    "単発テスト(/L)(&L)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_RUN_SINGLE_DRY,
                    hwnd,
                    h_inst,
                ),
                btn_single_run: create_ctrl(
                    "BUTTON",
                    "単発実行(&R)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_RUN_SINGLE,
                    hwnd,
                    h_inst,
                ),
                btn_q_dry: create_ctrl(
                    "BUTTON",
                    "キューテスト(/L)(&G)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_RUN_Q_DRY,
                    hwnd,
                    h_inst,
                ),
                btn_q_run: create_ctrl(
                    "BUTTON",
                    "キュー連続実行(&U)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_RUN_Q,
                    hwnd,
                    h_inst,
                ),
                btn_stop: create_ctrl(
                    "BUTTON",
                    "中止(&K)",
                    BS_PUSHBUTTON | WS_TABSTOP,
                    0,
                    IDC_BTN_STOP,
                    hwnd,
                    h_inst,
                ),
                lbl_status: create_ctrl(
                    "STATIC",
                    "待機中",
                    SS_LEFT | SS_NOPREFIX,
                    0,
                    0,
                    hwnd,
                    h_inst,
                ),
                prog_bar,
            };

            unsafe {
                SendMessageW(
                    handles.edit_log,
                    EM_SETLIMITTEXT,
                    MAX_GUI_LOG_CHARS as WPARAM,
                    0,
                );
            }
            apply_fonts(&handles);
            apply_theme_to_window(hwnd, &handles);
            setup_cue_banners_and_tooltips(hwnd, &handles);
            set_tab_visibility(&handles, 0);
            layout_controls(hwnd, &handles);
            unsafe {
                if handles.app_icons.large != 0 {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        ICON_BIG,
                        handles.app_icons.large as LPARAM,
                    );
                }
                if handles.app_icons.small != 0 {
                    SendMessageW(
                        hwnd,
                        WM_SETICON,
                        ICON_SMALL,
                        handles.app_icons.small as LPARAM,
                    );
                }
            }
            unsafe {
                SetWindowPos(
                    handles.tab_main,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                );
            }

            with_state_mut(|state| {
                state.is_syncing_ui = true;
                sync_presets_combo(hwnd, &handles, state);
                sync_queue_listview(&handles, state, None);
                sync_form_to_ui(hwnd, &handles, state);
                sync_enable_states(hwnd, &handles, state);
                state.is_syncing_ui = false;
            });

            let initial_focus = handles.edit_src;
            UI_HANDLES.with(|cell| {
                *cell.borrow_mut() = Some(handles);
            });
            unsafe {
                DragAcceptFiles(hwnd, TRUE);
                SetFocus(initial_focus);
            }
            0
        }

        WM_GETMINMAXINFO => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            mmi.ptMinTrackSize.x = scale_dpi(920, dpi);
            mmi.ptMinTrackSize.y = scale_dpi(680, dpi);
            0
        }

        WM_SIZE => {
            with_ui(|h| layout_controls(hwnd, h));
            0
        }

        WM_ERASEBKGND => {
            let hdc = wparam as HDC;
            let handled = with_ui(|h| {
                if h.fonts.palette.is_dark && !h.fonts.palette.is_high_contrast {
                    let mut rc = RECT::default();
                    unsafe {
                        GetClientRect(hwnd, &raw mut rc);
                        FillRect(hdc, &raw const rc, h.fonts.window_bg_brush.0);
                    }
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if handled {
                1
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            with_ui_mut(|h| {
                // 新フォント・新アイコンを全コントロールへ適用した後に旧GDIリソースを解放する（Use-After-Delete防止）
                let old_fonts = std::mem::replace(&mut h.fonts, ThemeFonts::for_dpi(new_dpi));
                let new_icons = IconPairGuard::load_app_icons_for_dpi(new_dpi);
                unsafe {
                    if new_icons.large != 0 {
                        SendMessageW(hwnd, WM_SETICON, ICON_BIG, new_icons.large as LPARAM);
                    }
                    if new_icons.small != 0 {
                        SendMessageW(hwnd, WM_SETICON, ICON_SMALL, new_icons.small as LPARAM);
                    }
                }
                let old_icons = std::mem::replace(&mut h.app_icons, new_icons);
                apply_fonts(h);
                layout_controls(hwnd, h);
                drop(old_fonts);
                drop(old_icons);
            });
            let suggested = unsafe { &*(lparam as *const RECT) };
            unsafe {
                SetWindowPos(
                    hwnd,
                    0,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            0
        }

        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            with_ui_mut(|h| {
                let old_fonts = std::mem::replace(&mut h.fonts, ThemeFonts::for_dpi(dpi));
                apply_fonts(h);
                apply_theme_to_window(hwnd, h);
                drop(old_fonts);
            });
            0
        }

        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            let ctrl = lparam as HWND;
            let res = with_ui(|h| unsafe {
                let pal = &h.fonts.palette;
                if ctrl == h.edit_preview || ctrl == h.edit_log {
                    SetBkMode(hdc, OPAQUE);
                    SetBkColor(hdc, pal.code_bg);
                    SetTextColor(hdc, pal.code_text);
                    return h.fonts.code_bg_brush.0;
                }
                SetBkMode(hdc, TRANSPARENT);
                let text_color = if ctrl == h.lbl_mode_warn {
                    if h.mode_is_destructive.get() {
                        pal.text_danger
                    } else {
                        pal.text_info
                    }
                } else if ctrl == h.lbl_path_info {
                    if h.path_info_is_warn.get() {
                        pal.text_danger
                    } else if h.path_info_is_ok.get() {
                        pal.text_ok
                    } else {
                        pal.text_normal
                    }
                } else {
                    pal.text_normal
                };
                SetTextColor(hdc, text_color);
                if h.is_tab_interior_bg(ctrl) {
                    SetBkColor(hdc, pal.tab_bg);
                    h.fonts.tab_bg_brush.0
                } else if pal.is_dark && !pal.is_high_contrast {
                    SetBkColor(hdc, pal.window_bg);
                    h.fonts.window_bg_brush.0
                } else {
                    GetSysColorBrush(COLOR_BTNFACE)
                }
            });
            res.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
        }

        WM_CTLCOLORBTN => {
            let hdc = wparam as HDC;
            let ctrl = lparam as HWND;
            let brush = with_ui(|h| {
                let pal = &h.fonts.palette;
                if h.is_tab_interior_bg(ctrl) {
                    unsafe {
                        SetBkMode(hdc, TRANSPARENT);
                        SetBkColor(hdc, pal.tab_bg);
                        SetTextColor(hdc, pal.text_normal);
                    }
                    Some(h.fonts.tab_bg_brush.0)
                } else if pal.is_dark && !pal.is_high_contrast {
                    unsafe {
                        SetBkMode(hdc, TRANSPARENT);
                        SetBkColor(hdc, pal.window_bg);
                        SetTextColor(hdc, pal.text_normal);
                    }
                    Some(h.fonts.window_bg_brush.0)
                } else {
                    None
                }
            })
            .flatten();
            brush.unwrap_or_else(|| unsafe { GetSysColorBrush(COLOR_BTNFACE) })
        }

        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as HDC;
            let ctrl = lparam as HWND;
            let brush = with_ui(|h| {
                let pal = &h.fonts.palette;
                if ctrl == h.edit_preview || ctrl == h.edit_log {
                    unsafe {
                        SetBkMode(hdc, OPAQUE);
                        SetBkColor(hdc, pal.code_bg);
                        SetTextColor(hdc, pal.code_text);
                    }
                    Some(h.fonts.code_bg_brush.0)
                } else if pal.is_dark && !pal.is_high_contrast {
                    unsafe {
                        SetBkMode(hdc, OPAQUE);
                        SetBkColor(hdc, pal.input_bg);
                        SetTextColor(hdc, pal.text_normal);
                    }
                    Some(h.fonts.input_bg_brush.0)
                } else {
                    None
                }
            })
            .flatten();
            brush.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
        }

        WM_DROPFILES => {
            handle_drop_files(hwnd, wparam as HDROP);
            0
        }

        WM_NOTIFY => {
            let nm = unsafe { &*(lparam as *const NMHDR) };
            if nm.idFrom == IDC_TAB_MAIN && nm.code == TCN_SELCHANGE {
                with_ui_mut(|h| {
                    let sel = unsafe { SendMessageW(h.tab_main, TCM_GETCURSEL, 0, 0) };
                    if sel >= 0 {
                        h.active_tab = sel as usize;
                        set_tab_visibility(h, h.active_tab);
                    }
                });
                return 0;
            }
            if nm.idFrom == IDC_LV_QUEUE {
                match nm.code {
                    LVN_ITEMCHANGED => {
                        let nmlv = unsafe { &*(lparam as *const NMLISTVIEW) };
                        if (nmlv.uChanged & LVIF_STATE) != 0 && nmlv.iItem >= 0 {
                            let state_diff = nmlv.uNewState ^ nmlv.uOldState;
                            if (state_diff & LVIS_STATEIMAGEMASK) != 0 {
                                let checked = (nmlv.uNewState & LVIS_STATEIMAGEMASK) == (2 << 12);
                                let should_sync = with_state_mut(|state| {
                                    if state.is_syncing_ui {
                                        false
                                    } else {
                                        state.set_queue_item_enabled(nmlv.iItem as usize, checked);
                                        true
                                    }
                                })
                                .unwrap_or(false);
                                if should_sync {
                                    refresh_enable_states_only(hwnd);
                                }
                            } else if (state_diff & LVIS_SELECTED) != 0 {
                                let syncing = with_state(|s| s.is_syncing_ui).unwrap_or(true);
                                if !syncing {
                                    refresh_enable_states_only(hwnd);
                                }
                            }
                        }
                        return 0;
                    }
                    NM_DBLCLK => {
                        let is_busy = with_state(AppState::is_busy).unwrap_or(true);
                        let has_sel = with_ui(|h| selected_queue_index(h.lv_queue))
                            .flatten()
                            .is_some();
                        if !is_busy && has_sel {
                            handle_queue_load(hwnd);
                        }
                        return 0;
                    }
                    LVN_KEYDOWN => {
                        let is_busy = with_state(AppState::is_busy).unwrap_or(true);
                        if !is_busy {
                            let kd = unsafe { &*(lparam as *const NMLVKEYDOWN) };
                            let alt_down = unsafe { GetKeyState(VK_MENU) } < 0;
                            match kd.wVKey {
                                VK_DELETE => handle_queue_delete(hwnd),
                                VK_UP if alt_down => handle_queue_move(hwnd, -1),
                                VK_DOWN if alt_down => handle_queue_move(hwnd, 1),
                                _ => {}
                            }
                        }
                        return 0;
                    }
                    _ => {}
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        WM_CONTEXTMENU => {
            if handle_queue_context_menu(hwnd, wparam as HWND, lparam) {
                0
            } else {
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }

        WM_TIMER => {
            if wparam == TIMER_ID_STATUS
                && let Some(txt) = with_state(AppState::formatted_running_status)
            {
                with_ui(|h| set_window_text(h.lbl_status, &txt));
            } else if wparam == TIMER_ID_PATH_CHECK {
                unsafe {
                    KillTimer(hwnd, TIMER_ID_PATH_CHECK);
                }
                with_ui(|h| spawn_path_check_worker(hwnd, h));
            } else if wparam == TIMER_ID_CLOSE_WAIT {
                let ready_to_close = with_state_mut(|s| {
                    s.close_wait_ticks = s.close_wait_ticks.saturating_add(1);
                    if !s.is_busy() {
                        s.take_and_join_worker();
                        true
                    } else if s.worker_thread.as_ref().is_some_and(|h| h.is_finished()) {
                        s.take_and_join_worker();
                        s.phase = RunPhase::Idle;
                        s.exec_guard = None;
                        true
                    } else if s.close_wait_ticks >= 50 {
                        s.request_cancel();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(true);
                if ready_to_close {
                    unsafe {
                        KillTimer(hwnd, TIMER_ID_CLOSE_WAIT);
                        KillTimer(hwnd, TIMER_ID_STATUS);
                        DestroyWindow(hwnd);
                    }
                }
            }
            0
        }

        WM_APP_RUNNER_EVENT => {
            handle_runner_notify(hwnd);
            0
        }

        WM_APP_PATH_STATUS => {
            with_ui(apply_path_status_result);
            0
        }

        WM_APP_SWITCH_TAB => {
            with_ui_mut(|h| switch_to_tab_with_focus(h, wparam));
            0
        }

        WM_APP_CYCLE_TAB => {
            with_ui_mut(|h| {
                let next = if wparam != 0 {
                    (h.active_tab + 1) % 3
                } else {
                    (h.active_tab + 2) % 3
                };
                switch_to_tab_with_focus(h, next);
            });
            0
        }

        WM_COMMAND => {
            handle_command(hwnd, wparam);
            0
        }

        WM_CLOSE => {
            let is_busy = with_state(AppState::is_busy).unwrap_or(false);
            if is_busy {
                let already_closing = with_state(|s| s.closing_after_cancel).unwrap_or(false);
                if already_closing {
                    return 0;
                }
                let ok = confirm_yes_no(
                    hwnd,
                    "終了の確認",
                    "現在バックアップを実行中です。処理を強制中止して終了しますか？",
                );
                if !ok {
                    return 0;
                }
                with_state_mut(|s| {
                    s.closing_after_cancel = true;
                    s.close_wait_ticks = 0;
                    s.request_cancel();
                });
                unsafe {
                    SetTimer(hwnd, TIMER_ID_CLOSE_WAIT, 100, 0);
                }
                return 0;
            } else {
                // 通常終了時はウィンドウ位置・サイズ・最大化状態を記録して設定を保存
                with_state_mut(|s| {
                    capture_window_geometry(hwnd, &mut s.config.window);
                    let _ = save_config(&s.paths.config_path, &s.config);
                });
            }
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }

        WM_DESTROY => {
            unsafe {
                KillTimer(hwnd, TIMER_ID_STATUS);
                KillTimer(hwnd, TIMER_ID_CLOSE_WAIT);
                KillTimer(hwnd, TIMER_ID_PATH_CHECK);
            }
            with_state_mut(|s| {
                if s.worker_thread.as_ref().is_some_and(|h| h.is_finished()) {
                    s.take_and_join_worker();
                }
                s.exec_guard = None;
            });
            UI_HANDLES.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    *guard = None;
                }
            });
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    *guard = None;
                }
            });
            unsafe {
                PostQuitMessage(0);
            }
            0
        }

        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase4_normalize_numeric_value_clamps_and_defaults() {
        assert_eq!(normalize_numeric_value("", 8, 1, 128), 8);
        assert_eq!(normalize_numeric_value("abc", 8, 1, 128), 8);
        assert_eq!(normalize_numeric_value("0", 8, 1, 128), 1);
        assert_eq!(normalize_numeric_value("999", 8, 1, 128), 128);
        assert_eq!(normalize_numeric_value(" 16 ", 8, 1, 128), 16);
        assert_eq!(normalize_numeric_value("5000", 5, 0, 3600), 3600);
    }

    #[test]
    fn phase4_select_first_enabled_target_skips_disabled_controls() {
        assert_eq!(
            select_first_enabled_target(&[(10isize, false), (20, true), (30, true)]),
            Some(20)
        );
        assert_eq!(
            select_first_enabled_target(&[(10isize, false), (20, false)]),
            None
        );
    }
}
