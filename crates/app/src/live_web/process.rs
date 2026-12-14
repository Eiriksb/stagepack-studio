//! A command a talk's web page starts, run as a tree of its own so it can be ended whole: on Unix
//! in a process group of its own, ended with `killpg`; on Windows in a Job object that ends every
//! process in it when it's closed. What it prints is read as it comes, and only its last line
//! that isn't blank is kept, to say why it stopped.

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The most of one line that is kept.
const MOST_LINE_BYTES: usize = 4096;

/// The last line that isn't blank, of what both outputs printed.
#[derive(Default)]
struct LastLine {
    /// The line being printed, not yet ended.
    partial: Vec<u8>,
    last: Option<String>,
}

impl LastLine {
    fn take_in(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                self.end_line();
            } else if self.partial.len() < MOST_LINE_BYTES {
                self.partial.push(byte);
            }
        }
    }

    fn end_line(&mut self) {
        let line = String::from_utf8_lossy(&self.partial).trim().to_string();
        self.partial.clear();
        if !line.is_empty() {
            self.last = Some(line);
        }
    }
}

/// A command started, with what it last printed.
pub(crate) struct Running {
    child: Child,
    last: Arc<Mutex<LastLine>>,
    readers: Vec<JoinHandle<()>>,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Running {
    /// Starts `program` with `args` in `folder`, in a tree of its own. With `keep_output`, what it
    /// prints is read for its last line; otherwise it goes nowhere.
    pub(crate) fn start(program: &str, args: &[String], folder: &Path, keep_output: bool) -> std::io::Result<Running> {
        let mut command = Command::new(program);
        command.args(args).current_dir(folder).stdin(Stdio::null());
        if keep_output {
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
        } else {
            command.stdout(Stdio::null()).stderr(Stdio::null());
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            /// No console window of its own.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = job::Job::holding(&child);
        let last = Arc::new(Mutex::new(LastLine::default()));
        let mut readers = Vec::new();
        let outputs: [Option<Box<dyn std::io::Read + Send>>; 2] = [
            child.stdout.take().map(|out| Box::new(out) as Box<dyn std::io::Read + Send>),
            child.stderr.take().map(|err| Box::new(err) as Box<dyn std::io::Read + Send>),
        ];
        for mut output in outputs.into_iter().flatten() {
            let last = last.clone();
            let reader = std::thread::Builder::new().name("web-run-output".into()).spawn(move || {
                let mut chunk = [0u8; 4096];
                loop {
                    match output.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => last.lock().unwrap_or_else(|poison| poison.into_inner()).take_in(&chunk[..read]),
                    }
                }
            });
            if let Ok(reader) = reader {
                readers.push(reader);
            }
        }
        Ok(Running {
            child,
            last,
            readers,
            #[cfg(windows)]
            job,
        })
    }

    /// How it ended, if it has.
    pub(crate) fn exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Whether everything it printed has been read: both outputs have closed.
    pub(crate) fn output_read(&self) -> bool {
        self.readers.iter().all(JoinHandle::is_finished)
    }

    /// The last line that isn't blank of what it printed, a line not yet ended included.
    pub(crate) fn last_line(&self) -> Option<String> {
        let mut last = self.last.lock().unwrap_or_else(|poison| poison.into_inner());
        if !last.partial.is_empty() {
            last.end_line();
        }
        last.last.clone()
    }

    /// Waits up to `long` for it to end by itself; says whether it did.
    pub(crate) fn wait_for(&mut self, long: Duration) -> bool {
        let until = Instant::now() + long;
        loop {
            if self.exited().is_some() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ends the whole tree: asks it to end, and after `grace` makes it. On Windows there is no
    /// asking, so the tree is ended at once.
    pub(crate) fn end_tree(&mut self, grace: Duration) {
        #[cfg(unix)]
        {
            let group = self.child.id() as libc::pid_t;
            // SAFETY: killpg only sends a signal, to the group this started. Its leader is still
            // held unreaped (the caller saw it running), so the group's id is still its own.
            unsafe { libc::killpg(group, libc::SIGTERM) };
            let until = Instant::now() + grace;
            let mut gone = false;
            while Instant::now() < until && !gone {
                gone = self.group_gone(group);
                if !gone {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            if !gone {
                // SAFETY: the group still had someone in it a moment ago, so its id is still its
                // own (an id is used again only once no process has it).
                unsafe { libc::killpg(group, libc::SIGKILL) };
            }
            let _ = self.child.wait();
        }
        #[cfg(windows)]
        {
            let _ = grace;
            match self.job.take() {
                Some(job) => job.end(),
                None => {
                    let _ = self.child.kill();
                }
            }
            let _ = self.child.wait();
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = grace;
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// Whether the leader has ended and nothing is left in its group.
    #[cfg(unix)]
    fn group_gone(&mut self, group: libc::pid_t) -> bool {
        if self.child.try_wait().ok().flatten().is_none() {
            return false;
        }
        // SAFETY: signal 0 sends nothing; it only says whether the group has anyone left in it.
        unsafe { libc::killpg(group, 0) != 0 }
    }
}

#[cfg(windows)]
mod job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    /// A Job object that ends every process in it when its last handle is closed.
    pub(super) struct Job(HANDLE);

    // SAFETY: a job's handle may be used from any thread.
    unsafe impl Send for Job {}

    impl Job {
        /// A new job holding `child`, or none if one can't be made: then only the child itself
        /// can be ended.
        pub(super) fn holding(child: &std::process::Child) -> Option<Job> {
            use std::os::windows::io::AsRawHandle as _;
            // SAFETY: plain calls with no security attributes and no name; the handle made is
            // closed by this job's drop.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let job = Job(handle);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set == 0 || AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                    return None;
                }
                Some(job)
            }
        }

        /// Ends every process in the job.
        pub(super) fn end(self) {
            // SAFETY: the handle is this job's own and open.
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is this job's own; closing it ends what's left in the job.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_line_that_isnt_blank_is_kept() {
        let mut last = LastLine::default();
        last.take_in(b"one\r\ntwo\n   \n\n");
        assert_eq!(last.last.as_deref(), Some("two"));
        last.take_in(b"thr");
        last.take_in(b"ee\n");
        assert_eq!(last.last.as_deref(), Some("three"));
        last.take_in(&vec![b'x'; MOST_LINE_BYTES * 2]);
        last.end_line();
        assert_eq!(last.last.as_ref().map(String::len), Some(MOST_LINE_BYTES));
    }
}
