//! Launch trusted application binaries without passing user input to a shell.
use crate::Outcome;
use serde_json::Value;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub fn scripts() -> Outcome<PathBuf> {
    let path = env::current_exe().map_err(|_| "Cannot locate plugin executable.")?;
    let root = path
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing plugin directory.")?;
    let scripts = root.join("scripts");
    if !scripts.join("catalog.py").is_file() {
        return Err("Install the complete Blendkit plugin folder.".into());
    }
    Ok(scripts)
}

pub fn home() -> Outcome<PathBuf> {
    env::home_dir().ok_or_else(|| "Cannot find your home folder.".into())
}

pub fn from_path(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .map(|dir| dir.join(format!("{}{}", name, env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
}

pub fn blender_path() -> Outcome<PathBuf> {
    if let Some(path) = env::var_os("BLENDER_PATH").map(PathBuf::from) {
        return path
            .is_absolute()
            .then_some(path)
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                "BLENDER_PATH must be an absolute path to the Blender executable.".into()
            });
    }
    if let Some(path) = from_path("blender") {
        return Ok(path);
    }
    if cfg!(windows) {
        let dir =
            PathBuf::from(env::var_os("ProgramFiles").unwrap_or_else(|| "C:/Program Files".into()))
                .join("Blender Foundation");
        if let Ok(entries) = fs::read_dir(dir) {
            if let Some(path) = entries
                .flatten()
                .map(|e| e.path().join("blender.exe"))
                .filter(|p| p.is_file())
                .max()
            {
                return Ok(path);
            }
        }
    }
    if cfg!(target_os = "macos") {
        let path = PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender");
        if path.is_file() {
            return Ok(path);
        }
    }
    Err("Install Blender with the official Blendkit add-on or set BLENDER_PATH.".into())
}

pub fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000).show_window(0); // CREATE_NO_WINDOW, SW_HIDE
    cmd
}

fn blender(script: &str) -> Outcome<Command> {
    let root = scripts()?;
    let mut cmd = command(&blender_path()?);
    cmd.current_dir(&root);
    if script != "refresh.py" {
        cmd.arg("--background");
    }
    if script == "build.py" {
        cmd.arg("--factory-startup");
    }
    cmd.args(["--disable-autoexec", "--python-exit-code", "9", "--python"])
        .arg(root.join(script));
    Ok(cmd)
}

fn terminate(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run(mut cmd: Command, seconds: u64) -> Outcome<(bool, String)> {
    let mut child = cmd
        .spawn()
        .map_err(|_| "Could not start the requested application.")?;
    let out = child.stdout.take().ok_or("Missing application stdout.")?;
    // Drain the pipe concurrently, including large thumbnails and normal Blender diagnostics.
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        let _ = out.take(16 * 1024 * 1024).read_to_end(&mut data);
        data
    });
    let Ok(Some(status)) = child.wait_timeout(Duration::from_secs(seconds)) else {
        terminate(&mut child);
        return Err("Application timed out. Inspect the result before retrying.".into());
    };
    let data = reader
        .join()
        .map_err(|_| "Cannot read local application output.")?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&data).into_owned(),
    ))
}

pub fn renew() -> Outcome<bool> {
    if !cfg!(windows) {
        return Ok(false);
    }
    let Some(windows) = env::var_os("SystemRoot") else {
        return Ok(false);
    };
    let mut list = command(&PathBuf::from(windows).join("System32/tasklist.exe"));
    list.args(["/FI", "IMAGENAME eq blender.exe", "/NH"]);
    let (ok, text) = run(list, 6)?;
    if !ok || text.to_lowercase().contains("blender.exe") {
        return Ok(false);
    }
    let mut cmd = blender("refresh.py")?;
    cmd.stdout(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|_| "Cannot start Blender for native sign-in renewal.")?;
    match child.wait_timeout(Duration::from_secs(40)) {
        Ok(Some(exit)) => Ok(exit.success()),
        _ => {
            terminate(&mut child);
            Ok(false)
        }
    }
}

const PREFIX: &str = "BLENDKIT_RESULT=";

pub fn one_shot(script: &str, req: &Value, seconds: u64) -> Outcome {
    let dir = tempfile::Builder::new()
        .prefix("blendkit-")
        .tempdir()
        .map_err(|_| "Cannot create a temporary directory.")?;
    let path = dir.path().join("request.json");
    fs::write(&path, req.to_string()).map_err(|_| "Cannot write the temporary Blender request.")?;
    let mut cmd = blender(script)?;
    cmd.arg("--").arg(path);
    let (_, text) = run(cmd, seconds)?;
    let raw = text
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(PREFIX))
        .ok_or("Blender did not return a result. Check the add-on.")?;
    serde_json::from_str(raw).map_err(|_| "Invalid result from Blender.".into())
}

pub struct Blender {
    child: Child,
    replies: Receiver<Vec<u8>>,
}

impl Blender {
    pub fn launch() -> Outcome<Self> {
        let mut child = blender("catalog.py")?
            .args(["--", "--serve"])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|_| "Cannot start Blendkit background worker.")?;
        let stream = child.stdout.take().ok_or("Missing Blender output.")?;
        let (send, replies) = mpsc::sync_channel(2);
        thread::spawn(move || {
            let mut input = BufReader::new(stream);
            let mut line = Vec::new();
            loop {
                line.clear();
                if !matches!(input.read_until(b'\n',&mut line),Ok(n) if n>0) {
                    break;
                }
                // Never forward add-on output, profile or stack traces.
                if let Some(only_json) = line.strip_prefix(PREFIX.as_bytes()) {
                    if send.send(only_json.to_vec()).is_err() {
                        break;
                    }
                }
            }
        });
        let backend = Self { child, replies };
        let hello = backend.receive(35)?;
        if hello["ready"] != true {
            return Err("Blender command channel unavailable.".into());
        }
        crate::search::save_profile(&hello["public_settings"]);
        Ok(backend)
    }

    fn receive(&self, seconds: u64) -> Outcome {
        let bytes = self
            .replies
            .recv_timeout(Duration::from_secs(seconds))
            .map_err(|_| "Blender exited or timed out. Check the local library before retrying.")?;
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| "Unexpected Blender response.")?;
        if value.is_object() {
            Ok(value)
        } else {
            Err("Unexpected Blender response.".into())
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn request(&mut self, req: &Value, seconds: u64) -> Outcome {
        use std::io::Write;
        let stream = self
            .child
            .stdin
            .as_mut()
            .ok_or("Worker input unavailable.")?;
        writeln!(stream, "{req}")
            .and_then(|_| stream.flush())
            .map_err(|_| {
                "Blendkit worker interrupted. Inspect the local library before retrying."
            })?;
        self.receive(seconds)
    }
}

impl Drop for Blender {
    fn drop(&mut self) {
        // EOF lets the official add-on unsubscribe its own PID before exit.
        self.child.stdin.take();
        if !matches!(self.child.wait_timeout(Duration::from_secs(3)), Ok(Some(_))) {
            terminate(&mut self.child);
        }
    }
}
