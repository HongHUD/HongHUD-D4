//! WebView command routing and lifetime of the desktop application state.
mod command;
mod imports;
mod library;
mod selection;
#[cfg(test)]
mod tests;

use self::{
    command::{Command, Locale},
    imports::Imports,
};
use crate::{
    atomic_bytes, build_error, diagnostics_settings, engine::Startup, guide_import, message,
    open_url, panel_art, show, show_shelf, target_card, ui, update, world_boss, Action, Diagnostics,
    Engine, Level, GUIDE_SITES, STANDARD,
};
use base64::Engine as _;
use crate::update::Request as Update;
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
    offered_version: Option<String>,
    automatic_check: bool,
    switch_requested: bool,
    save_warning_shown: bool,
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
        let quality = crate::quality::Reporter::new(&engine.home);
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
            offered_version: None,
            automatic_check: false,
            switch_requested: false,
            save_warning_shown: false,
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
        self.stop_overlay();
        self.closed(reason, started);
    }

    fn stop_overlay(&mut self) {
        // The tray can change a variant before the first panel-ready event
        // or between the last status poll and close/update.
        let current = match &self.restoring {
            Some(Ok(Some(guide))) => guide,
            _ => &self.current,
        };
        if let Some((owner, sample)) = self.engine.shutdown(current) {
            self.quality.observe(owner, sample);
        }
        if let Some(error) = &self.engine.cache_error {
            self.diagnostics.record(Level::Error, "desktop_variant_save_failed", error);
        }
    }

    fn closed(&mut self, reason: &str, started: Instant) {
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
            Command::Tab { usage_tab, .. } => {
                if !self.current.is_null() { self.quality.action(usage_tab.counter()); }
            }
            Command::Language { locale } => self.language(locale),
            Command::Boss { boss } => self.boss.command(&self.panel, boss),
            Command::Update(update) => self.check_updates(update),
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
                let enabling = matches!(change, command::Preference::QualitySharing(true));
                if withdrawing {
                    self.quality.configure(diagnostics_settings::Sharing::Declined);
                }
                let error = self.diagnostics.update(&json!(change));
                if (enabling && error.is_none())
                    || !matches!(self.diagnostics.sharing(), diagnostics_settings::Sharing::Enabled(_))
                {
                    self.quality.configure(self.diagnostics.sharing());
                }
                if enabling && error.is_none() && !self.current.is_null() {
                    self.quality.guide(&self.current, true);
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

    pub(super) fn panel_loaded(&self) -> bool {
        self.restoring.is_none()
    }

    fn ready(&mut self) {
        // A failed startup must not switch on reporting before the panel loads.
        let mut settings_error = None;
        if self.restoring.is_some() {
            if let Err(error) = self.diagnostics.start_quality() {
                settings_error = Some(format!("联网质量统计未开启，无法保存设置（{error}）"));
            }
            self.quality.configure(self.diagnostics.sharing());
        }
        self.boss.command(&self.panel, world_boss::Command::Ready);
        if update::configured() {
            self.version_settings(None);
            if self.updating {
                // A reloaded panel must not reclassify an install or rollback
                // as an automatic check and suppress its restart message.
                self.show_update_progress(if self.automatic_check { "manifest" } else { "prepare" });
            } else if let Some(code) = update::last_failure(&self.engine.root, &self.engine.home) {
                self.update_status(json!({"state":"error","stage":"restart","offline":true,"code":code}));
            } else if !update::pinned(&self.engine.root, &self.engine.home) && !update::activating(&self.engine.root) {
                self.automatic_check = true;
                self.check_updates(Update::Check {});
            }
        } else {
            ui(&self.panel, "updateStatus({state:'disabled'})");
        }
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
        self.settings(settings_error);
        // Restore from disk before handling a command-line import. No online
        // revision lookup is implied by a cached guide or a prior selection.
        if let Some(restored) = self.restoring.take() {
            match restored {
                Ok(Some(build)) => {
                    self.quality.action("initial_existing");
                    self.quality.guide(&build, true);
                    self.current = build;
                }
                Ok(None) => self.quality.action("initial_empty"),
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

    fn version_settings(&self, pin: Option<Result<(), &'static str>>) {
        let mut data = update::preferences(&self.engine.root, &self.engine.home);
        data["checking"] = json!(self.automatic_check);
        // A pin acknowledgement is not a terminal update event. Send the
        // effective preference, any error and the ongoing check together.
        if let Some(result) = pin {
            data["stage"] = json!("pin");
            if let Err(code) = result {
                data["code"] = json!(code);
            }
        }
        ui(&self.panel, &format!("updateStatus({data})"));
    }

    fn show_update_progress(&self, stage: &str) {
        let data = json!({"state":"progress", "stage":stage, "checking":self.automatic_check});
        ui(&self.panel, &format!("updateStatus({data})"));
    }

    fn check_updates(&mut self, update: Update) {
        if !update::configured() {
            ui(&self.panel, "updateStatus({state:'disabled'})");
            return;
        }
        if let Update::Pin { fixed } = update {
            let saved = if self.updating && !self.automatic_check {
                Err("busy")
            } else {
                update::pin(&self.engine.root, &self.engine.home, fixed).map_err(|_| "write")
            };
            self.version_settings(Some(saved));
            return;
        }
        if !self.updating {
            let root = &self.engine.root;
            let home = &self.engine.home;
            if self.imports.busy() && !matches!(update, Update::Check {}) {
                self.update_status(json!({"state":"error","code":"importing","offline":true}));
                return;
            }
            match &update {
                Update::Install { version } if self.offered_version.as_ref() != Some(version)
                    || update::pinned(root, home) =>
                {
                    self.version_settings(None);
                    self.update_status(json!({"state":"error","code":"version"}));
                    return;
                }
                Update::Rollback { version, data } => {
                    let info = update::preferences(root, home);
                    let previous = &info["previous"];
                    if previous["version"] != version.as_str()
                        || (*data && previous["backupBytes"].as_u64().unwrap_or(0) == 0)
                    {
                        self.version_settings(None);
                        self.update_status(json!({"state":"error","code":"previous"}));
                        return;
                    }
                }
                _ => {}
            }
            // Keep the confirmed offer across a failed transfer. Each retry
            // fetches a fresh signed manifest and must still match that offer.
            if !matches!(update, Update::Install { .. }) {
                self.offered_version = None;
            }
            let stage = match update {
                Update::Check {} => "manifest",
                Update::Rollback { .. } => "rollback",
                _ => "prepare",
            };
            // Arm only after matching the offered version or local checkpoint.
            self.switch_requested = matches!(update, Update::Install { .. } | Update::Rollback { .. });
            self.show_update_progress(stage);
            self.updating = true;
            if !matches!(update, Update::Rollback { .. }) {
                self.quality.begin_update(matches!(update, Update::Install { .. }));
            }
            update::start(
                self.engine.root.clone(),
                self.engine.home.clone(),
                update,
                self.proxy.clone(),
            );
        }
    }

    pub(super) fn updater_reply(&mut self, status: Value) -> bool {
        let status = guard_restart(status, self.updating, &mut self.switch_requested);
        self.update_status(status)
    }

    /// The event loop may exit only after the updater has its approval file.
    pub(super) fn update_status(&mut self, status: Value) -> bool {
        let state = status["state"].as_str().unwrap_or("error");
        if state != "restart" { self.quality.update(&status); }
        if matches!(state, "current" | "available" | "error" | "restart") {
            let level = if state == "error" { Level::Warn } else { Level::Info };
            self.diagnostics.record(level, "desktop_update", state);
        }
        self.updating = matches!(state, "progress" | "restart");
        if self.automatic_check {
            if !self.updating { self.automatic_check = false; }
            if update::pinned(&self.engine.root, &self.engine.home) {
                self.version_settings(None);
                return false;
            }
        }
        if state == "available" {
            self.offered_version = status["message"].as_str().map(str::to_owned);
        } else if state == "current" || status["code"] == "version" && state == "error" {
            self.offered_version = None;
        }
        if state == "error" || status["message"] == "retry" {
            self.diagnostics.record(Level::Warn, "update_transfer", update::diagnostic(&status));
        }
        if state != "restart" {
            ui(&self.panel, &format!("updateStatus({status})"));
            return false;
        }
        let id = status["message"].as_str().unwrap_or("");
        let error = match update::RestartTicket::open(&self.engine.root, id) {
            Ok(ticket) => match self.finish_switch(&ticket) {
                Ok(()) => return true,
                Err(code) => {
                    ticket.cancel();
                    code
                }
            },
            Err(_) => "confirmation",
        };
        self.updating = false;
        self.quality.update(&json!({"state":"error","code":error}));
        self.diagnostics.record(Level::Warn, "desktop_update_cancelled", error);
        ui(&self.panel, &format!("updateStatus({})", json!({"state":"error","code":error})));
        false
    }

    fn finish_switch(&mut self, ticket: &update::RestartTicket) -> Result<(), &'static str> {
        // An import or a tray selection may have arrived during the download.
        if self.imports.busy() { return Err("importing"); }
        self.poll_selection();
        if !self.engine.saved_for_switch(&self.current) { return Err("unsaved"); }
        let running = self.engine.running();
        let started = Instant::now();
        self.stop_overlay();
        // The final tray reply may itself have failed to persist. Approve
        // only after that last write, or keep the existing panel usable.
        let saved = self.engine.saved_for_switch(&self.current);
        if saved && ticket.approve().is_ok() {
            // A confirmed hand-off still says nothing about the future installation.
            self.quality.update(&json!({"state":"restart"}));
            self.closed("Desktop closing for update", started);
            return Ok(());
        }
        if let Some(index) = self.engine.saved_variant.filter(|_| running) {
            self.choose_variant(index);
        }
        Err(if saved { "write" } else { "unsaved" })
    }

    pub(super) fn poll(&mut self) {
        if self.restoring.is_some() {
            return;
        }
        self.purge_removed();
        self.boss.tick(&self.panel);
        if let Some(e) = self.engine.start_error.take() {
            self.quality.overlay_error(true);
            self.diagnostics
                .record(Level::Error, "desktop_overlay_start_failed", &e);
            ui(
                &self.panel,
                &format!("stopped({})", json!(format!("识别引擎启动失败（{e}）"))),
            );
        }
        let failed = self.engine.cache_error.is_some();
        if let Some(e) = self.engine.cache_error.as_ref().filter(|_| !self.save_warning_shown) {
            self.diagnostics
                .record(Level::Error, "desktop_variant_save_failed", e);
            message(
                &self.panel,
                "配装已生效，但未能保存到本机。请检查存储空间和写入权限。",
                false,
            );
        }
        self.save_warning_shown = failed;
        self.check_import_timeout();
        self.poll_selection();
        self.quality.poll();
    }

    fn error(&mut self, error: impl std::fmt::Display) {
        build_error(&mut self.diagnostics, &self.panel, error);
    }
}

// Every terminal result consumes the one-shot approval, including an invalid
// id or a write failure. A check alone must never authorize process exit.
fn guard_restart(status: Value, running: bool, requested: &mut bool) -> Value {
    if status["state"] == "progress" {
        return status;
    }
    let allowed = std::mem::take(requested) && running;
    if status["state"] == "restart" && !allowed {
        return json!({"state":"error", "stage":"restart", "code":"confirmation"});
    }
    status
}

#[test]
fn only_a_running_confirmed_switch_can_request_one_restart() {
    let restart = json!({"state":"restart","message":"0123456789abcdef0123456789abcdef"});
    let mut requested = false;
    assert_eq!(guard_restart(restart.clone(), true, &mut requested)["code"], "confirmation");
    requested = true;
    assert_eq!(guard_restart(restart.clone(), false, &mut requested)["state"], "error");
    assert!(!requested);
    for terminal in ["available", "current", "error", "restart"] {
        requested = true;
        let _ = guard_restart(json!({"state":"progress"}), true, &mut requested);
        assert!(requested);
        let result = guard_restart(json!({"state":terminal}), true, &mut requested);
        assert_eq!(result["state"], terminal);
        assert!(!requested);
        assert_eq!(guard_restart(restart.clone(), true, &mut requested)["state"], "error");
    }
}
