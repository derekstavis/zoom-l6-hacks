//! The bounded job scheduler.
use std::{
    sync::{Condvar, Mutex},
    thread,
};

struct State {
    next: usize,
    running: usize,
    exclusive: bool,
    /// Jobs holding a guest slot, and jobs waiting for one.
    guests: usize,
    waiting: usize,
    error: Option<String>,
}

/// The guest slots of a run. A job does its host-side work freely and
/// enters the gate only to boot a guest.
pub(crate) struct Gate<'a> {
    state: &'a Mutex<State>,
    changed: &'a Condvar,
    limit: usize,
}

/// A held guest slot, released on drop.
pub(crate) struct Slot<'a>(&'a Gate<'a>);

impl Gate<'_> {
    /// Wait for a guest slot.
    pub(crate) fn enter(&self) -> Slot<'_> {
        let mut guard = self.state.lock().unwrap();
        guard.waiting += 1;
        while guard.guests >= self.limit {
            guard = self.changed.wait(guard).unwrap();
        }
        guard.waiting -= 1;
        guard.guests += 1;
        drop(guard);
        self.changed.notify_all();
        Slot(self)
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().guests -= 1;
        self.0.changed.notify_all();
    }
}

/// Run jobs on up to `workers` threads, of which at most `guests` boot a
/// guest at once through the [`Gate`] each job receives. A worker starts a
/// job only while fewer than `guests` jobs wait for a slot, so host-side
/// work runs at full width when guests are not the bottleneck and stays
/// just ahead of them when they are. An exclusive job starts only when no
/// other job is running and holds back later jobs until it finishes.
/// Results keep job order; `progress` receives the completed results so far.
pub(crate) fn schedule<J: Sync, R: Send>(
    jobs: &[J],
    workers: usize,
    guests: usize,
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
        waiting: 0,
        error: None,
    });
    let results = Mutex::new(jobs.iter().map(|_| None).collect::<Vec<Option<R>>>());
    let changed = Condvar::new();
    let gate = Gate {
        state: &state,
        changed: &changed,
        limit: guests,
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
            |_| false,
            |job, gate| {
                let now = host.fetch_add(1, Ordering::SeqCst) + 1;
                host_peak.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(10));
                host.fetch_sub(1, Ordering::SeqCst);
                // Every third job boots a guest.
                if job % 3 == 0 {
                    let _slot = gate.enter();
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
    fn scheduler_bounds_concurrency_and_isolates_exclusive_jobs() {
        let running = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let exclusive_overlap = AtomicUsize::new(0);
        let jobs: Vec<(usize, bool)> = (0..12).map(|i| (i, i % 5 == 4)).collect();
        let results = schedule(
            &jobs,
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
