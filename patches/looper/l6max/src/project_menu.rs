//! The stock menu controller owns cursor movement, scrolling and Back. The
//! storage task supplies a page of validated project names.
use super::{
    audio::{ProjectCommand, ProjectReply},
    project::{Folder, PAGE_SIZE, ProjectPage},
    settings::Node,
    *,
};

menu_items! {
    TEXT => "Project" => info;
    TEXT => "Select Project" => info;
    TEXT => "Create Empty" => info;
    TEXT => "Save Project" => info;
    TEXT => "Next Page" => info;
    TEXT => "Previous Page" => info;
    TEXT => "Looper project row 1" => info;
    TEXT => "Looper project row 2" => info;
    TEXT => "Looper project row 3" => info;
    TEXT => "Looper project row 4" => info;
    TEXT => "Looper project row 5" => info;
    TEXT => "Looper project row 6" => info;
    TEXT => "Looper project row 7" => info;
    TEXT => "Looper project row 8" => info;
}

const LABEL_KEYS: [&[u8]; PAGE_SIZE] = [
    b"Looper project row 1",
    b"Looper project row 2",
    b"Looper project row 3",
    b"Looper project row 4",
    b"Looper project row 5",
    b"Looper project row 6",
    b"Looper project row 7",
    b"Looper project row 8",
];

#[derive(Clone, Copy)]
struct Label {
    id: u16,
    pointer: *const u16,
    length: u16,
    text: [u16; 25],
}

impl Label {
    const EMPTY: Self = Self {
        id: 0,
        pointer: core::ptr::null(),
        length: 0,
        text: [0; 25],
    };
}

struct Picker {
    options: [Node; 3],
    option_links: [u32; 3],
    list: Node,
    rows: [Node; PAGE_SIZE + 2],
    links: [u32; PAGE_SIZE + 2],
    labels: [Label; PAGE_SIZE],
    pointers: *mut *const u16,
    lengths: *mut u16,
    page: ProjectPage,
    anchor: Option<Folder>,
    reverse: bool,
}

#[unsafe(link_section = ".data.looper")]
static mut PICKER: Picker = Picker {
    options: [Node::EMPTY; 3],
    option_links: [0; 3],
    list: Node::EMPTY,
    rows: [Node::EMPTY; PAGE_SIZE + 2],
    links: [0; PAGE_SIZE + 2],
    labels: [Label::EMPTY; PAGE_SIZE],
    pointers: core::ptr::null_mut(),
    lengths: core::ptr::null_mut(),
    page: ProjectPage::EMPTY,
    anchor: None,
    reverse: false,
};

pub(super) fn owns_key(key: UiEventId) -> bool {
    (UiEventId::PLAY_STOP.0..=UiEventId::MENU.0 + 3).contains(&key.0)
}

pub(super) unsafe fn open(target: *mut Node, state: &State) -> u32 {
    if state.transport != Transport::Stopped || audio::project_busy() {
        unsafe { gui_notification_show(NotificationId(13)) };
        return 0;
    }
    unsafe {
        bind(target);
        menu_open_submenu()
    }
}

pub(super) unsafe fn bind(target: *mut Node) {
    unsafe {
        let picker = &mut *addr_of_mut!(PICKER);
        picker.options[0] = Node::new(0, b"Select Project", browse_first);
        picker.options[1] = Node::new(1, b"Create Empty", create_empty);
        picker.options[2] = Node::new(2, b"Save Project", save_project);
        for index in 0..picker.options.len() {
            picker.option_links[index] = addr_of_mut!(picker.options[index]) as u32;
        }
        (*target).bind(&picker.option_links, 0, false);
    }
}

unsafe extern "C" fn browse_first() -> u32 {
    browse(None, false);
    0
}

unsafe extern "C" fn save_project() -> u32 {
    unsafe {
        if audio::modify(&*addr_of_mut!(STATE), audio::Change::Save) {
            gui_periodic_callback_register(UPDATE_SLOT, refresh, 100);
        } else {
            gui_notification_show(NotificationId(13));
        }
    }
    0
}

unsafe extern "C" fn create_empty() -> u32 {
    start(ProjectCommand::New);
    0
}

fn browse(anchor: Option<Folder>, reverse: bool) {
    unsafe {
        let picker = &mut *addr_of_mut!(PICKER);
        picker.anchor = anchor;
        picker.reverse = reverse;
    }
    start(ProjectCommand::Browse { anchor, reverse });
}

fn start(command: ProjectCommand) {
    unsafe {
        if audio::project_command(command) {
            gui_periodic_callback_register(UPDATE_SLOT, refresh, 100);
        } else {
            gui_notification_show(NotificationId(13));
        }
    }
}

unsafe extern "C" fn choose() -> u32 {
    let picker = unsafe { &*(&raw const PICKER) };
    let row = usize::from(picker.list.selected);
    if row < picker.page.len {
        start(ProjectCommand::Select(picker.page.names[row]));
    } else if row == picker.page.len
        && (picker.reverse && picker.page.more || !picker.reverse && picker.anchor.is_some())
    {
        browse(Some(picker.page.names[0]), true);
    } else if picker.page.len > 0 {
        browse(Some(picker.page.names[picker.page.len - 1]), false);
    }
    0
}

pub(super) unsafe fn apply(reply: &ProjectReply, now: u32) {
    unsafe {
        match reply {
            ProjectReply::Page(page) if page.len > 0 => {
                if !show(page, (*addr_of_mut!(STATE)).project) {
                    gui_notification_show(NotificationId(13));
                }
            }
            ProjectReply::Page(_) => {
                gui_push_window(window());
                notice(Status::NoProjects, now);
            }
            ProjectReply::Unavailable => {
                gui_push_window(window());
                notice(Status::ProjectUnavailable, now);
            }
            ProjectReply::Edited(project, edit) => {
                let state = &mut *addr_of_mut!(STATE);
                state.project_dirty = false;
                state.project_generation = Some(project.generation);
                audio::update_edit(state, *project, *edit, now);
                paint(state);
            }
            ProjectReply::Saved(project, change) => {
                if (*addr_of_mut!(STATE)).in_settings {
                    gui_push_window(window());
                }
                let state = &mut *addr_of_mut!(STATE);
                state.project_dirty = false;
                state.project_generation = Some(project.generation);
                if let audio::Change::Clear(mask) = change {
                    state.clear_parts(*mask);
                    state.take.length = project.frames.div_ceil(48);
                } else {
                    state.show_status(Status::TakeSaved, now);
                }
                paint(state);
            }
            ProjectReply::Empty | ProjectReply::Selected(..) => {
                let state = &mut *addr_of_mut!(STATE);
                state.project = None;
                state.project_generation = None;
                state.project_dirty = false;
                state.take = Take::new();
                state.previous = Take::new();
                state.target = 0;
                state.can_undo = false;
                state.redo = false;
                if let ProjectReply::Selected(folder, take) = reply {
                    state.project = Some(*folder);
                    state.project_generation = Some(take.generation);
                    state.take = take.take();
                }
                let status = if state.project.is_some() {
                    Status::ProjectSelected
                } else {
                    Status::NewProject
                };
                gui_push_window(window());
                notice(status, now);
            }
        }
    }
}

unsafe fn notice(status: Status, now: u32) {
    unsafe {
        let state = &mut *addr_of_mut!(STATE);
        state.show_status(status, now);
        paint(state);
    }
}

unsafe fn show(page: &ProjectPage, current: Option<Folder>) -> bool {
    unsafe {
        restore_labels();
        let picker = &mut *addr_of_mut!(PICKER);
        let pointers = gui_text_pointers_by_language.read() as *mut *const u16;
        let lengths = gui_text_lengths_by_language.read() as *mut u16;
        // menu_text_id also checks that these are the loader's extended tables.
        for (label, key) in picker.labels.iter_mut().zip(LABEL_KEYS) {
            label.id = menu_text_id(key).0 as u16;
            if label.id == 0 {
                return false;
            }
        }
        picker.pointers = pointers;
        picker.lengths = lengths;
        picker.page = *page;
        let mut active = None;
        for index in 0..page.len {
            let label = &mut picker.labels[index];
            let id = usize::from(label.id);
            label.pointer = read_volatile(pointers.add(id));
            label.length = read_volatile(lengths.add(id));
            let folder = page.names[index];
            let name = folder.name();
            for (slot, byte) in label
                .text
                .iter_mut()
                .zip(name.iter().copied().chain(core::iter::repeat(0)))
            {
                *slot = u16::from(byte);
            }
            write_volatile(pointers.add(id), label.text.as_ptr());
            write_volatile(lengths.add(id), name.len() as u16);
            picker.rows[index] = Node::new(index, b"", choose);
            picker.rows[index].title = label.id;
            if Some(folder) == current {
                active = Some(index);
            }
        }
        let mut count = page.len;
        if if picker.reverse {
            page.more
        } else {
            picker.anchor.is_some()
        } {
            picker.rows[count] = Node::new(count, b"Previous Page", choose);
            count += 1;
        }
        if if picker.reverse {
            picker.anchor.is_some()
        } else {
            page.more
        } {
            picker.rows[count] = Node::new(count, b"Next Page", choose);
            count += 1;
        }
        for index in 0..count {
            picker.links[index] = addr_of_mut!(picker.rows[index]) as u32;
        }
        picker.list = Node::new(0, b"Select Project", list_action);
        picker.list.bind(
            &picker.links[..count],
            active.unwrap_or(0),
            active.is_some(),
        );
        menu_controller(MenuCommand::Leave);
        menu_nav_set(MenuContext::MAIN, 2, addr_of_mut!(picker.list).cast());
        menu_controller(MenuCommand::Draw);
        true
    }
}

pub(super) unsafe fn restore_labels() {
    unsafe {
        let picker = &mut *addr_of_mut!(PICKER);
        if !picker.pointers.is_null() {
            for label in &mut picker.labels[..picker.page.len] {
                write_volatile(picker.pointers.add(usize::from(label.id)), label.pointer);
                write_volatile(picker.lengths.add(usize::from(label.id)), label.length);
            }
            picker.pointers = core::ptr::null_mut();
        }
    }
}

unsafe extern "C" fn list_action() -> u32 {
    0
}
