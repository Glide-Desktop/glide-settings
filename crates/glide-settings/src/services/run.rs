use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use glide_config::process::Failure;

use super::bus::Follow;

use iced::Task;
use iced::futures::channel::oneshot;

pub const SETTLE_DELAY: Duration = Duration::from_millis(400);

type Due = Option<(Instant, u64)>;

#[derive(Debug, Default)]
pub(crate) struct Debounce {
    generation: Generation,
    due: Arc<Mutex<Due>>,
}

impl Debounce {
    pub fn schedule<M, F>(&mut self, message: F) -> Task<M>
    where
        M: Send + 'static,
        F: FnOnce(u64) -> M + Send + 'static,
    {
        let generation = self.generation.bump();
        if lock(&self.due).replace((Instant::now() + SETTLE_DELAY, generation)).is_some() {
            return Task::none();
        }
        let due = Arc::clone(&self.due);
        Task::perform(blocking(move || settled(&due)), move |settled| message(settled.unwrap_or_default()))
    }

    #[must_use]
    pub const fn is_current(&self, generation: u64) -> bool {
        self.generation.is_current(generation)
    }

    pub fn cancel(&mut self) {
        self.generation.bump();
    }
}

fn lock(due: &Mutex<Due>) -> MutexGuard<'_, Due> {
    due.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settled(due: &Mutex<Due>) -> u64 {
    loop {
        let mut pending = lock(due);
        let Some((deadline, generation)) = *pending else { return 0 };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            *pending = None;
            return generation;
        }
        drop(pending);
        std::thread::sleep(left);
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Generation(u64);

impl Generation {
    pub fn bump(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }

    #[must_use]
    pub const fn current(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn is_current(self, generation: u64) -> bool {
        self.0 == generation
    }
}

#[derive(Debug, Default)]
pub(crate) struct Jobs {
    pub(crate) loading: bool,
    stale: bool,
    pub(crate) pending: u32,
    pub(crate) generation: Generation,
    pub(crate) busy: Option<String>,
    pub(crate) error: Option<String>,
}

impl Jobs {
    pub(crate) fn begin(&mut self, busy: Option<String>) {
        self.busy = busy;
        self.error = None;
        self.generation.bump();
        self.loading = false;
        self.pending += 1;
    }

    pub(crate) fn finish(&mut self, result: Option<Result<String, String>>) {
        self.pending = self.pending.saturating_sub(1);
        if self.pending == 0 {
            self.busy = None;
        }
        if let Some(Err(err)) = result {
            self.error = Some(err);
        }
        self.generation.bump();
        self.loading = false;
    }

    pub(crate) fn start_loading(&mut self) -> Option<u64> {
        if self.loading || self.pending > 0 {
            return None;
        }
        self.loading = true;
        self.stale = false;
        Some(self.generation.current())
    }

    pub(crate) fn follow(&mut self, change: Follow) -> bool {
        self.stale |= self.loading && change == Follow::Changed;
        !self.loading
    }

    pub(crate) fn loaded(&mut self) -> bool {
        self.loading = false;
        std::mem::take(&mut self.stale)
    }
}

pub async fn blocking<T, F>(job: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(job());
    });
    receiver.await.ok()
}

/// Longer than any of the tools takes to answer (a Wi-Fi scan is the slowest); one that hangs must
/// not keep its page loading forever.
pub(crate) const READ_LIMIT: Duration = Duration::from_secs(30);

#[must_use]
pub fn output(program: &str, args: &[&str]) -> Option<String> {
    output_within(program, args, READ_LIMIT)
}

/// Without a deadline: changes may wait for the user's password or run until a window is closed.
pub fn status(program: &str, args: &[&str]) -> Result<String, String> {
    let result =
        Command::new(program).args(args).stdin(Stdio::null()).output().map_err(|err| format!("{program}: {err}"))?;
    settle(result.status.success(), &String::from_utf8_lossy(&result.stdout), &String::from_utf8_lossy(&result.stderr))
}

fn settle(success: bool, stdout: &str, stderr: &str) -> Result<String, String> {
    let stdout = stdout.trim().to_string();
    if success {
        return Ok(stdout);
    }
    let stderr = stderr.trim();
    Err(if stderr.is_empty() { stdout } else { stderr.to_string() })
}

struct Finished {
    success: bool,
    stdout: String,
    stderr: String,
}

fn run_within(program: &str, args: &[&str], deadline: Duration) -> Result<Finished, String> {
    run_command(program, Command::new(program).args(args), deadline)
}

fn run_command(program: &str, command: &mut Command, deadline: Duration) -> Result<Finished, String> {
    let output = glide_config::process::run(command, None, deadline).map_err(|failure| match failure {
        Failure::Spawn(err) => format!("{program}: {err}"),
        Failure::Timeout => format!("{program}: no answer in {}s", deadline.as_secs()),
    })?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok(Finished { success: output.status.success(), stdout: text(&output.stdout), stderr: text(&output.stderr) })
}

#[must_use]
pub fn output_within(program: &str, args: &[&str], deadline: Duration) -> Option<String> {
    run_within(program, args, deadline).ok().and_then(|finished| finished.success.then_some(finished.stdout))
}

pub fn status_within(program: &str, args: &[&str], deadline: Duration) -> Result<String, String> {
    let finished = run_within(program, args, deadline)?;
    settle(finished.success, &finished.stdout, &finished.stderr)
}

pub(crate) fn status_in_locale(
    locale: &str, program: &str, args: &[&str], deadline: Duration,
) -> Result<String, String> {
    let finished = run_command(program, Command::new(program).args(args).env("LC_ALL", locale), deadline)?;
    settle(finished.success, &finished.stdout, &finished.stderr)
}

pub use glide_config::on_path as available;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_timer_serves_every_change_and_answers_with_the_last() {
        let mut debounce = Debounce::default();
        let _task: Task<u64> = debounce.schedule(|generation| generation);
        let started = Instant::now();
        let due = Arc::clone(&debounce.due);
        let timer = std::thread::spawn(move || settled(&due));
        std::thread::sleep(SETTLE_DELAY / 2);
        let _task: Task<u64> = debounce.schedule(|generation| generation);
        let last = timer.join().expect("the timer ends");
        assert!(debounce.is_current(last));
        assert!(started.elapsed() >= SETTLE_DELAY + SETTLE_DELAY / 4);
        assert!(lock(&debounce.due).is_none());
        debounce.cancel();
        assert!(!debounce.is_current(last));
    }

    #[test]
    fn a_change_during_a_read_asks_for_another_read() {
        let mut jobs = Jobs::default();
        assert!(jobs.follow(Follow::Changed), "nothing is being read, so the change is read at once");
        assert!(jobs.start_loading().is_some());
        assert!(!jobs.follow(Follow::Started), "the running read already covers the start");
        assert!(!jobs.loaded());
        assert!(jobs.start_loading().is_some());
        assert!(!jobs.follow(Follow::Changed));
        assert!(jobs.loaded(), "the running read may have missed the change");
        assert!(jobs.start_loading().is_some());
        assert!(!jobs.loaded());
    }
}
