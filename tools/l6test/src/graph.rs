//! The fixture graph `plan` writes: `graph.json`, and two Mermaid diagrams
//! of it. `graph.mmd` counts nodes and rows by kind; `graph-detail.mmd`
//! draws each node, with the rows that boot the same firmware drawn as one
//! group.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

/// What a node kind is called in the diagrams.
fn kind_name(kind: &str) -> &str {
    match kind {
        "source" => "source file",
        "unpacked" => "firmware a guest boots",
        "wasm-patch" => "patched package (browser patcher)",
        "l6patch-firmware" => "patched package (l6patch)",
        "l6patch-loader" => "SD Patch loader package",
        "l6patch-modules" => "SD modules (l6patch)",
        "hosted" => "hosted SD modules",
        "update" => "staged update",
        "state" => "NOR state",
        "reseeded" => "reseeded state",
        "card" => "card image",
        other => other,
    }
}

/// How a row uses a node of `kind`, on the arrow between them.
fn role(kind: &str) -> &'static str {
    match kind {
        "unpacked" => "boots",
        "l6patch-modules" | "hosted" => "on the card",
        _ => "updates to",
    }
}

/// The Mermaid arrow for a row's use of a node of `kind`: thick for the
/// firmware it boots, dotted for what is on its card, plain otherwise.
fn role_arrow(kind: &str) -> &'static str {
    match kind {
        "unpacked" => "==>",
        "l6patch-modules" | "hosted" => "-.->",
        _ => "-->",
    }
}

const LEGEND: &str = concat!(
    "    subgraph legend [Legend]\n",
    "        direction LR\n",
    "        l_fw[\"firmware\"]:::firmware ==>|boots| l_row([\"rows\"]):::reuse\n",
    "        l_card[\"SD modules\"]:::built -.->|on the card| l_row\n",
    "        l_src[\"source\"]:::source -->|built from| l_card\n",
    "        l_boot([\"rows to boot\"]):::boot\n",
    "        l_mixed([\"some reused\"]):::mixed\n",
    "    end\n",
);

/// What the rows of an action do, in the diagrams.
fn action_name(action: &str) -> &str {
    match action {
        "reuse" => "reused",
        "boot" => "boot",
        "gui" => "boot in the GUI",
        "host" => "run on the host",
        "blocked" => "blocked",
        _ => "failed",
    }
}

const STYLES: &str = concat!(
    "    classDef source fill:#eeeeee,stroke:#888888,color:#222222\n",
    "    classDef built fill:#dbe9f7,stroke:#3d6fa8,color:#10243d\n",
    "    classDef firmware fill:#fbe7c6,stroke:#b07415,color:#3d2600\n",
    "    classDef reuse fill:#d4f0d4,stroke:#2f8a2f,color:#0d300d\n",
    "    classDef boot fill:#f9d4d4,stroke:#b03a3a,color:#3d0d0d\n",
    "    classDef mixed fill:#fff3b0,stroke:#9a7d00,color:#3d3000\n",
);

fn class(kind: &str) -> &'static str {
    match kind {
        "source" => "source",
        "unpacked" => "firmware",
        _ => "built",
    }
}

fn escape(text: &str) -> String {
    text.replace('"', "#quot;")
}

/// Write `graph.json`, `graph.mmd` and `graph-detail.mmd` under `output`.
/// `actions` is each row's action, by the row names [`crate::nodes::Nodes`]
/// records.
pub(crate) fn write(
    output: &Path,
    graph: &Value,
    actions: &BTreeMap<String, &str>,
) -> Result<(), String> {
    let write = |name: &str, text: String| {
        fs::write(output.join(name), text).map_err(|e| format!("write {name}: {e}"))
    };
    write(
        "graph.json",
        serde_json::to_string_pretty(graph).map_err(|e| e.to_string())?,
    )?;
    let empty = serde_json::Map::new();
    let graph = Graph {
        nodes: graph["nodes"].as_object().unwrap_or(&empty),
        rows: graph["rows"].as_object().unwrap_or(&empty),
        actions,
    };
    write("graph.mmd", graph.summary())?;
    write("graph-detail.mmd", graph.detail())
}

struct Graph<'a> {
    nodes: &'a serde_json::Map<String, Value>,
    rows: &'a serde_json::Map<String, Value>,
    actions: &'a BTreeMap<String, &'a str>,
}

impl<'a> Graph<'a> {
    fn kind(&self, id: &str) -> &'a str {
        self.nodes
            .get(id)
            .and_then(|node| node["kind"].as_str())
            .unwrap_or("source")
    }

    fn label(&self, id: &str) -> &'a str {
        self.nodes
            .get(id)
            .and_then(|node| node["label"].as_str())
            .unwrap_or_default()
    }

    fn action(&self, row: &str) -> &'a str {
        self.actions.get(row).copied().unwrap_or("boot")
    }

    fn inputs(&self, id: &str) -> impl Iterator<Item = &'a str> {
        self.nodes[id]["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    }

    fn used(&self, row: &'a Value) -> impl Iterator<Item = &'a str> + use<'a> {
        row.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
    }

    /// Nodes and rows counted by kind and action, with arrows between kinds.
    fn summary(&self) -> String {
        let mut counts: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut edges: BTreeMap<(&str, String), usize> = BTreeMap::new();
        for id in self.nodes.keys() {
            counts
                .entry(self.kind(id))
                .or_default()
                .push(self.label(id));
            for input in self.inputs(id) {
                *edges
                    .entry((self.kind(input), self.kind(id).to_owned()))
                    .or_default() += 1;
            }
        }
        // Per action: its rows, and the distinct nodes of each kind they use.
        let mut actions: BTreeMap<&str, (usize, BTreeMap<&str, BTreeSet<&str>>)> = BTreeMap::new();
        for (row, used) in self.rows {
            let (count, kinds) = actions.entry(self.action(row)).or_default();
            *count += 1;
            for id in self.used(used) {
                kinds.entry(self.kind(id)).or_default().insert(id);
            }
        }
        let id = |name: &str| name.replace([':', '-', ' '], "_");
        let mut text = String::from("flowchart LR\n");
        for (kind, labels) in &counts {
            // A few source files read better by name than by count.
            let label = if *kind == "source" && labels.len() <= 4 {
                labels.join("<br/>")
            } else {
                format!("{} × {}", labels.len(), kind_name(kind))
            };
            let _ = writeln!(
                text,
                "    {}[\"{}\"]:::{}",
                id(kind),
                escape(&label),
                class(kind)
            );
        }
        for ((from, to), count) in &edges {
            let _ = writeln!(text, "    {} -- \"{count}\" --> {}", id(from), id(to));
        }
        for (action, (count, kinds)) in &actions {
            let mut uses = kinds
                .iter()
                .map(|(kind, nodes)| {
                    let count = plural(nodes.len(), kind);
                    match role(kind) {
                        "boots" => (0, format!("boot {count}")),
                        "on the card" => (1, format!("with {count} on the card")),
                        _ => (2, format!("update to {count}")),
                    }
                })
                .collect::<Vec<_>>();
            uses.sort();
            let uses = uses
                .into_iter()
                .map(|(_, text)| text)
                .collect::<Vec<_>>()
                .join("<br/>");
            let _ = writeln!(
                text,
                "    rows_{action}([\"<b>{count} rows {}</b><br/>{uses}\"]):::{}",
                action_name(action),
                if *action == "reuse" { "reuse" } else { "boot" }
            );
            for kind in kinds.keys() {
                let _ = writeln!(text, "    {} {} rows_{action}", id(kind), role_arrow(kind));
            }
        }
        text.push_str(STYLES);
        text
    }

    /// Every node, and the rows that boot the same firmware as one group.
    /// Packages appear in the firmware they unpack to, and only the largest
    /// [`MAX_GROUPS`] groups are drawn.
    fn detail(&self) -> String {
        // Group by booted firmware; the group's other nodes are its cards
        // and updates.
        #[derive(Default)]
        struct Group<'a> {
            rows: Vec<&'a str>,
            actions: BTreeMap<&'a str, usize>,
            others: BTreeSet<&'a str>,
        }
        let mut by_firmware: BTreeMap<Option<&str>, Group> = BTreeMap::new();
        for (row, used) in self.rows {
            let used = self.used(used).collect::<Vec<_>>();
            let firmware = used.iter().copied().find(|id| self.kind(id) == "unpacked");
            let group = by_firmware.entry(firmware).or_default();
            group.rows.push(row);
            *group.actions.entry(self.action(row)).or_default() += 1;
            group
                .others
                .extend(used.into_iter().filter(|id| Some(*id) != firmware));
        }
        let mut groups = by_firmware.into_iter().collect::<Vec<_>>();
        groups.sort_by_key(|(_, group)| std::cmp::Reverse(group.rows.len()));
        let hidden = groups.split_off(groups.len().min(MAX_GROUPS));

        // Row names without what every row shares.
        let names = self.rows.keys().map(String::as_str).collect::<Vec<_>>();
        let (prefix, suffix) = common_ends(&names);
        let short = |row: &str| row[prefix.len()..row.len() - suffix.len()].to_owned();

        // The nodes the drawn groups depend on.
        let mut needed = BTreeSet::new();
        let mut pending = groups
            .iter()
            .flat_map(|(firmware, group)| firmware.iter().chain(&group.others).copied())
            .collect::<Vec<_>>();
        while let Some(id) = pending.pop() {
            if self.nodes.contains_key(id) && needed.insert(id) {
                pending.extend(self.inputs(id));
            }
        }
        // A package whose only consumers are firmware is drawn inside it.
        let mut consumers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for id in &needed {
            for input in self.inputs(id) {
                consumers.entry(input).or_default().push(id);
            }
        }
        let folded = |id: &str| {
            matches!(
                self.kind(id),
                "wasm-patch" | "l6patch-firmware" | "l6patch-loader"
            ) && consumers
                .get(id)
                .is_some_and(|users| users.iter().all(|user| self.kind(user) == "unpacked"))
        };

        let ids: BTreeMap<&str, String> = needed
            .iter()
            .enumerate()
            .map(|(n, id)| (*id, format!("n{n}")))
            .collect();
        let mut text = String::new();
        if !prefix.is_empty() || !suffix.is_empty() {
            let _ = writeln!(text, "---\ntitle: \"rows: {prefix}…{suffix}\"\n---");
        }
        text.push_str("flowchart LR\n");
        text.push_str(LEGEND);
        for id in needed.iter().copied().filter(|id| !folded(id)) {
            let (kind, label) = (self.kind(id), self.label(id));
            let (label, inputs) = if kind == "unpacked" {
                // What the firmware was built as, by each tool that built it.
                let packages = self
                    .inputs(id)
                    .filter(|input| folded(input))
                    .collect::<Vec<_>>();
                let mut selections = packages
                    .iter()
                    .map(|package| package_selection(self.kind(package), self.label(package)))
                    .collect::<Vec<_>>();
                selections.dedup();
                let tools = packages
                    .iter()
                    .map(|package| tool(self.kind(package)))
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect::<Vec<_>>()
                    .join(" and ");
                let label = match selections.as_slice() {
                    [] => format!("stock firmware<br/>{label}"),
                    _ => format!("firmware: {}<br/>built by {tools}", selections.join(" / ")),
                };
                // Draw the folded packages' inputs as the firmware's.
                let inputs = self
                    .inputs(id)
                    .flat_map(|input| {
                        if folded(input) {
                            self.inputs(input).collect::<Vec<_>>()
                        } else {
                            vec![input]
                        }
                    })
                    .collect::<BTreeSet<_>>();
                (label, inputs)
            } else {
                let label = match (kind, label) {
                    ("source", label) => label.to_owned(),
                    (kind, "") => kind_name(kind).to_owned(),
                    (kind, label) => format!("{}<br/>{label}", kind_name(kind)),
                };
                (label, self.inputs(id).collect())
            };
            let _ = writeln!(
                text,
                "    {}[\"{}\"]:::{}",
                ids[id],
                escape(&label),
                class(kind)
            );
            for input in inputs {
                if let Some(from) = ids.get(input) {
                    let _ = writeln!(text, "    {from} --> {}", ids[id]);
                }
            }
        }
        for (n, (firmware, group)) in groups.iter().enumerate() {
            let tally = group
                .actions
                .iter()
                .map(|(action, count)| format!("{count} {}", action_name(action)))
                .collect::<Vec<_>>()
                .join(", ");
            let label = match group.rows.as_slice() {
                [one] => format!("{}<br/>{tally}", short(one)),
                [first, ..] => format!(
                    "<b>{} rows: {tally}</b><br/>e.g. {}",
                    group.rows.len(),
                    short(first)
                ),
                [] => continue,
            };
            let class = match (group.actions.len(), group.actions.contains_key("reuse")) {
                (1, true) => "reuse",
                (1, false) => "boot",
                _ => "mixed",
            };
            let _ = writeln!(text, "    r{n}([\"{}\"]):::{class}", escape(&label));
            for node in firmware.iter().chain(&group.others) {
                if let Some(from) = ids.get(node) {
                    let _ = writeln!(text, "    {from} {} r{n}", role_arrow(self.kind(node)));
                }
            }
        }
        if !hidden.is_empty() {
            let rows: usize = hidden.iter().map(|(_, group)| group.rows.len()).sum();
            let _ = writeln!(
                text,
                "    more[\"{} smaller groups ({rows} rows) not drawn; see graph.json\"]:::source",
                hidden.len()
            );
        }
        text.push_str(STYLES);
        text
    }
}

/// The most row groups `graph-detail.mmd` draws.
const MAX_GROUPS: usize = 40;

/// `count` nodes of `kind`, for the summary's row boxes.
fn plural(count: usize, kind: &str) -> String {
    let (one, many) = match kind {
        "unpacked" => ("firmware", "firmware"),
        "l6patch-modules" | "hosted" => ("SD module set", "SD module sets"),
        _ => ("update package", "update packages"),
    };
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The tool that built a package of `kind`.
fn tool(kind: &str) -> &'static str {
    if kind == "wasm-patch" {
        "the browser patcher"
    } else {
        "l6patch"
    }
}

/// A package's selection, the same however it was built: the browser
/// patcher names the SD Patch loader among the patches; l6patch builds it
/// as a mode.
fn package_selection(kind: &str, label: &str) -> String {
    let names = label
        .split(", ")
        .filter(|name| *name != "SD Patch loader" && *name != "nothing")
        .collect::<Vec<_>>()
        .join(", ");
    let loader = kind == "l6patch-loader" || label.contains("SD Patch loader");
    match (names.is_empty(), loader) {
        (true, true) => "SD Patch loader".into(),
        (false, true) => format!("{names} + SD Patch loader"),
        (_, false) => names,
    }
}

/// The longest prefix ending in `_` and suffix starting with ` (` that every
/// name shares.
fn common_ends<'a>(names: &[&'a str]) -> (&'a str, &'a str) {
    let Some(first) = names.first() else {
        return ("", "");
    };
    let mut prefix = first.len();
    let mut suffix = first.len();
    for name in &names[1..] {
        prefix = first
            .bytes()
            .zip(name.bytes())
            .take(prefix)
            .take_while(|(a, b)| a == b)
            .count();
        suffix = first
            .bytes()
            .rev()
            .zip(name.bytes().rev())
            .take(suffix)
            .take_while(|(a, b)| a == b)
            .count();
    }
    let prefix = first[..prefix].rfind('_').map_or(0, |end| end + 1);
    let tail = &first[first.len() - suffix..];
    let suffix = tail.find(" (").map_or(0, |start| tail.len() - start);
    // A lone row keeps its whole name.
    if names.len() == 1 || prefix + suffix >= first.len() {
        return ("", "");
    }
    (&first[..prefix], &first[first.len() - suffix..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_ends_stop_at_name_boundaries() {
        let names = [
            "patches-l6max_knob-dialog.sd_midi-sync.fw (l6max, headless)",
            "patches-l6max_knob-dialog.sd_looper.fw (l6max, headless)",
        ];
        assert_eq!(
            common_ends(&names),
            ("patches-l6max_knob-dialog.sd_", " (l6max, headless)")
        );
        assert_eq!(common_ends(&names[..1]), ("", ""));
        assert_eq!(
            common_ends(&["panel (l6, headless)", "panel (l6max, headless)"]),
            ("", "")
        );
    }

    #[test]
    fn package_selections_name_the_loader_the_same_way() {
        assert_eq!(
            package_selection("wasm-patch", "midi-sync, SD Patch loader"),
            package_selection("l6patch-loader", "midi-sync")
        );
        assert_eq!(
            package_selection("l6patch-loader", "nothing"),
            "SD Patch loader"
        );
        assert_eq!(package_selection("wasm-patch", "midi-sync"), "midi-sync");
    }
}
