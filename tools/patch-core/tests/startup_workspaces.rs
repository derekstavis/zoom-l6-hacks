use patch_core::{
    compose::{Image, Unit, compose},
    startup::Workspace,
};
use sha2::{Digest, Sha256};

const MAIN: u32 = 0x8000_0000;
const ROW: usize = 0x10;
const SDRAM: u32 = 0x8300_0000;

fn fixture() -> (Vec<u8>, Workspace) {
    let mut firmware = vec![0; 0x80];
    firmware[ROW + 4..ROW + 8].copy_from_slice(&SDRAM.to_le_bytes());
    firmware[ROW + 8..ROW + 12].copy_from_slice(&0x100u32.to_le_bytes());
    let guard = format!("{:x}", Sha256::digest(&firmware[ROW..ROW + 16]));
    let record: Vec<_> = [MAIN + ROW as u32, SDRAM + 0x100, 0x200]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .chain(guard.bytes())
        .collect();
    let mut workspaces = Workspace::from_elf_section(&record).unwrap();
    (firmware, workspaces.pop().unwrap())
}

fn compose_workspaces(firmware: &mut Vec<u8>, workspaces: Vec<Workspace>) -> Result<(), String> {
    let original_length = firmware.len();
    let payload_base = MAIN + original_length as u32;
    compose(
        Image {
            firmware,
            original_length,
            padding: &[0xff; 0x100],
            firmware_base: MAIN,
            slot_end: MAIN + 0x200,
        },
        None,
        vec![Unit {
            name: "test-patch".into(),
            base: payload_base,
            payload: vec![0; 32],
            hooks: Vec::new(),
            workspaces,
            identity: payload_base + 8,
        }],
    )?;
    Ok(())
}

#[test]
fn declared_workspace_extends_only_the_guarded_descriptor_length() {
    let (mut firmware, workspace) = fixture();
    let mut expected = firmware[ROW..ROW + 16].to_vec();
    expected[8..12].copy_from_slice(&0x300u32.to_le_bytes());
    compose_workspaces(&mut firmware, vec![workspace]).unwrap();
    assert_eq!(&firmware[ROW..ROW + 16], expected);
}

#[test]
fn startup_workspaces_reject_stale_descriptors_and_overlaps() {
    let (mut damaged, workspace) = fixture();
    damaged[ROW + 15] ^= 1;
    let error = compose_workspaces(&mut damaged, vec![workspace]).unwrap_err();
    assert!(error.contains("row guard failed"), "{error}");

    let (mut firmware, workspace) = fixture();
    let error = compose_workspaces(&mut firmware, vec![workspace.clone(), workspace]).unwrap_err();
    assert!(error.contains("overlaps another workspace"), "{error}");
}
