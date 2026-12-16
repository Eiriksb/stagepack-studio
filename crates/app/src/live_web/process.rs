//! A command a talk's web page starts, run as a tree of its own so it can be ended whole: on Unix
//! in a process group of its own, ended with `killpg`, with a guard in it that ends it if the app
//! dies without doing so ([`super::guard`]); on Windows in a Job object that ends every process in
//! it when it's closed, which the app's death does too. What it prints is read as it comes, and only its last line
//! that isn't blank is kept, to say why it stopped.

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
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
    /// How it ended (exit 0 or not), once seen.
    exit: Option<bool>,
    /// Whether the leader has been reaped: after that nothing is sent to its group.
    reaped: bool,
    /// What ends the tree if the app dies first, until the app ends it itself.
    #[cfg(unix)]
    guard: Option<super::guard::Guard>,
    /// Every process it starts is in this job, kept until the tree is ended, so a service left
    /// behind by a first process that has ended lives on until the show ends.
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Running {
    /// Starts `program` with `args` in `folder`, in a tree of its own. With `keep_output`, what it
    /// prints is read for its last line; otherwise it goes nowhere. If the app dies, it may still
    /// finish by itself until `to_finish` after its start, and is ended then (on Windows it's
    /// ended with the app, whatever `to_finish` is).
    pub(crate) fn start(program: &str, args: &[String], folder: &Path, keep_output: bool, to_finish: Duration) -> std::io::Result<Running> {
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
        #[cfg(unix)]
        let guard = match super::guard::Guard::start(child.id(), to_finish) {
            Ok(guard) => guard,
            Err(error) => {
                // A tree nothing would end were the app to die isn't left running.
                // SAFETY: the leader is held unreaped, so the group's id is still its own.
                unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
                let _ = child.wait();
                return Err(std::io::Error::new(error.kind(), format!("the guard that ends it with the app couldn't start: {error}")));
            }
        };
        #[cfg(not(unix))]
        let _ = to_finish;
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
            exit: None,
            reaped: false,
            #[cfg(unix)]
            guard,
            #[cfg(windows)]
            job,
        })
    }

    /// Whether it has ended, and if so whether with exit 0. On Unix the leader is only looked at,
    /// never reaped, until [`Self::finish_ending`]: while it's held its id can't be given to
    /// another process, so its group's id stays this show's for as long as the show lasts.
    pub(crate) fn exited(&mut self) -> Option<bool> {
        if self.exit.is_none() {
            self.exit = self.look();
        }
        self.exit
    }

    #[cfg(unix)]
    fn look(&mut self) -> Option<bool> {
        if self.reaped {
            return Some(false);
        }
        // SAFETY: a zeroed siginfo_t is a valid one to be written into; waitid with WNOWAIT only
        // reports on the child this holds, and leaves it to be reaped later.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            if libc::waitid(libc::P_PID, self.child.id() as libc::id_t, &mut info, flags) != 0 || info.si_pid() == 0 {
                return None;
            }
            Some(info.si_code == libc::CLD_EXITED && info.si_status() == 0)
        }
    }

    #[cfg(not(unix))]
    fn look(&mut self) -> Option<bool> {
        self.child.try_wait().ok().flatten().map(|status| status.success())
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

    /// Asks the whole tree to end, whether or not its first process has: on Unix TERM to its
    /// group; on Windows, where there is no asking, every process in its job is ended at once.
    pub(crate) fn ask_to_end(&mut self) {
        if self.reaped {
            return;
        }
        #[cfg(unix)]
        // SAFETY: killpg only sends a signal, to the group this started, whose leader is still
        // held unreaped, so the group's id can't be anyone else's.
        unsafe {
            libc::killpg(self.child.id() as libc::pid_t, libc::SIGTERM);
        }
        #[cfg(windows)]
        match self.job.take() {
            Some(job) => job.end(),
            None => {
                let _ = self.child.kill();
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = self.child.kill();
        }
    }

    /// After [`Self::ask_to_end`]: waits until `until` for the tree to end, makes whatever is left
    /// end, and reaps the leader.
    pub(crate) fn finish_ending(&mut self, until: Instant) {
        if self.reaped {
            return;
        }
        #[cfg(unix)]
        {
            let group = self.child.id() as libc::pid_t;
            while self.exited().is_none() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.exited().is_none() {
                // SAFETY: the leader is alive, so the group's id is still its own. The guard,
                // in the group, goes with it.
                unsafe { libc::killpg(group, libc::SIGKILL) };
                if let Some(guard) = self.guard.take() {
                    guard.reap();
                }
                let _ = self.child.wait();
                self.reaped = true;
                return;
            }
            // The app ends the rest itself: the guard is sent away first, while the leader is
            // still held, so nothing it does could reach another group, and so the group is
            // empty once the tree is.
            if let Some(guard) = self.guard.take() {
                guard.send_away();
            }
            // The leader is reaped only now. While anyone is left in its group the id stays
            // the group's, so the group can be watched until it's empty.
            let _ = self.child.wait();
            self.reaped = true;
            // SAFETY: signal 0 sends nothing; it only says whether anyone is left in the group.
            while unsafe { libc::killpg(group, 0) } == 0 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            // SAFETY: the group had someone in it just now, so its id is still the group's. (An id
            // is given out again only once no process has it; the window is the call itself.)
            unsafe {
                if libc::killpg(group, 0) == 0 {
                    libc::killpg(group, libc::SIGKILL);
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = until;
            let _ = self.child.wait();
            self.reaped = true;
        }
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
