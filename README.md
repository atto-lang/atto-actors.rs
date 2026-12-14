# atto-actors.rs

Experimental Rust component for actor inventory. Standalone usage:

```sh
cargo run -p atto-actors -- list --snapshot examples/snapshot.json --tenant demo
cargo run -p atto-actors -- inspect worker --snapshot examples/snapshot.json --tenant demo
```

Deterministic JSON reports from bounded offline snapshots, scoped by explicit tenant.
Actor identity includes generation. Validates supervision, resource totals and actor
incarnations. The input must already be access-controlled: filtering is NOT a security
boundary or authentication. No live attachment, heap reads or mutations. The schema
is experimental and distinct from the debugger trace contract.

Exit 0: matching report; 2: invalid input, missing match or unsupported operation.
Errors on stderr, JSON on stdout except help/version. Build: cargo test --workspace.
Proposed launcher route: atto actors; not registered yet.
