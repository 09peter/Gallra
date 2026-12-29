//! Drives DaVinci Resolve Studio through the script runner that ships with it, so nothing else
//! has to be installed. The steps inside Resolve are in `resolve.lua`.

use anyhow::{Context, bail};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const SCRIPT: &str = include_str!("resolve.lua");
/// Resolve needs about half a minute to start, and longer the first time.
const START: Duration = Duration::from_secs(180);
const CHECK: Duration = Duration::from_secs(30);
const EXPORT: Duration = Duration::from_secs(1800);
const POLL: Duration = Duration::from_millis(100);

/// Where Resolve is on this computer.
#[derive(Debug, Clone)]
pub struct Resolve {
    /// The script runner, `fuscript`.
    pub runner: PathBuf,
    /// What starts Resolve.
    pub start: Vec<String>,
    /// What lists the running programs, with `Resolve` among them when it runs.
    pub running: Vec<String>,
    /// A `.drx` grade for when Resolve does not give one out. It need not exist.
    pub grade: Option<PathBuf>,
}

/// Whether Resolve can take an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Not running, so it has to be started first.
    Closed,
}

/// The project Resolve now shows, and what did not go as it should.
#[derive(Debug, PartialEq, Eq)]
pub struct Exported {
    pub project: String,
    pub notes: Vec<String>,
}

impl Resolve {
    /// Resolve in the folder its installer uses. `None` on systems other than Windows and macOS.
    // shortcut: other install folders are not found, read the registry when someone needs that.
    pub fn new(grade: Option<PathBuf>) -> Option<Self> {
        let text = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect();
        if cfg!(windows) {
            let programs = std::env::var("ProgramFiles").ok()?;
            let dir = Path::new(&programs).join("Blackmagic Design\\DaVinci Resolve");
            Some(Self {
                runner: dir.join("fuscript.exe"),
                start: vec![dir.join("Resolve.exe").to_string_lossy().into_owned()],
                running: text(&["tasklist", "/FI", "IMAGENAME eq Resolve.exe", "/NH"]),
                grade,
            })
        } else if cfg!(target_os = "macos") {
            let app = "/Applications/DaVinci Resolve/DaVinci Resolve.app";
            Some(Self {
                runner: Path::new(app).join("Contents/Libraries/Fusion/fuscript"),
                start: text(&["open", app]),
                running: text(&["pgrep", "-l", "-x", "Resolve"]),
                grade,
            })
        } else {
            None
        }
    }

    /// Whether an export can start. An error says what the user has to do first.
    pub fn check(&self) -> anyhow::Result<State> {
        if !self.runner.is_file() {
            bail!("DaVinci Resolve Studio is not installed in its usual folder.");
        }
        let lines = self.run("check", &[], None, CHECK)?;
        match lines.first().map(String::as_str) {
            Some("ready") => Ok(State::Ready),
            Some("busy") => Err(busy(&lines)),
            Some("closed") if self.is_running()? => bail!(
                "Resolve does not answer. In Resolve Studio, set Preferences > System > General > \
                 External scripting using to Local."
            ),
            Some("closed") => Ok(State::Closed),
            _ => Err(failed(&lines)),
        }
    }

    /// Starts Resolve and returns at once.
    pub fn start(&self) -> anyhow::Result<()> {
        quiet(&self.start).spawn().context("starting Resolve")?;
        Ok(())
    }

    /// Waits until a Resolve that was just started answers.
    pub fn wait(&self) -> anyhow::Result<()> {
        let until = Instant::now() + START;
        loop {
            let lines = self.run("check", &[], None, CHECK).unwrap_or_default();
            match lines.first().map(String::as_str) {
                Some("ready") => return Ok(()),
                Some("busy") => return Err(busy(&lines)),
                _ if Instant::now() >= until => bail!(
                    "Resolve did not answer in three minutes. In Resolve Studio, check that \
                     Preferences > System > General > External scripting using is set to Local."
                ),
                _ => thread::sleep(Duration::from_secs(2)),
            }
        }
    }

    /// Makes a new project called `name`, or `name (2)` when that is taken, with `photos` in an
    /// album on the Color page. A project that is open and holds anything is an error.
    pub fn export(&self, name: &str, photos: &[PathBuf]) -> anyhow::Result<Exported> {
        let lines = self.run("export", photos, Some(name), EXPORT)?;
        match lines.first().map(String::as_str) {
            Some("done") => Ok(Exported {
                project: lines.get(1).cloned().unwrap_or_default(),
                notes: lines.into_iter().skip(2).collect(),
            }),
            Some("busy") => Err(busy(&lines)),
            Some("closed") => bail!("Resolve was closed."),
            _ => Err(failed(&lines)),
        }
    }

    fn is_running(&self) -> anyhow::Result<bool> {
        let out = quiet(&self.running)
            .stdout(Stdio::piped())
            .output()
            .context("looking for Resolve")?;
        Ok(String::from_utf8_lossy(&out.stdout).contains("Resolve"))
    }

    /// Runs the script in a folder of its own and returns the lines of its answer.
    fn run(
        &self,
        action: &str,
        photos: &[PathBuf],
        name: Option<&str>,
        limit: Duration,
    ) -> anyhow::Result<Vec<String>> {
        let job = Job::new()?;
        let dir = &job.0;
        fs::write(dir.join("gallra.lua"), SCRIPT)?;
        if let Some(name) = name {
            let mut text = format!("{name}\n{}\n", line(dir)?);
            for photo in photos {
                text += &line(photo)?;
                text.push('\n');
            }
            fs::write(dir.join("job.txt"), text)?;
            if let Some(grade) = self.grade.as_ref().filter(|g| g.is_file()) {
                fs::copy(grade, dir.join("fallback.drx")).context("reading grade.drx")?;
            }
        }
        // The runner reads its arguments in the system's code page, which may not have every
        // letter of a user's name. It runs in the job folder, so a relative path works then.
        let from = if dir.to_str().is_some_and(str::is_ascii) {
            dir.clone()
        } else {
            PathBuf::from(".")
        };
        let script = from.join("gallra.lua");
        let args: [&OsStr; 5] = [
            "-l".as_ref(),
            "lua".as_ref(),
            script.as_ref(),
            action.as_ref(),
            from.as_ref(),
        ];
        let mut child = quiet(&[&self.runner])
            .args(args)
            .current_dir(dir)
            .spawn()
            .context("starting Resolve's script runner")?;
        let until = Instant::now() + limit;
        while child.try_wait()?.is_none() {
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Resolve took too long. Check whether it shows a question.");
            }
            thread::sleep(POLL);
        }
        let text = fs::read(dir.join("result.txt")).context("Resolve's script gave no answer")?;
        Ok(String::from_utf8_lossy(&text)
            .lines()
            .map(str::to_owned)
            .collect())
    }
}

/// A folder for one run of the script. It goes with everything in it when this drops.
struct Job(PathBuf);

impl Job {
    fn new() -> anyhow::Result<Self> {
        let base = std::env::temp_dir();
        for n in 0.. {
            let dir = base.join(format!("gallra-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).with_context(|| format!("creating {}", dir.display())),
            }
        }
        unreachable!()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `path` as one line of the job file, which Resolve reads as UTF-8.
fn line(path: &Path) -> anyhow::Result<String> {
    path.to_str()
        .filter(|s| !s.contains(['\n', '\r']))
        .map(str::to_owned)
        .with_context(|| format!("Resolve cannot read the name {}", path.display()))
}

/// The program and its arguments, without input or output, and without a console window.
fn quiet<S: AsRef<OsStr>>(command: &[S]) -> Command {
    let mut c = Command::new(&command[0]);
    c.args(&command[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(NO_WINDOW);
    }
    c
}

fn busy(lines: &[String]) -> anyhow::Error {
    let name = lines.get(1).map_or("A project", String::as_str);
    anyhow::anyhow!("{name} is open in Resolve. Save it, choose File > New Project, and try again.")
}

fn failed(lines: &[String]) -> anyhow::Error {
    anyhow::anyhow!(
        "{}",
        lines
            .get(1)
            .map_or("Resolve gave no reason.", String::as_str)
    )
}
