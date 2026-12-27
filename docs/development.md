# Development

## Run locally

To run the Rust extension, install a current stable Rust toolchain, a C compiler,
Node.js 22 or newer, npm and Git. Node prepares the grammar assets at build time.
PR URLs also require an authenticated GitHub CLI.

```sh
npm ci --ignore-scripts
cargo build --release --locked
./target/release/gh-pr-overview --local
./target/release/gh-pr-overview --languages
```

The binary accepts the same preview targets as the JavaScript launcher.
Use `--summary` for Markdown and `--summary --staged` for a local summary.
For committed summaries set `BASE_SHA` and `HEAD_SHA` to full commit IDs.
If set, `GITHUB_STEP_SUMMARY` receives the output.

## Choose Tree-sitter languages

Run `npm run languages` and open the printed loopback URL. The picker starts
with the saved [languages.txt](../languages.txt) selection. It orders grammars
by their gzipped WASM and query bytes, largest first. The total excludes the
Rust code, Wasmtime and executable alignment.

| Preset | Included grammars |
| --- | --- |
| All | All 105, including 68 that check syntax without tracking entries |
| Tracked only | The core 11 plus 26 grammars with function or method queries |
| Core 11 | Bash, C++, JavaScript, Python, Rust, TSX, TypeScript, JSON, YAML, TOML and Markdown |
| None | File diffs only |

Choose a preset, adjust individual checkboxes, and click **Save selection**.
Stop the picker with Ctrl+C and run `npm run build:extension`. The selection
applies at build time. Files in omitted languages still have file-level diffs.
Commit `languages.txt` to apply the selection to future release builds.

For a one-off build, use a separate text file with one grammar ID per line.

```sh
printf 'rust\npython\n' > /tmp/overview-languages.txt
PR_OVERVIEW_LANGUAGES=/tmp/overview-languages.txt cargo build --release --locked
```

The JavaScript source launcher, npm API and composite GitHub Action keep using
their npm dependencies. They are independent of the Rust build selection.
Explicit `--plugin` calls in the binary use Node.js 22+ and extract the
selected grammars and compatibility code into a temporary directory.

## JavaScript development

### HTML preview from a PR URL

Install dependencies from this directory with Node.js 22 or newer, npm, Git,
and the GitHub CLI:

```sh
npm ci --ignore-scripts --legacy-peer-deps
```

To use the Rust binary through a local checkout, run `npm run build:extension`.
The checkout launcher looks for the matching binary in `dist/` on each invocation,
then falls back to the JavaScript implementation if that file is absent.
Rebuild after editing the Rust code or language selection. A plain `cargo build`
writes to `target/` and does not update `dist/`.

To install the local `gh` extension, run `gh extension install .` from a
checkout named `gh-pr-overview`. On Linux, if your checkout has a
different name, run the following from the checkout root. It links the whole
checkout, not the launcher file, and won't replace an existing link.

```sh
extension="$HOME/.local/share/gh-pr-overview"
mkdir -p "$HOME/.local/share" &&
  ln -sT "$(pwd -P)" "$extension" &&
  (cd "$extension" && gh extension install .)
```

If `gh pr-overview --help` already works, skip installation. Sign in with
`gh auth login` if needed. Keep the checkout and its symlink in place, and
run the command from any directory. Replace `PR_NUMBER` in the URL examples
with a pull request number from this repository.

```sh
gh pr-overview https://github.com/m42e/gh-pr-overview/pull/PR_NUMBER
```

The command saves `m42e-gh-pr-overview-pr-PR_NUMBER.html` in a private temporary
directory and prints its absolute path. Open that file in a browser. Without
the extension, run the following from the project directory.

```sh
npm run preview -- https://github.com/m42e/gh-pr-overview/pull/PR_NUMBER
```

Click a file or tracked entry name to highlight it in the tree
and show its patch in a popup or, on screens at least 1200 px wide, in a pane
beside the tree. An entry diff scrolls to its first highlighted line. It marks
the selected entry's changes with a blue edge and dims the surrounding lines.
The theme control beside the heading switches between light, system, and dark
appearance.
If a long patch would cut off that line, the preview starts at the entry's
change instead. The tree lists removed files and entries before additions
within the same folder or file.
Config entry highlights include changes to nested keys and array items within
the entry's source block. Full-file diffs are not dimmed.
Long entries stay on one line; scroll the tree sideways if they don't fit.
Files show a small file-type icon. When a PR touches more than one type, select
one or more types above the tree to show only those files. Aggregate counts
appear in the Markdown summary, not in the HTML preview.
No local checkout of the PR is needed.

To choose a different output file, pass its path after the URL. Both
`gh pr-overview` and `gh-pr-overview` replace an existing output file once the
new report is ready. A symlink at the output path is replaced in place.
`npm run preview` refuses to overwrite an existing file.

### Standalone command

After `npm ci --ignore-scripts`, run `./gh-pr-overview` directly from the
checkout, or use its absolute path from another working directory. To install
`gh-pr-overview` on your PATH, run these commands from the checkout:

```sh
npm pack
npm install --global --ignore-scripts --legacy-peer-deps ./gh-pr-overview-0.1.0.tgz
```

```sh
gh-pr-overview --staged
gh-pr-overview https://github.com/m42e/gh-pr-overview/pull/PR_NUMBER report.html
```

Local reports require Node.js and Git. PR URLs also require an authenticated
GitHub CLI. Installing the GitHub CLI extension is optional.

### HTML preview of uncommitted changes

Run one of these from anywhere inside a Git working tree to review changes
that aren't committed yet:

```sh
gh pr-overview             # same as --local
gh pr-overview --local     # staged, unstaged, and untracked changes vs. HEAD
gh pr-overview --staged    # staged changes vs. HEAD, like git diff --staged
gh pr-overview --unstaged  # unstaged and untracked changes vs. the index
```

Like `git status`, untracked files count as added unless Git ignores them.
`--staged` and `--unstaged` need an index without merge conflicts; `--local`
still works during a conflicted merge. Before the first commit, `HEAD` is
treated as empty. The report has no source links, and the default output is
saved in a private temporary directory with a name based on the repository and
scope, such as `gh-pr-overview-staged-changes.html`. To choose a different
path, pass it after one of the options, such as `gh pr-overview --local out.html`.

The comparison doesn't touch the repository. It uses a copy of the index and
writes snapshot objects to a temporary object store that is deleted afterward.
With `npm run preview -- --staged`, the working tree is the directory you ran
`npm` from, not the project directory.

### HTML preview of commits

Any argument that isn't a URL is resolved as a Git revision in the current
working tree:

```sh
gh pr-overview HEAD               # the last commit vs. its first parent
gh pr-overview my-branch          # a branch, tag, or (short) commit SHA
gh pr-overview main..my-branch    # a range, compared from the merge base like a PR
```

A root commit has no parent to compare with. The report has no source links,
and the default output name includes the short commit IDs, such as
`gh-pr-overview-1c0a069.html`.

### Open an HTML preview locally or over SSH

Each preview without an explicit output path gets its own private temporary
directory. The report stays there after the command exits. Remove it when
you're done. The HTML embeds source excerpts, so treat it like the original
code when sharing it.

```sh
gh pr-overview --local --open
gh pr-overview --local --serve
```

`--open` uses the default HTML handler in a desktop terminal. In VS Code, SSH,
or headless Linux, it serves the report on loopback and prints a URL to stderr.
If VS Code provides its remote browser launcher, the command uses it to open
the URL on the client. `--serve` always prints the URL without launching a
browser. Both flags also work with PR URLs and `npm run preview --`.

In VS Code, Ctrl/Cmd+click the URL or forward the port from the **Ports** view.
With SSH, forward the printed port to `127.0.0.1` on the remote host. If your
local port is different, change only the port in the URL; keep the full path.
Keep the URL private and press Ctrl+C to stop serving the report.

### Markdown summary from local commits or changes

With the dependencies installed and both commits available:

```sh
npm test
BASE_SHA="$(git rev-parse origin/main)" HEAD_SHA="$(git rev-parse HEAD)" npm run --silent overview
```

Set `GITHUB_SERVER_URL` and `GITHUB_REPOSITORY` to include commit permalinks in
the local output.

For uncommitted changes, pass `--local`, `--staged`, or `--unstaged` instead of
setting the commits, for example
`npm --prefix path/to/gh-pr-overview run --silent overview -- --staged`.

### Regenerate the README screenshots

After installing the project dependencies, install Playwright's Chromium once
and run the screenshot script:

```sh
npx playwright install chromium
npm run screenshot
```

The script compares commit
[`547bd31`](https://github.com/m42e/gh-pr-overview/commit/547bd31a1d58091064b1a0b1376ecea5bf7a918b)
with its first parent, opens the
`workflowStepPositions` diff, and updates `docs/overview-example.png` (light)
and `docs/overview-example-dark.png` (dark). The README follows the reader's theme.
Use `--output` to save a single light preview of another local commit with a parent:

```sh
npm run screenshot -- HEAD --output /tmp/overview.png
```

For another commit, the script opens the first available diff by default.
Pass `--entry 'path/to/file · entryName'` to select an entry or
`--entry 'path/to/file'` to select the full file diff.

## Source layout

- [rust](../rust) contains the Rust CLI, Git snapshots, parsing, diff attribution and reports.
- [build.rs](../build.rs) invokes [the grammar packer](../scripts/grammars.mjs) to embed selected assets and the shared viewer.
- [src/cli](../src/cli) handles command arguments, PR URLs, and report output.
- [src/analysis](../src/analysis) reads Git revisions and working-tree snapshots and attributes changes to tracked entries.
- [src/parsing](../src/parsing) loads Tree-sitter grammars and registers file plugins.
- [src/report](../src/report) renders Markdown summaries and standalone HTML previews.

## Build and release the GitHub CLI extension

With the [build dependencies](#run-locally) installed, run:

```sh
npm run build:extension
cargo test --release --locked
npm test
```

The build copies the Rust executable for the current platform to `dist/`.
To compare HTML against the JavaScript fixtures with all languages selected,
run `PR_OVERVIEW_PARITY_BINARY="$PWD/target/release/gh-pr-overview" npm test`.
The release workflow also tests the packaged binary with the saved language
selection, including the Node.js plugin path.

### Platform selection

The checkout launcher uses the OS and architecture of the running Node.js
process. For published installations, GitHub CLI selects the release file
using its own OS and architecture. The installed binary runs directly.
Use `gh pr-overview --version` to inspect its Rust target.

| System | Architecture | Rust target | Release filename |
| --- | --- | --- | --- |
| Linux | x64 | `x86_64-unknown-linux-gnu` | `gh-pr-overview-linux-amd64` |
| Linux | ARM64 | `aarch64-unknown-linux-gnu` | `gh-pr-overview-linux-arm64` |
| macOS | Intel | `x86_64-apple-darwin` | `gh-pr-overview-darwin-amd64` |
| macOS | Apple silicon | `aarch64-apple-darwin` | `gh-pr-overview-darwin-arm64` |
| Windows | x64 | `x86_64-pc-windows-msvc` | `gh-pr-overview-windows-amd64.exe` |
| Windows | ARM64 | `aarch64-pc-windows-msvc` | `gh-pr-overview-windows-arm64.exe` |

For cross-compilation, set `CARGO_BUILD_TARGET` to one of the listed targets
before running `npm run build:extension`. The target needs its Rust standard
library, C compiler and linker. The build uses that target to name the asset.

Run **Release GitHub CLI extension** manually in GitHub Actions to test all
six native builds and download the artifacts without publishing a release.
Each job checks that its target, release filename and local launcher agree.

To publish a release, push a new `vMAJOR.MINOR.PATCH` tag pointing to the
desired commit. The [release workflow](../.github/workflows/release-extension.yml)
builds and smoke-tests each platform before publishing all binaries as GitHub
Release assets. Their filenames match the platform suffixes expected by
`gh extension install`.

