//! The UI task's event queue, its periodic timers and the recorder lamps,
//! as payloads reach them.
//!
//! Every route-0 event, a panel button's press or release or one a payload
//! queues, reaches `panel_handle_main_button_event` with the current window.
//! Its stock body is the device's own dispatch: the model records that the
//! hooks let the event through.

use super::{Call, Service};
use crate::Error;

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "panel_handle_main_button_event" => main_button_event,
        "panel_ui_event_queue_send" => queue_send,
        "l6max_panel_led_value_store" => led_value_store,
        "gui_periodic_callback_register" => periodic_register,
        "gui_periodic_callback_unregister" => periodic_unregister,
        "l6max_record_lamp_set" => record_lamp,
        "l6max_play_lamp_set" => play_lamp,
        _ => return None,
    })
}

/// A UI timer: `callback` runs every `period_ms`, next at `due_ms`.
#[derive(Clone, Copy, Debug)]
pub struct Periodic {
    pub callback: u32,
    pub period_ms: u64,
    pub due_ms: u64,
}

fn main_button_event(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    call.state().ui_continued = true;
    Ok(None)
}

/// `panel_ui_event_queue_send(source, kind, event, reserved, reserved2)`:
/// the five words the UI task hands its handler.
fn queue_send(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let mut words = [0; 5];
    for (word, arg) in words.iter_mut().zip(args) {
        *word = *arg;
    }
    call.state().ui_events.push_back(words);
    Ok(Some(super::rtos::PD_PASS))
}

/// `l6max_panel_led_value_store(slot, mode, brightness)`: LED `slot`'s
/// record takes the code; steady off and fully lit are modelled.
fn led_value_store(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    use firmware_api::l6max;
    let (slot, mode, brightness) = (args[0] as usize, args[1], args[2]);
    let lit = match (mode, brightness) {
        (0, 0) => false,
        (0, l6max::PANEL_LED_FULL) => true,
        _ => {
            return Err(Error::Unsupported {
                service: format!("LED mode {mode} brightness {brightness:#x}"),
                payload: call.payload.to_owned(),
            });
        }
    };
    if slot >= call.state().leds.len() {
        return Err(Error::Unsupported {
            service: format!("LED slot {slot}"),
            payload: call.payload.to_owned(),
        });
    }
    call.guest().write(
        l6max::panel_led_records + 2 * slot as u32,
        &[brightness as u8, mode as u8],
    )?;
    call.state().leds[slot] = Some(lit);
    Ok(None)
}

/// `gui_periodic_callback_register(slot, callback, period_ms)`.
fn periodic_register(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (slot, callback, period_ms) = (args[0], args[1], u64::from(args[2]).max(1));
    let due_ms = call.state().now_ms + period_ms;
    call.state().periodic.insert(
        slot,
        Periodic {
            callback,
            period_ms,
            due_ms,
        },
    );
    Ok(None)
}

fn periodic_unregister(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().periodic.remove(&args[0]);
    Ok(None)
}

fn record_lamp(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().record_lamp = args[0] != 0;
    Ok(None)
}

/// States 0 and 1 are off and steady on.
fn play_lamp(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().play_lamp = Some(args[0] != 0);
    Ok(None)
}
