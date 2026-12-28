//! The GUI services payloads call: the window stack and notifications they
//! request, and the drawing calls, which go to the HLE's scene.

use super::{Call, Service};
use crate::Error;
use crate::gui::{self, Widget};
use firmware_api::l6max;

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "gui_push_window" => push_window,
        "gui_display_callback_register" => |call, args| register_callback(call, args[0], args[1]),
        "gui_display_callback_unregister" => |call, args| register_callback(call, args[0], 0),
        "gui_notification_show" => notification_show,
        "gui_busy_overlay_show" => busy_show,
        "gui_busy_overlay_hide" => busy_hide,
        "gui_display_command" => display_command,
        "gui_current_language" => current_language,
        "gui_draw_text_widget" => draw_text_widget,
        "gui_clear_text_widget" => clear_text_widget,
        "gui_draw_background" => draw_background,
        "gui_clear_background" => clear_background,
        "gui_clear_layer_rect" => clear_layer_rect,
        "gui_publish" => publish,
        "gui_confirmation_draw" => confirmation_draw,
        "gui_set_widget_polarity" => |call, args| set_widget(call, args, Widget::POLARITY),
        "gui_set_widget_resource" => |call, args| set_widget(call, args, Widget::RESOURCE),
        "gui_set_widget_x" => |call, args| set_widget(call, args, Widget::X),
        "gui_set_widget_y" => |call, args| set_widget(call, args, Widget::Y),
        "gui_set_widget_width" => |call, args| set_widget(call, args, Widget::WIDTH),
        "gui_set_widget_text" => |call, args| set_widget_text(call, args[0], args[1]),
        "gui_set_localized_widget_text" => |call, args| {
            language(args[0])?;
            set_widget_text(call, args[1], args[2])
        },
        _ => return None,
    })
}

/// The one language this firmware has text for.
const LANGUAGE: u32 = 0;
/// The longest source text a setter reads.
const MAX_SOURCE: u32 = 256;

fn language(language: u32) -> Result<(), Error> {
    if language == LANGUAGE {
        Ok(())
    } else {
        Err(Error::Unsupported {
            service: format!("text in language {language}"),
            payload: "the GUI, which has only language 0".into(),
        })
    }
}

/// Install `callback` in DisplayCycle2 slot `slot`, which the display task
/// calls each cycle.
fn register_callback(call: &mut Call, slot: u32, callback: u32) -> Result<Option<u32>, Error> {
    if slot as usize >= firmware_api::l6max::GUI_DISPLAY_CALLBACK_COUNT {
        return Err(Error::Unsupported {
            service: format!("display callback slot {slot}"),
            payload: call.payload.to_owned(),
        });
    }
    let entry = firmware_api::l6max::gui_display_callback_table + 4 * slot;
    call.guest().set_u32(entry, callback)?;
    Ok(None)
}

/// `gui_push_window(window)`: 0 once the window is queued.
fn push_window(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().windows.push(args[0]);
    Ok(Some(0))
}

fn notification_show(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let message = u16::try_from(args[0]).unwrap_or(u16::MAX);
    call.state().notifications.push(args[0]);
    let (mut guest, state) = call.parts();
    crate::machine::notification_show(&mut guest, state, message)?;
    // No caller in this repository uses the result.
    Ok(Some(0))
}

/// `gui_busy_overlay_show(mode)`: the overlay starts; display cycles draw
/// it. Mode 0 is observed. Mode 1, the SD card's, is drawn the same way: no
/// observed caller keeps it up long enough to draw (Dump ROM finishes
/// first), so how it differs is unknown.
fn busy_show(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    if args[0] > 1 {
        return Err(Error::Unsupported {
            service: format!("gui_busy_overlay_show mode {}", args[0]),
            payload: call.payload.to_owned(),
        });
    }
    let shown_ms = call.state().now_ms;
    if call.state().busy.is_none() {
        call.state().busy = Some(crate::setup::BusyOverlay {
            shown_ms,
            step: None,
        });
    }
    Ok(None)
}

/// `gui_busy_overlay_hide()`.
fn busy_hide(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    if call.state().busy.take().is_some() {
        let (mut guest, state) = call.parts();
        crate::setup::busy_hide(&mut guest, &mut state.gui)?;
    }
    Ok(None)
}

/// `gui_display_command(command)`: only the bitmap command, opcode 0.
fn display_command(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let command = args[0];
    let (guest, state) = call.parts();
    let word = |index: u32| guest.u32(command + 4 * index);
    let opcode = word(0)?;
    if opcode != 0 {
        return Err(Error::Unsupported {
            service: format!("gui_display_command opcode {opcode}"),
            payload: "a payload".into(),
        });
    }
    let (pixels, layer, x, y) = (word(1)?, word(2)?, word(3)?, word(4)?);
    let (right, bottom, source_right) = (word(5)?, word(6)?, word(7)?);
    let narrow = |value: u32| value.min(u32::from(u16::MAX)) as u16;
    state.gui.draw_pixels(
        &guest,
        narrow(layer),
        narrow(x),
        narrow(y),
        narrow(right.saturating_sub(x)),
        narrow(bottom.saturating_sub(y)),
        narrow(source_right.saturating_sub(x)),
        pixels,
    )?;
    Ok(None)
}

fn current_language(_: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(LANGUAGE))
}

fn draw_text_widget(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (guest, state) = call.parts();
    state.gui.draw_widget(&guest, l6max::WidgetId(args[0]))?;
    Ok(None)
}

fn clear_text_widget(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (guest, state) = call.parts();
    state.gui.clear_widget(&guest, l6max::WidgetId(args[0]))?;
    Ok(None)
}

fn draw_background(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (guest, state) = call.parts();
    state
        .gui
        .draw_background(&guest, l6max::BackgroundId(args[0]))?;
    Ok(None)
}

fn clear_background(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (guest, state) = call.parts();
    state
        .gui
        .clear_background(&guest, l6max::BackgroundId(args[0]))?;
    Ok(None)
}

/// `gui_clear_layer_rect(layer, x0, y0, x1, y1)`, end coordinates exclusive.
fn clear_layer_rect(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let [layer, x0, y0, x1, y1] =
        [args[0], args[1], args[2], args[3], args[4]].map(|word| word as u16);
    call.state().gui.clear(layer, x0, y0, x1, y1)?;
    Ok(None)
}

fn publish(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let (mut guest, state) = call.parts();
    state.gui.publish(&mut guest)?;
    Ok(None)
}

/// `gui_confirmation_draw(command, render_type, selected)`, as observed:
/// drawing places the title band, the render type's title, the highlight
/// under the selected choice and both choices on the menu's widgets.
fn confirmation_draw(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    const SITE: &str = "gui_confirmation_draw";
    let [command, render_type, selected] = [args[0], args[1], args[2]];
    match l6max::ConfirmationCommand(command) {
        l6max::ConfirmationCommand::PUBLISH => {
            let (mut guest, state) = call.parts();
            state.gui.publish(&mut guest)?;
        }
        // The rows, their highlight and the title go; nothing is published.
        l6max::ConfirmationCommand::CLEAR => {
            let (guest, state) = call.parts();
            state
                .gui
                .clear_widget(&guest, l6max::WidgetId::MENU_TITLE)?;
            state
                .gui
                .clear_background(&guest, l6max::BackgroundId::MENU_HIGHLIGHT)?;
            for widget in &l6max::WidgetId::MENU_ROWS[..2] {
                state.gui.clear_widget(&guest, *widget)?;
            }
        }
        l6max::ConfirmationCommand::DRAW if render_type == 0 && selected < 2 => {
            {
                let (guest, state) = call.parts();
                state
                    .gui
                    .draw_background(&guest, l6max::BackgroundId::MENU_TITLE_BAND)?;
            }
            let table = l6max::gui_confirmation_titles;
            let stock = call.guest().u16(table + render_type * 2)?;
            let ([_, title, ..], replaced) = call.offset_hooks(
                SITE,
                l6max::GUI_CONFIRMATION_TITLE_LOAD,
                [table, u32::from(stock), 0, 0],
            )?;
            let title = if replaced { title } else { u32::from(stock) };
            let rows = l6max::WidgetId::MENU_ROWS;
            {
                let (mut guest, state) = call.parts();
                gui::set_widget_resource(
                    &mut guest,
                    l6max::WidgetId::MENU_TITLE,
                    l6max::TextId(title),
                )?;
                state.gui.draw_widget(&guest, l6max::WidgetId::MENU_TITLE)?;
                let highlight = l6max::BackgroundId::MENU_HIGHLIGHT;
                let y = 16 + l6max::MENU_ROW_PITCH * selected as u16;
                gui::set_background_field(&mut guest, highlight, BACKGROUND_Y, y)?;
                state.gui.draw_background(&guest, highlight)?;
                for (row, text) in l6max::TextId::CONFIRMATION_CHOICES.into_iter().enumerate() {
                    gui::set_widget_resource(&mut guest, rows[row], text)?;
                    let polarity = u16::from(row as u32 == selected);
                    gui::set_widget_field(&mut guest, rows[row], Widget::POLARITY, polarity)?;
                }
            }
            call.offset_hooks(SITE, l6max::GUI_CONFIRMATION_CHOICES_SET, [0; 4])?;
            let (mut guest, state) = call.parts();
            for widget in &rows[..2] {
                gui::set_widget_field(&mut guest, *widget, Widget::X, 3)?;
                gui::set_widget_field(&mut guest, *widget, Widget::WIDTH, 116)?;
                state.gui.draw_widget(&guest, *widget)?;
            }
        }
        _ => {
            return Err(Error::Unsupported {
                service: format!("gui_confirmation_draw({command}, {render_type}, {selected})"),
                payload: call.payload.to_owned(),
            });
        }
    }
    Ok(Some(0))
}

/// A background descriptor's y field.
const BACKGROUND_Y: u32 = core::mem::offset_of!(l6max::Background, y) as u32;

/// The widget setters return 0.
fn set_widget(call: &mut Call, args: &[u32], offset: u32) -> Result<Option<u32>, Error> {
    gui::set_widget_field(
        &mut call.guest(),
        l6max::WidgetId(args[0]),
        offset,
        args[1] as u16,
    )?;
    Ok(Some(0))
}

fn set_widget_text(call: &mut Call, widget: u32, source: u32) -> Result<Option<u32>, Error> {
    let mut units = Vec::new();
    for index in 0..MAX_SOURCE {
        match call.guest().u16(source + index * 2)? {
            0 => break,
            unit => units.push(unit),
        }
    }
    gui::set_widget_text(&mut call.guest(), l6max::WidgetId(widget), &units)?;
    Ok(Some(0))
}
