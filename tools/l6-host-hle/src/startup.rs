//! The stock startup copy into guest memory, from `l6fw`'s reading of the
//! MAIN image's scatter-load table.

use crate::Error;
use crate::memory::Guest;
pub use l6fw::startup::IMAGE_BASE;

/// Map `image` and run its startup copy, as the device stands when `main`
/// begins.
pub fn load_l6max(image: &[u8], guest: &mut Guest) -> Result<(), Error> {
    guest.write(IMAGE_BASE, image)?;
    for region in l6fw::startup::l6max_regions(image).map_err(Error::Image)? {
        let bytes = l6fw::startup::contents(image, &region).map_err(Error::Image)?;
        guest.write(region.exec, &bytes)?;
    }
    Ok(())
}
