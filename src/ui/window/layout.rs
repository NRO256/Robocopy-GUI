use super::*;

pub(super) fn create_ctrl(
    class: &str,
    text: &str,
    style: DWORD,
    ex_style: DWORD,
    id: usize,
    parent: HWND,
    h_inst: HINSTANCE,
) -> HWND {
    let cls_w = to_wide(class);
    let txt_w = to_wide(text);
    unsafe {
        CreateWindowExW(
            ex_style,
            cls_w.as_ptr(),
            txt_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | style,
            0,
            0,
            10,
            10,
            parent,
            id as HMENU,
            h_inst,
            null_mut(),
        )
    }
}

pub(super) fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) as WPARAM == BST_CHECKED }
}

pub(super) fn set_checked(hwnd: HWND, val: bool) {
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            if val { BST_CHECKED } else { BST_UNCHECKED },
            0,
        );
    }
}

pub(super) fn set_tab_visibility(h: &UiHandles, tab: usize) {
    let show0 = if tab == 0 { SW_SHOW } else { SW_HIDE };
    let show1 = if tab == 1 { SW_SHOW } else { SW_HIDE };
    let show2 = if tab == 2 { SW_SHOW } else { SW_HIDE };
    unsafe {
        for c in h.tab0_controls() {
            ShowWindow(c, show0);
        }
        for c in h.tab1_controls() {
            ShowWindow(c, show1);
        }
        for c in h.tab2_controls() {
            ShowWindow(c, show2);
        }
    }
}

pub(super) fn apply_fonts(h: &UiHandles) {
    let ui_f = h.fonts.ui_font.0 as WPARAM;
    let mono_f = h.fonts.mono_font.0 as WPARAM;
    let bold_f = h.fonts.bold_font.0 as WPARAM;

    let all_ui = [
        h.lbl_preset,
        h.combo_preset,
        h.btn_preset_new,
        h.btn_preset_save,
        h.btn_preset_del,
        h.lbl_job_name,
        h.edit_job_name,
        h.lbl_src,
        h.edit_src,
        h.btn_browse_src,
        h.btn_open_src,
        h.lbl_dst,
        h.edit_dst,
        h.btn_browse_dst,
        h.btn_open_dst,
        h.btn_swap,
        h.lbl_path_info,
        h.tab_main,
        h.radio_e,
        h.radio_s,
        h.radio_mir,
        h.radio_move,
        h.chk_xj,
        h.chk_fft,
        h.chk_z,
        h.lbl_priv,
        h.combo_priv,
        h.chk_sec,
        h.lbl_xd,
        h.edit_xd,
        h.btn_xd_browse,
        h.btn_xd_git,
        h.btn_xd_node,
        h.btn_xd_target,
        h.btn_xd_recycle,
        h.lbl_xf,
        h.edit_xf,
        h.btn_xf_tmp,
        h.btn_xf_bak,
        h.btn_xf_thumbs,
        h.lbl_xa,
        h.chk_xa_h,
        h.chk_xa_s,
        h.chk_mt,
        h.edit_mt,
        h.lbl_mt_hint,
        h.lbl_retry,
        h.edit_retry,
        h.lbl_wait,
        h.edit_wait,
        h.chk_autolog,
        h.chk_np,
        h.chk_verbose,
        h.lbl_extra,
        h.edit_extra,
        h.btn_form_q_add,
        h.btn_form_q_update,
        h.lv_queue,
        h.btn_q_edit,
        h.btn_q_dup,
        h.btn_q_up,
        h.btn_q_down,
        h.btn_q_del,
        h.btn_q_clear,
        h.btn_q_toggle_all,
        h.btn_q_new,
        h.chk_q_continue,
        h.btn_log_copy,
        h.btn_log_open_dir,
        h.btn_log_clear,
        h.lbl_preview,
        h.btn_copy_cmd,
        h.btn_export_bat,
        h.chk_shutdown,
        h.btn_single_dry,
        h.btn_single_run,
        h.btn_q_dry,
        h.btn_q_run,
        h.btn_stop,
        h.lbl_status,
    ];
    let bold_ctrls = [
        h.grp_paths,
        h.grp_mode,
        h.grp_aux,
        h.grp_excl,
        h.lbl_mode_warn,
    ];
    unsafe {
        for c in all_ui {
            SendMessageW(c, WM_SETFONT, ui_f, 1);
        }
        for c in bold_ctrls {
            SendMessageW(c, WM_SETFONT, bold_f, 1);
        }
        SendMessageW(h.edit_preview, WM_SETFONT, mono_f, 1);
        SendMessageW(h.edit_log, WM_SETFONT, mono_f, 1);
    }
}

pub(super) fn layout_controls(hwnd: HWND, h: &UiHandles) {
    let mut rc = RECT::default();
    unsafe {
        GetClientRect(hwnd, &raw mut rc);
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let s = |v: i32| scale_dpi(v, dpi);
    let mv = |ctrl: HWND, x: i32, y: i32, w: i32, ht: i32| unsafe {
        MoveWindow(ctrl, x, y, w.max(10), ht.max(10), TRUE);
    };

    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let pad = s(10);
    let inner_w = cw - pad * 2;

    // 1. プリセット管理・ジョブ名行
    let row_h = s(25);
    let y_preset = s(8);
    let lbl_p_cap_w = s(80);
    mv(h.lbl_preset, pad, y_preset + s(4), lbl_p_cap_w, s(18));
    let btn_new_w = s(86);
    let btn_save_w = s(98);
    let btn_del_w = s(70);
    let lbl_j_w = s(74);
    let fixed_preset_w = lbl_p_cap_w + btn_new_w + btn_save_w + btn_del_w + lbl_j_w + s(32);
    let flex_w = (inner_w - fixed_preset_w).max(s(280));
    let edit_job_w = ((flex_w * 42) / 100).max(s(130));
    let preset_combo_w = (flex_w - edit_job_w).max(s(140));
    let mut x = pad + lbl_p_cap_w + s(2);
    mv(h.combo_preset, x, y_preset, preset_combo_w, s(200));
    x += preset_combo_w + s(6);
    mv(h.btn_preset_new, x, y_preset, btn_new_w, row_h);
    x += btn_new_w + s(4);
    mv(h.btn_preset_save, x, y_preset, btn_save_w, row_h);
    x += btn_save_w + s(4);
    mv(h.btn_preset_del, x, y_preset, btn_del_w, row_h);
    x += btn_del_w + s(10);
    mv(h.lbl_job_name, x, y_preset + s(4), lbl_j_w, s(18));
    x += lbl_j_w + s(2);
    mv(
        h.edit_job_name,
        x,
        y_preset,
        (pad + inner_w - x).max(s(110)),
        row_h,
    );

    // 2. パス指定グループ
    let y_paths = s(39);
    let h_paths = s(98);
    mv(h.grp_paths, pad, y_paths, inner_w, h_paths);
    let px = pad + s(10);
    let py1 = y_paths + s(20);
    let py2 = y_paths + s(49);
    let py3 = y_paths + s(77);
    let lbl_p_w = s(82);
    let br_w = s(78);
    let open_w = s(70);
    let swap_w = s(92);
    let edit_p_w = (inner_w - s(20) - lbl_p_w - br_w - open_w - swap_w - s(16)).max(s(180));
    mv(h.lbl_src, px, py1 + s(4), lbl_p_w, s(18));
    mv(
        h.edit_src,
        px + lbl_p_w,
        py1,
        edit_p_w + swap_w + s(4),
        row_h,
    );
    mv(
        h.btn_browse_src,
        px + lbl_p_w + edit_p_w + swap_w + s(8),
        py1,
        br_w,
        row_h,
    );
    mv(
        h.btn_open_src,
        px + lbl_p_w + edit_p_w + swap_w + br_w + s(12),
        py1,
        open_w,
        row_h,
    );
    mv(h.lbl_dst, px, py2 + s(4), lbl_p_w, s(18));
    mv(h.edit_dst, px + lbl_p_w, py2, edit_p_w, row_h);
    mv(
        h.btn_browse_dst,
        px + lbl_p_w + edit_p_w + s(4),
        py2,
        br_w,
        row_h,
    );
    mv(
        h.btn_open_dst,
        px + lbl_p_w + edit_p_w + br_w + s(8),
        py2,
        open_w,
        row_h,
    );
    mv(
        h.btn_swap,
        px + lbl_p_w + edit_p_w + br_w + open_w + s(12),
        py2,
        swap_w,
        row_h,
    );
    mv(
        h.lbl_path_info,
        px + lbl_p_w,
        py3,
        (inner_w - s(20) - lbl_p_w).max(s(200)),
        s(18),
    );

    // 3. 下部固定領域サイズ予約
    let bottom_h = s(138);
    let y_bottom = (ch - bottom_h - s(6)).max(y_paths + h_paths + s(270));
    let y_tab = y_paths + h_paths + s(6);
    let h_tab = (y_bottom - y_tab - s(6)).max(s(230));
    mv(h.tab_main, pad, y_tab, inner_w, h_tab);

    // Tab 内側矩形を計算
    let mut tab_rc = RECT {
        left: pad,
        top: y_tab,
        right: pad + inner_w,
        bottom: y_tab + h_tab,
    };
    unsafe {
        SendMessageW(h.tab_main, TCM_ADJUSTRECT, 0, (&raw mut tab_rc) as LPARAM);
    }
    let tx = tab_rc.left + s(6);
    let ty = tab_rc.top + s(4);
    let tw = (tab_rc.right - tab_rc.left - s(12)).max(s(400));
    let th = (tab_rc.bottom - tab_rc.top - s(8)).max(s(180));

    // Tab 0 レイアウト（左右2分割）
    let left_w = (tw * 42) / 100;
    let right_x = tx + left_w + s(8);
    let right_w = tw - left_w - s(8);

    let mode_h = (th * 54) / 100;
    mv(h.grp_mode, tx, ty, left_w, mode_h);
    let lx = tx + s(10);
    let lw = left_w - s(20);
    mv(h.radio_e, lx, ty + s(20), lw, s(20));
    mv(h.radio_s, lx, ty + s(42), lw, s(20));
    mv(h.radio_mir, lx, ty + s(64), lw, s(20));
    mv(h.radio_move, lx, ty + s(86), lw, s(20));
    mv(
        h.lbl_mode_warn,
        lx,
        ty + s(110),
        lw,
        (mode_h - s(116)).max(s(36)),
    );

    let aux_y = ty + mode_h + s(6);
    let aux_h = (th - mode_h - s(6)).max(s(112));
    mv(h.grp_aux, tx, aux_y, left_w, aux_h);
    mv(h.chk_xj, lx, aux_y + s(18), lw, s(20));
    mv(h.chk_fft, lx, aux_y + s(40), lw / 2, s(20));
    mv(h.chk_z, lx + lw / 2, aux_y + s(40), lw / 2, s(20));
    mv(h.lbl_priv, lx, aux_y + s(66), s(84), s(18));
    mv(h.combo_priv, lx + s(86), aux_y + s(62), lw - s(86), s(120));
    mv(h.chk_sec, lx, aux_y + s(90), lw, s(20));

    // Tab 0 右側: 除外・パフォーマンス・ログ
    mv(h.grp_excl, right_x, ty, right_w, th);
    let rx = right_x + s(10);
    let rw = right_w - s(20);
    let mut ry = ty + s(18);
    mv(h.lbl_xd, rx, ry + s(4), s(118), s(18));
    let xd_btn_w = s(72);
    mv(
        h.edit_xd,
        rx + s(120),
        ry,
        (rw - s(124) - xd_btn_w).max(s(100)),
        row_h,
    );
    mv(h.btn_xd_browse, rx + rw - xd_btn_w, ry, xd_btn_w, row_h);
    ry += s(27);
    mv(h.btn_xd_git, rx, ry, s(64), s(23));
    mv(h.btn_xd_node, rx + s(68), ry, s(114), s(23));
    mv(h.btn_xd_target, rx + s(186), ry, s(74), s(23));
    mv(h.btn_xd_recycle, rx + s(264), ry, s(120), s(23));
    ry += s(27);

    mv(h.lbl_xf, rx, ry + s(4), s(118), s(18));
    mv(h.edit_xf, rx + s(120), ry, (rw - s(120)).max(s(120)), row_h);
    ry += s(27);
    mv(h.btn_xf_tmp, rx, ry, s(88), s(23));
    mv(h.btn_xf_bak, rx + s(92), ry, s(88), s(23));
    mv(h.btn_xf_thumbs, rx + s(184), ry, s(112), s(23));
    ry += s(27);

    mv(h.lbl_xa, rx, ry + s(2), s(100), s(18));
    mv(h.chk_xa_h, rx + s(102), ry, s(122), s(20));
    mv(h.chk_xa_s, rx + s(228), ry, s(128), s(20));
    ry += s(24);

    mv(h.chk_mt, rx, ry + s(2), s(130), s(20));
    mv(h.edit_mt, rx + s(132), ry, s(42), row_h);
    mv(h.lbl_retry, rx + s(182), ry + s(4), s(74), s(18));
    mv(h.edit_retry, rx + s(258), ry, s(42), row_h);
    mv(h.lbl_wait, rx + s(308), ry + s(4), s(64), s(18));
    mv(h.edit_wait, rx + s(374), ry, s(42), row_h);
    ry += s(26);
    mv(h.lbl_mt_hint, rx, ry, rw, s(18));
    ry += s(20);

    mv(h.chk_autolog, rx, ry, s(156), s(20));
    mv(h.chk_np, rx + s(160), ry, s(126), s(20));
    mv(h.chk_verbose, rx + s(290), ry, s(126), s(20));
    ry += s(24);

    mv(h.lbl_extra, rx, ry + s(4), s(132), s(18));
    mv(
        h.edit_extra,
        rx + s(134),
        ry,
        (rw - s(134)).max(s(120)),
        row_h,
    );
    ry += s(28);
    let fq_add_w = s(150);
    let fq_upd_w = s(216);
    mv(h.btn_form_q_add, rx, ry, fq_add_w, s(25));
    mv(
        h.btn_form_q_update,
        rx + fq_add_w + s(8),
        ry,
        fq_upd_w,
        s(25),
    );

    // Tab 1 レイアウト: キューListView + 下部2行操作バー
    let q_new_w = s(196);
    let lv_h = (th - s(64)).max(s(120));
    mv(h.lv_queue, tx, ty, tw, lv_h);
    resize_queue_columns(h.lv_queue, tw, dpi);
    let q_row1_y = ty + lv_h + s(6);
    mv(
        h.chk_q_continue,
        tx,
        q_row1_y + s(3),
        (tw - q_new_w - s(8)).max(s(200)),
        s(20),
    );
    mv(h.btn_q_new, tx + tw - q_new_w, q_row1_y, q_new_w, s(25));

    let q_row2_y = q_row1_y + s(29);
    let mut qx = tx;
    for (btn, w) in [
        (h.btn_q_edit, s(130)),
        (h.btn_q_dup, s(76)),
        (h.btn_q_up, s(82)),
        (h.btn_q_down, s(82)),
        (h.btn_q_del, s(76)),
        (h.btn_q_clear, s(88)),
        (h.btn_q_toggle_all, s(124)),
    ] {
        mv(btn, qx, q_row2_y, w, s(25));
        qx += w + s(6);
    }

    // Tab 2 レイアウト: ログビューア + コピー/フォルダ/クリアボタン
    mv(h.edit_log, tx, ty, tw, (th - s(34)).max(s(120)));
    let log_btn_y = ty + th - s(27);
    let log_clear_w = s(108);
    let log_open_w = s(152);
    let log_copy_w = s(132);
    mv(
        h.btn_log_copy,
        tx + tw - log_clear_w - log_open_w - log_copy_w - s(12),
        log_btn_y,
        log_copy_w,
        s(25),
    );
    mv(
        h.btn_log_open_dir,
        tx + tw - log_clear_w - log_open_w - s(6),
        log_btn_y,
        log_open_w,
        s(25),
    );
    mv(
        h.btn_log_clear,
        tx + tw - log_clear_w,
        log_btn_y,
        log_clear_w,
        s(25),
    );

    // 4. 下部アクション領域
    let mut by = y_bottom;
    let pv_lbl_w = s(92);
    let cp_w = s(94);
    let bat_w = s(100);
    let pv_edit_w = (inner_w - pv_lbl_w - cp_w - bat_w - s(14)).max(s(180));
    mv(h.lbl_preview, pad, by + s(4), pv_lbl_w, s(18));
    mv(h.edit_preview, pad + pv_lbl_w, by, pv_edit_w, row_h);
    mv(
        h.btn_copy_cmd,
        pad + pv_lbl_w + pv_edit_w + s(6),
        by,
        cp_w,
        row_h,
    );
    mv(
        h.btn_export_bat,
        pad + pv_lbl_w + pv_edit_w + cp_w + s(12),
        by,
        bat_w,
        row_h,
    );
    by += s(30);

    mv(h.chk_shutdown, pad, by, inner_w, s(20));
    by += s(26);

    let act_h = s(30);
    let stop_w = s(92);
    let run_btn_w = ((inner_w - stop_w - s(24)) / 4).max(s(120));
    mv(h.btn_single_dry, pad, by, run_btn_w, act_h);
    mv(
        h.btn_single_run,
        pad + run_btn_w + s(6),
        by,
        run_btn_w,
        act_h,
    );
    mv(
        h.btn_q_dry,
        pad + (run_btn_w + s(6)) * 2,
        by,
        run_btn_w,
        act_h,
    );
    mv(
        h.btn_q_run,
        pad + (run_btn_w + s(6)) * 3,
        by,
        run_btn_w,
        act_h,
    );
    mv(h.btn_stop, pad + inner_w - stop_w, by, stop_w, act_h);
    by += s(36);

    let prog_w = s(220);
    mv(
        h.lbl_status,
        pad,
        by + s(2),
        (inner_w - prog_w - s(10)).max(s(240)),
        s(20),
    );
    mv(h.prog_bar, pad + inner_w - prog_w, by + s(2), prog_w, s(18));
}

pub(super) fn add_tooltip(h_tooltip: HWND, parent: HWND, ctrl: HWND, text: &str) {
    if h_tooltip == 0 || ctrl == 0 {
        return;
    }
    let mut text_w = to_wide(text);
    let ti = TTTOOLINFOW {
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: parent,
        uId: ctrl as usize,
        lpszText: text_w.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        SendMessageW(h_tooltip, TTM_ADDTOOLW, 0, (&raw const ti) as LPARAM);
    }
}

pub(super) fn setup_cue_banners_and_tooltips(parent: HWND, h: &UiHandles) {
    set_cue_banner(h.edit_job_name, "自動命名 (例: Docs -> Backup)");
    set_cue_banner(h.edit_src, "コピー元フォルダを入力、またはドロップ");
    set_cue_banner(h.edit_dst, "コピー先フォルダを入力、またはドロップ");
    set_cue_banner(h.edit_xd, "例: .git;node_modules;Cache");
    set_cue_banner(h.edit_xf, "例: *.tmp;*.bak;Thumbs.db");
    set_cue_banner(h.edit_extra, "例: /XO /MAXAGE:30 （/REG・/LOG系は禁止）");

    let tips: &[(HWND, &str)] = &[
        (
            h.combo_preset,
            "よく使うバックアップ設定を切り替えます。変更すると「上書き保存*」で未保存を示します。",
        ),
        (
            h.edit_job_name,
            "キュー登録時のジョブ表示名です。空欄または「既定」のまま追加するとフォルダ名から自動命名します。",
        ),
        (
            h.edit_src,
            "コピー元フォルダのパスです。エクスプローラーからドラッグ＆ドロップでも指定できます。",
        ),
        (
            h.edit_dst,
            "コピー先フォルダのパスです。存在しないフォルダを指定すると実行時に自動作成されます。",
        ),
        (
            h.btn_swap,
            "コピー元とコピー先のフォルダパスを入れ替えます。",
        ),
        (
            h.radio_e,
            "空のサブフォルダも含めてコピーします（標準の安全な差分バックアップ）。",
        ),
        (
            h.radio_s,
            "ファイルが存在するサブフォルダのみコピーします（空フォルダは作成しません）。",
        ),
        (
            h.radio_mir,
            "コピー先をコピー元と完全一致させます。コピー先にのみあるファイルは削除されるため要注意です。",
        ),
        (
            h.radio_move,
            "コピー完了後にコピー元ファイル・フォルダを削除します。移動用途向けです。",
        ),
        (
            h.chk_xj,
            "ジャンクションポイントやシンボリックリンクを辿らないようにします（循環コピー防止のため推奨）。",
        ),
        (
            h.chk_fft,
            "タイムスタンプ比較に2秒の許容誤差を設け、NASやFATドライブとの不要な再コピーを防ぎます。",
        ),
        (
            h.chk_z,
            "ネットワーク断や途中中断時に途中から再開可能なモード (/Z) でコピーします。",
        ),
        (
            h.combo_priv,
            "アクセス権不足を回避するための権限オプション（/ZB または /B）を選択します。",
        ),
        (
            h.chk_sec,
            "データ・属性・タイムスタンプに加えてNTFSアクセス権 (ACL) もコピーします (/COPY:DATS)。",
        ),
        (
            h.edit_xd,
            "除外するフォルダ名・パスをセミコロン (;) 区切りで指定します。空白を含む名前もそのまま入力できます。",
        ),
        (
            h.edit_xf,
            "除外するファイル名やワイルドカード（例: *.tmp;Thumbs.db）を指定します。",
        ),
        (
            h.chk_mt,
            "複数スレッドで並列コピーし高速化します。外付HDD/NASは1〜8、SSD間は8〜16が目安です。",
        ),
        (
            h.edit_retry,
            "使用中などでコピー失敗した際のリトライ回数 (/R) です。既定は3回です。",
        ),
        (
            h.edit_wait,
            "リトライ間の待機秒数 (/W) です。既定は5秒です。",
        ),
        (
            h.edit_extra,
            "追加の robocopy 引数を指定します。/REG・/MON・/LOG 系など危険・競合引数はブロックされます。",
        ),
        (
            h.chk_shutdown,
            "正常完了時（テスト実行・中断・終了コード8以上を除く）に60秒カウントダウン後にシャットダウンします。",
        ),
        (
            h.btn_single_dry,
            "実際のファイル変更・削除を行わずにシミュレーション (/L) を実行します。",
        ),
        (
            h.btn_single_run,
            "現在編集中の設定でバックアップを直ちに実行します。",
        ),
        (
            h.btn_q_dry,
            "チェックされたキュー項目すべてに対してシミュレーション (/L) を連続実行します。",
        ),
        (
            h.btn_q_run,
            "チェックされたキュー項目を上から順に連続バックアップ実行します。",
        ),
    ];
    for &(ctrl, text) in tips {
        add_tooltip(h._tooltip, parent, ctrl, text);
    }
}

const DARK_TAB_SUBCLASS_ID: usize = 101;

/// タブコントロール（`SysTabControl32`）のダークモード描画サブクラス。
/// ライトモードおよびハイコントラストモードでは OS 標準描画へそのまま委譲する。
pub(super) unsafe extern "system" fn dark_tab_subclass_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    uid: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, dark_tab_subclass_proc, uid);
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }

    let dark_info = with_ui(|h| {
        if h.fonts.palette.is_dark && !h.fonts.palette.is_high_contrast {
            Some((h.fonts.palette, h.fonts.ui_font.0))
        } else {
            None
        }
    })
    .flatten();

    let Some((pal, ui_font)) = dark_info else {
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &raw mut ps) };
            if hdc == 0 {
                return 0;
            }
            let mut client = RECT::default();
            unsafe {
                GetClientRect(hwnd, &raw mut client);
            }

            let count = unsafe { SendMessageW(hwnd, TCM_GETITEMCOUNT, 0, 0) }.max(0) as usize;
            let sel = unsafe { SendMessageW(hwnd, TCM_GETCURSEL, 0, 0) };
            let mut header_bottom = 0i32;
            for i in 0..count {
                let mut tr = RECT::default();
                if unsafe { SendMessageW(hwnd, TCM_GETITEMRECT, i, (&raw mut tr) as LPARAM) } != 0 {
                    header_bottom = header_bottom.max(tr.bottom);
                }
            }

            // タブ見出し領域の背景
            let header_rect = RECT {
                left: client.left,
                top: client.top,
                right: client.right,
                bottom: header_bottom,
            };
            let bg_win = BrushGuard(unsafe { CreateSolidBrush(pal.window_bg) });
            let bg_tab = BrushGuard(unsafe { CreateSolidBrush(pal.tab_bg) });
            let bg_hdr = BrushGuard(unsafe { CreateSolidBrush(pal.tab_header_bg) });
            unsafe {
                FillRect(hdc, &raw const header_rect, bg_win.0);
            }

            // タブ本体領域の背景と枠線
            let body_rect = RECT {
                left: client.left,
                top: header_bottom,
                right: client.right,
                bottom: client.bottom,
            };
            unsafe {
                FillRect(hdc, &raw const body_rect, bg_tab.0);
            }

            let pen = unsafe { CreatePen(PS_SOLID, 1, pal.tab_border) };
            let old_pen = unsafe { SelectObject(hdc, pen) };
            let old_font = unsafe { SelectObject(hdc, ui_font) };
            unsafe {
                SetBkMode(hdc, TRANSPARENT);
                // タブ本体の枠線（左・下・右・上）
                MoveToEx(hdc, body_rect.left, body_rect.top, null_mut());
                LineTo(hdc, body_rect.right - 1, body_rect.top);
                LineTo(hdc, body_rect.right - 1, body_rect.bottom - 1);
                LineTo(hdc, body_rect.left, body_rect.bottom - 1);
                LineTo(hdc, body_rect.left, body_rect.top);
            }

            // 各タブ見出しの描画
            for i in 0..count {
                let mut tr = RECT::default();
                if unsafe { SendMessageW(hwnd, TCM_GETITEMRECT, i, (&raw mut tr) as LPARAM) } == 0 {
                    continue;
                }
                let is_sel = sel >= 0 && (sel as usize) == i;
                let fill_rect = RECT {
                    left: tr.left,
                    top: if is_sel { tr.top } else { tr.top + 2 },
                    right: tr.right,
                    bottom: if is_sel {
                        header_bottom + 1
                    } else {
                        header_bottom
                    },
                };
                unsafe {
                    FillRect(
                        hdc,
                        &raw const fill_rect,
                        if is_sel { bg_tab.0 } else { bg_hdr.0 },
                    );
                    MoveToEx(hdc, fill_rect.left, fill_rect.bottom - 1, null_mut());
                    LineTo(hdc, fill_rect.left, fill_rect.top);
                    LineTo(hdc, fill_rect.right - 1, fill_rect.top);
                    LineTo(hdc, fill_rect.right - 1, fill_rect.bottom - 1);
                }

                let mut text_buf = [0u16; 128];
                let mut item = TCITEMW_GET {
                    mask: TCIF_TEXT,
                    pszText: text_buf.as_mut_ptr(),
                    cchTextMax: text_buf.len() as INT,
                    ..Default::default()
                };
                unsafe {
                    SendMessageW(hwnd, TCM_GETITEMW, i, (&raw mut item) as LPARAM);
                    SetTextColor(
                        hdc,
                        if is_sel {
                            pal.text_normal
                        } else {
                            pal.text_muted
                        },
                    );
                    let mut txt_rc = fill_rect;
                    DrawTextW(
                        hdc,
                        text_buf.as_ptr(),
                        -1,
                        &raw mut txt_rc,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }

            unsafe {
                SelectObject(hdc, old_font);
                SelectObject(hdc, old_pen);
                DeleteObject(pen);
                EndPaint(hwnd, &raw const ps);
            }
            0
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

/// 現在のテーマパレットをウィンドウ全体および各子コントロールへ適用する。
pub(super) fn apply_theme_to_window(hwnd: HWND, h: &UiHandles) {
    let pal = &h.fonts.palette;
    crate::ui::theme::apply_dwm_dark_mode(hwnd, pal.is_dark);
    crate::ui::theme::apply_listview_theme(h.lv_queue, pal);

    let push_buttons = [
        h.btn_preset_new,
        h.btn_preset_save,
        h.btn_preset_del,
        h.btn_browse_src,
        h.btn_open_src,
        h.btn_browse_dst,
        h.btn_open_dst,
        h.btn_swap,
        h.btn_xd_browse,
        h.btn_xd_git,
        h.btn_xd_node,
        h.btn_xd_target,
        h.btn_xd_recycle,
        h.btn_xf_tmp,
        h.btn_xf_bak,
        h.btn_xf_thumbs,
        h.btn_form_q_add,
        h.btn_form_q_update,
        h.btn_q_edit,
        h.btn_q_dup,
        h.btn_q_up,
        h.btn_q_down,
        h.btn_q_del,
        h.btn_q_clear,
        h.btn_q_toggle_all,
        h.btn_q_new,
        h.btn_log_copy,
        h.btn_log_open_dir,
        h.btn_log_clear,
        h.btn_copy_cmd,
        h.btn_export_bat,
        h.btn_single_dry,
        h.btn_single_run,
        h.btn_q_dry,
        h.btn_q_run,
        h.btn_stop,
    ];
    let edits = [
        h.edit_job_name,
        h.edit_src,
        h.edit_dst,
        h.edit_xd,
        h.edit_xf,
        h.edit_mt,
        h.edit_retry,
        h.edit_wait,
        h.edit_extra,
        h.edit_log,
        h.edit_preview,
    ];
    let combos = [h.combo_preset, h.combo_priv];
    let check_radio_groups = [
        h.grp_paths,
        h.grp_mode,
        h.grp_aux,
        h.grp_excl,
        h.radio_e,
        h.radio_s,
        h.radio_mir,
        h.radio_move,
        h.chk_xj,
        h.chk_fft,
        h.chk_z,
        h.chk_sec,
        h.chk_xa_h,
        h.chk_xa_s,
        h.chk_mt,
        h.chk_autolog,
        h.chk_np,
        h.chk_verbose,
        h.chk_q_continue,
        h.chk_shutdown,
    ];

    let explorer_theme = if pal.is_high_contrast {
        None
    } else if pal.is_dark {
        Some("DarkMode_Explorer")
    } else {
        Some("Explorer")
    };
    let combo_theme = if pal.is_high_contrast {
        None
    } else if pal.is_dark {
        Some("DarkMode_CFD")
    } else {
        None
    };
    // ダークモードでは GroupBox / CheckBox / RadioButton のラベル黒字固定を避けるため Visual Style を無効化する
    let group_check_theme = if pal.is_dark && !pal.is_high_contrast {
        Some("")
    } else {
        None
    };

    for ctrl in push_buttons {
        crate::ui::theme::apply_control_theme(ctrl, explorer_theme);
    }
    for ctrl in edits {
        crate::ui::theme::apply_control_theme(ctrl, explorer_theme);
    }
    for ctrl in combos {
        crate::ui::theme::apply_control_theme(ctrl, combo_theme);
    }
    for ctrl in check_radio_groups {
        crate::ui::theme::apply_control_theme(ctrl, group_check_theme);
    }

    unsafe {
        SetWindowSubclass(h.tab_main, dark_tab_subclass_proc, DARK_TAB_SUBCLASS_ID, 0);
        RedrawWindow(
            hwnd,
            null_mut(),
            0,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
        );
    }
}

/// 終了時のウィンドウ通常矩形・最大化状態を保存する（最小化終了時の最大化状態保持および上・左タスクバー座標補正付き）。
pub(super) fn capture_window_geometry(
    hwnd: HWND,
    geom: &mut crate::domain::profile::WindowGeometry,
) {
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as UINT,
        ..Default::default()
    };
    if unsafe { GetWindowPlacement(hwnd, &raw mut wp) } == 0 {
        return;
    }
    let mut rc = wp.rcNormalPosition;
    // GetWindowPlacement::rcNormalPosition はワークエリア座標系のため、上・左タスクバー環境でのドリフトを補正する
    let mon = unsafe { MonitorFromRect(&raw const rc, MONITOR_DEFAULTTONEAREST) };
    let mut mi = MONITORINFO::default();
    if mon != 0 && unsafe { GetMonitorInfoW(mon, &raw mut mi) } != 0 {
        let dx = mi.rcWork.left - mi.rcMonitor.left;
        let dy = mi.rcWork.top - mi.rcMonitor.top;
        rc.left = rc.left.saturating_add(dx);
        rc.right = rc.right.saturating_add(dx);
        rc.top = rc.top.saturating_add(dy);
        rc.bottom = rc.bottom.saturating_add(dy);
    }
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    if w > 0 && h > 0 {
        geom.x = Some(rc.left);
        geom.y = Some(rc.top);
        geom.width = Some(w);
        geom.height = Some(h);
    }
    geom.maximized =
        wp.showCmd == SW_SHOWMAXIMIZED as UINT || (wp.flags & WPF_RESTORETOMAXIMIZED) != 0;
}
