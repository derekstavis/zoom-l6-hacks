// The stock L6max MAIN 1.10 menus as navigation shows them on the device:
// titles in order, nesting, and whether an entry opens a menu, offers a
// choice of options or runs an action. Firmware-free host tools lay out
// these menus; with firmware, l6-host-hle checks them against the image.

use super::menu::{
    MENU_NODE_MAIN, MENU_NODE_MIXER, MENU_NODE_PROJECT, MENU_NODE_SOUND_PAD, MENU_NODE_SYSTEM,
};

/// What an entry does when it is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockMenuKind {
    /// Opens its entries as a menu.
    Menu,
    /// Lists its entries as options and marks the current one.
    Choice,
    /// Runs a stock action.
    Action,
}

/// One stock menu entry.
#[derive(Clone, Copy, Debug)]
pub struct StockMenu {
    pub title: &'static str,
    pub kind: StockMenuKind,
    pub entries: &'static [StockMenu],
}

impl StockMenu {
    const fn menu(title: &'static str, entries: &'static [StockMenu]) -> Self {
        Self {
            title,
            kind: StockMenuKind::Menu,
            entries,
        }
    }
    const fn choice(title: &'static str, entries: &'static [StockMenu]) -> Self {
        Self {
            title,
            kind: StockMenuKind::Choice,
            entries,
        }
    }
    const fn action(title: &'static str) -> Self {
        Self {
            title,
            kind: StockMenuKind::Action,
            entries: &[],
        }
    }
}

/// Context 0's root menu. Its entries at the paths in `STOCK_MENU_NODES`
/// are the nodes patches extend.
pub const STOCK_MENU: StockMenu = StockMenu::menu(
    "Menu",
    &[
        StockMenu::menu(
            "Project",
            &[
                StockMenu::action("Create Empty"),
                StockMenu::action("Select"),
                StockMenu::action("Assign File"),
                StockMenu::action("Delete"),
                StockMenu::action("Rename"),
                StockMenu::choice(
                    "Protect",
                    &[StockMenu::action("On"), StockMenu::action("Off")],
                ),
                StockMenu::action("Copy"),
            ],
        ),
        StockMenu::choice(
            "Recorder Mode",
            &[
                StockMenu::action("Multi Track"),
                StockMenu::action("Master Only"),
            ],
        ),
        StockMenu::menu(
            "Sound Pad",
            &[
                StockMenu::menu(
                    "Sound Assign",
                    &[
                        StockMenu::action("Sound Pad 1"),
                        StockMenu::action("Sound Pad 2"),
                        StockMenu::action("Sound Pad 3"),
                        StockMenu::action("Sound Pad 4"),
                    ],
                ),
                StockMenu::menu(
                    "Play Mode",
                    &[
                        StockMenu::choice(
                            "Sound Pad 1",
                            &[
                                StockMenu::action("One-shot"),
                                StockMenu::action("Loop"),
                                StockMenu::action("Hold"),
                            ],
                        ),
                        StockMenu::choice(
                            "Sound Pad 2",
                            &[
                                StockMenu::action("One-shot"),
                                StockMenu::action("Loop"),
                                StockMenu::action("Hold"),
                            ],
                        ),
                        StockMenu::choice(
                            "Sound Pad 3",
                            &[
                                StockMenu::action("One-shot"),
                                StockMenu::action("Loop"),
                                StockMenu::action("Hold"),
                            ],
                        ),
                        StockMenu::choice(
                            "Sound Pad 4",
                            &[
                                StockMenu::action("One-shot"),
                                StockMenu::action("Loop"),
                                StockMenu::action("Hold"),
                            ],
                        ),
                    ],
                ),
                StockMenu::menu(
                    "Level",
                    &[
                        StockMenu::action("Sound Pad 1"),
                        StockMenu::action("Sound Pad 2"),
                        StockMenu::action("Sound Pad 3"),
                        StockMenu::action("Sound Pad 4"),
                    ],
                ),
                StockMenu::menu(
                    "MIDI Clock Sync",
                    &[
                        StockMenu::choice(
                            "Sound Pad 1",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                        StockMenu::choice(
                            "Sound Pad 2",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                        StockMenu::choice(
                            "Sound Pad 3",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                        StockMenu::choice(
                            "Sound Pad 4",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                    ],
                ),
                StockMenu::choice(
                    "MIDI Clock Source",
                    &[
                        StockMenu::action("Auto"),
                        StockMenu::action("MIDI IN"),
                        StockMenu::action("USB MIDI"),
                    ],
                ),
            ],
        ),
        StockMenu::menu(
            "Mixer",
            &[
                StockMenu::menu(
                    "Effect Parameter",
                    &[
                        StockMenu::menu(
                            "Hall",
                            &[StockMenu::action("DECAY"), StockMenu::action("TONE")],
                        ),
                        StockMenu::menu(
                            "Room",
                            &[StockMenu::action("DECAY"), StockMenu::action("TONE")],
                        ),
                        StockMenu::menu(
                            "Spring",
                            &[StockMenu::action("DWELL"), StockMenu::action("TONE")],
                        ),
                        StockMenu::menu(
                            "Delay",
                            &[StockMenu::action("TIME"), StockMenu::action("FEEDBACK")],
                        ),
                        StockMenu::menu(
                            "Echo",
                            &[StockMenu::action("TIME"), StockMenu::action("REPEAT")],
                        ),
                    ],
                ),
                StockMenu::menu(
                    "Effect Return",
                    &[
                        StockMenu::choice(
                            "Sub-Mix",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                        StockMenu::choice(
                            "Mix Minus",
                            &[StockMenu::action("Off"), StockMenu::action("On")],
                        ),
                    ],
                ),
                StockMenu::action("Load Default Scene"),
                StockMenu::choice(
                    "Monitor Point",
                    &[
                        StockMenu::action("Pre Master Fader"),
                        StockMenu::action("Pre Master Fader + Comp"),
                        StockMenu::action("Post Master Fader"),
                    ],
                ),
                StockMenu::choice(
                    "Sub-Out Point",
                    &[
                        StockMenu::action("Pre Master Fader"),
                        StockMenu::action("Pre Master Fader + Comp"),
                        StockMenu::action("Post Master Fader"),
                    ],
                ),
                StockMenu::choice(
                    "Mixer Control via MIDI",
                    &[StockMenu::action("Off"), StockMenu::action("On")],
                ),
            ],
        ),
        StockMenu::menu(
            "SD Card",
            &[
                StockMenu::action("Format"),
                StockMenu::action("Quick Test"),
                StockMenu::action("Full Test"),
            ],
        ),
        StockMenu::action("USB File Transfer"),
        StockMenu::menu(
            "USB Audio Interface",
            &[
                StockMenu::choice(
                    "Mode",
                    &[
                        StockMenu::action("Stereo Mix"),
                        StockMenu::action("Multi Track"),
                    ],
                ),
                StockMenu::choice(
                    "USB Mix Minus",
                    &[StockMenu::action("Off"), StockMenu::action("On")],
                ),
                StockMenu::menu(
                    "Send Level",
                    &[
                        StockMenu::action("Track 1"),
                        StockMenu::action("Track 2"),
                        StockMenu::action("Track 3"),
                        StockMenu::action("Track 4"),
                        StockMenu::action("Track 5"),
                        StockMenu::action("Track 6"),
                        StockMenu::action("Track 7"),
                        StockMenu::action("Track 8"),
                    ],
                ),
            ],
        ),
        StockMenu::menu(
            "System",
            &[
                StockMenu::action("Date/Time"),
                StockMenu::choice(
                    "Battery Type",
                    &[
                        StockMenu::action("Alkaline"),
                        StockMenu::action("Ni-MH"),
                        StockMenu::action("Lithium"),
                    ],
                ),
                StockMenu::choice(
                    "Auto Power Off",
                    &[StockMenu::action("10 Hours"), StockMenu::action("Never")],
                ),
                StockMenu::choice(
                    "Display Brightness",
                    &[
                        StockMenu::action("Dark"),
                        StockMenu::action("Medium"),
                        StockMenu::action("Bright"),
                    ],
                ),
                StockMenu::choice(
                    "Power Saving",
                    &[
                        StockMenu::action("30sec"),
                        StockMenu::action("1min"),
                        StockMenu::action("3min"),
                        StockMenu::action("5min"),
                        StockMenu::action("Off"),
                    ],
                ),
                StockMenu::action("Firmware"),
                StockMenu::action("Reset All Settings"),
            ],
        ),
        StockMenu::action("Help"),
    ],
);

/// The declared node of each menu patches extend, by title path from the root.
pub const STOCK_MENU_NODES: &[(&[&str], u32)] = &[
    (&[], MENU_NODE_MAIN),
    (&["Project"], MENU_NODE_PROJECT),
    (&["Sound Pad"], MENU_NODE_SOUND_PAD),
    (&["Mixer"], MENU_NODE_MIXER),
    (&["System"], MENU_NODE_SYSTEM),
];
