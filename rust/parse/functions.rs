use super::*;

fn field<'a>(n: Node, key: &str, s: &'a str) -> Option<&'a str> {
    n.child_by_field_name(key).map(|v| text(v, s))
}
fn binding<'a>(mut n: Node<'a>, s: &str) -> Option<(String, Node<'a>)> {
    while let Some(p) = n
        .parent()
        .filter(|p| p.kind() == "parenthesized_expression")
    {
        n = p
    }
    let mut p = n.parent()?;
    let (k, v) = match p.kind() {
        "variable_declarator" | "public_field_definition" => ("name", "value"),
        "assignment_expression" => ("left", "right"),
        "pair" => ("key", "value"),
        "field_definition" => ("property", "value"),
        _ => return None,
    };
    if p.child_by_field_name(v)? != n {
        return None;
    }
    let name = p.child_by_field_name(k)?;
    if p.kind() == "variable_declarator" {
        if name.kind() != "identifier" {
            return None;
        }
        if let Some(d) = p.parent().filter(|d| {
            matches!(d.kind(), "lexical_declaration" | "variable_declaration")
                && children(*d)
                    .iter()
                    .filter(|x| x.kind() == "variable_declarator")
                    .count()
                    == 1
        }) {
            p = d
                .parent()
                .filter(|x| x.kind() == "export_statement")
                .unwrap_or(d)
        }
    }
    Some((text(name, s).into(), p))
}
fn cpp_name(mut n: Node, s: &str) -> Option<String> {
    let mut function = false;
    let mut prefix = String::new();
    loop {
        match n.kind() {
            "qualified_identifier" => {
                if let Some(scope) = field(n, "scope", s) {
                    prefix += scope;
                }
                prefix += "::";
                n = n.child_by_field_name("name")?;
                continue;
            }
            "operator_cast" => {
                let start = n.start_byte();
                loop {
                    if let Some(params) = n.child_by_field_name("parameters") {
                        return Some(prefix + s[start..params.start_byte()].trim_end());
                    }
                    n = n.child_by_field_name("declarator")?
                }
            }
            _ => {}
        }
        let wrap = matches!(
            n.kind(),
            "parenthesized_declarator"
                | "reference_declarator"
                | "abstract_parenthesized_declarator"
        );
        let Some(inner) = n.child_by_field_name("declarator").or_else(|| {
            if wrap || n.kind() == "attributed_declarator" {
                n.named_child(0)
            } else {
                None
            }
        }) else {
            return function.then(|| prefix + text(n, s));
        };
        if n.kind() != "parenthesized_declarator" && n.kind() != "attributed_declarator" {
            function = n.kind() == "function_declarator";
        }
        n = inner;
    }
}
struct Definition<'a> {
    name: String,
    node: Node<'a>,
    start: usize,
    prefix: String,
}
fn definition<'a>(n: Node<'a>, s: &str, g: &str) -> Option<Definition<'a>> {
    let mut node = n;
    let name = match g {
        "cpp" => {
            let body = n.kind() == "function_definition";
            let d = if body {
                n
            } else {
                n.parent()
                    .filter(|p| matches!(p.kind(), "declaration" | "field_declaration"))?
            };
            let decl = if body {
                n.child_by_field_name("declarator")?
            } else {
                n
            };
            let name = cpp_name(decl, s)?;
            if !body {
                let parts = d
                    .children_by_field_name("declarator", &mut d.walk())
                    .collect::<Vec<_>>();
                if !parts.contains(&n) {
                    return None;
                }
                if parts.len() > 1 {
                    return Some(Definition {
                        name,
                        node: n,
                        start: n.start_byte(),
                        prefix: s[d.start_byte()..parts[0].start_byte()].into(),
                    });
                }
            }
            node = d
                .parent()
                .filter(|p| p.kind() == "template_declaration")
                .unwrap_or(d);
            name
        }
        "rust" => {
            if !matches!(n.kind(), "function_item" | "function_signature_item") {
                return None;
            }
            let mut first = n;
            while let Some(prev) = first
                .prev_named_sibling()
                .filter(|x| x.kind() == "attribute_item")
            {
                first = prev
            }
            return Some(Definition {
                name: field(n, "name", s)?.into(),
                node: n,
                start: first.start_byte(),
                prefix: String::new(),
            });
        }
        _ => match n.kind() {
            "arrow_function" | "function_expression" | "generator_function" => {
                if let Some((name, b)) = binding(n, s) {
                    node = b;
                    name
                } else {
                    field(n, "name", s)?.into()
                }
            }
            "function_definition"
            | "function_declaration"
            | "generator_function_declaration"
            | "method_definition"
            | "function_signature"
            | "method_signature"
            | "abstract_method_signature" => {
                node = n
                    .parent()
                    .filter(|p| matches!(p.kind(), "decorated_definition" | "export_statement"))
                    .unwrap_or(n);
                field(n, "name", s)?.into()
            }
            _ => return None,
        },
    };
    Some(Definition {
        name,
        node,
        start: node.start_byte(),
        prefix: String::new(),
    })
}
fn scope(n: Node, s: &str, g: &str) -> Option<String> {
    match (g, n.kind()) {
        ("rust", "impl_item") => {
            let t = field(n, "type", s)?;
            Some(field(n, "trait", s).map_or_else(|| t.into(), |tr| format!("<{t} as {tr}>")))
        }
        ("rust", "mod_item" | "trait_item")
        | ("cpp", "class_specifier" | "struct_specifier" | "union_specifier") => {
            Some(field(n, "name", s)?.into())
        }
        ("cpp", "namespace_definition") => Some(
            field(n, "name", s)
                .unwrap_or("(anonymous namespace)")
                .split("::")
                .map(str::trim)
                .collect::<Vec<_>>()
                .join("::"),
        ),
        ("cpp" | "rust", _) => None,
        (_, "object") => binding(n, s).map(|b| b.0),
        (
            _,
            "class_definition"
            | "class"
            | "class_declaration"
            | "abstract_class_declaration"
            | "interface_declaration"
            | "internal_module"
            | "module",
        ) => field(n, "name", s)
            .map(String::from)
            .or_else(|| binding(n, s).map(|b| b.0)),
        _ => None,
    }
}
fn receiver<'a>(n: Node, s: &'a str) -> Option<&'a str> {
    let mut t = n
        .child_by_field_name("receiver")?
        .named_child(0)?
        .child_by_field_name("type")?;
    if t.kind() == "pointer_type" {
        t = t.named_child(0)?
    }
    if t.kind() == "generic_type" {
        t = t.child_by_field_name("type")?
    }
    Some(text(t, s))
}
pub(super) fn collect(root: Node, s: &str, g: &str, q: Option<&Query>) -> Entries {
    let mut tags = HashMap::new();
    if let Some(query) = q {
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, root, s.as_bytes());
        while let Some(m) = matches.next() {
            let captures = m.captures();
            let kind = |i: u32| query.capture_names()[i as usize];
            let Some(id) = captures.iter().find(|c| kind(c.index) == "name") else {
                continue;
            };
            for c in captures {
                let is_fn = match kind(c.index) {
                    "definition.function" | "definition.method" => true,
                    "definition.class"
                    | "definition.module"
                    | "definition.namespace"
                    | "definition.interface"
                    | "definition.trait"
                    | "definition.struct"
                    | "definition.enum" => false,
                    _ => continue,
                };
                let mut name = text(id.node, s).to_owned();
                if g == "go"
                    && is_fn
                    && let Some(r) = receiver(c.node, s)
                {
                    name = format!("{r}.{name}")
                }
                tags.insert(c.node.id(), (name, is_fn));
                break;
            }
        }
    }
    let sep = if matches!(g, "cpp" | "rust") {
        "::"
    } else {
        "."
    };
    let mut pending = vec![(root, String::new(), None::<usize>)];
    let mut defs: Vec<(Record, usize, usize)> = vec![];
    while let Some((n, mut path, mut owner)) = pending.pop() {
        let (def, label) = if q.is_some() {
            match tags.get(&n.id()) {
                Some((name, true)) => (
                    Some(Definition {
                        name: name.clone(),
                        node: n,
                        start: n.start_byte(),
                        prefix: String::new(),
                    }),
                    None,
                ),
                Some((name, false)) => (None, Some(name.clone())),
                None => (None, None),
            }
        } else {
            (definition(n, s, g), scope(n, s, g))
        };
        if let Some(name) = def.as_ref().map(|d| &d.name).or(label.as_ref()) {
            if path.is_empty()
                || g == "cpp" && (name.starts_with("::") || name.starts_with(&format!("{path}::")))
            {
                path = name.trim_start_matches("::").into()
            } else {
                path.push_str(sep);
                path += name;
            }
        }
        if let Some(d) = def {
            let end = d.node.end_byte();
            // Compare the parent without nested functions, but keep the original full preview.
            if let Some(i) = owner {
                let (parent, start, stop) = &mut defs[i];
                if *start <= d.start && end <= *stop {
                    parent.text.push_str(&s[*start..d.start]);
                    *start = end;
                }
            }
            let first = if d.start == d.node.start_byte() {
                d.node.start_position().row + 1 - d.prefix.bytes().filter(|&b| b == b'\n').count()
            } else {
                s[..d.start].bytes().filter(|&b| b == b'\n').count() + 1
            };
            owner = Some(defs.len());
            defs.push((
                Record {
                    name: path.clone(),
                    first,
                    last: last(d.node),
                    text: d.prefix.clone(),
                    full: Some(d.prefix + &s[d.start..end]),
                },
                d.start,
                end,
            ));
        }
        pending.extend(
            children(n)
                .into_iter()
                .rev()
                .map(|c| (c, path.clone(), owner)),
        );
    }
    let mut out = Entries::new();
    for (mut r, start, end) in defs {
        r.text.push_str(&s[start..end]);
        out.entry(r.name.clone()).or_default().push(r);
    }
    out
}
