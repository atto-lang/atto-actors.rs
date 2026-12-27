//! Additional snapshot validation tests built from in-memory JSON, so they
//! do not depend on the checked-in example fixture.
use atto_actors_core::{Snapshot, State};

fn actor(
    tenant: &str,
    id: &str,
    generation: u64,
    state: &str,
    heap: u64,
    mailbox: u64,
) -> serde_json::Value {
    serde_json::json!({
        "tenant": tenant, "identity": {"id": id, "generation": generation},
        "supervisor": null, "state": state, "mailbox_depth": mailbox,
        "heap_bytes": heap, "code_version": "v1"
    })
}

fn snapshot(actors: Vec<serde_json::Value>) -> Snapshot {
    let doc = serde_json::json!({
        "schema": "atto.actors.snapshot.v1", "instance": "inst-1",
        "sequence": 7, "actors": actors
    });
    Snapshot::parse(serde_json::to_vec(&doc).unwrap().as_slice()).unwrap()
}

#[test]
fn report_aggregates_only_the_requested_tenant_and_sorts_by_identity() {
    let s = snapshot(vec![
        actor("demo", "b", 1, "running", 10, 1),
        actor("other", "a", 1, "running", 100, 9),
        actor("demo", "a", 1, "suspended", 20, 2),
    ]);
    let r = s.report("demo", None).unwrap();
    assert_eq!((r.actor_count, r.heap_bytes, r.mailbox_depth), (2, 30, 3));
    assert_eq!(r.schema, "atto.actors.report.v1");
    assert_eq!(r.actors[0].identity.id, "a");
    assert_eq!(
        s.report("demo", Some("b")).unwrap().actors[0].state,
        State::Running
    );
    assert!(s.report("demo", Some("missing")).is_err());
    assert!(s.report("", None).is_err());
}

#[test]
fn rejects_bad_schema_generation_and_retired_resources() {
    let mut doc = serde_json::json!({
        "schema": "atto.actors.snapshot.v2", "instance": "inst-1", "sequence": 1,
        "actors": [actor("demo", "a", 1, "running", 1, 0)]
    });
    assert!(Snapshot::parse(serde_json::to_vec(&doc).unwrap().as_slice()).is_err());
    doc["schema"] = serde_json::json!("atto.actors.snapshot.v1");
    doc["actors"][0]["identity"]["generation"] = serde_json::json!(0);
    assert!(Snapshot::parse(serde_json::to_vec(&doc).unwrap().as_slice()).is_err());
    doc["actors"][0]["identity"]["generation"] = serde_json::json!(1);
    doc["actors"][0]["state"] = serde_json::json!("retired");
    doc["actors"][0]["heap_bytes"] = serde_json::json!(5);
    assert!(Snapshot::parse(serde_json::to_vec(&doc).unwrap().as_slice()).is_err());
}

#[test]
fn rejects_unknown_fields_and_oversized_payloads() {
    let doc = serde_json::json!({
        "schema": "atto.actors.snapshot.v1", "instance": "inst-1", "sequence": 1,
        "actors": [], "surprise": true
    });
    assert!(Snapshot::parse(serde_json::to_vec(&doc).unwrap().as_slice()).is_err());
    assert!(Snapshot::parse(&vec![b' '; atto_actors_core::MAX_BYTES + 1]).is_err());
}

#[test]
fn empty_snapshot_is_valid_but_reports_no_tenant() {
    let s = snapshot(vec![]);
    assert!(s.validate().is_ok());
    assert!(s.report("demo", None).is_err());
}
