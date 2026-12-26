use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::domain::profile::AppConfig;
use crate::domain::validator::normalize_for_compare;

use super::system::{is_process_elevated, is_reparse_point};
use super::win32_ffi::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FileDispositionInfo, GENERIC_READ, GENERIC_WRITE, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, GetLastError, HandleGuard, INVALID_HANDLE_VALUE,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_ALWAYS, OPEN_EXISTING,
    ReadFile, SetFileInformationByHandle, get_self_exe_path, to_wide,
};

const CONFIG_FILE_NAME: &str = "Robocopy-GUI_config.json";
const LOGS_DIR_NAME: &str = "logs";
const MAX_KEPT_LOG_FILES: usize = 50;
const HANDOFF_PREFIX: &str = "Robocopy-GUI_handoff_";
const MAX_HANDOFF_BYTES: usize = 16 * 1024 * 1024;

static STORAGE_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// 対象パスおよびルート直下までの全祖先ディレクトリにリパースポイントが含まれないか検査する。
pub fn check_ancestors_for_reparse(path: &Path, label: &str) -> Result<(), String> {
    let abs_path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    for anc in abs_path.ancestors() {
        // ドライブ/共有ルート自体はスキップし、配下の全祖先ディレクトリと対象パス自体を検査する
        if anc.parent().is_none() {
            continue;
        }
        if anc.exists() && is_reparse_point(anc) {
            return Err(format!(
                "セキュリティ保護のため、リパースポイント（シンボリックリンク/ジャンクション）を経由する{label}への書き込みをブロックしました: {}",
                anc.display()
            ));
        }
    }
    Ok(())
}

/// 管理者権限で実行中の場合、対象パスおよび全祖先ディレクトリのリパースポイントを拒否する。
pub fn reject_if_elevated_reparse(path: &Path, label: &str) -> Result<(), String> {
    if !is_process_elevated() {
        return Ok(());
    }
    check_ancestors_for_reparse(path, label)
}

fn write_file_no_reparse(path: &Path, data: &[u8], label: &str) -> Result<(), String> {
    reject_if_elevated_reparse(path, label)?;
    let path_w = to_wide(&path.to_string_lossy());
    let handle = unsafe {
        CreateFileW(
            path_w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ,
            null_mut(),
            OPEN_ALWAYS,
            FILE_FLAG_OPEN_REPARSE_POINT,
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "{label}を開けませんでした (Win32エラー={code}): {}",
            path.display()
        ));
    }
    let guard = HandleGuard(handle);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(guard.0, &raw mut info) } == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "{label}の属性取得に失敗しました (Win32エラー={code})。"
        ));
    }
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err(format!(
            "セキュリティ保護のため、リパースポイントまたはディレクトリへの{label}書き込みを拒否しました。"
        ));
    }
    let raw_h = guard.0;
    std::mem::forget(guard);
    let mut file = unsafe { fs::File::from_raw_handle(raw_h as RawHandle) };
    file.set_len(0)
        .and_then(|()| file.write_all(data))
        .and_then(|()| file.flush())
        .map_err(|e| format!("{label}の書き込みに失敗しました: {e}"))
}

fn create_unique_file_in_dir(
    dir: &Path,
    prefix: &str,
    suffix: &str,
) -> Result<(PathBuf, fs::File), String> {
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = STORAGE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = dir.join(format!("{prefix}{pid}_{nanos}_{seq}{suffix}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("ファイルを作成できませんでした: {e}")),
        }
    }
    Err("一意な一時ファイル名を作成できませんでした。".to_string())
}

/// EXE同階層基準のポータブルファイルパス群。
#[derive(Debug, Clone)]
pub struct PortablePaths {
    pub exe_dir: PathBuf,
    pub config_path: PathBuf,
    pub logs_dir: PathBuf,
}

impl PortablePaths {
    pub fn resolve() -> Self {
        let exe_dir = get_self_exe_path()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        Self {
            config_path: exe_dir.join(CONFIG_FILE_NAME),
            logs_dir: exe_dir.join(LOGS_DIR_NAME),
            exe_dir,
        }
    }
}

/// 設定ファイルを読み込む。未存在ならデフォルトを返し、JSON破損時は警告メッセージを伴う。
pub fn load_config(path: &Path) -> (AppConfig, Option<String>) {
    if !path.exists() {
        return (AppConfig::default(), None);
    }
    match fs::read_to_string(path) {
        Ok(content) => {
            match serde_json::from_str::<AppConfig>(content.trim_start_matches('\u{FEFF}')) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    (cfg, None)
                }
                Err(e) => (
                    AppConfig::default(),
                    Some(format!(
                        "設定ファイルの解析に失敗したため既定設定で起動しました ({}): {e}",
                        path.display()
                    )),
                ),
            }
        }
        Err(e) => (
            AppConfig::default(),
            Some(format!(
                "設定ファイルを読み込めませんでした ({}): {e}",
                path.display()
            )),
        ),
    }
}

/// 設定ファイルを原子的リネーム（OneDrive共有ロック時は短リトライ＆安全フォールバック）で保存する。
pub fn save_config(path: &Path, config: &AppConfig) -> Result<(), String> {
    reject_if_elevated_reparse(path, "設定ファイル")?;
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("設定のJSON変換に失敗しました: {e}"))?;

    let parent_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let (tmp_path, mut tmp_file) =
        create_unique_file_in_dir(parent_dir, "Robocopy-GUI_config_", ".json.tmp").map_err(
            |e| {
                format!("設定ファイルを保存できませんでした（読み取り専用フォルダ等の可能性）: {e}")
            },
        )?;

    if let Err(e) = tmp_file
        .write_all(json.as_bytes())
        .and_then(|()| tmp_file.flush())
    {
        drop(tmp_file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("設定ファイルの一時書き込みに失敗しました: {e}"));
    }
    drop(tmp_file);

    let tmp_w = to_wide(&tmp_path.to_string_lossy());
    let dst_w = to_wide(&path.to_string_lossy());
    for attempt in 0..3 {
        let ok = unsafe {
            MoveFileExW(
                tmp_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        if attempt < 2 {
            thread::sleep(Duration::from_millis(50));
        }
    }

    let _ = fs::remove_file(&tmp_path);
    // OneDrive等による一時ロック時のフォールバック直接上書きもリパース非追跡ハンドルで安全実行する
    write_file_no_reparse(path, json.as_bytes(), "設定ファイル")
}

/// UAC昇格引き継ぎ用の一時設定ファイルを `%TEMP%` へ排他新規出力する。
pub fn write_handoff_config(config: &AppConfig) -> Result<PathBuf, String> {
    let temp_dir = std::env::temp_dir();
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("引き継ぎ設定の変換に失敗しました: {e}"))?;
    let (path, mut file) = create_unique_file_in_dir(&temp_dir, HANDOFF_PREFIX, ".json")
        .map_err(|e| format!("引き継ぎ一時ファイルの保存に失敗しました: {e}"))?;
    if let Err(e) = file.write_all(json.as_bytes()).and_then(|()| file.flush()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(format!("引き継ぎ一時ファイルの書き込みに失敗しました: {e}"));
    }
    Ok(path)
}

fn is_valid_handoff_filename(name: &str) -> bool {
    name.starts_with(HANDOFF_PREFIX) && name.ends_with(".json")
}

/// `--handoff <path>` 引数で指定された一時設定を単一ハンドル上で検証・読込し、同ハンドルから削除する。
pub fn load_and_cleanup_handoff(path: &Path) -> Option<AppConfig> {
    let file_name = path.file_name().and_then(|n| n.to_str())?;
    if !is_valid_handoff_filename(file_name) {
        return None;
    }

    let path_w = to_wide(&path.to_string_lossy());
    let handle = unsafe {
        CreateFileW(
            path_w.as_ptr(),
            GENERIC_READ | DELETE,
            0,
            null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle == 0 {
        return None;
    }
    let guard = HandleGuard(handle);

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(guard.0, &raw mut info) } == 0 {
        return None;
    }
    if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return None;
    }
    let file_size = ((info.nFileSizeHigh as u64) << 32) | (info.nFileSizeLow as u64);
    if file_size > MAX_HANDOFF_BYTES as u64 {
        return None;
    }

    let mut final_buf = vec![0u16; 32768];
    let final_len = unsafe {
        GetFinalPathNameByHandleW(guard.0, final_buf.as_mut_ptr(), final_buf.len() as u32, 0)
    };
    if final_len == 0 || (final_len as usize) >= final_buf.len() {
        return None;
    }
    let final_raw = String::from_utf16_lossy(&final_buf[..final_len as usize]);
    let final_norm = normalize_for_compare(&final_raw);
    let final_path = Path::new(&final_norm);
    let final_name = final_path.file_name().and_then(|n| n.to_str())?;
    if !is_valid_handoff_filename(final_name) {
        return None;
    }
    let final_parent = final_path.parent()?;
    let canon_temp = fs::canonicalize(std::env::temp_dir()).ok()?;
    let temp_norm = normalize_for_compare(&canon_temp.to_string_lossy());
    if !normalize_for_compare(&final_parent.to_string_lossy()).eq_ignore_ascii_case(&temp_norm) {
        return None;
    }

    let mut raw_bytes = Vec::with_capacity(file_size as usize);
    let mut chunk = [0u8; 8192];
    loop {
        let mut bytes_read = 0u32;
        let ok = unsafe {
            ReadFile(
                guard.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &raw mut bytes_read,
                null_mut(),
            )
        };
        if ok == 0 {
            return None;
        }
        if bytes_read == 0 {
            break;
        }
        if raw_bytes.len().saturating_add(bytes_read as usize) > MAX_HANDOFF_BYTES {
            return None;
        }
        raw_bytes.extend_from_slice(&chunk[..bytes_read as usize]);
    }

    let disp = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let _ = unsafe {
        SetFileInformationByHandle(
            guard.0,
            FileDispositionInfo,
            (&raw const disp).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    drop(guard);

    let content = String::from_utf8(raw_bytes).ok()?;
    let mut cfg = serde_json::from_str::<AppConfig>(content.trim_start_matches('\u{FEFF}')).ok()?;
    cfg.sanitize();
    Some(cfg)
}

/// 実行ログを `logs/` フォルダへ UTF-8 排他新規保存し、古いログを最大50件に維持する。
pub fn write_execution_log(
    logs_dir: &Path,
    stamp: &str,
    lines: &[String],
) -> Result<PathBuf, String> {
    reject_if_elevated_reparse(logs_dir, "logs フォルダ")?;
    fs::create_dir_all(logs_dir)
        .map_err(|e| format!("logs フォルダを作成できませんでした: {e}"))?;

    let mut content = String::new();
    for line in lines {
        content.push_str(line);
        content.push_str("\r\n");
    }

    let mut created_path: Option<PathBuf> = None;
    for suffix_idx in 0u32..1000 {
        let candidate = if suffix_idx == 0 {
            logs_dir.join(format!("robocopy_{stamp}.log"))
        } else {
            logs_dir.join(format!("robocopy_{stamp}_{suffix_idx:03}.log"))
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut f) => {
                if let Err(e) = f.write_all(content.as_bytes()).and_then(|()| f.flush()) {
                    drop(f);
                    let _ = fs::remove_file(&candidate);
                    return Err(format!("ログファイルの保存に失敗しました: {e}"));
                }
                created_path = Some(candidate);
                break;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("ログファイルの保存に失敗しました: {e}")),
        }
    }

    let file_path = created_path
        .ok_or_else(|| "ログファイルの一意な保存先を確保できませんでした。".to_string())?;
    prune_old_logs(logs_dir, MAX_KEPT_LOG_FILES);
    Ok(file_path)
}

fn prune_old_logs(logs_dir: &Path, max_files: usize) {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return;
    };
    let mut log_files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let is_log = p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("log"));
            if !is_log {
                return None;
            }
            let Ok(meta) = fs::symlink_metadata(&p) else {
                return None;
            };
            if !meta.file_type().is_file() || meta.file_type().is_symlink() || is_reparse_point(&p)
            {
                return None;
            }
            let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            Some((mtime, p))
        })
        .collect();

    if log_files.len() <= max_files {
        return;
    }
    log_files.sort_by_key(|(mtime, _)| *mtime);
    let remove_count = log_files.len() - max_files;
    for (_, p) in log_files.into_iter().take(remove_count) {
        let _ = fs::remove_file(p);
    }
}

/// `.bat` スクリプトを UTF-8 (BOMなし・`chcp 65001`入り) かつ CRLF で安全に保存する。
pub fn export_bat_file(path: &Path, content: &str) -> Result<(), String> {
    reject_if_elevated_reparse(path, "バッチファイル")?;
    let parent_dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if let Ok((tmp_path, mut tmp_file)) =
        create_unique_file_in_dir(parent_dir, "Robocopy-GUI_bat_", ".tmp")
    {
        if tmp_file
            .write_all(content.as_bytes())
            .and_then(|()| tmp_file.flush())
            .is_ok()
        {
            drop(tmp_file);
            let tmp_w = to_wide(&tmp_path.to_string_lossy());
            let dst_w = to_wide(&path.to_string_lossy());
            let ok = unsafe {
                MoveFileExW(
                    tmp_w.as_ptr(),
                    dst_w.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            };
            if ok != 0 {
                return Ok(());
            }
        }
        let _ = fs::remove_file(&tmp_path);
    }
    write_file_no_reparse(path, content.as_bytes(), "バッチファイル")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rc_storage_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn handoff_roundtrip_and_cleanup_succeeds_for_valid_temp_file() {
        let mut cfg = AppConfig::default();
        cfg.last_form.source = "C:\\ValidSrc".to_string();
        let path = write_handoff_config(&cfg).unwrap();
        assert!(path.exists());

        let loaded = load_and_cleanup_handoff(&path).unwrap();
        assert_eq!(loaded.last_form.source, "C:\\ValidSrc");
        assert!(!path.exists(), "valid handoff file must be cleaned up");
    }

    #[test]
    fn handoff_rejects_external_dir_and_bad_filename_without_deleting() {
        let sub = make_temp_dir("handoff_reject");
        // 1. %TEMP% 直下ではないサブディレクトリ配下のファイルは拒否・非削除
        let external = sub.join("Robocopy-GUI_handoff_99999.json");
        fs::write(&external, b"{}").unwrap();
        assert!(load_and_cleanup_handoff(&external).is_none());
        assert!(external.exists(), "must not delete file outside temp root");

        // 2. %TEMP% 直下でもプレフィックス/拡張子不一致なら拒否・非削除
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let bad_name = std::env::temp_dir().join(format!("other_app_{nanos}.txt"));
        fs::write(&bad_name, b"{}").unwrap();
        assert!(load_and_cleanup_handoff(&bad_name).is_none());
        assert!(bad_name.exists(), "must not delete unrelated file in temp");

        // 3. 未存在ファイルは None
        let missing = std::env::temp_dir().join("Robocopy-GUI_handoff_missing_0.json");
        assert!(load_and_cleanup_handoff(&missing).is_none());

        let _ = fs::remove_file(&bad_name);
        let _ = fs::remove_dir_all(&sub);
    }

    #[test]
    fn write_execution_log_avoids_overwriting_same_second_stamp() {
        let dir = make_temp_dir("log_unique");
        let p1 = write_execution_log(&dir, "20261130_073000", &["first".to_string()]).unwrap();
        let p2 = write_execution_log(&dir, "20261130_073000", &["second".to_string()]).unwrap();
        assert_ne!(p1, p2);
        assert_eq!(fs::read_to_string(&p1).unwrap().trim(), "first");
        assert_eq!(fs::read_to_string(&p2).unwrap().trim(), "second");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase2_check_ancestors_for_reparse_allows_normal_temp_path() {
        let dir = make_temp_dir("ancestor_ok");
        let file = dir.join("config.json");
        assert!(check_ancestors_for_reparse(&file, "テスト設定").is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase2_prune_old_logs_skips_non_log_files_and_directories() {
        let dir = make_temp_dir("prune_safe");
        let keep_txt = dir.join("keep.txt");
        let log_dir = dir.join("subdir.log");
        fs::write(&keep_txt, b"keep").unwrap();
        fs::create_dir_all(&log_dir).unwrap();

        for i in 0..4 {
            let log_p = dir.join(format!("robocopy_20261209_00000{i}.log"));
            fs::write(&log_p, format!("log {i}").as_bytes()).unwrap();
        }
        prune_old_logs(&dir, 2);

        assert!(keep_txt.exists(), "non-log file must never be pruned");
        assert!(log_dir.exists(), "directory named *.log must not be pruned");
        let remaining_logs = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let p = e.path();
                p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("log")
            })
            .count();
        assert_eq!(remaining_logs, 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
