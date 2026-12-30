//! A compiled unit's part of an image's layout (`patch_core::layout`): the
//! stock functions it hooks, its hooks and where its continuation stubs
//! start, at offsets from its base.

use patch_compile::{FunctionHookSiteMetadata, HookRegistration, symbol};
use patch_core::layout::{HookKind, Site, UnitContinuation, UnitHook, UnitLayout};

/// The layout of a unit compiled at `base`. `dispatched` notes the sites the
/// Patch loader dispatches, which it hooks without registering a handler.
pub(crate) fn unit_layout(
    sites: &[FunctionHookSiteMetadata],
    registrations: &[HookRegistration],
    symbols: &str,
    base: u32,
    dispatched: bool,
) -> Result<UnitLayout, Box<dyn std::error::Error>> {
    let offset = |address: u32| -> Result<u32, Box<dyn std::error::Error>> {
        Ok((address & !1)
            .checked_sub(base)
            .ok_or("layout symbol precedes its unit")?)
    };
    let mut layout = UnitLayout::default();
    let hooked = |site: &FunctionHookSiteMetadata| {
        (dispatched && site.dynamic_dispatch)
            || registrations
                .iter()
                .any(|registration| registered_site(registration) == site.name)
    };
    for site in sites.iter().filter(|site| hooked(site)) {
        let name = &site.name;
        layout.sites.push(Site {
            name: name.clone(),
            address: site.address,
            runtime_address: site.runtime_address,
            displaced_len: site.displaced_len,
        });
        // A patch's stub sits behind its continuation slot; the Patch
        // loader's, for the sites it dispatches, is the stub itself.
        let stub = symbol(symbols, &format!("static_stock_{name}"))
            .ok()
            .or_else(|| {
                let slotted = [
                    patch_compile::continuation_slot_symbol(name, None),
                    format!("dynamic_next_{name}_slot"),
                ];
                slotted
                    .iter()
                    .all(|slot| symbol(symbols, slot).is_err())
                    .then(|| symbol(symbols, &format!("original_{name}")).ok())
                    .flatten()
            });
        if let Some(address) = stub {
            layout.continuations.push(UnitContinuation {
                site: name.clone(),
                offset: offset(address)?,
            });
        }
    }
    for registration in registrations {
        let (kind, handler) = match registration {
            HookRegistration::Entry { handler, .. } => (HookKind::Entry, handler),
            HookRegistration::Offset {
                offset,
                registers,
                handler,
                ..
            } => (
                HookKind::Offset {
                    offset: *offset,
                    registers: *registers,
                },
                handler,
            ),
            HookRegistration::CallPre {
                address, handler, ..
            } => (
                HookKind::Call {
                    address: *address,
                    post: false,
                },
                handler,
            ),
            HookRegistration::CallPost {
                address, handler, ..
            } => (
                HookKind::Call {
                    address: *address,
                    post: true,
                },
                handler,
            ),
        };
        layout.hooks.push(UnitHook {
            site: registered_site(registration).to_owned(),
            kind,
            handler: handler.clone(),
            offset: offset(symbol(symbols, handler)?)?,
        });
    }
    Ok(layout)
}

fn registered_site(registration: &HookRegistration) -> &str {
    match registration {
        HookRegistration::Entry { site, .. } => site,
        HookRegistration::Offset { function, .. }
        | HookRegistration::CallPre { function, .. }
        | HookRegistration::CallPost { function, .. } => function,
    }
}
