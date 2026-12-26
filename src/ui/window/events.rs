use super::*;

pub(super) fn schedule_path_info_refresh(
    hwnd: HWND,
    h: &UiHandles,
    source: &str,
    destination: &str,
    debounce: bool,
) {
    let generation = h.path_check_gen.get().wrapping_add(1);
    h.path_check_gen.set(generation);

    if source.trim().is_empty() && destination.trim().is_empty() {
        unsafe {
            KillTimer(hwnd, TIMER_ID_PATH_CHECK);
        }
        if let Ok(mut rx_slot) = h.path_check_rx.try_borrow_mut() {
            *rx_slot = None;
        }
        let (msg, is_warn) = describe_paths_status("", "");
        h.path_info_is_warn.set(is_warn);
        h.path_info_is_ok.set(false);
        if get_window_text(h.lbl_path_info) != msg {
            set_window_text(h.lbl_path_info, &msg);
        }
        return;
    }

    if let Ok(mut pending) = h.pending_paths.try_borrow_mut() {
        *pending = (source.to_string(), destination.to_string());
    }
    if debounce {
        unsafe {
            SetTimer(hwnd, TIMER_ID_PATH_CHECK, 250, 0);
        }
    } else {
        unsafe {
            KillTimer(hwnd, TIMER_ID_PATH_CHECK);
        }
        spawn_path_check_worker(hwnd, h);
    }
}

pub(super) fn spawn_path_check_worker(hwnd: HWND, h: &UiHandles) {
    let generation = h.path_check_gen.get();
    let Ok((src, dst)) = h.pending_paths.try_borrow().map(|p| p.clone()) else {
        return;
    };
    let (tx, rx) = mpsc::channel();
    if let Ok(mut rx_slot) = h.path_check_rx.try_borrow_mut() {
        *rx_slot = Some(rx);
    } else {
        return;
    }
    std::thread::spawn(move || {
        let (msg, is_warn) = describe_paths_status(&src, &dst);
        let _ = tx.send((generation, msg, is_warn));
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd, WM_APP_PATH_STATUS, 0, 0);
            }
        }
    });
}

pub(super) fn apply_path_status_result(h: &UiHandles) {
    let mut latest: Option<(u64, String, bool)> = None;
    if let Ok(rx_guard) = h.path_check_rx.try_borrow()
        && let Some(rx) = rx_guard.as_ref()
    {
        while let Ok(item) = rx.try_recv() {
            latest = Some(item);
        }
    }
    let Some((generation, msg, is_warn)) = latest else {
        return;
    };
    if generation != h.path_check_gen.get() {
        return;
    }
    let src_non_empty = h
        .pending_paths
        .try_borrow()
        .is_ok_and(|p| !p.0.trim().is_empty());
    let is_ok = !is_warn && src_non_empty;
    h.path_info_is_warn.set(is_warn);
    h.path_info_is_ok.set(is_ok);
    if get_window_text(h.lbl_path_info) != msg {
        set_window_text(h.lbl_path_info, &msg);
    }
    unsafe {
        InvalidateRect(h.lbl_path_info, null_mut(), TRUE);
    }
}

pub(super) fn refresh_enable_states_only(hwnd: HWND) {
    with_ui_and_state(|h, s| sync_enable_states(hwnd, h, s));
}

pub(super) fn capture_form_and_refresh_preview(hwnd: HWND, refresh_paths: bool) {
    with_ui(|h| {
        with_state_mut(|state| {
            if state.is_syncing_ui {
                return;
            }
            state.config.last_form = read_form_into_profile(h, &state.config.last_form);
            state.config.continue_queue_on_error = is_checked(h.chk_q_continue);
            state.shutdown_after_completion = is_checked(h.chk_shutdown);
            update_mode_warning_label(h, state.config.last_form.copy_mode);
            set_window_text(h.edit_preview, &state.current_preview_command());
            sync_exclusion_chip_labels(
                h,
                &state.config.last_form.exclude_dirs,
                &state.config.last_form.exclude_files,
            );
            if refresh_paths {
                schedule_path_info_refresh(
                    hwnd,
                    h,
                    &state.config.last_form.source,
                    &state.config.last_form.destination,
                    true,
                );
            }
            sync_preset_dirty_and_queue_edit_labels(h, state);
            sync_enable_states(hwnd, h, state);
        });
    });
}

pub(super) fn handle_runner_notify(hwnd: HWND) {
    let Some((new_lines, finished_report, queue_updated)) =
        with_state_mut(|state| state.process_runner_events(hwnd, WM_APP_RUNNER_EVENT))
    else {
        return;
    };

    with_ui(|h| {
        append_log_lines(h.edit_log, &new_lines);
        with_state_mut(|state| {
            if queue_updated {
                state.is_syncing_ui = true;
                let sel = selected_queue_index(h.lv_queue);
                sync_queue_listview(h, state, sel);
                state.is_syncing_ui = false;
            }
            if let Some(ref report) = finished_report {
                let is_dry_run = report.summary.summary_line.contains("テスト実行");
                let status_with_stats = if let Some(stats) =
                    crate::domain::exit_code::parse_robocopy_stats(&state.full_log_lines)
                {
                    format!(
                        "{} | {}",
                        report.summary.summary_line,
                        stats.format_summary_brief(is_dry_run)
                    )
                } else {
                    report.summary.summary_line.clone()
                };
                state.status_text = status_with_stats.clone();
                set_window_text(h.lbl_status, &status_with_stats);
                crate::ui::uia::announce(hwnd, &status_with_stats);
                set_progress_finished(
                    h,
                    report.summary.failed_jobs > 0,
                    report.summary.summary_line.contains("中断"),
                );
                let cur_focus = unsafe { GetFocus() };
                let move_focus_to_log = cur_focus == 0 || cur_focus == h.btn_stop;
                sync_enable_states(hwnd, h, state);
                if move_focus_to_log {
                    unsafe {
                        SetFocus(h.edit_log);
                    }
                }
            } else {
                set_window_text(h.lbl_status, &state.formatted_running_status());
                if queue_updated || state.phase == RunPhase::Cancelling {
                    set_progress_running(h, state);
                }
            }
        });
    });

    // ここからモーダル表示は必ず AppState 借用解放後に実行する（RefCell再入保護）
    if let Some(report) = finished_report {
        unsafe {
            KillTimer(hwnd, TIMER_ID_STATUS);
        }
        let closing = with_state(|s| s.closing_after_cancel).unwrap_or(false);
        if closing {
            unsafe {
                KillTimer(hwnd, TIMER_ID_CLOSE_WAIT);
                DestroyWindow(hwnd);
            }
            return;
        }
        if report.summary.allow_shutdown {
            // シャットダウン前に設定ファイルを確実にフラッシュ・保存する
            with_state(|state| {
                let _ = save_config(&state.paths.config_path, &state.config);
            });
            match show_shutdown_countdown_dialog(hwnd) {
                ShutdownDialogOutcome::Proceed => {
                    with_ui(|h| {
                        append_log_lines(
                            h.edit_log,
                            &["[通知] PCのシャットダウンを実行します。".to_string()],
                        );
                    });
                    if let Err(err) = execute_system_shutdown() {
                        with_ui(|h| {
                            append_log_lines(
                                h.edit_log,
                                &[format!("[エラー] シャットダウン失敗: {err}")],
                            );
                        });
                        show_error_box(hwnd, "シャットダウン失敗", &err);
                    } else {
                        unsafe {
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        }
                    }
                }
                ShutdownDialogOutcome::CancelledByUser => {
                    with_ui(|h| {
                        append_log_lines(
                            h.edit_log,
                            &["[通知] シャットダウンはキャンセルされました。".to_string()],
                        );
                    });
                }
                ShutdownDialogOutcome::CancelledBySleepJump => {
                    with_ui(|h| {
                        append_log_lines(
                            h.edit_log,
                            &["[通知] スリープ復帰または長時間停止を検知したため、シャットダウンを自動中止しました。".to_string()],
                        );
                    });
                }
            }
        } else if report.summary.failed_jobs > 0 {
            show_error_box(
                hwnd,
                "バックアップ異常終了",
                &format!(
                    "{}\n\n詳細ログを確認してください。",
                    report.summary.summary_line
                ),
            );
        }
    }
}

pub(super) fn is_point_in_ctrl(ctrl: HWND, screen_pt: POINT) -> bool {
    let mut rc = RECT::default();
    unsafe { GetWindowRect(ctrl, &raw mut rc) != 0 && PtInRect(&raw const rc, screen_pt) != 0 }
}

pub(super) fn handle_drop_files(hwnd: HWND, h_drop: HDROP) {
    let mut pt = POINT::default();
    let count = unsafe { DragQueryFileW(h_drop, u32::MAX, null_mut(), 0) }.min(MAX_DROPPED_FILES);
    let mut dropped = Vec::with_capacity(count as usize);
    let mut buf = vec![0u16; 32768];
    for idx in 0..count {
        let len = unsafe { DragQueryFileW(h_drop, idx, buf.as_mut_ptr(), buf.len() as UINT) };
        if len > 0 {
            let p = String::from_utf16_lossy(&buf[..len as usize]);
            if !p.is_empty() {
                dropped.push(p);
            }
        }
    }
    unsafe {
        DragQueryPoint(h_drop, &raw mut pt);
        ClientToScreen(hwnd, &raw mut pt);
        DragFinish(h_drop);
    }

    if dropped.is_empty() || with_state(AppState::is_busy).unwrap_or(true) {
        return;
    }

    let Some((active_tab, edit_src, edit_dst, edit_xd, edit_xf)) =
        with_ui(|h| (h.active_tab, h.edit_src, h.edit_dst, h.edit_xd, h.edit_xf))
    else {
        return;
    };

    let to_dir_string = |raw: &str| -> Option<String> {
        let p = Path::new(raw);
        if p.is_dir() {
            Some(raw.to_string())
        } else {
            p.parent()
                .map(|par| par.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
        }
    };

    let mut changed = false;
    if active_tab == 0 && is_point_in_ctrl(edit_xd, pt) {
        for raw in &dropped {
            if let Some(dir) = to_dir_string(raw) {
                append_semicolon_token(edit_xd, &dir, true);
                changed = true;
            }
        }
    } else if active_tab == 0 && is_point_in_ctrl(edit_xf, pt) {
        for raw in &dropped {
            if let Some(name) = Path::new(raw)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                && !name.is_empty()
            {
                append_semicolon_token(edit_xf, &name, false);
                changed = true;
            }
        }
    } else if is_point_in_ctrl(edit_src, pt) {
        if let Some(dir) = to_dir_string(&dropped[0]) {
            set_window_text(edit_src, &dir);
            changed = true;
        }
    } else if is_point_in_ctrl(edit_dst, pt) {
        if let Some(dir) = to_dir_string(&dropped[0]) {
            set_window_text(edit_dst, &dir);
            changed = true;
        }
    } else {
        let mut dirs = Vec::new();
        for raw in &dropped {
            if let Some(dir) = to_dir_string(raw)
                && !dirs.iter().any(|d: &String| d.eq_ignore_ascii_case(&dir))
            {
                dirs.push(dir);
                if dirs.len() >= 2 {
                    break;
                }
            }
        }
        if dirs.len() >= 2 {
            set_window_text(edit_src, &dirs[0]);
            set_window_text(edit_dst, &dirs[1]);
            changed = true;
        } else if let Some(dir) = dirs.first() {
            let target = if get_window_text(edit_src).trim().is_empty() {
                edit_src
            } else if get_window_text(edit_dst).trim().is_empty() {
                edit_dst
            } else {
                edit_src
            };
            set_window_text(target, dir);
            changed = true;
        }
    }

    if changed {
        capture_form_and_refresh_preview(hwnd, true);
    }
}

pub(super) fn handle_queue_context_menu(hwnd: HWND, target: HWND, lparam: LPARAM) -> bool {
    let Some(lv) = with_ui(|h| h.lv_queue) else {
        return false;
    };
    if target != lv {
        return false;
    }

    let (busy, q_len) = with_state(|s| (s.is_busy(), s.config.queue.len())).unwrap_or((true, 0));
    if busy {
        return true;
    }

    let raw_x = (lparam & 0xFFFF) as i16 as i32;
    let raw_y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
    let screen_pt = if raw_x == -1 && raw_y == -1 {
        let mut pt = if let Some(sel_idx) = selected_queue_index(lv) {
            let mut rc = RECT {
                left: LVIR_BOUNDS,
                ..Default::default()
            };
            unsafe {
                SendMessageW(lv, LVM_GETITEMRECT, sel_idx, (&raw mut rc) as LPARAM);
            }
            POINT {
                x: rc.left + 16,
                y: (rc.top + rc.bottom) / 2,
            }
        } else {
            POINT { x: 16, y: 16 }
        };
        unsafe {
            ClientToScreen(lv, &raw mut pt);
        }
        pt
    } else {
        let mut client_pt = POINT { x: raw_x, y: raw_y };
        unsafe {
            ScreenToClient(lv, &raw mut client_pt);
            let mut hti = LVHITTESTINFO {
                pt: client_pt,
                ..Default::default()
            };
            let hit = SendMessageW(lv, LVM_HITTEST, 0, (&raw mut hti) as LPARAM) as i32;
            if hit >= 0 {
                let mut lvi = LVITEMW {
                    stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                    state: LVIS_SELECTED | LVIS_FOCUSED,
                    ..Default::default()
                };
                SendMessageW(lv, LVM_SETITEMSTATE, hit as usize, (&raw mut lvi) as LPARAM);
            }
        }
        POINT { x: raw_x, y: raw_y }
    };

    let sel = selected_queue_index(lv);
    let has_sel = sel.is_some();
    let can_up = sel.is_some_and(|i| i > 0);
    let can_down = sel.is_some_and(|i| i + 1 < q_len);
    let has_any = q_len > 0;

    let cmd = unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return true;
        }
        let append_item = |id: u32, label: &str, enabled: bool| {
            let flags = MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED };
            let w = to_wide(label);
            AppendMenuW(menu, flags, id as usize, w.as_ptr());
        };
        append_item(IDM_Q_EDIT, "編集(&E)", has_sel);
        append_item(IDM_Q_RUN, "実行（バックアップ開始）(&R)", has_sel);
        append_item(IDM_Q_DRY, "テスト(/L)で実行(&T)", has_sel);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        append_item(IDM_Q_UP, "上へ移動(&U)", can_up);
        append_item(IDM_Q_DOWN, "下へ移動(&D)", can_down);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        append_item(IDM_Q_DEL, "削除(&X)", has_sel);
        append_item(IDM_Q_CLEAR, "キュー全消去(&C)", has_any);

        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            screen_pt.x,
            screen_pt.y,
            0,
            hwnd,
            std::ptr::null(),
        ) as u32;
        DestroyMenu(menu);
        chosen
    };

    match cmd {
        IDM_Q_EDIT => handle_queue_load(hwnd),
        IDM_Q_RUN => handle_start_queue_item_execution(hwnd, false),
        IDM_Q_DRY => handle_start_queue_item_execution(hwnd, true),
        IDM_Q_UP => handle_queue_move(hwnd, -1),
        IDM_Q_DOWN => handle_queue_move(hwnd, 1),
        IDM_Q_DEL => handle_queue_delete(hwnd),
        IDM_Q_CLEAR => handle_queue_clear(hwnd),
        _ => {}
    }
    true
}
