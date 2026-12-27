//! Per-character pointers to complete local shelf entries, never copies of builds.
use super::{atomic_bytes, build_cache, shelf};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    name: String,
    class: String,
    realm: String,
}
#[derive(PartialEq, Eq, Serialize, Deserialize)]
struct Binding {
    hero: Identity,
    bd: String,
    source: Value,
    variant: usize,
    variant_name: String,
    variant_digest: [u8; 32],
}
const FILE: &str = "character-guides.json";
fn read(home: &Path) -> io::Result<Vec<Binding>> {
    match fs::read(home.join(FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}
impl Binding {
    fn new(hero: &Identity, b: &Value, i: usize) -> Option<Self> {
        if b["class"] != hero.class || !build_cache::complete(b) {
            return None;
        }
        let src = &b["source"];
        // A variant index is meaningful only in the same source revision.
        if src["revision"].is_null() {
            return None;
        }
        Some(Self {
            hero: hero.clone(),
            bd: b["bd"].as_str()?.into(),
            source: json!([
                src["platform"],
                src["revision"],
                src["season"],
                src["channel"]
            ]),
            variant: i,
            variant_name: b["variants"][i]["name"].as_str()?.into(),
            // Some guides contain two equally named variants even in one revision.
            variant_digest: Sha256::digest(serde_json::to_vec(&b["variants"][i]).ok()?).into(),
        })
    }
    fn open(&self, home: &Path) -> Option<(Value, usize)> {
        let (b, _) = shelf::open(home, &self.bd)?;
        (Self::new(&self.hero, &b, self.variant)? == *self).then_some((b, self.variant))
    }
    fn save(self, home: &Path) -> io::Result<()> {
        if self.open(home).is_none() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut rows = read(home)?;
        rows.retain(|r| r.hero != self.hero);
        rows.push(self);
        atomic_bytes(&home.join(FILE), &serde_json::to_vec(&rows)?)
    }
}
#[derive(Default)]
pub(super) struct Memory {
    visit: Option<(u64, Identity)>,
    saved: Option<(u64, usize)>,
    // A background window may offer an explicit link to the last confirmed
    // character. It must never switch guides or save automatically.
    last: Option<Value>,
}
impl Memory {
    pub(super) fn link(&self, home: &Path, visit: u64, b: &Value, i: usize) -> io::Result<()> {
        let hero = self
            .last
            .as_ref()
            .filter(|h| h["visit"] == visit)
            .ok_or(io::ErrorKind::InvalidInput)?;
        Binding::new(&serde_json::from_value(hero.clone())?, b, i)
            .ok_or(io::ErrorKind::InvalidInput)?
            .save(home)
    }
    pub(super) fn update(
        &mut self,
        home: &Path,
        status: &Value,
        current: &Value,
        busy: bool,
    ) -> io::Result<Option<(Value, usize)>> {
        let h = &status["hero"];
        if status["state"] == "waiting_game" && status["error"].is_null() && h.is_null() {
            self.last = status
                .get("previous_hero")
                .filter(|h| h["confirmed"] == true)
                .cloned();
            return Ok(None);
        }
        if h["confirmed"] != true
            || h["class"] != status["game_class"]
            || !status["error"].is_null()
        {
            self.last = None;
            return Ok(None);
        }
        let (Some(visit), Some(rev), Some(i)) = (
            h["visit"].as_u64(),
            status["revision"].as_u64(),
            status["variant"].as_u64(),
        ) else {
            return Ok(None);
        };
        let hero: Identity = serde_json::from_value(h.clone())?;
        if hero.name.is_empty() || hero.realm.is_empty() || hero.class.is_empty() {
            return Ok(None);
        }
        self.last = Some(h.clone());
        let selected = (rev, i as usize);
        let key = (visit, hero.clone());
        if self.visit.as_ref() != Some(&key) {
            self.visit = Some(key);
            self.saved = Some(selected);
            // Never override a user's pending import or confirmation dialog.
            if busy {
                return Ok(None);
            }
            let rows = read(home)?;
            let mut matches = rows.iter().filter(|r| r.hero == hero);
            if let Some(row) = matches.next() {
                if matches.next().is_some() {
                    return Ok(None);
                }
                let Some((b, index)) = row.open(home) else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                if b["bd"] == current["bd"]
                    && b["source"]["platform"] == current["source"]["platform"]
                {
                    if !build_cache::complete(current)
                        || index == selected.1
                        || b["variants"] != current["variants"]
                    {
                        return Ok(None);
                    }
                }
                return Ok(Some((b, index)));
            }
        } else if self.saved == Some(selected) || busy {
            return Ok(None);
        }
        self.saved = Some(selected);
        if let Some(binding) = Binding::new(&hero, current, selected.1) {
            binding.save(home)?;
        }
        Ok(None)
    }
}
