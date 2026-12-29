//! A fake DaVinci Resolve for the tests of the export. It runs the real `resolve.lua` with
//! `luajit`, against the stand-in in `tests/resolve`.

use gallra::resolve::Resolve;
use std::fs;
use std::path::Path;

/// `home` gets the runner, and `calls` with what Resolve was asked. `scenario` names what goes
/// wrong, see `lua.lua`.
pub fn fake(home: &Path, scenario: &str) -> Resolve {
    let runner = home.join("fuscript");
    let real = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/resolve/fuscript");
    std::os::unix::fs::symlink(real, &runner).unwrap();
    fs::write(home.join("scenario"), scenario).unwrap();
    let started = home.join("started").to_str().unwrap().to_owned();
    let running = if scenario.contains("silent") {
        "123 Resolve"
    } else {
        ""
    };
    Resolve {
        runner,
        start: vec!["cp".into(), "/etc/hostname".into(), started],
        running: vec!["echo".into(), running.into()],
        grade: Some(home.join("grade.drx")),
    }
}

pub fn calls(home: &Path) -> String {
    fs::read_to_string(home.join("calls")).unwrap_or_default()
}
