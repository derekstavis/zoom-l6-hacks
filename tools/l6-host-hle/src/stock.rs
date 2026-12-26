//! The stock state patches read, built from `firmware-api`'s declarations
//! when no firmware is loaded, and checked against the image when it is.
//!
//! Without firmware the HLE lays out the stock menus and the language 0 text
//! tables in the documented record layouts. Declared nodes and tables go at
//! their declared addresses; everything else goes in an HLE-owned region
//! that no firmware address uses.

use crate::Error;
use crate::memory::Guest;
use firmware_api::l6max::{self, StockBackground, StockMenu, StockMenuKind, StockWidget};
use std::collections::BTreeMap;

/// Storage for stock records without a declared address, clear of the
/// hook-frame scratch area, the workspaces and the tasks' stacks.
const REGION: u32 = 0x0090_0000;
const REGION_END: u32 = 0x00a0_0000;

/// Language slots in each per-language root table.
const LANGUAGES: u32 = 7;
const NODE_LEN: u32 = l6max::MENU_NODE_LEN as u32;
/// Node flag bit that marks a choice list.
const NODE_CHOICE: u32 = l6max::MENU_NODE_FLAG_CHOICE;

struct Region {
    next: u32,
}

impl Region {
    fn take(&mut self, len: u32) -> Result<u32, Error> {
        let address = self.next;
        let end = address
            .checked_add(len.next_multiple_of(4))
            .filter(|&end| end <= REGION_END)
            .ok_or_else(|| Error::Payload("the HLE's stock region is full".into()))?;
        self.next = end;
        Ok(address)
    }
}

/// Text IDs for the menu titles: a declared text's ID when a title matches
/// it, else one free ID per other distinct title, in menu order.
fn text_ids() -> Result<BTreeMap<String, u16>, Error> {
    let mut ids: BTreeMap<String, u16> = l6max::STOCK_TEXT
        .iter()
        .filter(|text| !text.text.is_empty())
        .map(|text| (text.text.to_owned(), text.id))
        .collect();
    let pinned: Vec<u16> = l6max::STOCK_TEXT.iter().map(|text| text.id).collect();
    let mut next = 1u16;
    let mut pending = vec![&l6max::STOCK_MENU];
    while let Some(menu) = pending.pop() {
        if !ids.contains_key(menu.title) {
            while pinned.contains(&next) {
                next += 1;
            }
            if usize::from(next) >= l6max::GUI_TEXT_RESOURCE_COUNT {
                return Err(Error::Payload(
                    "stock menu titles exceed the text table".into(),
                ));
            }
            ids.insert(menu.title.to_owned(), next);
            next += 1;
        }
        pending.extend(menu.entries.iter().rev());
    }
    Ok(ids)
}

/// Lay out the stock state of L6max MAIN 1.10 without firmware.
pub fn lay_out_l6max(guest: &mut Guest) -> Result<(), Error> {
    let mut region = Region { next: REGION };
    let ids = text_ids()?;
    let (pointers, lengths) = (
        l6max::gui_text_pointers_language_0,
        l6max::gui_text_lengths_language_0,
    );
    let declared = l6max::STOCK_TEXT
        .iter()
        .map(|text| (text.id, text.text, text.capacity));
    let titles = ids
        .iter()
        .filter(|(_, id)| !l6max::STOCK_TEXT.iter().any(|text| text.id == **id))
        .map(|(text, &id)| (id, text.as_str(), text.encode_utf16().count() as u16));
    for (id, text, capacity) in declared.chain(titles) {
        // A buffer holds its capacity and the terminator after it.
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.resize(usize::from(capacity) + 1, 0);
        let buffer = region.take(units.len() as u32 * 2)?;
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        guest.write(buffer, &bytes)?;
        guest.write(pointers + u32::from(id) * 4, &buffer.to_le_bytes())?;
        guest.write(lengths + u32::from(id) * 2, &capacity.to_le_bytes())?;
    }
    guest.write(
        l6max::gui_text_pointers_by_language,
        &pointers.to_le_bytes(),
    )?;
    guest.write(l6max::gui_text_lengths_by_language, &lengths.to_le_bytes())?;
    for language in 1..LANGUAGES {
        guest.write(l6max::gui_text_pointers_by_language + language * 4, &[0; 4])?;
        guest.write(l6max::gui_text_lengths_by_language + language * 4, &[0; 4])?;
    }
    let mut path = Vec::new();
    write_node(guest, &mut region, &ids, &l6max::STOCK_MENU, 0, &mut path)?;
    lay_out_bounce_menu(guest, &mut region)?;
    for widget in l6max::STOCK_WIDGETS {
        let record = region.take(WIDGET_LEN)?;
        guest.write(record, &widget_record(widget))?;
        guest.write(
            l6max::gui_widget_table + u32::from(widget.id) * 4,
            &record.to_le_bytes(),
        )?;
    }
    for background in l6max::STOCK_BACKGROUNDS {
        let record = region.take(BACKGROUND_LEN)?;
        guest.write(record, &background_record(background))?;
        let slot = l6max::gui_background_table + u32::from(background.id) * 4;
        guest.write(slot, &record.to_le_bytes())?;
    }
    Ok(())
}

/// The Bounce menu BOUNCE opens: Quick Bounce, then Real Time Bounce,
/// whose actions start the bounce.
fn lay_out_bounce_menu(guest: &mut Guest, region: &mut Region) -> Result<(), Error> {
    const TITLE: u16 = 139;
    const ENTRIES: [(u16, u32); 2] = [
        (141, l6max::menu_quick_bounce),
        (142, l6max::menu_real_time_bounce),
    ];
    let children = region.take(ENTRIES.len() as u32 * 4)?;
    let record = |index: u32, title: u16, children: u32, count: u16, action: u32| {
        let mut record = [0u8; NODE_LEN as usize];
        let mut put = |offset: usize, bytes: &[u8]| {
            record[offset..offset + bytes.len()].copy_from_slice(bytes);
        };
        put(l6max::MENU_NODE_INDEX, &index.to_le_bytes());
        put(l6max::MENU_NODE_TITLE, &title.to_le_bytes());
        put(l6max::MENU_NODE_CHILDREN, &children.to_le_bytes());
        put(l6max::MENU_NODE_CHILD_COUNT, &count.to_le_bytes());
        let none = l6max::menu_action_none | 1;
        put(l6max::MENU_NODE_REFRESH, &none.to_le_bytes());
        put(l6max::MENU_NODE_RESERVED, &none.to_le_bytes());
        put(l6max::MENU_NODE_ACTION, &(action | 1).to_le_bytes());
        record
    };
    for (position, (title, action)) in ENTRIES.into_iter().enumerate() {
        let node = region.take(NODE_LEN)?;
        guest.write(node, &record(position as u32, title, 0, 0, action))?;
        guest.write(children + position as u32 * 4, &node.to_le_bytes())?;
    }
    let root = record(
        0,
        TITLE,
        children,
        ENTRIES.len() as u16,
        l6max::menu_action_none,
    );
    guest.write(l6max::MENU_NODE_BOUNCE, &root)
}

pub const WIDGET_LEN: u32 = 16;
pub const BACKGROUND_LEN: u32 = 12;

fn widget_record(widget: &StockWidget) -> Vec<u8> {
    let mut record = Vec::with_capacity(WIDGET_LEN as usize);
    for half in [
        widget.layer,
        widget.polarity,
        widget.resource,
        widget.x,
        widget.y,
        widget.width,
        widget.font,
    ] {
        record.extend(half.to_le_bytes());
    }
    record.extend([widget.align, widget.overflow]);
    record
}

fn background_record(background: &StockBackground) -> Vec<u8> {
    [
        background.layer,
        background.bitmap,
        background.x,
        background.y,
        background.width,
        background.height,
    ]
    .iter()
    .flat_map(|half| half.to_le_bytes())
    .collect()
}

fn declared_node(path: &[&str]) -> Option<u32> {
    l6max::STOCK_MENU_NODES
        .iter()
        .find(|(declared, _)| *declared == path)
        .map(|&(_, address)| address)
}

fn write_node<'a>(
    guest: &mut Guest,
    region: &mut Region,
    ids: &BTreeMap<String, u16>,
    menu: &'a StockMenu,
    index: u32,
    path: &mut Vec<&'a str>,
) -> Result<u32, Error> {
    let node = match declared_node(path) {
        Some(address) => address,
        None => region.take(NODE_LEN)?,
    };
    let children = if menu.entries.is_empty() {
        0
    } else {
        region.take(menu.entries.len() as u32 * 4)?
    };
    for (position, entry) in menu.entries.iter().enumerate() {
        path.push(entry.title);
        let child = write_node(guest, region, ids, entry, position as u32, path)?;
        path.pop();
        guest.write(children + position as u32 * 4, &child.to_le_bytes())?;
    }
    let thumb = |function: u32| function | 1;
    let action = match menu.kind {
        StockMenuKind::Menu => thumb(l6max::menu_open_submenu),
        // Stock actions are services the HLE does not model yet; a call to
        // address 0 is reported as unsupported.
        StockMenuKind::Choice | StockMenuKind::Action => 0,
    };
    let flags = if menu.kind == StockMenuKind::Choice {
        NODE_CHOICE
    } else {
        0
    };
    let mut record = [0u8; NODE_LEN as usize];
    let mut put = |offset: usize, bytes: &[u8]| {
        record[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    put(l6max::MENU_NODE_INDEX, &index.to_le_bytes());
    put(l6max::MENU_NODE_FLAGS, &flags.to_le_bytes());
    put(l6max::MENU_NODE_TITLE, &ids[menu.title].to_le_bytes());
    put(l6max::MENU_NODE_CHILDREN, &children.to_le_bytes());
    put(
        l6max::MENU_NODE_CHILD_COUNT,
        &(menu.entries.len() as u16).to_le_bytes(),
    );
    put(
        l6max::MENU_NODE_REFRESH,
        &thumb(l6max::menu_action_none).to_le_bytes(),
    );
    put(
        l6max::MENU_NODE_RESERVED,
        &thumb(l6max::menu_action_none).to_le_bytes(),
    );
    put(l6max::MENU_NODE_ACTION, &action.to_le_bytes());
    guest.write(node, &record)?;
    Ok(node)
}

/// Where loaded firmware disagrees with the declarations the HLE runs
/// without it. Empty when they agree.
pub fn check_l6max(guest: &Guest) -> Result<Vec<String>, Error> {
    let mut problems = Vec::new();
    let pointers = guest.u32(l6max::gui_text_pointers_by_language)?;
    let lengths = guest.u32(l6max::gui_text_lengths_by_language)?;
    if pointers != l6max::gui_text_pointers_language_0 {
        problems.push(format!(
            "language 0 text pointers are at {pointers:#010x}, declared at {:#010x}",
            l6max::gui_text_pointers_language_0
        ));
    }
    if lengths != l6max::gui_text_lengths_language_0 {
        problems.push(format!(
            "language 0 text lengths are at {lengths:#010x}, declared at {:#010x}",
            l6max::gui_text_lengths_language_0
        ));
    }
    let text = |id: u16| -> Result<String, Error> {
        let buffer = guest.u32(pointers + u32::from(id) * 4)?;
        if buffer == 0 {
            return Ok(String::new());
        }
        let mut units = Vec::new();
        for index in 0..256 {
            match guest.u16(buffer + index * 2)? {
                0 => break,
                unit => units.push(unit),
            }
        }
        Ok(String::from_utf16_lossy(&units))
    };
    for declared in l6max::STOCK_TEXT {
        let id = declared.id;
        let capacity = guest.u16(lengths + u32::from(id) * 2)?;
        if capacity != declared.capacity {
            problems.push(format!(
                "text {id} holds {capacity} units, declared {}",
                declared.capacity
            ));
        }
        let found = text(id)?;
        if !declared.text.is_empty() && found != declared.text {
            problems.push(format!(
                "text {id} is {found:?}, declared {:?}",
                declared.text
            ));
        }
    }
    for widget in l6max::STOCK_WIDGETS {
        let record = guest.u32(l6max::gui_widget_table + u32::from(widget.id) * 4)?;
        let found = guest.bytes(record, WIDGET_LEN as usize)?;
        if found != widget_record(widget) {
            problems.push(format!(
                "widget {} is {found:02x?}, declared {widget:?}",
                widget.id
            ));
        }
    }
    for background in l6max::STOCK_BACKGROUNDS {
        let slot = l6max::gui_background_table + u32::from(background.id) * 4;
        let found = guest.bytes(guest.u32(slot)?, BACKGROUND_LEN as usize)?;
        if found != background_record(background) {
            problems.push(format!(
                "background {} is {found:02x?}, declared {background:?}",
                background.id
            ));
        }
    }
    let mut path = Vec::new();
    check_node(
        guest,
        &text,
        &l6max::STOCK_MENU,
        l6max::MENU_NODE_MAIN,
        &mut path,
        &mut problems,
    )?;
    Ok(problems)
}

fn check_node<'a>(
    guest: &Guest,
    text: &dyn Fn(u16) -> Result<String, Error>,
    menu: &'a StockMenu,
    node: u32,
    path: &mut Vec<&'a str>,
    problems: &mut Vec<String>,
) -> Result<(), Error> {
    let at = || format!("menu {:?}", path.join(" > "));
    if let Some(address) = declared_node(path)
        && address != node
    {
        problems.push(format!(
            "{} is at {node:#010x}, declared at {address:#010x}",
            at()
        ));
    }
    let title = text(guest.u16(node + l6max::MENU_NODE_TITLE as u32)?)?;
    if title != menu.title {
        problems.push(format!(
            "{} is titled {title:?}, declared {:?}",
            at(),
            menu.title
        ));
    }
    let count = usize::from(guest.u16(node + l6max::MENU_NODE_CHILD_COUNT as u32)?);
    let children = guest.u32(node + l6max::MENU_NODE_CHILDREN as u32)?;
    let flags = guest.u32(node + l6max::MENU_NODE_FLAGS as u32)?;
    let kind = if flags & NODE_CHOICE != 0 {
        StockMenuKind::Choice
    } else if count > 0 {
        StockMenuKind::Menu
    } else {
        StockMenuKind::Action
    };
    if kind != menu.kind {
        problems.push(format!(
            "{} is a {kind:?}, declared a {:?}",
            at(),
            menu.kind
        ));
    }
    if count != menu.entries.len() {
        problems.push(format!(
            "{} has {count} entries, declared {}",
            at(),
            menu.entries.len()
        ));
        return Ok(());
    }
    for (index, entry) in menu.entries.iter().enumerate() {
        let child = guest.u32(children + index as u32 * 4)?;
        path.push(entry.title);
        check_node(guest, text, entry, child, path, problems)?;
        path.pop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_free_layout_reads_back_as_declared() {
        let mut bytes = vec![0u8; 0x8030_0000];
        let mut guest = Guest::new(&mut bytes);
        lay_out_l6max(&mut guest).unwrap();
        assert_eq!(check_l6max(&guest).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn a_wrong_title_is_reported_with_its_path() {
        let mut bytes = vec![0u8; 0x8030_0000];
        let mut guest = Guest::new(&mut bytes);
        lay_out_l6max(&mut guest).unwrap();
        let system = l6max::MENU_NODE_SYSTEM + l6max::MENU_NODE_TITLE as u32;
        guest
            .write(system, &l6max::MENU_TEXT_CANCEL.to_le_bytes())
            .unwrap();
        let problems = check_l6max(&guest).unwrap();
        assert_eq!(
            problems,
            ["menu \"System\" is titled \"Cancel\", declared \"System\""]
        );
    }
}
