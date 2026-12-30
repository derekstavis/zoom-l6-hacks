//! Where a patched image's payloads meet the stock firmware, for the
//! high-level emulator (`l6-host-hle`). The emulator runs the payloads and
//! serves the stock functions itself, so beyond the bytes a composer places
//! it must know which handler each hooked stock address branches to, which
//! handlers the stock functions call at an offset or around a call, and where
//! each payload continues a stock function past its hooks.
//!
//! A unit's [`UnitLayout`] is relative to its base, so one compile serves
//! every base: the templates carry it. A composer places units and reports
//! the image's [`Layout`] as `layout` in its report.

use serde::{Deserialize, Serialize};

/// The report key that holds a [`Layout`].
pub const REPORT_KEY: &str = "layout";

/// A patched image's layout, at absolute addresses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Payloads in placement order: the Patch loader first, if any.
    pub units: Vec<Unit>,
    /// The handler each hooked stock address branches to.
    pub heads: Vec<Head>,
    /// The stock functions payloads hook.
    pub sites: Vec<Site>,
    /// The hooks payloads declare.
    pub hooks: Vec<Hook>,
    /// Where payloads continue a stock function past its hooks.
    pub continuations: Vec<Continuation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub name: String,
    pub members: Vec<String>,
    pub base: u32,
    pub length: u32,
    /// Its identity record.
    pub identity: u32,
    /// The buffers the composer assigned it; startup clears them.
    pub workspaces: Vec<Workspace>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub address: u32,
    pub bytes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub site: String,
    pub address: u32,
    /// The handler, Thumb bit set.
    pub target: u32,
}

/// A hooked stock function, as the firmware API declares it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub name: String,
    pub address: u32,
    /// Where startup copies the function to run, or 0.
    pub runtime_address: u32,
    pub displaced_len: u16,
}

impl Site {
    /// Where a continuation resumes the stock function.
    pub fn resume(&self) -> u32 {
        let entry = if self.runtime_address == 0 {
            self.address
        } else {
            self.runtime_address
        };
        entry + u32::from(self.displaced_len)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hook {
    pub unit: String,
    pub site: String,
    pub kind: HookKind,
    pub handler: String,
    /// The handler's address, Thumb bit clear.
    pub address: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookKind {
    Entry,
    /// At `offset` into the function; `registers` passes the saved ones.
    Offset {
        offset: u32,
        registers: bool,
    },
    /// Around the call at stock `address`: before it, or with `post` after.
    Call {
        address: u32,
        post: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continuation {
    pub site: String,
    /// The stub's address, Thumb bit clear.
    pub address: u32,
}

/// One unit's part of a layout, at offsets from its base.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitLayout {
    pub sites: Vec<Site>,
    pub hooks: Vec<UnitHook>,
    pub continuations: Vec<UnitContinuation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitHook {
    pub site: String,
    pub kind: HookKind,
    pub handler: String,
    /// The handler's offset from the unit's base, Thumb bit clear.
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitContinuation {
    pub site: String,
    /// The stub's offset from the unit's base.
    pub offset: u32,
}

impl Unit {
    /// The Patch loader as the composer places it.
    pub fn loader(loader: &crate::compose::Loader) -> Self {
        Self {
            name: "patch-loader".to_owned(),
            members: vec!["patch-loader".to_owned()],
            base: loader.base,
            length: loader.payload.len() as u32,
            identity: loader.identity,
            workspaces: Vec::new(),
        }
    }

    /// A payload as the composer placed it.
    pub fn placed(
        name: &str,
        members: Vec<String>,
        placed: &crate::compose::Placed,
        identity: u32,
    ) -> Self {
        Self {
            name: name.to_owned(),
            members,
            base: placed.base,
            length: placed.payload_len as u32,
            identity,
            workspaces: placed
                .workspaces
                .iter()
                .map(|workspace| Workspace {
                    address: workspace.workspace_address,
                    bytes: workspace.workspace_bytes,
                })
                .collect(),
        }
    }
}

impl Layout {
    /// Add a placed unit and its part of the layout.
    pub fn add(&mut self, unit: Unit, part: &UnitLayout) {
        for site in &part.sites {
            if !self.sites.iter().any(|known| known.name == site.name) {
                self.sites.push(site.clone());
            }
        }
        self.hooks.extend(part.hooks.iter().map(|hook| Hook {
            unit: unit.name.clone(),
            site: hook.site.clone(),
            kind: hook.kind.clone(),
            handler: hook.handler.clone(),
            address: unit.base + hook.offset,
        }));
        self.continuations
            .extend(part.continuations.iter().map(|stub| Continuation {
                site: stub.site.clone(),
                address: unit.base + stub.offset,
            }));
        self.units.push(unit);
    }

    /// Set each hooked address's head, as the composer installs them: the
    /// first payload's hook on an address, which takes over the Patch
    /// loader's there. `loader` holds the loader's (address, handler) pairs
    /// and `units` the payloads' that continue a stock function, in
    /// placement order.
    pub fn set_heads(&mut self, loader: &[(u32, u32)], units: &[(u32, u32)]) {
        let mut heads = std::collections::BTreeMap::new();
        for &(address, target) in units.iter().chain(loader) {
            heads.entry(address).or_insert(target | 1);
        }
        self.heads = heads
            .into_iter()
            .map(|(address, target)| Head {
                site: self
                    .sites
                    .iter()
                    .find(|site| site.address == address)
                    .map(|site| site.name.clone())
                    .unwrap_or_default(),
                address,
                target,
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_placed_at_their_base_and_payloads_take_over_the_loader() {
        let site = Site {
            name: "midi_in".into(),
            address: 0x8003_f7c8,
            runtime_address: 0,
            displaced_len: 4,
        };
        let part = UnitLayout {
            sites: vec![site.clone()],
            hooks: vec![UnitHook {
                site: "midi_in".into(),
                kind: HookKind::Entry,
                handler: "midi_in_hook".into(),
                offset: 0x16c,
            }],
            continuations: vec![UnitContinuation {
                site: "midi_in".into(),
                offset: 0x18,
            }],
        };
        let mut layout = Layout::default();
        for base in [0x8010_8000, 0x8010_9000] {
            layout.add(
                Unit {
                    name: format!("unit-{base:x}"),
                    members: vec![],
                    base,
                    length: 0x2b4,
                    identity: base + 0x29c,
                    workspaces: vec![],
                },
                &part,
            );
        }
        assert_eq!(layout.sites, vec![site]);
        assert_eq!(layout.hooks[1].address, 0x8010_916c);
        assert_eq!(layout.continuations[0].address, 0x8010_8018);
        layout.set_heads(
            &[(0x8003_f7c8, 0x8020_0001), (0x8000_1000, 0x8020_0101)],
            &[(0x8003_f7c8, 0x8010_816c), (0x8003_f7c8, 0x8010_916c)],
        );
        let heads: Vec<_> = layout
            .heads
            .iter()
            .map(|head| (head.address, head.target))
            .collect();
        assert_eq!(
            heads,
            [(0x8000_1000, 0x8020_0101), (0x8003_f7c8, 0x8010_816d)]
        );
        assert_eq!(layout.heads[1].site, "midi_in");
    }
}
