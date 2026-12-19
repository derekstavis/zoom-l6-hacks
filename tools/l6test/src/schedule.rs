//! The bounded job scheduler.
use std::{
    sync::{Condvar, Mutex},
    thread,
};

struct State {
    next: usize,
    running: usize,
    exclusive: bool,
    /// Jobs holding a guest slot, cores held, and jobs waiting for either.
    guests: usize,
    cores: usize,
    waiting: usize,
    error: Option<String>,
}

/// What a job's execution needs from the machine.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Work {
    /// A guest: a guest slot and its share of the cores.
    Guest,
    /// Host work that boots no guest, such as the patch-parity case: its
    /// share of the cores only.
    Host,
}

/// A run's guest slots and cores. A job prepares its fixture freely and
/// enters the gate to execute: at most `limit` guests at once, and every
/// execution holds `share` of the `cores`, so host-only work cannot slow the
/// guests running beside it.
pub(crate) struct Gate<'a> {
    state: &'a Mutex<State>,
    changed: &'a Condvar,
    limit: usize,
    cores: usize,
    share: usize,
}

/// A held execution slot, released on drop.
pub(crate) struct Slot<'a>(&'a Gate<'a>, Work);

impl Gate<'_> {
    /// The cores each execution holds; also the threads it may use.
    pub(crate) fn share(&self) -> usize {
        self.share
    }

    /// Wait until `work` may execute.
    pub(crate) fn enter(&self, work: Work) -> Slot<'_> {
        let mut guard = self.state.lock().unwrap();
        guard.waiting += 1;
        while (work == Work::Guest && guard.guests >= self.limit)
            || (guard.cores > 0 && guard.cores + self.share > self.cores)
        {
            guard = self.changed.wait(guard).unwrap();
        }
        guard.waiting -= 1;
        guard.guests += usize::from(work == Work::Guest);
        guard.cores += self.share;
        drop(guard);
        self.changed.notify_all();
        Slot(self, work)
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut guard = self.0.state.lock().unwrap();
        guard.guests -= usize::from(self.1 == Work::Guest);
        guard.cores -= self.0.share;
        drop(guard);
        self.0.changed.notify_all();
    }
}

/// Run jobs on up to `workers` threads, of which at most `guests` boot a
/// guest at once through the [`Gate`] each job receives; each execution
/// holds `cores / guests` of the machine's `cores`. A worker starts a job only
/// while fewer than `guests` jobs wait to execute, so fixture work runs at
/// full width when guests are not the bottleneck and stays just ahead of
/// them when they are. An exclusive job starts only when no
/// other job is running and holds back later jobs until it finishes.
/// Results keep job order; `progress` receives the completed results so far.
pub(crate) fn schedule<J: Sync, R: Send>(
    jobs: &[J],
    workers: usize,
    guests: usize,
    cores: usize,
    exclusive: impl Fn(&J) -> bool + Sync,
    run: impl Fn(&J, &Gate) -> R + Sync,
    progress: impl Fn(&[&R]) -> Result<(), String> + Sync,
) -> Result<Vec<R>, String> {
    let guests = guests.max(1);
    let state = Mutex::new(State {
        next: 0,
        running: 0,
        exclusive: false,
        guests: 0,
        cores: 0,
        waiting: 0,
        error: None,
    });
    let results = Mutex::new(jobs.iter().map(|_| None).collect::<Vec<Option<R>>>());
    let changed = Condvar::new();
    let cores = cores.max(1);
    let gate = Gate {
        state: &state,
        changed: &changed,
        limit: guests,
        cores,
        share: (cores / guests).max(1),
    };
    thread::scope(|scope| {
        for _ in 0..workers.max(guests).clamp(1, jobs.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let mut guard = state.lock().unwrap();
                    let index = loop {
                        if guard.next == jobs.len() || guard.error.is_some() {
                            return;
                        }
                        let exclusive = exclusive(&jobs[guard.next]);
                        if !guard.exclusive
                            && (guard.running == 0 || !exclusive)
                            && guard.waiting < guests
                        {
                            break guard.next;
                        }
                        guard = changed.wait(guard).unwrap();
                    };
                    let exclusive = exclusive(&jobs[index]);
                    guard.next += 1;
                    guard.running += 1;
                    guard.exclusive = exclusive;
                    drop(guard);
                    let result = run(&jobs[index], &gate);
                    let mut finished = results.lock().unwrap();
                    finished[index] = Some(result);
                    let error = progress(&finished.iter().flatten().collect::<Vec<_>>()).err();
                    drop(finished);
                    let mut guard = state.lock().unwrap();
                    guard.running -= 1;
                    guard.exclusive &= !exclusive;
                    if error.is_some() {
                        guard.error = error;
                    }
                    drop(guard);
                    changed.notify_all();
                }
            });
        }
    });
    if let Some(error) = state.into_inner().unwrap().error {
        return Err(error);
    }
    Ok(results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    #[test]
    fn host_work_runs_wide_while_guests_stay_bounded() {
        let host = AtomicUsize::new(0);
        let host_peak = AtomicUsize::new(0);
        let guests = AtomicUsize::new(0);
        let guest_peak = AtomicUsize::new(0);
        let jobs: Vec<usize> = (0..40).collect();
        let results = schedule(
            &jobs,
            8,
            2,
            8,
            |_| false,
            |job, gate| {
                let now = host.fetch_add(1, Ordering::SeqCst) + 1;
                host_peak.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(10));
                host.fetch_sub(1, Ordering::SeqCst);
                // Every third job boots a guest.
                if job % 3 == 0 {
                    let _slot = gate.enter(Work::Guest);
                    let now = guests.fetch_add(1, Ordering::SeqCst) + 1;
                    guest_peak.fetch_max(now, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(20));
                    guests.fetch_sub(1, Ordering::SeqCst);
                }
                *job
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(results, jobs);
        assert!(host_peak.load(Ordering::SeqCst) > 2);
        assert_eq!(guest_peak.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn host_executions_share_the_cores_with_guests() {
        let cores = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let jobs: Vec<usize> = (0..24).collect();
        schedule(
            &jobs,
            8,
            2,
            8,
            |_| false,
            |job, gate| {
                // Every other execution is host-only work.
                let work = if job % 2 == 0 {
                    Work::Host
                } else {
                    Work::Guest
                };
                let _slot = gate.enter(work);
                let now = cores.fetch_add(gate.share(), Ordering::SeqCst) + gate.share();
                peak.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(10));
                cores.fetch_sub(gate.share(), Ordering::SeqCst);
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(peak.load(Ordering::SeqCst), 8);
    }
    #[test]
    fn scheduler_bounds_concurrency_and_isolates_exclusive_jobs() {
        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let exclusive_overlap = AtomicUsize::new(0);
        let jobs: Vec<(usize, bool)> = (0..12).map(|i| (i, i % 5 == 4)).collect();
        let results = schedule(
            &jobs,
            3,
            3,
            3,
            |job| job.1,
            |job, _| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                if job.1 && now != 1 {
                    exclusive_overlap.fetch_add(1, Ordering::SeqCst);
                }
                thread::sleep(Duration::from_millis(20));
                if job.1 && running.load(Ordering::SeqCst) != 1 {
                    exclusive_overlap.fetch_add(1, Ordering::SeqCst);
                }
                running.fetch_sub(1, Ordering::SeqCst);
                job.0
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(results, (0..12).collect::<Vec<_>>());
        assert_eq!(peak.load(Ordering::SeqCst), 3);
        assert_eq!(exclusive_overlap.load(Ordering::SeqCst), 0);
    }
}
