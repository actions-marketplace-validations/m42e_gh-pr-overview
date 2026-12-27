# gh-pr-overview

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/overview-example-dark.png">
  <img alt="gh-pr-overview showing the changed file tree and the workflowStepPositions diff" src="./docs/overview-example.png">
</picture>

Once the [GitHub Action](#github-action) runs, open the pull request's **Checks**, choose the **PR change overview** workflow
run and select **Summary** to see:

- Counts of changed files and tracked entries.
- A collapsible file tree with change markers and source links.
- Added and removed line counts for each file and entry.
- File and entry diffs, with changed lines highlighted.
- Notes for unsupported files, syntax errors, and files without tracked changes.

The job compares the PR head with its Git merge base, so changes made only on
the base branch do not show up. File extensions and recognized filenames select
the matching Tree-sitter grammar.

- **Functions:** Dedicated extraction for JavaScript, TypeScript, Python, Bash,
  C++, and Rust; other grammars use function tags where available. Names include
  enclosing scopes, and overloads are grouped.
- **Config entries:** JSON, YAML, and TOML keys and array items are tracked by
  path. Unchanged entries are omitted; arrays compare by index and YAML aliases
  aren't expanded.
- **GitHub Actions:** Workflow steps use unique names within each job; unnamed
  or duplicate names use array indexes. Other keys follow regular YAML tracking.
- **Markdown sections:** `.md` and `.markdown` headings are tracked by outline
  path. Content before the first heading stays at file level.
- **File-level diffs:** Files without supported entry extraction still show a
  file diff.

This is a source comparison, not a semantic one. For example, renaming a
function or heading is shown as removing one name and adding another.

Sources larger than 2 MiB per revision are listed at file level. Large diff
previews are shortened, and GitHub's 1 MiB summary limit can omit previews
before it omits tree entries. The summary links to the full PR diff. The
workflow needs no write permissions or PR comments.

## GitHub CLI extension

Once a release with prebuilt binaries is published, install it with the
GitHub CLI and Git. The Rust executable includes the selected Tree-sitter
grammars and the HTML viewer. The prebuilt extension runs without Node.js.

```sh
gh extension install m42e/gh-pr-overview
```

GitHub CLI selects the release binary matching its OS and architecture on
Linux (glibc), macOS and Windows, each on x64 and ARM64. Use
`gh extension upgrade pr-overview` to update. With the Rust release installed,
`gh pr-overview --version` prints the compiled target. For older releases without
binaries or other platforms, see [the source installation](./docs/development.md#run-locally).

Run `gh pr-overview https://github.com/OWNER/REPO/pull/123` for a pull request,
`gh pr-overview HEAD` (or any commit, branch, or `base..head` range) for
commits, or just `gh pr-overview` from a Git working tree for uncommitted changes.
Sign in with `gh auth login` if needed for PR access. The command prints the
path to the generated HTML report in a private temporary directory. Pass an
output path as the last argument to save it elsewhere. Use `--open` to open the
preview or `--serve` to get a loopback URL for port forwarding. See [opening a
preview](./docs/development.md#open-an-html-preview-locally-or-over-ssh) for details.

Run `gh pr-overview --languages` to see the bundled grammars in descending
size order. To build a smaller executable, use the
[language picker](./docs/development.md#choose-tree-sitter-languages).

### Terminal viewer (Rust)

Use `--tui` to browse a snapshot of changes without writing an HTML report.
The viewer accepts the same targets as the HTML preview.

```sh
gh pr-overview --tui                 # All uncommitted changes
gh pr-overview --tui --staged
gh pr-overview --tui HEAD
gh pr-overview --tui main..HEAD
gh pr-overview --tui https://github.com/OWNER/REPO/pull/123
```

Select a file or tracked entry to see its diff. Narrow terminals show the
diff below the list. The same preview size limits apply as in the HTML report.

| Key | Action |
| --- | --- |
| ↑ / ↓ or `k` / `j` | Move in the active pane |
| Space | Fold or expand the current file |
| Tab or Enter | Switch between the list and the diff |
| `/` | Filter paths and entry names, then Enter to apply or Esc to clear |
| `f` | Toggle the full function body when available |
| Page Up / Page Down | Scroll the preview |
| ← / → | Pan across long lines |
| Home / End | Jump to the start or end of the active pane |
| `q` or Ctrl+C | Quit |

The viewer requires an interactive terminal. Use it separately from
`--summary`, `--open`, `--serve` and HTML output paths.

## GitHub Action

Save this workflow as `.github/workflows/pr-change-overview.yml` in your repository.

```yaml
name: PR change overview

on: pull_request

permissions:
  contents: read

jobs:
  overview:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 0
          persist-credentials: false
      - uses: m42e/gh-pr-overview@main
```

The action reads the base and head commits from the pull request event.
Full history lets Git find their merge base. The action sets up Node.js 24
and installs its own dependencies. For a fixed version, replace `main`
with a reviewed commit SHA.

## Development

See the [development guide](./docs/development.md) for local setup, preview
commands, and the source layout.

## License

[MIT](./LICENSE) © 2026 Matthias Bilger.
