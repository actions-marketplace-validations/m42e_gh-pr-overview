mod diff;
mod git;
mod parse;
mod report;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
};

const HELP: &str = "Usage: gh pr-overview <pull-request-url> [output.html]
       gh pr-overview <commit> | <base>..<head> [output.html]
       gh pr-overview [--local | --staged | --unstaged] [output.html]
       gh-pr-overview <pull-request-url> [output.html]
       gh pr-overview --summary [--local | --staged | --unstaged]

Default: show uncommitted changes. A commit compares with its first parent.
  --local       Staged, unstaged and untracked changes against HEAD
  --staged      Index against HEAD
  --unstaged    Working tree and untracked files against index
  --open        Open report or serve a link over SSH
  --serve       Serve report over loopback until interrupted
  --summary     Markdown for GitHub Actions (BASE_SHA, HEAD_SHA)
  --plugin PATH Load a trusted JavaScript plugin (requires Node.js 22+)
  --languages   List embedded grammars by compressed size
  --version     Print version and Rust build target
  --licenses    Print bundled grammar package notices";

fn private_dir(prefix: &str) -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix(prefix).tempdir()
}

fn compat_files() -> Result<std::collections::BTreeMap<String, String>> {
    Ok(serde_json::from_reader(GzDecoder::new(
        &include_bytes!(concat!(env!("OUT_DIR"), "/compat.gz"))[..],
    ))?)
}
fn plugins(args: &[String], summary: bool) -> Result<()> {
    let tmp = private_dir("pr-overview-plugins-")?;
    let write = |path: &str, b: &[u8]| -> Result<()> {
        let path = tmp.path().join(path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b)?;
        Ok(())
    };
    for (path, b) in compat_files()? {
        write(&path, &STANDARD.decode(b)?)?;
    }
    for g in parse::GRAMMARS {
        let mut buf = vec![];
        GzDecoder::new(g.bytes).read_to_end(&mut buf)?;
        write(g.path, &buf)?;
        if !g.query.is_empty() {
            write(
                &format!("node_modules/tree-sitter-wasm/out/{}/tags.scm", g.name),
                g.query.as_bytes(),
            )?;
        }
    }
    let entry = if summary {
        "change-overview.mjs"
    } else {
        "preview.mjs"
    };
    if !summary {
        write(entry,b"import {runPreview} from './src/cli/preview.mjs'; await runPreview({overwrite:true});")?;
    }
    let status = Command::new("node")
        .arg(tmp.path().join(entry))
        .args(args.iter().filter(|a| *a != "--summary"))
        .status()
        .context("--plugin requires Node.js 22 or newer")?;
    ensure!(status.success(), "Plugin command failed");
    Ok(())
}
fn serve(html: &str, open: bool) -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let mut token = [0; 16];
    getrandom::fill(&mut token).map_err(|e| anyhow::anyhow!("{e}"))?;
    let route = format!("/{0:032x}/report.html", u128::from_be_bytes(token));
    let url = format!("http://{}{route}", server.local_addr()?);
    eprintln!("Preview URL (Ctrl+C to stop): {url}");
    if open
        && env::var_os("VSCODE_IPC_HOOK_CLI").is_some()
        && let Some(browser) = env::var_os("BROWSER")
    {
        let path = Path::new(&browser);
        if path.is_absolute() && path.ends_with("browser.sh") {
            let _ = Command::new(path).arg(url).spawn();
        }
    }
    for connection in server.incoming() {
        let mut stream = connection?;
        let timeout = Some(std::time::Duration::from_secs(5));
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        let mut line = String::new();
        if BufReader::new((&stream).take(8192))
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or("");
        if !matches!(method, "HEAD" | "GET") || parts.next() != Some(&route) {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
            continue;
        }
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            html.len()
        );
        if method == "GET" {
            let _ = stream.write_all(html.as_bytes());
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut scope = None;
    let (mut open, mut serve_link, mut summary) = (false, false, false);
    let mut pos = vec![];
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-V" | "--version" => {
                println!(
                    "gh-pr-overview {} ({})",
                    env!("CARGO_PKG_VERSION"),
                    env!("OVERVIEW_TARGET")
                );
                return Ok(());
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "--languages" => {
                let mut all = parse::GRAMMARS.iter().collect::<Vec<_>>();
                all.sort_by_key(|g| std::cmp::Reverse(g.bytes.len() + g.query.len()));
                let mut stdout = std::io::stdout().lock();
                for g in all {
                    if writeln!(
                        stdout,
                        "{:>8}  {:<22} {}",
                        g.bytes.len() + g.query.len(),
                        g.name,
                        g.kind
                    )
                    .is_err()
                    {
                        break;
                    }
                }
                return Ok(());
            }
            "--licenses" => {
                for (path, b) in compat_files()? {
                    if path.to_lowercase().contains("license")
                        || path.to_lowercase().contains("notice")
                    {
                        println!("{path}\n{}", String::from_utf8_lossy(&STANDARD.decode(b)?))
                    }
                }
                return Ok(());
            }
            "--open" => open = true,
            "--serve" => serve_link = true,
            "--summary" => summary = true,
            "--local" | "--staged" | "--unstaged" => ensure!(
                scope.replace(&arg[2..]).is_none(),
                "Use only one of --local, --staged, and --unstaged."
            ),
            "--" => {
                pos.extend(iter.map(String::as_str));
                break;
            }
            "--plugin" => {
                iter.next().context("--plugin requires a path")?;
            }
            s if s.starts_with("--plugin=") => {}
            s if s.starts_with('-') => bail!("Unknown option: {s}"),
            s => pos.push(s),
        }
    }
    if args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "--plugin" || a.starts_with("--plugin="))
    {
        return plugins(&args, summary);
    }
    ensure!(
        !(open && serve_link),
        "Use either --open or --serve, not both."
    );
    ensure!(
        !summary || (!open && !serve_link && pos.is_empty()),
        "{HELP}"
    );
    let input = if scope.is_none() && !pos.is_empty() {
        Some(pos.remove(0))
    } else {
        None
    };
    ensure!(pos.len() <= 1, "{HELP}");
    let has = |k| env::var_os(k).is_some_and(|s| !s.is_empty());
    if open
        && (env::var("TERM_PROGRAM").as_deref() == Ok("vscode")
            || has("VSCODE_IPC_HOOK_CLI")
            || has("SSH_TTY")
            || has("SSH_CONNECTION")
            || cfg!(target_os = "linux") && !has("DISPLAY") && !has("WAYLAND_DISPLAY"))
    {
        serve_link = true
    }
    let output = pos.first().map(std::path::absolute).transpose()?;
    if open
        && !serve_link
        && let Some(p) = &output
    {
        ensure!(
            matches!(
                p.extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
                    .as_str(),
                "html" | "htm"
            ),
            "--open requires an output file ending in .html or .htm."
        )
    }
    let target = git::target(input, scope, summary)?;
    let files = diff::analyze(&target)?;
    let text = report::render(&target, &files, summary);
    drop(files);
    // Release temporary Git objects before entering a long-lived preview server.
    drop(target.repo);
    if summary {
        if let Some(path) = env::var_os("GITHUB_STEP_SUMMARY") {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?
                .write_all(text.as_bytes())?
        } else {
            print!("{text}")
        }
        return Ok(());
    }
    let tmp = if output.is_none() {
        Some(private_dir("pr-overview-report-")?)
    } else {
        None
    };
    let path: PathBuf =
        output.unwrap_or_else(|| tmp.as_ref().unwrap().path().join(&target.filename));
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("Invalid output path")?)?;
    file.write_all(text.as_bytes())?;
    file.persist(&path)?;
    if let Some(dir) = tmp {
        let _ = dir.keep();
    }
    println!("{}", path.display());
    if serve_link {
        return serve(&text, open);
    }
    if open {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("powershell.exe");
            c.env("PR_OVERVIEW_REPORT", &path).args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Process -FilePath $env:PR_OVERVIEW_REPORT -ErrorAction Stop",
            ]);
            c
        } else {
            let mut c = Command::new(if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            });
            c.arg(path);
            c
        };
        ensure!(
            cmd.status()?.success(),
            "Could not open the saved report.\nTry --serve."
        )
    }
    Ok(())
}
