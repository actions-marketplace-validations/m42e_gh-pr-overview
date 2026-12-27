use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use indexmap::IndexMap;
use std::{collections::HashMap, io::Read, sync::LazyLock};
use tree_sitter::{Node, Parser, Query, QueryCursor, StreamingIterator, WasmStore, wasmtime};

mod config;
mod functions;
pub struct Grammar {
    pub name: &'static str,
    pub kind: &'static str,
    pub path: &'static str,
    pub bytes: &'static [u8],
    pub query: &'static str,
}
pub static GRAMMARS: &[Grammar] = include!(concat!(env!("OUT_DIR"), "/grammars.rs"));
pub static CATALOG: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/catalog.json"))).unwrap()
});
pub fn grammar(path: &str) -> Option<&'static Grammar> {
    let file = path.rsplit('/').next()?.to_ascii_lowercase();
    let ext = file
        .rsplit_once('.')
        .filter(|(base, _)| !base.is_empty())
        .map_or("", |(_, e)| e);
    let name = if let Some(n) = CATALOG["filenames"][&file].as_str() {
        n
    } else if file.starts_with("dockerfile.") || file.starts_with("containerfile.") {
        "dockerfile"
    } else if path.ends_with(".C") {
        "cpp"
    } else {
        CATALOG["extensions"][ext].as_str().unwrap_or(ext)
    };
    GRAMMARS.iter().find(|g| g.name == name)
}
#[derive(Default)]
pub struct Record {
    pub name: String,
    pub first: usize,
    pub last: usize,
    pub text: String,
    pub full: Option<String>,
}
pub type Entries = IndexMap<String, Vec<Record>>;
pub const GROUPS: [&str; 4] = [
    "Named functions",
    "Config entries",
    "Workflow entries",
    "Markdown sections",
];
#[derive(Default)]
pub struct Parsed {
    pub group: usize,
    pub entries: Entries,
}
struct Loaded {
    parser: Parser,
    query: Option<Query>,
}
impl Grammar {
    fn load(&self, engine: &wasmtime::Engine) -> Result<Loaded> {
        let mut data = vec![];
        GzDecoder::new(self.bytes).read_to_end(&mut data)?;
        let mut store = WasmStore::new(engine)?;
        let lang = store.load_language(self.name, &data)?;
        let mut parser = Parser::new();
        parser.set_wasm_store(store)?;
        parser.set_language(&lang)?;
        let query = if self.query.is_empty() {
            None
        } else {
            Some(Query::new(&lang, self.query)?)
        };
        Ok(Loaded { parser, query })
    }
}
#[derive(Default)]
pub struct Parsers {
    engine: wasmtime::Engine,
    loaded: HashMap<&'static str, Loaded>,
}
impl Parsers {
    pub fn parse(&mut self, path: &str, g: &'static Grammar, s: &str) -> Result<Option<Parsed>> {
        let loaded = match self.loaded.entry(g.name) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(
                g.load(&self.engine)
                    .with_context(|| format!("Loading {}", g.name))?,
            ),
        };
        if g.name == "json" && serde_json::from_str::<serde_json::Value>(s).is_err() {
            return Ok(None);
        }
        let padded;
        let input = if g.name == "markdown" && !s.ends_with('\n') {
            padded = format!("{s}\n");
            &padded
        } else {
            s
        };
        let tree = loaded
            .parser
            .parse(input, None)
            .context("Missing syntax tree")?;
        let root = tree.root_node();
        if root.has_error() {
            return Ok(None);
        }
        let (group, entries) = match g.name {
            "json" | "yaml" | "toml" => {
                let workflow = g.name == "yaml"
                    && path
                        .strip_prefix(".github/workflows/")
                        .is_some_and(|s| !s.contains('/'));
                let Some(entries) = config::collect(root, s, g.name, workflow) else {
                    return Ok(None);
                };
                (if workflow { 2 } else { 1 }, entries)
            }
            "markdown" => (3, markdown(root, input)),
            _ if g.kind == "Parse only" => (4, Entries::new()),
            _ => (
                0,
                functions::collect(root, s, g.name, loaded.query.as_ref()),
            ),
        };
        Ok(Some(Parsed { group, entries }))
    }
}
fn children(n: Node) -> Vec<Node> {
    n.named_children(&mut n.walk())
        .filter(|c| c.kind() != "comment")
        .collect()
}
fn text<'a>(n: Node, s: &'a str) -> &'a str {
    &s[n.byte_range()]
}
fn last(n: Node) -> usize {
    let p = n.end_position();
    p.row + usize::from(p.column > 0)
}
fn markdown(root: Node, s: &str) -> Entries {
    let mut stack = vec![root];
    let mut heads = vec![];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "document" | "section" => stack.extend(children(n).into_iter().rev()),
            "atx_heading" | "setext_heading" => heads.push(n),
            _ => {}
        }
    }
    let lines = s.split('\n').collect::<Vec<_>>();
    let mut outline: Vec<(usize, String, usize)> = vec![];
    let mut counts = HashMap::new();
    let mut out = Entries::new();
    for (i, &n) in heads.iter().enumerate() {
        let atx = n.kind() == "atx_heading";
        let parts = children(n);
        let Some(marker) = (if atx { parts.first() } else { parts.last() }) else {
            continue;
        };
        let level = marker
            .kind()
            .chars()
            .find_map(|c| c.to_digit(10))
            .unwrap_or(1) as usize;
        let raw = n
            .child_by_field_name("heading_content")
            .map_or("", |c| text(c, s).trim());
        let title = if atx {
            let start = raw.trim_end_matches('#');
            if start.is_empty() || start.ends_with([' ', '\t']) {
                start.trim_end()
            } else {
                raw
            }
        } else {
            raw
        };
        let title = title
            .lines()
            .map(str::trim_start)
            .collect::<Vec<_>>()
            .join(" ");
        while outline.last().is_some_and(|x| x.0 >= level) {
            outline.pop();
        }
        // Heading depth controls nesting, but a change of heading level alone
        // should keep the same identity when the parent is unchanged.
        let mut identity = outline
            .iter()
            .map(|(_, title, index)| (title.clone(), *index))
            .collect::<Vec<_>>();
        let count = counts.entry((identity.clone(), title.clone())).or_insert(0);
        identity.push((title.clone(), *count + 1));
        *count += 1;
        outline.push((level, title, *count));
        let name = outline
            .iter()
            .map(|(_, x, _)| {
                if x.is_empty() {
                    "(untitled heading)"
                } else {
                    x.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join(" › ");
        let start = n.start_position().row;
        let mut end = heads
            .get(i + 1)
            .map_or(lines.len(), |h| h.start_position().row);
        while end > start + 1 && lines[end - 1].trim().is_empty() {
            end -= 1
        }
        out.insert(
            format!("{identity:?}"),
            vec![Record {
                name,
                first: start + 1,
                last: end,
                text: lines[start..end].join("\n"),
                full: None,
            }],
        );
    }
    out
}
#[test]
fn load_all_selected_grammars() {
    let engine = wasmtime::Engine::default();
    for g in GRAMMARS {
        let mut p = g
            .load(&engine)
            .unwrap_or_else(|e| panic!("{}: {e}", g.name));
        assert!(p.parser.parse("hello\n", None).is_some());
    }
}

#[test]
fn c_sharp_method_tags() {
    let Some(g) = grammar("sample.cs") else {
        return;
    };
    let result = Parsers::default()
        .parse("sample.cs", g, "class Example { public void Run() {} }")
        .unwrap()
        .unwrap();
    assert!(result.entries.contains_key("Example.Run"));
}
