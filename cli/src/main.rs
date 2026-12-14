#![forbid(unsafe_code)]
use std::io::{Read,Write};
use std::process::ExitCode;
use tempfile::NamedTempFile;
fn read_bounded(path:&str) -> Result<Vec<u8>,Box<dyn std::error::Error>> {
  if !std::fs::metadata(path)?.is_file() { return Err("input must be a regular file".into()); }
  let file=std::fs::File::open(path)?;
  if !file.metadata()?.is_file() { return Err("input must be a regular file".into()); }
  let mut bytes=Vec::new();
  file.take((atto_actors_core::MAX_BYTES+1) as u64).read_to_end(&mut bytes)?;
  if bytes.len()>atto_actors_core::MAX_BYTES { return Err("input exceeds byte budget".into()); }
  Ok(bytes)
}
fn run() -> Result<(String,ExitCode),Box<dyn std::error::Error>> {
  let mut argv:Vec<String>=std::env::args_os().map(|a|a.into_string().map_err(|_|"arguments must be UTF-8")).collect::<Result<_,_>>()?;
  argv[0]="atto-actors".into();
  if argv.len()==2 && matches!(argv[1].as_str(),"--help"|"-h") { return Ok(("Usage: atto-actors list --snapshot FILE --tenant TENANT | inspect ID --snapshot FILE --tenant TENANT".into(),ExitCode::SUCCESS)); }
  if argv.len()==2 && matches!(argv[1].as_str(),"--version"|"-V") { return Ok((format!("atto-actors {}",env!("CARGO_PKG_VERSION")),ExitCode::SUCCESS)); }
  if ["FLAGS2ENV_ALLOW_UNKNOWN","FLAGS2ENV_ALLOW_HIDDEN"].iter().any(|k|std::env::var_os(k).is_some()) { return Err("permissive options unavailable".into()); }
  let mut seen=std::collections::BTreeSet::new();
  let mut args=argv.iter().skip(1);
  while let Some(arg)=args.next() {
    let (key,inline)=arg.split_once('=').map_or((arg.as_str(),None),|(k,v)|(k,Some(v)));
    match key {
      "--snapshot"|"--tenant" => {
        if !seen.insert(key) { return Err("option repeated".into()); }
        let value=inline.or_else(||args.next().map(String::as_str));
        if value.map_or(true,|v|v.is_empty() || (inline.is_none() && v.starts_with('-'))) { return Err("option needs value".into()); }
      }
      _ if key.starts_with('-') => return Err("unsupported option".into()),
      _ => {}
    }
  }
  if seen.len()!=2 { return Err("all options must be explicit".into()); }
  let mut config=NamedTempFile::new()?;
  config.write_all(include_bytes!("../cli-flags.toml"))?;
  config.flush()?;
  let path=config.path().to_str().ok_or("invalid schema path")?;
  let parser=flags2env::BundledFlags2Env::new();
  parser.audit_config(Some(path)).map_err(|_|"invalid flag schema")?;
  let parsed=parser.parse_structured(&argv,Some(path)).map_err(|_|"could not parse arguments")?;
  if !parsed.errors.is_empty() || !parsed.unknown_options.is_empty() { return Err(parsed.redacted_diagnostic_summary().into()); }
  let required=|key:&str| parsed.provided_flags.get(key).filter(|s|!s.is_empty()).map(String::as_str).ok_or_else(||format!("missing explicit {key}"));
  let id = match parsed.extras.as_slice() {
    [c] if c == "list" => None,
    [c,id] if c == "inspect" => Some(id.as_str()),
    _ => return Err("expected list or inspect ID".into()),
  };
  let snapshot = atto_actors_core::Snapshot::parse(&read_bounded(required("ATTO_ACTORS_SNAPSHOT")?)?)?;
  let report = snapshot.report(required("ATTO_ACTORS_TENANT")?, id)?;
  Ok((serde_json::to_string(&report)?, ExitCode::SUCCESS))
}
fn main()->ExitCode {
  match run() {
    Ok((output,status)) => { if writeln!(std::io::stdout().lock(),"{output}").is_err() { return ExitCode::from(2); } status }
    Err(e) => { eprintln!("atto-actors: {e}"); ExitCode::from(2) }
  }
}
