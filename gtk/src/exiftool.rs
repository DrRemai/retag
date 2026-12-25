//! Keeps a few ExifTool programs running and hands them commands, which is far quicker than starting one per photo.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(120);

pub struct Answer {
    pub out: Vec<u8>,
    err: String,
}
impl Answer {
    fn lines(&self, kind: &str) -> Vec<String> {
        self.err.lines().filter_map(|l| l.strip_prefix(kind)).map(|l| l.trim_start_matches(':').trim().to_string()).collect()
    }
    pub fn error(&self) -> Option<String> {
        self.lines("Error").into_iter().next()
    }
    pub fn warnings(&self) -> Vec<String> {
        self.lines("Warning")
    }
}

/// Names on Linux are bytes and need not be valid text, so arguments are bytes too
pub fn path_arg(p: &Path) -> Vec<u8> {
    let p = &std::path::absolute(p).unwrap_or_else(|_| p.into());
    #[cfg(unix)]
    return std::os::unix::ffi::OsStrExt::as_bytes(p.as_os_str()).to_vec();
    #[cfg(not(unix))]
    return p.to_string_lossy().into_owned().into_bytes();
}

struct Process {
    child: Child,
    input: ChildStdin,
    out: Receiver<Vec<u8>>,
    err: Receiver<Vec<u8>>,
    count: u64,
}

fn listen(mut from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buf = vec![0; 1 << 16];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    rx
}
/// Collects output up to the marker that ends every answer
fn collect(from: &Receiver<Vec<u8>>, marker: &str, deadline: Instant) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    loop {
        let end = all.strip_suffix(b"\n").map(|a: &[u8]| a.strip_suffix(b"\r").unwrap_or(a));
        if let Some(body) = end.and_then(|e| e.strip_suffix(marker.as_bytes())) {
            let len = body.len();
            all.truncate(len);
            return Some(all);
        }
        all.extend(from.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?);
    }
}

impl Process {
    fn start(program: &Path, home: &Path) -> std::io::Result<Self> {
        let mut command = Command::new(program);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .current_dir(home)
            .args(["-stay_open", "True", "-@", "-"])
            // Perl complains about languages that are not installed, and those complaints would look like problems with a photo
            .env("LC_ALL", "C")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().expect("piped");
        let out = listen(child.stdout.take().expect("piped"));
        let err = listen(child.stderr.take().expect("piped"));
        Ok(Self { child, input, out, err, count: 0 })
    }

    fn run(&mut self, args: &[Vec<u8>]) -> Option<Answer> {
        self.count += 1;
        let (ready, silent) = (format!("{{ready{}}}", self.count), format!("{{silent{}}}", self.count));
        let mut text = Vec::new();
        for a in args {
            // Lines are taken literally, apart from space at the start. The form for C strings is only there for paths
            // with line breaks in them, because before version 13 it puts a backslash in front of every $ and @.
            if !a.iter().any(|b| b"\r\n".contains(b)) && !a.first().is_some_and(|b| b"# \t".contains(b)) {
                text.extend(a.iter().filter(|b| **b != 0));
            } else {
                text.extend_from_slice(b"#[CSTR]");
                for b in a {
                    match b {
                        b'\\' => text.extend_from_slice(b"\\\\"),
                        b'\n' => text.extend_from_slice(b"\\n"),
                        b'\r' => text.extend_from_slice(b"\\r"),
                        0 => {}
                        b => text.push(*b),
                    }
                }
            }
            text.push(b'\n');
        }
        text.extend_from_slice(format!("-echo4\n{silent}\n-execute{}\n", self.count).as_bytes());
        self.input.write_all(&text).ok()?;
        self.input.flush().ok()?;
        let deadline = Instant::now() + PATIENCE;
        let out = collect(&self.out, &ready, deadline)?;
        let err = collect(&self.err, &silent, deadline)?;
        Some(Answer { out, err: String::from_utf8_lossy(&err).into_owned() })
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"-stay_open\nFalse\n");
        let _ = self.input.flush();
        for _ in 0..50 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct ExifTool {
    program: PathBuf,
    home: PathBuf,
    first: Vec<Vec<u8>>,
    max: usize,
    state: Mutex<(Vec<Process>, usize)>, // waiting for work, running in total
    freed: Condvar,
}
impl ExifTool {
    /// Runs in the folder `home`, which has to exist.
    /// The MWG rules decide which of several places a value comes from, and write to all of them.
    /// ExifTool cannot switch them off again, so tools with and without them are kept apart.
    pub fn new(program: PathBuf, home: PathBuf, max: usize, mwg: bool) -> Self {
        let mut first: Vec<Vec<u8>> = vec![b"-ignoreMinorErrors".to_vec()];
        if mwg {
            first.extend([b"-use".to_vec(), b"MWG".to_vec()]);
        }
        if cfg!(windows) {
            first.extend([b"-charset".to_vec(), b"filename=utf8".to_vec()]);
        }
        Self { program, home, first, max, state: Mutex::default(), freed: Condvar::new() }
    }

    /// Waits until a process is free, or makes room for a new one
    fn borrow(&self) -> Option<Process> {
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(p) = state.0.pop() {
                return Some(p);
            }
            if state.1 < self.max {
                state.1 += 1;
                return None;
            }
            state = self.freed.wait(state).unwrap();
        }
    }
    /// Nothing comes back when the process did not start or stopped answering; the next command gets a fresh one
    fn give_back(&self, process: Option<Process>) {
        let mut state = self.state.lock().unwrap();
        match process {
            Some(p) => state.0.push(p),
            None => state.1 -= 1,
        }
        drop(state);
        self.freed.notify_one();
    }

    pub fn run<A: AsRef<[u8]>>(&self, args: &[A]) -> Result<Answer, String> {
        let mut process = match self.borrow().map_or_else(|| Process::start(&self.program, &self.home), Ok) {
            Ok(p) => p,
            Err(e) => {
                self.give_back(None);
                return Err(format!("ExifTool did not start: {e}"));
            }
        };
        let all: Vec<Vec<u8>> = self.first.iter().cloned().chain(args.iter().map(|a| a.as_ref().to_vec())).collect();
        let answer = process.run(&all);
        self.give_back(answer.is_some().then_some(process));
        answer.ok_or_else(|| "ExifTool stopped answering".into())
    }

    pub fn version(&self) -> Result<String, String> {
        let v = String::from_utf8_lossy(&self.run(&["-ver"])?.out).trim().to_string();
        if v.is_empty() { Err("ExifTool did not say its version".into()) } else { Ok(v) }
    }

    /// A picture stored inside a photo
    pub fn picture(&self, tag: &str, file: &Path) -> Option<Vec<u8>> {
        let out = self.run(&[b"-b".to_vec(), format!("-{tag}").into_bytes(), path_arg(file)]).ok()?.out;
        (!out.is_empty()).then_some(out)
    }
}

/// On Windows it comes with the app. Arch keeps it in a folder that apps started from a menu do not always know about.
pub fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RETAG_EXIFTOOL") {
        return Some(p.into());
    }
    let name = if cfg!(windows) { "exiftool.exe" } else { "exiftool" };
    let own = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("exiftool"))).filter(|_| cfg!(windows));
    let known = ["/usr/bin/vendor_perl", "/usr/bin", "/usr/local/bin"].map(PathBuf::from);
    let path = std::env::var_os("PATH").unwrap_or_default();
    own.into_iter().chain(std::env::split_paths(&path)).chain(known).map(|d| d.join(name)).find(|p| p.is_file())
}
