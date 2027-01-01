//! Library operations refer to the exact saved id. Only Open activates a guide.
use super::{
    command::{Library, ShelfAction},
    PanelHost,
};
use crate::{build_cache, open_url, shelf, show_shelf, ui, Source};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

impl PanelHost {
    pub(super) fn saved(&self, id: &str) -> Option<(Value, usize)> {
        if self.current["bd"] == id {
            Some((self.current.clone(), self.engine.saved_variant.unwrap_or(0)))
        } else {
            shelf::open(&self.engine.home, id)
        }
    }

    pub(super) fn library(&mut self, command: Library) {
        let home = &self.engine.home;
        if self.imports.busy() {
            show_shelf(&self.panel, home, Some("请先完成或取消导入。"));
            return;
        }
        let id = command.guide.as_str();
        let starring = matches!(command.action, ShelfAction::Star { on:true });
        let error = match command.action {
            ShelfAction::History {} => match shelf::history(home, id) {
                Ok(rows) => {
                    return ui(
                        &self.panel,
                        &format!("historyList({},{})", json!(id), json!(rows)),
                    )
                }
                Err(_) => Some("无法读取历史版本"),
            },
            ShelfAction::Version { stamp } => return self.preview_version(id, stamp),
            ShelfAction::Source {} => return self.open_source(id, false),
            ShelfAction::Article {} => return self.open_source(id, true),
            ShelfAction::Note { text } => {
                shelf::note(home, id, &text).err().map(|_| "备注保存失败")
            }
            ShelfAction::Undo {} => {
                if !self.removed.iter().any(|(key, _)| key == id) {
                    return;
                }
                let result = shelf::undo(home, id);
                if result.is_ok() {
                    self.removed.retain(|(key, _)| key != id);
                }
                result.err().map(|_| "无法撤销，攻略可能已重新导入")
            }
            ShelfAction::Open {} => match shelf::open(home, id) {
                Some((build, index)) => return self.activate_saved(build, index),
                None => Some("此攻略的本机数据已损坏，请重新导入。"),
            },
            ShelfAction::Move { on, anchor, after } => {
                let anchor = anchor.as_deref().map(|key| (key, after));
                shelf::reposition(home, id, on, anchor)
                    .err()
                    .map(|_| "排序未保存，请检查攻略库或重试。")
            }
            ShelfAction::Star { on } => shelf::star(home, id, on)
                .err()
                .map(|_| "收藏状态未保存，请检查写入权限。"),
            ShelfAction::Forget {} => {
                if self.current["bd"] == id {
                    return;
                }
                let result = shelf::forget(home, id);
                if result.is_ok() {
                    self.removed.retain(|(key, _)| key != id);
                    self.removed.push((id.into(), Instant::now()));
                    ui(&self.panel, &format!("removedGuide({})", json!(id)));
                }
                result.err().map(|_| "无法移除该攻略。")
            }
        };
        if starring && error.is_none() { self.quality.action("library_star"); }
        show_shelf(&self.panel, home, error);
    }

    fn preview_version(&mut self, id: &str, stamp: u64) {
        let home = &self.engine.home;
        let Some((build, index)) = shelf::version(home, id, stamp) else {
            show_shelf(&self.panel, home, Some("历史版本已失效"));
            return;
        };
        let Some((old, prev)) = shelf::open(home, id) else {
            return;
        };
        let ticket = self.imports.begin();
        ui(
            &self.panel,
            &format!("previewGuide({ticket},{build},{index},false,true,{old},{prev},true)"),
        );
        self.quality.action("preview_open");
        self.imports.offer(build, false);
    }

    fn open_source(&self, id: &str, article: bool) {
        if !build_cache::valid_id(id) {
            return;
        }
        let link = self.saved(id).and_then(|(b, i)| {
            if article {
                Source::article_url(&b["source"]["articleUrl"])
            } else {
                Source::saved(&b).ok().map(|s| s.link(&b, i))
            }
        });
        if !link.is_some_and(|url| open_url(url.as_str())) {
            show_shelf(
                &self.panel,
                &self.engine.home,
                Some("无法打开原攻略，请复制链接。"),
            );
        }
    }

    pub(super) fn purge_removed(&mut self) {
        self.removed.retain(|(id, at)| {
            if at.elapsed() < Duration::from_secs(12) {
                return true;
            }
            let _ = shelf::purge_removed(&self.engine.home, id);
            false
        });
    }
}
