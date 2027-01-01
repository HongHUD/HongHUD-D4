//! A request owns its verification view. Finishing, cancelling or superseding
//! that request releases the view and makes its late replies harmless.
use super::{command::OfferChoice, PanelHost};
use crate::{
    build_cache::{self, Request},
    guide_import, message, shelf, show_shelf, source_view, ui, Level, Result, Source,
};
use serde_json::{json, Value};
use crate::quality::ImportOutcome;
use std::time::{Duration, Instant};
use wry::WebView;

struct Pending<V> {
    site: Source,
    request: Request,
    started: Instant,
    _view: V,
}

struct Offer {
    build: Value,
    cached: bool,
}

enum Step<V> {
    Loading(Box<Pending<V>>),
    Offered(Offer),
}

pub(super) struct Imports<V = WebView> {
    ticket: u64,
    step: Option<Step<V>>,
}

impl<V> Default for Imports<V> {
    fn default() -> Self {
        Self {
            ticket: 0,
            step: None,
        }
    }
}

impl<V> Imports<V> {
    pub(super) fn busy(&self) -> bool {
        self.step.is_some()
    }

    pub(super) fn begin(&mut self) -> u64 {
        self.step = None;
        self.ticket += 1;
        self.ticket
    }

    fn loading(&self, ticket: u64) -> Option<&Pending<V>> {
        match &self.step {
            Some(Step::Loading(pending)) if ticket == self.ticket => Some(pending),
            _ => None,
        }
    }

    fn response(&mut self, ticket: u64) -> Option<(Source, Request)> {
        self.loading(ticket)?;
        let Step::Loading(pending) = self.step.take()? else {
            return None;
        };
        Some((pending.site, pending.request))
    }

    pub(super) fn offer(&mut self, build: Value, cached: bool) {
        self.step = Some(Step::Offered(Offer { build, cached }));
    }

    fn take_offer(&mut self, choice: &OfferChoice) -> Option<Offer> {
        if choice.offer_ticket != self.ticket {
            return None;
        }
        let Some(Step::Offered(offer)) = &self.step else {
            return None;
        };
        if choice
            .choose_index
            .is_some_and(|i| offer.build["variants"].get(i).is_none())
        {
            return None;
        }
        let Step::Offered(offer) = self.step.take()? else {
            return None;
        };
        Some(offer)
    }
}

impl PanelHost {
    pub(super) fn cancel_import(&mut self) {
        if self.imports.loading(self.imports.ticket)
            .is_some_and(|p| !p.site.article && self.quality.includes(p.started)) {
            self.quality.action("import_cancel");
        }
        self.cancel_pending();
    }

    fn cancel_pending(&mut self) {
        self.verification.set_visible(false);
        self.imports.begin();
    }

    pub(crate) fn close_verification(&mut self) {
        if self.imports.loading(self.imports.ticket).is_some() {
            self.cancel_import();
            message(&self.panel, "已取消网站验证，当前构筑保持不变。", false);
        }
    }

    pub(crate) fn verify(&self, ticket: u64) {
        if let Some(pending) = self.imports.loading(ticket) {
            self.verification.set_title(&format!(
                "网站验证 · {}",
                pending.site.load.host_str().unwrap()
            ));
            self.verification.set_visible(true);
            message(
                &self.panel,
                "请在网站窗口完成验证，验证后将继续读取。",
                true,
            );
        }
    }

    pub(crate) fn progress(&self, ticket: u64, text: &str) {
        if self.imports.loading(ticket).is_some() {
            self.verification.set_visible(false);
            message(&self.panel, text, true);
        }
    }

    pub(super) fn check_import_timeout(&mut self) {
        let Some(pending) = self.imports.loading(self.imports.ticket) else {
            return;
        };
        let limit = if self.verification.is_visible() {
            150
        } else {
            50
        };
        if pending.started.elapsed() > Duration::from_secs(limit) {
            if !pending.site.article {
                self.quality.import(pending.site.label, pending.started, ImportOutcome::Timeout);
            }
            self.cancel_pending();
            self.diagnostics.record(
                Level::Warn,
                "desktop_import_timeout",
                "Build import timed out",
            );
            message(
                &self.panel,
                "读取超时，请检查网络和配装公开状态后重试。",
                false,
            );
        }
    }

    pub(super) fn refresh(&mut self) {
        match Source::saved(&self.current) {
            Ok(site) => self.start_import(site, Request::Refresh, true),
            Err(e) => message(&self.panel, &e.to_string(), false),
        }
    }

    pub(super) fn import(&mut self, input: &str, online: bool, article: Option<String>) {
        let mut site = match Source::parse(input) {
            Ok(site) => site,
            Err(e) => {
                self.quality.action("import_invalid");
                message(&self.panel, &e.to_string(), false);
                return;
            }
        };
        site.referring_page = article.and_then(|url| Source::article_url(&Value::String(url)));
        let request = Request::Link(site.index);
        self.start_import(site, request, online);
    }

    fn start_import(&mut self, site: Source, request: Request, online: bool) {
        self.verification.set_visible(false);
        let ticket = self.imports.begin();
        if !online && !site.article {
            if let Some((build, index)) = self.cached_plan(&site) {
                self.diagnostics.record(Level::Info, "desktop_import_cached", site.label);
                guide_import::preview(&self.panel, ticket, &build, Some(index), true, false);
                self.quality.action("import_cached");
                self.quality.action("preview_open");
                self.imports.offer(build, true);
                return;
            }
        }
        let started = Instant::now();
        match source_view(
            &mut self.context,
            &self.verification,
            self.proxy.clone(),
            ticket,
            &site,
        ) {
            Ok(view) => {
                message(
                    &self.panel,
                    &format!("正在连接 {}，读取公开构筑…", site.label),
                    true,
                );
                self.imports.step = Some(Step::Loading(Box::new(Pending {
                    site,
                    request,
                    started,
                    _view: view,
                })));
            }
            Err(e) => {
                if !site.article { self.quality.import(site.label, started, ImportOutcome::View); }
                self.diagnostics.record(Level::Error, "desktop_import_view_failed", site.label);
                message(&self.panel, &e.to_string(), false);
            }
        }
    }

    fn cached_plan(&self, site: &Source) -> Option<(Value, usize)> {
        let (build, saved) = shelf::open(&self.engine.home, &site.id)?;
        let index = site.resolve(&build).ok()?.unwrap_or(saved);
        (Source::saved(&build).ok()?.label == site.label && build["variants"].get(index).is_some())
            .then_some((build, index))
    }

    pub(crate) fn imported(&mut self, ticket: u64, raw: &str) {
        let Some(started) = self.imports.loading(ticket).map(|p| p.started) else { return };
        let Some((site, request)) = self.imports.response(ticket) else {
            return;
        };
        let label = site.label;
        let article = site.article;
        self.verification.set_visible(false);
        let result = if site.article {
            self.article_links(&site, raw)
        } else {
            self.preview_import(ticket, site, request, raw)
        };
        if !article {
            self.quality.import(label, started, if result.is_ok() { ImportOutcome::Read } else { ImportOutcome::Data });
            if result.is_ok() && self.imports.busy() && self.quality.includes(started) {
                self.quality.action("preview_open");
            }
        }
        if let Err(e) = result {
            self.diagnostics.record(Level::Warn, if article { "desktop_article_failed" } else { "desktop_import_failed" }, label);
            // Provider errors can contain arbitrary account or guide text.
            // Show the explanation locally without copying it into the log.
            message(&self.panel, &e.to_string(), false);
        } else if !article {
            self.diagnostics.record(Level::Info, "desktop_import_read", label);
        }
    }

    fn article_links(&self, site: &Source, raw: &str) -> Result<()> {
        let response: Value = serde_json::from_str(raw)?;
        if let Some(e) = response["error"].as_str() {
            return Err(e.to_owned().into());
        }
        let links: Vec<_> = response["links"]
            .as_array()
            .ok_or("文章内没有构筑")?
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| s.starts_with("https://") && Source::parse(s).is_ok_and(|p| !p.article))
            .take(32)
            .collect();
        if links.is_empty() {
            return Err("文章内没有可识别的构筑".into());
        }
        ui(
            &self.panel,
            &format!(
                "articleLinks({},{})",
                json!(links),
                json!(site.page.as_str())
            ),
        );
        Ok(())
    }

    fn preview_import(
        &mut self,
        ticket: u64,
        site: Source,
        request: Request,
        raw: &str,
    ) -> Result<()> {
        let id = &site.id;
        let mut build = build_cache::imported(&self.engine.home, id, raw)?;
        let saved = Source::saved(&build)?;
        if saved.label != site.label || saved.page != site.page {
            return Err("来源核对失败".into());
        }
        let index = site.resolve(&build)?.or(request.resolve(
            &build,
            &self.current,
            self.engine.saved_variant.unwrap_or(0),
        )?);
        let old = self.saved(id);
        let article = site.referring_page.or_else(|| {
            old.as_ref()
                .and_then(|(prev, _)| Source::article_url(&prev["source"]["articleUrl"]))
        });
        if let Some(url) = article {
            build["source"]["articleUrl"] = json!(url.as_str());
        }
        if let Some((previous, j)) = old {
            let same = shelf::same_content(&previous, &build)
                && previous["source"]["articleUrl"] == build["source"]["articleUrl"];
            ui(
                &self.panel,
                &format!("updateBadge({},{})", json!(id), !same),
            );
            if same
                && site.variant.is_none()
                && matches!(request, Request::Refresh | Request::Link(None))
            {
                ui(&self.panel, "importDone('已检查，攻略内容没有变化')");
                return Ok(());
            }
            let selected = index.or_else(|| guide_import::match_plan(&previous, j, &build));
            ui(
                &self.panel,
                &format!(
                    "previewGuide({ticket},{build},{},false,{},{previous},{j})",
                    json!(selected),
                    !same
                ),
            );
        } else {
            guide_import::preview(&self.panel, ticket, &build, index, false, false);
        }
        self.imports.offer(build, false);
        Ok(())
    }

    pub(super) fn choose(&mut self, choice: OfferChoice) {
        let Some(offer) = self.imports.take_offer(&choice) else {
            return;
        };
        let Some(index) = choice.choose_index else {
            self.quality.action("preview_cancel");
            return ui(&self.panel, "dismissOffer()");
        };
        let outcome = if choice.save_update && !offer.cached && offer.build["bd"] != self.current["bd"] {
            "preview_save"
        } else if choice.favorite_only { "preview_star" } else { "preview_apply" };
        if let Err(error) = self.accept(&offer, index, &choice) {
            self.quality.action("preview_error");
            // Keep the original ticket so the user can retry or cancel.
            self.imports.step = Some(Step::Offered(offer));
            ui(
                &self.panel,
                &format!("offerError({})", json!(error.to_string())),
            );
        } else {
            self.quality.action(outcome);
        }
    }

    fn accept(&mut self, offer: &Offer, index: usize, choice: &OfferChoice) -> Result<()> {
        let home = &self.engine.home;
        let Offer { build, cached } = offer;
        if choice.save_update && !*cached && build["bd"] != self.current["bd"] {
            guide_import::save_update(home, build, index)?;
            show_shelf(&self.panel, home, None);
            ui(
                &self.panel,
                &format!(
                    "updateBadge({},false);importDone('已保存到攻略库，当前配装保持不变')",
                    build["bd"]
                ),
            );
        } else if choice.favorite_only {
            let note = guide_import::favorite(home, build, index, *cached)?;
            show_shelf(&self.panel, home, None);
            ui(&self.panel, &format!("importDone({})", json!(note)));
        } else if *cached && self.current == *build && self.engine.saved_variant == Some(index) {
            ui(&self.panel, "importDone('当前已在使用这套方案')");
        } else {
            self.activate(build.clone(), index, *cached)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_current_import_ticket_can_complete_once() {
        let mut state = Imports::default();
        let ticket = state.begin();
        state.step = Some(Step::Loading(Box::new(Pending {
            site: Source::parse("Ab").unwrap(),
            request: Request::Refresh,
            started: Instant::now(),
            _view: (),
        })));
        assert!(state.response(ticket + 1).is_none());
        assert_eq!(state.response(ticket).unwrap().0.id, "Ab");
        assert!(state.response(ticket).is_none());
    }

    #[test]
    fn cancellation_and_failed_choices_cannot_activate_other_offers() {
        let mut state = Imports::<()>::default();
        let old = state.begin();
        state.offer(json!({"bd":"Ab","variants":[{}]}), true);
        let ticket = state.begin();
        state.offer(json!({"bd":"aB","variants":[{}]}), false);
        let choice = |offer_ticket, index| OfferChoice {
            offer_ticket,
            choose_index: Some(index),
            save_update: false,
            favorite_only: false,
        };
        assert!(state.response(ticket).is_none());
        assert!(state.take_offer(&choice(old, 0)).is_none());
        assert!(state.take_offer(&choice(ticket, 1)).is_none());
        assert_eq!(
            state.take_offer(&choice(ticket, 0)).unwrap().build["bd"],
            "aB"
        );
        assert!(!state.busy());
    }
}
