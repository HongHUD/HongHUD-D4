//! Only successful selection writes may replace the guide shown in the panel.
use super::PanelHost;
use crate::{atomic, build_cache, hero_guides, message, shelf, show, ui, Level, Result};
use serde_json::{json, Value};

impl PanelHost {
    pub(super) fn activate_saved(&mut self, build: Value, variant: usize) {
        if let Err(error) = self.activate(build, variant, true) {
            self.error(error);
        }
    }

    pub(super) fn activate(&mut self, build: Value, variant: usize, cached: bool) -> Result<()> {
        self.engine.select(&build, variant, true)?;
        self.last_text.clear();
        if !cached {
            ui(&self.panel, &format!("updateBadge({},false)", build["bd"]));
        }
        show(&self.panel, &self.engine, &build, variant, cached);
        self.current = build;
        Ok(())
    }

    pub(super) fn restore(&mut self) {
        if build_cache::complete(&self.current) || self.imports.busy() {
            return;
        }
        if let Some((build, variant)) = build_cache::restore(&self.engine.home, &self.current) {
            self.activate_saved(build, variant);
        } else {
            message(&self.panel, "完整缓存已不可用，当前配装保持不变。", false);
        }
    }

    pub(super) fn edit_core(&mut self, id: &str, name: &str, checked: bool) {
        if self.current["bd"] != id {
            return;
        }
        let mut keys: Vec<String> =
            serde_json::from_value(self.current["coreAffixes"].clone()).unwrap_or_default();
        keys.retain(|key| key != name);
        if checked {
            keys.push(name.to_owned());
        }
        let mut updated = self.current.clone();
        updated["coreAffixes"] = json!(keys);
        let variant = self.engine.saved_variant.unwrap_or(0);
        let path = shelf::core_path(&self.engine.home, id);
        match self.engine.select(&updated, variant, false) {
            Ok(()) => {
                self.current = updated;
                if let Err(e) = path.and_then(|p| atomic(&p, &self.current["coreAffixes"])) {
                    self.error(e);
                }
            }
            Err(e) => self.error(e),
        }
        // On failure acknowledge the still active selection so controls reset.
        ui(
            &self.panel,
            &format!(
                "coreUpdated({}, {});cacheTargetCards({})",
                self.current["bd"],
                self.current
                    .get("coreAffixes")
                    .cloned()
                    .unwrap_or(json!([])),
                self.engine.revision
            ),
        );
    }

    pub(super) fn link_hero(&self, variant: usize, visit: u64) {
        if self.engine.saved_variant != Some(variant) {
            return;
        }
        let ok = self
            .heroes
            .link(&self.engine.home, visit, &self.current, variant)
            .is_ok();
        ui(
            &self.panel,
            &format!(
                "heroNotice({})",
                json!(if ok {
                    "已记住攻略和方案"
                } else {
                    "未保存，请重新确认角色或攻略"
                })
            ),
        );
    }

    pub(super) fn choose_variant(&mut self, variant: usize) {
        match self.engine.select(&self.current, variant, false) {
            Ok(()) => {
                self.last_text.clear();
                ui(
                    &self.panel,
                    &format!(
                        "selected({variant}); connecting();cacheTargetCards({})",
                        self.engine.revision
                    ),
                );
            }
            Err(e) => {
                self.diagnostics
                    .record(Level::Error, "desktop_build_sync_failed", &e);
                ui(&self.panel, &format!("stopped({})", json!(e.to_string())));
            }
        }
    }

    pub(super) fn poll_selection(&mut self) {
        if let Ok(Some(exit)) = self.engine.poll_exit() {
            self.heroes = hero_guides::Memory::default();
            self.diagnostics
                .record(Level::Warn, "desktop_overlay_stopped", exit);
            ui(
                &self.panel,
                &format!("stopped({})", json!(format!("识别引擎已退出（{exit}）"))),
            );
        }
        if !self.engine.running() {
            return;
        }
        let Some(status) = self.engine.read_status(&self.current) else {
            return;
        };
        let busy = self.imports.busy() || self.updating;
        match self
            .heroes
            .update(&self.engine.home, &status, &self.current, busy)
        {
            Ok(Some((build, variant))) => match self.activate(build, variant, true) {
                Ok(()) => return,
                Err(e) => self.error(e),
            },
            Err(_) => ui(
                &self.panel,
                "heroNotice('角色攻略记录不可用，请选择完整攻略后重新关联。')",
            ),
            Ok(None) => {}
        }
        let js = format!("runtime({status})");
        if js != self.last_text {
            ui(&self.panel, &js);
            self.last_text = js;
        }
    }
}
