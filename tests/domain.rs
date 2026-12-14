use atto_actors_core::{Snapshot, State};
fn sample() -> Snapshot { Snapshot::parse(include_bytes!("../examples/snapshot.json")).unwrap() }
#[test]
fn scope_and_totals() {
  let s = sample();
  let r = s.report("demo", None).unwrap();
  assert_eq!((r.actor_count,r.heap_bytes,r.mailbox_depth), (2,144,2));
  assert_eq!(s.report("demo", Some("worker")).unwrap().actors[0].state, State::Suspended);
  assert!(s.report("missing",None).is_err());
}
#[test]
fn rejects_duplicate_cycle_missing_parent() {
  let mut s = sample(); s.actors.push(s.actors[0].clone()); assert!(s.validate().is_err());
  let mut s = sample(); s.actors[0].supervisor = Some(s.actors[1].identity.clone()); assert!(s.validate().is_err());
  let mut s = sample(); s.actors.remove(0); assert!(s.validate().is_err());
}
#[test]
fn rejects_retained_resources_overflow_and_live_generation_alias() {
  let mut s = sample(); s.actors[1].state = State::Retired; assert!(s.validate().is_err());
  let mut s = sample(); s.actors[0].heap_bytes = u64::MAX; assert!(s.report("demo",None).is_err());
  let mut s = sample(); let mut a = s.actors[1].clone(); a.identity.generation = 2; s.actors.push(a); assert!(s.validate().is_err());
}
