//! Best-effort resource evidence shared by the headless and GUI adapters.
use l6ctl::OwnedControl;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const ENV: &str = "L6_RESOURCE_ACCOUNTING";

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Boundary {
    Restart,
    Stop,
    ScenarioEnd,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Boot {
    pub boundary: Boundary,
    pub after_step: usize,
    /// Size of the MAIN image supplied to this boot, not a read of live NOR.
    pub main_fixture_bytes: Option<u64>,
    pub main_slot_bytes: u32,
    pub heap: Option<l6max_host::heap::Peak>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heap_unavailable: Option<String>,
}

impl Boot {
    pub fn capture(
        model: l6fw::Model,
        control: &OwnedControl<'_>,
        boundary: Boundary,
        after_step: usize,
    ) -> Self {
        let heap = control.heap_peak_before(Instant::now() + Duration::from_millis(500));
        let (heap, heap_unavailable) = match heap {
            Ok(peak) => (Some(peak), None),
            Err(error) => (None, Some(error.to_string())),
        };
        Self {
            boundary,
            after_step,
            main_fixture_bytes: control.main_fixture_bytes(),
            main_slot_bytes: model.slot_end() - model.main_base(),
            heap,
            heap_unavailable,
        }
    }
}
