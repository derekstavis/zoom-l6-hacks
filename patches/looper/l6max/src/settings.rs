//! Native settings menus. The firmware owns navigation, radio marks, scroll,
//! input repeat, and Back. This module only supplies nodes and their actions.
use super::*;

const RECORD_SECTION: usize = cfg!(patch_feature = "sd-playback") as usize;
const FIRST_SETUP: usize = RECORD_SECTION + 1;
const FIRST_CLEAR: usize = FIRST_SETUP + PART_COUNT;
const CLEAR_ALL: usize = FIRST_CLEAR + PART_COUNT;
const SECTIONS: [&[u8]; CLEAR_ALL + 2] = [
    #[cfg(patch_feature = "sd-playback")]
    b"Project",
    b"Record Part",
    b"Setup A",
    b"Setup B",
    b"Setup C",
    b"Setup D",
    b"Clear A?",
    b"Clear B?",
    b"Clear C?",
    b"Clear D?",
    b"Clear All?",
    b"Exit Looper?",
];
const PART_CHOICES: [&[u8]; PART_COUNT] = [b"Part A", b"Part B", b"Part C", b"Part D"];
const FIELDS: [&[u8]; 6] = [
    b"Source",
    b"Level",
    b"Input Port",
    b"Input Channel",
    b"Output Port",
    b"Output Channel",
];
const SOURCES: [&[u8]; 9] = [
    b"CH1", b"CH2", b"CH3", b"CH4", b"CH5", b"CH6", b"CH7", b"CH8", b"MIDI",
];
const LEVELS: [&[u8]; 11] = [
    b"0%", b"10%", b"20%", b"30%", b"40%", b"50%", b"60%", b"70%", b"80%", b"90%", b"100%",
];
const CHANNELS: [&[u8]; 16] = [
    b"1", b"2", b"3", b"4", b"5", b"6", b"7", b"8", b"9", b"10", b"11", b"12", b"13", b"14", b"15",
    b"16",
];
const PORTS: [&[u8]; 2] = [b"Jack", b"USB"];

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Node {
    index: u32,
    flags: u32,
    requirements: u32,
    pub(super) title: u16,
    title_padding: u16,
    children: u32,
    count: u16,
    pub(super) selected: u16,
    scroll: u16,
    scroll_padding: u16,
    refresh: u32,
    reserved: u32,
    action: u32,
}

const _: () = {
    assert!(core::mem::size_of::<Node>() == core::mem::size_of::<MenuNode>());
    assert!(core::mem::offset_of!(Node, title) == core::mem::offset_of!(MenuNode, title));
    assert!(core::mem::offset_of!(Node, children) == core::mem::offset_of!(MenuNode, children));
    assert!(core::mem::offset_of!(Node, selected) == core::mem::offset_of!(MenuNode, selected));
    assert!(core::mem::offset_of!(Node, action) == core::mem::offset_of!(MenuNode, action));
};

impl Node {
    pub(super) const EMPTY: Self = Self {
        index: 0,
        flags: 0,
        requirements: 0,
        title: 0,
        title_padding: 0,
        children: 0,
        count: 0,
        selected: 0,
        scroll: 0,
        scroll_padding: 0,
        refresh: 0,
        reserved: 0,
        action: 0,
    };

    pub(super) unsafe fn new(
        index: usize,
        title: &[u8],
        action: unsafe extern "C" fn() -> u32,
    ) -> Self {
        Self {
            index: index as u32,
            title: match title {
                b"Level" => TextId::LEVEL.0 as u16,
                b"Cancel" => TextId::CANCEL.0 as u16,
                _ => unsafe { menu_text_id(title).0 as u16 },
            },
            action: action as u32,
            ..Self::EMPTY
        }
    }

    pub(super) fn bind(&mut self, links: &[u32], selected: usize, radio: bool) {
        self.flags = if radio { 4 } else { 0 };
        self.children = links.as_ptr() as u32;
        self.count = links.len() as u16;
        self.selected = selected as u16;
        self.scroll = 0;
    }
}

struct Tree {
    root: Node,
    sections: [Node; SECTIONS.len()],
    fields: [Node; FIELDS.len()],
    choices: [Node; CHANNELS.len()],
    root_links: [u32; SECTIONS.len()],
    part_links: [u32; FIELDS.len()],
    choice_links: [u32; CHANNELS.len()],
    field: usize,
    choice_parent: u32,
    previous_title: u16,
    previous_context: u8,
    previous_depth: u8,
    previous_stack: [Ptr<MenuNode>; MENU_CONTROLLER_STACK_LEN],
}

// Owned by the UI task. Nodes and child arrays remain at fixed addresses
// until the native tree has been removed from the navigation stack.
#[unsafe(link_section = ".data.looper")]
static mut TREE: Tree = Tree {
    root: Node::EMPTY,
    sections: [Node::EMPTY; SECTIONS.len()],
    fields: [Node::EMPTY; FIELDS.len()],
    choices: [Node::EMPTY; CHANNELS.len()],
    root_links: [0; SECTIONS.len()],
    part_links: [0; FIELDS.len()],
    choice_links: [0; CHANNELS.len()],
    field: 0,
    choice_parent: 0,
    previous_title: 0,
    previous_context: 0,
    previous_depth: 0,
    previous_stack: [Ptr::NULL; MENU_CONTROLLER_STACK_LEN],
};

// The stock recorder uses context 0. Borrow its stack for the duration
// of the Looper menu, then restore the recorder's navigation state.
const CONTEXT: usize = MenuContext::MAIN.0 as usize;

pub(super) unsafe fn open(armed_setup: Option<usize>) {
    unsafe {
        let tree = &mut *addr_of_mut!(TREE);
        let controller = menu_controller_state.as_ptr();
        tree.previous_title = view::title_resource();
        tree.previous_context = read_volatile(&raw const (*controller).context);
        tree.previous_depth = read_volatile(&raw const (*controller).depths[CONTEXT]);
        for (index, entry) in tree.previous_stack.iter_mut().enumerate() {
            *entry = read_volatile(&raw const (*controller).stacks[CONTEXT][index]);
        }

        tree.root = Node::new(0, b"Looper settings", root_action);
        for (index, name) in SECTIONS.iter().enumerate() {
            tree.sections[index] = Node::new(index, name, section);
            tree.root_links[index] = addr_of_mut!(tree.sections[index]) as u32;
        }
        let selected = armed_setup.map_or(0, |part| FIRST_SETUP + part);
        tree.root.bind(&tree.root_links, selected, false);
        tree.root.scroll = selected.saturating_sub(2) as u16;
        (*addr_of_mut!(STATE)).in_settings = true;
        menu_nav_set(MenuContext(CONTEXT as u32), 0, addr_of_mut!(tree.root).cast());
        if let Some(part) = armed_setup {
            let midi = (*addr_of_mut!(STATE)).take.parts[part].source == 9;
            prepare_setup(tree, selected, midi);
            menu_nav_set(
                MenuContext(CONTEXT as u32),
                1,
                addr_of_mut!(tree.sections[selected]).cast(),
            );
        }
        gui_push_window(gui_main_menu_window.as_ptr());
    }
}

pub(super) unsafe fn restore() {
    unsafe {
        let tree = &*addr_of_mut!(TREE);
        // Direct window switches skip the native Back redraw. Leaving the
        // submenu title on widget 7 blocks the recorder knob popup.
        view::restore_title(tree.previous_title);
        let controller = menu_controller_state.as_mut_ptr();
        for (index, entry) in tree.previous_stack.iter().enumerate() {
            write_volatile(&raw mut (*controller).stacks[CONTEXT][index], *entry);
        }
        write_volatile(&raw mut (*controller).depths[CONTEXT], tree.previous_depth);
        write_volatile(&raw mut (*controller).context, tree.previous_context);
        #[cfg(patch_feature = "sd-playback")]
        project_menu::restore_labels();
        (*addr_of_mut!(STATE)).in_settings = false;
    }
}

/// Only the active native value list refers to this bounded pool.
unsafe fn choices(
    tree: &mut Tree,
    parent: *mut Node,
    names: &[&[u8]],
    selected: usize,
    radio: bool,
) {
    unsafe {
        for (index, name) in names.iter().enumerate() {
            tree.choices[index] = Node::new(index, name, choose);
            tree.choice_links[index] = addr_of_mut!(tree.choices[index]) as u32;
        }
        (*parent).bind(&tree.choice_links[..names.len()], selected, radio);
        tree.choice_parent = parent as u32;
    }
}

fn part_section(section: usize) -> usize {
    section - FIRST_SETUP
}

unsafe fn bind_setup(tree: &mut Tree, section: usize, midi: bool) {
    let ids: &[usize] = if midi { &[0, 2, 3, 4, 5] } else { &[0, 1] };
    for (index, id) in ids.iter().copied().enumerate() {
        tree.fields[id].index = index as u32;
        tree.part_links[index] = addr_of_mut!(tree.fields[id]) as u32;
    }
    tree.sections[section].bind(&tree.part_links[..ids.len()], 0, false);
}

unsafe fn prepare_setup(tree: &mut Tree, section: usize, midi: bool) {
    unsafe {
        for (index, name) in FIELDS.iter().enumerate() {
            tree.fields[index] = Node::new(index, name, field);
        }
        bind_setup(tree, section, midi);
    }
}

unsafe extern "C" fn section() -> u32 {
    unsafe {
        let tree = &mut *addr_of_mut!(TREE);
        let state = &mut *addr_of_mut!(STATE);
        let index = tree.root.selected as usize;
        let target = addr_of_mut!(tree.sections[index]);
        match index {
            #[cfg(patch_feature = "sd-playback")]
            0 => return project_menu::open(target, state),
            RECORD_SECTION => choices(tree, target, &PART_CHOICES, state.target, true),
            FIRST_SETUP..FIRST_CLEAR => {
                prepare_setup(
                    tree,
                    index,
                    state.take.parts[part_section(index)].source == 9,
                );
            }
            FIRST_CLEAR..=CLEAR_ALL => {
                if state.transport != Transport::Stopped {
                    gui_notification_show(NotificationId(13));
                    return 0;
                }
                choices(tree, target, &[b"Cancel", b"Clear"], 0, false);
            }
            _ => choices(tree, target, &[b"Stay", b"Stop & Exit"], 0, false),
        }
        menu_open_submenu()
    }
}

unsafe extern "C" fn field() -> u32 {
    unsafe {
        let tree = &mut *addr_of_mut!(TREE);
        let state = &*addr_of_mut!(STATE);
        let section = tree.root.selected as usize;
        let part = &state.take.parts[part_section(section)];
        let selected = tree.sections[section].selected as usize;
        let id = if part.source == MIDI_SOURCE && selected != 0 {
            selected + 1
        } else {
            selected
        };
        if state.transport != Transport::Stopped && id != 1 {
            gui_notification_show(NotificationId(13));
            return 0;
        }
        if id == 0 && part.passes != 0 {
            gui_notification_show(NotificationId(21));
            return 0;
        }
        tree.field = id;
        let target = addr_of_mut!(tree.fields[id]);
        let (names, selected): (&[&[u8]], usize) = match id {
            0 => (&SOURCES, part.source as usize - 1),
            1 => (&LEVELS, part.level as usize),
            2 => (&PORTS, usize::from(part.input_usb)),
            3 => (&CHANNELS, part.input_channel as usize - 1),
            4 => (&PORTS, usize::from(part.output_usb)),
            _ => (&CHANNELS, part.output_channel as usize - 1),
        };
        choices(tree, target, names, selected, true);
        menu_open_submenu()
    }
}

unsafe extern "C" fn choose() -> u32 {
    unsafe {
        let tree = &mut *addr_of_mut!(TREE);
        let state = &mut *addr_of_mut!(STATE);
        let section = tree.root.selected as usize;
        let choice = (*(tree.choice_parent as *const Node)).selected as u8;
        match section {
            RECORD_SECTION => {
                state.target = choice as usize;
                gui_push_window(window());
            }
            FIRST_SETUP..FIRST_CLEAR => {
                let index = part_section(section);
                let part = &mut state.take.parts[index];
                match tree.field {
                    0 => {
                        if part.source != choice + 1 && state.redo && state.undo_part == index {
                            state.can_undo = false;
                            state.redo = false;
                        }
                        #[cfg(patch_feature = "sd-playback")]
                        {
                            state.project_dirty |= part.source != choice + 1;
                        }
                        part.source = choice + 1;
                        bind_setup(tree, section, part.source == MIDI_SOURCE);
                    }
                    1 => {
                        #[cfg(patch_feature = "sd-playback")]
                        {
                            state.project_dirty |= part.level != choice;
                        }
                        part.level = choice;
                    }
                    _ => {
                        #[cfg(patch_feature = "sd-playback")]
                        let before = (
                            part.input_usb,
                            part.input_channel,
                            part.output_usb,
                            part.output_channel,
                        );
                        match tree.field {
                            2 => part.input_usb = choice != 0,
                            3 => part.input_channel = choice + 1,
                            4 => part.output_usb = choice != 0,
                            _ => part.output_channel = choice + 1,
                        }
                        #[cfg(patch_feature = "sd-playback")]
                        {
                            let after = (
                                part.input_usb,
                                part.input_channel,
                                part.output_usb,
                                part.output_channel,
                            );
                            state.project_dirty |= before != after;
                        }
                    }
                }
                return 1;
            }
            FIRST_CLEAR..=CLEAR_ALL => {
                if choice == 1 {
                    let mask = if section == CLEAR_ALL {
                        (1 << PART_COUNT) - 1
                    } else {
                        1 << (section - FIRST_CLEAR)
                    };
                    #[cfg(not(patch_feature = "sd-playback"))]
                    state.clear_parts(mask);
                    #[cfg(patch_feature = "sd-playback")]
                    if !audio::modify(state, audio::Change::Clear(mask)) {
                        gui_notification_show(NotificationId(13));
                        return 0;
                    }
                }
                gui_push_window(window());
            }
            _ => {
                if choice == 0 {
                    gui_push_window(window());
                } else {
                    restore();
                    stop_session();
                    gui_push_window(gui_recorder_window.as_ptr());
                }
            }
        }
        0
    }
}

unsafe extern "C" fn root_action() -> u32 {
    0
}
