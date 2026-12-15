//! Exploratory screen capture through scripted guest buttons; not qualification.
use l6max_host::{engine::Options, headless::Headless};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
fn pump(guest: &Headless, end: u32, frame: &mut Option<[u8; 1024]>) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(120);
    while guest.guest_ms() < end {
        if let Some(raw) = guest.display.sample()? {
            *frame = Some(raw);
        }
        if Instant::now() > deadline {
            return Err(std::io::Error::other("guest clock stalled"));
        }
        thread::sleep(Duration::from_millis(5));
    }
    if let Some(raw) = guest.display.sample()? {
        *frame = Some(raw);
    }
    Ok(())
}
#[derive(clap::Args)]
pub struct Args {
    /// GPIO targets to press, separated by commas.
    #[arg(long, value_delimiter = ',')]
    keys: Vec<u32>,
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
}

pub fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::from_cli(args.engine)?;
    if options.state_dir.is_some() {
        return Err("requires --volatile to preserve device state".into());
    }
    let guest = Headless::start(&options)?;
    let control = l6ctl::OwnedControl::new(&guest.engine);
    let mut frame = None;
    pump(&guest, 40000, &mut frame)?;
    for settle in [2000, 5000] {
        control.tap(3, 50)?;
        pump(&guest, guest.guest_ms() + settle, &mut frame)?;
    }
    let mut rows = Vec::new();
    for (i, key) in std::iter::once(None)
        .chain(args.keys.into_iter().map(Some))
        .enumerate()
    {
        if let Some(key) = key {
            control.tap(key, 50)?;
        }
        pump(&guest, guest.guest_ms() + 1000, &mut frame)?;
        if let Some(raw) = frame {
            image::GrayImage::from_fn(128, 64, |x, y| {
                image::Luma([
                    if raw[((63 - y as usize) / 8) * 128 + x as usize]
                        & (1 << ((63 - y as usize) % 8))
                        != 0
                    {
                        255
                    } else {
                        0
                    },
                ])
            })
            .save(options.logs.join(format!("{i:02}.png")))?;
        }
        let window = u32::from_le_bytes(
            control
                .read_symbol("current_window", 4)?
                .bytes
                .try_into()
                .map_err(|_| "current_window read returned the wrong size")?,
        );
        println!("{i:02} key {key:?}: window {window:08x}");
        rows.push(serde_json::json!({"step":i,"key":key,"guest_ms":guest.guest_ms(),"window":format!("{window:08x}")}));
    }
    fs::write(
        options.logs.join("gui-captures.json"),
        serde_json::to_string_pretty(&rows)?,
    )?;
    Ok(())
}
