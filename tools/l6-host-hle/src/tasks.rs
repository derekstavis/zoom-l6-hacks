//! FreeRTOS tasks payloads create, run as the single-core scheduler runs
//! them: the highest-priority ready task runs until it blocks.
//!
//! A task blocks inside a payload's call to a blocking service. Payload
//! modules that import one are built with binaryen's asyncify transform, so
//! the HLE can unwind the task's wasm frames into a buffer when it blocks
//! and rewind them when it resumes, exactly where it stopped. Each task runs
//! on its own shadow stack, which the module's exported `__stack_pointer`
//! selects.
//!
//! A task can only be suspended while its frames are all wasm: it blocks in
//! a service its own module called directly from the task. A blocking call
//! made anywhere else, such as a hook the firmware runs, waits in place: the
//! ready tasks run nested until the call can return.

use crate::Error;
use crate::machine::State;
use crate::memory::Guest;
use std::collections::BTreeMap;
use wasmtime::{Global, Instance, StoreContextMut, Table, TypedFunc, Val};

/// Services a task can block in, as payloads import them.
pub const BLOCKING_IMPORTS: [&str; 1] = ["xQueueSemaphoreTake"];

/// The asyncify transform's states, other than normal.
const UNWINDING: i32 = 1;
const REWINDING: i32 = 2;

/// FreeRTOS's "wait forever" timeout.
pub const PORT_MAX_DELAY: u32 = u32::MAX;

/// Where the HLE keeps tasks' shadow stacks and unwind buffers: guest
/// memory no firmware or payload address reaches, after the stock records.
const REGION: u32 = 0x00a0_0000;
const REGION_END: u32 = 0x0100_0000;
const STACK_BYTES: u32 = 0x1_0000;
const UNWIND_BYTES: u32 = 0x4000;
const TASK_BYTES: u32 = STACK_BYTES + UNWIND_BYTES;

/// A payload module's asyncify exports and stack pointer.
#[derive(Clone)]
pub struct Context {
    start_unwind: TypedFunc<i32, ()>,
    stop_unwind: TypedFunc<(), ()>,
    start_rewind: TypedFunc<i32, ()>,
    stop_rewind: TypedFunc<(), ()>,
    get_state: TypedFunc<(), i32>,
    stack_pointer: Global,
}

impl Context {
    /// The module's context, if it was built to suspend tasks.
    pub fn of(cx: &mut StoreContextMut<'_, State>, instance: &Instance) -> Option<Self> {
        Some(Self {
            start_unwind: instance
                .get_typed_func(&mut *cx, "asyncify_start_unwind")
                .ok()?,
            stop_unwind: instance
                .get_typed_func(&mut *cx, "asyncify_stop_unwind")
                .ok()?,
            start_rewind: instance
                .get_typed_func(&mut *cx, "asyncify_start_rewind")
                .ok()?,
            stop_rewind: instance
                .get_typed_func(&mut *cx, "asyncify_stop_rewind")
                .ok()?,
            get_state: instance
                .get_typed_func(&mut *cx, "asyncify_get_state")
                .ok()?,
            stack_pointer: instance.get_global(&mut *cx, "__stack_pointer")?,
        })
    }
}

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
    /// The task function, as a table index.
    pub entry: u32,
    pub name: String,
    pub stack_words: u32,
    pub parameter: u32,
    pub priority: u32,
    pub tcb: u32,
    pub run: Run,
    started: bool,
    /// Its shadow stack pointer while suspended.
    stack_pointer: u32,
    /// Its asyncify buffer: a start and an end word, then the data.
    unwind: u32,
    /// Host service frames active when it was entered.
    depth: u32,
}

impl Task {
    /// A new ready task in slot `index` of the task region.
    pub fn new(
        index: usize,
        payload: String,
        entry: u32,
        name: String,
        stack_words: u32,
        parameter: u32,
        priority: u32,
        tcb: u32,
    ) -> Result<Self, Error> {
        let base = REGION + index as u32 * TASK_BYTES;
        if base + TASK_BYTES > REGION_END {
            return Err(Error::Unsupported {
                service: format!("task {}", index + 1),
                payload,
            });
        }
        Ok(Self {
            payload,
            entry,
            name,
            stack_words,
            parameter,
            priority,
            tcb,
            run: Run::Ready { resume: None },
            started: false,
            stack_pointer: base + STACK_BYTES,
            unwind: base + STACK_BYTES,
            depth: 0,
        })
    }
}

/// Whether the current task is continuing in a call from `payload`: then
/// the call returns what the task resumes with.
pub fn resumed(cx: &mut StoreContextMut<'_, State>, payload: &str) -> Result<Option<u32>, Error> {
    let Some(index) = cx.data().current_task else {
        return Ok(None);
    };
    let task = &cx.data().tasks[index];
    if task.payload != payload {
        return Ok(None);
    }
    let Some(context) = cx.data().contexts.get(payload).cloned() else {
        return Ok(None);
    };
    if context
        .get_state
        .call(&mut *cx, ())
        .map_err(trap(payload))?
        != REWINDING
    {
        return Ok(None);
    }
    context
        .stop_rewind
        .call(&mut *cx, ())
        .map_err(trap(payload))?;
    let task = &mut cx.data_mut().tasks[index];
    let Run::Ready { resume } = task.run else {
        return Ok(None);
    };
    task.run = Run::Running;
    Ok(Some(resume.unwrap_or(0)))
}

/// The current task, called from `payload`, blocks on `semaphore` for
/// `ticks`: suspend it if it can be. `true` if it is unwinding.
pub fn suspend(
    cx: &mut StoreContextMut<'_, State>,
    payload: &str,
    semaphore: u32,
    ticks: u32,
) -> Result<bool, Error> {
    let Some(index) = cx.data().current_task else {
        return Ok(false);
    };
    let task = &cx.data().tasks[index];
    if task.payload != payload || cx.data().service_depth != task.depth + 1 {
        return Ok(false);
    }
    let Some(context) = cx.data().contexts.get(payload).cloned() else {
        return Ok(false);
    };
    let now = cx.data().now_ms;
    let deadline = (ticks != PORT_MAX_DELAY).then(|| now + u64::from(ticks));
    let task = &mut cx.data_mut().tasks[index];
    task.run = Run::Blocked {
        semaphore,
        deadline,
    };
    let unwind = task.unwind;
    let memory = cx.data().memory.expect("a running machine has memory");
    let mut guest = Guest::new(memory.data_mut(&mut *cx));
    guest.set_u32(unwind, unwind + 8)?;
    guest.set_u32(unwind + 4, unwind + UNWIND_BYTES)?;
    context
        .start_unwind
        .call(&mut *cx, unwind as i32)
        .map_err(trap(payload))?;
    Ok(true)
}

fn trap(payload: &str) -> impl Fn(wasmtime::Error) -> Error + '_ {
    move |error| crate::machine::trap(payload, error)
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
pub fn run(cx: &mut StoreContextMut<'_, State>, table: Table) -> Result<(), Error> {
    loop {
        wake(cx.data_mut());
        let state = cx.data();
        let next = (0..state.tasks.len())
            .filter(|&index| {
                matches!(state.tasks[index].run, Run::Ready { .. })
                    && Some(index) != state.current_task
            })
            .max_by_key(|&index| (state.tasks[index].priority, std::cmp::Reverse(index)));
        let Some(index) = next else {
            return Ok(());
        };
        step(cx, table, index)?;
    }
}

/// Run task `index` until it blocks or ends.
fn step(cx: &mut StoreContextMut<'_, State>, table: Table, index: usize) -> Result<(), Error> {
    let task = cx.data().tasks[index].clone();
    let context = cx.data().contexts.get(&task.payload).cloned();
    let func = match table.get(&mut *cx, u64::from(task.entry)) {
        Some(wasmtime::Ref::Func(Some(func))) => func,
        _ => {
            return Err(Error::Unsupported {
                service: format!("task {} at {:#x}", task.name, task.entry),
                payload: task.payload,
            });
        }
    };
    if task.started && context.is_none() {
        return Err(Error::Unsupported {
            service: format!("resuming task {}", task.name),
            payload: task.payload,
        });
    }
    let memory = cx.data().memory.expect("a running machine has memory");
    let current_tcb = firmware_api::l6max::pxCurrentTCB;
    let previous_tcb = Guest::new(memory.data_mut(&mut *cx)).u32(current_tcb)?;
    Guest::new(memory.data_mut(&mut *cx)).set_u32(current_tcb, task.tcb)?;
    let previous_task = cx.data_mut().current_task.replace(index);
    let previous_stack = match &context {
        Some(context) => {
            let previous = context.stack_pointer.get(&mut *cx);
            context
                .stack_pointer
                .set(&mut *cx, Val::I32(task.stack_pointer as i32))
                .map_err(trap(&task.payload))?;
            Some(previous)
        }
        None => None,
    };
    let depth = cx.data().service_depth;
    {
        let task = &mut cx.data_mut().tasks[index];
        task.depth = depth;
        if !task.started {
            task.started = true;
            task.run = Run::Running;
        }
    }
    let result = (|| {
        if task.started {
            let context = context.as_ref().expect("checked above");
            context
                .start_rewind
                .call(&mut *cx, task.unwind as i32)
                .map_err(trap(&task.payload))?;
        }
        func.call(&mut *cx, &[Val::I32(task.parameter as i32)], &mut [])
            .map_err(trap(&task.payload))?;
        let unwinding = match &context {
            Some(context) => {
                context
                    .get_state
                    .call(&mut *cx, ())
                    .map_err(trap(&task.payload))?
                    == UNWINDING
            }
            None => false,
        };
        if unwinding {
            let context = context.as_ref().expect("unwinding needs a context");
            context
                .stop_unwind
                .call(&mut *cx, ())
                .map_err(trap(&task.payload))?;
            let pointer = crate::machine::word(&context.stack_pointer.get(&mut *cx));
            cx.data_mut().tasks[index].stack_pointer = pointer;
        } else {
            cx.data_mut().tasks[index].run = Run::Ended;
        }
        Ok::<(), Error>(())
    })();
    if let (Some(context), Some(previous)) = (&context, previous_stack) {
        context
            .stack_pointer
            .set(&mut *cx, previous)
            .map_err(trap(&task.payload))?;
    }
    cx.data_mut().current_task = previous_task;
    Guest::new(memory.data_mut(&mut *cx)).set_u32(current_tcb, previous_tcb)?;
    result
}

/// The payload modules' contexts, by payload.
pub type Contexts = BTreeMap<String, Context>;

/// Apply the asyncify transform to a module that imports a blocking
/// service, so its tasks can be suspended.
pub fn instrument(name: &str, wasm: &[u8], imports: &[String]) -> Result<Vec<u8>, Error> {
    let blocking: Vec<String> = imports
        .iter()
        .filter(|import| BLOCKING_IMPORTS.contains(&import.as_str()))
        .map(|import| format!("l6.{import}"))
        .collect();
    if blocking.is_empty() {
        return Ok(wasm.to_vec());
    }
    let directory = std::env::temp_dir().join(format!("l6-host-hle-{}", std::process::id()));
    std::fs::create_dir_all(&directory).map_err(io(name))?;
    let stem = name.replace(['/', '+', '@'], "_");
    let (input, output) = (
        directory.join(format!("{stem}.wasm")),
        directory.join(format!("{stem}.async.wasm")),
    );
    std::fs::write(&input, wasm).map_err(io(name))?;
    let result = wasm_opt::OptimizationOptions::new_opt_level_0()
        .add_pass(wasm_opt::Pass::Asyncify)
        .set_pass_arg("asyncify-imports", &blocking.join(","))
        .run(&input, &output)
        .map_err(|error| Error::Payload(format!("{name}: asyncify: {error}")))
        .and_then(|()| std::fs::read(&output).map_err(io(name)));
    let _ = std::fs::remove_dir_all(&directory);
    result
}

fn io(name: &str) -> impl Fn(std::io::Error) -> Error + '_ {
    move |error| Error::Payload(format!("{name}: {error}"))
}
