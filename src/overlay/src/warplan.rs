//! War plans. Read only demonstrated UI signals, independently of the planner.
//! Native tab geometry uses 1200 UI units. The legacy ink masks retain their own sample grids.
use crate::build_data::{BuildData, BuildVariant, WarplanBranch};
use crate::paragon::Frame;

mod branch;
mod header;
mod hover;
mod mouse;
mod pan;
pub(crate) use pan::{rank_anchors, ANCHOR_RAYS};
mod panel;
mod rank;

use branch::{activity_tab, TABS, TAB_Y};

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct WarplanView {
    pub branch: Option<String>,
    pub(super) sidebar: bool,
    pub level: Option<u32>,
    pub available: Option<u32>,
    pub located: bool,
    pub has_targets: bool,
    pub omitted: bool,
    #[cfg(test)]
    pub tooltip: Option<[i32;4]>,
    pub marks: Vec<WarplanMark>,
}

#[cfg_attr(test, derive(serde::Serialize))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WarplanMark {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    pub target: u32,
    pub current: Option<u32>,
    pub locked: Option<bool>,
}

const UNDERCITY: &str = "Warplans_Undercity";

struct Panel<'a> {
    pixels: &'a [u8],
    width: i32,
    height: i32,
    scale: f32,
    sidebar: bool,
}

fn differences<const N: usize>(left: &[u32; N], right: &[u32; N]) -> u32 {
    left.iter().zip(right).map(|(a, b)| (a ^ b).count_ones()).sum()
}

struct Mouse<'a>(&'a Panel<'a>);

#[derive(Default, Clone, Copy)]
struct Rim {
    x: i32,
    y: i32,
    strength: i32,
    red: i32,
    blue: i32,
    white: i32,
}

impl WarplanView {
    // Use pointer input only to revoke stale guidance. The newly selected
    // branch must still be identified from the actual image.
    pub(crate) fn leaving(&self, x: i32, y: i32, width: usize, height: usize) -> bool {
        if height == 0 {
            return false;
        }
        let scale = 1152.0 / height as f32;
        let (right, y) = (2048.0 + (x - width as i32) as f32 * scale, y as f32 * scale);
        if (y - 79.0).abs() <= 19.0
            && ((x as f32 * scale - 730.0).abs() <= 20.0 || (right - 2025.0).abs() <= 20.0)
        {
            return true;
        }
        let factor = 1200. / 1152.;
        let tab_x = (right - 2048.) * factor;
        (y * factor - TAB_Y as f32).abs() <= 26.
            && TABS.iter().enumerate().any(|(i, (key, _, _))| {
                (tab_x - activity_tab(i, self.sidebar) as f32).abs() <= 24.
                    && self.branch.as_deref() != Some(*key)
            })
    }
}

#[cfg(test)]
pub(crate) fn replay_evidence(frame: &Frame<'_>) -> Option<serde_json::Value> {
    let panel = Panel::new(frame)?;
    if !panel.page() {
        return None;
    }
    let mouse = Mouse(&panel);
    Some(
        serde_json::json!({"sidebar":panel.sidebar,"branch":mouse.branch(),
        "mouse_level":mouse.level(),"mouse_available":mouse.available()}),
    )
}

pub(crate) fn page(frame: &Frame<'_>) -> bool {
    Panel::new(frame).is_some_and(|panel| panel.page())
}

// Only a translated, unanchored tree needs the expensive disc search. Keep
// that forecast separate from the visible marks and from branch approval.
pub(crate) struct AnchorSearch<'a> {
    gpu: Option<&'a crate::capture::panels::Evidence>,
    pub requested: bool,
}

impl<'a> AnchorSearch<'a> {
    pub(crate) fn new(gpu: Option<&'a crate::capture::panels::Evidence>) -> Self {
        Self { gpu, requested: false }
    }
}

#[cfg(test)]
pub(crate) fn check_gpu_anchors(
    frame: &Frame<'_>,
    gpu: &crate::capture::panels::Evidence,
) -> (bool, u128) {
    let panel = Panel::new(frame).unwrap();
    let mouse = Mouse(&panel);
    let gain = if mouse.dimmed() { 2 } else { 1 };
    let actual = gpu.anchors((frame.width, frame.height), panel.sidebar, gain);
    let start = std::time::Instant::now();
    let expected = mouse.anchors(gain);
    let micros = start.elapsed().as_micros();
    if let Some(actual) = actual {
        assert_eq!(actual, expected);
    }
    (actual.is_some(), micros)
}

#[cfg(test)]
pub(crate) fn read(frame: &Frame<'_>, build: &BuildData, variant: &BuildVariant) -> WarplanView {
    read_with_gpu(frame, build, variant, &mut AnchorSearch::new(None))
}

pub(crate) fn read_with_gpu(
    frame: &Frame<'_>,
    build: &BuildData,
    variant: &BuildVariant,
    search: &mut AnchorSearch<'_>,
) -> WarplanView {
    let mut view = WarplanView::default();
    let Some(panel) = Panel::new(frame) else {
        return view;
    };
    if !panel.page() {
        return view;
    }
    let mouse = Mouse(&panel);
    let Some(key) = mouse.branch() else { return view };
    view.branch = Some(key.into());
    view.sidebar = panel.sidebar;
    // Either top tab may be focused. The right tree stays scrollable
    // even when focus returns to the randomized activity list.
    let controller_tab = [-100, 54].into_iter().find(|&start| {
        (0..6)
            .filter(|i| {
                let [r, g, b] = panel.color(panel.width / 2 + panel.px(start + i * 12), panel.px(21));
                r - g.max(b) > 30
            })
            .count()
            >= 4
    });
    let scrollable = controller_tab.is_some()
        || (panel.sidebar && crate::ui_layout::shoulder_tabs(frame))
        || mouse.centered_focus();
    if !scrollable {
        view.level = mouse.level();
        view.available = mouse.available();
    } else if key == UNDERCITY {
        view.level = panel.level();
        view.available = panel.available();
    }
    view.level = view.level.or_else(|| mouse.activity_level());
    view.available = view.available.or_else(|| mouse.points());
    let Some(branch) = build.warplan_branch(key) else {
        return view;
    };
    let Some(targets) = variant.warplan_targets(branch) else {
        view.omitted = variant
            .source
            .as_ref()
            .and_then(|s| s.fields.get("warplan"))
            .and_then(|v| v.as_object())
            .is_some_and(|m| !m.contains_key(key));
        return view;
    };
    view.has_targets = true;
    if !scrollable {
        mouse.locate(branch, &targets, &mut view);
        if view.located || !panel.sidebar {return view;}
        // A character-side controller tree can pan independently of the
        // header. Require the same coherent multi-node fit as the wide view.
    }
    // On the dimmed Undercity screen the white root is more reliable.
    // A clipped root permits a fresh fit, two conflicting roots do not.
    let nodes = if key == UNDERCITY && controller_tab == Some(-100) {
        match panel.root() {
            Err(()) => return view,
            Ok(Some(root)) => panel.locate(branch, root),
            Ok(None) => mouse.panned_nodes_with_gpu(branch, search),
        }
    } else {
        mouse.panned_nodes_with_gpu(branch, search)
    };
    let Some(nodes) = nodes else { return view };
    view.located = true;
    let tip = panel.panned_tooltip();
    let instruction = tip.and_then(|t| t.focused(&mouse, branch, &nodes));
    #[cfg(test)]
    {
        view.tooltip = tip.map(|t| t.bounds());
    }
    for (id, x, y) in nodes {
        let Some(&target) = targets.get(&id) else { continue };
        let current=branch.nodes.iter().find(|node|node.id==id).and_then(|node|{
            let max=node.ranks?;
            let choice=node.kind=="choice";
            if max == 1 {
                let unit = panel.height as f32 / 1152.;
                let shift = if panel.sidebar { 5 } else { 0 };
                let u = 2048 + ((x - panel.width) as f32 / unit).round() as i32 - shift;
                let v = (y as f32 / unit).round() as i32;
                let rim = mouse.rim_at(u, v, choice, 2, if mouse.dimmed() { 2 } else { 1 })?;
                return mouse.active_path(branch, id, rim).then_some(1);
            }
            if !matches!(max,3|25) {return None;}
            let dx=if max==25 {10.} else if choice {16.}else{20.};
            let dy=if choice {33.}else{38.};
            let unit=panel.height as f32/1152.;
            let rank=crate::rank_digits::read(frame,x as f32+dx*unit,y as f32+dy*unit,max,16.8*unit)?;
            (!rank.blue).then_some(rank.value)
        });
        let mut mark = WarplanMark {
            id,
            x,
            y,
            radius: panel.px(32),
            target,
            current,
            locked: None,
        };
        if let Some((_, state)) = instruction.filter(|&(at, _)| at == id) {
            (mark.current, mark.locked) = state.reconcile(mark.current);
        }
        if tip.is_none_or(|t| !t.intersects(&mark, panel.height)) {
            view.marks.push(mark);
        }
    }
    view
}

#[cfg(test)]
mod tests;
