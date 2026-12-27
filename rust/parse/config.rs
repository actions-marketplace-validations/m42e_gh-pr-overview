use super::*;
fn unwrap<'a>(mut n: Option<Node<'a>>, s: &str) -> (Option<Node<'a>>, Vec<String>) {
    let mut annotations = vec![];
    while let Some(node) =
        n.filter(|n| matches!(n.kind(), "block_node" | "flow_node" | "block_sequence_item"))
    {
        n = None;
        for c in children(node) {
            if matches!(c.kind(), "anchor" | "tag") {
                annotations.push(text(c, s).into())
            } else if n.is_none() {
                n = Some(c)
            }
        }
    }
    (n, annotations)
}
fn yaml_key(key: Option<Node>, s: &str) -> Option<String> {
    let (node, annotations) = unwrap(key, s);
    let n = node?;
    if !annotations.is_empty() {
        return None;
    }
    let v = text(n, s);
    match n.kind() {
        "plain_scalar" if n.named_child(0)?.kind() == "string_scalar" => Some(v.into()),
        "single_quote_scalar" if !v.contains(['\n', '\r']) => {
            Some(v[1..v.len() - 1].replace("''", "'"))
        }
        "double_quote_scalar" if !v.contains(['\n', '\r', '\\']) => Some(v[1..v.len() - 1].into()),
        _ => None,
    }
}
fn component(path: &str, key: &str) -> String {
    if key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        if path.is_empty() {
            key.into()
        } else {
            format!("{path}.{key}")
        }
    } else {
        format!("{path}[{}]", serde_json::json!(key))
    }
}
fn toml_keys(n: Node, s: &str) -> Option<Vec<String>> {
    let mut stack = vec![n];
    let mut keys = vec![];
    while let Some(k) = stack.pop() {
        if k.kind() == "dotted_key" {
            stack.extend(children(k).into_iter().rev());
            continue;
        }
        let raw = text(k, s);
        let key = if k.kind() == "bare_key" {
            raw.into()
        } else if raw.starts_with('\'') {
            raw[1..raw.len() - 1].into()
        } else {
            let mut value = String::new();
            let mut chars = raw[1..raw.len() - 1].chars();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    value.push(c);
                    continue;
                }
                let code = chars.next()?;
                value.push(match code {
                    'b' => '\x08',
                    't' => '\t',
                    'n' => '\n',
                    'f' => '\x0c',
                    'r' => '\r',
                    'u' | 'U' => {
                        let hex = chars
                            .by_ref()
                            .take(if code == 'u' { 4 } else { 8 })
                            .collect::<String>();
                        char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                    }
                    c => c,
                })
            }
            value
        };
        keys.push(key)
    }
    Some(keys)
}
fn step(n: Node, s: &str) -> Option<String> {
    let (node, _) = unwrap(Some(n), s);
    let node = node?;
    if !matches!(node.kind(), "block_mapping" | "flow_mapping") {
        return None;
    }
    let mut fields = children(node)
        .into_iter()
        .filter(|p| yaml_key(p.child_by_field_name("key"), s).as_deref() == Some("name"));
    let name = yaml_key(fields.next()?.child_by_field_name("value"), s)?;
    (fields.next().is_none() && !name.trim().is_empty()).then_some(name)
}
pub(super) fn collect(root: Node, s: &str, g: &str, workflow: bool) -> Option<Entries> {
    let docs = if g == "yaml" {
        children(root)
            .into_iter()
            .filter(|n| n.kind() == "document")
            .collect()
    } else {
        vec![root]
    };
    let mut entries = Entries::new();
    for (i, &doc) in docs.iter().enumerate() {
        let prefix = if docs.len() > 1 {
            format!("[doc {}]", i + 1)
        } else {
            String::new()
        };
        let mut stack = vec![];
        if g == "toml" {
            let mut positions = HashMap::<String, usize>::new();
            for site in children(doc) {
                let keys = toml_keys(site.named_child(0)?, s)?;
                let mut path = String::new();
                for (i, k) in keys.iter().enumerate() {
                    path = component(&path, k);
                    if i + 1 < keys.len() {
                        if let Some(index) = positions.get(&path) {
                            path += &format!("[{index}]")
                        }
                    } else if site.kind() == "table_array_element" {
                        let index = positions
                            .entry(path.clone())
                            .and_modify(|v| *v += 1)
                            .or_default();
                        path += &format!("[{index}]")
                    }
                }
                let value = if site.kind() == "pair" {
                    site.named_child(1)
                } else {
                    Some(site)
                };
                stack.push((Some(site), value, path))
            }
            stack.reverse();
        } else {
            stack.push((
                None,
                children(doc)
                    .into_iter()
                    .find(|c| g == "json" || matches!(c.kind(), "block_node" | "flow_node")),
                prefix,
            ));
        }
        while let Some((site, value, path)) = stack.pop() {
            let (node, annotations) = unwrap(value, s);
            let kind = node.map_or("", |n| n.kind());
            let mapping = matches!(
                kind,
                "object"
                    | "block_mapping"
                    | "flow_mapping"
                    | "flow_pair"
                    | "inline_table"
                    | "table"
                    | "table_array_element"
            );
            let seq = matches!(kind, "array" | "block_sequence" | "flow_sequence");
            // Collection entries compare their own shape. Child edits get separate rows.
            if let Some(site) = site {
                let value = if mapping {
                    "mapping".into()
                } else if seq {
                    "sequence".into()
                } else {
                    format!("scalar:{:?}", node.map(|n| text(n, s)))
                };
                entries.entry(path.clone()).or_default().push(Record {
                    name: path.clone(),
                    first: site.start_position().row + 1,
                    last: last(site),
                    text: format!("{annotations:?}{value}"),
                    full: None,
                });
            }
            let Some(n) = node else { continue };
            if mapping {
                let mut pairs = if kind == "flow_pair" {
                    vec![n]
                } else {
                    children(n)
                };
                if matches!(kind, "table" | "table_array_element") {
                    pairs.remove(0);
                }
                for p in pairs.into_iter().rev() {
                    if g == "toml" {
                        let parts = children(p);
                        let key = toml_keys(*parts.first()?, s)?
                            .iter()
                            .fold(path.clone(), |path, k| component(&path, k));
                        stack.push((Some(p), parts.get(1).copied(), key))
                    } else {
                        let k = p
                            .child_by_field_name("key")
                            .or_else(|| (p.kind() == "flow_node").then_some(p));
                        let key = if g == "json" {
                            component(&path, &serde_json::from_str::<String>(text(k?, s)).ok()?)
                        } else if let Some(key) = yaml_key(k, s) {
                            component(&path, &key)
                        } else {
                            format!("{path}[{}]", k.map_or("null", |k| text(k, s)))
                        };
                        stack.push((Some(p), p.child_by_field_name("value"), key))
                    }
                }
            } else if seq {
                let items = children(n);
                let named = workflow
                    && path.starts_with("jobs.")
                    && path.ends_with(".steps")
                    && path.matches('.').count() == 2;
                let mut counts = HashMap::new();
                let steps = items
                    .iter()
                    .map(|n| if named { step(*n, s) } else { None })
                    .collect::<Vec<_>>();
                for name in steps.iter().flatten() {
                    *counts.entry(name).or_insert(0) += 1;
                }
                for (i, &item) in items.iter().enumerate().rev() {
                    let pos = steps[i]
                        .as_ref()
                        .filter(|name| counts[name] == 1)
                        .map_or_else(|| i.to_string(), |name| serde_json::json!(name).to_string());
                    stack.push((Some(item), Some(item), format!("{path}[{pos}]")));
                }
            }
        }
    }
    Some(entries)
}
