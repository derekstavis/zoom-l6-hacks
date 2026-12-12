//! Stock L6 code fingerprints for the terminal DIN dispatch probe.
//!
//! These checks identify the specific routines used by the probe; they do not
//! identify an entire firmware image and do not by themselves authorize writes.
use crate::freertos::TasksSnapshot;
use crate::qmp::QmpClient;
use firmware_api::l6;
use l6fw::Model;
use sha2::{Digest, Sha256};
use std::time::Instant;

const SITES: [(u32, &str); 15] = [
    (
        l6::main_task,
        "9d0c445f646bc7e572559aeb9dc3b28600a9784c0727894593be5c9db410de24",
    ),
    (
        l6::main_wait_call,
        "8607280004163853db92030e62f23090a3224674da42df2936cec2b6f77fcee1",
    ),
    (
        l6::main_wait_return,
        "703d2fece07f610931c80ae6ed76aa68c128e5d30fc11b544b2c86226fff48eb",
    ),
    (
        l6::main_state_return,
        "d3c07e7aade1a076a80da18488a0f623d6f7c4333e7cd11ac7e7cb0ddd7501cc",
    ),
    (
        l6::main_wait_give,
        "04fd9245351da8bc1bf98bce7f281fbef63d37a01177e2cf7a5849bc68b8f33a",
    ),
    (
        l6::main_event_queue_reader,
        "5ba657cc60da959e308441a4bdca68cf0340c5c845bea4709e0827329495e9dd",
    ),
    (
        l6::main_class2_event_handler,
        "5c262e1ceda619ca286812772f5e7d27c0249d5587e230b1855468c36313bd35",
    ),
    (
        l6::idle_loop,
        "f4870ac4ce0c3cb238f92e437a9f5511912eee645168943b43a0166622b85ba2",
    ),
    (
        l6::main_event_submit,
        "eb07464dbbd2039d059bf6099db705932802b8df6c2b40b6da4165c7189f62f6",
    ),
    (
        l6::mixer_set_eq,
        "221471178d24fd8db720e6aca331e6ebad448b768bd0d12f3ae15c156c76e69f",
    ),
    (
        l6::mixer_din_setter_1,
        "90489a80cb5fcec36600ee7e106b40b274bed5a87cad1de961282af16f0a00c8",
    ),
    (
        l6::mixer_din_setter_4,
        "42be10be6453dc31e9619d8246ceb30ae3bd71341fa97f1204312937c30b8f52",
    ),
    (
        l6::mixer_din_setter_6,
        "5756fc10401b331f01dd420360cd9b26188b7cbafdb2d64628907c9c64a0b82f",
    ),
    (
        l6::mixer_din_setter_7,
        "a584f0bbae046055d714abe91c8960a6b734f26a807d54d3fe49e53f8b7a1128",
    ),
    (
        l6::mixer_din_setter_8,
        "a6ed9bb4626e36ecb4e2829a84e46ca01347e02008fd26db3f43019a1753e154",
    ),
];

/// Verify all code sites under the caller's deadline before starting the probe.
pub fn verify_before_checked(
    qmp: &QmpClient,
    model: Model,
    deadline: Instant,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    verify_with(model, check, |address| {
        qmp.read_memory_before(0, address, 64, deadline)
            .map_err(|e| e.to_string())
    })
}

fn verify_with(
    model: Model,
    check: &dyn Fn() -> Result<(), String>,
    mut read: impl FnMut(u32) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    if model != Model::L6 {
        return Err("DIN dispatch requires L6 1.20".into());
    }
    for (address, expected) in SITES {
        check()?;
        let bytes = read(address)?;
        check()?;
        if format!("{:x}", Sha256::digest(&bytes)) != expected {
            return Err(format!("DIN dispatch code mismatch at {address:#x}"));
        }
    }
    Ok(())
}

/// Report the current `Idle` task stack allocation and SP-based space. This does not
/// establish the stack depth needed by any synthetic call.
pub fn idle_stack_evidence(
    tasks: &TasksSnapshot,
    sp: u32,
    xpsr: u32,
) -> Result<(u32, u32, u32), String> {
    if xpsr & 0x1ff != 0 || xpsr & (1 << 24) == 0 {
        return Err("idle context is not Thumb thread mode".into());
    }
    if sp & 7 != 0 {
        return Err("idle stack pointer is not 8-byte aligned".into());
    }
    let mut current = tasks.tasks.iter().filter(|task| task.current);
    let task = current.next().ok_or("current task is missing")?;
    if current.next().is_some() || task.name != "Idle" {
        return Err("current task is not uniquely the L6 Idle task".into());
    }
    let end = task
        .stack_start
        .checked_add(task.stack_size)
        .ok_or("stack extent overflow")?;
    if sp < task.stack_start || sp.checked_add(4).is_none_or(|p| p > end) {
        return Err("idle stack argument is outside its allocation".into());
    }
    Ok((task.stack_start, end, sp - task.stack_start))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tasks() -> TasksSnapshot {
        TasksSnapshot {
            tasks: vec![crate::freertos::Task {
                name: "Idle".into(),
                state: "Current".into(),
                tcb: 1,
                priority: 0,
                base_priority: 0,
                creation_number: 0,
                mutexes_held: 0,
                event_list: None,
                stack_start: 0x80200000,
                stack_size: 1024,
                stack_remaining: 0,
                current: true,
            }],
        }
    }
    #[test]
    fn idle_stack_evidence_rejects_wrong_context_and_outside_stack() {
        let tasks = tasks();
        assert_eq!(
            idle_stack_evidence(&tasks, 0x80200300, 1 << 24).unwrap(),
            (0x80200000, 0x80200400, 768)
        );
        assert!(idle_stack_evidence(&tasks, 0x80200400, 1 << 24).is_err());
        assert!(idle_stack_evidence(&tasks, 0x80200304, 1 << 24).is_err());
        assert!(idle_stack_evidence(&tasks, 0x80200300, (1 << 24) | 1).is_err());
        assert!(idle_stack_evidence(&tasks, 0x80200300, 0).is_err());
        let mut other = tasks;
        other.tasks[0].name = "Main".into();
        assert!(idle_stack_evidence(&other, 0x80200300, 1 << 24).is_err());
    }
    #[test]
    fn guard_rejects_wrong_model_and_code_before_continuing() {
        let mut reads = 0;
        assert!(
            verify_with(Model::L6max, &|| Ok(()), |_| {
                reads += 1;
                Ok(vec![0; 64])
            })
            .is_err()
        );
        assert_eq!(reads, 0);
        assert!(
            verify_with(Model::L6, &|| Ok(()), |_| {
                reads += 1;
                Ok(vec![0; 64])
            })
            .unwrap_err()
            .contains("code mismatch")
        );
        assert_eq!(reads, 1);
    }

    #[test]
    fn guard_checks_cancellation_after_each_read() {
        let calls = std::cell::Cell::new(0);
        let check = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                Err("cancelled".into())
            } else {
                Ok(())
            }
        };
        assert_eq!(
            verify_with(Model::L6, &check, |_| Ok(vec![0; 64])).unwrap_err(),
            "cancelled"
        );
    }
    #[test]
    #[ignore = "requires L6_DIN_DISPATCH_STOCK_MAIN"]
    fn all_guard_sites_match_stock_image() {
        let bytes = std::fs::read(std::env::var("L6_DIN_DISPATCH_STOCK_MAIN").unwrap()).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            "23a81cc8b0a6bcf4497b50c95c6fcaa9fc9b4d4411b2faf08771029e7aada07d"
        );
        for (address, expected) in SITES {
            let start = (address - Model::L6.main_base()) as usize;
            assert_eq!(
                format!("{:x}", Sha256::digest(&bytes[start..start + 64])),
                expected,
                "{address:#x}"
            );
        }
    }
}
