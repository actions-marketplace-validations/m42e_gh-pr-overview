use anyhow::{Context, Result, bail, ensure};
use std::{env, ffi::OsString, fs, path::PathBuf, process::Command};
use tempfile::TempDir;

#[derive(Default)]
pub struct Repo {
    cwd: PathBuf,
    scratch: Option<TempDir>,
    vars: Vec<(&'static str, OsString)>,
    remove: Vec<String>,
}
impl Repo {
    fn run(&self, cmd: &str, args: &[&str]) -> Result<Vec<u8>> {
        let mut c = Command::new(cmd);
        for v in &self.remove {
            c.env_remove(v);
        }
        let output = c
            .current_dir(&self.cwd)
            .envs(self.vars.iter().cloned())
            .args(args)
            .output()
            .with_context(|| format!("Running {cmd}"))?;
        ensure!(
            output.status.success(),
            "{cmd} {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output.stdout)
    }
    pub fn bytes(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.run("git", args)
    }
    pub fn git(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.bytes(args)?)?.trim_end().into())
    }
    fn commit(&self, s: &str) -> Result<String> {
        let s = if s.is_empty() { "HEAD" } else { s };
        self.git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{s}^{{commit}}"),
        ])
    }
    fn local(&mut self, scope: &str) -> Result<(String, String)> {
        let paths = self.git(&["rev-parse", "--git-path", "objects", "--git-path", "index"])?;
        let (objects, index) = paths.split_once('\n').context("Missing Git index")?;
        let dir = crate::private_dir("pr-overview-git-")?;
        let copy = dir.path().join("index");
        let index = self.cwd.join(index);
        if index.try_exists()? {
            fs::copy(&index, &copy)?;
            // Keep the original mtime for Git's racy-clean checks.
            fs::File::options()
                .write(true)
                .open(&copy)?
                .set_modified(index.metadata()?.modified()?)?;
        }
        let scratch = dir.path().join("objects");
        fs::create_dir(&scratch)?;
        let mut alt = self.cwd.join(objects).into_os_string();
        if let Some(paths) = env::var_os("GIT_ALTERNATE_OBJECT_DIRECTORIES") {
            alt.push(if cfg!(windows) { ";" } else { ":" });
            alt.push(paths);
        }
        self.vars = vec![
            ("GIT_INDEX_FILE", copy.into()),
            ("GIT_OBJECT_DIRECTORY", scratch.into()),
            ("GIT_ALTERNATE_OBJECT_DIRECTORIES", alt),
        ];
        self.scratch = Some(dir);
        if scope != "local" {
            ensure!(
                self.bytes(&["ls-files", "--unmerged", "--", ":/"])?
                    .is_empty(),
                "The index has unresolved merge conflicts. Resolve them, or compare all local changes instead."
            )
        }
        let base = if scope == "unstaged" {
            self.git(&["write-tree"])?
        } else {
            self.git(&["rev-parse", "--verify", "--quiet", "HEAD^{tree}"])
                .or_else(|_| self.git(&["hash-object", "-w", "-t", "tree", "--stdin"]))?
        };
        if scope != "staged" {
            self.git(&["add", "--all", "--", ":/"])?;
        }
        Ok((base, self.git(&["write-tree"])?))
    }
}
#[derive(Default)]
pub struct Target {
    pub repo: Repo,
    pub base: String,
    pub head: String,
    pub title: String,
    pub page: &'static str,
    pub filename: String,
    pub url: String,
    pub number: String,
    pub label: &'static str,
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn pull(t: &mut Target, input: &str) -> Result<()> {
    let re = regex::Regex::new(
        r"(?i)^https://([a-z0-9.-]+)/([a-z0-9_.-]+)/([a-z0-9_.-]+)/pull/([1-9][0-9]*)(?:/(?:files|commits|checks))?/?(?:[?#].*)?$",
    )?;
    let cap=re.captures(input).context("Expected an HTTPS GitHub pull request URL, such as https://github.com/owner/repo/pull/123.")?;
    let (_, [host, owner, name, num]) = cap.extract();
    ensure!(
        ![owner, name].iter().any(|x| matches!(*x, "." | "..")),
        "Invalid repository"
    );
    t.url = format!("https://{host}/{owner}/{name}");
    t.number = num.into();
    t.filename = format!("{owner}-{name}-pr-{num}.html").to_lowercase();
    let r = &mut t.repo;
    r.remove = r
        .git(&["rev-parse", "--local-env-vars"])?
        .lines()
        .map(String::from)
        .collect();
    r.vars = vec![
        ("GH_PROMPT_DISABLED", "1".into()),
        ("GIT_TERMINAL_PROMPT", "0".into()),
    ];
    let meta: serde_json::Value = serde_json::from_slice(&r.run(
        "gh",
        &[
            "api",
            "--hostname",
            host,
            &format!("repos/{owner}/{name}/pulls/{num}"),
            "--jq",
            "{title, base: .base.sha, head: .head.sha}",
        ],
    )?)?;
    let get = |key: &str| meta[key].as_str().context("Missing pull request metadata");
    t.title = format!("{owner}/{name}#{num} — {}", get("title")?);
    let (base, head) = (get("base")?, get("head")?);
    ensure!(oid(base) && oid(head), "Expected full commit IDs");
    let dir = crate::private_dir("pr-overview-git-")?;
    r.cwd = dir.path().into();
    r.scratch = Some(dir);
    r.git(&["init", "--bare", "--quiet", "--template="])?;
    r.git(&["remote", "add", "origin", &format!("{}.git", t.url)])?;
    r.git(&["config", "credential.helper", ""])?;
    r.git(&[
        "config",
        "--add",
        "credential.helper",
        "!gh auth git-credential",
    ])?;
    let fetch = |filter| {
        let mut args = vec!["fetch", "--quiet", "--no-tags", "--no-recurse-submodules"];
        if filter {
            args.push("--filter=blob:none")
        }
        args.extend(["origin", base, head]);
        r.git(&args)
    };
    fetch(true).or_else(|_| fetch(false))?;
    t.base = r.git(&["merge-base", base, head])?;
    t.head = head.into();
    Ok(())
}
pub fn target(input: Option<&str>, scope: Option<&str>, summary: bool) -> Result<Target> {
    let mut t = Target {
        page: "PR change overview",
        ..Default::default()
    };
    t.repo.cwd = env::current_dir()?;
    if let Some(s) = input.filter(|s| s.contains("://")) {
        pull(&mut t, s)?;
        return Ok(t);
    }
    let r = &t.repo;
    if summary && scope.is_none() {
        let base = env::var("BASE_SHA")?;
        let head = env::var("HEAD_SHA")?;
        ensure!(
            oid(&base) && oid(&head),
            "BASE_SHA and HEAD_SHA must be full Git commit hashes."
        );
        t.base = r.git(&["merge-base", &base, &head])?;
        t.head = head;
        if let (Ok(server), Ok(repo)) =
            (env::var("GITHUB_SERVER_URL"), env::var("GITHUB_REPOSITORY"))
        {
            t.url = format!("{server}/{repo}");
        }
        t.number = env::var("PR_NUMBER").unwrap_or_default();
        return Ok(t);
    }
    let root = PathBuf::from(
        r.git(&["rev-parse", "--show-toplevel"])
            .context("Local changes and revisions need a Git working tree")?,
    );
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let slug = regex::Regex::new("[^a-z0-9_.-]+")?
        .replace_all(&name.to_lowercase(), "-")
        .trim_start_matches(['.', '-'])
        .to_owned();
    let slug = if slug.is_empty() { "repository" } else { &slug };
    if let Some(s) = input {
        t.page = "Commit change overview";
        let short = |id: &str| r.git(&["rev-parse", "--short", id]);
        let base;
        if let Ok(head) = r.commit(s) {
            base = r.commit(&format!("{head}^1")).with_context(|| {
                format!("{s} is a root commit and has no parent to compare with.")
            })?;
            let id = short(&head)?;
            t.filename = format!("{slug}-{id}.html");
            t.title = format!(
                "{name} — {s} ({id}) {}",
                r.git(&["log", "-1", "--format=%s", &head])?
            );
            t.head = head;
        } else if let Some((a, b)) = s.split_once("...").or_else(|| s.split_once("..")) {
            base = r.commit(a)?;
            t.head = r.commit(b)?;
            let (a, b) = (short(&base)?, short(&t.head)?);
            t.filename = format!("{slug}-{a}-{b}.html");
            t.title = format!("{name} — {s} ({a}..{b})");
        } else {
            bail!("Not a pull request URL or Git revision: {s}")
        }
        t.base = r.git(&["merge-base", &base, &t.head])?;
    } else {
        let scope = scope.unwrap_or("local");
        t.page = "Local change overview";
        t.label = match scope {
            "staged" => "Staged changes",
            "unstaged" => "Unstaged changes",
            _ => "Uncommitted changes",
        };
        let branch = r
            .git(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .or_else(|_| r.git(&["rev-parse", "--short", "HEAD"]))
            .unwrap_or_default();
        t.title = format!("{name} ({branch}) — {}", t.label);
        t.filename = format!("{slug}-{scope}-changes.html");
        (t.base, t.head) = t.repo.local(scope)?;
    }
    Ok(t)
}
