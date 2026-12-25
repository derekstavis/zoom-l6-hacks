//! Slice 0 spike: boot a stock L6max image with the units of an
//! `l6patch hle` firmware build, open the menu, and print each unit's
//! allocation requests as `<unit> <bytes>` lines, in call order.
//!
//! usage: spike <stock main_firmware.bin> <build directory>

use l6_host_hle::{Bundle, Event, Machine, Owner};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, image, build] = args.as_slice() else {
        return Err("usage: spike <stock main_firmware.bin> <build directory>".into());
    };
    let image = std::fs::read(image)?;
    let bundle = Bundle::read(std::path::Path::new(build))?;
    let mut machine = Machine::l6max(Some(&image))?;
    machine.load_bundle(&bundle)?;
    machine.send(Event::MenuEnter)?;
    for allocation in machine.heap().ledger() {
        if let Owner::Payload(unit) = &allocation.owner {
            println!("{unit} {}", allocation.request);
        }
    }
    Ok(())
}
