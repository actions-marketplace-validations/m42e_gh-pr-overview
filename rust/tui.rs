use crate::diff::{Diff, Entry, File};
use anyhow::{Result, ensure};
use ratatui::{
    Frame,
    crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Constraint::*, Layout, Rect},
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, Paragraph},
};
use std::io::{self, IsTerminal};
use unicode_truncate::UnicodeTruncateStr;

pub fn check_terminal() -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "--tui requires an interactive terminal on stdin and stdout"
    );
    Ok(())
}

pub fn run(title: &str, files: &[File]) -> Result<()> {
    let mut app = App::new(files);
    let result = ratatui::try_init().and_then(|mut terminal| {
        loop {
            terminal.draw(|frame| app.draw(frame, title))?;
            if let Event::Key(key) = event::read()?
                && key.kind != KeyEventKind::Release
                && app.handle(key)
            {
                return Ok(());
            }
        }
    });
    let restored = ratatui::try_restore();
    result?;
    Ok(restored?)
}

// Paths, PR titles and patch text can contain terminal control sequences.
fn clean(text: &str) -> String {
    text.replace('\t', "    ").replace(char::is_control, "�")
}

#[derive(Clone, Copy)]
struct Row<'a> {
    index: usize,
    file: &'a File,
    entry: Option<&'a Entry>,
}

impl<'a> Row<'a> {
    fn diff(self) -> &'a Diff {
        self.entry.map_or(&self.file.diff, |e| &e.diff)
    }

    fn kind(self) -> &'static str {
        self.entry.map_or(self.file.kind, |e| e.kind)
    }

    fn name(self) -> &'a str {
        self.entry.map_or(self.file.path(), |e| &e.name)
    }
}

#[derive(Default)]
struct Preview {
    focused: bool,
    full: bool,
    top: usize,
    left: u16,
}

struct App<'a> {
    files: &'a [File],
    collapsed: Vec<bool>,
    rows: Vec<Row<'a>>,
    selected: usize,
    offset: usize,
    query: String,
    editing: bool,
    preview: Preview,
    page: usize,
    counts: String,
}

impl<'a> App<'a> {
    fn new(files: &'a [File]) -> Self {
        let entries: usize = files.iter().map(|f| f.entries.len()).sum();
        let mut app = Self {
            files,
            collapsed: vec![false; files.len()],
            rows: vec![],
            selected: 0,
            offset: 0,
            query: String::new(),
            editing: false,
            preview: Preview::default(),
            page: 1,
            counts: format!(" {} files · {entries} entries ", files.len()),
        };
        app.rebuild();
        app
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        let query = self.query.to_lowercase();
        for (index, file) in self.files.iter().enumerate() {
            let all =
                query.is_empty() || file.paths.iter().any(|p| p.to_lowercase().contains(&query));
            let row = Row {
                index,
                file,
                entry: None,
            };
            let mut matches = file
                .entries
                .iter()
                .filter(|entry| all || entry.name.to_lowercase().contains(&query))
                .peekable();
            if all || matches.peek().is_some() {
                self.rows.push(row);
                if !self.collapsed[index] {
                    self.rows.extend(matches.map(|entry| Row {
                        entry: Some(entry),
                        ..row
                    }));
                }
            }
        }
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len().saturating_sub(1));
        self.preview = Preview::default();
        if let Some(row) = self.rows.get(self.selected)
            && let Some(first) = row.diff().lines.iter().position(|(_, focus)| *focus)
        {
            self.preview.top = first.saturating_sub(self.page / 2);
        }
    }

    // Return true to exit.
    fn handle(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == Char('c') {
            return true;
        }
        if self.editing {
            match key.code {
                Enter => {
                    self.editing = false;
                    return false;
                }
                Esc => {
                    self.editing = false;
                    self.query.clear();
                }
                Backspace => {
                    self.query.pop();
                }
                Char(c) => self.query.push(c),
                _ => return false,
            }
            self.collapsed.fill(false);
            self.rebuild();
            self.select(0);
            return false;
        }
        let row = self.rows.get(self.selected).copied();
        let p = &mut self.preview;
        match key.code {
            Char('q') => return true,
            Char('/') => self.editing = true,
            Esc if p.focused => p.focused = false,
            Esc => {
                self.query.clear();
                self.rebuild();
                self.select(0);
            }
            Tab | Enter => p.focused = !p.focused,
            Char(' ') if let Some(row) = row => {
                let i = row.index;
                self.collapsed[i] = !self.collapsed[i];
                self.rebuild();
                self.select(self.rows.partition_point(|r| r.index < i));
            }
            Char('f') if row.is_some_and(|r| !r.diff().full.is_empty()) => {
                p.full = !p.full;
                p.top = 0;
                p.left = 0;
            }
            Left | Char('h') => p.left = p.left.saturating_sub(8),
            Right | Char('l') => p.left = p.left.saturating_add(8),
            PageDown => p.top = p.top.saturating_add(self.page),
            PageUp => p.top = p.top.saturating_sub(self.page),
            Down | Char('j') if p.focused => p.top = p.top.saturating_add(1),
            Up | Char('k') if p.focused => p.top = p.top.saturating_sub(1),
            Home | Char('g') if p.focused => p.top = 0,
            End | Char('G') if p.focused => p.top = usize::MAX,
            Down | Char('j') => self.select(self.selected + 1),
            Up | Char('k') => self.select(self.selected.saturating_sub(1)),
            Home | Char('g') => self.select(0),
            End | Char('G') => self.select(usize::MAX),
            _ => {}
        }
        false
    }

    fn draw(&mut self, frame: &mut Frame, title: &str) {
        let area = frame.area();
        if area.width < 40 || area.height < 12 {
            frame.render_widget("Resize to 40×12 or larger · q quit", area);
            return;
        }
        let [header, body, footer] = Layout::vertical([Length(1), Min(0), Length(1)]).areas(area);
        frame.render_widget(
            Line::from(vec![
                self.counts.as_str().cyan().bold(),
                clean(title).into(),
            ]),
            header,
        );
        let [tree, patch] = if area.width >= 96 {
            Layout::horizontal([Percentage(36), Min(0)]).areas(body)
        } else {
            Layout::vertical([Percentage(40), Min(0)]).areas(body)
        };
        let height = tree.height as usize - 2;
        self.offset = self
            .offset
            .min(self.selected)
            .min(self.rows.len().saturating_sub(height))
            .max((self.selected + 1).saturating_sub(height));
        let mut lines = vec![];
        for (i, row) in self.rows.iter().enumerate().skip(self.offset).take(height) {
            let prefix = if row.entry.is_some() {
                "    "
            } else if row.file.entries.is_empty() {
                "  "
            } else if self.collapsed[row.index] {
                "▸ "
            } else {
                "▾ "
            };
            let mark = match row.kind() {
                "Added" => "+ ".green(),
                "Removed" => "- ".red(),
                "Renamed" => "→ ".magenta(),
                _ => "~ ".yellow(),
            };
            let name = clean(row.name());
            let available = tree.width as usize - 2 - prefix.len() - 2;
            let name = if Line::from(name.as_str()).width() > available {
                format!("…{}", name.unicode_truncate_start(available - 1).0)
            } else {
                name
            };
            let mut line = Line::from(vec![prefix.into(), mark, name.into()]);
            if i == self.selected {
                line = line.reversed().bold();
            }
            lines.push(line);
        }
        if lines.is_empty() {
            lines.push(
                if self.files.is_empty() {
                    "No changes"
                } else {
                    "No matches"
                }
                .into(),
            );
        }
        let label = if self.query.is_empty() {
            " Changes ".into()
        } else {
            format!(" /{} ", clean(&self.query))
        };
        frame.render_widget(
            Paragraph::new(lines).block(panel(label, !self.preview.focused)),
            tree,
        );
        self.page = patch.height as usize - 2;
        if let Some(row) = self.rows.get(self.selected) {
            self.preview.draw(frame, patch, *row);
        }
        let hint = if self.editing {
            format!(" /{}█  Enter apply · Esc clear", clean(&self.query))
        } else if area.width < 80 {
            " ↑↓ move  Tab pane  / find  q quit".into()
        } else {
            " ↑↓ move  Space fold  Tab pane  ←→ pan  PgUp/Dn  f function  / find  q quit".into()
        };
        frame.render_widget(Line::from(hint).cyan(), footer);
    }
}

fn panel(title: String, focused: bool) -> Block<'static> {
    Block::bordered().title(title).border_style(if focused {
        Color::Cyan
    } else {
        Color::DarkGray
    })
}

impl Preview {
    fn draw(&mut self, frame: &mut Frame, area: Rect, row: Row) {
        let d = row.diff();
        let source = if self.full { &d.full } else { &d.lines };
        let mut lines = vec![];
        if row.entry.is_none() {
            if row.file.paths[0] != row.file.paths[1] {
                lines.push(
                    format!("From {}", clean(&row.file.paths[0]))
                        .yellow()
                        .into(),
                );
            }
            if !row.file.note.is_empty() {
                lines.push(clean(&row.file.note).yellow().into());
            }
        }
        let source_start = lines.len();
        let gutter = u16::from(source.iter().any(|(_, focus)| *focus)) * 2;
        for (text, focus) in source {
            let color = if self.full {
                if !focus {
                    Color::Reset
                } else if d.deleted {
                    Color::Red
                } else {
                    Color::Green
                }
            } else {
                match text.as_bytes().first() {
                    Some(b'+') => Color::Green,
                    Some(b'-') => Color::Red,
                    Some(b'@') => Color::Cyan,
                    _ => Color::Reset,
                }
            };
            lines.push(Line::styled(clean(text), Style::new().fg(color)));
        }
        if !self.full && d.truncated {
            lines.push("Preview shortened".yellow().into());
        }
        if lines.is_empty() {
            lines.push("No text diff available".into());
        }
        let height = area.height as usize - 2;
        self.top = self.top.min(lines.len().saturating_sub(height));
        let width = lines.iter().map(Line::width).max().unwrap_or_default();
        self.left = self.left.min(
            width
                .saturating_sub((area.width - 2 - gutter) as usize)
                .min(u16::MAX as usize) as u16,
        );
        let mode = if self.full { "Function" } else { "Diff" };
        let title = format!(
            " {mode} · {} +{} -{} · {} ",
            row.kind(),
            d.added,
            d.removed,
            clean(row.name())
        );
        let position = format!(
            " {}–{}/{} ",
            self.top + 1,
            (self.top + height).min(lines.len()),
            lines.len()
        );
        let block = panel(title, self.focused).title_bottom(Line::from(position).right_aligned());
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let mut code = inner;
        code.x += gutter;
        code.width -= gutter;
        frame.render_widget(
            Paragraph::new(&lines[self.top..]).scroll((0, self.left)),
            code,
        );

        // Keep the marker fixed when panning. Reverse the entire row, including
        // blank space, so even a one-character change stands out.
        for (i, line) in lines.iter().enumerate().skip(self.top).take(height) {
            if let Some(index) = i.checked_sub(source_start)
                && source.get(index).is_some_and(|(_, focus)| *focus)
            {
                let y = inner.y + (i - self.top) as u16;
                let style = line.style.reversed().bold();
                let buffer = frame.buffer_mut();
                buffer.set_style(Rect::new(inner.x, y, inner.width, 1), style);
                buffer.set_string(inner.x, y, "▶ ", style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn sample() -> File {
        File {
            paths: ["lib.rs".into(), "lib.rs".into()],
            kind: "Modified",
            note: String::new(),
            diff: Diff {
                lines: vec![("+patch".into(), false); 30],
                truncated: true,
                ..Default::default()
            },
            entries: vec![Entry {
                name: "Example::run".into(),
                group: 0,
                kind: "Modified",
                diff: Diff {
                    full: vec![("fn run() {}".into(), true)],
                    ..Default::default()
                },
            }],
        }
    }

    fn screen(app: &mut App, width: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
        terminal.draw(|f| app.draw(f, "Test")).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn filter_and_fold_keep_parent_and_reset_preview() {
        let files = [sample()];
        let mut app = App::new(&files);
        for c in "/RUN".chars() {
            app.handle(KeyCode::Char(c).into());
        }
        assert_eq!(app.rows.len(), 2);
        app.handle(KeyCode::Enter.into());
        app.handle(KeyCode::Down.into());
        app.handle(KeyCode::Char('f').into());
        assert!(screen(&mut app, 80).contains("fn run()"));
        app.handle(KeyCode::Char(' ').into());
        assert_eq!(app.rows.len(), 1);
        assert_eq!(app.selected, 0);
        assert!(!app.preview.full);
        assert!(screen(&mut app, 120).contains("+patch"));
    }

    #[test]
    fn focused_lines_stand_out_even_when_panned_or_without_color() {
        use ratatui::style::Modifier;
        let mut file = sample();
        file.entries[0].diff.lines = vec![
            ("+nearby".into(), false),
            ("+selected".into(), true),
            ("-old".into(), true),
            (" context".repeat(12), false),
        ];
        let row = Row {
            index: 0,
            file: &file,
            entry: file.entries.first(),
        };
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        for (full, left) in [(false, 0), (false, 8), (true, 0)] {
            let mut preview = Preview {
                full,
                left,
                ..Default::default()
            };
            terminal.draw(|f| preview.draw(f, f.area(), row)).unwrap();
            let buffer = terminal.backend().buffer();
            let y = if full { 1 } else { 2 };
            assert_eq!(buffer[(1, y)].symbol(), "▶");
            for x in 1..39 {
                let cell = &buffer[(x, y)];
                assert!(cell.modifier.contains(Modifier::REVERSED));
                assert_eq!(cell.fg, Color::Green);
            }
            if !full {
                assert!(!buffer[(3, 1)].modifier.contains(Modifier::REVERSED));
                assert_eq!(buffer[(1, 3)].symbol(), "▶");
                assert_eq!(buffer[(3, 3)].fg, Color::Red);
            }
        }
    }

    #[test]
    fn scrolling_and_empty_states() {
        let files = [sample()];
        let mut app = App::new(&files);
        app.handle(KeyCode::Tab.into());
        app.handle(KeyCode::End.into());
        assert!(screen(&mut app, 120).contains("Preview shortened"));
        assert_eq!(app.preview.top, 15);
        for c in "/xyz".chars() {
            app.handle(KeyCode::Char(c).into());
        }
        assert!(screen(&mut app, 80).contains("No matches"));
        app.handle(KeyCode::Esc.into());
        assert!(screen(&mut app, 80).contains("lib.rs"));
        assert!(screen(&mut App::new(&[]), 40).contains("No changes"));
        assert!(screen(&mut app, 30).contains("Resize"));
        assert_eq!(clean("a\t\x1b[2J\nb"), "a    �[2J�b");
    }
}
