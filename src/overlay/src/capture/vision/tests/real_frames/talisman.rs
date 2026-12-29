//! Single-frame wheel evidence. A visible lock is a positive observation.
//! No lock or missing inscription does not establish an empty socket.
use crate::{
    capture::Evidence,
    desktop_session::Selection,
    overlay::Direct2DOverlay,
    paragon::Frame,
    runtime::Plans,
    scene::PanelInput,
    talisman::{controller_focus, Plan},
};

pub(super) fn load_guide() -> Option<(Selection, Plans)> {
    std::env::var_os("D4_REAL_TALISMAN_GUIDE").map(|path| {
        let selected: Selection = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        selected.build.validate_selection(selected.variant).unwrap();
        let plans = Plans::new(&selected.build, selected.variant);
        assert!(plans.talisman.is_some(), "guide requires wheel targets");
        (selected, plans)
    })
}

pub(super) fn inspect(
    frame: &Frame<'_>,
    gpu: Evidence,
    input: PanelInput,
    guide: Option<&(Selection, Plans)>,
) -> serde_json::Value {
    let plan = guide.and_then(|(_, plans)| plans.talisman.as_deref());
    // Exercise the same page and lock gates even when no guide was supplied.
    let empty = Plan {
        slots: Default::default(),
    };
    let view = plan
        .unwrap_or(&empty)
        .read_with_evidence(frame, Some(gpu))
        .expect("wheel reader rejected a classified wheel");
    let targets = plan.map(|p| p.slots.each_ref().map(Option::is_some));
    let paint = guide.map(|(selection, plans)| {
        Direct2DOverlay::inspect_wheel_paint(selection, plans, frame, view)
    });
    // No pointer metadata in these stills. Only the controller route can
    // prove that a visible white outline actually authorizes a card.
    let authorized = plan
        .filter(|_| input == PanelInput::Xbox)
        .and_then(|p| p.focus_for(frame, (-1, -1), input));
    serde_json::json!({
        "authorized_focus":authorized,
        "locks":view.locks, "controller_focus":controller_focus(frame), "members":view.members(frame),
        "targets":targets, "matched":plan.map(|_| view.matched),
        "conflicts":plan.map(|_| view.conflicts), "paint":paint,
    })
}
