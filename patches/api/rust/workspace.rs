//! Link metadata for a workspace cleared by the stock startup sequence.

/// Encode a declaration for a non-runtime `.patch_workspaces` section.
/// The linker must retain the section in the ELF. The patch compiler strips
/// it from the payload and applies it when constructing the firmware image.
pub const fn startup_zero_fill(
    row_address: u32,
    workspace_address: u32,
    workspace_bytes: u32,
    stock_row_sha256: &[u8; 64],
) -> [u8; 76] {
    let words = [row_address, workspace_address, workspace_bytes];
    let mut result = [0; 76];
    let mut word = 0;
    while word < words.len() {
        let bytes = words[word].to_le_bytes();
        let mut byte = 0;
        while byte < bytes.len() {
            result[4 * word + byte] = bytes[byte];
            byte += 1;
        }
        word += 1;
    }
    let mut byte = 0;
    while byte < stock_row_sha256.len() {
        result[12 + byte] = stock_row_sha256[byte];
        byte += 1;
    }
    result
}
