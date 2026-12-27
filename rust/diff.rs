use crate::{git::Target, parse::*};
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
#[derive(Default)]
pub struct Diff {
    pub deleted: bool,
    pub lines: Vec<(String, bool)>,
    pub added: usize,
    pub removed: usize,
    pub truncated: bool,
    pub full: Vec<(String, bool)>,
}
pub struct Entry {
    pub group: usize,
    pub name: String,
    pub kind: &'static str,
    pub diff: Diff,
}
pub struct File {
    pub paths: [String; 2],
    pub kind: &'static str,
    pub note: String,
    pub diff: Diff,
    pub entries: Vec<Entry>,
}
impl File {
    pub fn path(&self) -> &str {
        &self.paths[1]
    }
}
struct Line<'a> {
    text: &'a str,
    change: Option<(usize, usize)>,
    anchor: usize,
    owners: Vec<usize>,
}
type Hunk<'a> = Vec<Line<'a>>;
fn hunks(patch: &str) -> Vec<Hunk<'_>> {
    let mut out = vec![];
    let mut pos = [0; 2];
    for line in patch.split_terminator('\n') {
        let mut change = None;
        let anchor = pos[1];
        if let Some(header) = line.strip_prefix("@@ -") {
            let mut numbers = header.split_whitespace().map(|s| {
                s.trim_start_matches('+')
                    .split(',')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap_or(0)
            });
            pos = [numbers.next().unwrap_or(0), numbers.next().unwrap_or(0)];
            out.push(vec![])
        } else if out.is_empty() {
            continue;
        } else if line.starts_with(' ') {
            pos[0] += 1;
            pos[1] += 1
        } else if line.starts_with(['+', '-']) {
            let side = usize::from(line.starts_with('+'));
            change = Some((side, pos[side]));
            pos[side] += 1
        }
        out.last_mut().unwrap().push(Line {
            text: line,
            change,
            anchor,
            owners: vec![],
        });
    }
    out
}
struct Candidate<'a> {
    group: usize,
    records: [&'a [Record]; 2],
    order: usize,
    claimed: bool,
}
impl Candidate<'_> {
    fn span(&self, (side, line): (usize, usize)) -> Option<usize> {
        self.records[side]
            .iter()
            .filter(|r| r.first <= line && r.last >= line)
            .map(|r| r.last - r.first)
            .min()
    }
}
fn preview(hunks: &[Hunk], entry: Option<(usize, &Candidate)>) -> Diff {
    let mut d = Diff::default();
    let mut budget = 12288usize;
    let mut focused = false;
    let mut changed = HashSet::new();
    let mut anchors = vec![];
    let side = usize::from(entry.is_some_and(|(_, e)| !e.records[1].is_empty()));
    for h in hunks {
        if let Some((_, e)) = entry
            && !h.iter().any(|l| l.change.and_then(|c| e.span(c)).is_some())
        {
            continue;
        }
        for (index, l) in h.iter().enumerate() {
            let mut focus = false;
            if let Some(c) = l.change {
                let owns = entry.is_none_or(|(id, e)| {
                    if e.claimed {
                        l.owners.contains(&id)
                    } else {
                        e.span(c).is_some()
                    }
                });
                if owns {
                    if c.0 == 1 {
                        d.added += 1
                    } else {
                        d.removed += 1
                    }
                }
                focus = entry.is_some_and(|(_, e)| {
                    if matches!(e.group, 1 | 2) {
                        e.span(c).is_some()
                    } else {
                        owns
                    }
                });
                if focus {
                    if c.0 == side {
                        changed.insert(c.1);
                    } else {
                        anchors.push(l.anchor)
                    }
                }
            }
            if l.text.len() + 1 > budget || d.lines.len() >= 160 {
                d.truncated = true;
                budget = 0;
                if !focus || focused {
                    continue;
                }
                // Keep the hunk coordinates when the first highlighted line is beyond the budget.
                let header = h[0]
                    .text
                    .split_inclusive(" @@")
                    .next()
                    .filter(|s| s.len() < 128)
                    .unwrap_or("@@");
                d.lines = vec![(header.to_owned(), false)];
                budget = 12288 - header.len() - 1;
                if index > 1 {
                    d.lines.push(("...".into(), false));
                    budget -= 4;
                }
            }
            let mut line = l.text.to_owned();
            if line.len() >= budget {
                line.truncate(line.floor_char_boundary(budget - 4));
                line += "...";
            }
            budget -= line.len() + 1;
            d.lines.push((line, focus));
            focused |= focus;
        }
    }
    if let Some((_, e)) = entry.filter(|(_, e)| e.group == 0) {
        d.deleted = side == 0;
        if changed.is_empty() && side == 1 {
            for anchor in anchors {
                if let Some(r) = e.records[side]
                    .iter()
                    .find(|r| anchor >= r.first && anchor <= r.last + 1)
                {
                    changed.insert(anchor.min(r.last));
                }
            }
        }
        for r in e.records[side] {
            if let Some(full) = &r.full {
                if !d.full.is_empty() {
                    d.full.push((String::new(), false))
                }
                d.full.extend(
                    full.split('\n')
                        .enumerate()
                        .map(|(i, l)| (l.into(), changed.contains(&(r.first + i)))),
                );
            }
        }
    }
    d
}
fn compare(parsed: &[Option<Parsed>; 2], hunks: &mut [Hunk]) -> Vec<Entry> {
    let mut candidates = vec![];
    let empty = Entries::new();
    for group in 0..4 {
        let [a, b] = parsed.each_ref().map(|p| {
            p.as_ref()
                .filter(|p| p.group == group)
                .map_or(&empty, |p| &p.entries)
        });
        for key in b.keys().chain(a.keys().filter(|k| !b.contains_key(*k))) {
            let records = [a, b].map(|m| m.get(key).map_or(&[][..], Vec::as_slice));
            if records[0]
                .iter()
                .map(|r| &r.text)
                .ne(records[1].iter().map(|r| &r.text))
            {
                candidates.push(Candidate {
                    group,
                    records,
                    order: usize::MAX,
                    claimed: false,
                });
            }
        }
    }
    // The innermost matching ranges own each changed line. Equal spans share it.
    for (order, line) in hunks.iter_mut().flatten().enumerate() {
        let Some(c) = line.change else { continue };
        let mut min = usize::MAX;
        for (i, e) in candidates.iter_mut().enumerate() {
            if let Some(span) = e.span(c) {
                if matches!(e.group, 1 | 2) {
                    e.order = e.order.min(order)
                }
                if span < min {
                    line.owners.clear();
                    min = span
                }
                if span == min {
                    line.owners.push(i)
                }
            }
        }
        for &id in &line.owners {
            candidates[id].claimed = true;
        }
    }
    let mut order = (0..candidates.len()).collect::<Vec<_>>();
    order.sort_by_key(|&i| (candidates[i].group, candidates[i].order));
    order
        .into_iter()
        .filter_map(|i| {
            let e = &candidates[i];
            let diff = preview(hunks, Some((i, e)));
            if diff.added + diff.removed == 0 {
                return None;
            }
            let [a, b] = e.records;
            let kind = if a.is_empty() {
                "Added"
            } else if b.is_empty() {
                "Removed"
            } else {
                "Modified"
            };
            Some(Entry {
                group: e.group,
                name: b.first().or(a.first())?.name.clone(),
                kind,
                diff,
            })
        })
        .collect()
}
pub fn analyze(t: &Target) -> Result<Vec<File>> {
    let r = &t.repo;
    let raw = r.bytes(&[
        "diff",
        "--raw",
        "--no-abbrev",
        "-z",
        "--find-renames",
        "--no-relative",
        "--no-ext-diff",
        "--no-textconv",
        &t.base,
        &t.head,
        "--",
    ])?;
    let raw = String::from_utf8_lossy(&raw);
    let mut fields = raw.split_terminator('\0');
    let mut parsers = Parsers::default();
    let mut files = vec![];
    while let Some(header) = fields.next() {
        let parts = header
            .trim_start_matches(':')
            .split_whitespace()
            .collect::<Vec<_>>();
        let [old, new, a, b, status] = parts[..] else {
            bail!("Invalid git diff header")
        };
        let path = fields.next().context("Missing file path")?;
        let kind = match status.as_bytes()[0] {
            b'A' => "Added",
            b'D' => "Removed",
            b'M' => "Modified",
            b'R' => "Renamed",
            b'T' => "Type changed",
            _ => bail!("Unexpected Git status {status}"),
        };
        let dest = if kind == "Renamed" {
            fields.next().context("Missing destination")?
        } else {
            path
        };
        let mut file = File {
            paths: [path.into(), dest.into()],
            kind,
            note: String::new(),
            diff: Diff::default(),
            entries: vec![],
        };
        file.note = analyze_file(t, &mut file, [old, new], [a, b], &mut parsers)?;
        files.push(file)
    }
    Ok(files)
}
fn analyze_file(
    t: &Target,
    f: &mut File,
    modes: [&str; 2],
    blobs: [&str; 2],
    parsers: &mut Parsers,
) -> Result<String> {
    if blobs[0] == blobs[1] {
        return Ok(if f.kind == "Renamed" {
            "Moved without content changes."
        } else {
            "Only file metadata changed."
        }
        .into());
    }
    let mut sources = [None, None];
    for i in 0..2 {
        if modes[i] == "000000" {
            continue;
        }
        if !modes[i].starts_with("100") {
            return Ok("Not a regular source file.".into());
        }
        if t.repo
            .git(&["cat-file", "-s", blobs[i]])?
            .parse::<usize>()?
            > 2 * 1024 * 1024
        {
            return Ok("Source exceeds the 2 MiB per revision parsing limit.".into());
        }
        let b = t.repo.bytes(&["cat-file", "blob", blobs[i]])?;
        if b.contains(&0) || std::str::from_utf8(&b).is_err() {
            return Ok("Binary or non-UTF-8 content.".into());
        }
        sources[i] = Some(String::from_utf8(b)?);
    }
    let mut args = vec![
        "-c",
        "diff.suppressBlankEmpty=false",
        "diff",
        "--patch",
        "--unified=3",
        "--no-color",
        "--no-relative",
        "--no-ext-diff",
        "--no-textconv",
    ];
    let literal = format!(":(top,literal){}", f.path());
    if sources.iter().all(Option::is_some) {
        args.extend(blobs)
    } else {
        args.extend([
            "--no-renames",
            if sources[0].is_none() {
                "--diff-filter=A"
            } else {
                "--diff-filter=D"
            },
            &t.base,
            &t.head,
            "--",
            &literal,
        ])
    }
    let patch = t.repo.bytes(&args)?;
    let patch = String::from_utf8_lossy(&patch);
    let mut hunks = hunks(&patch);
    f.diff = preview(&hunks, None);
    let mut parsed = [None, None];
    for i in 0..2 {
        let Some(s) = sources[i].as_ref() else {
            continue;
        };
        let Some(g) = grammar(&f.paths[i]) else {
            return Ok("No structure parser for this file type.".into());
        };
        parsed[i] = parsers.parse(&f.paths[i], g, s)?;
        if parsed[i].is_none() {
            return Ok(format!(
                "Syntax errors in the {} revision.",
                ["before", "after"][i]
            ));
        }
    }
    f.entries = compare(&parsed, &mut hunks);
    if !f.entries.is_empty() {
        return Ok(String::new());
    }
    let group = parsed
        .iter()
        .flatten()
        .map(|p| p.group)
        .filter(|&i| i < 4)
        .max()
        .unwrap_or(4);
    Ok([
        "No named function changes detected.",
        "No configuration entry changes detected.",
        "No workflow entry changes detected.",
        "No Markdown section changes detected.",
        "Parsed successfully; this grammar has no function tracking.",
    ][group]
        .into())
}
