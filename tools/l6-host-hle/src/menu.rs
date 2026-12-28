//! The main menu as the device shows it: the controller's navigation state in
//! guest memory and how the menu window draws it.
//!
//! Observed on the device's firmware in QEMU through its GUI calls:
//!
//! - Up and Down move a cursor over the active node's entries, three rows
//!   at a time, wrapping at either end. They change the controller's visible
//!   row and the node's scroll offset, not its saved selection.
//! - Confirming a menu entry saves the cursor as the node's selection and
//!   opens the entry, which shows its own saved selection and scroll offset;
//!   Back returns to the parent the same way. Opening the menu from the
//!   recorder shows the root as it was saved.
//! - Confirming an option of a choice node makes it the node's selection;
//!   a mark beside it shows which option is current.
//! - Every draw clears the rows, mark, highlight and scroll bar, sets each row's
//!   text and polarity, then places the highlight, the mark and the scroll
//!   bar. A whole draw adds the title band and the node's title.

use crate::Error;
use crate::gui::{self, Gui, Widget};
use crate::memory::Guest;
use firmware_api::l6max;

const ROWS: u16 = l6max::MENU_VISIBLE_ROWS as u16;
const PITCH: u16 = l6max::MENU_ROW_PITCH;
/// Background descriptor field offsets.
const BACKGROUND_Y: u32 = 6;
const BACKGROUND_HEIGHT: u32 = 10;
/// The scroll bar's track: from the first row's top over the three rows.
const TRACK_TOP: u16 = 16;
const TRACK_HEIGHT: u16 = ROWS * PITCH;

fn controller(offset: usize) -> u32 {
    l6max::menu_controller_state + offset as u32
}

fn field(node: u32, offset: usize) -> u32 {
    node + offset as u32
}

fn set_u16(guest: &mut Guest, address: u32, value: u16) -> Result<(), Error> {
    guest.write(address, &value.to_le_bytes())
}

/// The active node and where the cursor is in it.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub depth: u8,
    pub node: u32,
    /// The cursor's row on screen, 0 to 2.
    pub row: u16,
    /// The first entry on screen.
    pub scroll: u16,
    pub count: u16,
    /// Whether the node's entries are options.
    pub choice: bool,
}

impl View {
    pub fn cursor(&self) -> u16 {
        self.scroll + self.row
    }

    pub fn entry(&self, guest: &Guest, index: u16) -> Result<u32, Error> {
        let children = guest.u32(field(
            self.node,
            core::mem::offset_of!(l6max::MenuNode, children),
        ))?;
        guest.u32(children + u32::from(index) * 4)
    }
}

fn stack_entry(context: u32, depth: u8) -> u32 {
    let stack = core::mem::offset_of!(l6max::MenuController, stacks)
        + context as usize * l6max::MENU_CONTROLLER_STACK_LEN * 4;
    controller(stack + usize::from(depth) * 4)
}

/// The navigation context the controller shows: 0 for the main menu.
pub fn context(guest: &Guest) -> Result<u32, Error> {
    Ok(u32::from(guest.u8(controller(core::mem::offset_of!(
        l6max::MenuController,
        context
    )))?))
}

/// The node at `depth` in the current context's stack.
pub fn stack_node(guest: &Guest, depth: u8) -> Result<u32, Error> {
    guest.u32(stack_entry(context(guest)?, depth))
}

pub fn view(guest: &Guest) -> Result<View, Error> {
    let context = context(guest)?;
    let depth =
        guest.u8(controller(core::mem::offset_of!(l6max::MenuController, depths)) + context)?;
    let node = guest.u32(stack_entry(context, depth))?;
    Ok(View {
        depth,
        node,
        row: guest.u16(controller(core::mem::offset_of!(
            l6max::MenuController,
            visible_row
        )))?,
        scroll: guest.u16(field(node, core::mem::offset_of!(l6max::MenuNode, scroll)))?,
        count: guest.u16(field(
            node,
            core::mem::offset_of!(l6max::MenuNode, child_count),
        ))?,
        choice: guest.u32(field(node, core::mem::offset_of!(l6max::MenuNode, flags)))?
            & l6max::MENU_NODE_FLAG_CHOICE
            != 0,
    })
}

/// Make `node` the active node at `depth` of navigation context
/// `context`, showing its saved selection.
pub fn enter(guest: &mut Guest, context: u32, depth: u8, node: u32) -> Result<(), Error> {
    if context as usize >= l6max::MENU_CONTROLLER_CONTEXT_COUNT {
        return Err(Error::Unsupported {
            service: format!("menu context {context}"),
            payload: "the menu".into(),
        });
    }
    if usize::from(depth) >= l6max::MENU_CONTROLLER_STACK_LEN {
        return Err(Error::Unsupported {
            service: format!("a menu {} levels deep", depth + 1),
            payload: "the menu".into(),
        });
    }
    guest.write(
        controller(core::mem::offset_of!(l6max::MenuController, context)),
        &[context as u8],
    )?;
    guest.write(
        controller(core::mem::offset_of!(l6max::MenuController, depths)) + context,
        &[depth],
    )?;
    guest.set_u32(stack_entry(context, depth), node)?;
    let selected = guest.u16(field(
        node,
        core::mem::offset_of!(l6max::MenuNode, selected),
    ))?;
    let scroll = guest.u16(field(node, core::mem::offset_of!(l6max::MenuNode, scroll)))?;
    let row = selected.saturating_sub(scroll).min(ROWS - 1);
    set_u16(
        guest,
        controller(core::mem::offset_of!(l6max::MenuController, visible_row)),
        row,
    )
}

fn place(guest: &mut Guest, view: &View, row: u16, scroll: u16) -> Result<(), Error> {
    set_u16(
        guest,
        controller(core::mem::offset_of!(l6max::MenuController, visible_row)),
        row,
    )?;
    set_u16(
        guest,
        field(view.node, core::mem::offset_of!(l6max::MenuNode, scroll)),
        scroll,
    )
}

/// Move the cursor one entry down, wrapping to the first.
pub fn down(guest: &mut Guest) -> Result<(), Error> {
    let view = view(guest)?;
    if view.count == 0 {
        return Ok(());
    }
    if view.cursor() + 1 >= view.count {
        place(guest, &view, 0, 0)
    } else if view.row + 1 < ROWS {
        place(guest, &view, view.row + 1, view.scroll)
    } else {
        place(guest, &view, view.row, view.scroll + 1)
    }
}

/// Move the cursor one entry up, wrapping to the last.
pub fn up(guest: &mut Guest) -> Result<(), Error> {
    let view = view(guest)?;
    if view.count == 0 {
        return Ok(());
    }
    if view.cursor() == 0 {
        let scroll = view.count.saturating_sub(ROWS);
        place(guest, &view, view.count - 1 - scroll, scroll)
    } else if view.row > 0 {
        place(guest, &view, view.row - 1, view.scroll)
    } else {
        place(guest, &view, view.row, view.scroll - 1)
    }
}

/// Save the cursor as the active node's selection.
pub fn select(guest: &mut Guest) -> Result<View, Error> {
    let view = view(guest)?;
    set_u16(
        guest,
        field(view.node, core::mem::offset_of!(l6max::MenuNode, selected)),
        view.cursor(),
    )?;
    Ok(view)
}

/// Clear what the menu draws, as its window leaves.
pub fn clear(guest: &Guest, gui: &mut Gui) -> Result<(), Error> {
    gui.clear_background(guest, l6max::BackgroundId::MENU_TITLE_BAND)?;
    gui.clear_widget(guest, l6max::WidgetId::MENU_TITLE)?;
    clear_rows(guest, gui)
}

/// Clear the rows, the mark, the highlight and the scroll bar.
fn clear_rows(guest: &Guest, gui: &mut Gui) -> Result<(), Error> {
    for widget in l6max::WidgetId::MENU_ROWS {
        gui.clear_widget(guest, widget)?;
    }
    for background in [
        l6max::BackgroundId::MENU_CHECK,
        l6max::BackgroundId::MENU_HIGHLIGHT,
        l6max::BackgroundId::MENU_SCROLL_BAR,
    ] {
        gui.clear_background(guest, background)?;
    }
    Ok(())
}

/// How a draw treats the title.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Title {
    /// Leave it: the cursor moved.
    Keep,
    /// The window entered: draw the title band, then the title.
    Enter,
    /// The active node changed inside the window: clear the old title and
    /// draw the new one over the band already there.
    Change,
}

/// Draw the active node and publish it.
pub fn draw(guest: &mut Guest, gui: &mut Gui, title: Title) -> Result<(), Error> {
    let view = view(guest)?;
    clear_rows(guest, gui)?;
    let (x, width) = if view.choice {
        (l6max::MENU_OPTION_X, l6max::MENU_OPTION_WIDTH)
    } else {
        (3, 116)
    };
    for (row, widget) in l6max::WidgetId::MENU_ROWS.into_iter().enumerate() {
        let index = view.scroll + row as u16;
        let title = if index < view.count {
            guest.u16(field(
                view.entry(guest, index)?,
                core::mem::offset_of!(l6max::MenuNode, title),
            ))?
        } else {
            0
        };
        gui::set_widget_field(guest, widget, Widget::RESOURCE, title)?;
        gui::set_widget_field(
            guest,
            widget,
            Widget::POLARITY,
            u16::from(row as u16 == view.row),
        )?;
    }
    for widget in l6max::WidgetId::MENU_ROWS {
        gui::set_widget_field(guest, widget, Widget::X, x)?;
        gui::set_widget_field(guest, widget, Widget::WIDTH, width)?;
        gui.draw_widget(guest, widget)?;
    }
    let highlight = l6max::BackgroundId::MENU_HIGHLIGHT;
    gui::set_background_field(guest, highlight, BACKGROUND_Y, TRACK_TOP + view.row * PITCH)?;
    gui.draw_background(guest, highlight)?;
    if view.choice {
        let current = guest.u16(field(
            view.node,
            core::mem::offset_of!(l6max::MenuNode, selected),
        ))?;
        if (view.scroll..view.scroll + ROWS).contains(&current) {
            let check = l6max::BackgroundId::MENU_CHECK;
            let bitmap = if current == view.cursor() {
                l6max::BitmapId::MENU_CHECK_SELECTED
            } else {
                l6max::BitmapId::MENU_CHECK
            };
            gui::set_background_bitmap(guest, check, bitmap)?;
            let y = TRACK_TOP + 2 + (current - view.scroll) * PITCH;
            gui::set_background_field(guest, check, BACKGROUND_Y, y)?;
            gui.draw_background(guest, check)?;
        }
    }
    let bar = l6max::BackgroundId::MENU_SCROLL_BAR;
    // The thumb's height is the visible share of the track; it moves over
    // the rest of the track in proportion to the scroll, reaching the
    // bottom at the last one.
    let (y, height) = match u32::from(view.count) {
        count if count > u32::from(ROWS) => {
            let (rows, track) = (u32::from(ROWS), u32::from(TRACK_HEIGHT));
            let height = rows * track / count;
            let offset = u32::from(view.scroll) * (track - height) / (count - rows);
            (TRACK_TOP + offset as u16, height as u16)
        }
        _ => (TRACK_TOP, 0),
    };
    gui::set_background_field(guest, bar, BACKGROUND_Y, y)?;
    gui::set_background_field(guest, bar, BACKGROUND_HEIGHT, height)?;
    gui.draw_background(guest, bar)?;
    let widget = l6max::WidgetId::MENU_TITLE;
    match title {
        Title::Keep => {}
        Title::Enter => gui.draw_background(guest, l6max::BackgroundId::MENU_TITLE_BAND)?,
        Title::Change => gui.clear_widget(guest, widget)?,
    }
    if title != Title::Keep {
        let resource = guest.u16(field(
            view.node,
            core::mem::offset_of!(l6max::MenuNode, title),
        ))?;
        gui::set_widget_field(guest, widget, Widget::RESOURCE, resource)?;
        gui.draw_widget(guest, widget)?;
    }
    gui.publish(guest)
}
