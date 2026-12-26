use std::mem::size_of;
use std::ptr::{null, null_mut};

use crate::infra::win32_ffi::*;

/// RGB 値から Win32 `COLORREF` (`0x00BBGGRR`) を生成する。
pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as COLORREF) | ((g as COLORREF) << 8) | ((b as COLORREF) << 16)
}

/// タブ内部（SysTabControl32 ペイン）用の純白背景色 (RGB: #FFFFFF)。
pub const COLOR_TAB_BG: COLORREF = rgb(255, 255, 255);
/// コマンドプレビュー・実行ログ欄用の淡色スレート背景色 (RGB: #F8FAFC)。
pub const COLOR_CODE_BG: COLORREF = rgb(248, 250, 252);
/// 警告・エラー系テキスト色 (RGB: #B91C1C)。
pub const COLOR_TEXT_DANGER: COLORREF = rgb(185, 28, 28);
/// 通常情報・モード解説系テキスト色 (RGB: #0F3A78)。
pub const COLOR_TEXT_INFO: COLORREF = rgb(15, 58, 120);
/// 正常・確認OK系テキスト色 (RGB: #156B3D)。
pub const COLOR_TEXT_OK: COLORREF = rgb(21, 107, 61);

/// ダークモード配色定数（すべて WCAG 2.2 AA 4.5:1 以上）。
pub const COLOR_DARK_WINDOW_BG: COLORREF = rgb(32, 32, 32);
pub const COLOR_DARK_TAB_BG: COLORREF = rgb(37, 37, 38);
pub const COLOR_DARK_TAB_HEADER_BG: COLORREF = rgb(45, 45, 48);
pub const COLOR_DARK_TAB_BORDER: COLORREF = rgb(72, 72, 76);
pub const COLOR_DARK_INPUT_BG: COLORREF = rgb(25, 25, 25);
pub const COLOR_DARK_CODE_BG: COLORREF = rgb(22, 24, 28);
pub const COLOR_DARK_TEXT_NORMAL: COLORREF = rgb(240, 242, 245);
pub const COLOR_DARK_TEXT_MUTED: COLORREF = rgb(190, 195, 204);
pub const COLOR_DARK_TEXT_DANGER: COLORREF = rgb(255, 148, 148);
pub const COLOR_DARK_TEXT_INFO: COLORREF = rgb(130, 195, 255);
pub const COLOR_DARK_TEXT_OK: COLORREF = rgb(122, 232, 160);

/// テーマ別の配色パレット（ライト / ダーク / ハイコントラストの 3 モード対応）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub is_high_contrast: bool,
    pub is_dark: bool,
    pub window_bg: COLORREF,
    pub tab_bg: COLORREF,
    pub tab_header_bg: COLORREF,
    pub tab_border: COLORREF,
    pub input_bg: COLORREF,
    pub code_bg: COLORREF,
    pub code_text: COLORREF,
    pub text_normal: COLORREF,
    pub text_muted: COLORREF,
    pub text_danger: COLORREF,
    pub text_info: COLORREF,
    pub text_ok: COLORREF,
}

/// 現在の Windows でハイコントラストモードが有効か判定する。
pub fn is_high_contrast_enabled() -> bool {
    let mut hc = HIGHCONTRASTW::default();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size_of::<HIGHCONTRASTW>() as UINT,
            (&raw mut hc).cast(),
            0,
        )
    };
    ok != 0 && (hc.dwFlags & HCF_HIGHCONTRASTON) != 0
}

/// OS のダークモード設定（`AppsUseLightTheme == 0` かつ非ハイコントラスト）を判定する。
pub fn is_system_dark_mode() -> bool {
    if is_high_contrast_enabled() {
        return false;
    }
    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val_name = to_wide("AppsUseLightTheme");
    let mut val: DWORD = 1;
    let mut size: DWORD = size_of::<DWORD>() as DWORD;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut val).cast(),
            &raw mut size,
        )
    };
    status == 0 && val == 0
}

/// ハイコントラスト有無・ダークモード有無・システムカラーから有効な配色パレットを解決する。
pub fn resolve_palette_with_dark(
    high_contrast: bool,
    dark_mode: bool,
    sys_window: COLORREF,
    sys_window_text: COLORREF,
    sys_btn_face: COLORREF,
    sys_hotlight: COLORREF,
) -> ThemePalette {
    if high_contrast {
        let info_color = if sys_hotlight != sys_btn_face {
            sys_hotlight
        } else {
            sys_window_text
        };
        ThemePalette {
            is_high_contrast: true,
            is_dark: false,
            window_bg: sys_btn_face,
            tab_bg: sys_btn_face,
            tab_header_bg: sys_btn_face,
            tab_border: sys_window_text,
            input_bg: sys_window,
            code_bg: sys_window,
            code_text: sys_window_text,
            text_normal: sys_window_text,
            text_muted: sys_window_text,
            text_danger: sys_window_text,
            text_info: info_color,
            text_ok: sys_window_text,
        }
    } else if dark_mode {
        ThemePalette {
            is_high_contrast: false,
            is_dark: true,
            window_bg: COLOR_DARK_WINDOW_BG,
            tab_bg: COLOR_DARK_TAB_BG,
            tab_header_bg: COLOR_DARK_TAB_HEADER_BG,
            tab_border: COLOR_DARK_TAB_BORDER,
            input_bg: COLOR_DARK_INPUT_BG,
            code_bg: COLOR_DARK_CODE_BG,
            code_text: COLOR_DARK_TEXT_NORMAL,
            text_normal: COLOR_DARK_TEXT_NORMAL,
            text_muted: COLOR_DARK_TEXT_MUTED,
            text_danger: COLOR_DARK_TEXT_DANGER,
            text_info: COLOR_DARK_TEXT_INFO,
            text_ok: COLOR_DARK_TEXT_OK,
        }
    } else {
        ThemePalette {
            is_high_contrast: false,
            is_dark: false,
            window_bg: sys_btn_face,
            tab_bg: COLOR_TAB_BG,
            tab_header_bg: sys_btn_face,
            tab_border: rgb(208, 213, 221),
            input_bg: sys_window,
            code_bg: COLOR_CODE_BG,
            code_text: sys_window_text,
            text_normal: sys_window_text,
            text_muted: rgb(82, 92, 108),
            text_danger: COLOR_TEXT_DANGER,
            text_info: COLOR_TEXT_INFO,
            text_ok: COLOR_TEXT_OK,
        }
    }
}

/// 既存テスト互換のラッパー（ライト / ハイコントラスト判定）。
#[cfg(test)]
fn resolve_palette(
    high_contrast: bool,
    sys_window: COLORREF,
    sys_window_text: COLORREF,
    sys_btn_face: COLORREF,
    sys_hotlight: COLORREF,
) -> ThemePalette {
    resolve_palette_with_dark(
        high_contrast,
        false,
        sys_window,
        sys_window_text,
        sys_btn_face,
        sys_hotlight,
    )
}

/// ウィンドウタイトルバーに Windows 11 ダークモード属性を適用する。
pub fn apply_dwm_dark_mode(hwnd: HWND, dark: bool) {
    if hwnd == 0 {
        return;
    }
    let val: BOOL = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const val).cast(),
            size_of::<BOOL>() as DWORD,
        );
    }
}

/// コントロールへテーマ名（`Some("")` は Visual Style 無効化、`None` は既定復帰）を適用する。
pub fn apply_control_theme(hwnd: HWND, theme_name: Option<&str>) {
    if hwnd == 0 {
        return;
    }
    match theme_name {
        Some("") => {
            let empty = to_wide("");
            unsafe {
                let _ = SetWindowTheme(hwnd, empty.as_ptr(), empty.as_ptr());
            }
        }
        Some(name) => {
            let w = to_wide(name);
            unsafe {
                let _ = SetWindowTheme(hwnd, w.as_ptr(), null());
            }
        }
        None => unsafe {
            let _ = SetWindowTheme(hwnd, null(), null());
        },
    }
}

/// リストビューのテーマおよび背景色・文字色をテーマパレットに合わせて更新する。
pub fn apply_listview_theme(hwnd_list: HWND, pal: &ThemePalette) {
    if hwnd_list == 0 {
        return;
    }
    let hwnd_header = unsafe { SendMessageW(hwnd_list, LVM_GETHEADER, 0, 0) } as HWND;
    if pal.is_high_contrast {
        apply_control_theme(hwnd_list, None);
        apply_control_theme(hwnd_header, Some(""));
        unsafe {
            SendMessageW(hwnd_list, LVM_SETBKCOLOR, 0, pal.input_bg as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTBKCOLOR, 0, pal.input_bg as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTCOLOR, 0, pal.text_normal as LPARAM);
        }
    } else if pal.is_dark {
        apply_control_theme(hwnd_list, Some("DarkMode_Explorer"));
        apply_control_theme(hwnd_header, Some("DarkMode_ItemsView"));
        unsafe {
            SendMessageW(hwnd_list, LVM_SETBKCOLOR, 0, pal.input_bg as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTBKCOLOR, 0, pal.input_bg as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTCOLOR, 0, pal.text_normal as LPARAM);
        }
    } else {
        apply_control_theme(hwnd_list, Some("Explorer"));
        apply_control_theme(hwnd_header, Some("Explorer"));
        unsafe {
            SendMessageW(hwnd_list, LVM_SETBKCOLOR, 0, COLOR_TAB_BG as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTBKCOLOR, 0, COLOR_TAB_BG as LPARAM);
            SendMessageW(hwnd_list, LVM_SETTEXTCOLOR, 0, pal.text_normal as LPARAM);
        }
    }
}

/// DPIに応じた通常UIフォント・等幅フォントおよび共通背景ブラシを保持・管理する。
pub struct ThemeFonts {
    pub ui_font: FontGuard,
    pub mono_font: FontGuard,
    pub bold_font: FontGuard,
    pub window_bg_brush: BrushGuard,
    pub tab_bg_brush: BrushGuard,
    pub input_bg_brush: BrushGuard,
    pub code_bg_brush: BrushGuard,
    pub palette: ThemePalette,
}

impl ThemeFonts {
    pub fn for_dpi(dpi: u32) -> Self {
        let dpi = dpi.max(96);
        let mut ncm = NONCLIENTMETRICSW::default();
        let ok = unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                size_of::<NONCLIENTMETRICSW>() as UINT,
                (&raw mut ncm).cast(),
                0,
                dpi,
            )
        };
        if ok == 0 {
            unsafe {
                SystemParametersInfoW(
                    SPI_GETNONCLIENTMETRICS,
                    size_of::<NONCLIENTMETRICSW>() as UINT,
                    (&raw mut ncm).cast(),
                    0,
                );
            }
        }

        let mut ui_lf = ncm.lfMessageFont;
        let target_ui_h = -scale_dpi(13, dpi);
        if ui_lf.lfHeight == 0 || ui_lf.lfHeight.abs() < target_ui_h.abs() {
            ui_lf.lfHeight = target_ui_h;
        }
        let ui_hfont = unsafe { CreateFontIndirectW(&raw const ui_lf) };

        let mut bold_lf = ui_lf;
        bold_lf.lfWeight = FW_BOLD;
        let bold_hfont = unsafe { CreateFontIndirectW(&raw const bold_lf) };

        let mono_face = to_wide("BIZ UDGothic");
        let mono_height = -scale_dpi(13, dpi);
        let mono_hfont = unsafe {
            CreateFontW(
                mono_height,
                0,
                0,
                0,
                FW_NORMAL,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                FIXED_PITCH | FF_MODERN,
                mono_face.as_ptr(),
            )
        };

        let hc = is_high_contrast_enabled();
        let dark = !hc && is_system_dark_mode();
        let palette = unsafe {
            resolve_palette_with_dark(
                hc,
                dark,
                GetSysColor(COLOR_WINDOW),
                GetSysColor(COLOR_WINDOWTEXT),
                GetSysColor(COLOR_BTNFACE),
                GetSysColor(COLOR_HOTLIGHT),
            )
        };
        let window_bg_brush = unsafe { CreateSolidBrush(palette.window_bg) };
        let tab_bg_brush = unsafe { CreateSolidBrush(palette.tab_bg) };
        let input_bg_brush = unsafe { CreateSolidBrush(palette.input_bg) };
        let code_bg_brush = unsafe { CreateSolidBrush(palette.code_bg) };

        Self {
            ui_font: FontGuard(ui_hfont),
            mono_font: FontGuard(mono_hfont),
            bold_font: FontGuard(bold_hfont),
            window_bg_brush: BrushGuard(window_bg_brush),
            tab_bg_brush: BrushGuard(tab_bg_brush),
            input_bg_brush: BrushGuard(input_bg_brush),
            code_bg_brush: BrushGuard(code_bg_brush),
            palette,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(clr: COLORREF) -> f64 {
        let to_lin = |c: u8| {
            let s = (c as f64) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        let r = to_lin((clr & 0xFF) as u8);
        let g = to_lin(((clr >> 8) & 0xFF) as u8);
        let b = to_lin(((clr >> 16) & 0xFF) as u8);
        0.2126 * r + 0.7152 * g + 0.7220 * 0.0 + 0.0722 * b
    }

    fn contrast_ratio(fg: COLORREF, bg: COLORREF) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn phase4_resolve_palette_uses_system_colors_in_high_contrast() {
        let light = resolve_palette(false, 0x00FF_FFFF, 0x0000_0000, 0x00F0_F0F0, 0x00FF_0000);
        assert!(!light.is_high_contrast);
        assert!(!light.is_dark);
        assert_eq!(light.tab_bg, COLOR_TAB_BG);
        assert_eq!(light.code_bg, COLOR_CODE_BG);
        assert_eq!(light.text_danger, COLOR_TEXT_DANGER);

        let hc_dark = resolve_palette(true, 0x0000_0000, 0x00FF_FFFF, 0x0000_0000, 0x00FF_FF00);
        assert!(hc_dark.is_high_contrast);
        assert!(!hc_dark.is_dark);
        assert_eq!(hc_dark.tab_bg, 0x0000_0000);
        assert_eq!(hc_dark.code_bg, 0x0000_0000);
        assert_eq!(hc_dark.code_text, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_danger, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_ok, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_info, 0x00FF_FF00);
    }

    #[test]
    fn dark_palette_takes_effect_and_high_contrast_overrides_dark() {
        let dark = resolve_palette_with_dark(
            false,
            true,
            0x00FF_FFFF,
            0x0000_0000,
            0x00F0_F0F0,
            0x00FF_0000,
        );
        assert!(dark.is_dark);
        assert!(!dark.is_high_contrast);
        assert_eq!(dark.window_bg, COLOR_DARK_WINDOW_BG);
        assert_eq!(dark.tab_bg, COLOR_DARK_TAB_BG);

        let hc = resolve_palette_with_dark(
            true,
            true,
            0x0000_0000,
            0x00FF_FFFF,
            0x0000_0000,
            0x00FF_FF00,
        );
        assert!(hc.is_high_contrast);
        assert!(!hc.is_dark);
    }

    #[test]
    fn all_light_and_dark_palette_pairs_meet_wcag_aa() {
        let pairs = [
            // ライトモード
            (COLOR_TEXT_DANGER, COLOR_TAB_BG),
            (COLOR_TEXT_INFO, COLOR_TAB_BG),
            (COLOR_TEXT_OK, COLOR_TAB_BG),
            // ダークモード
            (COLOR_DARK_TEXT_NORMAL, COLOR_DARK_WINDOW_BG),
            (COLOR_DARK_TEXT_NORMAL, COLOR_DARK_TAB_BG),
            (COLOR_DARK_TEXT_NORMAL, COLOR_DARK_INPUT_BG),
            (COLOR_DARK_TEXT_NORMAL, COLOR_DARK_CODE_BG),
            (COLOR_DARK_TEXT_MUTED, COLOR_DARK_TAB_HEADER_BG),
            (COLOR_DARK_TEXT_DANGER, COLOR_DARK_WINDOW_BG),
            (COLOR_DARK_TEXT_DANGER, COLOR_DARK_TAB_BG),
            (COLOR_DARK_TEXT_INFO, COLOR_DARK_TAB_BG),
            (COLOR_DARK_TEXT_OK, COLOR_DARK_WINDOW_BG),
        ];
        for (idx, &(fg, bg)) in pairs.iter().enumerate() {
            let ratio = contrast_ratio(fg, bg);
            assert!(
                ratio >= 4.5,
                "Palette pair {idx} contrast ratio {ratio:.2} is below 4.5"
            );
        }
    }
}
