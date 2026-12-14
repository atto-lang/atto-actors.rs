#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Identity {
  pub id: String,
  pub generation: u64,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State { Running, Suspended, Closing, Retired }
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
  pub tenant: String,
  pub identity: Identity,
  pub supervisor: Option<Identity>,
  pub state: State,
  pub mailbox_depth: u64,
  pub heap_bytes: u64,
  pub code_version: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
  pub schema: String,
  pub instance: String,
  pub sequence: u64,
  pub actors: Vec<Actor>,
}
#[derive(Debug, Serialize)]
pub struct Report<'a> {
  pub schema: &'static str,
  pub evidence: &'static str,
  pub instance: &'a str,
  pub sequence: u64,
  pub tenant: &'a str,
  pub actor_count: usize,
  pub heap_bytes: u64,
  pub mailbox_depth: u64,
  pub actors: Vec<&'a Actor>,
}
fn valid(s: &str) -> bool {
  !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
impl Snapshot {
  pub fn parse(bytes: &[u8]) -> Result<Self, String> {
    if bytes.len() > MAX_BYTES { return Err("snapshot exceeds byte budget".into()); }
    let s: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    s.validate()?;
    Ok(s)
  }
  pub fn validate(&self) -> Result<(), String> {
    if self.schema != "atto.actors.snapshot.v1" || !valid(&self.instance) || self.actors.len() > 10_000 {
      return Err("invalid header or actor budget".into());
    }
    let mut index = BTreeMap::new();
    let mut active = BTreeSet::new();
    for a in &self.actors {
      if !valid(&a.tenant) || !valid(&a.identity.id) || a.identity.generation == 0 || !valid(&a.code_version) {
        return Err("invalid identity".into());
      }
      if index.insert((&a.tenant, &a.identity), a).is_some() { return Err("duplicate incarnation".into()); }
      if a.state != State::Retired && !active.insert((&a.tenant, &a.identity.id)) {
        return Err("multiple live generations".into());
      }
      if a.state == State::Retired && (a.heap_bytes != 0 || a.mailbox_depth != 0) {
        return Err("retired actor retains resources".into());
      }
    }
    for a in &self.actors {
      if let Some(parent) = &a.supervisor {
        let p = index.get(&(&a.tenant, parent)).ok_or("missing same-tenant supervisor")?;
        if a.state != State::Retired && p.state == State::Retired { return Err("retired supervisor".into()); }
      }
    }
    let mut done = BTreeSet::new();
    for a in &self.actors {
      let mut path = BTreeSet::new();
      let mut cursor = Some(&a.identity);
      while let Some(id) = cursor {
        let key = (&a.tenant, id);
        if done.contains(&key) { break; }
        if !path.insert(key) { return Err("supervision cycle".into()); }
        cursor = index.get(&key).ok_or("missing actor")?.supervisor.as_ref();
      }
      done.extend(path);
    }
    Ok(())
  }
  pub fn report<'a>(&'a self, tenant: &'a str, id: Option<&str>) -> Result<Report<'a>, String> {
    self.validate()?;
    if !valid(tenant) || id.is_some_and(|v| !valid(v)) { return Err("invalid selector".into()); }
    let mut actors: Vec<_> = self.actors.iter().filter(|a| a.tenant == tenant && id.map_or(true, |v| a.identity.id == v)).collect();
    if actors.is_empty() { return Err("no matching actors in tenant".into()); }
    actors.sort_by(|a,b| a.identity.cmp(&b.identity));
    let heap_bytes = actors.iter().try_fold(0u64, |n,a| n.checked_add(a.heap_bytes)).ok_or("heap total overflow")?;
    let mailbox_depth = actors.iter().try_fold(0u64, |n,a| n.checked_add(a.mailbox_depth)).ok_or("mailbox total overflow")?;
    Ok(Report { schema: "atto.actors.report.v1", evidence: "offline_snapshot_unverified", instance: &self.instance, sequence: self.sequence, tenant, actor_count: actors.len(), heap_bytes, mailbox_depth, actors })
  }
}
