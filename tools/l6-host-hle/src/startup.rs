//! The stock startup copy into guest memory, from `l6fw`'s reading of the
//! MAIN image's scatter-load table.

use crate::Error;
use crate::memory::Guest;

/// Map `model`'s `image` and run its startup copy, as the device stands when
/// `main` begins.
pub fn load(model: l6fw::Model, image: &[u8], guest: &mut Guest) -> Result<(), Error> {
    guest.write(model.main_base(), image)?;
    for region in l6fw::startup::regions(model, image).map_err(Error::Image)? {
        let bytes = l6fw::startup::contents(model, image, &region).map_err(Error::Image)?;
        guest.write(region.exec, &bytes)?;
    }
    Ok(())
}
