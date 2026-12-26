use std::mem::size_of;

use crate::infra::win32_ffi::*;

/// タブ内部（SysTabControl32 ペイン）用の純白背景色 (RGB: #FFFFFF)。
pub const COLOR_TAB_BG: COLORREF = 0x00FF_FFFF;
/// コマンドプレビュー・実行ログ欄用の淡色スレート背景色 (RGB: #F8FAFC -> BGR: 0x00FC_FAF8)。
pub const COLOR_CODE_BG: COLORREF = 0x00FC_FAF8;
/// 警告・エラー系テキスト色 (RGB: #B91C1C)。
pub const COLOR_TEXT_DANGER: COLORREF = 0x001C_1CB9;
/// 通常情報・モード解説系テキスト色 (RGB: #0F3A78)。
pub const COLOR_TEXT_INFO: COLORREF = 0x0078_3A0F;
/// 正常・確認OK系テキスト色 (RGB: #156B3D)。
pub const COLOR_TEXT_OK: COLORREF = 0x003D_6B15;

/// テーマ別の配色パレット（通常時はライト固定色、ハイコントラスト時はシステム配色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub is_high_contrast: bool,
    pub tab_bg: COLORREF,
    pub code_bg: COLORREF,
    pub code_text: COLORREF,
    pub text_normal: COLORREF,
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

/// ハイコントラスト有無とシステムカラーから有効な配色パレットを解決する。
pub fn resolve_palette(
    high_contrast: bool,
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
            tab_bg: sys_btn_face,
            code_bg: sys_window,
            code_text: sys_window_text,
            text_normal: sys_window_text,
            text_danger: sys_window_text,
            text_info: info_color,
            text_ok: sys_window_text,
        }
    } else {
        ThemePalette {
            is_high_contrast: false,
            tab_bg: COLOR_TAB_BG,
            code_bg: COLOR_CODE_BG,
            code_text: sys_window_text,
            text_normal: sys_window_text,
            text_danger: COLOR_TEXT_DANGER,
            text_info: COLOR_TEXT_INFO,
            text_ok: COLOR_TEXT_OK,
        }
    }
}

/// DPIに応じた通常UIフォント・等幅フォントおよび共通背景ブラシを保持・管理する。
pub struct ThemeFonts {
    pub ui_font: FontGuard,
    pub mono_font: FontGuard,
    pub bold_font: FontGuard,
    pub tab_bg_brush: BrushGuard,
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

        let palette = unsafe {
            resolve_palette(
                is_high_contrast_enabled(),
                GetSysColor(COLOR_WINDOW),
                GetSysColor(COLOR_WINDOWTEXT),
                GetSysColor(COLOR_BTNFACE),
                GetSysColor(COLOR_HOTLIGHT),
            )
        };
        let tab_bg_brush = unsafe { CreateSolidBrush(palette.tab_bg) };
        let code_bg_brush = unsafe { CreateSolidBrush(palette.code_bg) };

        Self {
            ui_font: FontGuard(ui_hfont),
            mono_font: FontGuard(mono_hfont),
            bold_font: FontGuard(bold_hfont),
            tab_bg_brush: BrushGuard(tab_bg_brush),
            code_bg_brush: BrushGuard(code_bg_brush),
            palette,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase4_resolve_palette_uses_system_colors_in_high_contrast() {
        let light = resolve_palette(false, 0x00FF_FFFF, 0x0000_0000, 0x00F0_F0F0, 0x00FF_0000);
        assert!(!light.is_high_contrast);
        assert_eq!(light.tab_bg, COLOR_TAB_BG);
        assert_eq!(light.code_bg, COLOR_CODE_BG);
        assert_eq!(light.text_danger, COLOR_TEXT_DANGER);

        let hc_dark = resolve_palette(true, 0x0000_0000, 0x00FF_FFFF, 0x0000_0000, 0x00FF_FF00);
        assert!(hc_dark.is_high_contrast);
        assert_eq!(hc_dark.tab_bg, 0x0000_0000);
        assert_eq!(hc_dark.code_bg, 0x0000_0000);
        assert_eq!(hc_dark.code_text, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_danger, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_ok, 0x00FF_FFFF);
        assert_eq!(hc_dark.text_info, 0x00FF_FF00);
    }
}
