mod boss_badge;
mod native_item;
mod artwork;
mod target_card;
#[cfg(test)]
mod window_replay;
use crate::desktop_session::BossBadge;
use crate::affix::{AffixStyle, AffixView};
use crate::feedback::{single_line, Feedback};
use crate::build_data::{class_label, BuildData};
use crate::character_class::CharacterClass;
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
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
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
    clock_font: IDWriteTextFormat,
    brushes: CachedBrushes,
    other_target: Option<(ID2D1RenderTarget, CachedBrushes)>,
    board_surface: Option<crate::paragon_surface::BoardSurface>,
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
    pub snapshot_requested: bool,
    pub report_notice: Option<&'static str>,
    pub mismatch_notice: bool,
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
    screen: (i32, i32), heading: &str, groups: &[Vec<String>],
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
    let mut height = header.height + 2 * padding;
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
            let panel = detail_layout(&factory, &font, feedback, (2560, 1440), heading, &groups).unwrap();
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
            let panel = detail_layout(&factory, &font, feedback, screen, heading, &groups).unwrap();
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
                let both = detail_layout(&factory, &font, feedback, screen, heading, &inserts).unwrap();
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
            let fit = detail_layout(&factory, &font, feedback, screen, heading, &armor).unwrap();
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
            let brief = detail_layout(&factory, &font, feedback, screen, heading, &overflow).unwrap();
            assert_eq!(brief.blocks.len(), groups.len() + 2);
            assert_eq!(brief.blocks.last().unwrap().count, 2);
            assert_eq!(brief.blocks.iter().map(|b| b.count).sum::<usize>(), 14);
            assert!(!feedback.overlaps(brief.rect));
            overflow.extend((0..80).map(|i| vec![format!("未读到  目标词条 {i}")]));
            let brief = detail_layout(&factory, &font, feedback, screen, heading, &overflow).unwrap();
            let (footer, shown) = brief.blocks.split_last().unwrap();
            assert_eq!(footer.count, 94 - shown.iter().map(|b| b.count).sum::<usize>());
            assert!(brief.rect.y + brief.rect.h <= screen.1);
        }
        let blocked = Feedback {
            bounds: [rail(5, 510, 576), rail(520, 500, 576)], ..Default::default()
        };
        assert_eq!(detail_layout(&factory, &font, blocked, (1024, 576), heading, &groups).err(), Some(12));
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

    fn select_board_target(&mut self, want_board: bool, target: WindowTarget) {
        let resized = self.board_surface.as_ref().is_some_and(|s| s.bounds != target);
        if self.board_target_active && (!want_board || resized || self.board_unavailable) {
            self.swap_render_target();
        }
        if resized || self.board_unavailable {
            self.board_surface = None;
            self.other_target = None;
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
            let hud_font = hud_text_format(&dwrite_factory)?;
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
                clock_font,
                brushes,
                other_target: None,
                board_surface: None,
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
                snapshot_requested: false,
                report_notice: None,
                mismatch_notice: false,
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

    // Register only while the game owns the foreground. Never intercept
    // diagnostic keys in another program or capture the desktop.
    pub fn set_snapshot_key(&mut self, key: u8) -> bool {
        if key == self.snapshot_key { return true; }
        self.snapshot_requested = false;
        unsafe {
            if self.snapshot_key != 0 { let _ = UnregisterHotKey(self.hwnd, HK_SNAPSHOT); }
            self.snapshot_key = key;
            key == 0 || RegisterHotKey(self.hwnd, HK_SNAPSHOT, MOD_NOREPEAT,
                windows::Win32::UI::Input::KeyboardAndMouse::VK_F1.0 as u32 + u32::from(key) - 1).is_ok()
        }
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
                        self.snapshot_requested = true;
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
        game_class: Option<CharacterClass>,
    ) -> bool {
        let plans = crate::runtime::Plans::new(build, self.variant_idx);
        let content = crate::runtime::Display {
            skill_drawer: frame.and_then(|pixels| crate::skill_progress::drawer::bounds(
                &RimFrame { pixels, width: target.width, height: target.height }, m.view)),
            pose: *m, skill_cursor: None, paragon, warplan, expertise, affixes, feedback, plans: Some(&plans),
        };
        self.render_if(build, target, frame, &content, game_class, || true)
    }

    pub fn render_if(
        &mut self, build: &BuildData, target: WindowTarget, frame: Option<&[u8]>,
        content: &crate::runtime::Display<'_>,
        game_class: Option<CharacterClass>,
        mut authorize: impl FnMut() -> bool,
    ) -> bool {
        self.width = target.width as i32;
        self.height = target.height as i32;
        // Self-targeted pixel replays and explicit A benchmarks need the DC.
        let live = self.visibility.enabled() && target.hwnd != self.hwnd && crate::card_mode() != crate::CardMode::Layered;
        self.card_plane = live && self.affix_details && content.affixes[0].is_some();
        self.select_board_target(live, target);
        // At most one redraw without the card visual, then one DC submission.
        for pass in 0..3 {
            if self.board_target_active {
                self.board_surface.as_ref().unwrap().begin_frame();
            } else if self.resize_surface(self.width, self.height).is_err() {
                return false;
            }
            self.retry_card = false;
            if self.draw(build, target, frame, content, game_class, &mut authorize) {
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
        game_class: Option<CharacterClass>,
        authorize: &mut impl FnMut() -> bool,
    ) -> bool {
        let crate::runtime::Display { pose, skill_drawer, skill_cursor, paragon, warplan, expertise, affixes, feedback, plans } = *content;
        use crate::ui_layout::Anchor;
        let m = &pose;
        self.rim_records.clear();
        let captions = paragon.filter(|_| self.visibility.enabled())
            .map(|view| view.captions(self.width, self.height)).unwrap_or_default();

        let font_px = (18.0 * m.scale).clamp(12.0, 24.0).round() as i32;
        if warplan.is_some() && self.visibility.enabled() {
            self.ensure_skill_font((self.height / 80).clamp(11, 24));
        } else if (paragon.is_some() || feedback.assignment.is_some() || feedback.talisman.is_some()
            || feedback.mercenary.is_some() || feedback.mechanic.is_some() || feedback.enchant_slots.is_some() || expertise.is_some() || feedback.shards.is_some()) && self.visibility.enabled() {
            self.ensure_skill_font(crate::expertise::mechanics::BADGE_FONT);
        } else if self.visibility.enabled() && m.locked {
            self.ensure_skill_font(font_px);
        }

        unsafe {
            if !self.board_target_active {
                // A tooltip over another panel must not truncate the panel.
                let upper = (feedback.runes.is_none() && feedback.talisman.is_none() && !self.affix_details && !m.locked && feedback.bounds.iter().any(Option::is_some))
                    .then(|| {
                        let bottom = self.height * 3 / 5;
                        let scale = (self.height as f32 / 1152.0).clamp(0.65, 2.5);
                        let variant = &build.variants[self.variant_idx];
                        bottom >= 52 && affixes.into_iter().flatten().all(|view| {
                            view.highlighted_rows().chain(card_markers(view, build, variant, scale))
                                .all(|r| r.y + r.h + 2 <= bottom)
                        })
                    });
                if let Some(bottom) = self.equipment_dc.binding(self.height, upper) {
                    let rect = RECT { left: 0, top: 0, right: self.width, bottom };
                    if self.dc_target.BindDC(self.mem_dc, &rect).is_err() {
                        self.equipment_dc = EquipmentDc::default();
                        return false;
                    }
                }
            }
            self.d2d_rt.BeginDraw();
            self.d2d_rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let variant = &build.variants[self.variant_idx];

            self.draw_bag_runes(feedback);
            let affix_view = affixes[0].or(affixes[1]);
            self.detail_panel = None;
            let mut hidden_details = 0;
            let mut skill_summary = None;
            // The wheel persists beside a chat tooltip. A wheel card only
            // contributes evidence to its own slot and never paints gear rows.
            if let Some(view) = feedback.talisman.filter(|_| self.visibility.enabled()) {
                if let Some(plan) = plans.and_then(|p| p.talisman.as_deref()) {
                    let charm = affixes[0].filter(|v| v.talisman_slot.is_some());
                    self.with_panel(Anchor::Right, || self.draw_wheel(plan, view, charm));
                }
            }
            if let Some(view) = feedback.arsenal.filter(|_| self.visibility.enabled()) {
                self.with_panel(Anchor::Center, || {
                    // Leave the option, the automatic label and the wheel hint unobstructed.
                    let brush = self.goal_brush(view.matched);
                    self.d2d_rt.FillRectangle(&D2D_RECT_F {
                        left: (view.x - 14) as f32, top: (view.y + 15) as f32,
                        right: (view.x + 14) as f32, bottom: (view.y + 18) as f32,
                    }, brush);
                });
            } else if let Some(view) = feedback.assignment.filter(|_| self.visibility.enabled()) {
                // The assignment popup is centered, but its action bar may be
                // docked on the left. Translate to each measured slot first.
                let scale = self.height as f32 / 1440.;
                for (rect, slot) in view.marks(variant) {
                    self.d2d_rt.SetTransform(&Matrix3x2 {
                        M11: scale, M22: scale,
                        M31: rect.x as f32 + rect.w as f32 * 0.5, M32: rect.y as f32,
                        ..Default::default()
                    });
                    self.draw_label(&format!("目标{slot}"), crate::matcher::RectI {
                        x: -26, y: -22, w: 52, h: 20,
                    }, &self.brushes.gold_ring);
                }
                self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1., M22: 1., ..Default::default() });
            } else if let Some(view) = feedback.mercenary.filter(|_| self.visibility.enabled()) {
                self.with_panel(Anchor::Right, || {
                    use crate::mercenary_panel::Mark;
                    if let Some(plan)=plans.and_then(|p|p.mercenary.as_ref()) { self.draw_company(plan,view); }
                    for mark in view.marks().into_iter().flatten() {
                        let color = |matched| self.goal_brush(matched);
                        match mark {
                            Mark::Line { x, y, w, matched } => self.d2d_rt.FillRectangle(&D2D_RECT_F {
                                left: x as f32, top: y as f32, right: (x + w) as f32, bottom: (y + 3) as f32,
                            }, color(matched)),
                            Mark::Ring { x, y, radius, matched } => self.d2d_rt.DrawEllipse(&D2D1_ELLIPSE {
                                point: D2D_POINT_2F { x: x as f32, y: y as f32 },
                                radiusX: radius as f32, radiusY: radius as f32,
                            }, color(matched), 2., None),
                        }
                    }
                });
            } else if let Some(view) = feedback.artisan.filter(|_| self.visibility.enabled()) {
                use crate::artisan::Ink;
                for mark in view.marks.into_iter().flatten() {
                    let r = mark.rect;
                    let ink = match mark.ink {
                        Ink::Pending => &self.brushes.white_ring,
                        Ink::Met | Ink::Core => &self.brushes.gold_ring,
                        Ink::Ordinary => &self.brushes.cyan_ring,
                    };
                    let y = (r.y + r.h + 1) as f32;
                    self.d2d_rt.FillRectangle(&D2D_RECT_F {
                        left: r.x as f32, top: y, right: (r.x + r.w) as f32,
                        bottom: y + (self.height as f32 / 480.).max(1.5),
                    }, ink);
                }
            } else if let Some(view) = feedback.temper.filter(|_| self.visibility.enabled()) {
                self.with_panel(Anchor::Left, || {
                    for (x, y, width) in view.lines() {
                        self.d2d_rt.FillRectangle(&D2D_RECT_F {
                            left: x as f32, top: y as f32, right: (x + width) as f32, bottom: (y + 3) as f32,
                        }, &self.brushes.white_ring);
                    }
                });
            } else if let Some(view) = paragon.filter(|_| self.visibility.enabled()) {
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
                for &(current, rect, action) in &captions.titles {
                    let row = crate::matcher::RectI { h: 24, ..rect };
                    self.draw_label(current, row, &self.brushes.cyan_ring);
                    if let Some(hint) = action {
                        let action_row = crate::matcher::RectI { y: row.y + 25, ..row };
                        self.draw_label(hint, action_row, &self.brushes.gold_ring);
                    }
                }
                for &(mark, mut rect) in &captions.placed {
                    let Some(text) = mark.label.as_deref() else { continue };
                    let glyph = mark.kind == MarkKind::Glyph;
                    if glyph {
                        if let Some(id) = crate::paragon::glyph_art(&build.class_name, text) {
                            self.draw_art(&format!("glyph-{id}"), (rect.x + 15) as f32,
                                (rect.y + rect.h / 2) as f32, 29.);
                            rect.x += 32;
                            rect.w -= 32;
                        }
                    }
                    let met = if glyph { Some(mark.glyph_matched) } else { mark.active };
                    self.draw_label(text, rect, met.map_or(&self.brushes.hud_idle, |v| self.goal_brush(v)));
                }
                self.d2d_rt.PopAxisAlignedClip();
                if let Some(rect) = view.orientation_ok {
                    self.check((rect.x + rect.w - 8) as f32, rect.y as f32, &self.brushes.gold_ring);
                }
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
            } else if let Some(((x, y, width), matched)) = expertise.map(|v| (v.line(), v.matched()))
                .or_else(|| feedback.shards.map(|v| (v.line(), v.matched()))).filter(|_| self.visibility.enabled())
            {
                self.with_panel(Anchor::Right, || {
                    let fragment = feedback.shards.and_then(|view|view.fragment_line());
                    if let Some(plan) = plans.filter(|_| expertise.is_none_or(|v| v.badge_visible)) {
                        let picked = u8::from(matched) | (u8::from(fragment.is_some_and(|v|v.3)) << 1);
                        self.draw_mechanic(&plan.mechanics, picked);
                    }
                    if let Some((x,y,width,met)) = fragment {
                        self.d2d_rt.FillRectangle(&D2D_RECT_F {
                            left:x as f32,top:y as f32,right:(x+width) as f32,bottom:(y+3) as f32,
                        },self.goal_brush(met));
                    }
                    let brush = self.goal_brush(matched);
                    self.d2d_rt.FillRectangle(&D2D_RECT_F {
                        left: x as f32, top: y as f32, right: (x + width) as f32, bottom: (y + 3) as f32,
                    }, brush);
                });
            } else if let Some(view) = warplan.filter(|_| self.visibility.enabled()) {
                for mark in &view.marks {
                    self.draw_warplan_mark(mark);
                }
            } else if self.visibility.enabled() && affix_view.is_some_and(|v| v.talisman_slot.is_none()) {
                if let [Some(a), Some(b)] = affixes {
                    let (left,right) = if a.tooltip_header().x < b.tooltip_header().x { (a,b) } else { (b,a) };
                    for (position, (index, _, core)) in left.stats.iter().enumerate() {
                        if let Some(other) = left.paired_stat(position, right) {
                            self.draw_affix_link(left.rows[*index], right.rows[right.stats[other].0], *core);
                        }
                    }
                }
                for view in affixes.into_iter().flatten() {
                    self.draw_affixes(view, build, variant);
                }
                if let Some(view) = affixes[0].filter(|_| self.affix_details) {
                    match self.draw_affix_details(view, affixes[1], feedback, build, variant) {
                        Ok(panel) => self.detail_panel = Some(panel),
                        Err(hidden) => hidden_details = hidden,
                    }
                }
            } else if paragon.is_none() && self.visibility.enabled() && m.locked && variant.unmatched == 0 {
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

                let controls = crate::skill_progress::drawer::controls(
                    target.width, target.height, m.view, skill_drawer,
                ).collect::<Vec<_>>();
                let mut records = Vec::new();
                if let Some(pixels) = frame.filter(|pixels| pixels.len() == target.width * target.height * 4) {
                    let frame = RimFrame { pixels, width: target.width, height: target.height };
                    let mut progress = crate::skill_progress::SkillFeedback::read(
                        build, self.variant_idx, game_class.map(|class| class.id()), &frame, m.view, feedback.bar_pose,
                    );
                    if let Some(reading) = &mut progress { reading.investment = feedback.investment; }
                    let mut labels = skill_captions::Captions::new(build, self.variant_idx, m, target);
                    for &rect in &controls { labels.reserve(rect); }
                    let clear = |rim| !controls.iter().any(|&rect| skill_captions::covered(rim, rect));
                    let enchants = plans.filter(|_| feedback.enchant_slots == Some(false)
                        && game_class == Some(CharacterClass::Sorcerer));
                    for node in variant.nodes.iter().filter(|n| n.points > 0) {
                        let shape = RimShape::for_node(node);
                        let enchant = enchants.is_some_and(|p| p.mechanics.enchant_target(node));
                        let (x, y) = m.canvas_to_screen(node.x, node.y);
                        let nominal = shape.nominal_rim(x, y, m.scale);
                        let visible = node_in_view(nominal, m.clip_rect, target)
                            && clear(nominal);
                        let located = if visible {
                            frame.locate_skill(shape, x, y, m.scale).or_else(|| {
                                progress.as_ref()?.recover_square(&frame, node, x, y, m.scale, enchant)
                            })
                        } else {
                            None
                        };
                        let (rim, quality) = match located.filter(|&(rim, _)| clear(rim)) {
                            Some((rim, quality)) => (Some(rim), quality),
                            None => (None, 0.0),
                        };
                        let spent = rim.and_then(|r| progress.as_mut()?.inspect(&frame, node, r, skill_cursor));
                        records.push(RimRecord {
                            #[cfg(test)]
                            measured: rim,
                            #[cfg(test)]
                            spent,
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
                            let brush = self.rank_brush(spent.and_then(|rank| rank.for_color(node.points)), node.points);
                            if enchant {
                                self.draw_enchant(rim.x, rim.y, rim.rx, rim.ry, false);
                            }
                            self.draw_rim(rim, brush);
                            let count = spent.map_or_else(|| "?".to_owned(), |rank| rank.to_string());
                            let label = if rim.shape == RimShape::Square {
                                format!("{} {count}/{}", node.name, node.points)
                            } else {
                                format!("{count}/{}", node.points)
                            };
                            labels.draw(self, rim, &label, brush);
                        }
                    }
                    skill_summary = progress.and_then(|p| p.summary());
                }
                self.rim_records = records;

                if pushed_clip {
                    self.d2d_rt.PopAxisAlignedClip();
                }

                // The skill canvas scrolls behind these fixed game controls.
                for rect in controls {
                    self.d2d_rt.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: rect.x as f32,
                            top: rect.y as f32,
                            right: (rect.x + rect.w) as f32,
                            bottom: (rect.y + rect.h) as f32,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    self.d2d_rt.Clear(None);
                    self.d2d_rt.PopAxisAlignedClip();
                }
            }


            if self.visibility.enabled() && game_class == Some(CharacterClass::Sorcerer) {
                if let Some(centered) = feedback.enchant_slots {
                    self.with_panel(if centered { Anchor::Center } else { Anchor::Right }, || {
                        for mark in feedback.mechanic_marks.marks.into_iter().flatten().filter(|m| m.matched()) {
                            let r = mark.rect;
                            let (rx, ry) = (r.w as f32 * 0.5, r.h as f32 * 0.5);
                            self.draw_enchant(r.x as f32 + rx, r.y as f32 + ry, rx, ry, true);
                        }
                    });
                }
            } else if self.visibility.enabled() && feedback.mechanic.is_some() {
                if let Some(plan) = plans {
                    let evidence = feedback.mechanic_marks;
                    self.with_panel(Anchor::Right, || {
                        self.draw_mechanic(&plan.mechanics, evidence.matches());
                        for mark in evidence.marks.into_iter().flatten() {
                            let r = mark.rect;
                            let y = (r.y + r.h + 4) as f32;
                            self.d2d_rt.FillRectangle(&D2D_RECT_F {
                                left: r.x as f32, top: y, right: (r.x+r.w) as f32, bottom: y + 3.,
                            }, self.goal_brush(mark.matched()));
                        }
                    });
                }
            }
            let worms = &self.hellwyrm.marks;
            // External builds use an opaque cache key. Keep it out of the HUD.
            let guide = match build.source.as_ref().and_then(|s| s.channel.as_deref()) {
                Some(site @ ("Maxroll" | "D4Builds" | "Mobalytics" | "InfinityBuilds")) => site,
                _ => build.bd.as_str(),
            };
            let status = if let Some(message) = self.report_notice {
                message.to_owned()
            } else if let Some(class) = game_class.filter(|class| class.id() != build.class_name) {
                if self.mismatch_notice {
                    format!("游戏角色是{}，当前配装适用于{}", class_label(class.id()), build.class_label())
                } else { String::new() }
            } else if paragon.is_some_and(|v| v.needs_class_confirmation) {
                crate::desktop_session::OverlayState::WaitingParagonClass.label().to_owned()
            } else if game_class.is_none() {
                "未能识别到职业".to_owned()
            } else if self.visibility.enabled() && worms.visible() {
                let map = if worms.mini { "小地图" } else { "大地图" };
                if worms.arrow.is_some() {
                    format!("地狱狂潮 · {}  |  箭头指向最近的蠕虫候选点  ·  F9 隐藏", worms.zone)
                } else {
                    format!("地狱狂潮 · {}  |  {map}蠕虫候选点 {}  ·  F9 隐藏", worms.zone, worms.points.len())
                }
            } else if let Some(view) = feedback.shards {
                format!("{}  |  {} · {}", view.summary(build, self.variant_idx), guide, variant.name)
            } else if let Some(view) = expertise {
                format!("{}  |  {} · {}", view.summary(), guide, variant.name)
            } else if let Some(view) = warplan {
                format!("{}  |  {} · {}", view.summary(build), guide, variant.name)
            } else if let Some(view) = paragon {
                let count = view.visible_marks(self.width, self.height).count();
                let mut line = if let Some(instruction) = &view.instruction {
                    format!("{} · {} | {instruction}", guide, variant.name)
                } else if count == 0 {
                    let status = view.observed_board().unwrap_or("巅峰盘定位中 · 缩小视野，露出盘边或接门");
                    format!("{} · {} | {status}", guide, variant.name)
                } else {
                    format!("{} · {} | {} · {} 个标记", guide, variant.name, view.boards.join(" / "), count)
                };
                if let Some(label) = captions.summary.filter(|text| !line.contains(text)) {
                    line.push_str(" | ");
                    line.push_str(label);
                }
                line
            } else if let Some(view) = feedback.arsenal {
                format!("{}  |  {} · {}", view.summary, guide, variant.name)
            } else if let Some(summary) = feedback.assignment.and_then(|v| v.summary(variant)) {
                format!("{summary}  |  {} · {}", guide, variant.name)
            } else if (feedback.talisman.is_some() && affix_view.is_none_or(|v| v.talisman_slot.is_some()))
                || feedback.mechanic.is_some() || feedback.artisan.is_some() {
                String::new()
            } else if feedback.runes.is_some() && affix_view.is_none() {
                String::new()
            } else if !feedback.empty() {
                let switch = affix_view.filter(|v| v.choices.len() > 1)
                    .map(|v| {
                        let hint = if v.alt_switch { " · 按住 Alt 切换" } else { "" };
                        format!("{}{hint}  |  ", single_line(&v.slot, 135))
                    })
                    .unwrap_or_default();
                // An ordinary card can coexist with the wheel markers. The
                // wheel's silent HUD applies only to its own slot cards.
                let summary = Feedback { talisman: None, ..feedback }
                    .summary_with_power(affixes.map(|v| v.and_then(AffixView::item_power)));
                if hidden_details > 0 {
                    // Keep the count ahead of the bounded status text. A
                    // visible panel has its own single omission notice.
                    let label = if self.always_show_details { "对照" } else { "F8" };
                    format!("{label} 未展示 {hidden_details} 条  |  {switch}{summary}  |  {} · {}", guide, variant.name)
                } else {
                    let key = if self.always_show_details { "" }
                        else if self.affix_details { " · F8 收起" }
                        else if affixes[0].is_some() { " · F8 对照" } else { "" };
                    format!("{switch}{summary}{key}  |  {} · {}", guide, variant.name)
                }
            } else if m.locked {
                let hint = build.class_hint(self.variant_idx, game_class.map(|class| class.id()));
                if let Some(summary) = skill_summary {
                    let extra = hint.map(|h| format!(" · 攻略目标 {h}")).unwrap_or_default();
                    format!("{} · {} | {summary}{extra} · F9 显隐", guide, variant.name)
                } else if let Some(hint) = hint {
                    format!("{} · {} | 技能树已定位 · 攻略目标 {hint} · F9 显隐", guide, variant.name)
                } else {
                    format!("{} · {} | 技能树已定位 · 显示攻略目标点数 · F9 显隐", guide, variant.name)
                }
            } else if let Some(class) = game_class {
                format!(
                    "洪哥暗黑4助手 · {} | 已识别{} · F9隐藏",
                    variant.name,
                    class_label(class.id())
                )
            } else {
                String::new()
            };

            let status = single_line(&status, self.width - 68);
            let mut wide: Vec<u16> = status.encode_utf16().collect();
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
            let mut pill_w = (text_w + 40.0).clamp(160.0, (self.width - 28).max(160) as f32);
            let bounds = feedback.status_bounds(pill_w.ceil() as i32, self.detail_panel, self.width);
            let badge = self.place_boss(feedback.bounds, bounds);
            self.boss_bounds = badge.map(|b|b.bounds());
            self.map_arrow = worms.arrow.map(|arrow|badge.filter(|_|worms.mini)
                .map_or(arrow, |p|p.minimap_arrow(arrow)));
            if self.visibility.enabled() && worms.visible() {
                self.draw_hellwyrms(worms, self.map_arrow);
            }
            if !status.is_empty() {
                let left = bounds.x as f32;
                let top = bounds.y as f32;
                let bottom = (bounds.y + bounds.h) as f32;
                let available = bounds.w;
                if pill_w > available as f32 && self.report_notice.is_none() && !feedback.empty()
                    && game_class.is_some_and(|class| class.id() == build.class_name) {
                    let key = if self.always_show_details && hidden_details > 0 { format!(" 另{hidden_details}条") }
                        else if self.always_show_details { String::new() }
                        else if hidden_details > 0 { format!(" F8另{hidden_details}条") }
                        else if self.affix_details { " F8收起".into() }
                        else if affixes[0].is_some() { " F8对照".into() }
                        else { String::new() };
                    let compact = if available < 120 {
                        if feedback.cards.contains(&crate::affix::CardStatus::Reading) { "读取" } else { "对照" }.to_owned()
                    } else {
                        feedback.comparison_status(
                            available, affixes.map(|v| v.and_then(AffixView::item_power)),
                            if available >= 176 { &key } else { "" },
                            available >= 176 && affix_view.is_some_and(|v| v.alt_switch),
                        )
                    };
                    wide = compact.encode_utf16().collect();
                }
                // Class and diagnostic notices keep their text when a card
                // appears, but their background must respect the same bounds.
                pill_w = pill_w.min(available as f32);
                let pill_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left,
                        top,
                        right: left + pill_w,
                        bottom,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                self.d2d_rt
                    .FillRoundedRectangle(&pill_rect, &self.brushes.hud_bg);
                self.d2d_rt
                    .DrawRoundedRectangle(&pill_rect, &self.brushes.hud_border, 1.2, None);
                let fg = if (worms.visible() || m.locked || paragon.is_some_and(|p| p.observed_board().is_some() || p.visible_marks(self.width, self.height).next().is_some() || !p.controls.is_empty())
                    || affixes.into_iter().flatten().any(|view| !view.rows.is_empty()
                        || view.power_matches())) && self.visibility.enabled()
                {
                    &self.brushes.hud_locked
                } else {
                    &self.brushes.hud_idle
                };
                let trect = D2D_RECT_F {
                    left: left + 10.0,
                    top,
                    right: left + pill_w - 8.0,
                    bottom,
                };
                self.d2d_rt.DrawText(
                    &wide,
                    &self.hud_font,
                    &trect,
                    fg,
                    if top == 4.0 { windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP }
                    else { D2D1_DRAW_TEXT_OPTIONS_NONE },
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            if let Some(badge) = badge {
                self.draw_boss(badge);
            }
            if let Err(error) = self.d2d_rt.EndDraw(None, None) {
                #[cfg(test)]
                eprintln!("EndDraw failed (composed={}): {error:?}", self.board_target_active);
                if error.code() == windows::Win32::Foundation::D2DERR_WRONG_RESOURCE_DOMAIN {
                    crate::telemetry::count("render_wrong_resource_domain");
                    self.prism_bitmaps.get_mut().clear();
                    self.art_bitmaps.get_mut().clear();
                    self.target_card.target_changed();
                }
                if !self.board_target_active { crate::telemetry::count("dc_end_draw_failed"); }
                self.equipment_dc = EquipmentDc::default();
                if self.board_target_active { self.composition_failed("composition_end_draw_failed"); }
                return false;
            }
            if !authorize() {
                return false;
            }
            if self.board_target_active {
                use crate::paragon_surface::PresentError;
                match self.board_surface.as_ref().unwrap().present() {
                    Ok(()) => {
                        if self.failures > 0 { crate::telemetry::count("composition_recovered"); }
                        self.failures = 0;
                    }
                    Err(PresentError::CardLayer) => { self.retry_card = true; return false; }
                    Err(PresentError::Main) => {
                        self.composition_failed("composition_present_failed");
                        return false;
                    }
                }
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
        assert!(!layer.render_if(build, target, Some(frame.pixels), &display, None, || {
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
        let groups = equipment.as_slice();
        let DetailPanel { rect, padding, blocks } = detail_layout(
            &self.dwrite_factory, &self.hud_font, feedback, (self.width, self.height), heading, groups,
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

    unsafe fn draw_hellwyrms(&self, marks: &crate::hellwyrm::Marks, arrow: Option<[(i32,i32);3]>) {
        if let Some(vertices) = arrow {
            let [a, b, c] = vertices.map(|(x,y)| D2D_POINT_2F { x:x as f32, y:y as f32 });
            let stroke = (marks.radius as f32 * 0.55).max(2.0);
            for (brush, width) in [(&self.brushes.badge_bg, stroke+3.), (&self.brushes.gold_ring, stroke)] {
                self.d2d_rt.DrawLine(a, b, brush, width, None);
                self.d2d_rt.DrawLine(c, b, brush, width, None);
            }
        }
        for &(x, y) in &marks.points {
            let center = D2D_POINT_2F { x: x as f32, y: y as f32 };
            let radius = marks.radius as f32;
            let ring = D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius };
            let stroke = (radius * 0.31).max(1.5);
            self.d2d_rt.DrawEllipse(&ring, &self.brushes.badge_bg, stroke + 2.5, None);
            self.d2d_rt.DrawEllipse(&ring, &self.brushes.gold_ring, stroke, None);
            let dot = D2D1_ELLIPSE { point: center, radiusX: stroke, radiusY: stroke };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.badge_bg);
            let dot = D2D1_ELLIPSE { point: center, radiusX: stroke * 0.65, radiusY: stroke * 0.65 };
            self.d2d_rt.FillEllipse(&dot, &self.brushes.text_gold);
        }
    }

    unsafe fn draw_warplan_mark(&self, mark: &crate::warplan::WarplanMark) {
        let Some(font) = &self.cached_skill_font else { return };
        let (x, y) = (mark.x as f32, mark.y as f32);
        let radius = mark.radius as f32;
        let px = self.cached_font_px as f32;
        let brush = self.rank_brush(mark.current, mark.target);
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
        let stroke = mark.stroke();
        let radius = mark.radius();
        let brush = mark.active.map_or(&self.brushes.hud_idle, |v| self.goal_brush(v));
        match mark.kind {
            MarkKind::Node | MarkKind::Glyph => {
                // Keep the ring well inside the cell so the game's red
                // pre-connection markers at the cell edges stay visible.
                self.d2d_rt.DrawEllipse(&D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius }, brush, stroke, None);
            }
            MarkKind::Gate => {
                let reach = radius;
                let corners = [
                    D2D_POINT_2F { x, y: y - reach },
                    D2D_POINT_2F { x: x + reach, y },
                    D2D_POINT_2F { x, y: y + reach },
                    D2D_POINT_2F { x: x - reach, y },
                ];
                for i in 0..4 {
                    self.d2d_rt.DrawLine(corners[i], corners[(i + 1) % 4], brush, stroke, None);
                }
            }
        }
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

    unsafe fn draw_rim(&self, rim: IconRim, brush: &ID2D1SolidColorBrush) {
        let stroke = rim.stroke_width();
        match rim.shape {
            RimShape::Square => {
                self.d2d_rt.DrawRectangle(
                    &D2D_RECT_F {
                        left: rim.x - rim.rx, top: rim.y - rim.ry,
                        right: rim.x + rim.rx, bottom: rim.y + rim.ry,
                    },
                    brush, stroke, None,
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
                    brush, stroke / x.hypot(y), None,
                );
                self.d2d_rt.SetTransform(&Matrix3x2 { M11: 1.0, M22: 1.0, ..Default::default() });
            }
            RimShape::Circle => {
                self.d2d_rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: rim.x, y: rim.y },
                        radiusX: rim.rx, radiusY: rim.ry,
                    },
                    brush, stroke, None,
                );
            }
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
                let text = f.comparison_status(w, [Some((850, 900)); 2], key, w >= 176);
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
