use super::*;

pub(super) fn init_queue_listview(lv: HWND, dpi: u32) {
    let explorer_w = to_wide("Explorer");
    unsafe {
        SetWindowTheme(lv, explorer_w.as_ptr(), std::ptr::null());
        SendMessageW(
            lv,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_CHECKBOXES | LVS_EX_DOUBLEBUFFER)
                as LPARAM,
        );
    }
    let cols = [
        ("有効", 48),
        ("#", 36),
        ("ジョブ名", 140),
        ("コピー元", 180),
        ("コピー先", 180),
        ("モード", 110),
        ("状態", 130),
    ];
    for (idx, (title, w)) in cols.iter().enumerate() {
        let mut w_title = to_wide(title);
        let col = LVCOLUMNW {
            mask: LVCF_FMT | LVCF_WIDTH | LVCF_TEXT,
            fmt: LVCFMT_LEFT,
            cx: scale_dpi(*w, dpi),
            pszText: w_title.as_mut_ptr(),
            ..Default::default()
        };
        unsafe {
            SendMessageW(lv, LVM_INSERTCOLUMNW, idx, (&raw const col) as LPARAM);
        }
    }
}

pub(super) fn resize_queue_columns(lv: HWND, total_w: i32, dpi: u32) {
    let s = |v: i32| scale_dpi(v, dpi);
    let fixed_w = s(48) + s(36) + s(140) + s(110) + s(130) + s(24);
    let path_col_w = ((total_w - fixed_w) / 2).max(s(120));
    unsafe {
        SendMessageW(lv, LVM_SETCOLUMNWIDTH, 3, path_col_w as LPARAM);
        SendMessageW(lv, LVM_SETCOLUMNWIDTH, 4, path_col_w as LPARAM);
    }
}

pub(super) fn sync_presets_combo(hwnd: HWND, h: &UiHandles, state: &AppState) {
    unsafe {
        SendMessageW(h.combo_preset, CB_RESETCONTENT, 0, 0);
        for p in &state.config.profiles {
            let w = to_wide(&p.name);
            SendMessageW(h.combo_preset, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
        SendMessageW(
            h.combo_preset,
            CB_SETCURSEL,
            state.config.selected_preset_index,
            0,
        );
    }
    sync_preset_run_menu(
        hwnd,
        h.menus.preset_menu,
        &state.config.profiles,
        state.is_busy(),
    );
}

pub(super) fn sync_queue_listview(h: &UiHandles, state: &AppState, select_idx: Option<usize>) {
    let lv = h.lv_queue;
    unsafe {
        SendMessageW(lv, LVM_DELETEALLITEMS, 0, 0);
    }
    for (idx, item) in state.config.queue.iter().enumerate() {
        let mut empty_w = to_wide("");
        let lvi = LVITEMW {
            mask: LVIF_TEXT,
            iItem: idx as INT,
            iSubItem: 0,
            pszText: empty_w.as_mut_ptr(),
            ..Default::default()
        };
        unsafe {
            SendMessageW(lv, LVM_INSERTITEMW, 0, (&raw const lvi) as LPARAM);
        }

        let num_str = format!("{}", idx + 1);
        let status_str = item.status.display_text();
        let mode_str = item.profile.copy_mode.short_label();
        let cells = [
            num_str.as_str(),
            item.name.as_str(),
            item.profile.source.as_str(),
            item.profile.destination.as_str(),
            mode_str,
            status_str.as_str(),
        ];
        for (col_offset, text) in cells.iter().enumerate() {
            let mut txt_w = to_wide(text);
            let sub = LVITEMW {
                mask: LVIF_TEXT,
                iItem: idx as INT,
                iSubItem: (col_offset + 1) as INT,
                pszText: txt_w.as_mut_ptr(),
                ..Default::default()
            };
            unsafe {
                SendMessageW(lv, LVM_SETITEMTEXTW, idx, (&raw const sub) as LPARAM);
            }
        }

        // チェック状態（1=未チェック, 2=チェック済み）
        let state_val = if item.enabled { 2 << 12 } else { 1 << 12 };
        let chk_item = LVITEMW {
            mask: LVIF_STATE,
            stateMask: LVIS_STATEIMAGEMASK,
            state: state_val,
            ..Default::default()
        };
        unsafe {
            SendMessageW(lv, LVM_SETITEMSTATE, idx, (&raw const chk_item) as LPARAM);
        }
    }

    if let Some(sel) = select_idx
        && sel < state.config.queue.len()
    {
        let sel_item = LVITEMW {
            mask: LVIF_STATE,
            stateMask: LVIS_SELECTED | LVIS_FOCUSED,
            state: LVIS_SELECTED | LVIS_FOCUSED,
            ..Default::default()
        };
        unsafe {
            SendMessageW(lv, LVM_SETITEMSTATE, sel, (&raw const sel_item) as LPARAM);
            SendMessageW(lv, LVM_ENSUREVISIBLE, sel, 0);
        }
    }
}

pub(super) fn selected_queue_index(lv: HWND) -> Option<usize> {
    let idx = unsafe { SendMessageW(lv, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED) };
    if idx < 0 { None } else { Some(idx as usize) }
}

pub(super) fn sync_exclusion_chip_labels(h: &UiHandles, xd: &str, xf: &str) {
    let chips = [
        (h.btn_xd_git, ".git", true),
        (h.btn_xd_node, "node_modules", true),
        (h.btn_xd_target, "target", true),
        (h.btn_xd_recycle, "$RECYCLE.BIN", true),
        (h.btn_xf_tmp, "*.tmp", false),
        (h.btn_xf_bak, "*.bak", false),
        (h.btn_xf_thumbs, "Thumbs.db", false),
    ];
    for (btn, token, is_xd) in chips {
        let src_text = if is_xd { xd } else { xf };
        let active = has_exclusion_token(src_text, token, is_xd);
        let label = if active {
            format!("✓ {token}")
        } else {
            format!("+{token}")
        };
        if get_window_text(btn) != label {
            set_window_text(btn, &label);
        }
    }
}

pub(super) fn sync_preset_dirty_and_queue_edit_labels(h: &UiHandles, state: &AppState) {
    let save_lbl = if state.is_current_preset_modified() {
        "上書き保存(&M)*"
    } else {
        "上書き保存(&M)"
    };
    if get_window_text(h.btn_preset_save) != save_lbl {
        set_window_text(h.btn_preset_save, save_lbl);
    }

    let upd_lbl = match state.editing_queue_position() {
        Some(pos) => format!("編集中ジョブ #{} を更新(&J)", pos + 1),
        None => "編集中ジョブを更新(&J)".to_string(),
    };
    if get_window_text(h.btn_form_q_update) != upd_lbl {
        set_window_text(h.btn_form_q_update, &upd_lbl);
    }
}

pub(super) fn set_progress_running(h: &UiHandles, state: &AppState) {
    let total = state
        .active_plan
        .as_ref()
        .map_or(1, |p| p.jobs.len().max(1));
    let pos = if total <= 1 {
        35
    } else {
        ((state.current_job_idx * 100 + 50) / total).clamp(10, 95)
    };
    let bar_state = if state.phase == RunPhase::Cancelling {
        PBST_PAUSED
    } else {
        PBST_NORMAL
    };
    unsafe {
        SendMessageW(h.prog_bar, PBM_SETSTATE, bar_state, 0);
        SendMessageW(h.prog_bar, PBM_SETPOS, pos, 0);
    }
}

pub(super) fn set_progress_finished(h: &UiHandles, failed: bool, cancelled: bool) {
    let bar_state = if failed {
        PBST_ERROR
    } else if cancelled {
        PBST_PAUSED
    } else {
        PBST_NORMAL
    };
    unsafe {
        SendMessageW(h.prog_bar, PBM_SETSTATE, bar_state, 0);
        SendMessageW(h.prog_bar, PBM_SETPOS, 100, 0);
    }
}

pub(super) fn sync_form_to_ui(hwnd: HWND, h: &UiHandles, state: &mut AppState) {
    state.is_syncing_ui = true;
    let p = &state.config.last_form;
    set_window_text(h.edit_job_name, &p.name);
    set_window_text(h.edit_src, &p.source);
    set_window_text(h.edit_dst, &p.destination);

    set_checked(h.radio_e, p.copy_mode == CopyMode::IncludeEmpty);
    set_checked(h.radio_s, p.copy_mode == CopyMode::ExcludeEmpty);
    set_checked(h.radio_mir, p.copy_mode == CopyMode::Mirror);
    set_checked(h.radio_move, p.copy_mode == CopyMode::Move);
    update_mode_warning_label(h, p.copy_mode);

    set_checked(h.chk_xj, p.exclude_junctions);
    set_checked(h.chk_fft, p.fat_time_tolerance);
    set_checked(h.chk_z, p.restartable);
    unsafe {
        SendMessageW(h.combo_priv, CB_SETCURSEL, p.backup_mode.to_index(), 0);
    }
    set_checked(h.chk_sec, p.copy_security);

    set_window_text(h.edit_xd, &p.exclude_dirs);
    set_window_text(h.edit_xf, &p.exclude_files);
    set_checked(h.chk_xa_h, p.exclude_hidden);
    set_checked(h.chk_xa_s, p.exclude_system);

    set_checked(h.chk_mt, p.multithread_enabled);
    set_window_text(h.edit_mt, &p.multithread_count.to_string());
    set_window_text(h.edit_retry, &p.retry_count.to_string());
    set_window_text(h.edit_wait, &p.wait_seconds.to_string());

    set_checked(h.chk_autolog, p.auto_save_log);
    set_checked(h.chk_np, p.no_progress);
    set_checked(h.chk_verbose, p.verbose);
    set_window_text(h.edit_extra, &p.extra_args);

    set_checked(h.chk_q_continue, state.config.continue_queue_on_error);
    set_checked(h.chk_shutdown, state.shutdown_after_completion);

    set_window_text(h.edit_preview, &state.current_preview_command());
    set_window_text(h.lbl_status, &state.status_text);
    sync_exclusion_chip_labels(h, &p.exclude_dirs, &p.exclude_files);
    schedule_path_info_refresh(hwnd, h, &p.source, &p.destination, false);
    sync_preset_dirty_and_queue_edit_labels(h, state);
    state.is_syncing_ui = false;
}

pub fn normalize_numeric_value(raw: &str, default: u32, min: u32, max: u32) -> u32 {
    raw.trim().parse::<u32>().unwrap_or(default).clamp(min, max)
}

pub(super) fn sync_normalized_numeric_fields(hwnd: HWND) {
    with_ui(|h| {
        let mut changed = false;
        let specs = [
            (h.edit_mt, 8u32, 1u32, 128u32),
            (h.edit_retry, 3u32, 0u32, 1_000_000u32),
            (h.edit_wait, 5u32, 0u32, 3600u32),
        ];
        for (edit, def, min, max) in specs {
            let cur = get_window_text(edit);
            let norm = normalize_numeric_value(&cur, def, min, max).to_string();
            if cur.trim() != norm {
                with_state_mut(|s| s.is_syncing_ui = true);
                set_window_text(edit, &norm);
                with_state_mut(|s| s.is_syncing_ui = false);
                changed = true;
            }
        }
        if changed {
            capture_form_and_refresh_preview(hwnd, false);
        }
    });
}

pub(super) fn read_form_into_profile(h: &UiHandles, current: &BackupProfile) -> BackupProfile {
    let mut p = current.clone();
    p.name = get_window_text(h.edit_job_name);
    p.source = get_window_text(h.edit_src);
    p.destination = get_window_text(h.edit_dst);
    p.copy_mode = if is_checked(h.radio_s) {
        CopyMode::ExcludeEmpty
    } else if is_checked(h.radio_mir) {
        CopyMode::Mirror
    } else if is_checked(h.radio_move) {
        CopyMode::Move
    } else {
        CopyMode::IncludeEmpty
    };
    p.exclude_junctions = is_checked(h.chk_xj);
    p.fat_time_tolerance = is_checked(h.chk_fft);
    p.restartable = is_checked(h.chk_z);
    let priv_idx = unsafe { SendMessageW(h.combo_priv, CB_GETCURSEL, 0, 0) };
    p.backup_mode = BackupPrivilegeMode::from_index(priv_idx.max(0) as usize);
    p.copy_security = is_checked(h.chk_sec);

    p.exclude_dirs = get_window_text(h.edit_xd);
    p.exclude_files = get_window_text(h.edit_xf);
    p.exclude_hidden = is_checked(h.chk_xa_h);
    p.exclude_system = is_checked(h.chk_xa_s);

    p.multithread_enabled = is_checked(h.chk_mt);
    p.multithread_count = normalize_numeric_value(&get_window_text(h.edit_mt), 8, 1, 128);
    p.retry_count = normalize_numeric_value(&get_window_text(h.edit_retry), 3, 0, 1_000_000);
    p.wait_seconds = normalize_numeric_value(&get_window_text(h.edit_wait), 5, 0, 3600);

    p.auto_save_log = is_checked(h.chk_autolog);
    p.no_progress = is_checked(h.chk_np);
    p.verbose = is_checked(h.chk_verbose);
    p.extra_args = get_window_text(h.edit_extra);
    p
}

pub(super) fn update_mode_warning_label(h: &UiHandles, mode: CopyMode) {
    h.mode_is_destructive.set(mode.is_destructive());
    let text = match mode {
        CopyMode::Mirror => {
            "【警告】/MIR はコピー先にのみ存在するファイルをすべて削除します。実行前にドライラン(/L)で確認してください。"
        }
        CopyMode::Move => {
            "【警告】/MOVE はコピー完了後にコピー元ファイルを削除します。誤指定にご注意ください。"
        }
        CopyMode::IncludeEmpty => "標準差分コピー: サブフォルダを空も含めてコピーします。",
        CopyMode::ExcludeEmpty => {
            "差分コピー: 空のサブフォルダは作成せずファイルのみコピーします。"
        }
    };
    set_window_text(h.lbl_mode_warn, text);
}

pub(super) fn sync_enable_states(hwnd: HWND, h: &UiHandles, state: &AppState) {
    let busy = state.is_busy();
    let q_toolbar = [
        h.btn_q_edit,
        h.btn_q_dup,
        h.btn_q_up,
        h.btn_q_down,
        h.btn_q_del,
        h.btn_q_clear,
        h.btn_q_toggle_all,
    ];
    unsafe {
        for c in h.all_input_and_action_controls() {
            EnableWindow(c, if busy { FALSE } else { TRUE });
        }
        for c in q_toolbar {
            EnableWindow(c, FALSE);
        }
        EnableWindow(h.chk_q_continue, if busy { FALSE } else { TRUE });
        EnableWindow(h.btn_copy_cmd, TRUE);
        EnableWindow(h.btn_export_bat, if busy { FALSE } else { TRUE });
        EnableWindow(h.chk_shutdown, if busy { FALSE } else { TRUE });
        EnableWindow(h.btn_log_copy, TRUE);
        EnableWindow(h.btn_log_open_dir, TRUE);
        EnableWindow(h.btn_log_clear, if busy { FALSE } else { TRUE });

        EnableWindow(
            h.btn_open_src,
            if state.config.last_form.source.trim().is_empty() {
                FALSE
            } else {
                TRUE
            },
        );
        EnableWindow(
            h.btn_open_dst,
            if state.config.last_form.destination.trim().is_empty() {
                FALSE
            } else {
                TRUE
            },
        );

        if !busy {
            let can_swap = !state.config.last_form.source.trim().is_empty()
                && !state.config.last_form.destination.trim().is_empty();
            EnableWindow(h.btn_swap, if can_swap { TRUE } else { FALSE });
            EnableWindow(
                h.edit_mt,
                if state.config.last_form.multithread_enabled {
                    TRUE
                } else {
                    FALSE
                },
            );
            EnableWindow(
                h.btn_preset_del,
                if state.config.profiles.len() > 1 {
                    TRUE
                } else {
                    FALSE
                },
            );
            EnableWindow(
                h.btn_form_q_update,
                if state.editing_queue_id.is_some() {
                    TRUE
                } else {
                    FALSE
                },
            );

            let sel = selected_queue_index(h.lv_queue);
            let q_len = state.config.queue.len();
            EnableWindow(h.btn_q_edit, if sel.is_some() { TRUE } else { FALSE });
            EnableWindow(h.btn_q_dup, if sel.is_some() { TRUE } else { FALSE });
            EnableWindow(
                h.btn_q_up,
                if sel.is_some_and(|i| i > 0) {
                    TRUE
                } else {
                    FALSE
                },
            );
            EnableWindow(
                h.btn_q_down,
                if sel.is_some_and(|i| i + 1 < q_len) {
                    TRUE
                } else {
                    FALSE
                },
            );
            EnableWindow(h.btn_q_del, if sel.is_some() { TRUE } else { FALSE });
            EnableWindow(h.btn_q_clear, if q_len > 0 { TRUE } else { FALSE });
            EnableWindow(h.btn_q_toggle_all, if q_len > 0 { TRUE } else { FALSE });
        }

        let has_q = state.has_enabled_queue_jobs();
        EnableWindow(h.btn_single_dry, if busy { FALSE } else { TRUE });
        EnableWindow(h.btn_single_run, if busy { FALSE } else { TRUE });
        EnableWindow(h.btn_q_dry, if !busy && has_q { TRUE } else { FALSE });
        EnableWindow(h.btn_q_run, if !busy && has_q { TRUE } else { FALSE });
        EnableWindow(h.btn_stop, if busy { TRUE } else { FALSE });

        let focused = GetFocus();
        if focused == 0 || IsWindowEnabled(focused) == 0 {
            let fallback = if busy {
                h.btn_stop
            } else {
                match h.active_tab {
                    1 => h.lv_queue,
                    2 => h.edit_log,
                    _ => h.combo_preset,
                }
            };
            SetFocus(fallback);
        }
    }
    sync_menu_state(hwnd, h.menus, state.is_elevated, busy);
}

pub(super) fn append_log_lines(log_edit: HWND, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push_str("\r\n");
    }
    let wide = to_wide(&text);
    let add_chars = (wide.len().saturating_sub(1)) as u32;
    unsafe {
        let mut sel_start: DWORD = 0;
        let mut sel_end: DWORD = 0;
        SendMessageW(
            log_edit,
            EM_GETSEL,
            (&raw mut sel_start) as WPARAM,
            (&raw mut sel_end) as LPARAM,
        );
        let mut prev_len = GetWindowTextLengthW(log_edit).max(0) as u32;
        let at_end = sel_start == sel_end && sel_end >= prev_len;
        let mut trimmed_chars: u32 = 0;

        // 追記前に文字数上限を超えないよう先頭行をトリミングする
        if prev_len.saturating_add(add_chars) >= MAX_GUI_LOG_CHARS {
            let need_free = prev_len
                .saturating_add(add_chars)
                .saturating_sub(MAX_GUI_LOG_CHARS / 2);
            let total_lines = SendMessageW(log_edit, EM_GETLINECOUNT, 0, 0) as i32;
            let mut cut_char_idx: i32 = 0;
            for line_idx in 1..total_lines {
                let idx = SendMessageW(log_edit, EM_LINEINDEX, line_idx as WPARAM, 0) as i32;
                if idx > 0 {
                    cut_char_idx = idx;
                    if (idx as u32) >= need_free {
                        break;
                    }
                }
            }
            if cut_char_idx <= 0 {
                cut_char_idx = prev_len as i32;
            }
            let empty_w = to_wide("");
            SendMessageW(log_edit, EM_SETSEL, 0, cut_char_idx as LPARAM);
            SendMessageW(log_edit, EM_REPLACESEL, 0, empty_w.as_ptr() as LPARAM);
            trimmed_chars = trimmed_chars.saturating_add(cut_char_idx as u32);
            prev_len = GetWindowTextLengthW(log_edit).max(0) as u32;
        }

        SendMessageW(log_edit, EM_SETSEL, prev_len as WPARAM, prev_len as LPARAM);
        SendMessageW(log_edit, EM_REPLACESEL, 0, wide.as_ptr() as LPARAM);

        let total_lines = SendMessageW(log_edit, EM_GETLINECOUNT, 0, 0) as i32;
        if total_lines > MAX_GUI_LOG_LINES {
            let trim_line = total_lines - MAX_GUI_LOG_LINES;
            let char_idx = SendMessageW(log_edit, EM_LINEINDEX, trim_line as WPARAM, 0);
            if char_idx > 0 {
                trimmed_chars = trimmed_chars.saturating_add(char_idx as u32);
                let empty_w = to_wide("");
                SendMessageW(log_edit, EM_SETSEL, 0, char_idx as LPARAM);
                SendMessageW(log_edit, EM_REPLACESEL, 0, empty_w.as_ptr() as LPARAM);
            }
        }

        if at_end {
            let new_len = GetWindowTextLengthW(log_edit);
            SendMessageW(log_edit, EM_SETSEL, new_len as WPARAM, new_len as LPARAM);
            SendMessageW(log_edit, EM_SCROLLCARET, 0, 0);
        } else {
            let restored_start = sel_start.saturating_sub(trimmed_chars);
            let restored_end = sel_end.saturating_sub(trimmed_chars);
            SendMessageW(
                log_edit,
                EM_SETSEL,
                restored_start as WPARAM,
                restored_end as LPARAM,
            );
        }
    }
}

pub(super) fn switch_to_tab(h: &mut UiHandles, tab_idx: usize) {
    h.active_tab = tab_idx;
    unsafe {
        SendMessageW(h.tab_main, TCM_SETCURSEL, tab_idx, 0);
    }
    set_tab_visibility(h, tab_idx);
}

pub(crate) fn select_first_enabled_target<T: Copy>(candidates: &[(T, bool)]) -> Option<T> {
    candidates.iter().find(|(_, ok)| *ok).map(|(t, _)| *t)
}

pub(super) fn switch_to_tab_with_focus(h: &mut UiHandles, tab_idx: usize) {
    let clamped = tab_idx.min(2);
    switch_to_tab(h, clamped);
    let candidates: Vec<(HWND, bool)> = match clamped {
        0 => vec![h.edit_src, h.btn_stop, h.edit_log],
        1 => vec![h.lv_queue, h.btn_stop, h.edit_log],
        _ => vec![h.edit_log, h.btn_stop],
    }
    .into_iter()
    .map(|c| {
        let usable = c != 0 && unsafe { IsWindowEnabled(c) != 0 && IsWindowVisible(c) != 0 };
        (c, usable)
    })
    .collect();
    if let Some(target) = select_first_enabled_target(&candidates) {
        unsafe {
            SetFocus(target);
        }
    }
}

pub(super) fn append_semicolon_token(edit: HWND, token: &str, is_xd: bool) {
    let cur = get_window_text(edit);
    let new_val = append_exclusion_token(&cur, token, is_xd);
    if new_val != cur {
        set_window_text(edit, &new_val);
    }
}

pub(super) fn toggle_exclusion_token_in_edit(edit: HWND, token: &str, is_xd: bool) {
    let cur = get_window_text(edit);
    let (new_val, _) = toggle_exclusion_token(&cur, token, is_xd);
    set_window_text(edit, &new_val);
}

pub(super) fn focus_validation_field(h: &mut UiHandles, field: FocusField) {
    let target = match field {
        FocusField::Source => h.edit_src,
        FocusField::Destination => h.edit_dst,
        FocusField::ExtraArgs => {
            switch_to_tab(h, 0);
            h.edit_extra
        }
        FocusField::QueueList => {
            switch_to_tab(h, 1);
            h.lv_queue
        }
        FocusField::BackupMode => {
            switch_to_tab(h, 0);
            h.combo_priv
        }
    };
    unsafe {
        SetFocus(target);
    }
}
