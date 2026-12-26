//! The MAIN image's startup copy: the scatter-load table that fills `.data`,
//! the tightly coupled memories and the zero-initialized regions before
//! `main` runs.

use firmware_api::l6max;

/// Where the MAIN image is mapped.
pub const IMAGE_BASE: u32 = 0x8000_0000;

/// One scatter-load row: load address, execution address, length, handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub load: u32,
    pub exec: u32,
    pub len: u32,
    pub handler: Handler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handler {
    Copy,
    Zero,
    Decompress,
}

fn word(image: &[u8], address: u32) -> Result<u32, String> {
    let offset = address
        .checked_sub(IMAGE_BASE)
        .map(|offset| offset as usize)
        .filter(|&offset| offset + 4 <= image.len())
        .ok_or(format!("{address:#010x} is outside the MAIN image"))?;
    Ok(u32::from_le_bytes(
        image[offset..offset + 4].try_into().unwrap(),
    ))
}

/// The L6max startup table, read from `image`.
pub fn l6max_regions(image: &[u8]) -> Result<Vec<Region>, String> {
    let mut regions = Vec::new();
    let mut row = l6max::startup_region_table;
    while row < l6max::startup_region_table_end {
        let handler = match word(image, row + 12)? {
            l6max::startup_region_copy => Handler::Copy,
            l6max::startup_region_zero => Handler::Zero,
            l6max::startup_region_decompress => Handler::Decompress,
            other => {
                return Err(format!(
                    "scatter-load row {row:#010x} has unknown handler {other:#010x}"
                ));
            }
        };
        regions.push(Region {
            load: word(image, row)?,
            exec: word(image, row + 4)?,
            len: word(image, row + 8)?,
            handler,
        });
        row += 16;
    }
    Ok(regions)
}

/// The bytes `region` places at its execution address.
pub fn contents(image: &[u8], region: &Region) -> Result<Vec<u8>, String> {
    let start = region
        .load
        .checked_sub(IMAGE_BASE)
        .map(|start| start as usize)
        .filter(|&start| start <= image.len())
        .ok_or(format!(
            "row source {:#010x} is outside the image",
            region.load
        ))?;
    let len = region.len as usize;
    match region.handler {
        Handler::Copy => image
            .get(start..start + len)
            .map(<[u8]>::to_vec)
            .ok_or(format!(
                "row source {:#010x} is outside the image",
                region.load
            )),
        Handler::Zero => Ok(vec![0; len]),
        Handler::Decompress => decompress(&image[start..], len),
    }
}

/// The image and its startup regions, read by guest address.
pub struct Initialized {
    image: Vec<u8>,
    regions: Vec<(u32, Vec<u8>)>,
}

impl Initialized {
    pub fn l6max(image: &[u8]) -> Result<Self, String> {
        let regions = l6max_regions(image)?
            .iter()
            .map(|region| Ok((region.exec, contents(image, region)?)))
            .collect::<Result<_, String>>()?;
        Ok(Self {
            image: image.to_vec(),
            regions,
        })
    }

    /// `len` bytes at `address`, from a startup region or else the image.
    pub fn bytes(&self, address: u32, len: usize) -> Result<&[u8], String> {
        fn within(address: u32, len: usize, base: u32, bytes: &[u8]) -> Option<&[u8]> {
            let start = address.checked_sub(base)? as usize;
            bytes.get(start..start.checked_add(len)?)
        }
        self.regions
            .iter()
            .rev()
            .find_map(|(base, bytes)| within(address, len, *base, bytes))
            .or_else(|| within(address, len, IMAGE_BASE, &self.image))
            .ok_or(format!("{address:#010x}+{len} is not initialized memory"))
    }

    pub fn u16(&self, address: u32) -> Result<u16, String> {
        Ok(u16::from_le_bytes(
            self.bytes(address, 2)?.try_into().unwrap(),
        ))
    }

    pub fn u32(&self, address: u32) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.bytes(address, 4)?.try_into().unwrap(),
        ))
    }
}

/// The ARM compiler's RW decompressor, as the L6max `startup_region_decompress`
/// routine runs it. Each token byte holds a literal count in bits 0 to 2 and a
/// run length in bits 4 to 7, either read from the next byte when zero. After
/// `literals - 1` literal bytes, bit 3 selects a back-reference of
/// `run + 2` bytes at the distance in the next byte, or else `run` zero bytes.
pub fn decompress(source: &[u8], len: usize) -> Result<Vec<u8>, String> {
    let truncated = || "compressed region ends early".to_owned();
    let mut out = Vec::with_capacity(len);
    let mut input = source.iter().copied();
    while out.len() < len {
        let token = input.next().ok_or_else(truncated)?;
        let mut literals = (token & 7) as usize;
        if literals == 0 {
            literals = input.next().ok_or_else(truncated)? as usize;
        }
        let mut run = (token >> 4) as usize;
        if run == 0 {
            run = input.next().ok_or_else(truncated)? as usize;
        }
        for _ in 1..literals {
            out.push(input.next().ok_or_else(truncated)?);
        }
        if token & 8 != 0 {
            let distance = input.next().ok_or_else(truncated)? as usize;
            let start = out
                .len()
                .checked_sub(distance)
                .ok_or_else(|| "back-reference before the region".to_owned())?;
            for index in 0..run + 2 {
                out.push(out[start + index]);
            }
        } else {
            out.resize(out.len() + run, 0);
        }
    }
    out.truncate(len);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_zero_runs_and_back_references_expand_like_the_firmware() {
        // Token 0x23: 3 literal slots (2 bytes) then a run of 2 zeros.
        // Token 0x1a: 2 literal slots (1 byte) then a back-reference of 1 + 2
        // bytes at distance 3.
        let source = [0x23, b'a', b'b', 0x1a, b'c', 3];
        assert_eq!(decompress(&source, 8).unwrap(), b"ab\0\0c\0\0c");
    }
}
