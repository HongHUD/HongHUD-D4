//! WebView command routing and lifetime of the desktop application state.
mod command;
mod imports;
mod library;
mod selection;
#[cfg(test)]
mod tests;

use self::{
    command::{Command, Locale, Update},
    imports::Imports,
};
use crate::{
    atomic_bytes, build_error, diagnostics_settings, engine::Startup, guide_import, message,
    open_url, panel_art, show, show_shelf, target_card, ui, update, world_boss, Action, Diagnostics,
    Engine, Level, GUIDE_SITES, STANDARD,
};
use base64::Engine as _;
use serde_json::{json, Value};
use std::{fs, time::Instant};
use tao::{
    event_loop::EventLoopProxy,
    window::{Window, WindowId},
};
use wry::{WebContext, WebView};

pub(super) struct Views {
    pub panel: WebView,
    pub context: WebContext,
    pub verification: Window,
    pub proxy: EventLoopProxy<Action>,
}

pub(super) struct PanelHost {
    // Drop both webviews before their context and the verification window.
    panel: WebView,
    imports: Imports,
    context: WebContext,
    verification: Window,
    proxy: EventLoopProxy<Action>,
    engine: Engine,
    current: Value,
    last_text: String,
    removed: Vec<(String, Instant)>,
    boss: world_boss::Timer,
    diagnostics: Diagnostics,
    quality: crate::quality::Reporter,
    updating: bool,
    startup_import: Option<String>,
    restoring: Option<Startup>,
}

impl PanelHost {
    pub(super) fn new(
        views: Views,
        engine: Engine,
        diagnostics: Diagnostics,
        boss: world_boss::Timer,
        restored: Startup,
    ) -> Self {
        let quality = crate::quality::Reporter::new(&engine.home, diagnostics.sharing());
        Self {
            panel: views.panel,
            context: views.context,
            verification: views.verification,
            proxy: views.proxy,
            diagnostics,
            quality,
            boss,
            engine,
            imports: Imports::default(),
            current: Value::Null,
            last_text: String::new(),
            removed: Vec::new(),
            updating: false,
            startup_import: std::env::args().skip_while(|a| a != "--import").nth(1),
            restoring: Some(restored),
        }
    }

    pub(super) fn verification_window(&self) -> WindowId {
        self.verification.id()
    }

    pub(super) fn shutdown(&mut self, reason: &str) {
        let started = Instant::now();
        // The tray can change a variant before the first panel-ready event
        // or between the last status poll and close/update.
        let current = match &self.restoring {
            Some(Ok(Some(guide))) => guide,
            _ => &self.current,
        };
        if let Some((owner, sample)) = self.engine.shutdown(current) {
            self.quality.observe(owner, sample);
        }
        self.quality.submit();
        if let Some(error) = &self.engine.cache_error {
            self.diagnostics.record(Level::Error, "desktop_variant_save_failed", error);
        }
        self.diagnostics.record(Level::Info, "desktop_exit", reason);
        let _ = self.diagnostics.flush();
        self.quality.finish(started);
    }

    pub(super) fn dispatch(&mut self, raw: &str) {
        let Some(command) = Command::parse(raw, self.engine.key) else {
            return;
        };
        // The engine can already own a live selection when the panel loads.
        // No command may replace it before this page has accepted the snapshot.
        if self.restoring.is_some() && !matches!(command, Command::Ready { ready: true }) {
            return;
        }
        match command {
            Command::Card(card) => target_card::save(&self.engine, &self.current, &card),
            Command::Ready { ready: true } => self.ready(),
            Command::GuideSite { url } => {
                if GUIDE_SITES.contains(&url.as_str()) && !open_url(&url) {
                    ui(
                        &self.panel,
                        "$('feedback').textContent='无法打开浏览器，请右键复制平台链接。'",
                    );
                }
            }
            Command::Language { locale } => self.language(locale),
            Command::Boss { boss } => self.boss.command(&self.panel, boss),
            Command::Update { update } => self.check_updates(update),
            Command::Library(action) => self.library(action),
            Command::OpenReports {
                open_scene_reports: true,
            } => self.open_reports(),
            Command::OpenLog { open_log_directory: true } => {
                let ready = self.diagnostics.flush().is_ok();
                let opened = self.diagnostics.directory().is_some_and(|path| {
                    path.is_dir() && open_url(&path.to_string_lossy())
                });
                if !ready || !opened {
                    self.settings(Some("无法更新或打开日志目录，请检查路径和写入权限。".into()));
                }
            }
            Command::Privacy { open_privacy: true } => {
                if let Some(notice) = crate::quality::notice() {
                    if !open_url(&notice.privacy) {
                        self.settings(Some("无法打开隐私说明".into()));
                    }
                }
            }
            Command::Preference(change) => {
                let withdrawing = matches!(change, command::Preference::QualitySharing(false));
                let granting = matches!(change, command::Preference::QualitySharing(true));
                if withdrawing {
                    self.quality.configure(diagnostics_settings::Sharing::Declined);
                }
                let error = self.diagnostics.update(&json!(change));
                if (granting && error.is_none())
                    || !matches!(self.diagnostics.sharing(), diagnostics_settings::Sharing::Accepted(_))
                {
                    self.quality.configure(self.diagnostics.sharing());
                }
                self.settings(error);
            }
            Command::Restore { restore: true, .. } => self.restore(),
            Command::Paste { paste_guide: true } => match guide_import::clipboard_text() {
                Some(text) => ui(&self.panel, &format!("pasteGuide({})", json!(text))),
                None => ui(
                    &self.panel,
                    "feedback('没有可用的文本，请复制攻略链接或编号后重试。',false,true)",
                ),
            },
            Command::Cancel {
                cancel_import: true,
            } => self.cancel_import(),
            Command::Refresh { refresh: true, .. } => self.refresh(),
            Command::Import {
                import,
                online,
                article,
            } => self.import(&import, online, article),
            Command::Offer(choice) => self.choose(choice),
            Command::Core {
                core_affix,
                checked,
                bd,
                ..
            } => self.edit_core(&bd, &core_affix, checked),
            Command::Variant { variant, .. } => self.choose_variant(variant),
            // A false flag is never an action.
            Command::Ready { .. }
            | Command::OpenReports { .. }
            | Command::OpenLog { .. }
            | Command::Privacy { .. }
            | Command::Restore { .. }
            | Command::Paste { .. }
            | Command::Cancel { .. }
            | Command::Refresh { .. } => {}
        }
    }

    fn ready(&mut self) {
        self.boss.command(&self.panel, world_boss::Command::Ready);
        self.check_updates(Update::Check);
        ui(&self.panel, panel_art::CATALOGS);
        let english = fs::read_to_string(self.engine.home.join("game-language.txt"))
            .is_ok_and(|s| s == "enUS");
        ui(
            &self.panel,
            &format!(
                "loadLanguagePack('{}',{english})",
                STANDARD.encode(include_bytes!("../../../data/import-enUS.json.gz"))
            ),
        );
        self.settings(None);
        let root = &self.engine.root;
        if root.join("approved").is_file() && update::installation(root) != *root {
            let _ = fs::write(root.join("ready"), []);
        }
        // Restore from disk before handling a command-line import. No online
        // revision lookup is implied by a cached guide or a prior selection.
        if let Some(restored) = self.restoring.take() {
            match restored {
                Ok(Some(build)) => self.current = build,
                Ok(None) => {}
                Err(e) => self.error(e),
            }
        }
        if let Some(index) = self.engine.saved_variant.filter(|_| !self.current.is_null()) {
            show(&self.panel, &self.engine, &self.current, index, true);
            self.last_text.clear();
        } else {
            show_shelf(&self.panel, &self.engine.home, None);
        }
        if let Some(input) = self.startup_import.take() {
            let _ = self
                .proxy
                .send_event(Action::Panel(json!({"import":input}).to_string()));
        }
    }

    fn language(&self, locale: Locale) {
        let tag = match locale {
            Locale::English => "enUS",
            Locale::Chinese => "zhCN",
        };
        if atomic_bytes(&self.engine.home.join("game-language.txt"), tag.as_bytes()).is_err() {
            message(&self.panel, "语言设置未能保存，本次选择仍有效。", false);
        }
    }

    fn settings(&self, error: Option<String>) {
        ui(
            &self.panel,
            &format!(
                "diagnosticsSettings({})",
                self.diagnostics.panel_state(error)
            ),
        );
    }

    fn open_reports(&self) {
        let dir = self.engine.home.join(diagnostics_settings::SNAPSHOTS);
        if fs::create_dir_all(&dir).is_err() || !open_url(&dir.to_string_lossy()) {
            self.settings(Some("无法打开诊断目录".into()));
        }
    }

    fn check_updates(&mut self, update: Update) {
        if !update::configured() {
            ui(&self.panel, "updateStatus({state:'disabled'})");
        } else if !self.updating {
            self.updating = true;
            self.quality.begin_update();
            update::start(
                self.engine.root.clone(),
                self.engine.home.clone(),
                matches!(update, Update::Install),
                self.proxy.clone(),
            );
        }
    }

    /// The event loop may exit only after the updater has its approval file.
    pub(super) fn update_status(&mut self, status: Value) -> bool {
        let state = status["state"].as_str().unwrap_or("error");
        self.quality.update(state, status["offline"] == true);
        if matches!(state, "current" | "available" | "error" | "restart") {
            let level = if state == "error" { Level::Warn } else { Level::Info };
            self.diagnostics.record(level, "desktop_update", state);
        }
        self.updating = matches!(state, "progress" | "restart");
        if state != "restart" {
            ui(&self.panel, &format!("updateStatus({status})"));
            return false;
        }
        let id = status["message"].as_str().unwrap_or("");
        if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            let approved = update::installation(&self.engine.root)
                .join(".honghud-updates")
                .join(id)
                .join("approved");
            if fs::write(approved, []).is_ok() {
                self.shutdown("Desktop closed for update");
                return true;
            }
        }
        self.updating = false;
        ui(
            &self.panel,
            "updateStatus({state:'error',message:'安装目录不可写'})",
        );
        false
    }

    pub(super) fn poll(&mut self) {
        if self.restoring.is_some() {
            return;
        }
        self.purge_removed();
        self.boss.tick(&self.panel);
        if let Some(e) = self.engine.start_error.take() {
            self.quality.overlay_error();
            self.diagnostics
                .record(Level::Error, "desktop_overlay_start_failed", &e);
            ui(
                &self.panel,
                &format!("stopped({})", json!(format!("识别引擎启动失败（{e}）"))),
            );
        }
        if let Some(e) = self.engine.cache_error.take() {
            self.diagnostics
                .record(Level::Error, "desktop_variant_save_failed", &e);
            message(
                &self.panel,
                "配装已生效，但未能保存到本机。请检查存储空间和写入权限。",
                false,
            );
        }
        self.check_import_timeout();
        self.poll_selection();
        self.quality.poll();
    }

    fn error(&mut self, error: impl std::fmt::Display) {
        build_error(&mut self.diagnostics, &self.panel, error);
    }
}
