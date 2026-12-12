use crate::affix::{AffixStyle, AffixView};
use crate::feedback::{single_line, Feedback};
use crate::build_data::{class_label, BuildData, SkillNode};
use crate::character_class::CharacterClass;
use crate::capture::WindowTarget;
use crate::icon_rim::{IconRim, RimFrame, RimShape};
use crate::matcher::{MatchResult, ViewKind};
use crate::paragon::{Mark, MarkKind, ParagonView};
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, VK_1, VK_2, VK_3, VK_4, VK_5,
    MOD_NOREPEAT, VK_F10, VK_F8, VK_F9,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, LoadIconW, PeekMessageW, RegisterClassExW, SetForegroundWindow,
    ShowWindow, TrackPopupMenu, TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW,
    MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PM_REMOVE, SW_HIDE,
    SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, ULW_ALPHA, WM_APP, WM_HOTKEY,
    WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::WM_INPUT;

#[cfg(test)]
#[path = "feedback_replay.rs"]
mod feedback_replay;

#[cfg(test)]
#[path = "warplan_replay.rs"]
mod warplan_replay;

const HK_TOGGLE: i32 = 1;
const HK_QUIT: i32 = 2;
const HK_AFFIX_DETAILS: i32 = 3;
const HK_VAR_BASE: i32 = 10;
const WM_TRAYICON: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1001;
const MENU_TOGGLE: u32 = 2001;
const MENU_QUIT: u32 = 2002;
const MENU_VAR_BASE: u32 = 2100;

pub enum OverlayEvent {
    None,
    Quit,
    Changed,
    AffixHelp,
    CycleComparison,
}

/// Per-node result of the bezel search, kept for the `--rim-dump` pixel audit.
#[derive(Clone, Debug)]
pub struct RimRecord {
    pub id: u32,
    pub name: String,
    pub kind: String,
    pub shape: &'static str,
    pub visible: bool,
    pub nominal: [f32; 3],
    pub rim: Option<[f32; 4]>,
    pub quality: f32,
    pub stroke: f32,
}

struct CachedBrushes {
    gold_ring: ID2D1SolidColorBrush,
    badge_bg: ID2D1SolidColorBrush,
    text_gold: ID2D1SolidColorBrush,
    cyan_ring: ID2D1SolidColorBrush,
    green_ring: ID2D1SolidColorBrush,
    violet_ring: ID2D1SolidColorBrush,
    hud_bg: ID2D1SolidColorBrush,
    hud_border: ID2D1SolidColorBrush,
    hud_locked: ID2D1SolidColorBrush,
    hud_idle: ID2D1SolidColorBrush,
}

pub struct Direct2DOverlay {
    hwnd: HWND,
    width: i32,
    height: i32,
    mem_dc: HDC,
    bitmap: HBITMAP,
    _d2d_factory: ID2D1Factory,
    dc_target: ID2D1DCRenderTarget,
    d2d_rt: ID2D1RenderTarget,
    dwrite_factory: IDWriteFactory,
    hud_font: IDWriteTextFormat,
    brushes: CachedBrushes,
    other_target: Option<(ID2D1RenderTarget, CachedBrushes)>,
    board_surface: Option<crate::paragon_surface::BoardSurface>,
    board_unavailable: bool,
    board_target_active: bool,
    cached_font_px: i32,
    cached_skill_font: Option<IDWriteTextFormat>,
    variant_names: Vec<String>,
    window_shown: bool,
    pub visible: bool,
    pub variant_idx: usize,
    pub num_variants: usize,
    pub affix_style: AffixStyle,
    pub affix_details: bool,
    pub detail_panel: Option<crate::matcher::RectI>,
    listening_for_alt: bool,
    alt_down: bool,
    alt_tap: bool,
    pub rim_records: Vec<RimRecord>,
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_NCHITTEST {
        return LRESULT(windows::Win32::UI::WindowsAndMessaging::HTTRANSPARENT as i32 as isize);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

impl Direct2DOverlay {
    unsafe fn brushes_for(rt: &ID2D1RenderTarget) -> windows::core::Result<CachedBrushes> {

        // Pre-cache all brushes ONCE (0 COM allocations per frame!)
        let brushes = CachedBrushes {
            gold_ring: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.84,
                    b: 0.25,
                    a: 0.96,
                },
                None,
            )?,
            badge_bg: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.07,
                    g: 0.055,
                    b: 0.05,
                    a: 0.86,
                },
                None,
            )?,
            text_gold: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.94,
                    b: 0.70,
                    a: 1.0,
                },
                None,
            )?,
            cyan_ring: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.90,
                    b: 1.0,
                    a: 0.95,
                },
                None,
            )?,
            green_ring: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.41,
                    g: 0.94,
                    b: 0.68,
                    a: 0.92,
                },
                None,
            )?,
            violet_ring: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 0.78, g: 0.58, b: 1.0, a: 0.96 },
                None,
            )?,
            hud_bg: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.07,
                    g: 0.06,
                    b: 0.08,
                    a: 0.84,
                },
                None,
            )?,
            hud_border: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.83,
                    g: 0.69,
                    b: 0.22,
                    a: 0.72,
                },
                None,
            )?,
            hud_locked: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.41,
                    g: 0.94,
                    b: 0.68,
                    a: 1.0,
                },
                None,
            )?,
            hud_idle: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.94,
                    g: 0.89,
                    b: 0.76,
                    a: 0.95,
                },
                None,
            )?,
        };
        Ok(brushes)
    }

    fn select_board_target(&mut self, want_board: bool, target: WindowTarget) {
        let resized = self.board_surface.as_ref().is_some_and(|s| s.bounds != target);
        if self.board_target_active && (!want_board || resized || self.board_unavailable) {
            self.set_window_active(false);
            let (rt, brushes) = self.other_target.as_mut().unwrap();
            std::mem::swap(&mut self.d2d_rt, rt);
            std::mem::swap(&mut self.brushes, brushes);
            self.board_target_active = false;
        }
        if resized || self.board_unavailable {
            self.board_surface = None;
            self.other_target = None;
        }
        if !want_board { self.board_unavailable = false; return; }
        if self.board_target_active || self.board_unavailable { return; }
        if self.board_surface.is_none() {
            let created = unsafe {
                crate::paragon_surface::BoardSurface::new(&self._d2d_factory, target)
                    .and_then(|(surface, rt)| Ok((surface, Self::brushes_for(&rt)?, rt)))
            };
            let Ok((surface, brushes, rt)) = created else { self.board_unavailable = true; return };
            self.board_surface = Some(surface);
            self.other_target = Some((rt, brushes));
        }
        self.set_window_active(false);
        let (rt, brushes) = self.other_target.as_mut().unwrap();
        std::mem::swap(&mut self.d2d_rt, rt);
        std::mem::swap(&mut self.brushes, brushes);
        self.board_target_active = true;
    }

    pub fn new(
        width: i32,
        height: i32,
        variant_names: Vec<String>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let layer = Self::layer(width, height, variant_names)?;
        let hwnd = layer.hwnd;
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let _ = RegisterHotKey(hwnd, HK_AFFIX_DETAILS, MOD_NOREPEAT, VK_F8.0 as u32);
            let _ = RegisterHotKey(hwnd, HK_TOGGLE, MOD_NOREPEAT, VK_F9.0 as u32);
            let _ = RegisterHotKey(hwnd, HK_QUIT, HOT_KEY_MODIFIERS(0), VK_F10.0 as u32);
            let vks = [VK_1, VK_2, VK_3, VK_4, VK_5];
            for (i, vk) in vks.iter().enumerate() {
                let _ = RegisterHotKey(hwnd, HK_VAR_BASE + i as i32, MOD_ALT, vk.0 as u32);
            }

            // Add Windows System Tray Icon
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_ID,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: LoadIconW(hinst, PCWSTR(1usize as *const u16))?,
                ..Default::default()
            };
            let tip: Vec<u16> = "洪哥暗黑4助手 (右键菜单 · F9隐藏 · F10退出)"
                .encode_utf16()
                .collect();
            let n = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
        Ok(layer)
    }

    fn layer(width: i32, height: i32, variant_names: Vec<String>) -> Result<Self, Box<dyn std::error::Error>> {
        let num_variants = variant_names.len();
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class_name = w!("HongHUDLayeredOverlay");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassExW(&wc);

            // Standard WS_EX_LAYERED click-through window (100% compatible with RustDesk / Parsec / OBS!)
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("HongHUD-D4 Overlay"),
                WS_POPUP,
                0,
                0,
                width,
                height,
                None,
                None,
                hinst,
                None,
            )?;


            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(mem_dc, bitmap);
            ReleaseDC(HWND::default(), screen_dc);

            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let d2d_rt = d2d_factory.CreateDCRenderTarget(&props)?;
            let rt: ID2D1RenderTarget = d2d_rt.cast()?;
            let brushes = Self::brushes_for(&rt)?;

            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let hud_font = dwrite_factory.CreateTextFormat(
                w!("Microsoft YaHei"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("zh-CN"),
            )?;
            let _ = hud_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = hud_font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);


            Ok(Self {
                hwnd,
                width,
                height,
                mem_dc,
                bitmap,
                _d2d_factory: d2d_factory,
                dc_target: d2d_rt,
                d2d_rt: rt,
                dwrite_factory,
                hud_font,
                brushes,
                other_target: None,
                board_surface: None,
                board_unavailable: false,
                board_target_active: false,
                cached_font_px: 0,
                cached_skill_font: None,
                variant_names,
                window_shown: false,
                visible: true,
                variant_idx: 0,
                num_variants,
                rim_records: Vec::new(),
                affix_style: AffixStyle::default(),
                affix_details: false,
                detail_panel: None,
                listening_for_alt: false,
                alt_down: false,
                alt_tap: false,
            })
        }
    }

    pub fn set_window_active(&mut self, active: bool) {
        if self.window_shown == active {
            return;
        }
        unsafe {
            let hwnd = self.board_surface.as_ref().filter(|_| self.board_target_active).map_or(self.hwnd, |s| s.hwnd);
            let _ = ShowWindow(hwnd, if active { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        self.window_shown = active;
    }

    pub fn set_variants(&mut self, names: Vec<String>) {
        self.num_variants = names.len();
        self.variant_names = names;
        self.variant_idx = 0;
    }

    fn listen_for_alt(&mut self, enable: bool) {
        if self.listening_for_alt == enable { return; }
        let device = RAWINPUTDEVICE {
            usUsagePage: 1, usUsage: 6,
            dwFlags: if enable { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if enable { self.hwnd } else { HWND::default() },
        };
        if unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok() {
            self.listening_for_alt = enable;
        }
        self.alt_down = false;
        self.alt_tap = false;
    }

    unsafe fn comparison_key(&mut self, data: LPARAM) -> bool {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        if GetRawInputData(HRAWINPUT(data.0 as _), RID_INPUT, Some((&mut input as *mut RAWINPUT).cast()),
            &mut size, size_of::<RAWINPUTHEADER>() as u32) == u32::MAX
            || input.header.dwType != RIM_TYPEKEYBOARD.0 { return false; }
        let key = input.data.keyboard;
        let down = key.Flags & 1 == 0;
        if matches!(key.VKey, 0x12 | 0xa4 | 0xa5) {
            if down && !self.alt_down { self.alt_tap = true; }
            self.alt_down = down;
            if !down { return std::mem::take(&mut self.alt_tap); }
        } else if down {
            self.alt_tap = false;
        }
        false
    }

    pub fn poll_events(&mut self, has_affix_tooltip: bool, can_cycle: bool) -> OverlayEvent {
        self.listen_for_alt(can_cycle && self.visible && self.window_shown);
        unsafe {
            let mut msg = MSG::default();
            let mut changed = false;
            let mut affix_help = false;
            let mut cycle = false;
            while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_INPUT && self.listening_for_alt {
                    cycle ^= self.comparison_key(msg.lParam);
                } else if msg.message == WM_HOTKEY {
                    let id = msg.wParam.0 as i32;
                    if id == HK_QUIT {
                        return OverlayEvent::Quit;
                    } else if id == HK_AFFIX_DETAILS && self.visible {
                        if has_affix_tooltip {
                            self.affix_details = !self.affix_details;
                            changed = true;
                        } else {
                            affix_help = true;
                        }
                    } else if id == HK_TOGGLE {
                        self.visible = !self.visible;
                        changed = true;
                    } else if id >= HK_VAR_BASE && id < HK_VAR_BASE + self.num_variants as i32 {
                        self.variant_idx = (id - HK_VAR_BASE) as usize;
                        changed = true;
                    }
                } else if msg.message == WM_TRAYICON && (msg.lParam.0 as u32) == WM_RBUTTONUP {
                    match self.show_tray_menu() {
                        OverlayEvent::Quit => return OverlayEvent::Quit,
                        OverlayEvent::Changed => changed = true,
                        OverlayEvent::None | OverlayEvent::AffixHelp | OverlayEvent::CycleComparison => {}
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if cycle && crate::capture::get_foreground_diablo().is_some() {
                OverlayEvent::CycleComparison
            } else if affix_help {
                OverlayEvent::AffixHelp
            } else if changed {
                OverlayEvent::Changed
            } else {
                OverlayEvent::None
            }
        }
    }

    unsafe fn show_tray_menu(&mut self) -> OverlayEvent {
        let Ok(hmenu) = CreatePopupMenu() else {
            return OverlayEvent::None;
        };
        for (i, name) in self.variant_names.iter().enumerate() {
            let flags = MF_STRING
                | if i == self.variant_idx {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let wide: Vec<u16> = format!("{} (Alt+{})\0", name, i + 1)
                .encode_utf16()
                .collect();
            let _ = AppendMenuW(
                hmenu,
                flags,
                (MENU_VAR_BASE + i as u32) as usize,
                PCWSTR(wide.as_ptr()),
            );
        }
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        let toggle_label: Vec<u16> = if self.visible {
            "隐藏悬浮层 (F9)\0".encode_utf16().collect()
        } else {
            "显示悬浮层 (F9)\0".encode_utf16().collect()
        };
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            MENU_TOGGLE as usize,
            PCWSTR(toggle_label.as_ptr()),
        );
        let quit_label: Vec<u16> = "退出悬浮层 (F10)\0".encode_utf16().collect();
        let _ = AppendMenuW(
            hmenu,
            MF_STRING,
            MENU_QUIT as usize,
            PCWSTR(quit_label.as_ptr()),
        );

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(self.hwnd);
        let cmd = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            self.hwnd,
            None,
        )
        .0 as u32;
        let _ = DestroyMenu(hmenu);

        if cmd == MENU_QUIT {
            OverlayEvent::Quit
        } else if cmd == MENU_TOGGLE {
            self.visible = !self.visible;
            OverlayEvent::Changed
        } else if cmd >= MENU_VAR_BASE && cmd < MENU_VAR_BASE + self.num_variants as u32 {
            self.variant_idx = (cmd - MENU_VAR_BASE) as usize;
            OverlayEvent::Changed
        } else {
            OverlayEvent::None
        }
    }

    fn ensure_skill_font(&mut self, px: i32) {
        if self.cached_font_px == px && self.cached_skill_font.is_some() {
            return;
        }
        unsafe {
            if let Ok(f) = self.dwrite_factory.CreateTextFormat(
                w!("Microsoft YaHei"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                px as f32,
                w!("zh-CN"),
            ) {
                let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                self.cached_font_px = px;
                self.cached_skill_font = Some(f);
            }
        }
    }

    fn resize_surface(&mut self, width: i32, height: i32) -> windows::core::Result<()> {
        if (self.width, self.height) == (width, height) {
            return Ok(());
        }
        unsafe {
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB.0;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(self.mem_dc, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.mem_dc, bitmap);
            let _ = DeleteObject(self.bitmap);
            self.bitmap = bitmap;
            self.width = width;
            self.height = height;
        }
        Ok(())
    }

    pub fn composited_board(&self) -> bool {
        self.board_target_active
    }

    pub fn render(
        &mut self, build: &BuildData, m: &MatchResult, target: WindowTarget, frame: Option<&[u8]>,
        paragon: Option<&ParagonView>, warplan: Option<&crate::warplan::WarplanView>,
        affixes: [Option<&AffixView>; 2], feedback: Feedback,
        game_class: Option<CharacterClass>,
    ) -> bool {
        if self
            .resize_surface(target.width as i32, target.height as i32)
            .is_err()
        {
            return false;
        }
        self.select_board_target(self.visible && paragon.and_then(|v| v.marks.first())
            .is_some_and(|m| m.pitch >= target.height as f32 * 0.054), target);
        if self.draw(build, m, target, frame, paragon, warplan, affixes, feedback, game_class) {
            return true;
        }
        if self.board_target_active && self.board_unavailable {
            self.select_board_target(true, target);
            return self.draw(build, m, target, frame, paragon, warplan, affixes, feedback, game_class);
        }
        false
    }

    fn draw(
        &mut self, build: &BuildData, m: &MatchResult, target: WindowTarget, frame: Option<&[u8]>,
        paragon: Option<&ParagonView>, warplan: Option<&crate::warplan::WarplanView>,
        affixes: [Option<&AffixView>; 2], feedback: Feedback,
        game_class: Option<CharacterClass>,
    ) -> bool {
        self.rim_records.clear();

        let font_px = (22.0 * m.scale).clamp(11.0, 28.0).round() as i32;
        if warplan.is_some() && self.visible {
            self.ensure_skill_font((self.height / 80).clamp(11, 24));
        } else if paragon.is_some() && self.visible {
            self.ensure_skill_font(15);
        } else if self.visible && m.locked {
            self.ensure_skill_font(font_px);
        }

        unsafe {
            let rect = RECT {
                left: 0,
                top: 0,
                right: self.width,
                bottom: self.height,
            };
            if !self.board_target_active && self.dc_target.BindDC(self.mem_dc, &rect).is_err() {
                return false;
            }
            self.d2d_rt.BeginDraw();
            self.d2d_rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let variant = &build.variants[self.variant_idx];

            let affix_view = affixes[0].or(affixes[1]);
            self.detail_panel = None;
            let mut compact = false;
            if let Some(view) = paragon.filter(|_| self.visible) {
                let c = view.clip;
                self.d2d_rt.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: c.x as f32, top: c.y as f32,
                        right: (c.x + c.w) as f32, bottom: (c.y + c.h) as f32,
                    },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
                for (mark, position) in view.visible_marks(self.width, self.height) {
                    self.draw_paragon_mark(mark, position);
                }
                // Draw captions above every node, including nodes on adjacent boards.
                for (mark, position) in view.visible_marks(self.width, self.height).filter(|(m, _)| m.label.is_some()) {
                    self.draw_paragon_label(mark, position);
                }
                self.d2d_rt.PopAxisAlignedClip();
                for rect in &view.controls {
                    self.d2d_rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: rect.x as f32, top: rect.y as f32,
                                right: (rect.x + rect.w) as f32, bottom: (rect.y + rect.h) as f32,
                            },
                            radiusX: 4.0, radiusY: 4.0,
                        },
                        &self.brushes.gold_ring, 3.0, None,
                    );
                }
            } else if let Some(view) = warplan.filter(|_| self.visible) {
                for mark in &view.marks {
                    self.draw_warplan_mark(mark);
                }
            } else if self.visible && affix_view.is_some() {
                if let [Some(a), Some(b)] = affixes {
                    let (left,right) = if a.tooltip_header().x < b.tooltip_header().x { (a,b) } else { (b,a) };
                    for (position,(index,name,core)) in left.stats.iter().enumerate() {
                        let occurrence = left.stats[..position].iter().filter(|(_,key,_)| key == name).count();
                        if let Some((other,_,_)) = right.stats.iter().filter(|(_,key,_)| key == name).nth(occurrence) {
                            self.draw_affix_link(left.rows[*index], right.rows[*other], *core);
                        }
                    }
                }
                for view in affixes.into_iter().flatten() {
                    self.draw_affixes(view, build, variant);
                }
                if let Some(view) = affixes[0].filter(|_| self.affix_details) {
                    self.detail_panel = self.draw_affix_details(view, affixes[1], feedback, build, variant);
                    compact = self.detail_panel.is_none();
                }
            } else if paragon.is_none() && self.visible && m.locked && variant.unmatched == 0 {
                let mut pushed_clip = false;
                if let Some(c) = m.clip_rect {
                    self.d2d_rt.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: c.x as f32,
                            top: c.y as f32,
                            right: (c.x + c.w) as f32,
                            bottom: (c.y + c.h) as f32,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    pushed_clip = true;
                }

                let mut records = Vec::new();
                if let Some(pixels) = frame.filter(|pixels| pixels.len() == target.width * target.height * 4) {
                    let frame = RimFrame { pixels, width: target.width, height: target.height };
                    for node in &variant.nodes {
                        let shape = RimShape::for_node(node);
                        let (x, y) = m.canvas_to_screen(node.x, node.y);
                        let nominal = shape.nominal_rim(x, y, m.scale);
                        let visible = node_in_view(nominal, m.clip_rect, target);
                        let located = if visible {
                            frame.locate_skill(shape, x, y, m.scale)
                        } else {
                            None
                        };
                        let (rim, quality) = match located {
                            Some((rim, quality)) => (Some(rim), quality),
                            None => (None, 0.0),
                        };
                        records.push(RimRecord {
                            id: node.id,
                            name: node.name.clone(),
                            kind: node.kind.clone(),
                            shape: shape.label(),
                            visible,
                            nominal: [nominal.x, nominal.y, nominal.rx],
                            rim: rim.map(|r| [r.x, r.y, r.rx, r.ry]),
                            quality,
                            stroke: rim.map(|r| r.stroke_width()).unwrap_or(0.0),
                        });
                        if let Some(rim) = rim {
                            self.draw_rim(node, m, font_px as f32, rim);
                        }
                    }
                }
                self.rim_records = records;

                if pushed_clip {
                    self.d2d_rt.PopAxisAlignedClip();
                }

                // The skill canvas scrolls behind these fixed game controls.
                let fixed_controls: &[[f32; 4]] = match m.view {
                    ViewKind::Fullscreen => &[
                        [0.022, 0.069, 0.177, 0.217], // Available points
                        [0.777, 0.086, 0.990, 0.139], // Keyword search
                        [0.366, 0.878, 0.634, 0.948], // Skill allocation bar
                        [0.484, 0.855, 0.516, 0.901], // Allocation arrow
                    ],
                    ViewKind::Panel => &[[0.646, 0.126, 0.781, 0.219]],
                    ViewKind::None => &[],
                };
                let (width, height) = (self.width as f32, self.height as f32);
                for &[left, top, right, bottom] in fixed_controls {
                    self.d2d_rt.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: left * width,
                            top: top * height,
                            right: right * width,
                            bottom: bottom * height,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    self.d2d_rt.Clear(None);
                    self.d2d_rt.PopAxisAlignedClip();
                }
            }


            let status = if let Some(class) = game_class.filter(|class| class.id() != build.class_name) {
                format!("游戏角色是{}，当前配装适用于{}", class_label(class.id()), build.class_label())
            } else if let Some(view) = warplan {
                format!("{}  |  {} · {}", view.summary(build), build.bd, variant.name)
            } else if let Some(view) = paragon {
                let count = view.visible_marks(self.width, self.height).count();
                if view.needs_class_confirmation {
                    format!(
                        "{} · {} | 查看游戏资源球或打开装备栏确认职业",
                        build.bd, variant.name
                    )
                } else if let Some(instruction) = &view.instruction {
                    format!("{} · {} | {instruction}", build.bd, variant.name)
                } else if count == 0 {
                    format!("{} · {} | 巅峰盘定位中 · 缩小视野，露出盘边或接门", build.bd, variant.name)
                } else {
                    format!("{} · {} | {} · {} 个标记", build.bd, variant.name, view.boards.join(" / "), count)
                }
            } else if !feedback.empty() {
                let switch = affix_view.filter(|v| v.choices.len() > 1)
                    .map(|v| format!("{} · Alt 切换  |  ", single_line(&v.slot, 135)))
                    .unwrap_or_default();
                let details = if compact { " · 空间不足" }
                    else if self.affix_details { " · F8 收起" }
                    else if affixes[0].is_some() { " · F8 对照" } else { "" };
                let summary = feedback.summary_with_power(affixes.map(|view| view.and_then(AffixView::item_power)));
                format!("{switch}{summary}{details}  |  {} · {}", build.bd, variant.name)
            } else if m.locked {
                format!("{} · {} | 技能树已定位 · 显示攻略目标点数 · F9 显隐", build.bd, variant.name)
            } else if let Some(class) = game_class {
                format!(
                    "洪哥暗黑4助手 · {} | 已识别{} · F9隐藏",
                    variant.name,
                    class_label(class.id())
                )
            } else {
                format!("洪哥暗黑4助手 · {} | 等待识别游戏职业 · F9隐藏", variant.name)
            };

            let status = single_line(&status, self.width - 68);
            let wide: Vec<u16> = status.encode_utf16().collect();
            // CJK glyphs are much wider than the old 9.2px guess, which wrapped the
            // status line mid-word. Measure the real advance with DirectWrite.
            let text_w = self
                .dwrite_factory
                .CreateTextLayout(&wide, &self.hud_font, 4096.0, 64.0)
                .ok()
                .map(|layout| {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut metrics);
                    if metrics.width > 0.0 {
                        metrics.width
                    } else {
                        status.chars().count() as f32 * 13.0
                    }
                })
                .unwrap_or_else(|| status.chars().count() as f32 * 13.0);
            let pill_w = (text_w + 40.0).clamp(160.0, (self.width - 28).max(160) as f32);
            let pill_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 14.0,
                    top: 12.0,
                    right: 14.0 + pill_w,
                    bottom: 40.0,
                },
                radiusX: 6.0,
                radiusY: 6.0,
            };
            self.d2d_rt
                .FillRoundedRectangle(&pill_rect, &self.brushes.hud_bg);
            self.d2d_rt
                .DrawRoundedRectangle(&pill_rect, &self.brushes.hud_border, 1.2, None);
            let fg = if (m.locked || paragon.is_some_and(|p| p.visible_marks(self.width, self.height).next().is_some() || !p.controls.is_empty())
                || affixes.into_iter().flatten().any(|view| !view.rows.is_empty()
                    || view.power_matches())) && self.visible
            {
                &self.brushes.hud_locked
            } else {
                &self.brushes.hud_idle
            };
            let trect = D2D_RECT_F {
                left: 24.0,
                top: 12.0,
                right: 14.0 + pill_w - 8.0,
                bottom: 40.0,
            };
            self.d2d_rt.DrawText(
                &wide,
                &self.hud_font,
                &trect,
                fg,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );

            if self.d2d_rt.EndDraw(None, None).is_err() {
                self.board_unavailable = self.board_target_active;
                return false;
            }
            if self.board_target_active {
                if !self.board_surface.as_ref().unwrap().present() { self.board_unavailable = true; return false; }
                self.set_window_active(true);
                return true;
            }

            let screen_dc = GetDC(HWND::default());
            let pt_dst = POINT {
                x: target.left,
                y: target.top,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: self.width,
                cy: self.height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let presented = UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                Some(&pt_dst),
                Some(&sz),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            ReleaseDC(HWND::default(), screen_dc);
            if !presented {
                return false;
            }
        }
        self.set_window_active(true);
        true
    }

    unsafe fn draw_affix_link(&self, left: crate::matcher::RectI, right: crate::matcher::RectI, core: bool) {
        use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED};
        let x = (left.x + left.w) as f32;
        let end = right.x as f32;
        if x >= end { return; }
        let brush = if core { &self.brushes.gold_ring } else { &self.brushes.cyan_ring };
        let Ok(path) = self._d2d_factory.CreatePathGeometry() else { return; };
        let Ok(sink) = path.Open() else { return; };
        sink.BeginFigure(D2D_POINT_2F { x, y: left.y as f32 }, D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&[
            D2D_POINT_2F { x: end, y: right.y as f32 },
            D2D_POINT_2F { x: end, y: (right.y + right.h) as f32 },
            D2D_POINT_2F { x, y: (left.y + left.h) as f32 },
        ]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        if sink.Close().is_ok() {
            let opacity = brush.GetOpacity();
            brush.SetOpacity(0.20);
            self.d2d_rt.FillGeometry(&path, brush, None);
            brush.SetOpacity(opacity);
        }
    }

    unsafe fn draw_affixes(&self, view: &AffixView, build: &BuildData, variant: &crate::build_data::BuildVariant) {
        let scale = (self.height as f32 / 1152.0).clamp(0.65, 2.5);
        for r in [view.power_marker(scale), view.implicit_marker(build, variant, scale)].into_iter().flatten() {
            self.d2d_rt.FillRectangle(&D2D_RECT_F {
                left: r.x as f32, top: r.y as f32,
                right: (r.x + r.w) as f32, bottom: (r.y + r.h) as f32,
            }, &self.brushes.cyan_ring);
        }
        for (index,row) in view.rows.iter().enumerate() {
            let core = view.stats.iter().any(|(i,_,core)| *i == index && *core);
            let brush = if core { &self.brushes.gold_ring } else { &self.brushes.cyan_ring };
            let left = row.x as f32;
            let top = row.y as f32;
            let bottom = top + row.h as f32;
            if matches!(self.affix_style, AffixStyle::Wash) {
                let opacity = brush.GetOpacity();
                brush.SetOpacity(0.20);
                self.d2d_rt.FillRectangle(
                    &D2D_RECT_F { left, top, right: left + row.w as f32, bottom }, brush,
                );
                brush.SetOpacity(opacity);
            }
            self.d2d_rt.FillRectangle(
                &D2D_RECT_F { left, top: top + 2.0, right: left + 3.0 * scale, bottom: bottom - 2.0 },
                brush,
            );
            if core {
                self.d2d_rt.FillRectangle(
                    &D2D_RECT_F { left: left - 5.0 * scale, top: top + 2.0, right: left - 2.0 * scale, bottom: bottom - 2.0 },
                    brush,
                );
            }
        }
    }

    unsafe fn draw_affix_details(
        &self, view: &AffixView, equipped: Option<&AffixView>, feedback: Feedback,
        build: &BuildData, variant: &crate::build_data::BuildVariant,
    ) -> Option<crate::matcher::RectI> {
        let scale = (self.height as f32 / 1152.0).clamp(0.65, 2.5);
        let mut lines = vec!["焦点对照   双线核心 · 单线推荐".to_owned()];
        if let Some((actual, target)) = view.item_power() {
            lines.push(format!("物品强度 {actual}   目标 {target}"));
        }
        if let Some(check) = &view.weapon_type {
            if check.matched() {
                lines.push(format!("类型命中  {}", check.expected));
            } else {
                lines.push(format!("需要类型  {}", check.expected));
                lines.push(format!("当前类型  {}", check.actual));
            }
        }
        if view.total > 0 {
            let matched = view.total - view.missing.len() - view.unresolved;
            let count = format!("目标词条 {matched}/{}", view.total);
            lines.push(if view.weapon_type.is_some() {
                count
            } else {
                format!("{}   {count}", view.slot)
            });
            if view.missing_is_known() {
                lines.extend(view.missing.iter().map(|name| format!("未读到  {name}")));
                if view.missing.is_empty() && view.unresolved == 0 {
                    lines.push("目标词条名已齐 · 数值待核对".into());
                }
            } else {
                lines.push("其余词条待确认".into());
            }
            if view.unresolved > 0 {
                lines.push(format!("{} 条目标词条名称待确认", view.unresolved));
            }
        } else if view.weapon_type.is_none() {
            lines.push("未提供可对照的目标词条".into());
        }
        if let Some(other) = equipped {
            view.append_comparison(other, &mut lines);
        }
        lines.extend(view.effect_details.iter().cloned());
        lines.extend(view.trait_lines(build, variant));
        let line_height = (25.0 * scale).max(22.0);
        let padding = (12.0 * scale).max(9.0);
        let width = (256.0 * scale).max(250.0).round() as i32;
        let height = (2.0 * padding + lines.len() as f32 * line_height).ceil() as i32;
        let rect = feedback.details((self.width, self.height), (width, height))?;
        let left = rect.x as f32;
        let top = rect.y as f32;
        let right = left + width as f32;
        let background = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left, top, right, bottom: top + 2.0 * padding + lines.len() as f32 * line_height },
            radiusX: 5.0,
            radiusY: 5.0,
        };
        self.d2d_rt.FillRoundedRectangle(&background, &self.brushes.hud_bg);
        self.d2d_rt.DrawRoundedRectangle(&background, &self.brushes.hud_border, 1.0, None);
        for (index, line) in lines.iter().enumerate() {
            let row_top = top + padding + line_height * index as f32;
            let bounds = D2D_RECT_F { left: left + padding, top: row_top, right: right - padding, bottom: row_top + line_height };
            let text: Vec<u16> = single_line(line, width - (padding * 2.0) as i32).encode_utf16().collect();
            self.d2d_rt.DrawText(
                &text, &self.hud_font, &bounds,
                if index == 0 { &self.brushes.hud_locked } else { &self.brushes.hud_idle },
                D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Some(rect)
    }

    unsafe fn draw_warplan_mark(&self, mark: &crate::warplan::WarplanMark) {
        let Some(font) = &self.cached_skill_font else { return };
        let (x, y) = (mark.x as f32, mark.y as f32);
        let radius = mark.radius as f32;
        let px = self.cached_font_px as f32;
        let brush = if mark.met() { &self.brushes.green_ring } else { &self.brushes.gold_ring };
        let ring = D2D1_ELLIPSE { point: D2D_POINT_2F { x, y }, radiusX: radius, radiusY: radius };
        self.d2d_rt.DrawEllipse(&ring, brush, (radius / 12.0).max(1.5), None);
        let text = mark.badge();
        let width = (text.chars().count() as f32 * 0.78 + 0.85) * px;
        let top = y - radius - px * 1.25;
        let badge = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: x - width * 0.5, top, right: x + width * 0.5, bottom: top + px * 1.25 },
            radiusX: 4.0, radiusY: 4.0,
        };
        self.d2d_rt.FillRoundedRectangle(&badge, &self.brushes.badge_bg);
        let wide: Vec<_> = text.encode_utf16().collect();
        self.d2d_rt.DrawText(&wide, font, &badge.rect, brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    }

    unsafe fn draw_paragon_mark(&self, mark: &Mark, (x, y): (f32, f32)) {
        let center = D2D_POINT_2F { x, y };
        let stroke = (mark.pitch * 0.044).clamp(1.4, 3.2);
        let radius = mark.pitch * 0.395;
        match mark.kind {
            MarkKind::Node | MarkKind::Glyph => {
                let brush = if mark.kind == MarkKind::Glyph { &self.brushes.violet_ring } else { &self.brushes.gold_ring };
                self.d2d_rt.DrawEllipse(&D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius }, brush, stroke, None);
            }
            MarkKind::Gate => {
                let reach = mark.pitch * 0.475;
                let corners = [
                    D2D_POINT_2F { x, y: y - reach },
                    D2D_POINT_2F { x: x + reach, y },
                    D2D_POINT_2F { x, y: y + reach },
                    D2D_POINT_2F { x: x - reach, y },
                ];
                for i in 0..4 {
                    self.d2d_rt.DrawLine(corners[i], corners[(i + 1) % 4], &self.brushes.cyan_ring, stroke, None);
                }
            }
        }
    }

    unsafe fn draw_paragon_label(&self, mark: &Mark, (x, y): (f32, f32)) {
        if let (Some(label), Some(font)) = (&mark.label, &self.cached_skill_font) {
            let width = label.chars().map(|c| if c.is_ascii() { 9.6 } else { 16.0 }).sum::<f32>() + 14.0;
            let width = width.max(56.0);
            let top = y + mark.pitch * 0.395 + 2.0;
            let pill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x - width * 0.5, top, right: x + width * 0.5, bottom: top + 21.0 },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            self.d2d_rt.FillRoundedRectangle(&pill, &self.brushes.badge_bg);
            self.d2d_rt.DrawRoundedRectangle(&pill, &self.brushes.violet_ring, 1.0, None);
            let wide: Vec<u16> = label.encode_utf16().collect();
            self.d2d_rt.DrawText(&wide, font, &pill.rect, &self.brushes.violet_ring,
                                 D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    unsafe fn draw_rim(&self, node: &SkillNode, m: &MatchResult, font_px: f32, rim: IconRim) {
        let stroke = rim.stroke_width();
        match rim.shape {
            RimShape::Square => {
                self.d2d_rt.DrawRectangle(
                    &D2D_RECT_F {
                        left: rim.x - rim.rx, top: rim.y - rim.ry,
                        right: rim.x + rim.rx, bottom: rim.y + rim.ry,
                    },
                    &self.brushes.gold_ring, stroke, None,
                );
            }
            RimShape::Diamond => {
                // A square rotated about the detected center keeps its 90° corner joins.
                let x = rim.rx * 0.5;
                let y = rim.ry * 0.5;
                self.d2d_rt.SetTransform(&Matrix3x2 {
                    M11: x, M12: y, M21: -x, M22: y, M31: rim.x, M32: rim.y,
                });
                self.d2d_rt.DrawRectangle(
                    &D2D_RECT_F { left: -1.0, top: -1.0, right: 1.0, bottom: 1.0 },
                    &self.brushes.cyan_ring, stroke / x.hypot(y), None,
                );
                self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1.0, M22: 1.0, ..Default::default() });
            }
            RimShape::Circle => {
                self.d2d_rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: rim.x, y: rim.y },
                        radiusX: rim.rx, radiusY: rim.ry,
                    },
                    &self.brushes.green_ring, stroke, None,
                );
            }
        }
        if rim.shape != RimShape::Square {
            return;
        }
        let label = format!("{} {}/{}", node.name, node.points, node.max_ranks);
        let bw = (label.chars().count() as f32 * font_px * 0.69 + 14.0).max(55.0);
        let bh = font_px + 5.0;
        let bx = rim.x - bw * 0.5;
        let by = rim.y - rim.ry - bh - (4.0 * m.scale).max(3.0);
        let pill = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: bx, top: by, right: bx + bw, bottom: by + bh },
            radiusX: 3.0,
            radiusY: 3.0,
        };
        self.d2d_rt.FillRoundedRectangle(&pill, &self.brushes.badge_bg);
        self.d2d_rt.DrawRoundedRectangle(&pill, &self.brushes.gold_ring, 1.0, None);
        if let Some(ref f) = self.cached_skill_font {
            let wide: Vec<u16> = label.encode_utf16().collect();
            self.d2d_rt.DrawText(
                &wide, f, &pill.rect, &self.brushes.text_gold,
                D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

}

/// Skip the bezel search for nodes the canvas clip or the window bounds already hide.
fn node_in_view(rim: IconRim, clip: Option<crate::matcher::RectI>, target: WindowTarget) -> bool {
    let reach = rim.rx.max(rim.ry) * 1.35;
    if rim.x < -reach
        || rim.y < -reach
        || rim.x > target.width as f32 + reach
        || rim.y > target.height as f32 + reach
    {
        return false;
    }
    match clip {
        Some(c) => {
            rim.x + reach >= c.x as f32
                && rim.y + reach >= c.y as f32
                && rim.x - reach <= (c.x + c.w) as f32
                && rim.y - reach <= (c.y + c.h) as f32
        }
        None => true,
    }
}

impl Drop for Direct2DOverlay {
    fn drop(&mut self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = UnregisterHotKey(self.hwnd, HK_TOGGLE);
            let _ = UnregisterHotKey(self.hwnd, HK_AFFIX_DETAILS);
            let _ = UnregisterHotKey(self.hwnd, HK_QUIT);
            for i in 0..5 {
                let _ = UnregisterHotKey(self.hwnd, HK_VAR_BASE + i as i32);
            }
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self.bitmap);
        }
    }
}
