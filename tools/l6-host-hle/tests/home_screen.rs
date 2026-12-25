//! The recorder home screen the HLE shows after boot, without firmware.

use l6_host_hle::{Card, Element, Machine};

fn home(card: bool) -> l6_host_hle::Scene {
    let mut machine = Machine::l6max(None).unwrap();
    if card {
        machine.insert_card(Card::default());
    }
    machine.boot().unwrap();
    machine.scene().clone()
}

fn texts(scene: &l6_host_hle::Scene) -> Vec<(u16, String)> {
    scene
        .layers
        .iter()
        .flatten()
        .filter_map(|element| match element {
            Element::Text { widget, text, .. } => Some((*widget, text.clone())),
            _ => None,
        })
        .collect()
}

fn bitmaps(scene: &l6_host_hle::Scene) -> Vec<(u16, u16, u16)> {
    scene
        .layers
        .iter()
        .flatten()
        .filter_map(|element| match element {
            Element::Bitmap {
                background,
                bitmap,
                width,
                ..
            } => Some((*background, *bitmap, *width)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_empty_card_shows_no_file_stopped_at_zero() {
    let scene = home(true);
    let mut shown = texts(&scene);
    shown.sort();
    assert_eq!(
        shown,
        [
            (4, "No File".to_owned()),
            (5, "00:00:00".to_owned()),
            (6, "--:--:--".to_owned()),
        ]
    );
    let mut placed = bitmaps(&scene);
    placed.sort();
    // Title band, project icon, stop icon and the progress frame; the bar is
    // empty, and there is no battery icon on external power.
    assert_eq!(
        placed,
        [
            (5, 94, 128),
            (6, 15, 9),
            (7, 44, 13),
            (8, 92, 0),
            (9, 93, 69)
        ]
    );
}

#[test]
fn without_a_card_the_title_says_so() {
    assert!(texts(&home(false)).contains(&(4, "No SD Card".to_owned())));
}
