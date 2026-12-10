#![windows_subsystem = "windows"]

mod diagnostics;
#[path = "../../scripts/diagnostics_log.rs"]
mod diagnostics_log;
#[path = "../../scripts/diagnostics_settings.rs"]
mod diagnostics_settings;
mod overlay_states;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use diagnostics::Diagnostics;
use diagnostics_log::Level;
use serde_json::{json, Value};
use std::{
    error::Error,
    fs, io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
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

type Result<T> = std::result::Result<T, Box<dyn Error>>;
enum Action {
    Update(Value),
    Panel(String),
    Import(u64, String),
}

fn parse_entry(s: &str) -> Result<(String, Option<usize>)> {
    let s = s.trim();
    let valid = |id: &str| {
        !id.is_empty()
            && id.len() <= 32
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    };
    if valid(s) {
        return Ok((s.into(), None));
    }
    let url = Url::parse(s).map_err(|_| "请输入暗黑核配装编号或公开分享链接")?;
    if !matches!(url.scheme(), "http" | "https")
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
    let id = query("bd").filter(|v| valid(v)).ok_or("缺少配装编号")?;
    let index = query("var").and_then(|v| v.parse::<usize>().ok()).map(|n| n.saturating_sub(1));
    Ok((id, index))
}

#[test]
fn planner_links_number_variants_from_one() {
    let link = "https://www.d2core.com/d4/planner?bd=25BM";
    assert_eq!(parse_entry(link).unwrap(), ("25BM".into(), None));
    for (number, index) in [(1, 0), (5, 4)] {
        assert_eq!(parse_entry(&format!("{link}&var={number}")).unwrap(), ("25BM".into(), Some(index)));
    }
}

fn atomic(path: &Path, data: &Value) -> io::Result<()> {
    let tmp = path.with_extension("pending");
    fs::write(&tmp, serde_json::to_vec(data)?)?;
    fs::rename(tmp, path)
}
struct Engine {
    root: PathBuf,
    home: PathBuf,
    session: PathBuf,
    child: Option<Child>,
    revision: u64,
    key: u64,
    saved_variant: Option<usize>,
}
impl Engine {
    fn select(&mut self, b: &Value, i: usize, new: bool) -> Result<()> {
        if i >= b["variants"].as_array().ok_or("配装缺少变体")?.len() {
            return Err("变体不存在".into());
        }
        self.revision += 1;
        if new {
            self.key = self.revision;
        }
        let s = json!({"revision":self.revision,"build_key":self.key.to_string(),"build":b,"variant":i,"visible":true,"affix_style":"wash"});
        atomic(&self.session.join("selection.json"), &s)?;
        if self
            .child
            .as_mut()
            .map(|c| c.try_wait())
            .transpose()?
            .flatten()
            .is_some()
        {
            self.child = None;
        }
        if self.child.is_none() {
            let stop = self.session.join("stop");
            if stop.exists() {
                fs::remove_file(stop)?;
            }
            self.child = Some(
                Command::new(self.root.join("bin/HongHUD-Overlay.exe"))
                    .arg("--desktop")
                    .arg(&self.session)
                    .current_dir(&self.root)
                    .spawn()?,
            );
        }
        self.remember(b, i)?;
        Ok(())
    }
    fn remember(&mut self, build: &Value, variant: usize) -> io::Result<()> {
        atomic(&self.home.join("last.json"), &json!({"build":build,"variant":variant}))?;
        self.saved_variant = Some(variant);
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = fs::write(self.session.join("stop"), []);
            let deadline = Instant::now() + Duration::from_millis(800);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}
fn ui(panel: &WebView, js: &str) {
    let _ = panel.evaluate_script(js);
}
fn message(panel: &WebView, s: &str, busy: bool) {
ui(panel, &format!("feedback({},{busy},{})", json!(s), !busy));
}
fn show(panel: &WebView, b: &Value, i: usize) {
    ui(panel, &format!("show({b},{i})"));
}
fn build_error(diagnostics: &mut Diagnostics, panel: &WebView, error: impl std::fmt::Display) {
    diagnostics.record(Level::Error, "desktop_build_sync_failed", &error);
    message(panel, &error.to_string(), false);
}
fn run() -> Result<()> {
    let root = std::env::current_exe()?
        .parent()
        .ok_or("缺少程序目录")?
        .to_owned();
    if update::forward(&root) { return Ok(()); }
    let home = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("缺少本地应用数据目录")?
        .join("HongHUD-D4");
    fs::create_dir_all(&home)?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(home.join("desktop.lock"))
        .map_err(|_| "请关闭其他 HongHUD 窗口后重试")?;
    let session = home.join("session");
    fs::create_dir_all(&session)?;
    let old_status = session.join("status.json");
    if old_status.is_file() {
        fs::remove_file(old_status)?;
    }
    let mut diagnostics = Diagnostics::new(&home, &root, diagnostics_settings::environment_path().as_deref());
    diagnostics.record(Level::Info, "desktop_start", "Desktop started");
    let runtime = update::installation(&root).join("WebView2");
    if runtime.join("msedgewebview2.exe").is_file() {
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &runtime);
    }
    let mut context = WebContext::new(Some(home.join("webview")));
    let events = EventLoopBuilder::<Action>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new()
        .with_title("HongHUD · 洪哥暗黑4助手")
        .with_window_icon(Some(Icon::from_resource(1, None)?))
        .with_taskbar_icon(Some(Icon::from_resource(1, Some(PhysicalSize::new(64, 64)))?))
        .with_inner_size(LogicalSize::new(1040., 660.))
        .with_min_inner_size(LogicalSize::new(380., 480.))
        .build(&events)?;
    let remote_window = WindowBuilder::new().with_visible(false).build(&events)?;
    let tx = proxy.clone();
    let styles = include_str!("panel.css").replace("__CITADEL__", &STANDARD.encode(include_bytes!("citadel.jpg")));
    let panel_html = include_str!("panel.html")
        .replace("__BRAND_ICON__", &STANDARD.encode(include_bytes!("../../brand/variants-3d-open/app-black.svg")))
        .replace(
            "__WORDMARK__",
            &STANDARD.encode(
                include_str!("../../brand/variants-3d-open/wordmark.svg")
                    .replace("#111111", "#f5f6f8")
                    .replace("#e60012", "#ff2e40"),
            ),
        )
        .replace("__APP_VERSION__", update::VERSION)
        .replace("/* PANEL_CSS */", &styles)
        .replace(
            "/* PANEL_JS */",
            &include_str!("panel.js").replace("/* OVERLAY_STATES */", &overlay_states::script()),
        );
    let panel = WebViewBuilder::new_with_web_context(&mut context)
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_html(&panel_html)
        .with_ipc_handler(move |r| {
            if r.body().len() <= 4096 {
                let _ = tx.send_event(Action::Panel(r.body().clone()));
            }
        })
        .build(&window)?;
    let mut engine = Engine {
        root,
        home: home.clone(),
        session,
        child: None,
        revision: 0,
        key: 0,
        saved_variant: None,
    };
    let mut updating = false;
    let mut current = Value::Null;
    let mut seq = 0u64;
    let mut pending = None::<(String, Option<usize>, Instant)>;
    let mut offered = None::<Value>;
    let mut remote = None::<WebView>;
    let mut next_status = Instant::now();
    let mut last_text = String::new();
    let mut startup = std::env::args().skip_while(|a| a != "--import").nth(1);
    events.run(move |event,_,flow|{
        let _keep=(&window,&remote_window,&lock);
        *flow=ControlFlow::WaitUntil(Instant::now()+Duration::from_millis(250));
        match event{
            Event::WindowEvent{event:WindowEvent::CloseRequested,window_id,..} if window_id==window.id()=>{
                engine.stop();
                diagnostics.record(Level::Info, "desktop_exit", "Desktop closed");
                *flow=ControlFlow::Exit;
            }
            Event::UserEvent(Action::Update(status))=>{
                let state=status["state"].as_str().unwrap_or("error");
                updating=matches!(state,"progress"|"restart");
                if state=="restart" {
                    let id=status["message"].as_str().unwrap_or("");
                    if id.len()==32 && id.bytes().all(|b|b.is_ascii_hexdigit()) {
                        let approved=update::installation(&engine.root).join(".honghud-updates").join(id).join("approved");
                        if fs::write(approved, []).is_ok() {
                            engine.stop();
                            diagnostics.record(Level::Info, "desktop_exit", "Desktop closed for update");
                            *flow=ControlFlow::Exit; return;
                        }
                    }
                    updating=false;
                    ui(&panel,"updateStatus({state:'error',message:'安装目录不可写'})");
                }else{ui(&panel,&format!("updateStatus({status})"));}
            }
            Event::UserEvent(Action::Panel(raw))=>{
                let Ok(cmd)=serde_json::from_str::<Value>(&raw) else{return;};
                let ready=cmd["ready"]==true;
                if ready || cmd["update"].is_string() {
                    if update::configured() && !updating {
                        updating=true;
                        update::start(engine.root.clone(),home.clone(),cmd["update"]=="install",proxy.clone());
                    } else if !update::configured() {
                        ui(&panel,"updateStatus({state:'disabled'})");
                    }
                    if !ready {return;}
                }
                if ready {
                    ui(&panel,&format!("diagnosticsSettings({})",diagnostics.panel_state(None)));
                    if engine.root.join("approved").is_file() && update::installation(&engine.root)!=engine.root {
                        let _=fs::write(engine.root.join("ready"),[]);
                    }
                    if let Some(input)=startup.take(){let _=proxy.send_event(Action::Panel(json!({"import":input}).to_string()));}
                    else if let Some(saved)=fs::read(home.join("last.json")).ok().and_then(|v|serde_json::from_slice::<Value>(&v).ok()){
                        let b=&saved["build"];let i=saved["variant"].as_u64().unwrap_or(0) as usize;
                        match engine.select(b,i,true){Ok(())=>{
                            current=b.clone();show(&panel,b,i);
                            if b.get("paragonBoards").is_none() {
                                if let Some(id)=b["bd"].as_str().filter(|id|parse_entry(id).is_ok()) {
                                    let url=format!("https://www.d2core.com/d4/planner?bd={id}&var={}", i + 1);
                                    let _=proxy.send_event(Action::Panel(json!({"import":url}).to_string()));
                                }
                            }
                        },Err(e)=>build_error(&mut diagnostics,&panel,e)}
                    }
                }else if cmd.get(diagnostics_settings::ENABLED_KEY).is_some() || cmd.get(diagnostics_settings::MAX_MB_KEY).is_some(){
                    let error = diagnostics.update(&cmd);
                    ui(&panel,&format!("diagnosticsSettings({})",diagnostics.panel_state(error)));
                }else if let Some(input)=cmd["import"].as_str(){
                    let (id,variant)=match parse_entry(input){Ok(v)=>v,Err(e)=>{message(&panel,&e.to_string(),false);return;}};
                    let variant=if cmd["choose_plan"]==true {variant} else {Some(variant.unwrap_or(0))};
                    offered=None;
                    seq+=1; let ticket=seq;
                    remote.take();
                    let source=format!("{}({},{})",include_str!("read_build.js"),json!(&id), include_str!("catalog.json"));
                    let url=format!("https://www.d2core.com/d4/planner?bd={id}");
                    let tx=proxy.clone();
                    let view=WebViewBuilder::new_with_web_context(&mut context).with_url(&url)
                        .with_navigation_handler(move |s|Url::parse(&s).is_ok_and(|u|u.scheme()=="https" && u.host_str()==Some("www.d2core.com") && u.path()=="/d4/planner"))
                        .with_new_window_req_handler(|_,_|NewWindowResponse::Deny)
                        .with_initialization_script(source)
                        .with_ipc_handler(move |r|{if r.uri().host()==Some("www.d2core.com") && r.body().len()<4_000_000{let _=tx.send_event(Action::Import(ticket,r.body().clone()));}})
                        .build(&remote_window);
                    match view{Ok(view)=>{remote=Some(view);pending=Some((id,variant,Instant::now()));message(&panel,"正在读取公开配装与词条目录…",true);},
                        Err(e)=>{pending=None;build_error(&mut diagnostics,&panel,e);}}
                }else if cmd["offer_ticket"].as_u64()==Some(seq){
                    if let Some(b)=offered.take(){
                        if let Some(i)=cmd["choose_index"].as_u64().map(|n|n as usize) {
                            match engine.select(&b,i,true) {
                                Ok(())=>{show(&panel,&b,i);current=b;},
                                Err(e)=>{ui(&panel,"dismissOffer()");build_error(&mut diagnostics,&panel,e);}
                            }
                        }else{ui(&panel,"dismissOffer()");}
                    }
                }else if let (Some(name),Some(checked),Some(bd))=(cmd["core_affix"].as_str(),cmd["checked"].as_bool(),current["bd"].as_str()) {
                    if cmd["bd"] != bd {return;}
                    let mut keys:Vec<String>=serde_json::from_value(current["coreAffixes"].clone()).unwrap_or_default();
                    keys.retain(|key|key!=name);
                    if checked {keys.push(name.to_owned());}
                    let mut updated=current.clone();
                    updated["coreAffixes"]=json!(keys);
                    let i=engine.saved_variant.unwrap_or(0);
                    let path=home.join(format!("core-{bd}.json"));
                    match engine.select(&updated,i,false) {
                        Ok(())=>{
                            current=updated;
                            if let Err(e)=atomic(&path,&json!(keys)){build_error(&mut diagnostics,&panel,e);}
                        }
                        Err(e)=>build_error(&mut diagnostics,&panel,e),
                    }
                    ui(&panel,&format!("coreUpdated({}, {})",current["bd"],current.get("coreAffixes").cloned().unwrap_or(json!([]))));
                }else if let Some(i)=cmd["variant"].as_u64(){
                    match engine.select(&current,i as usize,false){
                        Ok(())=>{last_text.clear();ui(&panel,&format!("selected({i}); connecting();"));},
                        Err(e)=>{
                            diagnostics.record(Level::Error,"desktop_build_sync_failed",&e);
                            ui(&panel,&format!("stopped({})",json!(e.to_string())));
                        }
                    }
                }
            }
            Event::UserEvent(Action::Import(ticket,raw)) if ticket==seq=>{
                let Some((id,requested,_))=pending.take() else{return;};
                remote.take();
                let result=(||->Result<()> {
                    let mut data:Value=serde_json::from_str(&raw)?;
                    if let Some(e)=data["error"].as_str(){return Err(e.to_owned().into());}
                    if let Ok(bytes)=fs::read(home.join(format!("core-{id}.json"))) {
                        if let Ok(keys)=serde_json::from_slice::<Vec<String>>(&bytes){data["build"]["coreAffixes"]=json!(keys);}
                    }
                    let b=&data["build"]; if b["bd"]!=id{return Err("配装编号校验失败".into());}
                    let count=b["variants"].as_array().ok_or("缺少变体")?.len();
                    if count==0 || count>256 {return Err("变体数量无效".into());}
                    if requested.is_none() && count>1 {
                        let names:Vec<_>=b["variants"].as_array().unwrap().iter().map(|v|&v["name"]).collect();
                        offered=Some(b.clone());
                        ui(&panel,&format!("offerPlans({ticket},{},{},{})",json!(id),b["title"],json!(names)));
                        return Ok(());
                    }
                    let i=requested.unwrap_or(0).min(count-1);
                    engine.select(b,i,true)?;
                    current=b.clone();show(&panel,b,i);Ok(())
                })();
                if let Err(e)=result{build_error(&mut diagnostics,&panel,e);}
            }
            Event::MainEventsCleared if Instant::now()>=next_status=>{
                next_status=Instant::now()+Duration::from_millis(400);
                if pending.as_ref().is_some_and(|v|v.2.elapsed()>Duration::from_secs(50)){
                    pending=None;remote.take();
                    diagnostics.record(Level::Warn,"desktop_import_timeout","Build import timed out");
                    message(&panel,"读取超时，请检查网络和配装公开状态后重试。",false);
                }
                if let Ok(Some(exit))=engine.child.as_mut().map_or(Ok(None),|c|c.try_wait()){
                    engine.child=None;
                    diagnostics.record(Level::Warn,"desktop_overlay_stopped",exit);
                    ui(&panel,&format!("stopped({})",json!(format!("识别引擎已退出（{exit}）"))));
                }
                if engine.child.is_none(){return;}
                if let Some(s)=fs::read(engine.session.join("status.json")).ok().and_then(|b|serde_json::from_slice::<Value>(&b).ok()).filter(|s|s["revision"]==engine.revision){
                    if let Some(i)=s["variant"].as_u64().map(|n|n as usize) {
                        if current["variants"].get(i).is_some() && engine.saved_variant!=Some(i) {
                            // Also persist variants chosen by the overlay hotkey or tray.
                            if let Err(e)=engine.remember(&current,i){
                                diagnostics.record(Level::Error,"desktop_variant_save_failed",e);
                            }
                        }
                    }
                    let js=format!("runtime({s})");
                    if js!=last_text{ui(&panel,&js);last_text=js;}
                }
            }
            _=>{}
        }
    })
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
