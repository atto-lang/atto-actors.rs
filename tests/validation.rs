//! Integration tests for snapshot admission, validation, and reporting.
//!
//! Complements `tests/domain.rs` (which covers the happy path and a few
//! denials) by exercising the budget gates, `deny_unknown_fields`, identity
//! rules, supervision-graph rules, and report selection/ordering.

use atto_actors_core::{Actor, Identity, Snapshot, State, MAX_BYTES};

fn sample() -> Snapshot {
  Snapshot::parse(include_bytes!("../examples/snapshot.json")).unwrap()
}

fn actor(tenant: &str, id: &str, generation: u64, supervisor: Option<(&str, u64)>) -> Actor {
  Actor {
    tenant: tenant.into(),
    identity: Identity { id: id.into(), generation },
    supervisor: supervisor.map(|(s, g)| Identity { id: s.into(), generation: g }),
    state: State::Running,
    mailbox_depth: 0,
    heap_bytes: 0,
    code_version: "v1".into(),
  }
}

fn snapshot(actors: Vec<Actor>) -> Snapshot {
  Snapshot {
    schema: "atto.actors.snapshot.v1".into(),
    instance: "local".into(),
    sequence: 1,
    actors,
  }
}

fn base_json() -> serde_json::Value {
  serde_json::from_slice(include_bytes!("../examples/snapshot.json")).unwrap()
}

#[test]
fn parse_enforces_byte_budget() {
  let json = serde_json::to_vec(&base_json()).unwrap();
  // Whitespace outside the JSON document still counts against the budget.
  let mut oversized = json.clone();
  oversized.extend(std::iter::repeat(b' ').take(MAX_BYTES - json.len() + 1));
  assert_eq!(Snapshot::parse(&oversized).unwrap_err(), "snapshot exceeds byte budget");

  let mut at_limit = json.clone();
  at_limit.extend(std::iter::repeat(b' ').take(MAX_BYTES - json.len()));
  assert!(Snapshot::parse(&at_limit).is_ok());
}

#[test]
fn parse_rejects_malformed_json_and_unknown_fields() {
  assert!(Snapshot::parse(b"{").is_err());
  assert!(Snapshot::parse(b"[]").is_err());

  let mut json = base_json();
  json["extra"] = serde_json::json!(1);
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err());

  let mut json = base_json();
  json["actors"][0]["surprise"] = serde_json::json!(true);
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err());

  let mut json = base_json();
  json["actors"][0]["identity"]["epoch"] = serde_json::json!(1);
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[test]
fn parse_rejects_bad_schema_instance_and_state() {
  let mut json = base_json();
  json["schema"] = serde_json::json!("atto.actors.snapshot.v2");
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err());

  for instance in ["", "local ", "with/slash", &"x".repeat(129)] {
    let mut json = base_json();
    json["instance"] = serde_json::json!(instance);
    assert!(
      Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err(),
      "instance {instance:?} should be rejected"
    );
  }
  // 128 characters is the boundary and is accepted.
  let mut json = base_json();
  json["instance"] = serde_json::json!("x".repeat(128));
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_ok());

  let mut json = base_json();
  json["actors"][0]["state"] = serde_json::json!("paused");
  assert!(Snapshot::parse(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[test]
fn validate_rejects_identity_violations() {
  let mut s = sample();
  s.actors[0].tenant = String::new();
  assert!(s.validate().is_err());

  let mut s = sample();
  s.actors[0].identity.generation = 0;
  assert!(s.validate().is_err());

  let mut s = sample();
  s.actors[0].code_version = "v 1".into();
  assert!(s.validate().is_err());
}

#[test]
fn validate_enforces_actor_budget() {
  let mut s = snapshot(vec![]);
  for i in 0..10_001 {
    s.actors.push(actor("t", &format!("a{i}"), 1, None));
  }
  assert!(s.validate().is_err());

  let mut s = snapshot(vec![]);
  for i in 0..10_000 {
    s.actors.push(actor("t", &format!("a{i}"), 1, None));
  }
  assert!(s.validate().is_ok());
}

#[test]
fn validate_generation_rules() {
  // Same (tenant, id, generation) twice: duplicate incarnation.
  let mut s = sample();
  let mut dup = s.actors[0].clone();
  dup.heap_bytes = 99;
  s.actors.push(dup);
  assert!(s.validate().is_err());

  // Two live generations of one id: rejected.
  let mut s = sample();
  let mut g2 = s.actors[1].clone();
  g2.identity.generation = 2;
  s.actors.push(g2);
  assert!(s.validate().is_err());

  // Retired older generation of one id: accepted (retired does not occupy the slot).
  let mut s = sample();
  let mut g2 = s.actors[1].clone();
  g2.identity.generation = 2;
  g2.state = State::Retired;
  g2.heap_bytes = 0;
  g2.mailbox_depth = 0;
  s.actors.push(g2);
  assert!(s.validate().is_ok());
}

#[test]
fn validate_supervision_rules() {
  // Supervisor only exists in another tenant.
  let s = snapshot(vec![
    actor("other", "boss", 1, None),
    actor("demo", "worker", 1, Some(("boss", 1))),
  ]);
  assert_eq!(s.validate().unwrap_err(), "missing same-tenant supervisor");

  // Live child under a retired supervisor.
  let mut s = snapshot(vec![
    actor("demo", "boss", 1, None),
    actor("demo", "worker", 1, Some(("boss", 1))),
  ]);
  s.actors[0].state = State::Retired;
  assert_eq!(s.validate().unwrap_err(), "retired supervisor");

  // Retired child under a retired supervisor is fine.
  s.actors[1].state = State::Retired;
  assert!(s.validate().is_ok());

  // Three-actor cycle.
  let s = snapshot(vec![
    actor("demo", "a", 1, Some(("b", 1))),
    actor("demo", "b", 1, Some(("c", 1))),
    actor("demo", "c", 1, Some(("a", 1))),
  ]);
  assert_eq!(s.validate().unwrap_err(), "supervision cycle");

  // Diamond: two children under one supervisor is fine.
  let s = snapshot(vec![
    actor("demo", "root", 1, None),
    actor("demo", "x", 1, Some(("root", 1))),
    actor("demo", "y", 1, Some(("root", 1))),
  ]);
  assert!(s.validate().is_ok());
}

#[test]
fn report_selector_rules() {
  let s = sample();
  assert!(s.report("", None).is_err());
  assert!(s.report("demo", Some("")).is_err());
  assert!(s.report("demo", Some("ghost")).is_err());

  let r = s.report("other", None).unwrap();
  assert_eq!(r.actor_count, 1);
  assert_eq!(r.heap_bytes, 500);
  assert_eq!(r.mailbox_depth, 5);
  assert_eq!(r.tenant, "other");
  assert_eq!(r.schema, "atto.actors.report.v1");
  assert_eq!(r.evidence, "offline_snapshot_unverified");
  assert_eq!(r.instance, "local");
  assert_eq!(r.sequence, 1);
}

#[test]
fn report_is_sorted_by_identity() {
  let mut s = snapshot(vec![
    actor("demo", "zeta", 1, None),
    actor("demo", "alpha", 2, None),
  ]);
  let mut old_alpha = actor("demo", "alpha", 1, None);
  old_alpha.state = State::Retired;
  s.actors.push(old_alpha);
  s.validate().unwrap();
  let r = s.report("demo", None).unwrap();
  let ids: Vec<_> = r.actors.iter().map(|a| (a.identity.id.as_str(), a.identity.generation)).collect();
  assert_eq!(ids, vec![("alpha", 1), ("alpha", 2), ("zeta", 1)]);
}

#[test]
fn report_totals_can_overflow() {
  let mut s = snapshot(vec![
    actor("demo", "a", 1, None),
    actor("demo", "b", 1, None),
  ]);
  s.actors[0].mailbox_depth = u64::MAX;
  s.actors[1].mailbox_depth = 1;
  assert!(s.validate().is_ok());
  assert!(s.report("demo", None).is_err());
}

#[test]
fn snapshot_round_trips_through_json() {
  // Snapshot is Deserialize-only, so round-trip via a Value re-serialization
  // and compare the derived Debug output of both parses.
  let bytes = include_bytes!("../examples/snapshot.json");
  let s = Snapshot::parse(bytes).unwrap();
  let json = serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
  let rebytes = serde_json::to_vec(&json).unwrap();
  let again = Snapshot::parse(&rebytes).unwrap();
  assert_eq!(format!("{:?}", s), format!("{:?}", again));
}