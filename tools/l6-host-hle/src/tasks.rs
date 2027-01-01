//! FreeRTOS tasks payloads create, run as the single-core scheduler runs
//! them: the highest-priority ready task runs until it blocks.
//!
//! Each task runs on the stack `xTaskCreate` allocated for it. A task blocks
//! in a call it made straight to a blocking service: its registers are kept
//! and it continues from that call when it is woken, with the call's result.
//! A blocking call made anywhere else, such as from a hook the firmware runs,
//! waits in place: the ready tasks run nested until the call can return.
use crate::Error;
use crate::arm::Cpu;
use crate::exec::{self, Core, Ran};
use crate::machine::State;

/// FreeRTOS's "wait forever" timeout.
pub const PORT_MAX_DELAY: u32 = u32::MAX;

/// What a task is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// Ready; `resume` is what its blocking call returns when it continues.
    Ready { resume: Option<u32> },
    /// Waiting for a semaphore, until `deadline` (guest ms) if any.
    Blocked {
        semaphore: u32,
        deadline: Option<u64>,
    },
    /// Running now.
    Running,
    /// Its function returned.
    Ended,
}

/// A task a payload created.
#[derive(Clone, Debug)]
pub struct Task {
    pub payload: String,
    /// The task function.
    pub entry: u32,
    pub name: String,
    /// The stack `xTaskCreate` allocated, and its length in words.
    pub stack: u32,
    pub stack_words: u32,
    pub parameter: u32,
    pub priority: u32,
    pub tcb: u32,
    pub run: Run,
    /// Its registers while it is blocked, once it has run.
    context: Option<Cpu>,
    /// Payload frames a model ran inside when it was entered.
    depth: usize,
}

impl Task {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        _index: usize,
        payload: String,
        entry: u32,
        name: String,
        stack: u32,
        stack_words: u32,
        parameter: u32,
        priority: u32,
        tcb: u32,
    ) -> Self {
        Self {
            payload,
            entry,
            name,
            stack,
            stack_words,
            parameter,
            priority,
            tcb,
            run: Run::Ready { resume: None },
            context: None,
            depth: 0,
        }
    }
}

/// The current task blocks on `semaphore` for `ticks`, if the blocking call
/// came straight from its own code. `true` if it blocked.
pub fn suspend(core: &mut Core, semaphore: u32, ticks: u32) -> bool {
    let Some(index) = core.state.current_task else {
        return false;
    };
    // The model runs inside the task's frame alone.
    if core.exec.frames.len() != core.state.tasks[index].depth + 1 {
        return false;
    }
    let now = core.state.now_ms;
    let deadline = (ticks != PORT_MAX_DELAY).then(|| now + u64::from(ticks));
    core.state.tasks[index].run = Run::Blocked {
        semaphore,
        deadline,
    };
    core.state.suspending = true;
    true
}

/// Make tasks whose semaphore is available or whose wait has timed out
/// ready, taking the semaphore for each, highest priority first.
fn wake(state: &mut State) {
    let now = state.now_ms;
    let mut order: Vec<usize> = (0..state.tasks.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(state.tasks[index].priority));
    for index in order {
        let Run::Blocked {
            semaphore,
            deadline,
        } = state.tasks[index].run
        else {
            continue;
        };
        let available = state
            .semaphores
            .iter_mut()
            .find(|candidate| candidate.handle == semaphore)
            .filter(|candidate| candidate.count > 0);
        if let Some(available) = available {
            available.count -= 1;
            state.tasks[index].run = Run::Ready {
                resume: Some(PD_PASS),
            };
        } else if deadline.is_some_and(|deadline| deadline <= now) {
            state.tasks[index].run = Run::Ready {
                resume: Some(PD_FAIL),
            };
        }
    }
}

const PD_PASS: u32 = 1;
const PD_FAIL: u32 = 0;

/// The earliest time a blocked task times out.
pub fn next_deadline(state: &State) -> Option<u64> {
    state
        .tasks
        .iter()
        .filter_map(|task| match task.run {
            Run::Blocked { deadline, .. } => deadline,
            _ => None,
        })
        .min()
}

/// Run ready tasks, highest priority first, until every task is blocked.
pub fn run(core: &mut Core) -> Result<(), Error> {
    loop {
        wake(&mut core.state);
        let state = &core.state;
        let next = (0..state.tasks.len())
            .filter(|&index| {
                matches!(state.tasks[index].run, Run::Ready { .. })
                    && Some(index) != state.current_task
            })
            .max_by_key(|&index| (state.tasks[index].priority, std::cmp::Reverse(index)));
        let Some(index) = next else {
            return Ok(());
        };
        step(core, index)?;
    }
}

/// Run task `index` until it blocks or ends.
fn step(core: &mut Core, index: usize) -> Result<(), Error> {
    let task = core.state.tasks[index].clone();
    let Run::Ready { resume } = task.run else {
        return Ok(());
    };
    let cpu = match task.context {
        Some(mut cpu) => {
            cpu.r[0] = resume.unwrap_or(0);
            cpu
        }
        None => {
            let top = (task.stack + task.stack_words * 4) & !7;
            exec::call_frame(core, task.entry, &[task.parameter], top, exec::TASK_EXIT)?
        }
    };
    let current_tcb = crate::sym!(core.state.model, pxCurrentTCB);
    let previous_tcb = core.guest().u32(current_tcb)?;
    core.guest().set_u32(current_tcb, task.tcb)?;
    let previous_task = core.state.current_task.replace(index);
    let depth = core.exec.frames.len();
    {
        let task = &mut core.state.tasks[index];
        task.depth = depth;
        task.run = Run::Running;
    }
    let result = exec::run(core, cpu, exec::TASK_EXIT);
    core.state.current_task = previous_task;
    core.guest().set_u32(current_tcb, previous_tcb)?;
    let task = &mut core.state.tasks[index];
    match result? {
        Ran::Returned(_) => {
            task.run = Run::Ended;
            task.context = None;
        }
        Ran::Suspended(cpu) => task.context = Some(cpu),
    }
    Ok(())
}
