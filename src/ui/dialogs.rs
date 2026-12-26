use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::time::Instant;

use crate::domain::exit_code::exit_code_reference_text;
use crate::domain::validator::normalize_for_compare;
use crate::infra::win32_ffi::*;

use super::APP_VERSION;
use super::theme::ThemeFonts;

const ID_EXEC_PROCEED: INT = 100;
const ID_SHUTDOWN_NOW: INT = 200;

fn resolve_existing_dir(raw: &str) -> Option<String> {
    let norm = normalize_for_compare(raw);
    if norm.is_empty() {
        return None;
    }
    let mut cur = PathBuf::from(&norm);
    while !cur.exists() {
        if !cur.pop() {
            return None;
        }
    }
    if cur.is_dir() {
        Some(cur.to_string_lossy().to_string())
    } else {
        cur.parent().map(|p| p.to_string_lossy().to_string())
    }
}

unsafe extern "system" fn browse_callback_proc(
    hwnd: HWND,
    msg: UINT,
    _lparam: LPARAM,
    lp_data: LPARAM,
) -> INT {
    if msg == BFFM_INITIALIZED && lp_data != 0 {
        unsafe {
            SendMessageW(hwnd, BFFM_SETSELECTIONW, TRUE as WPARAM, lp_data);
        }
    }
    0
}

static CLSID_FILE_OPEN_DIALOG: GUID = GUID {
    data1: 0xDC1C_5A9C,
    data2: 0xE88A,
    data3: 0x4DDE,
    data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};
static IID_IFILE_OPEN_DIALOG: GUID = GUID {
    data1: 0xD57C_7288,
    data2: 0xD4AD,
    data3: 0x4768,
    data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
};
static IID_ISHELL_ITEM: GUID = GUID {
    data1: 0x4382_6D1E,
    data2: 0xE718,
    data3: 0x42EE,
    data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
};

#[repr(C)]
struct ComObject {
    vtbl: *const *const std::ffi::c_void,
}

struct ComPtr(*mut std::ffi::c_void);

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let obj = self.0.cast::<ComObject>();
                let release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
                    std::mem::transmute(*(*obj).vtbl.add(2));
                release(self.0);
            }
        }
    }
}

/// モダンな `IFileOpenDialog`（`FOS_PICKFOLDERS`）によるフォルダ選択を試行する。
/// 戻り値: `Some(Some(path))` = 選択成功、`Some(None)` = ユーザーキャンセル、`None` = COM 生成失敗（旧式フォールバック対象）。
fn pick_folder_modern(
    hwnd: HWND,
    title: &str,
    initial_dir: Option<&str>,
) -> Option<Option<String>> {
    unsafe {
        let co_hr = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let need_uninit = co_hr >= 0;
        let _uninit = ComUninitGuard(need_uninit);

        let mut raw_dlg: *mut std::ffi::c_void = null_mut();
        let hr = CoCreateInstance(
            &raw const CLSID_FILE_OPEN_DIALOG,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &raw const IID_IFILE_OPEN_DIALOG,
            &raw mut raw_dlg,
        );
        if hr < 0 || raw_dlg.is_null() {
            return None;
        }
        let dlg = ComPtr(raw_dlg);
        let vtbl = (*dlg.0.cast::<ComObject>()).vtbl;

        // IFileDialog::GetOptions (index 10) / SetOptions (index 9)
        let get_options: unsafe extern "system" fn(*mut std::ffi::c_void, *mut DWORD) -> HRESULT =
            std::mem::transmute(*vtbl.add(10));
        let set_options: unsafe extern "system" fn(*mut std::ffi::c_void, DWORD) -> HRESULT =
            std::mem::transmute(*vtbl.add(9));
        let mut opts: DWORD = 0;
        if get_options(dlg.0, &raw mut opts) < 0 {
            return None;
        }
        if set_options(
            dlg.0,
            opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        ) < 0
        {
            return None;
        }

        // IFileDialog::SetTitle (index 17)
        let set_title: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16) -> HRESULT =
            std::mem::transmute(*vtbl.add(17));
        let title_w = to_wide(title);
        let _ = set_title(dlg.0, title_w.as_ptr());

        // 初期フォルダが指定されていれば IShellItem を作って SetFolder (index 12)
        if let Some(dir) = initial_dir {
            let dir_w = to_wide(dir);
            let mut raw_init_item: *mut std::ffi::c_void = null_mut();
            let hr_item = SHCreateItemFromParsingName(
                dir_w.as_ptr(),
                null_mut(),
                &raw const IID_ISHELL_ITEM,
                &raw mut raw_init_item,
            );
            if hr_item >= 0 && !raw_init_item.is_null() {
                let init_item = ComPtr(raw_init_item);
                let set_folder: unsafe extern "system" fn(
                    *mut std::ffi::c_void,
                    *mut std::ffi::c_void,
                ) -> HRESULT = std::mem::transmute(*vtbl.add(12));
                let _ = set_folder(dlg.0, init_item.0);
            }
        }

        // IModalWindow::Show (index 3)
        let show: unsafe extern "system" fn(*mut std::ffi::c_void, HWND) -> HRESULT =
            std::mem::transmute(*vtbl.add(3));
        let hr_show = show(dlg.0, hwnd);
        if hr_show == HRESULT_ERROR_CANCELLED {
            return Some(None);
        }
        if hr_show < 0 {
            return None;
        }

        // IFileDialog::GetResult (index 20)
        let get_result: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            *mut *mut std::ffi::c_void,
        ) -> HRESULT = std::mem::transmute(*vtbl.add(20));
        let mut raw_result: *mut std::ffi::c_void = null_mut();
        if get_result(dlg.0, &raw mut raw_result) < 0 || raw_result.is_null() {
            return Some(None);
        }
        let result_item = ComPtr(raw_result);
        let item_vtbl = (*result_item.0.cast::<ComObject>()).vtbl;

        // IShellItem::GetDisplayName (index 5)
        let get_display_name: unsafe extern "system" fn(
            *mut std::ffi::c_void,
            i32,
            *mut *mut u16,
        ) -> HRESULT = std::mem::transmute(*item_vtbl.add(5));
        let mut raw_path: *mut u16 = null_mut();
        if get_display_name(result_item.0, SIGDN_FILESYSPATH, &raw mut raw_path) < 0
            || raw_path.is_null()
        {
            return Some(None);
        }
        let mut len = 0usize;
        while *raw_path.add(len) != 0 && len < 32768 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw_path, len);
        let path = String::from_utf16_lossy(slice);
        CoTaskMemFree(raw_path.cast());
        if path.is_empty() {
            Some(None)
        } else {
            Some(Some(path))
        }
    }
}

struct ComUninitGuard(bool);

impl Drop for ComUninitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// フォルダ選択ダイアログを表示する（`IFileOpenDialog` 優先、失敗時は旧式 `SHBrowseForFolderW` へフォールバック）。
pub fn pick_folder(hwnd: HWND, title: &str, initial_path: Option<&str>) -> Option<String> {
    let resolved_init = initial_path.and_then(resolve_existing_dir);
    if let Some(modern_res) = pick_folder_modern(hwnd, title, resolved_init.as_deref()) {
        return modern_res;
    }

    let title_w = to_wide(title);
    let init_wide = resolved_init.map(|p| to_wide(&p));
    let mut display_buf = vec![0u16; 32768];
    let mut bi = BROWSEINFOW {
        hwndOwner: hwnd,
        pszDisplayName: display_buf.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        lpfn: if init_wide.is_some() {
            Some(browse_callback_proc)
        } else {
            None
        },
        lParam: init_wide.as_ref().map_or(0, |w| w.as_ptr() as LPARAM),
        ..Default::default()
    };

    unsafe {
        let co_hr = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let pidl = SHBrowseForFolderW(&raw mut bi);
        if pidl.is_null() {
            if co_hr >= 0 {
                CoUninitialize();
            }
            return None;
        }
        let mut path_buf = vec![0u16; 32768];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl);
        if co_hr >= 0 {
            CoUninitialize();
        }
        if ok == 0 {
            return None;
        }
        let path = from_wide_nul(&path_buf);
        if path.is_empty() { None } else { Some(path) }
    }
}

/// `.bat` 保存先ファイル選択ダイアログを表示する。
pub fn pick_save_bat_path(hwnd: HWND, default_name: &str) -> Option<PathBuf> {
    let filter: Vec<u16> = "バッチファイル (*.bat)\0*.bat\0すべてのファイル (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title_w = to_wide("バッチファイル(.bat)の出力先を指定");
    let def_ext_w = to_wide("bat");

    let mut file_buf = vec![0u16; 32768];
    let def_w: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = def_w.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&def_w[..copy_len]);

    let mut ofn = OPENFILENAMEW {
        hwndOwner: hwnd,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as DWORD,
        lpstrTitle: title_w.as_ptr(),
        lpstrDefExt: def_ext_w.as_ptr(),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetSaveFileNameW(&raw mut ofn) };
    if ok == 0 {
        return None;
    }
    let path = from_wide_nul(&file_buf);
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

pub fn show_info_box(hwnd: HWND, title: &str, message: &str) {
    show_simple_task_dialog(hwnd, title, title, message, TD_INFORMATION_ICON);
}

pub fn show_warning_box(hwnd: HWND, title: &str, message: &str) {
    show_simple_task_dialog(hwnd, title, title, message, TD_WARNING_ICON);
}

pub fn show_error_box(hwnd: HWND, title: &str, message: &str) {
    show_simple_task_dialog(hwnd, title, title, message, TD_ERROR_ICON);
}

pub fn confirm_yes_no(hwnd: HWND, title: &str, message: &str) -> bool {
    let t = to_wide(title);
    let m = to_wide(message);
    let res = unsafe {
        MessageBoxW(
            hwnd,
            m.as_ptr(),
            t.as_ptr(),
            MB_YESNO | MB_ICONEXCLAMATION | MB_DEFBUTTON2,
        )
    };
    res == IDYES
}

fn show_simple_task_dialog(
    hwnd: HWND,
    title: &str,
    instruction: &str,
    content: &str,
    icon: *const u16,
) {
    let title_w = to_wide(title);
    let inst_w = to_wide(instruction);
    let cont_w = to_wide(content);

    let cfg = TASKDIALOGCONFIG {
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_OK_BUTTON,
        pszWindowTitle: title_w.as_ptr(),
        hMainIcon: icon,
        pszMainInstruction: inst_w.as_ptr(),
        pszContent: cont_w.as_ptr(),
        ..Default::default()
    };

    let mut btn = 0;
    let hr = unsafe { TaskDialogIndirect(&raw const cfg, &raw mut btn, null_mut(), null_mut()) };
    if hr != 0 {
        let mb_icon = if icon == TD_ERROR_ICON {
            MB_ICONERROR
        } else if icon == TD_WARNING_ICON {
            MB_ICONEXCLAMATION
        } else {
            MB_ICONINFORMATION
        };
        unsafe {
            MessageBoxW(hwnd, cont_w.as_ptr(), title_w.as_ptr(), MB_OK | mb_icon);
        }
    }
}

pub fn show_exit_code_help(hwnd: HWND) {
    show_simple_task_dialog(
        hwnd,
        "robocopy 終了コードの解説",
        "終了コード一覧（0〜7: 正常系 / 8以上: 異常系）",
        exit_code_reference_text(),
        TD_INFORMATION_ICON,
    );
}

pub fn show_about_dialog(hwnd: HWND) {
    let msg = format!(
        "ソフトウェア名: Robocopy-GUI\r\n\
         作成者: NRO / Antigravity\r\n\
         バージョン: v{APP_VERSION}\r\n\
         ライセンス: MIT License"
    );
    show_simple_task_dialog(
        hwnd,
        "バージョン情報",
        &format!("Robocopy-GUI v{APP_VERSION}"),
        &msg,
        TD_INFORMATION_ICON,
    );
}

/// `https://` スキーム限定で外部 URL を既定ブラウザで開く。
pub fn open_https_url(hwnd: HWND, url: &str) {
    if !url.starts_with("https://") {
        show_error_box(hwnd, "URL エラー", "許可されていない URL 形式です。");
        return;
    }
    let op_w = to_wide("open");
    let url_w = to_wide(url);
    let ret = unsafe {
        ShellExecuteW(
            hwnd,
            op_w.as_ptr(),
            url_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        )
    };
    if (ret as isize) <= 32 {
        show_error_box(
            hwnd,
            "ブラウザ起動エラー",
            &format!("ページを開けませんでした: {url}"),
        );
    }
}

/// 破壊的操作・完了後シャットダウン等の実行前確認ダイアログ（既定フォーカスはキャンセル）。
pub fn confirm_pre_execution(
    hwnd: HWND,
    destructive_summaries: &[String],
    command_previews: &[String],
    warnings: &[String],
    shutdown_enabled: bool,
) -> bool {
    let mut body_parts = Vec::new();
    if !destructive_summaries.is_empty() {
        body_parts.push("【注意】削除を伴う破壊的操作が含まれています:".to_string());
        for s in destructive_summaries {
            body_parts.push(format!("  - {s}"));
        }
    }
    if shutdown_enabled {
        body_parts.push(
            "【重要】完了後にPCをシャットダウンする設定がONです。\n\
             他アプリで編集中の未保存ファイルがある場合は、必ず事前に保存してください。\n\
             （テスト実行・ユーザー中断・終了コード8以上の異常時はシャットダウンしません）"
                .to_string(),
        );
    }
    if !warnings.is_empty() {
        body_parts.push("【補足・警告】".to_string());
        for w in warnings {
            body_parts.push(format!("  - {w}"));
        }
    }

    let content = body_parts.join("\n\n");
    let expanded = command_previews.join("\n");

    let title_w = to_wide("実行前確認 - Robocopy-GUI");
    let inst_w = to_wide("バックアップを実行してもよろしいですか？");
    let cont_w = to_wide(&content);
    let exp_w = to_wide(&expanded);
    let exp_lbl_w = to_wide("実行コマンド全文を表示");
    let col_lbl_w = to_wide("実行コマンド全文を隠す");
    let run_btn_w = to_wide("実行する");
    let cancel_btn_w = to_wide("キャンセル");

    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: ID_EXEC_PROCEED,
            pszButtonText: run_btn_w.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL,
            pszButtonText: cancel_btn_w.as_ptr(),
        },
    ];

    let cfg = TASKDIALOGCONFIG {
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_EXPAND_FOOTER_AREA
            | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: title_w.as_ptr(),
        hMainIcon: TD_WARNING_ICON,
        pszMainInstruction: inst_w.as_ptr(),
        pszContent: cont_w.as_ptr(),
        cButtons: buttons.len() as UINT,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDCANCEL,
        pszExpandedInformation: exp_w.as_ptr(),
        pszExpandedControlText: col_lbl_w.as_ptr(),
        pszCollapsedControlText: exp_lbl_w.as_ptr(),
        ..Default::default()
    };

    let mut chosen = IDCANCEL;
    let hr = unsafe { TaskDialogIndirect(&raw const cfg, &raw mut chosen, null_mut(), null_mut()) };
    if hr != 0 {
        return confirm_yes_no(hwnd, "実行前確認", &content);
    }
    chosen == ID_EXEC_PROCEED
}

/// シャットダウンカウントダウンダイアログの終了結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownDialogOutcome {
    Proceed,
    CancelledByUser,
    CancelledBySleepJump,
}

const SLEEP_JUMP_THRESHOLD_SECS: u64 = 15;

struct ShutdownCountdownCtx {
    started_at: Instant,
    last_tick_at: Instant,
    total_secs: u64,
    last_announced_sec: u64,
    cancelled_by_sleep_jump: bool,
    auto_clicked: bool,
}

unsafe extern "system" fn shutdown_td_callback(
    hwnd: HWND,
    msg: UINT,
    _wparam: WPARAM,
    _lparam: LPARAM,
    lp_ref_data: isize,
) -> HRESULT {
    if lp_ref_data == 0 {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let ctx = unsafe { &mut *(lp_ref_data as *mut ShutdownCountdownCtx) };
        match msg {
            TDN_CREATED => {
                ctx.last_tick_at = Instant::now();
                let range = ((ctx.total_secs as usize) << 16) as LPARAM;
                unsafe {
                    SendMessageW(hwnd, TDM_SET_PROGRESS_BAR_RANGE, 0, range);
                    SendMessageW(hwnd, TDM_SET_PROGRESS_BAR_POS, ctx.total_secs as WPARAM, 0);
                }
            }
            TDN_TIMER => {
                let now = Instant::now();
                // スリープ復帰等でタイマー間隔が大きく飛んだ場合は安全のため自動中止する。
                if now.duration_since(ctx.last_tick_at).as_secs() > SLEEP_JUMP_THRESHOLD_SECS {
                    if !ctx.auto_clicked {
                        ctx.auto_clicked = true;
                        ctx.cancelled_by_sleep_jump = true;
                        unsafe {
                            SendMessageW(hwnd, TDM_CLICK_BUTTON, IDCANCEL as WPARAM, 0);
                        }
                    }
                    return 0;
                }
                ctx.last_tick_at = now;

                let elapsed = now.duration_since(ctx.started_at).as_secs();
                let remaining = ctx.total_secs.saturating_sub(elapsed);

                if remaining != ctx.last_announced_sec {
                    ctx.last_announced_sec = remaining;
                    unsafe {
                        SendMessageW(hwnd, TDM_SET_PROGRESS_BAR_POS, remaining as WPARAM, 0);
                    }
                    let footer_str =
                        format!("残り {remaining} 秒でシャットダウンを実行します（Esc で中止）");
                    let footer_w = to_wide(&footer_str);
                    unsafe {
                        SendMessageW(
                            hwnd,
                            TDM_SET_ELEMENT_TEXT,
                            TDE_FOOTER,
                            footer_w.as_ptr() as LPARAM,
                        );
                    }
                    // NVDA読み上げ阻害を防ぐため、本文テキスト自体は開始・30秒・10秒の節目のみ更新する。
                    if matches!(remaining, 30 | 10 | 5) {
                        let body = format!(
                            "バックアップが正常に完了し、ログを保存しました。\n残り {remaining} 秒でPCをシャットダウンします。\n中止するには Esc キーまたは「シャットダウンを中止」を押してください。"
                        );
                        let body_w = to_wide(&body);
                        unsafe {
                            SendMessageW(
                                hwnd,
                                TDM_SET_ELEMENT_TEXT,
                                TDE_CONTENT,
                                body_w.as_ptr() as LPARAM,
                            );
                        }
                    }
                }

                if remaining == 0 && !ctx.auto_clicked {
                    ctx.auto_clicked = true;
                    unsafe {
                        SendMessageW(hwnd, TDM_CLICK_BUTTON, ID_SHUTDOWN_NOW as WPARAM, 0);
                    }
                }
            }
            TDN_BUTTON_CLICKED => {}
            _ => {}
        }
        0
    }))
    .unwrap_or(0)
}

/// 60秒カウントダウン付きシャットダウン確認モーダル。
pub fn show_shutdown_countdown_dialog(hwnd: HWND) -> ShutdownDialogOutcome {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        MessageBeep(MB_ICONEXCLAMATION);
    }

    let mut ctx = ShutdownCountdownCtx {
        started_at: Instant::now(),
        last_tick_at: Instant::now(),
        total_secs: 60,
        last_announced_sec: 60,
        cancelled_by_sleep_jump: false,
        auto_clicked: false,
    };

    let title_w = to_wide("バックアップ完了 - シャットダウン確認");
    let inst_w = to_wide("バックアップが正常に完了しました");
    let cont_w = to_wide(
        "ログファイルを保存しました。60秒後にPCをシャットダウンします。\n\
         シャットダウンを取り消す場合は Esc キーまたは「シャットダウンを中止」を押してください。",
    );
    let footer_w = to_wide("残り 60 秒でシャットダウンを実行します（Esc で中止）");
    let now_btn_w = to_wide("今すぐシャットダウン");
    let cancel_btn_w = to_wide("シャットダウンを中止 (Esc)");

    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL,
            pszButtonText: cancel_btn_w.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: ID_SHUTDOWN_NOW,
            pszButtonText: now_btn_w.as_ptr(),
        },
    ];

    let cfg = TASKDIALOGCONFIG {
        hwndParent: hwnd,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_CALLBACK_TIMER
            | TDF_SHOW_PROGRESS_BAR
            | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: title_w.as_ptr(),
        hMainIcon: TD_WARNING_ICON,
        pszMainInstruction: inst_w.as_ptr(),
        pszContent: cont_w.as_ptr(),
        pszFooter: footer_w.as_ptr(),
        cButtons: buttons.len() as UINT,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDCANCEL,
        pfCallback: Some(shutdown_td_callback),
        lpCallbackData: (&raw mut ctx) as isize,
        ..Default::default()
    };

    let mut chosen = IDCANCEL;
    let hr = unsafe { TaskDialogIndirect(&raw const cfg, &raw mut chosen, null_mut(), null_mut()) };
    if ctx.cancelled_by_sleep_jump {
        return ShutdownDialogOutcome::CancelledBySleepJump;
    }
    if hr != 0 || chosen != ID_SHUTDOWN_NOW {
        return ShutdownDialogOutcome::CancelledByUser;
    }
    ShutdownDialogOutcome::Proceed
}

const INPUT_CLASS_NAME: &str = "RobocopyGuiPromptInputClass";
const IDC_INPUT_EDIT: usize = 301;

struct PromptDialogState {
    edit_hwnd: HWND,
    result: RefCell<Option<String>>,
    done: Cell<bool>,
}

unsafe extern "system" fn prompt_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    catch_unwind(AssertUnwindSafe(|| {
        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = ((wparam >> 16) & 0xFFFF) as WORD;
                let state_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PromptDialogState;
                if !state_ptr.is_null() && code == BN_CLICKED {
                    let state = unsafe { &*state_ptr };
                    if id == IDOK as usize {
                        let txt = get_window_text(state.edit_hwnd);
                        *state.result.borrow_mut() = Some(txt);
                        state.done.set(true);
                        return 0;
                    } else if id == IDCANCEL as usize {
                        *state.result.borrow_mut() = None;
                        state.done.set(true);
                        return 0;
                    }
                }
            }
            WM_CLOSE => {
                let state_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PromptDialogState;
                if !state_ptr.is_null() {
                    let state = unsafe { &*state_ptr };
                    *state.result.borrow_mut() = None;
                    state.done.set(true);
                }
                return 0;
            }
            WM_DESTROY => {
                let state_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const PromptDialogState;
                if !state_ptr.is_null() {
                    let state = unsafe { &*state_ptr };
                    state.done.set(true);
                }
                return 0;
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }))
    .unwrap_or(0)
}

fn clamp_dialog_origin_to_work_area(x: i32, y: i32, w: i32, h: i32, work: RECT) -> (i32, i32) {
    let max_x = (work.right - w).max(work.left);
    let max_y = (work.bottom - h).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}

/// プリセット新規保存用のモーダルテキスト入力ダイアログ。
pub fn prompt_preset_name(parent: HWND, initial: &str) -> Option<String> {
    let h_inst = unsafe { GetModuleHandleW(null_mut()) };
    let class_w = to_wide(INPUT_CLASS_NAME);
    let wc = WNDCLASSEXW {
        lpfnWndProc: Some(prompt_wnd_proc),
        hInstance: h_inst,
        hCursor: unsafe { LoadCursorW(0, IDC_ARROW as *const u16) },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
        lpszClassName: class_w.as_ptr(),
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&raw const wc);
    }

    let dpi = unsafe { GetDpiForWindow(parent) }.max(96);
    let fonts = ThemeFonts::for_dpi(dpi);
    let w = scale_dpi(400, dpi);
    let h = scale_dpi(155, dpi);

    let mut parent_rect = RECT::default();
    unsafe { GetWindowRect(parent, &raw mut parent_rect) };
    let mut x = parent_rect.left + ((parent_rect.right - parent_rect.left - w) / 2);
    let mut y = parent_rect.top + ((parent_rect.bottom - parent_rect.top - h) / 2);
    let hmon = unsafe { MonitorFromWindow(parent, MONITOR_DEFAULTTONEAREST) };
    if hmon != 0 {
        let mut mi = MONITORINFO::default();
        if unsafe { GetMonitorInfoW(hmon, &raw mut mi) } != 0 {
            (x, y) = clamp_dialog_origin_to_work_area(x, y, w, h, mi.rcWork);
        }
    }

    let title_w = to_wide("プリセットの新規保存");
    let dlg = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            w,
            h,
            parent,
            0,
            h_inst,
            null_mut(),
        )
    };
    if dlg == 0 {
        return None;
    }
    apply_rounded_corners(dlg);

    let static_cls = to_wide("STATIC");
    let edit_cls = to_wide("EDIT");
    let btn_cls = to_wide("BUTTON");
    let lbl_w = to_wide("新しいプリセット名(&N):");
    let init_w = to_wide(initial);
    let ok_w = to_wide("保存");
    let cancel_w = to_wide("キャンセル");

    let lbl = unsafe {
        CreateWindowExW(
            0,
            static_cls.as_ptr(),
            lbl_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            scale_dpi(14, dpi),
            scale_dpi(14, dpi),
            scale_dpi(360, dpi),
            scale_dpi(20, dpi),
            dlg,
            0,
            h_inst,
            null_mut(),
        )
    };
    let edit = unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_cls.as_ptr(),
            init_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
            scale_dpi(14, dpi),
            scale_dpi(38, dpi),
            scale_dpi(356, dpi),
            scale_dpi(26, dpi),
            dlg,
            IDC_INPUT_EDIT as HMENU,
            h_inst,
            null_mut(),
        )
    };
    let btn_ok = unsafe {
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            ok_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            scale_dpi(186, dpi),
            scale_dpi(78, dpi),
            scale_dpi(88, dpi),
            scale_dpi(28, dpi),
            dlg,
            IDOK as HMENU,
            h_inst,
            null_mut(),
        )
    };
    let btn_cancel = unsafe {
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
            scale_dpi(282, dpi),
            scale_dpi(78, dpi),
            scale_dpi(88, dpi),
            scale_dpi(28, dpi),
            dlg,
            IDCANCEL as HMENU,
            h_inst,
            null_mut(),
        )
    };

    for ctrl in [lbl, edit, btn_ok, btn_cancel] {
        unsafe {
            SendMessageW(ctrl, WM_SETFONT, fonts.ui_font.0 as WPARAM, 1);
        }
    }

    let state = PromptDialogState {
        edit_hwnd: edit,
        result: RefCell::new(None),
        done: Cell::new(false),
    };
    unsafe {
        SendMessageW(edit, EM_SETLIMITTEXT, 128, 0);
        SetWindowLongPtrW(dlg, GWLP_USERDATA, (&raw const state) as isize);
        EnableWindow(parent, FALSE);
        ShowWindow(dlg, SW_SHOW);
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }

    let mut msg = MSG::default();
    while !state.done.get() {
        let gm = unsafe { GetMessageW(&raw mut msg, 0, 0, 0) };
        if gm == 0 {
            unsafe {
                PostQuitMessage(msg.wParam as INT);
            }
            break;
        }
        if gm < 0 {
            break;
        }
        if msg.message == WM_KEYDOWN
            && msg.wParam == b'A' as WPARAM
            && unsafe { GetKeyState(VK_CONTROL) } < 0
            && unsafe { GetKeyState(VK_MENU) } >= 0
            && unsafe { GetFocus() } == edit
        {
            unsafe {
                SendMessageW(edit, EM_SETSEL, 0, -1);
            }
            continue;
        }
        if msg.message == WM_CHAR && msg.wParam == 0x01 && msg.hwnd == edit {
            continue;
        }
        if unsafe { IsDialogMessageW(dlg, &raw const msg) } == 0 {
            unsafe {
                TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
    }

    unsafe {
        EnableWindow(parent, TRUE);
        SetWindowLongPtrW(dlg, GWLP_USERDATA, 0);
        DestroyWindow(dlg);
        SetForegroundWindow(parent);
    }
    state.result.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_dialog_origin_keeps_modal_inside_monitor_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(
            clamp_dialog_origin_to_work_area(-50, -20, 400, 155, work),
            (0, 0)
        );
        assert_eq!(
            clamp_dialog_origin_to_work_area(1700, 950, 400, 155, work),
            (1520, 885)
        );
        assert_eq!(
            clamp_dialog_origin_to_work_area(500, 400, 400, 155, work),
            (500, 400)
        );
    }
}
