use std::process::Command;
const BIN:&str=env!("CARGO_BIN_EXE_atto-actors");
#[test]
fn output_and_denial(){
  let path=format!("{}/../examples/snapshot.json",env!("CARGO_MANIFEST_DIR"));
  let result=Command::new(BIN).args(["list","--snapshot",&path,"--tenant","demo"]).output().unwrap();
  assert!(result.status.success(),"{:?}",result);
  let output:serde_json::Value=serde_json::from_slice(&result.stdout).unwrap();
  assert!(output["schema"].is_string());
  let bad=Command::new(BIN).arg("--unknown").output().unwrap();
  assert_eq!(bad.status.code(),Some(2)); assert!(bad.stdout.is_empty());
}
#[test]
fn version_and_missing_args(){
  assert!(Command::new(BIN).arg("--version").output().unwrap().status.success());
  assert_eq!(Command::new(BIN).output().unwrap().status.code(),Some(2));
}
