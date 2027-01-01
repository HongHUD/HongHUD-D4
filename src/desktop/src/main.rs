#![windows_subsystem = "windows"]

mod build_cache;
mod guide_import;
mod platform;
use platform::Source;
mod shelf;
mod panel_art;
mod panel_host;
mod target_card;
mod engine;
use engine::Engine;
#[cfg(test)]
use std::process::Command;
#[path = "../../shared/session.rs"]
mod session;
#[path = "../../shared/card_event.rs"]
mod card_event;
#[path = "../../shared/panel_assets.rs"]
mod panel_assets;
// A snapshot must be readable by the overlay before it can replace the cache.
#[allow(dead_code)]
#[path = "../../shared/build_data/mod.rs"]
mod build_data;
#[cfg(test)]
mod selection_tests;
mod diagnostics;
mod quality;
#[path = "../../shared/diagnostics/log.rs"]
mod diagnostics_log;
#[path = "../../shared/diagnostics/settings.rs"]
mod diagnostics_settings;
#[path = "../../shared/hellwyrm_data.rs"]
mod hellwyrm_data;
mod overlay_states;
use base64::{engine::general_purpose::STANDARD, Engine as _};
#[cfg(test)]
use build_cache::Request;
use diagnostics::Diagnostics;
use diagnostics_log::Level;
use serde_json::{json, Value};
use std::{
    error::Error,
    fs, io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows},
    window::{Icon, WindowBuilder},
};
use url::Url;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

mod update;
mod world_boss;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
enum Action {
    Update(Value),
    Panel(String),
    Import(u64, String),
    Verification(u64),
    ImportProgress(u64, &'static str),
}

// explorer.exe turns a URL containing a query string into a path and opens a
// folder window. The shell's URL handler receives the full address verbatim
// and hands it to the default browser.
fn open_url(url: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let verb = wide("open");
    let target = wide(url);
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}

#[test]
fn url_handler_preserves_query_string() {
    let url = "https://www.d2core.com/d4/planner?bd=25xA&var=6";
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    assert_eq!(String::from_utf16(&wide[..wide.len() - 1]).unwrap(), url);
}

fn parse_entry(s: &str) -> Result<(String, Option<usize>)> {
    let s = s.trim();
    if build_cache::valid_id(s) {
        return Ok((s.into(), None));
    }
    let url = Url::parse(s).map_err(|_| "请输入暗黑核配装编号或公开分享链接")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty() || url.password().is_some() || url.port().is_some()
        || !matches!(url.host_str(), Some("www.d2core.com" | "d2core.com"))
        || url.path() != "/d4/planner"
    {
        return Err("请输入暗黑核公开配装链接或编号".into());
    }
    let query = |k| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    let id = query("bd").filter(|v| build_cache::valid_id(v)).ok_or("缺少配装编号")?;
    let index = query("var").map(|v| {
        v.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or("方案编号必须从 1 开始")
    }).transpose()?;
    Ok((id, index))
}

#[test]
fn planner_links_number_variants_from_one() {
    let link = "https://www.d2core.com/d4/planner?bd=25BM";
    assert_eq!(parse_entry(link).unwrap(), ("25BM".into(), None));
    for (number, index) in [(1, 0), (5, 4)] {
        assert_eq!(parse_entry(&format!("{link}&var={number}")).unwrap(), ("25BM".into(), Some(index)));
    }
    for invalid in ["", "0", "-1", "五"] {
        assert!(parse_entry(&format!("{link}&var={invalid}")).is_err());
    }
}

fn atomic_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("pending");
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}
fn atomic(path: &Path, data: &Value) -> io::Result<()> {
    atomic_bytes(path, &serde_json::to_vec(data)?)
}
const GUIDE_SITES: [&str; 5] = [
    "https://www.d2core.com/d4/builds",
    "https://maxroll.gg/d4/build-guides",
    "https://d4builds.gg/",
    "https://mobalytics.gg/diablo-4/builds",
    "https://infinitybuilds.gg/zh/builds",
];

fn panel_document() -> String {
    let styles = include_str!("../web/panel.css").replace("__CITADEL__", &STANDARD.encode(include_bytes!("../web/citadel.jpg")));
    include_str!("../web/panel.html")
        .replace("__BRAND_ICON__", &STANDARD.encode(include_bytes!("../../../brand/variants-3d-open/app-black.svg")))
        .replace(
            "__WORDMARK__",
            &STANDARD.encode(
                include_str!("../../../brand/variants-3d-open/wordmark.svg")
                    .replace("#111111", "#f5f6f8")
                    .replace("#e60012", "#ff2e40"),
            ),
        )
        .replace("__APP_VERSION__", update::VERSION)
        .replace("/* PANEL_CSS */", &styles)
        .replace(
            "/* PANEL_JS */",
            &include_str!(concat!(env!("OUT_DIR"), "/panel.js"))
                .replace("/* OVERLAY_STATES */", &overlay_states::script()),
        )
}
fn ui(panel: &WebView, js: &str) {
    let _ = panel.evaluate_script(js);
}
fn message(panel: &WebView, s: &str, busy: bool) {
    ui(panel, &format!("feedback({},{busy},{})", json!(s), !busy));
}
fn show_shelf(panel: &WebView, home: &Path, error: Option<&str>) {
    match shelf::list(home) {
        Ok(cards) => ui(panel,&format!("setShelf({},{})",json!(cards),json!(error))),
        Err(_) => ui(panel,"setShelf([], '无法读取攻略库，请检查本机数据目录。')"),
    }
}
fn show(panel: &WebView, engine: &Engine, b: &Value, i: usize, cached: bool) {
    let backup = if build_cache::complete(b) { None } else {
        build_cache::restore(&engine.home,b).map(|(previous, _)| previous["bd"].clone())
    };
    let (hints, plans) = build_cache::panel_guides(b);
    let class_hints = json!(hints);
    ui(panel, &format!("show({b},{i},{},{cached},{},{class_hints},{plans});cacheTargetCards({})", engine.key, json!(backup),engine.revision));
    show_shelf(panel, &engine.home, None);
}
fn build_error(diagnostics: &mut Diagnostics, panel: &WebView, error: impl std::fmt::Display) {
    diagnostics.record(Level::Error, "desktop_build_sync_failed", &error);
    message(panel, &error.to_string(), false);
}

#[cfg(test)]
fn planner_view(
    context: &mut WebContext,
    window: &tao::window::Window,
    tx: tao::event_loop::EventLoopProxy<Action>,
    ticket: u64,
    id: &str,
) -> wry::Result<WebView> {
    source_view(context,window,tx,ticket,&Source::parse(id).expect("validated test link"))
}
fn source_view(
    context: &mut WebContext,
    window: &tao::window::Window,
    tx: tao::event_loop::EventLoopProxy<Action>,
    ticket: u64,
    site: &Source,
) -> wry::Result<WebView> {
    let source=site.script();
    let allowed=site.clone();
    let host=site.load.host_str().unwrap().to_owned();
    WebViewBuilder::new_with_web_context(context)
        .with_url(site.load.as_str())
        .with_navigation_handler(move |s| allowed.accepts(&s))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_initialization_script(source)
        .with_ipc_handler(move |r| {
            if r.uri().host() == Some(host.as_str()) && r.body().len() < 4_000_000 {
                let event = match r.body().as_str() {
                    "guide:catalogs" => Action::ImportProgress(ticket, "已获取攻略，正在读取技能、装备与其他目录…"),
                    "guide:plans" => Action::ImportProgress(ticket, "正在整理方案并校验数据…"),
                    "guide:verify" => Action::Verification(ticket),
                    _ => Action::Import(ticket, r.body().clone()),
                };
                let _ = tx.send_event(event);
            }
        })
        .build(window)
}

fn run() -> Result<()> {
    let root = std::env::current_exe()?
        .parent()
        .ok_or("缺少程序目录")?
        .to_owned();
    if update::forward(&root)? { return Ok(()); }
    let home = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("缺少本地应用数据目录")?
        .join("HongHUD-D4");
    fs::create_dir_all(&home)?;
    let startup_gate = update::StartupGate::acquire(&root, &home)?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(home.join("desktop.lock"))
        .map_err(|_| "请关闭其他 HongHUD 窗口后重试")?;
    let mut activation = startup_gate.prepare(&root, &home)?;
    let session = home.join("session");
    fs::create_dir_all(&session)?;
    let session_lock = session::lock_directory(&session)
        .map_err(|_| "无法独占识别会话，请关闭使用该目录的其他程序并检查写入权限")?;
    target_card::clear(&session);
    let old_status = session.join(session::STATUS_FILE);
    if old_status.is_file() {
        fs::remove_file(old_status)?;
    }
    let mut diagnostics = Diagnostics::new(&home, &root, diagnostics_settings::environment_path().as_deref());
    diagnostics.record(Level::Info, "desktop_start", update::VERSION);
    // Clear the optional reminder before a restored engine can poll it.
    // A locked reminder must not prevent opening the guide library.
    let boss = world_boss::Timer::new(&home);
    let runtime = update::installation(&root).join("WebView2");
    if runtime.join("msedgewebview2.exe").is_file() {
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &runtime);
    }
    let profile = home.join("webview");
    let mut engine = Engine::new(root, home, session);
    let ((events, window, views), restored) = engine.restore_during(|| {
        let mut context = WebContext::new(Some(profile));
        let events = EventLoopBuilder::<Action>::with_user_event().build();
        let window = WindowBuilder::new()
            .with_title("HongHUD · 洪哥暗黑4助手")
            .with_window_icon(Some(Icon::from_resource(1, None)?))
            .with_taskbar_icon(Some(Icon::from_resource(1, Some(PhysicalSize::new(64, 64)))?))
            .with_inner_size(LogicalSize::new(1240., 790.))
            .with_min_inner_size(LogicalSize::new(380., 480.))
            .build(&events)?;
        let verification = WindowBuilder::new().with_visible(false)
            .with_inner_size(LogicalSize::new(900.,680.)).build(&events)?;
        let panel = create_panel(&mut context, &window, events.create_proxy())?;
        let views = panel_host::Views { panel, context, verification, proxy: events.create_proxy() };
        Ok((events, window, views))
    })?;
    // A visible WebView alone is insufficient evidence that a trial started.
    // Leave ready absent so the parent restores the pre-switch checkpoint.
    if activation.is_some() && !engine.startup_saved(&restored) {
        diagnostics.record(Level::Error, "desktop_trial_restore_failed", "Guide recovery failed");
        return Ok(());
    }
    let mut host = panel_host::PanelHost::new(views, engine, diagnostics, boss, restored);
    let mut next_status = Instant::now();
    events.run(move |event, _, flow| {
        let _keep = (&window, &lock, &session_lock);
        *flow = ControlFlow::WaitUntil(next_status);
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. }
                if window_id == host.verification_window() => host.close_verification(),
            Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. }
                if window_id == window.id() => {
                    host.shutdown("Desktop closed");
                    *flow = ControlFlow::Exit;
                }
            Event::UserEvent(Action::Update(status)) => {
                if host.updater_reply(status) { *flow = ControlFlow::Exit; }
            }
            Event::UserEvent(Action::Panel(raw)) => {
                host.dispatch(&raw);
                if host.panel_loaded() && activation.take().is_some_and(|step| !step.acknowledge()) {
                    host.shutdown("Update activation was not committed");
                    *flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Action::Verification(ticket)) => host.verify(ticket),
            Event::UserEvent(Action::ImportProgress(ticket, text)) => host.progress(ticket, text),
            Event::UserEvent(Action::Import(ticket, raw)) => host.imported(ticket, &raw),
            Event::MainEventsCleared if Instant::now() >= next_status => {
                next_status = Instant::now() + Duration::from_millis(400);
                host.poll();
                *flow = ControlFlow::WaitUntil(next_status);
            }
            _ => {}
        }
    })
}

fn create_panel(
    context: &mut WebContext, window: &tao::window::Window, tx: tao::event_loop::EventLoopProxy<Action>,
) -> wry::Result<WebView> {
    let panel_html = panel_document();
    WebViewBuilder::new_with_web_context(context)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_custom_protocol("hudart".into(), |_, request| panel_art::image(request.uri().path()))
        .with_html(&panel_html)
        .with_ipc_handler(move |r| {
            if r.body().len() <= 4096 || (r.body().starts_with("{\"targetCard\":") && r.body().len() <= target_card::ipc_limit()) {
                let _ = tx.send_event(Action::Panel(r.body().clone()));
            }
        })
        .build(window)
}

fn main() {
    if let Err(e) = run() {
        let msg: Vec<u16> = format!("HongHUD 启动失败\n{e}\0")
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "HongHUD · 洪哥暗黑4助手\0".encode_utf16().collect();
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
        }
        unsafe {
            MessageBoxW(0, msg.as_ptr(), title.as_ptr(), 16);
        }
    }
}
