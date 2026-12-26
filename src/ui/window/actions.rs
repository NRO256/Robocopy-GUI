use super::*;

pub(super) fn handle_command(hwnd: HWND, wparam: WPARAM) {
    let id = wparam & 0xFFFF;
    let code = ((wparam >> 16) & 0xFFFF) as WORD;

    // フォーム入力変更系
    if matches!(
        id,
        IDC_EDIT_JOB_NAME
            | IDC_EDIT_XD
            | IDC_EDIT_XF
            | IDC_EDIT_MT
            | IDC_EDIT_RETRY
            | IDC_EDIT_WAIT
            | IDC_EDIT_EXTRA_ARGS
    ) && code == EN_CHANGE
    {
        capture_form_and_refresh_preview(hwnd, false);
        return;
    }

    if matches!(id, IDC_EDIT_SRC | IDC_EDIT_DST) && code == EN_CHANGE {
        capture_form_and_refresh_preview(hwnd, true);
        return;
    }

    if matches!(id, IDC_EDIT_MT | IDC_EDIT_RETRY | IDC_EDIT_WAIT) && code == EN_KILLFOCUS {
        let syncing = with_state(|s| s.is_syncing_ui).unwrap_or(false);
        if !syncing {
            sync_normalized_numeric_fields(hwnd);
        }
        return;
    }

    if matches!(
        id,
        IDC_RADIO_MODE_E
            | IDC_RADIO_MODE_S
            | IDC_RADIO_MODE_MIR
            | IDC_RADIO_MODE_MOVE
            | IDC_CHK_XJ
            | IDC_CHK_FFT
            | IDC_CHK_Z
            | IDC_CHK_SEC
            | IDC_CHK_XA_H
            | IDC_CHK_XA_S
            | IDC_CHK_MT
            | IDC_CHK_AUTOLOG
            | IDC_CHK_NP
            | IDC_CHK_VERBOSE
            | IDC_CHK_Q_CONTINUE
            | IDC_CHK_SHUTDOWN
    ) && code == BN_CLICKED
    {
        capture_form_and_refresh_preview(hwnd, false);
        return;
    }

    if id == IDC_COMBO_BACKUP_PRIV && code == CBN_SELCHANGE {
        capture_form_and_refresh_preview(hwnd, false);
        return;
    }

    let is_busy = with_state(AppState::is_busy).unwrap_or(false);

    if id == IDC_COMBO_PRESET && code == CBN_SELCHANGE {
        if is_busy {
            return;
        }
        with_ui(|h| {
            let sel = unsafe { SendMessageW(h.combo_preset, CB_GETCURSEL, 0, 0) };
            if sel >= 0 {
                with_state_mut(|state| {
                    state.select_preset(sel as usize);
                    sync_form_to_ui(hwnd, h, state);
                    sync_enable_states(hwnd, h, state);
                });
            }
        });
        return;
    }

    // コントロール由来コマンド（ID >= 2000）はクリック通知（BN_CLICKED）のみ受理する
    if id >= 2000 && code != BN_CLICKED {
        return;
    }

    match id {
        x if x == IDM_FILE_SAVE as usize => {
            if !is_busy {
                handle_save_config(hwnd);
            }
        }
        x if x == IDM_FILE_EXPORT_BAT as usize || x == IDC_BTN_EXPORT_BAT => {
            if !is_busy {
                handle_export_bat(hwnd);
            }
        }
        x if x == IDM_FILE_OPEN_LOGS as usize || x == IDC_BTN_LOG_OPEN_DIR => {
            handle_open_logs(hwnd);
        }
        x if x == IDM_FILE_EXIT as usize => unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        },
        x if x == IDM_TOOL_RESTART_ADMIN as usize => {
            if !is_busy {
                handle_restart_as_admin(hwnd);
            }
        }
        x if x == IDM_HELP_EXIT_CODES as usize => show_exit_code_help(hwnd),
        x if x == IDM_HELP_PORTAL as usize => {
            crate::ui::dialogs::open_https_url(hwnd, "https://nro256.github.io/portal/");
        }
        x if x == IDM_HELP_RELEASES as usize => {
            crate::ui::dialogs::open_https_url(
                hwnd,
                "https://github.com/NRO256/Robocopy-GUI/releases",
            );
        }
        x if x == IDM_HELP_ABOUT as usize => handle_about(hwnd),
        x if (IDM_PRESET_RUN_BASE as usize
            ..(IDM_PRESET_RUN_BASE + MAX_PRESET_MENU_ITEMS) as usize)
            .contains(&x) =>
        {
            if !is_busy {
                handle_run_preset_by_index(hwnd, x - IDM_PRESET_RUN_BASE as usize);
            }
        }

        IDC_BTN_PRESET_NEW if !is_busy => handle_preset_new(hwnd),
        IDC_BTN_PRESET_SAVE if !is_busy => handle_preset_overwrite(hwnd),
        IDC_BTN_PRESET_DEL if !is_busy => handle_preset_delete(hwnd),

        IDC_BTN_BROWSE_SRC if !is_busy => {
            browse_and_set_folder(hwnd, "コピー元フォルダを選択", |h| h.edit_src)
        }
        IDC_BTN_BROWSE_DST if !is_busy => {
            browse_and_set_folder(hwnd, "コピー先フォルダを選択", |h| h.edit_dst)
        }
        IDC_BTN_OPEN_SRC => handle_open_path_in_explorer(hwnd, |h| h.edit_src),
        IDC_BTN_OPEN_DST => handle_open_path_in_explorer(hwnd, |h| h.edit_dst),
        IDC_BTN_SWAP if !is_busy => {
            with_ui(|h| {
                with_state_mut(|state| {
                    state.swap_source_and_dest();
                    sync_form_to_ui(hwnd, h, state);
                    sync_enable_states(hwnd, h, state);
                });
            });
        }

        IDC_BTN_XD_BROWSE if !is_busy => {
            let init_src = with_ui(|h| get_window_text(h.edit_src));
            if let Some(p) = pick_folder(hwnd, "除外するフォルダを選択", init_src.as_deref())
            {
                quick_add_exclusion(hwnd, &p, true);
            }
        }
        IDC_BTN_XD_GIT if !is_busy => quick_toggle_exclusion(hwnd, ".git", true),
        IDC_BTN_XD_NODE if !is_busy => quick_toggle_exclusion(hwnd, "node_modules", true),
        IDC_BTN_XD_TARGET if !is_busy => quick_toggle_exclusion(hwnd, "target", true),
        IDC_BTN_XD_RECYCLE if !is_busy => quick_toggle_exclusion(hwnd, "$RECYCLE.BIN", true),
        IDC_BTN_XF_TMP if !is_busy => quick_toggle_exclusion(hwnd, "*.tmp", false),
        IDC_BTN_XF_BAK if !is_busy => quick_toggle_exclusion(hwnd, "*.bak", false),
        IDC_BTN_XF_THUMBS if !is_busy => quick_toggle_exclusion(hwnd, "Thumbs.db", false),

        IDC_BTN_Q_NEW | IDC_BTN_FORM_Q_ADD if !is_busy => handle_queue_add(hwnd),
        IDC_BTN_FORM_Q_UPDATE if !is_busy => handle_queue_update(hwnd),
        IDC_BTN_Q_EDIT if !is_busy => handle_queue_load(hwnd),
        IDC_BTN_Q_DUP if !is_busy => handle_queue_duplicate(hwnd),
        IDC_BTN_Q_UP if !is_busy => handle_queue_move(hwnd, -1),
        IDC_BTN_Q_DOWN if !is_busy => handle_queue_move(hwnd, 1),
        IDC_BTN_Q_DEL if !is_busy => handle_queue_delete(hwnd),
        IDC_BTN_Q_CLEAR if !is_busy => handle_queue_clear(hwnd),
        IDC_BTN_Q_TOGGLE_ALL if !is_busy => handle_queue_toggle_all(hwnd),

        IDC_BTN_LOG_COPY => handle_log_copy(hwnd),
        IDC_BTN_LOG_CLEAR if !is_busy => {
            with_ui(|h| set_window_text(h.edit_log, ""));
            with_state_mut(AppState::clear_log_buffer);
        }

        IDC_BTN_COPY_CMD => handle_copy_command(hwnd),
        IDC_BTN_RUN_SINGLE_DRY if !is_busy => handle_start_execution(hwnd, false, true),
        IDC_BTN_RUN_SINGLE if !is_busy => handle_start_execution(hwnd, false, false),
        IDC_BTN_RUN_Q_DRY if !is_busy => handle_start_execution(hwnd, true, true),
        IDC_BTN_RUN_Q if !is_busy => handle_start_execution(hwnd, true, false),
        IDC_BTN_STOP => {
            with_state_mut(AppState::request_cancel);
        }
        _ => {}
    }
}

pub(super) fn browse_and_set_folder(hwnd: HWND, title: &str, target: impl Fn(&UiHandles) -> HWND) {
    let initial = with_ui(|h| get_window_text(target(h)));
    if let Some(p) = pick_folder(hwnd, title, initial.as_deref()) {
        with_ui(|h| set_window_text(target(h), &p));
        capture_form_and_refresh_preview(hwnd, true);
    }
}

pub(super) fn handle_open_path_in_explorer(hwnd: HWND, target: impl FnOnce(&UiHandles) -> HWND) {
    let Some(path) = with_ui(|h| get_window_text(target(h))) else {
        return;
    };
    if is_unc_path(&path)
        && !confirm_yes_no(
            hwnd,
            "ネットワーク共有の参照確認",
            &format!(
                "UNC ネットワークパスをエクスプローラーで開きますか？\n\
                 （到達時に SMB 認証が行われる場合があります）\n\n{}",
                path.trim()
            ),
        )
    {
        return;
    }
    if let Err(err) = open_folder_or_parent_in_explorer(hwnd, &path) {
        show_warning_box(hwnd, "フォルダを開く", &err);
    }
}

pub(super) fn quick_add_exclusion(hwnd: HWND, token: &str, is_xd: bool) {
    with_ui(|h| {
        let edit = if is_xd { h.edit_xd } else { h.edit_xf };
        append_semicolon_token(edit, token, is_xd);
    });
    capture_form_and_refresh_preview(hwnd, false);
}

pub(super) fn quick_toggle_exclusion(hwnd: HWND, token: &str, is_xd: bool) {
    with_ui(|h| {
        let edit = if is_xd { h.edit_xd } else { h.edit_xf };
        toggle_exclusion_token_in_edit(edit, token, is_xd);
    });
    capture_form_and_refresh_preview(hwnd, false);
}

pub(super) fn handle_save_config(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    let res = with_state(|state| save_config(&state.paths.config_path, &state.config))
        .unwrap_or_else(|| Err("状態を取得できませんでした。".to_string()));
    match res {
        Ok(()) => {
            crate::ui::uia::announce(hwnd, "現在の設定とキューを保存しました。");
            show_info_box(hwnd, "設定保存", "現在の設定とキューを保存しました。");
        }
        Err(e) => show_error_box(hwnd, "保存エラー", &e),
    }
}

pub(super) fn handle_preset_new(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    let cur_name = with_state(|s| s.config.last_form.name.clone())
        .unwrap_or_else(|| "新規プリセット".to_string());
    let Some(new_name) = prompt_preset_name(hwnd, &cur_name) else {
        return;
    };
    let mut err_msg = None;
    with_ui(|h| {
        with_state_mut(|state| {
            if let Err(e) = state.save_as_new_preset(new_name) {
                err_msg = Some(e);
            } else {
                sync_presets_combo(hwnd, h, state);
                sync_form_to_ui(hwnd, h, state);
                sync_enable_states(hwnd, h, state);
            }
        });
    });
    if let Some(e) = err_msg {
        show_error_box(hwnd, "プリセット保存エラー", &e);
    } else {
        crate::ui::uia::announce(hwnd, "新規プリセットを保存しました。");
    }
}

pub(super) fn handle_preset_overwrite(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    let res = with_state_mut(AppState::overwrite_current_preset)
        .unwrap_or_else(|| Err("状態を取得できませんでした。".to_string()));
    match res {
        Ok(()) => {
            with_ui_and_state(sync_preset_dirty_and_queue_edit_labels);
            crate::ui::uia::announce(hwnd, "選択中のプリセットを上書き保存しました。");
            show_info_box(
                hwnd,
                "上書き保存",
                "選択中のプリセットを更新・保存しました。",
            );
        }
        Err(e) => show_error_box(hwnd, "保存エラー", &e),
    }
}

pub(super) fn handle_preset_delete(hwnd: HWND) {
    if !confirm_yes_no(hwnd, "プリセット削除", "選択中のプリセットを削除しますか？")
    {
        return;
    }
    let mut err_msg = None;
    with_ui(|h| {
        with_state_mut(|state| {
            if let Err(e) = state.delete_current_preset() {
                err_msg = Some(e);
            } else {
                sync_presets_combo(hwnd, h, state);
                sync_form_to_ui(hwnd, h, state);
                sync_enable_states(hwnd, h, state);
            }
        });
    });
    if let Some(e) = err_msg {
        show_error_box(hwnd, "削除エラー", &e);
    } else {
        crate::ui::uia::announce(hwnd, "プリセットを削除しました。");
    }
}

pub(super) fn handle_run_preset_by_index(hwnd: HWND, idx: usize) {
    let mut selected = false;
    with_ui(|h| {
        with_state_mut(|state| {
            if state.is_busy() || idx >= state.config.profiles.len() {
                return;
            }
            state.select_preset(idx);
            state.is_syncing_ui = true;
            unsafe {
                SendMessageW(h.combo_preset, CB_SETCURSEL, idx, 0);
            }
            sync_form_to_ui(hwnd, h, state);
            sync_enable_states(hwnd, h, state);
            state.is_syncing_ui = false;
            selected = true;
        });
    });
    if selected {
        handle_start_execution(hwnd, false, false);
    }
}

pub(super) fn handle_queue_add(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    with_ui_and_state_mut(|h, state| {
        let new_idx = state.add_current_to_queue();
        state.is_syncing_ui = true;
        sync_queue_listview(h, state, Some(new_idx));
        state.is_syncing_ui = false;
        sync_preset_dirty_and_queue_edit_labels(h, state);
        sync_enable_states(hwnd, h, state);
        switch_to_tab(h, 1);
        unsafe {
            SetFocus(h.lv_queue);
        }
        crate::ui::uia::announce(
            hwnd,
            &format!("キューの {} 番目へ追加しました。", new_idx + 1),
        );
    });
}

pub(super) fn handle_queue_update(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    let updated = with_ui_and_state_mut(|h, state| {
        let idx = state.update_editing_queue_item()?;
        state.is_syncing_ui = true;
        sync_queue_listview(h, state, Some(idx));
        state.is_syncing_ui = false;
        sync_preset_dirty_and_queue_edit_labels(h, state);
        sync_enable_states(hwnd, h, state);
        switch_to_tab(h, 1);
        unsafe {
            SetFocus(h.lv_queue);
        }
        Some(idx)
    })
    .flatten();
    if updated.is_none() {
        show_warning_box(
            hwnd,
            "ジョブ更新",
            "更新対象のキュージョブが見つかりません。",
        );
    }
}

pub(super) fn handle_queue_load(hwnd: HWND) {
    let Some(idx) = with_ui(|h| selected_queue_index(h.lv_queue)).flatten() else {
        show_warning_box(hwnd, "キュー読込", "読み込むキュー項目を選択してください。");
        return;
    };
    with_ui_and_state_mut(|h, state| {
        if state.load_queue_item_to_form(idx) {
            sync_form_to_ui(hwnd, h, state);
            sync_enable_states(hwnd, h, state);
        }
        switch_to_tab(h, 0);
        unsafe {
            SetFocus(h.edit_src);
        }
    });
}

pub(super) fn handle_queue_duplicate(hwnd: HWND) {
    let Some(idx) = with_ui(|h| selected_queue_index(h.lv_queue)).flatten() else {
        return;
    };
    with_ui_and_state_mut(|h, state| {
        if let Some(new_idx) = state.duplicate_queue_item(idx) {
            state.is_syncing_ui = true;
            sync_queue_listview(h, state, Some(new_idx));
            state.is_syncing_ui = false;
            sync_preset_dirty_and_queue_edit_labels(h, state);
            sync_enable_states(hwnd, h, state);
        }
    });
}

pub(super) fn handle_queue_move(hwnd: HWND, delta: isize) {
    with_ui(|h| {
        let Some(idx) = selected_queue_index(h.lv_queue) else {
            return;
        };
        with_state_mut(|state| {
            if let Some(new_idx) = state.move_queue_item(idx, delta) {
                state.is_syncing_ui = true;
                sync_queue_listview(h, state, Some(new_idx));
                state.is_syncing_ui = false;
                sync_preset_dirty_and_queue_edit_labels(h, state);
                sync_enable_states(hwnd, h, state);
                crate::ui::uia::announce(
                    hwnd,
                    &format!("キュー項目を {} 番目へ移動しました。", new_idx + 1),
                );
            }
        });
    });
}

pub(super) fn handle_queue_delete(hwnd: HWND) {
    with_ui(|h| {
        let Some(idx) = selected_queue_index(h.lv_queue) else {
            return;
        };
        with_state_mut(|state| {
            if state.delete_queue_item(idx) {
                let next_sel = idx.min(state.config.queue.len().saturating_sub(1));
                state.is_syncing_ui = true;
                sync_queue_listview(h, state, Some(next_sel));
                state.is_syncing_ui = false;
                sync_preset_dirty_and_queue_edit_labels(h, state);
                sync_enable_states(hwnd, h, state);
                crate::ui::uia::announce(
                    hwnd,
                    &format!(
                        "キュー項目を削除しました。残り {} 件です。",
                        state.config.queue.len()
                    ),
                );
            }
        });
    });
}

pub(super) fn handle_queue_clear(hwnd: HWND) {
    if !confirm_yes_no(
        hwnd,
        "キュー全消去",
        "キュー内のすべてのジョブを削除しますか？",
    ) {
        return;
    }
    with_ui(|h| {
        with_state_mut(|state| {
            state.clear_queue();
            state.is_syncing_ui = true;
            sync_queue_listview(h, state, None);
            state.is_syncing_ui = false;
            sync_preset_dirty_and_queue_edit_labels(h, state);
            sync_enable_states(hwnd, h, state);
            crate::ui::uia::announce(hwnd, "キューをすべて消去しました。");
        });
    });
}

pub(super) fn handle_queue_toggle_all(hwnd: HWND) {
    with_ui_and_state_mut(|h, state| {
        if state.config.queue.is_empty() {
            return;
        }
        state.toggle_all_queue_items();
        let sel = selected_queue_index(h.lv_queue);
        state.is_syncing_ui = true;
        sync_queue_listview(h, state, sel);
        state.is_syncing_ui = false;
        sync_enable_states(hwnd, h, state);
    });
}

pub(super) fn handle_log_copy(hwnd: HWND) {
    let text = with_ui(|h| get_window_text(h.edit_log)).unwrap_or_default();
    if text.trim().is_empty() {
        show_warning_box(hwnd, "ログコピー", "コピー対象のログがありません。");
        return;
    }
    match copy_text_to_clipboard(hwnd, &text) {
        Ok(()) => {
            crate::ui::uia::announce(hwnd, "実行ログをクリップボードへコピーしました。");
            show_info_box(
                hwnd,
                "ログコピー完了",
                "実行ログの内容をクリップボードへコピーしました。",
            );
        }
        Err(e) => show_error_box(hwnd, "コピー失敗", &e),
    }
}

pub(super) fn handle_copy_command(hwnd: HWND) {
    let cmd = with_state(AppState::current_preview_command).unwrap_or_default();
    match copy_text_to_clipboard(hwnd, &cmd) {
        Ok(()) => {
            crate::ui::uia::announce(hwnd, "コマンドをクリップボードへコピーしました。");
            show_info_box(
                hwnd,
                "コピー完了",
                "コマンド文字列をクリップボードへコピーしました。",
            );
        }
        Err(e) => show_error_box(hwnd, "コピー失敗", &e),
    }
}

pub(super) fn handle_export_bat(hwnd: HWND) {
    sync_normalized_numeric_fields(hwnd);
    let Some((use_queue, cfg, is_elevated)) = with_state(|state| {
        (
            state.has_enabled_queue_jobs(),
            state.config.clone(),
            state.is_elevated,
        )
    }) else {
        return;
    };

    let export_queue = use_queue
        && confirm_yes_no(
            hwnd,
            ".bat 出力対象の選択",
            "有効なキュー項目が存在します。\n「はい」= キュー全体を連続実行する .bat を出力\n「いいえ」= 現在の編集設定のみを出力",
        );

    let plan = if export_queue {
        ExecutionPlan::from_queue(&cfg.queue, false, cfg.continue_queue_on_error, false)
    } else {
        ExecutionPlan::single(cfg.last_form.clone(), false, false)
    };
    let validation = validate_execution_plan(&plan, &Win32PathInspector, is_elevated);
    if !validation.is_ok() {
        let field = validation.errors[0].0;
        let all_msgs: Vec<&str> = validation.errors.iter().map(|(_, m)| m.as_str()).collect();
        show_error_box(
            hwnd,
            ".bat 出力前の安全チェックエラー",
            &all_msgs.join("\n\n"),
        );
        with_ui_mut(|h| focus_validation_field(h, field));
        return;
    }
    if !validation.destructive_summaries.is_empty()
        && !confirm_pre_execution(
            hwnd,
            &validation.destructive_summaries,
            &validation.command_previews,
            &validation.warnings,
            false,
        )
    {
        return;
    }

    let pause_at_end = confirm_yes_no(
        hwnd,
        "終了時の pause 指定",
        "バッチ実行完了後に確認待ち（pause）を入れますか？\n（タスクスケジューラ等での無人実行時は「いいえ」を推奨します）",
    );

    let bat_res = if export_queue {
        let pairs: Vec<(&str, &BackupProfile)> = cfg
            .queue
            .iter()
            .filter(|q| q.enabled)
            .map(|q| (q.name.as_str(), &q.profile))
            .collect();
        build_bat_script(&pairs, false, pause_at_end, cfg.continue_queue_on_error)
    } else {
        build_bat_script(
            &[(cfg.last_form.name.as_str(), &cfg.last_form)],
            false,
            pause_at_end,
            true,
        )
    };

    let script = match bat_res {
        Ok(s) => s,
        Err(e) => {
            show_error_box(hwnd, ".bat 生成エラー", &e.message);
            return;
        }
    };

    let Some(path) = pick_save_bat_path(hwnd, "robocopy_backup.bat") else {
        return;
    };
    match export_bat_file(&path, &script) {
        Ok(()) => show_info_box(
            hwnd,
            ".bat 出力完了",
            &format!(
                "バッチファイルを UTF-8 (chcp 65001) + CRLF 形式で保存しました:\n{}",
                path.display()
            ),
        ),
        Err(e) => show_error_box(hwnd, "保存エラー", &e),
    }
}

pub(super) fn handle_open_logs(hwnd: HWND) {
    let Some(dir) = with_state(|s| s.paths.logs_dir.clone()) else {
        return;
    };
    if let Err(err) = reject_if_elevated_reparse(&dir, "logs フォルダ") {
        show_warning_box(hwnd, "ログフォルダを開く", &err);
        return;
    }
    if !dir.exists()
        && let Err(e) = std::fs::create_dir_all(&dir)
    {
        show_warning_box(
            hwnd,
            "ログフォルダを開く",
            &format!("logs フォルダを作成できませんでした: {e}"),
        );
        return;
    }
    if let Err(err) = open_folder_or_parent_in_explorer(hwnd, &dir.to_string_lossy()) {
        show_warning_box(hwnd, "ログフォルダを開く", &err);
    }
}

pub(super) fn handle_about(hwnd: HWND) {
    show_about_dialog(hwnd);
}

pub(super) fn handle_restart_as_admin(hwnd: HWND) {
    let Some((busy, elevated, cfg, cfg_path)) = with_state(|s| {
        (
            s.is_busy(),
            s.is_elevated,
            s.config.clone(),
            s.paths.config_path.clone(),
        )
    }) else {
        return;
    };
    if busy || elevated {
        return;
    }

    // マップドドライブが含まれる場合は管理者プロセス側で認識できない恐れがあるため事前警告
    let mut path_refs: Vec<&str> = vec![
        cfg.last_form.source.as_str(),
        cfg.last_form.destination.as_str(),
    ];
    for q in &cfg.queue {
        path_refs.push(q.profile.source.as_str());
        path_refs.push(q.profile.destination.as_str());
    }
    let mapped = detect_mapped_drives(&path_refs);
    if !mapped.is_empty() {
        let list: Vec<String> = mapped
            .iter()
            .map(|(d, u)| format!("  {d} -> {u}"))
            .collect();
        let cont = confirm_yes_no(
            hwnd,
            "ネットワークドライブの注意",
            &format!(
                "ネットワークドライブ（マップドドライブ）が設定に含まれています。\n\
                 UAC昇格後の管理者プロセスではドライブ文字が参照できない場合があります（UNCパス指定を推奨）:\n{}\n\n\
                 このまま管理者として再起動を続けますか？",
                list.join("\n")
            ),
        );
        if !cont {
            return;
        }
    }

    // 設定ファイルと引き継ぎ一時ファイルの両方へ安全保存を試みる
    let _ = save_config(&cfg_path, &cfg);
    let handoff = match write_handoff_config(&cfg) {
        Ok(p) => Some(p),
        Err(e) => {
            let cont = confirm_yes_no(
                hwnd,
                "引き継ぎ一時ファイルの保存失敗",
                &format!(
                    "編集状態を引き継ぐ一時ファイルの保存に失敗しました:\n{e}\n\n\
                     このまま管理者として再起動すると、未保存の編集内容やキューが引き継がれない場合があります。続行しますか？"
                ),
            );
            if !cont {
                return;
            }
            None
        }
    };

    match restart_as_admin(hwnd, handoff.as_deref()) {
        Ok(()) => unsafe {
            DestroyWindow(hwnd);
        },
        Err(e) => {
            if let Some(hp) = handoff {
                let _ = std::fs::remove_file(hp);
            }
            show_warning_box(hwnd, "管理者再起動キャンセル", &e);
        }
    }
}

pub(super) fn sync_shutdown_checkbox_to_state() {
    with_ui_and_state_mut(|h, s| {
        s.shutdown_after_completion = is_checked(h.chk_shutdown);
    });
}

pub(super) fn handle_start_queue_item_execution(hwnd: HWND, is_dry_run: bool) {
    if with_state(AppState::is_busy).unwrap_or(true) {
        return;
    }
    sync_normalized_numeric_fields(hwnd);
    sync_shutdown_checkbox_to_state();
    let Some(idx) = with_ui(|h| selected_queue_index(h.lv_queue)).flatten() else {
        return;
    };
    let Some((plan, validation)) =
        with_state(|s| s.prepare_plan_for_queue_item(idx, is_dry_run)).flatten()
    else {
        return;
    };
    execute_validated_plan(hwnd, plan, validation);
}

pub(super) fn handle_start_execution(hwnd: HWND, is_queue: bool, is_dry_run: bool) {
    if with_state(AppState::is_busy).unwrap_or(true) {
        return;
    }
    sync_normalized_numeric_fields(hwnd);
    sync_shutdown_checkbox_to_state();
    let Some((plan, validation)) = with_state(|s| s.prepare_plan(is_queue, is_dry_run)) else {
        return;
    };
    execute_validated_plan(hwnd, plan, validation);
}

pub(super) fn execute_validated_plan(
    hwnd: HWND,
    plan: crate::domain::queue::ExecutionPlan,
    validation: crate::domain::validator::ValidationResult,
) {
    if with_state(AppState::is_busy).unwrap_or(true) {
        return;
    }
    if !validation.is_ok() {
        let field = validation.errors[0].0;
        let all_msgs: Vec<&str> = validation.errors.iter().map(|(_, m)| m.as_str()).collect();
        show_error_box(hwnd, "実行前安全チェックエラー", &all_msgs.join("\n\n"));
        with_ui_mut(|h| focus_validation_field(h, field));
        return;
    }

    if (!validation.destructive_summaries.is_empty() || plan.shutdown_after_completion)
        && !confirm_pre_execution(
            hwnd,
            &validation.destructive_summaries,
            &validation.command_previews,
            &validation.warnings,
            plan.shutdown_after_completion,
        )
    {
        return;
    }

    if with_state(AppState::is_busy).unwrap_or(true) {
        return;
    }
    let affects_queue = plan.is_queue_mode || plan.jobs.iter().any(|j| j.queue_index.is_some());
    let init_lines = with_state_mut(|state| state.begin_execution(plan, hwnd, WM_APP_RUNNER_EVENT))
        .unwrap_or_default();
    if init_lines.is_empty() {
        return;
    }

    with_ui_and_state_mut(|h, state| {
        set_window_text(h.edit_log, "");
        append_log_lines(h.edit_log, &init_lines);
        switch_to_tab(h, 2);
        if affects_queue {
            state.is_syncing_ui = true;
            let sel = selected_queue_index(h.lv_queue);
            sync_queue_listview(h, state, sel);
            state.is_syncing_ui = false;
        }
        set_window_text(h.lbl_status, &state.formatted_running_status());
        crate::ui::uia::announce(hwnd, &state.formatted_running_status());
        set_progress_running(h, state);
        sync_enable_states(hwnd, h, state);
        // 実行ボタン無効化によるフォーカス喪失（NULL化）を防ぎ、ログ欄へ安全にフォーカスを移す。
        unsafe {
            SetFocus(h.edit_log);
        }
    });

    unsafe {
        SetTimer(hwnd, TIMER_ID_STATUS, 500, 0);
    }
}
