//! FreeRTOS: the heap, critical sections, counting semaphores and task
//! creation, as the L6max 1.10 and L6 1.20 ports implement them.

use super::{Call, Service};
use crate::Error;
use crate::heap::Owner;
use firmware_api::{l6, l6max};

/// `xQueueGenericCreate`'s allocation: the 80-byte `Queue_t`, and no storage
/// for a semaphore.
const QUEUE_BYTES: u32 = 80;
const TCB_BYTES: u32 = 148;

/// Where the heap records the queue allocation, then `xTaskCreate`'s stack
/// and its TCB, as their callers.
fn callers(model: l6fw::Model) -> [u32; 3] {
    match model {
        l6fw::Model::L6 => [
            l6::queue_create_alloc_return,
            l6::task_create_stack_alloc_return,
            l6::task_create_tcb_alloc_return,
        ],
        l6fw::Model::L6max => [
            l6max::semaphore_create_alloc_return,
            l6max::task_create_stack_alloc_return,
            l6max::task_create_tcb_alloc_return,
        ],
    }
}

pub const PD_PASS: u32 = 1;
const PD_FAIL: u32 = 0;

/// A counting semaphore a payload created.
#[derive(Clone, Debug)]
pub struct Semaphore {
    pub handle: u32,
    pub maximum: u32,
    pub count: u32,
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "pvPortMalloc" => malloc,
        "vPortFree" => free,
        "vPortEnterCritical" => enter_critical,
        "vPortExitCritical" => exit_critical,
        "xQueueCreateCountingSemaphore" => create_counting_semaphore,
        "xQueueGenericSend" => give,
        "xQueueSemaphoreTake" => take,
        "vQueueDelete" => delete_queue,
        "xTaskCreate" => create_task,
        _ => return None,
    })
}

fn malloc(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let owner = Owner::Payload(call.payload.to_owned());
    let (mut guest, state) = call.parts();
    let pointer = state.heap.malloc(&mut guest, args[0], owner)?;
    Ok(Some(pointer))
}

fn free(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (mut guest, state) = call.parts();
    state.heap.free(&mut guest, args[0])?;
    Ok(None)
}

fn enter_critical(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    call.state().critical_nesting += 1;
    Ok(None)
}

fn exit_critical(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    call.state().critical_nesting =
        call.state()
            .critical_nesting
            .checked_sub(1)
            .ok_or_else(|| Error::Trap {
                payload: call.payload.to_owned(),
                reason: "vPortExitCritical without a matching enter".into(),
            })?;
    Ok(None)
}

fn service_malloc(call: &mut Call, caller: u32, request: u32) -> Result<u32, Error> {
    let owner = Owner::Service {
        caller,
        payload: call.payload.to_owned(),
    };
    let (mut guest, state) = call.parts();
    state.heap.malloc(&mut guest, request, owner)
}

/// `xQueueCreateCountingSemaphore(max, initial)`.
fn create_counting_semaphore(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (maximum, count) = (args[0], args[1]);
    if maximum == 0 || count > maximum {
        return Ok(Some(0));
    }
    let handle = service_malloc(call, callers(call.model())[0], QUEUE_BYTES)?;
    if handle != 0 {
        call.state().semaphores.push(Semaphore {
            handle,
            maximum,
            count,
        });
    }
    Ok(Some(handle))
}

fn semaphore<'a>(call: &'a mut Call, handle: u32) -> Result<&'a mut Semaphore, Error> {
    let payload = call.payload.to_owned();
    call.state()
        .semaphores
        .iter_mut()
        .find(|semaphore| semaphore.handle == handle)
        .ok_or_else(|| Error::Trap {
            payload,
            reason: format!("{handle:#010x} is not a semaphore"),
        })
}

/// `xQueueGenericSend(queue, item, ticks, position)` on a semaphore: give.
fn give(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let semaphore = semaphore(call, args[0])?;
    Ok(Some(if semaphore.count < semaphore.maximum {
        semaphore.count += 1;
        PD_PASS
    } else {
        PD_FAIL
    }))
}

/// `xQueueSemaphoreTake(queue, ticks)`. A task that must wait blocks until
/// the semaphore is given or `ticks` pass; other callers wait in place
/// while ready tasks run.
fn take(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (handle, ticks) = (args[0], args[1]);
    let payload = call.payload.to_owned();
    if try_take(call, handle)? {
        return Ok(Some(PD_PASS));
    }
    if ticks == 0 {
        return Ok(Some(PD_FAIL));
    }
    // The task continues with what `tasks::wake` gives it.
    if call.suspend(handle, ticks) {
        return Ok(None);
    }
    call.run_tasks()?;
    if try_take(call, handle)? {
        Ok(Some(PD_PASS))
    } else if ticks != crate::tasks::PORT_MAX_DELAY {
        Ok(Some(PD_FAIL))
    } else {
        Err(Error::Unsupported {
            service: "waiting forever outside a task for a semaphore no task gives".into(),
            payload,
        })
    }
}

fn try_take(call: &mut Call, handle: u32) -> Result<bool, Error> {
    let semaphore = semaphore(call, handle)?;
    Ok(if semaphore.count > 0 {
        semaphore.count -= 1;
        true
    } else {
        false
    })
}

fn delete_queue(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    semaphore(call, args[0])?;
    call.state()
        .semaphores
        .retain(|semaphore| semaphore.handle != args[0]);
    let (mut guest, state) = call.parts();
    state.heap.free(&mut guest, args[0])?;
    Ok(None)
}

/// `xTaskCreate(entry, name, stack_words, parameter, priority, handle)`.
fn create_task(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let [entry, name, stack_words, parameter, priority, handle] = args[..6] else {
        unreachable!("xTaskCreate takes six arguments");
    };
    let stack = service_malloc(call, callers(call.model())[1], stack_words * 4)?;
    if stack == 0 {
        return Ok(Some(PD_FAIL));
    }
    let tcb = service_malloc(call, callers(call.model())[2], TCB_BYTES)?;
    if tcb == 0 {
        let (mut guest, state) = call.parts();
        state.heap.free(&mut guest, stack)?;
        return Ok(Some(PD_FAIL));
    }
    if handle != 0 {
        call.guest().set_u32(handle, tcb)?;
    }
    let name = call.guest().text(name, 16).unwrap_or_default();
    let payload = call.payload.to_owned();
    let index = call.state().tasks.len();
    let task = crate::tasks::Task::new(
        index,
        payload,
        entry,
        name,
        stack,
        stack_words,
        parameter,
        priority,
        tcb,
    );
    call.state().tasks.push(task);
    Ok(Some(PD_PASS))
}
