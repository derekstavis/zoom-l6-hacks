//! Boot each case, run the accounting workload and print one JSON line per
//! case with the heap counters the device reports.
//!
//! usage: accounting [--firmware <stock main_firmware.bin>] <case directory>...
//!
//! Without `--firmware`, the HLE lays out the stock state from `firmware-api`.
//!
//! A case directory holds `firmware/`, an `l6patch hle` firmware build,
//! and for a card `card/` (copied to the card's root) and `modules/*/`,
//! `l6patch hle --module` builds of the card's modules.

use l6_host_hle::{Bundle, Card, Event, Machine};

fn run(image: Option<&[u8]>, case: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let case = std::path::Path::new(case);
    let bundle = Bundle::read(&case.join("firmware"))?;
    let mut machine = Machine::l6max(image)?;
    machine.load_bundle(&bundle)?;
    let mut members = bundle
        .units
        .iter()
        .flat_map(|unit| unit.members.clone())
        .collect::<Vec<_>>();
    if case.join("card").is_dir() {
        machine.insert_card(Card::from_directory(&case.join("card"))?);
        let mut modules = std::fs::read_dir(case.join("modules"))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        modules.sort();
        for module in modules {
            let bundle = Bundle::read(&module)?;
            members.extend(
                bundle
                    .modules
                    .iter()
                    .flat_map(|module| module.members.clone()),
            );
            machine.offer_modules(&bundle)?;
        }
    }
    machine.boot()?;
    // The patch checks: menu-loader's walk opens the menu; midi-recorder's
    // records a take.
    if members.iter().any(|member| *member == "menu-loader") {
        machine.send(Event::MenuEnter)?;
    }
    // The generated rate check opens Sample Rate and confirms its first item.
    if members
        .iter()
        .any(|member| *member == "rate-44k1hz+selectable-native")
    {
        machine.send(Event::MenuSelect("44.1kHz".into()))?;
    }
    if members.iter().any(|member| *member == "midi-recorder") {
        machine.send(Event::RecordStart)?;
    }
    let heap = machine.heap();
    Ok(serde_json::json!({
        "allocations": heap.allocations(),
        "frees": heap.frees(),
        "free": heap.free_bytes(),
        "minimum_ever_free": heap.minimum_ever_free(),
        "peak_used_bytes": heap.peak_used(),
        "tasks": machine.tasks().iter().map(|task| task.name.clone()).collect::<Vec<_>>(),
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let image = match args.first().map(String::as_str) {
        Some("--firmware") => {
            let path = args.get(1).ok_or("--firmware needs a MAIN image")?.clone();
            args.drain(..2);
            Some(std::fs::read(path)?)
        }
        _ => None,
    };
    for build in &args {
        let line = match run(image.as_deref(), build) {
            Ok(mut value) => {
                value["build"] = build.as_str().into();
                value
            }
            Err(error) => serde_json::json!({"build": build, "error": error.to_string()}),
        };
        println!("{line}");
    }
    Ok(())
}
