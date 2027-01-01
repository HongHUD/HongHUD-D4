mod boss_badge;
mod native_item;
mod artwork;
mod target_card;
mod guidance;
mod hud;
mod skill_tree;
mod submission;
#[cfg(test)]
mod window_replay;
use crate::desktop_session::BossBadge;
use crate::affix::{AffixStyle, AffixView};
use crate::feedback::{single_line, Feedback};
use crate::build_data::BuildData;
use crate::capture::WindowTarget;
use crate::icon_rim::{IconRim, RimFrame, RimShape};
use crate::matcher::MatchResult;
#[cfg(test)]
use crate::matcher::ViewKind;
use crate::paragon::{Mark, MarkKind};
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED,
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
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT, VK_F10, VK_F8, VK_F9,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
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
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT,
};
use windows::Win32::UI::WindowsAndMessaging::WM_INPUT;

mod skill_captions;
#[cfg(test)]
mod replay_surface;
#[cfg(test)]
pub(crate) mod activities_replay;
#[cfg(test)]
mod class_options_replay;
#[cfg(test)]
mod crafting_replay;
#[cfg(test)]
pub(crate) mod real_tree;
#[cfg(test)]
pub(crate) mod real_paragon;

#[cfg(test)]
mod feedback_replay;

#[cfg(test)]
mod hellwyrm_replay;

#[cfg(test)]
mod warplan_replay;

#[cfg(test)]
mod expertise_replay;
#[cfg(test)]
mod mercenary_replay;
#[cfg(test)]
mod talisman_replay;
#[cfg(test)]
mod assignment_replay;

const HK_TOGGLE: i32 = 1;
const HK_QUIT: i32 = 2;
const HK_AFFIX_DETAILS: i32 = 3;
const HK_SNAPSHOT: i32 = 4;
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
}

/// Per-node result of the bezel search, kept for the `--rim-dump` pixel audit.
#[derive(Clone, Debug)]
pub struct RimRecord {
    #[cfg(test)]
    measured: Option<IconRim>,
    #[cfg(test)]
    spent: Option<crate::skill_progress::Points>,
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
    boss: ID2D1SolidColorBrush,
    white_ring: ID2D1SolidColorBrush,
    blue_ring: ID2D1SolidColorBrush,
    gold_ring: ID2D1SolidColorBrush,
    badge_bg: ID2D1SolidColorBrush,
    text_gold: ID2D1SolidColorBrush,
    cyan_ring: ID2D1SolidColorBrush,
    enchant_glow: ID2D1SolidColorBrush,
    green_ring: ID2D1SolidColorBrush,
    hud_bg: ID2D1SolidColorBrush,
    hud_border: ID2D1SolidColorBrush,
    hud_locked: ID2D1SolidColorBrush,
    hud_idle: ID2D1SolidColorBrush,
}

// A bound DC keeps its DIB until a new bitmap is selected. Keep the full
// transparent backing store for UpdateLayeredWindow, but avoid another
// full-surface render/readback for short equipment cards. The first short
// frame after full-height content still clears the entire old image.
#[derive(Default)]
struct EquipmentDc {
    bound: i32,
    lower_clear: bool,
}

impl EquipmentDc {
    fn binding(&mut self, height: i32, upper_only: Option<bool>) -> Option<i32> {
        let Some(upper_only) = upper_only else {
            *self = Self::default();
            return Some(height);
        };
        let rows = if upper_only && self.lower_clear { height * 3 / 5 } else { height };
        let changed = self.bound != rows;
        self.bound = rows;
        self.lower_clear = upper_only;
        changed.then_some(rows)
    }
}

#[test]
fn a_short_equipment_frame_clears_lower_marks_before_reusing_the_top() {
    let mut dc = EquipmentDc::default();
    let small = Some(true);
    let tall = Some(false);
    assert_eq!(dc.binding(1440, small), Some(1440));
    assert_eq!(dc.binding(1440, small), Some(864));
    assert_eq!(dc.binding(1440, small), None);
    assert_eq!(dc.binding(1440, tall), Some(1440));
    assert_eq!(dc.binding(1440, small), None);
    assert_eq!(dc.binding(1440, small), Some(864));
    assert_eq!(dc.binding(1440, None), Some(1440));
    assert_eq!(dc.binding(576, small), Some(576));
}

fn card_markers(
    view: &AffixView, build: &BuildData, variant: &crate::build_data::BuildVariant, scale: f32,
) -> impl Iterator<Item = crate::matcher::RectI> {
    // Socket lines help delimit the affixes, but only the guide card shows
    // its contents. Rune markers belong to the inventory grid.
    [view.power_marker(scale), view.implicit_marker(build, variant, scale)]
        .into_iter().flatten()
}

pub struct Direct2DOverlay {
    hwnd: HWND,
    width: i32,
    height: i32,
    mem_dc: HDC,
    bitmap: HBITMAP,
    _d2d_factory: ID2D1Factory,
    dc_target: ID2D1DCRenderTarget,
    equipment_dc: EquipmentDc,
    d2d_rt: ID2D1RenderTarget,
    dwrite_factory: IDWriteFactory,
    hud_font: IDWriteTextFormat,
    status_bar: hud::StatusBar,
    clock_font: IDWriteTextFormat,
    brushes: CachedBrushes,
    other_target: Option<(ID2D1RenderTarget, CachedBrushes)>,
    board_surface: Option<crate::paragon_surface::BoardSurface>,
    compact_after: Option<std::time::Instant>,
    board_unavailable: bool,
    retry_at: Option<std::time::Instant>,
    failures: u8,
    retry_card: bool,
    dc_size: (i32, i32),
    board_target_active: bool,
    card_plane: bool,
    cached_font_px: i32,
    cached_skill_font: Option<IDWriteTextFormat>,
    variant_names: Vec<String>,
    window_shown: bool,
    pub(crate) visibility: crate::runtime::Visibility,
    pub variant_idx: usize,
    pub num_variants: usize,
    pub(crate) hellwyrm: crate::hellwyrm::Layer,
    pub(crate) boss_bounds: Option<crate::matcher::RectI>,
    pub(crate) map_arrow: Option<[(i32,i32);3]>,
    pub affix_style: AffixStyle,
    pub affix_details: bool,
    target_card: target_card::Cache,
    always_show_details: bool,
    snapshot_key: u8,
    snapshot_retry: Option<(u8, std::time::Instant)>,
    pub snapshot_requested: Option<u8>,
    pub report_notice: Option<&'static str>,
    pub boss_notice: Option<BossBadge>,
    pub detail_panel: Option<crate::matcher::RectI>,
    listening_for_zoom: bool,
    pub(crate) map_wheel: bool,
    pub rim_records: Vec<RimRecord>,
    // Lazily-created Direct2D bitmaps for tuning-prism badge icons.
    art_bitmaps: std::cell::RefCell<std::collections::HashMap<String, (ID2D1Bitmap, f32)>>,
    prism_bitmaps: std::cell::RefCell<std::collections::HashMap<u32, (ID2D1Bitmap, f32)>>,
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

unsafe fn hud_text_format(factory: &IDWriteFactory) -> windows::core::Result<IDWriteTextFormat> {
    let font = factory.CreateTextFormat(
        w!("Microsoft YaHei"), None, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL, 13.0, w!("zh-CN"),
    )?;
    let _ = font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
    let _ = font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    Ok(font)
}

struct DetailBlock {
    layout: IDWriteTextLayout,
    width: i32,
    height: i32,
    count: usize,
}

struct DetailPanel {
    rect: crate::matcher::RectI,
    padding: i32,
    blocks: Vec<DetailBlock>,
}

fn detail_heading(paired: bool, has_stats: bool) -> &'static str {
    match (paired, has_stats) {
        (true, true) => "焦点对照 · 双线核心 单线推荐",
        (false, true) => "装备对照 · 双线核心 单线推荐",
        (true, false) => "焦点对照",
        (false, false) => "装备对照",
    }
}

// Measured layouts are also the exact objects drawn. Never cut a line
// between the name and its value, a cost, or an activation qualifier.
unsafe fn detail_layout(
    factory: &IDWriteFactory, font: &IDWriteTextFormat, feedback: Feedback,
    screen: (i32, i32), heading: &str, groups: &[Vec<String>], source: Option<&str>,
) -> Result<DetailPanel, usize> {
    let total: usize = groups.iter().map(Vec::len).sum();
    let (w, h) = feedback.detail_space(screen).ok_or(total)?;
    let padding = (screen.1 / 128).clamp(8, 12);
    let width = (w - 2 * padding) as f32;
    let measure = |text: &str, count| -> Option<DetailBlock> {
        let wide: Vec<_> = text.encode_utf16().collect();
        let layout = factory.CreateTextLayout(&wide, font, width, h as f32).ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;
        if metrics.width > width || metrics.height <= 0.0 || metrics.height > h as f32 {
            return None;
        }
        let height = metrics.height.ceil() as i32 + 3;
        layout.SetMaxHeight(height as f32).ok()?;
        Some(DetailBlock { layout, width: metrics.width.ceil() as i32, height, count })
    };
    let header = measure(heading, 0).ok_or(total)?;
    let origin = source.and_then(|text| measure(text, 1));
    let mut height = header.height + 2 * padding + origin.as_ref().map_or(0, |b| b.height);
    let mut blocks = vec![header];
    let mut hidden = total;
    for group in groups {
        // All remaining rows still count, even after the last available line.
        if h - height < 13 { break; }
        if group.is_empty() || group.len() > (h / 13) as usize || group.iter().any(|s| s.len() > 1024) {
            continue;
        }
        let mut text = String::new();
        for line in group {
            if !text.is_empty() { text.push('\n'); }
            text.extend(line.chars().map(|c| if c.is_control() { ' ' } else { c }));
        }
        let Some(block) = measure(&text, group.len()) else { continue };
        if height + block.height <= h {
            height += block.height;
            hidden -= block.count;
            blocks.push(block);
        }
    }
    while hidden != 0 {
        if hidden == total { return Err(total); }
        let footer = measure(&format!("另有 {hidden} 条未展示"), hidden).ok_or(total)?;
        if height + footer.height <= h {
            height += footer.height;
            blocks.push(footer);
            break;
        }
        let last = blocks.pop().ok_or(total)?;
        hidden += last.count;
        height -= last.height;
    }
    if let Some(origin) = origin { blocks.push(origin); }
    let width = blocks.iter().map(|b| b.width).max().unwrap_or(0) + 2 * padding;
    let rect = feedback.details(screen, (width, height)).ok_or(total)?;
    Ok(DetailPanel { rect, padding, blocks })
}


#[test]
fn only_equipment_has_a_comparison_heading() {
    assert_eq!(detail_heading(false, false), "装备对照");
    assert_eq!(detail_heading(true, false), "焦点对照");
    assert!(detail_heading(true, true).contains("双线核心"));
}

#[test]
#[ignore = "requires packaged ORT and D4_IMPORT_EXPORT 25BM/2"]
fn eternal_flail_f8_both_effects_and_changes() {
    use crate::affix::AffixScanner;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::Win32::Graphics::DirectWrite::DWRITE_LINE_METRICS;

    let root = PathBuf::from(std::env::var_os("D4_IMPORT_EXPORT").unwrap());
    let selection: crate::desktop_session::Selection =
        serde_json::from_slice(&std::fs::read(root.join("25BM-2.json")).unwrap()).unwrap();
    let build = selection.build.with_item_power();
    let variant = &build.variants[selection.variant];
    let mut scanner = AffixScanner::new(Path::new("../../data"), false);
    scanner.set_build(&build, build.core_affixes.clone());
    scanner.select_sockets(&build, selection.variant);
    let mut image = image::open("../../test/fixtures/equipment/eternal-flail.png").unwrap().into_rgba8();
    for p in image.pixels_mut() { p.0.swap(0, 2); }
    let start = Instant::now();
    while !scanner.views().iter().all(Option::is_some) {
        scanner.update(image.as_raw(), (2560, 1440), &variant.gear_affixes, true, 1783, true, None);
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", scanner.issue());
        std::thread::sleep(Duration::from_millis(15));
    }
    for mythic in [false, true, false] {
        let [Some(focus), Some(worn)] = scanner.views() else { panic!("pair lost") };
        let groups = Direct2DOverlay::equipment_details(focus, Some(worn), &build, variant);
        let mut changes = vec!["词条变化 · 焦点相比已装", "减少 65  点力量", "减少 13 个百分点  暴击伤害增倍"];
        if mythic {
            let actual = "拉玛兰迪的杰作 0.65%  卡面 [0.46-0.65]%  目录 0.35–0.50%";
            assert_eq!(focus.effect_details, ["目标 拉玛兰迪的杰作 0.35–0.50%"]);
            assert_eq!(groups[1], [format!("已装 · {actual}")]);
            assert_eq!(worn.effect_group(Some(focus), &variant.gear_affixes), [format!("焦点 · {actual}")]);
            assert_eq!(worn.effect_group(None, &variant.gear_affixes), [actual]);
            changes.push("减少 35  资源上限");
        } else {
            assert_eq!(groups[1], ["目标 优势大师的威能 40–60%", "狂战士炼狱 · 计数≥2 · 激活未知", "附加目标 精英伤害"]);
        }
        changes.push("减少 63 个百分点  暴击伤害");
        assert_eq!(groups[2], changes);
        assert!(!worn.sockets.group("已装").is_empty());
        assert!(groups.iter().flatten().all(|line| !line.contains("宝石") && !line.contains("符文")));
        for v in [focus, worn] {
            assert!(card_markers(v, &build, variant, 1.25)
                .all(|r| v.sockets.marks.iter().all(|(socket, _)| *socket != r)));
        }
        let feedback = Feedback { bounds: scanner.card_bounds(), ..Default::default() };
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let font = hud_text_format(&factory).unwrap();
            let heading = detail_heading(true, true);
            let panel = detail_layout(&factory, &font, feedback, (2560, 1440), heading, &groups, None).unwrap();
            assert!(!feedback.overlaps(panel.rect));
            let visible = groups.iter().filter(|g| !g.is_empty());
            assert_eq!(panel.blocks.len(), visible.clone().count() + 1);
            for (block, group) in panel.blocks[1..].iter().zip(visible) {
                let mut rows = [DWRITE_LINE_METRICS::default(); 32];
                let mut n = 0;
                block.layout.GetLineMetrics(Some(&mut rows), &mut n).unwrap();
                let rows = &rows[..n as usize];
                assert!(rows.iter().all(|r| !r.isTrimmed.as_bool()));
                assert_eq!(rows.iter().map(|r| r.length as usize).sum::<usize>(),
                    group.join("\n").encode_utf16().count());
                assert!(block.width + 2 * panel.padding <= panel.rect.w);
            }
        }
        assert!(scanner.cycle_comparison());
    }
    assert_eq!(scanner.scans_started(), 2);
}

#[test]
fn compact_f8_keeps_real_values_and_groups_outside_both_cards() {
    use crate::matcher::RectI;
    use windows::Win32::Graphics::DirectWrite::DWRITE_LINE_METRICS;
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        let font = hud_text_format(&factory).unwrap();
        let heading = detail_heading(true, true);
        let groups = vec![
            vec!["物品强度 850   目标 900".into(), "头盔   目标词条 2/5".into()],
            vec!["主宰的威能 100%  目录 100–150%".into(), "目录代价 闪避的冷却时间增加 100%".into(),
                "赛斯切隆怒火 · 计数≥2 · 激活未知".into(), "实读 +18%[x] 伤害".into()],
            vec!["词条变化 · 焦点相比已装".into(), "增加 1197  生命上限".into(), "减少 277  全元素抗性".into()],
            vec!["攻略回火 · 生命上限 1500".into(), "制作候选 · 老练持久".into()],
            vec!["路西昂之冠 6.0%  目录 5.0–7.5%".into()],
        ];
        let rail = |x, w, h| Some(RectI { x, y: 0, w, h });
        for (screen, bounds) in [
            ((1024, 576), [rail(432, 212, 516), rail(217, 212, 516)]),
            ((1024, 576), [rail(512, 288, 516), rail(217, 288, 516)]),
            ((2560, 1440), [rail(1207, 551, 1057), rail(675, 536, 862)]),
        ] {
            let feedback = Feedback { bounds, ..Default::default() };
            let panel = detail_layout(&factory, &font, feedback, screen, heading, &groups, None).unwrap();
            let rect = panel.rect;
            assert!(!feedback.overlaps(rect));
            // A game tooltip at the client top has no reserved HUD margin.
            assert_eq!(rect.y, 0);
            assert!(rect.y + rect.h <= screen.1);
            assert_eq!(panel.blocks.len(), groups.len() + 1);
            for (block, group) in panel.blocks[1..].iter().zip(&groups) {
                let mut rows = [DWRITE_LINE_METRICS::default(); 32];
                let mut count = 0;
                block.layout.GetLineMetrics(Some(&mut rows), &mut count).unwrap();
                let rows = &rows[..count as usize];
                assert!(rows.iter().all(|r| !r.isTrimmed.as_bool()));
                assert_eq!(rows.iter().map(|r| r.length as usize).sum::<usize>(),
                    group.join("\n").encode_utf16().count());
                assert!(block.width + 2 * panel.padding <= rect.w);
                assert!(rows.iter().map(|r| r.height).sum::<f32>() <= block.height as f32);
            }
            if screen.1 == 1440 {
                let mut inserts = groups.clone();
                inserts.push(vec!["焦点 · 攻略宝石 · 赫拉迪姆红宝石 +120点力量 ×2".into(),
                    "宝石效果相符 · +120点力量".into(), "宝石效果不同 · +90点力量".into()]);
                inserts.push(vec!["已装 · 符文 策尔 + 加尔 · 供品 300/25".into(),
                    "条件 施放5个技能后会陷入3秒的疲惫状态（1次）".into(),
                    "实读 暴击几率提高24%，持续5秒，最多可提高10%".into(),
                    "目录基础 2% · 冷却1秒".into(), "溢出 获得多层效果".into()]);
                let both = detail_layout(&factory, &font, feedback, screen, heading, &inserts, None).unwrap();
                assert!(!feedback.overlaps(both.rect));
                assert_eq!(both.blocks.len(), inserts.len() + 1);
                for (block, group) in both.blocks[1..].iter().zip(&inserts) {
                    assert_eq!(block.count, group.len());
                }
            }
            let armor = vec![
                vec!["裤子   目标词条 4/5".into(), "基础护甲 2505".into()],
                vec!["本件回火 · 护甲值 +2524".into(), "攻略回火 · 护甲值 2000".into()],
                vec!["普通词条 · 护甲值未读到".into()],
                vec!["回火词条 · 冷却时间缩减待确认".into()],
                vec!["攻略固有 · 不可摧毁待核".into()],
            ];
            let fit = detail_layout(&factory, &font, feedback, screen, heading, &armor, None).unwrap();
            assert!(!feedback.overlaps(fit.rect));
            assert_eq!(fit.blocks.len(), armor.len() + 1);
            for (block, group) in fit.blocks[1..].iter().zip(&armor) {
                let mut rows = [DWRITE_LINE_METRICS::default(); 4];
                let mut count = 0;
                block.layout.GetLineMetrics(Some(&mut rows), &mut count).unwrap();
                assert_eq!(count as usize, group.len());
                assert!(rows[..count as usize].iter().all(|row| !row.isTrimmed.as_bool()));
            }
            let mut overflow = groups.clone();
            overflow.push(vec!["过长".repeat(200), "制作候选 · 老练持久".into()]);
            let brief = detail_layout(&factory, &font, feedback, screen, heading, &overflow, None).unwrap();
            assert_eq!(brief.blocks.len(), groups.len() + 2);
            assert_eq!(brief.blocks.last().unwrap().count, 2);
            assert_eq!(brief.blocks.iter().map(|b| b.count).sum::<usize>(), 14);
            assert!(!feedback.overlaps(brief.rect));
            overflow.extend((0..80).map(|i| vec![format!("未读到  目标词条 {i}")]));
            let brief = detail_layout(&factory, &font, feedback, screen, heading, &overflow, None).unwrap();
            let (footer, shown) = brief.blocks.split_last().unwrap();
            assert_eq!(footer.count, 94 - shown.iter().map(|b| b.count).sum::<usize>());
            assert!(brief.rect.y + brief.rect.h <= screen.1);
        }
        let blocked = Feedback {
            bounds: [rail(5, 510, 576), rail(520, 500, 576)], ..Default::default()
        };
        assert_eq!(detail_layout(&factory, &font, blocked, (1024, 576), heading, &groups, None).err(), Some(12));
    }
}

impl Direct2DOverlay {
    unsafe fn brushes_for(rt: &ID2D1RenderTarget) -> windows::core::Result<CachedBrushes> {

        // Pre-cache all brushes ONCE (0 COM allocations per frame!)
        let brushes = CachedBrushes {
            boss: rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?,
            white_ring: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1., g: 1., b: 1., a: 0.97 }, None)?,
            blue_ring: rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.2, g: 0.57, b: 1., a: 1. }, None)?,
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
            enchant_glow: rt.CreateSolidColorBrush(
                &D2D1_COLOR_F { r: 0.51, g: 0.22, b: 1., a: 0.48 }, None,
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

    fn composition_failed(&mut self, reason: &'static str) {
        crate::telemetry::count(reason);
        self.board_unavailable = true;
        let delay = std::time::Duration::from_millis(500 << self.failures.min(4));
        self.retry_at = Some(std::time::Instant::now() + delay);
        self.failures = self.failures.saturating_add(1);
    }

    pub fn composition_retry_due(&self) -> bool {
        self.visibility.enabled() && (self.retry_at.is_some_and(|t| std::time::Instant::now() >= t)
            || self.compact_after.is_some_and(|t| std::time::Instant::now() >= t)
            || (self.card_plane && self.board_surface.as_ref().is_some_and(|s| s.card_retry_due())))
    }

    fn swap_render_target(&mut self) {
        self.set_window_active(false);
        // Direct2D bitmaps belong to the target that created them. A game
        // restart can replace it without changing the size or item IDs.
        self.prism_bitmaps.get_mut().clear();
        self.art_bitmaps.get_mut().clear();
        self.target_card.target_changed();
        let (rt, brushes) = self.other_target.as_mut().unwrap();
        std::mem::swap(&mut self.d2d_rt, rt);
        std::mem::swap(&mut self.brushes, brushes);
        self.board_target_active = !self.board_target_active;
    }

    fn discard_board_target(&mut self) {
        // Return the DC to its normal slot before releasing the GPU brushes,
        // render target, swap chain and card textures together.
        if self.board_target_active {
            self.swap_render_target();
        }
        self.other_target = None;
        self.board_surface = None;
        self.compact_after = None;
    }

    pub(crate) fn release_surfaces(&mut self) {
        self.set_window_active(false);
        self.discard_board_target();
        self.card_plane = false;
        self.detail_panel = None;
        self.prism_bitmaps.get_mut().clear();
        self.art_bitmaps.get_mut().clear();
        self.target_card.release();
        // A full-size bitmap is allocated only after a layered fallback.
        // Restore the initial minimal backing store while the layer is hidden.
        let _ = self.resize_surface(1, 1);
    }

    fn select_board_target(&mut self, want_board: bool, target: WindowTarget) {
        if self.board_unavailable {
            self.discard_board_target();
        } else if let Some(bounds) = self.board_surface.as_ref().map(|s| s.bounds) {
            if bounds.hwnd != target.hwnd {
                self.discard_board_target();
            } else if !want_board && self.board_target_active {
                self.swap_render_target();
            } else if want_board && !bounds.same_surface(target) {
                if self.board_target_active { self.swap_render_target(); }
                self.other_target = None;
                let resized = self.board_surface.as_mut().unwrap().resize(&self._d2d_factory, target)
                    .and_then(|rt| Ok((unsafe { Self::brushes_for(&rt)? }, rt)));
                match resized {
                    Ok((brushes, rt)) => self.other_target = Some((rt, brushes)),
                    Err(_) => {
                        crate::telemetry::count("composition_resize_failed");
                        self.discard_board_target();
                    }
                }
            } else if want_board && bounds != target {
                self.set_window_active(false);
                if self.board_surface.as_mut().unwrap().move_to(target).is_err() {
                    self.discard_board_target();
                }
            }
        }
        if !want_board { return; }
        if self.retry_at.is_some_and(|t| std::time::Instant::now() >= t) {
            self.board_unavailable = false;
            self.retry_at = None;
        }
        if self.board_target_active || self.board_unavailable { return; }
        if self.board_surface.is_none() {
            let created = unsafe {
                crate::paragon_surface::BoardSurface::new(&self._d2d_factory, target)
                    .and_then(|(surface, rt)| Ok((surface, Self::brushes_for(&rt)?, rt)))
            };
            let Ok((surface, brushes, rt)) = created else { self.composition_failed("composition_init_failed"); return };
            self.board_surface = Some(surface);
            self.other_target = Some((rt, brushes));
        }
        self.swap_render_target();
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
            bmi.bmiHeader.biWidth = 1;
            bmi.bmiHeader.biHeight = -1;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(mem_dc, bitmap);
            ReleaseDC(HWND::default(), screen_dc);

            // The DC is the layered-window fallback. Creating a hardware DC
            // here starts an extra graphics device even with no game open.
            // Live composition still owns its D3D11 swap chain and brushes.
            let drawing = crate::telemetry::start();
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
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
            crate::telemetry::elapsed("hud_startup_dc", drawing);

            let _fonts = crate::telemetry::span("hud_startup_fonts");
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let hud_font = hud_text_format(&dwrite_factory)?;
            let status_bar = hud::StatusBar::new(&dwrite_factory)?;
            let clock_font = boss_badge::clock_font(&dwrite_factory)?;

            Ok(Self {
                hwnd,
                width,
                height,
                mem_dc,
                bitmap,
                _d2d_factory: d2d_factory,
                dc_target: d2d_rt,
                equipment_dc: EquipmentDc::default(),
                d2d_rt: rt,
                dwrite_factory,
                hud_font,
                status_bar,
                clock_font,
                brushes,
                other_target: None,
                board_surface: None,
                compact_after: None,
                board_unavailable: false,
                retry_at: None,
                failures: 0,
                retry_card: false,
                dc_size: (1, 1),
                board_target_active: false,
                card_plane: false,
                cached_font_px: 0,
                cached_skill_font: None,
                variant_names,
                window_shown: false,
                visibility: crate::runtime::Visibility::new(true),
                variant_idx: 0,
                num_variants,
                rim_records: Vec::new(),
                art_bitmaps: Default::default(),
                prism_bitmaps: std::cell::RefCell::new(std::collections::HashMap::new()),
                hellwyrm: Default::default(),
                boss_bounds: None,
                map_arrow: None,
                affix_style: AffixStyle::default(),
                affix_details: false,
                target_card: target_card::Cache::default(),
                always_show_details: false,
                snapshot_key: 0,
                snapshot_retry: None,
                snapshot_requested: None,
                report_notice: None,
                boss_notice: None,
                detail_panel: None,
                listening_for_zoom: false,
                map_wheel: false,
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

    fn listen_for_zoom(&mut self, enable: bool) {
        if self.listening_for_zoom == enable { return; }
        let device = RAWINPUTDEVICE {
            usUsagePage: 1, usUsage: 2,
            dwFlags: if enable { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
            hwndTarget: if enable { self.hwnd } else { HWND::default() },
        };
        if unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok() {
            self.listening_for_zoom = enable;
        }
    }

    unsafe fn input_event(&mut self, data: LPARAM) {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        if GetRawInputData(HRAWINPUT(data.0 as _), RID_INPUT, Some((&mut input as *mut RAWINPUT).cast()),
            &mut size, size_of::<RAWINPUTHEADER>() as u32) == u32::MAX
            { return; }
        if self.listening_for_zoom && input.header.dwType == windows::Win32::UI::Input::RIM_TYPEMOUSE.0 {
            // RI_MOUSE_WHEEL only. Do not consume or retain pointer movement.
            self.map_wheel |= input.data.mouse.Anonymous.Anonymous.usButtonFlags & 0x0400 != 0;
        }
    }

    pub(crate) fn report_in_tray(&self, text: &str) {
        let mut notice = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        // Only fixed application notices; never include pixels or player details.
        for (dst, ch) in notice.szInfoTitle.iter_mut().take(63).zip("HongHUD · 画面诊断".encode_utf16()) {
            *dst = ch;
        }
        for (dst, ch) in notice.szInfo.iter_mut().take(255).zip(text.encode_utf16()) {
            *dst = ch;
        }
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &notice) }.as_bool() {
            crate::telemetry::count("diagnostic_tray_unavailable");
        }
    }

    // Register only while the game owns the foreground. Never intercept
    // diagnostic keys in another program or capture the desktop.
    pub fn set_snapshot_key(&mut self, key: u8) -> bool {
        if key == self.snapshot_key {
            self.snapshot_retry = None;
            return true;
        }
        let retry = self.snapshot_retry.filter(|(pending, _)| *pending == key);
        if retry.is_some_and(|(_, deadline)| std::time::Instant::now() < deadline) {
            return true;
        }
        unsafe {
            if self.snapshot_key != 0 { let _ = UnregisterHotKey(self.hwnd, HK_SNAPSHOT); }
            if key == 0 || RegisterHotKey(self.hwnd, HK_SNAPSHOT, MOD_NOREPEAT,
                windows::Win32::UI::Input::KeyboardAndMouse::VK_F1.0 as u32 + u32::from(key) - 1).is_ok()
            {
                self.snapshot_key = key;
                self.snapshot_retry = None;
                return true;
            }
        }
        self.snapshot_key = 0;
        self.snapshot_retry = Some((key, std::time::Instant::now() + std::time::Duration::from_secs(3)));
        // Notify once for a conflict, then retry quietly while still active.
        retry.is_some()
    }

    pub fn set_always_show_details(&mut self, always: bool) -> bool {
        if self.always_show_details == always {
            return false;
        }
        self.always_show_details = always;
        self.affix_details = false;
        unsafe {
            if always {
                let _ = UnregisterHotKey(self.hwnd, HK_AFFIX_DETAILS);
            } else {
                let _ = RegisterHotKey(self.hwnd, HK_AFFIX_DETAILS, MOD_NOREPEAT, VK_F8.0 as u32);
            }
        }
        true
    }

    pub(crate) fn manual_details_open(&self) -> bool {
        self.affix_details && !self.always_show_details
    }

    pub fn sync_affix_details(&mut self, has_card: bool) -> bool {
        let open = has_card && (self.always_show_details || self.affix_details);
        let changed = self.affix_details != open;
        self.affix_details = open;
        changed
    }

    pub fn poll_events(&mut self, has_affix_tooltip: bool, _can_cycle: bool) -> OverlayEvent {
        self.map_wheel = false;
        self.listen_for_zoom(self.visibility.enabled() && self.hellwyrm.world_active());
        unsafe {
            let mut msg = MSG::default();
            let mut changed = false;
            let mut affix_help = false;
            // The DirectComposition HWND is a top-level sibling, not a child
            // of the tray window. Filtering by self.hwnd starves its queue.
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    return OverlayEvent::Quit;
                }
                if msg.hwnd != self.hwnd {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
                if msg.message == WM_INPUT && self.listening_for_zoom {
                    self.input_event(msg.lParam);
                } else if msg.message == WM_HOTKEY {
                    let id = msg.wParam.0 as i32;
                    if id == HK_QUIT {
                        return OverlayEvent::Quit;
                    } else if id == HK_SNAPSHOT && self.snapshot_key != 0 {
                        self.snapshot_requested = Some(self.snapshot_key);
                    } else if id == HK_AFFIX_DETAILS && self.visibility.enabled() && !self.always_show_details {
                        if has_affix_tooltip {
                            self.affix_details = !self.affix_details;
                            changed = true;
                        } else {
                            affix_help = true;
                        }
                    } else if id == HK_TOGGLE {
                        self.visibility.toggle();
                        changed = true;
                    }
                } else if msg.message == WM_TRAYICON && (msg.lParam.0 as u32) == WM_RBUTTONUP {
                    match self.show_tray_menu() {
                        OverlayEvent::Quit => return OverlayEvent::Quit,
                        OverlayEvent::Changed => changed = true,
                        OverlayEvent::None | OverlayEvent::AffixHelp => {}
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if affix_help {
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
            let wide: Vec<u16> = format!("{}\0", name)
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
        let toggle_label: Vec<u16> = if self.visibility.requested() {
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
            self.visibility.toggle();
            OverlayEvent::Changed
        } else if cmd >= MENU_VAR_BASE && cmd < MENU_VAR_BASE + self.num_variants as u32 {
            self.variant_idx = (cmd - MENU_VAR_BASE) as usize;
            OverlayEvent::Changed
        } else {
            OverlayEvent::None
        }
    }

    // Use the exact transform used to sample the panel. OCR, the skill
    // canvas, and the board have their own client-pixel coordinates.
    unsafe fn with_panel(&self, anchor: crate::ui_layout::Anchor, draw: impl FnOnce()) {
        let (scale, left) = anchor.mapping(self.width, self.height);
        self.d2d_rt.SetTransform(&Matrix3x2 { M11: scale, M22: scale, M31: left, ..Default::default() });
        draw();
        self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1., M22: 1., ..Default::default() });
    }

    fn goal_brush(&self, met: bool) -> &ID2D1SolidColorBrush {
        if met { &self.brushes.gold_ring } else { &self.brushes.white_ring }
    }

    fn rank_brush(&self, spent: Option<u32>, target: u32) -> &ID2D1SolidColorBrush {
        match spent {
            Some(0) => &self.brushes.white_ring,
            Some(n) if n < target => &self.brushes.blue_ring,
            Some(_) => &self.brushes.gold_ring,
            None => &self.brushes.hud_idle,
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

    // Lazily decode + upload a tuning-prism badge into a D2D bitmap.
    fn prism_ratio(&self, sno_item: u32) -> Option<f32> {
        if let Some((_, ratio)) = self.prism_bitmaps.borrow().get(&sno_item) {
            return Some(*ratio);
        }
        let (rgba, w, h) = crate::prism_icons::decode(sno_item)?;
        let bmp = self.upload_icon(&rgba, w, h)?;
        let ratio = w as f32 / h as f32;
        self.prism_bitmaps.borrow_mut().insert(sno_item, (bmp, ratio));
        Some(ratio)
    }

    fn upload_icon(&self, rgba: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
        // D2D target is B8G8R8A8_UNORM with premultiplied alpha. Swap R/B and
        // premultiply so translucent edges blend correctly.
        let mut bgra = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            let a = px[3] as u16;
            bgra.extend_from_slice(&[
                ((px[2] as u16 * a / 255) as u8),
                ((px[1] as u16 * a / 255) as u8),
                ((px[0] as u16 * a / 255) as u8),
                px[3],
            ]);
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h };
        let bmp = unsafe {
            self.d2d_rt
                .CreateBitmap(size, Some(bgra.as_ptr() as *const _), w * 4, &props)
                .ok()?
        };
        Some(bmp)
    }

    fn resize_surface(&mut self, width: i32, height: i32) -> windows::core::Result<()> {
        if self.dc_size == (width, height) {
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
            self.equipment_dc = EquipmentDc::default();
            self.dc_size = (width, height);
        }
        Ok(())
    }

    pub fn composited_board(&self) -> bool {
        self.board_target_active && !self.card_plane
    }

    pub(crate) fn card_gpu_active(&self) -> bool {
        self.card_plane && self.board_target_active && !self.board_unavailable && self.window_shown
    }

    pub(crate) fn card_layer_active(&self) -> bool {
        self.card_gpu_active() && self.board_surface.as_ref().is_some_and(|s| s.card_active())
    }

    // Offscreen replays own the destination and have no live foreground.
    #[cfg(test)]
    pub fn render(
        &mut self, build: &BuildData, m: &MatchResult, target: WindowTarget, frame: Option<&[u8]>,
        paragon: Option<&crate::paragon::ParagonView>, warplan: Option<&crate::warplan::WarplanView>,
        expertise: Option<crate::expertise::View>, affixes: [Option<&AffixView>; 2], feedback: Feedback,
    ) -> bool {
        let plans = crate::runtime::Plans::new(build, self.variant_idx);
        let content = crate::runtime::Display {
            skill_drawer: frame.and_then(|pixels| crate::skill_progress::drawer::bounds(
                &RimFrame { pixels, width: target.width, height: target.height }, m.view)),
            pose: *m, skill_cursor: None, paragon, warplan, expertise, affixes, feedback, plans: Some(&plans),
        };
        self.render_if(build, target, frame, &content, || true)
    }

    pub fn render_if(
        &mut self, build: &BuildData, target: WindowTarget, frame: Option<&[u8]>,
        content: &crate::runtime::Display<'_>,
        mut authorize: impl FnMut() -> bool,
    ) -> bool {
        self.width = target.width as i32;
        self.height = target.height as i32;
        // Self-targeted pixel replays and explicit A benchmarks need the DC.
        let live = self.visibility.enabled() && target.hwnd != self.hwnd && crate::card_mode() != crate::CardMode::Layered;
        self.card_plane = live && self.affix_details && content.affixes[0].is_some();
        // The backing surface alone can be shorter. All measurements, layout,
        // capture and pre-present authorization still use the physical client.
        let surface = self.composition_bounds(target, content, live);
        self.select_board_target(live, surface);
        // At most one redraw without the card visual, then one DC submission.
        for pass in 0..3 {
            if self.board_target_active {
                self.board_surface.as_ref().unwrap().begin_frame();
            } else if self.resize_surface(self.width, self.height).is_err() {
                return false;
            }
            self.retry_card = false;
            if self.draw(build, target, frame, content, &mut authorize) {
                return true;
            }
            if self.board_target_active && self.board_unavailable {
                self.select_board_target(false, target);
            } else if !self.retry_card || pass != 0 {
                return false;
            }
        }
        false
    }

    fn draw(
        &mut self, build: &BuildData, target: WindowTarget, frame: Option<&[u8]>,
        content: &crate::runtime::Display<'_>,
        authorize: &mut impl FnMut() -> bool,
    ) -> bool {
        // Rebuild all pass-local output, including a fallback after a failed presentation.
        self.rim_records.clear();
        self.prepare_guidance_font(content);
        unsafe {
            if !self.board_target_active && !self.bind_equipment_dc(build, content) {
                return false;
            }
            self.d2d_rt.BeginDraw();
            self.d2d_rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            // Never leave an active draw on the render target, even on a revoked frame.
            self.detail_panel = None;
            let summary = self.draw_guidance(build, target, frame, content);
            self.draw_hud(build, content, summary);
            if !self.end_draw() || !authorize() {
                return false;
            }
            self.present(target)
        }
    }

    unsafe fn push_clip(&self, c: crate::matcher::RectI) {
        self.d2d_rt.PushAxisAlignedClip(
            &D2D_RECT_F {
                left: c.x as f32, top: c.y as f32,
                right: (c.x + c.w) as f32, bottom: (c.y + c.h) as f32,
            },
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
    }

    unsafe fn draw_bag_runes(&self, feedback: Feedback) {
        let Some(runes) = feedback.runes.filter(|_| self.visibility.enabled()) else { return };
        let stroke = (self.height as f32 / 480.).max(1.5);
        for r in runes.boxes(self.width, self.height).filter(|r| !feedback.overlaps(*r)) {
            let rect = D2D_RECT_F { left: r.x as f32, top: r.y as f32,
                right: (r.x + r.w) as f32, bottom: (r.y + r.h) as f32 };
            self.d2d_rt.DrawRectangle(&rect, &self.brushes.badge_bg, stroke + 2., None);
            self.d2d_rt.DrawRectangle(&rect, &self.brushes.gold_ring, stroke, None);
        }
    }

    // Render only the bag layer against an original frame. Never show it or
    // blend it into the input. Measure actual non-transparent bounds per cell.
    #[cfg(test)]
    pub(crate) fn inspect_rune_paint(
        build: &BuildData, variant: usize, frame: &crate::paragon::Frame<'_>, runes: crate::rune_bag::Matches,
    ) -> Vec<[i32; 4]> {
        use windows::Win32::Graphics::Gdi::{GetObjectW, BITMAP};
        let (width, height) = (frame.width, frame.height);
        let mut layer = Self::layer(width as i32, height as i32,
            build.variants.iter().map(|v| v.name.clone()).collect()).unwrap();
        layer.variant_idx = variant;
        let target = WindowTarget { hwnd: layer.hwnd, left: 0, top: 0, width, height };
        let display = crate::runtime::Display {
            feedback: Feedback { runes: Some(runes), ..Default::default() },
            ..Default::default()
        };
        let mut finished = false;
        assert!(!layer.render_if(build, target, Some(frame.pixels), &display, || {
            finished = true;
            false
        }));
        assert!(finished && !layer.board_target_active && layer.detail_panel.is_none());
        let mut bitmap = BITMAP::default();
        let bytes = std::mem::size_of::<BITMAP>() as i32;
        let pixels = unsafe {
            // The first pass also paints the independent status line. Isolate
            // the exact production draw call before measuring the bag stroke.
            layer.d2d_rt.BeginDraw();
            layer.d2d_rt.Clear(None);
            layer.draw_bag_runes(display.feedback);
            layer.d2d_rt.EndDraw(None, None).unwrap();
            assert_eq!(GetObjectW(layer.bitmap, bytes, Some(std::ptr::addr_of_mut!(bitmap).cast())), bytes);
            assert_eq!(bitmap.bmWidthBytes as usize, width * 4);
            assert_eq!(bitmap.bmHeight.unsigned_abs() as usize, height);
            assert!(!bitmap.bmBits.is_null());
            std::slice::from_raw_parts(bitmap.bmBits.cast::<u8>(), width * height * 4)
        };
        let cells: Vec<_> = runes.cells(height as i32).collect();
        let mut ink = vec![[width as i32, height as i32, 0, 0]; cells.len()];
        for (i, p) in pixels.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0) {
            let (x, y) = ((i % width) as i32, (i / width) as i32);
            let n = cells.iter().position(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
                .unwrap_or_else(|| panic!("unexpected rune ink at {x},{y}, alpha {}", p[3]));
            let [l,t,r,b] = &mut ink[n];
            *l = (*l).min(x); *t = (*t).min(y); *r = (*r).max(x + 1); *b = (*b).max(y + 1);
        }
        for [l,t,r,b] in &mut ink {
            assert!(*r > *l && *b > *t, "missing rune ink");
            *r -= *l; *b -= *t;
        }
        ink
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
        for r in card_markers(view, build, variant, scale) {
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
        // Anchor the full pool to the row edge, even over a long value range.
        for (row, prisms) in &view.prism_rows {
            let row_h = row.h as f32;
            let mut right = (row.x + row.w) as f32;
            for &sno in prisms.iter().rev() {
                let Some(ratio) = self.prism_ratio(sno) else { continue };
                let icons = self.prism_bitmaps.borrow();
                let (bmp, _) = &icons[&sno];
                let icon_w = row_h * ratio;
                let top = row.y as f32;
                let dst = D2D_RECT_F {
                    left: right - icon_w,
                    top,
                    right,
                    bottom: top + row_h,
                };
                unsafe {
                    self.d2d_rt.DrawBitmap(
                        bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
                right -= icon_w + crate::prism_icons::GAP;
            }
        }
    }

    fn equipment_details(
        view: &AffixView, equipped: Option<&AffixView>,
        build: &BuildData, variant: &crate::build_data::BuildVariant,
    ) -> Vec<Vec<String>> {
        let mut lines = Vec::new();
        let mut missing = Vec::new();
        if let Some((actual, target)) = view.item_power() {
            lines.push(format!("物品强度 {actual}   目标 {target}"));
        }
        if let Some(check) = &view.weapon_type {
            let hand = variant.dual_wield_offhand(&build.class_name, view.target_index)
                .map_or("", |off| if off { "副手 · " } else { "主手 · " });
            if check.matched() {
                lines.push(format!("{hand}类型命中  {}", check.expected));
            } else {
                lines.push(format!("{hand}需要类型  {}", check.expected));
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
                missing.extend(view.missing_lines());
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
        let mut comparison = Vec::new();
        if let Some(other) = equipped {
            view.append_comparison(other, &mut comparison);
        }
        // Preserve related rows together. In particular a partial set or
        // crafting group must not leave a value without its condition.
        let effects = view.effect_group(equipped, &variant.gear_affixes);
        let mut groups = vec![lines, effects, comparison, view.trait_lines(build, variant)];
        groups.extend(missing.into_iter().map(|line| vec![line]));
        groups
    }

    unsafe fn draw_affix_details(
        &self, view: &AffixView, equipped: Option<&AffixView>, feedback: Feedback,
        build: &BuildData, variant: &crate::build_data::BuildVariant,
    ) -> Result<crate::matcher::RectI, usize> {
        if let Some(rect) = self.draw_target_card(view, feedback, variant) {
            return Ok(rect);
        }
        // Avoid flashing a differently sized text panel on a cold native load.
        if self.loading_first_card(view) {
            return Err(0);
        }
        let paired = equipped.is_some() || feedback.bounds[1].is_some();
        let has_stats = !view.stats.is_empty() || equipped.is_some_and(|other| !other.stats.is_empty());
        let heading = detail_heading(paired, has_stats);
        let equipment = Self::equipment_details(view, equipped, build, variant);
        let source = view.talisman_slot.is_none()
            .then(|| build.acquisition(variant, view.target_index)).flatten();
        let DetailPanel { rect, padding, blocks } = detail_layout(
            &self.dwrite_factory, &self.hud_font, feedback, (self.width, self.height),
            heading, &equipment, source.as_deref(),
        )?;
        // Direct2D centers the stroke on the path. Keep its outer edge
        // inside the same pixel bounds used for avoidance.
        let stroke = 1.0;
        let inset = stroke / 2.0;
        let background = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.x as f32 + inset, top: rect.y as f32 + inset,
                right: (rect.x + rect.w) as f32 - inset, bottom: (rect.y + rect.h) as f32 - inset,
            },
            radiusX: 5.0,
            radiusY: 5.0,
        };
        self.d2d_rt.FillRoundedRectangle(&background, &self.brushes.hud_bg);
        self.d2d_rt.DrawRoundedRectangle(&background, &self.brushes.hud_border, stroke, None);
        let mut y = rect.y + padding;
        for (index, block) in blocks.iter().enumerate() {
            self.d2d_rt.DrawTextLayout(
                D2D_POINT_2F { x: (rect.x + padding) as f32, y: y as f32 }, &block.layout,
                if index == 0 { &self.brushes.hud_locked } else { &self.brushes.hud_idle },
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            y += block.height;
        }
        Ok(rect)
    }

    unsafe fn draw_label(&self, label: &str, rect: crate::matcher::RectI, brush: &ID2D1SolidColorBrush) {
        if let Some(font) = &self.cached_skill_font {
            let pill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.x as f32, top: rect.y as f32,
                    right: (rect.x + rect.w) as f32, bottom: (rect.y + rect.h) as f32,
                },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            self.d2d_rt.FillRoundedRectangle(&pill, &self.brushes.badge_bg);
            self.d2d_rt.DrawRoundedRectangle(&pill, brush, 1.0, None);
            let wide: Vec<u16> = label.encode_utf16().collect();
            self.d2d_rt.DrawText(&wide, font, &pill.rect, brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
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
            let _ = UnregisterHotKey(self.hwnd, HK_SNAPSHOT);
            let _ = UnregisterHotKey(self.hwnd, HK_TOGGLE);
            let _ = UnregisterHotKey(self.hwnd, HK_AFFIX_DETAILS);
            let _ = UnregisterHotKey(self.hwnd, HK_QUIT);
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteDC(self.mem_dc);
            let _ = DeleteObject(self.bitmap);
        }
    }
}

#[test]
fn compact_comparison_status_fits_above_details() {
    use crate::affix::CardStatus::*;
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
        let font = hud_text_format(&factory).unwrap();
        for label in ["读取", "对照"] {
            let wide: Vec<_> = label.encode_utf16().collect();
            let layout = factory.CreateTextLayout(&wide, &font, 28., 28.).unwrap();
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics).unwrap();
            assert_eq!(metrics.lineCount, 1);
            assert!(metrics.height <= 28. && metrics.width <= 28.);
        }
        for w in [120, 172, 176, 182, 402] {
            for status in [Reading, NoTarget, NoMatch, Unknown, MarkedOnly,
                Matched { hits: 2, total: 4, uncertain: false },
                Matched { hits: 2, total: 4, uncertain: true }]
            {
                let f = Feedback { cards: [status; 2], ..Default::default() };
                let key = if w >= 176 { " F8另12条" } else { "" };
                let text = f.comparison_status(w, [Some((850, 900)); 2], key, (w >= 176).then_some("Alt"));
                assert!(text.contains("焦点") && text.contains("已装"));
                assert_eq!(text.contains("F8另12条"), w >= 176);
                let wide: Vec<_> = text.encode_utf16().collect();
                let layout = factory.CreateTextLayout(&wide, &font, (w - 18) as f32, 44.).unwrap();
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics).unwrap();
                assert_eq!(metrics.lineCount, 2, "{text}");
                assert!(metrics.height <= 44. && metrics.width <= (w - 18) as f32);
            }
        }
    }
}
