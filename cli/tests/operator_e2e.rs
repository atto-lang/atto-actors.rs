//! Runs the `atto-actors` program the way an operator does, and checks what it
//! prints, its exit code, and that one tenant never sees another's actors.
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn actors(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_atto-actors")).args(args).output().unwrap()
}

fn example() -> String {
    format!("{}/../examples/snapshot.json", env!("CARGO_MANIFEST_DIR"))
}

fn report(output: Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Exit code 2, nothing on stdout, and one line on stderr containing `reason`.
fn refused(output: Output, reason: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.starts_with("atto-actors: ") && message.contains(reason), "{message}");
    assert_eq!(message.lines().count(), 1, "{message}");
}

fn write(folder: &Path, name: &str, content: impl AsRef<[u8]>) -> String {
    let path: PathBuf = folder.join(name);
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

fn actor(tenant: &str, id: &str, generation: u64, state: &str) -> Value {
    json!({"tenant": tenant, "identity": {"id": id, "generation": generation}, "supervisor": null,
        "state": state, "mailbox_depth": 0, "heap_bytes": 0, "code_version": "v1"})
}

fn snapshot(actors: Vec<Value>) -> String {
    json!({"schema": "atto.actors.snapshot.v1", "instance": "local", "sequence": 3, "actors": actors}).to_string()
}

#[test]
fn list_totals_only_the_chosen_tenant() {
    let demo = report(actors(&["list", "--snapshot", &example(), "--tenant", "demo"]));
    assert_eq!(demo["actor_count"], 2);
    assert_eq!(demo["heap_bytes"], 144);
    assert_eq!(demo["mailbox_depth"], 2);
    assert!(!demo.to_string().contains("other"), "{demo}");
    // `--option=value` and any order mean the same thing.
    let snapshot = format!("--snapshot={}", example());
    assert_eq!(report(actors(&["--tenant=demo", &snapshot, "list"])), demo);
}

#[test]
fn inspect_shows_the_tenants_own_actor_when_ids_are_shared() {
    for (tenant, heap) in [("demo", 128), ("other", 500)] {
        let found = report(actors(&["inspect", "worker", "--snapshot", &example(), "--tenant", tenant]));
        assert_eq!(found["actor_count"], 1);
        assert_eq!(found["actors"][0]["heap_bytes"], heap);
        assert_eq!(found["actors"][0]["tenant"], tenant);
    }
    // `root` exists, but only for demo. The refusal must not say so.
    let hidden = actors(&["inspect", "root", "--snapshot", &example(), "--tenant", "other"]);
    let absent = actors(&["inspect", "nobody", "--snapshot", &example(), "--tenant", "other"]);
    assert_eq!(hidden.stderr, absent.stderr);
    refused(hidden, "no matching actors");
}

#[test]
fn inspect_shows_every_generation_in_order() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), "s.json", snapshot(vec![
        actor("demo", "worker", 10, "running"),
        actor("demo", "worker", 2, "retired"),
        actor("demo", "worker", 9, "retired"),
    ]));
    let found = report(actors(&["inspect", "worker", "--snapshot", &path, "--tenant", "demo"]));
    let generations: Vec<_> = found["actors"].as_array().unwrap().iter()
        .map(|a| a["identity"]["generation"].as_u64().unwrap()).collect();
    assert_eq!(generations, [2, 9, 10]);
}

#[test]
fn commands_and_options_must_be_complete_and_exact() {
    let path = example();
    let path = path.as_str();
    for (args, reason) in [
        (&["list"][..], "explicit"),
        (&["list", "--snapshot", path], "explicit"),
        (&["list", "--snapshot", path, "--tenant"], "needs value"),
        (&["list", "--snapshot", path, "--tenant="], "needs value"),
        (&["list", "--tenant", "--snapshot", path], "needs value"),
        (&["list", "--snapshot", path, "--tenant", "demo", "--tenant", "other"], "repeated"),
        (&["list", "--snapshot", path, "--tenant", "demo", "--force"], "unsupported option"),
        (&["--snapshot", path, "--tenant", "demo"], "expected list or inspect"),
        (&["inspect", "--snapshot", path, "--tenant", "demo"], "expected list or inspect"),
        (&["list", "worker", "--snapshot", path, "--tenant", "demo"], "expected list or inspect"),
        (&["kill", "worker", "--snapshot", path, "--tenant", "demo"], "expected list or inspect"),
        (&["list", "--snapshot", path, "--tenant", "../demo"], "invalid selector"),
        (&["inspect", "a b", "--snapshot", path, "--tenant", "demo"], "invalid selector"),
    ] {
        refused(actors(args), reason);
    }
}

#[test]
fn the_tenant_never_comes_from_the_environment() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_atto-actors")).args(args)
        .env("ATTO_ACTORS_TENANT", "other").env("ATTO_ACTORS_SNAPSHOT", "/nonexistent").output().unwrap();
    refused(run(&["list", "--snapshot", &example()]), "explicit");
    let demo = report(run(&["list", "--snapshot", &example(), "--tenant", "demo"]));
    assert_eq!(demo["tenant"], "demo");
}

#[test]
fn unreadable_and_damaged_files_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let list = |path: &str| actors(&["list", "--snapshot", path, "--tenant", "demo"]);
    let good = std::fs::read_to_string(example()).unwrap();

    refused(list(folder.path().join("missing").to_str().unwrap()), "");
    refused(list(folder.path().to_str().unwrap()), "regular file");
    refused(list(&write(folder.path(), "empty", "")), "");
    refused(list(&write(folder.path(), "cut", &good[..good.len() / 2])), "");
    refused(list(&write(folder.path(), "twice", format!("{good}{good}"))), "trailing");
    refused(list(&write(folder.path(), "bytes", b"\xff\xfe{}")), "");
    // Valid JSON, padded past the 4 MiB limit.
    refused(list(&write(folder.path(), "big", good.clone() + &" ".repeat(4 * 1024 * 1024))), "byte budget");
}

#[test]
fn a_snapshot_that_breaks_supervision_is_refused_for_every_tenant() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = actor("other", "a", 1, "running");
    let mut b = actor("other", "b", 1, "running");
    a["supervisor"] = json!({"id": "b", "generation": 1});
    b["supervisor"] = json!({"id": "a", "generation": 1});
    let cycle = write(folder.path(), "cycle", snapshot(vec![actor("demo", "root", 1, "running"), a, b]));
    refused(actors(&["list", "--snapshot", &cycle, "--tenant", "demo"]), "cycle");

    let mut child = actor("demo", "child", 1, "running");
    child["supervisor"] = json!({"id": "root", "generation": 1});
    let borrowed = write(folder.path(), "borrowed", snapshot(vec![actor("other", "root", 1, "running"), child]));
    refused(actors(&["list", "--snapshot", &borrowed, "--tenant", "demo"]), "same-tenant supervisor");
}

#[test]
fn ten_thousand_actors_in_one_chain_are_accepted_and_one_more_is_not() {
    let folder = tempfile::tempdir().unwrap();
    let chain = |count: u64| {
        snapshot((1..=count).map(|n| {
            let mut link = actor("t", &format!("a{n}"), 1, "running");
            if n > 1 { link["supervisor"] = json!({"id": format!("a{}", n - 1), "generation": 1}); }
            link
        }).collect())
    };
    let full = write(folder.path(), "full", chain(10_000));
    assert_eq!(report(actors(&["list", "--snapshot", &full, "--tenant", "t"]))["actor_count"], 10_000);
    let over = write(folder.path(), "over", chain(10_001));
    refused(actors(&["list", "--snapshot", &over, "--tenant", "t"]), "actor budget");
}

#[cfg(unix)]
#[test]
fn a_named_pipe_is_refused_instead_of_waited_on() {
    let folder = tempfile::tempdir().unwrap();
    let pipe = folder.path().join("pipe");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    refused(actors(&["list", "--snapshot", pipe.to_str().unwrap(), "--tenant", "demo"]), "regular file");
}

#[cfg(unix)]
#[test]
fn output_that_cannot_be_delivered_is_a_failure() {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(env!("CARGO_BIN_EXE_atto-actors"));
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    let status = command.arg0("anything").args(["list", "--snapshot", &example(), "--tenant", "demo"])
        .stdout(Stdio::from(std::os::fd::OwnedFd::from(writer))).status().unwrap();
    assert_eq!(status.code(), Some(2), "no panic and no false success");
}
