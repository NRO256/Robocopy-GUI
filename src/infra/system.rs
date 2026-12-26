use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use crate::domain::command::is_disallowed_device_namespace;
use crate::domain::validator::{PathInspector, is_root_or_known_critical, normalize_for_compare};

use super::runner::quote_windows_arg;
use super::storage::reject_if_elevated_reparse;
use super::win32_ffi::*;

/// Win32 API を用いた実体パス解決・アクセス判定・UAC昇格・シャットダウン制御。
pub struct Win32PathInspector;

impl Win32PathInspector {
    /// マップドドライブ（例: `Z:`）がネットワーク共有へ接続されていれば UNC パスを返す。
    pub fn resolve_mapped_drive_unc(drive_prefix: &str) -> Option<String> {
        if drive_prefix.len() != 2 || !drive_prefix.as_bytes()[0].is_ascii_alphabetic() {
            return None;
        }
        let local_w = to_wide(drive_prefix);
        let mut remote_buf = vec![0u16; 1024];
        let mut len = remote_buf.len() as DWORD;
        let rc =
            unsafe { WNetGetConnectionW(local_w.as_ptr(), remote_buf.as_mut_ptr(), &raw mut len) };
        if rc == 0 {
            let unc = from_wide_nul(&remote_buf);
            if !unc.is_empty() {
                return Some(unc);
            }
        }
        None
    }

    fn expand_mapped_drive_if_needed(norm: &str) -> String {
        let bytes = norm.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive = &norm[..2];
            if let Some(unc) = Self::resolve_mapped_drive_unc(drive) {
                let tail = norm[2..].trim_start_matches('\\');
                if tail.is_empty() {
                    return unc;
                }
                return format!("{}\\{}", unc.trim_end_matches('\\'), tail);
            }
        }
        norm.to_string()
    }

    fn get_final_path_win32(existing: &Path) -> Option<String> {
        let wide = to_wide(&existing.to_string_lossy());
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                0,
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle == 0 {
            return None;
        }
        let _guard = HandleGuard(handle);
        let mut buf = vec![0u16; 32768];
        let len =
            unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), buf.len() as DWORD, 0) };
        if len == 0 || (len as usize) >= buf.len() {
            return None;
        }
        let raw = String::from_utf16_lossy(&buf[..len as usize]);
        Some(normalize_for_compare(&raw))
    }

    fn compare_ordinal_ci(a: &str, b: &str) -> bool {
        let wa = to_wide(a);
        let wb = to_wide(b);
        let res = unsafe {
            CompareStringOrdinal(
                wa.as_ptr(),
                (wa.len().saturating_sub(1)) as INT,
                wb.as_ptr(),
                (wb.len().saturating_sub(1)) as INT,
                TRUE,
            )
        };
        res == CSTR_EQUAL
    }

    fn lexical_normalize_path(norm: &str) -> String {
        let bytes = norm.as_bytes();
        // ドライブ指定パス: "C:\..." or "C:"
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive = &norm[..2];
            let rest = norm[2..].trim_start_matches('\\');
            let mut stack: Vec<&str> = Vec::new();
            for seg in rest.split('\\') {
                if seg.is_empty() || seg == "." {
                    continue;
                }
                if seg == ".." {
                    stack.pop();
                } else {
                    stack.push(seg);
                }
            }
            if stack.is_empty() {
                return format!("{drive}\\");
            }
            return format!("{drive}\\{}", stack.join("\\"));
        }

        // UNCパス: "\\server\share\..."
        if let Some(unc) = norm.strip_prefix("\\\\") {
            let mut parts = unc.split('\\').filter(|s| !s.is_empty());
            let Some(server) = parts.next() else {
                return norm.to_string();
            };
            let Some(share) = parts.next() else {
                return format!("\\\\{server}");
            };
            let mut stack: Vec<&str> = Vec::new();
            for seg in parts {
                if seg == "." {
                    continue;
                }
                if seg == ".." {
                    stack.pop();
                } else {
                    stack.push(seg);
                }
            }
            if stack.is_empty() {
                return format!("\\\\{server}\\{share}");
            }
            return format!("\\\\{server}\\{share}\\{}", stack.join("\\"));
        }

        norm.to_string()
    }
}

impl PathInspector for Win32PathInspector {
    fn dir_exists(&self, path: &str) -> bool {
        let p = Path::new(path);
        p.exists() && p.is_dir()
    }

    fn is_dir_empty(&self, path: &str) -> Option<bool> {
        let mut entries = std::fs::read_dir(path).ok()?;
        Some(entries.next().is_none())
    }

    fn resolve_canonical_path(&self, path: &str) -> Result<String, String> {
        if is_disallowed_device_namespace(path) {
            return Err(format!("許可されていないデバイス名前空間パスです: {path}"));
        }
        let cleaned = Self::lexical_normalize_path(&normalize_for_compare(path));
        if cleaned.is_empty() {
            return Ok(String::new());
        }

        // 未存在のコピー先にも対応するため、存在する最深親ディレクトリまで遡って実体解決する。
        let mut current = PathBuf::from(&cleaned);
        let mut tail_parts: Vec<String> = Vec::new();
        let mut resolved_base: Option<String> = None;

        loop {
            if std::fs::symlink_metadata(&current).is_ok() {
                if let Some(final_p) = Self::get_final_path_win32(&current) {
                    resolved_base = Some(final_p);
                    break;
                }
                return Err(format!(
                    "パスの実体解決に失敗しました（アクセス拒否または無効なリンクの可能性）: {}",
                    current.display()
                ));
            }
            let Some(file_name) = current.file_name() else {
                break;
            };
            tail_parts.push(file_name.to_string_lossy().to_string());
            if !current.pop() {
                break;
            }
        }

        let base = match resolved_base {
            Some(resolved) => {
                let mut b = Self::expand_mapped_drive_if_needed(&resolved);
                for part in tail_parts.into_iter().rev() {
                    if !b.ends_with('\\') {
                        b.push('\\');
                    }
                    b.push_str(&part);
                }
                b
            }
            None => Self::expand_mapped_drive_if_needed(&cleaned),
        };
        Ok(normalize_for_compare(&base))
    }

    fn paths_equal_ci(&self, a: &str, b: &str) -> bool {
        let na = normalize_for_compare(a);
        let nb = normalize_for_compare(b);
        Self::compare_ordinal_ci(&na, &nb)
    }

    fn is_ancestor_ci(&self, ancestor: &str, child: &str) -> bool {
        let anc = normalize_for_compare(ancestor);
        let ch = normalize_for_compare(child);
        if anc.is_empty() || ch.is_empty() {
            return false;
        }
        let prefix_utf16: Vec<u16> = if anc.ends_with('\\') {
            anc.encode_utf16().collect()
        } else {
            anc.encode_utf16()
                .chain(std::iter::once(b'\\' as u16))
                .collect()
        };
        let ch_utf16: Vec<u16> = ch.encode_utf16().take(prefix_utf16.len() + 1).collect();
        if ch_utf16.len() <= prefix_utf16.len() {
            return false;
        }
        let res = unsafe {
            CompareStringOrdinal(
                ch_utf16.as_ptr(),
                prefix_utf16.len() as INT,
                prefix_utf16.as_ptr(),
                prefix_utf16.len() as INT,
                TRUE,
            )
        };
        res == CSTR_EQUAL
    }

    fn is_critical_system_dir(&self, canonical_path: &str) -> bool {
        is_root_or_known_critical(canonical_path)
    }
}

/// 現在のプロセスが管理者権限（UAC昇格済み）で動作しているか判定する。
pub fn is_process_elevated() -> bool {
    let mut token: HANDLE = 0;
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
    if ok == 0 || token == 0 {
        return false;
    }
    let _guard = HandleGuard(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len: DWORD = 0;
    let res = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as DWORD,
            &raw mut ret_len,
        )
    };
    res != 0 && elevation.TokenIsElevated != 0
}

/// ファイルまたはディレクトリがリパースポイント（ジャンクション/シンボリックリンク）か判定する。
pub fn is_reparse_point(path: &Path) -> bool {
    let w = to_wide(&path.to_string_lossy());
    let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

/// マップドドライブ確認用にパス文字列から先頭ドライブ文字（`Z:` 形式）を抽出する。
pub fn extract_drive_prefix_for_mapped_check(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim()
        .replace('/', "\\");
    if inner.is_empty() || is_disallowed_device_namespace(&inner) {
        return None;
    }
    let norm = normalize_for_compare(&inner);
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(norm[..2].to_ascii_uppercase())
    } else {
        None
    }
}

/// 指定パス群に含まれるネットワークマップドドライブ（例: `Z:` -> `\\NAS\Share`）を検出する。
pub fn detect_mapped_drives(paths: &[&str]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for p in paths {
        if let Some(drive) = extract_drive_prefix_for_mapped_check(p) {
            if found.iter().any(|(d, _)| d == &drive) {
                continue;
            }
            if let Some(unc) = Win32PathInspector::resolve_mapped_drive_unc(&drive) {
                found.push((drive, unc));
            }
        }
    }
    found
}

/// UAC「管理者として再起動」用のコマンドラインパラメータを安全に組み立てる。
pub fn format_restart_as_admin_params(handoff_path: Option<&Path>) -> String {
    match handoff_path {
        Some(p) => format!(
            "--restarted --handoff {}",
            quote_windows_arg(&p.to_string_lossy())
        ),
        None => "--restarted".to_string(),
    }
}

/// UAC「管理者として再起動」を実行する。
pub fn restart_as_admin(hwnd: HWND, handoff_path: Option<&Path>) -> Result<(), String> {
    let exe_path = get_self_exe_path()?;
    let exe_str = exe_path.to_string_lossy().to_string();
    let exe_w = to_wide(&exe_str);
    let verb_w = to_wide("runas");
    let params_str = format_restart_as_admin_params(handoff_path);
    let params_w = Some(to_wide(&params_str));
    let work_dir_w = exe_path.parent().map(|d| to_wide(&d.to_string_lossy()));

    let hinst = unsafe {
        ShellExecuteW(
            hwnd,
            verb_w.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            work_dir_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            SW_SHOW,
        )
    };
    if hinst <= 32 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "管理者昇格の起動がキャンセルされたか失敗しました (ShellExecute code={hinst}, Win32={err})。"
        ));
    }
    Ok(())
}

fn format_shutdown_failure(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
    let err_msg = decode_acp_or_utf8(stderr).trim().to_string();
    let out_msg = decode_acp_or_utf8(stdout).trim().to_string();
    let detail = if !err_msg.is_empty() {
        err_msg
    } else {
        out_msg
    };
    match (code, detail.is_empty()) {
        (Some(c), false) => format!("shutdown.exe が失敗しました (終了コード={c}): {detail}"),
        (Some(c), true) => format!("shutdown.exe が失敗しました (終了コード={c})。"),
        (None, false) => format!("shutdown.exe が異常終了しました: {detail}"),
        (None, true) => "shutdown.exe が異常終了しました。".to_string(),
    }
}

/// System32 配下の `shutdown.exe /s /t 0` を実行してPCをシャットダウンする（`/f` は使用しない）。
pub fn execute_system_shutdown() -> Result<(), String> {
    let sys32 = get_system32_dir()?;
    let shutdown_exe = sys32.join("shutdown.exe");
    let output = std::process::Command::new(&shutdown_exe)
        .args(["/s", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("shutdown.exe の起動に失敗しました: {e}"))?;
    if !output.status.success() {
        return Err(format_shutdown_failure(
            output.status.code(),
            &output.stdout,
            &output.stderr,
        ));
    }
    Ok(())
}

/// 指定パス（または存在する最深親ディレクトリ）のディスク空き容量と総容量 `(free_bytes, total_bytes)` を取得する。
pub fn query_disk_space_summary(raw_path: &str) -> Option<(u64, u64)> {
    let norm = normalize_for_compare(raw_path);
    if norm.is_empty() {
        return None;
    }
    let mut cur = PathBuf::from(&norm);
    loop {
        if cur.exists() {
            let target = if cur.is_dir() {
                cur
            } else {
                cur.parent()?.to_path_buf()
            };
            let w = to_wide(&target.to_string_lossy());
            let mut free_avail: u64 = 0;
            let mut total: u64 = 0;
            let mut total_free: u64 = 0;
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    w.as_ptr(),
                    &raw mut free_avail,
                    &raw mut total,
                    &raw mut total_free,
                )
            };
            if ok != 0 && total > 0 {
                return Some((free_avail, total));
            }
            return None;
        }
        if !cur.pop() {
            return None;
        }
    }
}

/// バイト数を人間が読みやすい単位文字列へ整形する。
pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{} KB", bytes / 1024)
    }
}

/// コピー元・コピー先パスの実在確認と空き容量サマリー文字列を返す（第2要素は警告表示フラグ）。
pub fn describe_paths_status(source: &str, destination: &str) -> (String, bool) {
    let src_trim = source.trim();
    let dst_trim = destination.trim();
    if src_trim.is_empty() && dst_trim.is_empty() {
        return (
            "ヒント: エクスプローラーからフォルダをドラッグ＆ドロップして指定できます".to_string(),
            false,
        );
    }

    let (src_msg, src_warn) = if src_trim.is_empty() {
        ("コピー元: 未指定".to_string(), false)
    } else {
        let norm = normalize_for_compare(src_trim);
        let p = Path::new(&norm);
        if p.exists() && p.is_dir() {
            ("コピー元: 確認OK".to_string(), false)
        } else if p.exists() {
            ("コピー元: フォルダではありません".to_string(), true)
        } else {
            ("コピー元: 見つかりません".to_string(), true)
        }
    };

    let (dst_msg, dst_warn) = if dst_trim.is_empty() {
        ("コピー先: 未指定".to_string(), false)
    } else {
        let norm = normalize_for_compare(dst_trim);
        let p = Path::new(&norm);
        let (state, state_warn) = if p.exists() && p.is_dir() {
            ("既存フォルダ", false)
        } else if p.exists() {
            ("フォルダと同名のファイルあり", true)
        } else {
            ("新規作成予定", false)
        };
        if let Some((free, total)) = query_disk_space_summary(dst_trim) {
            (
                format!(
                    "コピー先: {state} (空き {} / {})",
                    format_bytes_human(free),
                    format_bytes_human(total)
                ),
                state_warn,
            )
        } else {
            (format!("コピー先: {state} (容量取得不可)"), true)
        }
    };

    (format!("{src_msg} | {dst_msg}"), src_warn || dst_warn)
}

/// 指定パスが UNC ネットワークパス（`\\server\share` 等）か判定する。
pub fn is_unc_path(raw_path: &str) -> bool {
    let trimmed = raw_path.trim();
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim()
        .replace('/', "\\");
    if inner.is_empty() || is_disallowed_device_namespace(&inner) {
        return false;
    }
    let norm = normalize_for_compare(&inner);
    norm.starts_with("\\\\")
}

/// パス要素にエクスプローラー特殊シェル拡張（`name.{CLSID}`）が含まれるか判定する。
pub fn has_clsid_shell_extension(path: &Path) -> bool {
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if let Some(pos) = s.find(".{")
            && s[pos + 2..].contains('}')
        {
            return true;
        }
    }
    false
}

fn get_windows_dir() -> Result<PathBuf, String> {
    let mut buf = [0u16; 4096];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as UINT) };
    if len == 0 || (len as usize) >= buf.len() {
        return Err("Windowsディレクトリの取得に失敗しました。".to_string());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}

/// エクスプローラーで開く対象ディレクトリを検証・正規化し、実在するディレクトリパスを返す。
pub fn validate_explorer_target_dir(raw_path: &str) -> Result<PathBuf, String> {
    if raw_path.chars().any(char::is_control) {
        return Err("パスに制御文字が含まれているため開けません。".to_string());
    }
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("パスが入力されていません。".to_string());
    }
    let inner = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed)
        .trim();
    if inner.is_empty() || inner.contains('"') {
        return Err("不正なパス形式のため開けません。".to_string());
    }
    if is_disallowed_device_namespace(inner) {
        return Err("デバイス名前空間パスはエクスプローラーで開けません。".to_string());
    }

    let norm = normalize_for_compare(inner);
    let b = norm.as_bytes();
    let is_abs_drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\";
    let is_abs_unc = norm.strip_prefix("\\\\").is_some_and(|rest| {
        rest.split('\\')
            .next()
            .is_some_and(|srv| !srv.is_empty() && srv != "." && srv != ".." && !srv.contains('?'))
    });
    if !is_abs_drive && !is_abs_unc {
        return Err(format!("絶対パス以外の指定は開けません: {norm}"));
    }
    if has_clsid_shell_extension(Path::new(&norm)) {
        return Err("特殊なシェルCLSID拡張を含むパスは開けません。".to_string());
    }

    let mut cur = PathBuf::from(&norm);
    while !cur.exists() {
        if !cur.pop() {
            return Err(format!("開けるフォルダが見つかりません: {norm}"));
        }
    }
    let target = if cur.is_dir() {
        cur
    } else {
        cur.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("親フォルダが見つかりません: {norm}"))?
    };

    let resolved = Win32PathInspector::get_final_path_win32(&target)
        .ok_or_else(|| format!("フォルダの実体解決に失敗しました: {}", target.display()))?;
    let resolved_path = PathBuf::from(&resolved);
    if !resolved_path.is_dir() {
        return Err(format!("開く対象がフォルダではありません: {resolved}"));
    }
    if has_clsid_shell_extension(&resolved_path) {
        return Err("特殊なシェルCLSID拡張を含むパスは開けません。".to_string());
    }
    reject_if_elevated_reparse(&resolved_path, "フォルダ")?;
    Ok(resolved_path)
}

/// 指定パス（未存在時は存在する最深親ディレクトリ）を `%SystemRoot%\explorer.exe` 絶対パス経由で安全に開く。
pub fn open_folder_or_parent_in_explorer(_hwnd: HWND, raw_path: &str) -> Result<(), String> {
    let target = validate_explorer_target_dir(raw_path)?;
    let explorer_exe = get_windows_dir()?.join("explorer.exe");
    if !explorer_exe.is_file() {
        return Err(format!(
            "explorer.exe が見つかりません: {}",
            explorer_exe.display()
        ));
    }
    std::process::Command::new(&explorer_exe)
        .arg(&target)
        .spawn()
        .map_err(|e| {
            format!(
                "エクスプローラーでフォルダを開けませんでした ({}): {e}",
                target.display()
            )
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn format_bytes_human_formats_all_units() {
        assert_eq!(format_bytes_human(512 * 1024), "512 KB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(format_bytes_human(5 * 1024 * 1024 * 1024), "5.0 GB");
        assert_eq!(format_bytes_human(3 * 1024_u64.pow(4) / 2), "1.50 TB");
    }

    #[test]
    fn describe_paths_status_reports_empty_missing_and_valid_paths() {
        let (empty_msg, empty_warn) = describe_paths_status("", "");
        assert!(!empty_warn);
        assert!(empty_msg.contains("ドラッグ＆ドロップ"));

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("rc_sys_test_{nanos}"));
        let src = base.join("src");
        let dst = base.join("dst_new");
        std::fs::create_dir_all(&src).unwrap();

        let (ok_msg, ok_warn) =
            describe_paths_status(&src.to_string_lossy(), &dst.to_string_lossy());
        assert!(!ok_warn);
        assert!(ok_msg.contains("コピー元: 確認OK"));
        assert!(ok_msg.contains("コピー先: 新規作成予定"));
        assert!(ok_msg.contains("空き "));

        let missing = base.join("missing_dir");
        let (miss_msg, miss_warn) = describe_paths_status(&missing.to_string_lossy(), "");
        assert!(miss_warn);
        assert!(miss_msg.contains("コピー元: 見つかりません"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn format_shutdown_failure_reports_code_and_detail() {
        let msg = format_shutdown_failure(
            Some(1190),
            b"",
            b"A system shutdown has already been scheduled.\r\n",
        );
        assert!(msg.contains("1190"));
        assert!(msg.contains("already been scheduled"));

        let msg_no_detail = format_shutdown_failure(Some(5), b"", b"");
        assert!(msg_no_detail.contains("5"));
    }

    #[test]
    fn format_restart_as_admin_params_quotes_spaces_quotes_and_trailing_slashes() {
        assert_eq!(format_restart_as_admin_params(None), "--restarted");
        let p = Path::new(r#"C:\Temp Dir\sub\"name\"#);
        let params = format_restart_as_admin_params(Some(p));
        assert_eq!(
            params,
            r#"--restarted --handoff "C:\Temp Dir\sub\\\"name\\""#
        );
    }

    #[test]
    fn resolve_canonical_path_collapses_dotdot_in_missing_tail() {
        let inspector = Win32PathInspector;
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let traversal = format!(
            "{}\\Temp\\NonExistentDir_12345\\..\\..\\System32",
            sys_root.trim_end_matches('\\')
        );
        let resolved = inspector.resolve_canonical_path(&traversal).unwrap();
        assert!(
            inspector.is_critical_system_dir(&resolved),
            "traversal path {resolved} must be detected as critical system dir"
        );
    }

    #[test]
    fn phase2_validate_explorer_target_dir_rejects_clsid_device_and_relative_paths() {
        assert!(is_unc_path(r"\\Server\Share\Folder"));
        assert!(!is_unc_path(r"\\.\C:\Windows"));
        assert!(!is_unc_path(r"C:\Work"));

        assert!(
            validate_explorer_target_dir(r"C:\Temp\foo.{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
                .is_err()
        );
        assert!(validate_explorer_target_dir(r"\\.\C:\Windows").is_err());
        assert!(validate_explorer_target_dir(r"C:Windows").is_err());
        assert!(validate_explorer_target_dir(r"..\Windows").is_err());

        let temp = std::env::temp_dir();
        let resolved = validate_explorer_target_dir(&temp.to_string_lossy()).unwrap();
        assert!(resolved.is_dir());
    }

    #[test]
    fn phase4_extract_drive_prefix_handles_quotes_long_prefix_and_unc() {
        assert_eq!(
            extract_drive_prefix_for_mapped_check(r#" "z:\Share\Sub" "#),
            Some("Z:".to_string())
        );
        assert_eq!(
            extract_drive_prefix_for_mapped_check(r"\\?\y:\Data"),
            Some("Y:".to_string())
        );
        assert_eq!(
            extract_drive_prefix_for_mapped_check(r"\\NAS\Share\Data"),
            None
        );
        assert_eq!(extract_drive_prefix_for_mapped_check(r"\\.\Z:\Data"), None);
    }

    #[test]
    fn phase5_resolve_canonical_path_does_not_duplicate_missing_drive_tail() {
        let inspector = Win32PathInspector;
        let resolved = inspector
            .resolve_canonical_path(r"Q:\NonExistentRoot_Test\SubDir")
            .unwrap();
        assert!(
            resolved.eq_ignore_ascii_case(r"Q:\NonExistentRoot_Test\SubDir"),
            "unexpected duplicated path: {resolved}"
        );
    }
}
