use crate::{
    diff::{Diff, File},
    git::Target,
    parse::{CATALOG, GROUPS},
};
use indexmap::IndexMap;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::fmt::Write;

fn escape(s: &str, code: bool) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "&<>\"'\r\n".contains(c) || code && "|\\`*_~[]!$:@#".contains(c) {
            write!(out, "&#{};", c as u32).unwrap()
        } else {
            out.push(c)
        }
    }
    if code {
        out = out.replace("www.", "www&#46;")
    }
    out
}
fn html(s: &str) -> String {
    escape(s, false)
}
fn code(s: &str) -> String {
    format!("<code>{}</code>", escape(s, true))
}
fn symbol(kind: &str) -> String {
    let mark = match kind {
        "Added" => "+",
        "Modified" => "~",
        "Removed" => "−",
        _ => "↔",
    };
    format!(r#"<code><span role="img" aria-label="{kind}" title="{kind}">{mark}</span></code>"#)
}
fn stat(d: &Diff, web: bool) -> String {
    if d.lines.is_empty() {
        return String::new();
    }
    let (a, b) = (d.added, d.removed);
    let desc = format!(
        "{a} {} added, {b} removed",
        if a == 1 { "line" } else { "lines" }
    );
    let (p, m) = if a + b <= 5 {
        (a, b)
    } else {
        let p =
            ((5 * a + (a + b) / 2) / (a + b)).clamp(usize::from(a != 0), 5 - usize::from(b != 0));
        (p, 5 - p)
    };
    let neutral = 5 - p - m;
    if !web {
        return format!(
            r#" <small><code>+{a} −{b}</code> <span role="img" aria-label="{desc}">{}{}{}</span></small>"#,
            "🟩".repeat(p),
            "🟥".repeat(m),
            "⬜".repeat(neutral)
        );
    }
    let mut bar = String::new();
    for (style, count) in [("removed", m), ("added", p), ("neutral", neutral)] {
        if count > 0 {
            write!(bar, r#"<i class="{style}" style="flex-grow: {count}"></i>"#).unwrap()
        }
    }
    format!(r#" <span class="diffstat" role="img" title="{desc}" aria-label="{desc}">{bar}</span>"#)
}
fn file_type(path: &str) -> (String, String) {
    let file = path.rsplit('/').next().unwrap().to_lowercase();
    let ext = file
        .rfind('.')
        .filter(|&i| i > 0)
        .map_or("", |i| &file[i..]);
    let types = &CATALOG["types"];
    let ty = types.get(&file).unwrap_or(&types[ext]);
    let (name, label) = if let Some(name) = ty["name"].as_str() {
        (name.into(), ty["label"].as_str().unwrap().into())
    } else if ext.is_empty() {
        ("No extension".to_string(), "·".to_string())
    } else {
        (
            ext.to_string(),
            ext.chars()
                .skip(1)
                .take(3)
                .collect::<String>()
                .to_uppercase(),
        )
    };
    let color = ty["color"].as_str().unwrap_or("#6e7781");
    let fg = ty["textColor"].as_str().unwrap_or("#fff");
    let name = html(&name);
    let icon = format!(
        r#"<span class="file-icon" style="--icon: {color}; --icon-text: {fg}" title="{name}" aria-hidden="true">{}</span> "#,
        html(&label)
    );
    (name, icon)
}
fn filter(files: &[File]) -> String {
    let mut counts = IndexMap::new();
    for f in files {
        *counts.entry(file_type(f.path())).or_insert(0usize) += 1
    }
    if counts.len() < 2 {
        return String::new();
    }
    counts.sort_by(|a, x, b, y| y.cmp(x).then_with(|| a.0.cmp(&b.0)));
    let mut out =
        String::from(r#"<fieldset class="type-filter" hidden><legend>File types</legend>"#);
    for ((name, icon), count) in counts {
        write!(out,r#"<label><input type="checkbox" value="{name}">{icon}{name} <small>{count}</small></label>"#).unwrap()
    }
    out + "<small role=\"status\"></small></fieldset>\n"
}
fn scoped(name: &str, group: usize) -> String {
    let mut depth = 0;
    let mut pos = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in name.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && c == '\\' {
            escaped = true;
            continue;
        }
        if depth > 0 && c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        if depth == 0 {
            if group == 3 {
                if name[i..].starts_with(" › ") {
                    pos = i + " › ".len()
                }
            } else if c == '.' {
                pos = i + 1
            } else if group == 0 && name[i..].starts_with("::") {
                pos = i + 2
            } else if group != 0 && c == '[' {
                pos = i
            }
        }
        if "([{".contains(c) {
            depth += 1
        } else if ")]}".contains(c) && depth > 0 {
            depth -= 1
        }
    }
    if pos == 0 || pos >= name.len() {
        code(name)
    } else {
        format!(
            r#"<code><span class="scope">{}</span>{}</code>"#,
            escape(&name[..pos], true),
            escape(&name[pos..], true)
        )
    }
}
struct Renderer<'a> {
    target: &'a Target,
    web: bool,
    id: usize,
    budget: usize,
    patch: Option<usize>,
    omitted: bool,
    shortened: bool,
}
impl Renderer<'_> {
    fn preview(&mut self, d: &Diff, title: &str, label: String) -> (String, String) {
        if d.lines.is_empty() {
            return (label, String::new());
        }
        let note = if d.truncated {
            if self.target.label.is_empty() {
                "<p class=\"diff-note\"><small>Preview shortened. Open the full PR diff for the rest.</small></p>"
            } else {
                "<p class=\"diff-note\"><small>Preview shortened.</small></p>"
            }
        } else {
            ""
        };
        if !self.web {
            let Some(budget) = &mut self.patch else {
                return (label, String::new());
            };
            let lines = d
                .lines
                .iter()
                .map(|(s, _)| html(s))
                .collect::<Vec<_>>()
                .join("&#10;");
            let patch = format!(
                "\n<details><summary><small>Diff</small></summary><pre><code>{lines}</code></pre>{note}</details>"
            );
            if patch.len() > *budget {
                self.shortened = true;
                return (label, String::new());
            }
            *budget -= patch.len();
            return (label, patch);
        }
        self.id += 1;
        let id = format!("diff-{}", self.id);
        let title = html(title);
        let button = format!(
            r#"<button type="button" class="diff-trigger" popovertarget="{id}" aria-label="Diff: {title}">{label}</button>"#
        );
        let mut body = format!(
            r#"<dialog popover id="{id}" class="diff-popup diff-view" aria-label="{title}"><pre tabindex="0" aria-label="Unified diff"><code>"#
        );
        for (line, focus) in &d.lines {
            let class = if line.starts_with('+') {
                " added"
            } else if line.starts_with('-') {
                " removed"
            } else if line.starts_with("@@ ") {
                " hunk"
            } else {
                ""
            };
            write!(
                body,
                r#"<span class="diff-line{class}{}">{}</span>"#,
                if *focus { " focus" } else { "" },
                html(line)
            )
            .unwrap();
        }
        body += "</code></pre>";
        let mut toggle = "";
        if !d.full.is_empty() {
            body += r#"<pre class="full-function" tabindex="0" aria-label="Full function" hidden><code>"#;
            for (i, (line, focus)) in d.full.iter().enumerate() {
                if i > 0 {
                    body += "&#10;"
                }
                let mark = if !focus {
                    ""
                } else if d.added > 0 {
                    " added focus"
                } else if !d.deleted {
                    " focus"
                } else {
                    " removed focus"
                };
                write!(
                    body,
                    r#"<span class="diff-line{mark}">{}</span>"#,
                    html(line)
                )
                .unwrap();
            }
            body += "</code></pre>";
            toggle = r#"<button type="button" class="function-toggle">Show full function</button>"#;
        }
        write!(body,r#"{note}<footer>{toggle}<button type="button" popovertarget="{id}" popovertargetaction="hide" autofocus>Close</button></footer></dialog>"#).unwrap();
        (button, body)
    }
    fn source(&self, f: &File, side: usize, title: &str) -> String {
        if self.target.url.is_empty() {
            return String::new();
        }
        let rev = if side == 0 {
            &self.target.base
        } else {
            &self.target.head
        };
        let path = f.paths[side]
            .split('/')
            .map(|s| utf8_percent_encode(s, URL_COMPONENT).to_string())
            .collect::<Vec<_>>()
            .join("/");
        format!(
            r#"<a href="{}/blob/{rev}/{path}" aria-label="{title}" title="{title}">↗</a>"#,
            html(&self.target.url)
        )
    }
    fn file(&mut self, f: &File) -> String {
        let path = f.path();
        let (name, body) = self.preview(&f.diff, path, code(path.rsplit('/').next().unwrap()));
        let (ty, icon) = file_type(path);
        let mut out = if self.web {
            format!(r#"<li data-type="{ty}">"#)
        } else {
            "<li>".into()
        };
        let mut label = format!(
            "{} {}<strong>{name}</strong>",
            symbol(f.kind),
            if self.web { &icon } else { "" }
        );
        let mut links = vec![];
        let renamed = f.paths[0] != f.paths[1];
        if !self.target.url.is_empty() {
            links.push(self.source(
                f,
                usize::from(f.kind != "Removed"),
                if renamed {
                    "View source after rename"
                } else {
                    "View file source"
                },
            ))
        }
        if renamed {
            links.push(
                format!(
                    "from {} {}",
                    code(&f.paths[0]),
                    self.source(f, 0, "View source before rename")
                )
                .trim_end()
                .into(),
            )
        }
        if !links.is_empty() {
            write!(label, " <small>{}</small>", links.join(" &middot; ")).unwrap()
        }
        label += &stat(&f.diff, self.web);
        if f.entries.is_empty() {
            out += &label;
            if !f.note.is_empty() {
                write!(out, " <small>&middot; {}</small>", html(&f.note)).unwrap()
            }
            out += &body;
        } else {
            write!(
                out,
                "<details open class=\"file\">\n<summary>{label}</summary>{}\n<ul>\n",
                if self.web { "" } else { &body }
            )
            .unwrap();
            let mut entries = f.entries.iter().collect::<Vec<_>>();
            if self.web {
                entries.sort_by_key(|e| e.kind != "Removed")
            }
            for e in entries {
                let label = if self.web {
                    scoped(&e.name, e.group)
                } else {
                    code(&e.name)
                };
                let (trigger, preview) =
                    self.preview(&e.diff, &format!("{path} · {}", e.name), label);
                writeln!(
                    out,
                    "<li>{} {trigger}{}{preview}</li>",
                    symbol(e.kind),
                    stat(&e.diff, self.web)
                )
                .unwrap()
            }
            out += "</ul>\n</details>";
            if self.web {
                out += &body
            }
            out += "\n";
        }
        out + "</li>\n"
    }
    fn tree(&mut self, dir: &Dir, open: &str, close: &str) -> String {
        let cost = open.len() + close.len();
        if cost > self.budget {
            self.omitted = true;
            return String::new();
        }
        self.budget -= cost;
        let mut out = String::new();
        for (name, child) in &dir.dirs {
            let class = if self.web { " class=\"folder\"" } else { "" };
            let start = format!(
                "<li{class}><details open>\n<summary><strong>📁 {}</strong></summary>\n<ul>\n",
                code(&format!("{name}/"))
            );
            out += &self.tree(child, &start, "</ul>\n</details>\n</li>\n")
        }
        let mut files = dir.files.clone();
        if self.web {
            files.sort_by_key(|f| f.kind != "Removed")
        }
        for f in files {
            let row = self.file(f);
            if row.len() > self.budget {
                self.omitted = true;
                continue;
            }
            self.budget -= row.len();
            out += &row
        }
        if out.is_empty() {
            self.budget += cost;
            out
        } else {
            format!("{open}{out}{close}")
        }
    }
}
#[derive(Default)]
struct Dir<'a> {
    dirs: IndexMap<&'a str, Dir<'a>>,
    files: Vec<&'a File>,
}
pub fn render(t: &Target, files: &[File], summary: bool) -> String {
    let mut root = Dir::default();
    for f in files {
        let mut dir = &mut root;
        let mut parts = f.path().split('/');
        parts.next_back();
        for name in parts {
            dir = dir.dirs.entry(name).or_default()
        }
        dir.files.push(f)
    }
    let empty = if t.label.is_empty() {
        "No files changed relative to the PR merge base.".into()
    } else {
        format!("No {}.", t.label.to_lowercase())
    };
    let link = if !t.url.is_empty() && !t.number.is_empty() {
        format!(
            r#"<small><a href="{}/pull/{}/files">Open the PR diff</a></small>"#,
            html(&t.url),
            utf8_percent_encode(&t.number, NON_ALPHANUMERIC)
        )
    } else {
        String::new()
    };
    let mut r = Renderer {
        target: t,
        web: !summary,
        id: 0,
        budget: usize::MAX,
        patch: None,
        omitted: false,
        shortened: false,
    };
    if !summary {
        let mut report = if files.is_empty() {
            format!("<p>{empty}</p>\n")
        } else {
            filter(files) + &r.tree(&root, "<ul>\n", "</ul>\n\n")
        };
        if !link.is_empty() {
            writeln!(report, "<p>{link}</p>").unwrap()
        }
        let template = include_str!(concat!(env!("OUT_DIR"), "/preview.html"));
        return template
            .split("{{TITLE}}")
            .map(|part| {
                part.replace("{{PAGE}}", t.page)
                    .replace("{{REPORT}}", &report)
            })
            .collect::<Vec<_>>()
            .join(&html(&t.title));
    }
    let mut title = if t.label.is_empty() {
        "## PR change overview\n\n".into()
    } else {
        format!("## {} overview\n\n", t.label)
    };
    if files.is_empty() {
        return format!("{title}{empty}\n");
    }
    write!(
        title,
        "**{} file{} changed**",
        files.len(),
        if files.len() == 1 { "" } else { "s" }
    )
    .unwrap();
    for (i, label) in GROUPS.iter().enumerate() {
        let mut counts = [0; 3];
        for e in files
            .iter()
            .flat_map(|f| &f.entries)
            .filter(|e| e.group == i)
        {
            counts[match e.kind {
                "Added" => 0,
                "Modified" => 1,
                _ => 2,
            }] += 1
        }
        let [a, m, d] = counts;
        if i == 0 || a + m + d > 0 {
            write!(title, " &middot; {label}: **+{a} ~{m} −{d}**").unwrap()
        }
    }
    title += ".\n\n### Changed files\n\n";
    let budget = (1024usize * 1024).saturating_sub(title.len() + link.len() + 200);
    r.budget = budget;
    let mut tree = r.tree(&root, "<ul>\n", "</ul>\n\n");
    if !r.omitted {
        r.patch = Some(budget - tree.len());
        r.budget = budget;
        tree = r.tree(&root, "<ul>\n", "</ul>\n\n")
    }
    let mut out = title + &tree;
    if !link.is_empty() {
        writeln!(out, "{link}").unwrap()
    }
    if r.omitted || r.shortened {
        writeln!(
            out,
            "\n> Some {} were omitted to fit GitHub's 1 MiB job summary limit.",
            if r.omitted {
                "entries"
            } else {
                "diff previews"
            }
        )
        .unwrap()
    }
    out
}
const URL_COMPONENT: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
    .remove(b'.')
    .remove(b'-')
    .remove(b'_')
    .remove(b'~');

#[test]
fn summary_reserves_space_for_the_file_tree() {
    let files = (0..40)
        .map(|i| File {
            paths: [String::new(), format!("docs/{i}.txt")],
            kind: "Added",
            note: String::new(),
            entries: vec![],
            diff: Diff {
                added: 1,
                lines: vec![("<".repeat(11_000), false)],
                ..Default::default()
            },
        })
        .collect::<Vec<_>>();
    let out = render(&Target::default(), &files, true);
    assert!(out.len() <= 1024 * 1024);
    assert!(out.contains("Some diff previews were omitted"));
    for i in 0..40 {
        assert!(out.contains(&format!("<code>{i}.txt</code>")));
    }
}
