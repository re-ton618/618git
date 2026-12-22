//! The history: the commits behind what is checked out, and what one of
//! them changed.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{ChangeKind, Error, Repo, Result, run};

/// How many commits the history asks for at a time.
pub(crate) const PAGE: usize = 300;

/// Between the fields of a commit, and between commits (`-z`): bytes no
/// name, address or summary holds.
const FIELD: char = '\u{1f}';
const FORMAT: &str = "--pretty=format:%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ad%x1f%s%x1f%D";
/// `%ad` in the user's own time zone, to the minute.
const DATE: &str = "--date=format-local:%Y-%m-%d %H:%M";

/// What narrows the history, as its search field says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LogFilter {
    /// `branch:` — the revisions listed instead of what is checked out.
    pub branches: Vec<String>,
    /// `author:` — a part of the author's name or address.
    pub authors: Vec<String>,
    /// `after:` and `before:` — dates as Git reads them; the last of each
    /// wins.
    pub after: Option<String>,
    pub before: Option<String>,
    /// `path:` — files or folders, from the root, as they are written.
    pub paths: Vec<String>,
    /// Everything else, a term each: a commit's message has them all.
    pub text: Vec<String>,
}

impl LogFilter {
    /// `query` read as search terms: `key:value` for a known key, else
    /// text. A `"` begins or ends a part in which spaces do not split.
    pub(crate) fn parse(query: &str) -> Self {
        let mut filter = Self::default();
        for token in tokens(query) {
            let term = token.split_once(':').filter(|(_, value)| !value.is_empty());
            let Some((key, value)) = term else {
                filter.text.push(token);
                continue;
            };
            let value = value.to_owned();
            match key.to_ascii_lowercase().as_str() {
                "branch" => filter.branches.push(value),
                "author" => filter.authors.push(value),
                "after" => filter.after = Some(value),
                "before" => filter.before = Some(value),
                "path" => filter.paths.push(value),
                _ => filter.text.push(token),
            }
        }
        filter
    }

    /// It asks for nothing: the history of what is checked out.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// It leaves commits out (anything but `branches` does): their parents
    /// may be missing from the list.
    pub(crate) fn narrows(&self) -> bool {
        !(self.authors.is_empty()
            && self.after.is_none()
            && self.before.is_none()
            && self.paths.is_empty()
            && self.text.is_empty())
    }

    /// What it keeps depends on the day it is asked (`after:"2 weeks ago"`).
    pub(crate) fn dated(&self) -> bool {
        self.after.is_some() || self.before.is_some()
    }

    /// One search term, quoted when its value has whitespace:
    /// `path:"a b.rs"`.
    pub(crate) fn term(key: &str, value: &str) -> String {
        if value.contains(char::is_whitespace) {
            format!("{key}:\"{value}\"")
        } else {
            format!("{key}:{value}")
        }
    }
}

/// The terms of a search: split on whitespace outside quotes, the quotes
/// dropped.
fn tokens(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let (mut token, mut quoted) = (String::new(), false);
    for letter in query.chars() {
        if letter == '"' {
            quoted = !quoted;
        } else if letter.is_whitespace() && !quoted {
            if !token.is_empty() {
                tokens.push(std::mem::take(&mut token));
            }
        } else {
            token.push(letter);
        }
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

/// A commit, as a line of the history shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// When it was authored: seconds since the Unix epoch, and written out
    /// in the user's time zone.
    pub time: i64,
    pub date: String,
    pub summary: String,
    /// The branches and tags on it.
    pub refs: Vec<String>,
    /// The tags among them.
    pub tags: Vec<String>,
}

impl Commit {
    /// Its id as it is usually written: the first seven characters.
    pub(crate) fn short_id(&self) -> &str {
        super::short_id(&self.id)
    }

    fn parse(record: &str) -> Option<Self> {
        let mut fields = record.trim_start_matches('\n').split(FIELD);
        let id = fields.next().filter(|id| !id.is_empty())?.to_owned();
        let parents = fields.next()?.split(' ').filter(|p| !p.is_empty());
        let parents = parents.map(str::to_owned).collect();
        let (author, email) = (fields.next()?.to_owned(), fields.next()?.to_owned());
        let time = fields.next()?.parse().unwrap_or(0);
        let (date, summary) = (fields.next()?.to_owned(), fields.next()?.to_owned());
        let mut tags = Vec::new();
        let refs = fields
            .next()
            .unwrap_or("")
            .split(", ")
            .filter_map(|name| {
                let name = name.strip_prefix("HEAD -> ").unwrap_or(name);
                let tag = name.strip_prefix("tag: ");
                if let Some(tag) = tag {
                    tags.push(tag.to_owned());
                }
                let name = tag.unwrap_or(name);
                (!name.is_empty() && name != "HEAD").then(|| name.to_owned())
            })
            .collect();
        Some(Self {
            id,
            parents,
            author,
            email,
            time,
            date,
            summary,
            refs,
            tags,
        })
    }
}

/// A file a commit changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitFile {
    pub path: String,
    /// Where a renamed file was.
    pub orig_path: Option<String>,
    pub kind: ChangeKind,
    /// The commit whose change it is, where that is not the one opened: a
    /// stash keeps the files Git did not track in a commit of their own.
    pub held_by: Option<String>,
}

/// A commit opened: the rest of its message and the files it changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitDetail {
    pub commit: Commit,
    /// Its message after the summary.
    pub body: String,
    pub files: Vec<CommitFile>,
}

/// The commit that is checked out: the one a new commit goes on, and the
/// one amending and undoing rewrite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LastCommit {
    pub id: String,
    /// The first line of its message, and the rest.
    pub summary: String,
    pub description: String,
    /// When it was authored, in seconds since the Unix epoch.
    pub time: i64,
    /// How many commits it follows: none for the first commit of a
    /// history, two or more for a merge.
    pub parents: usize,
    /// A remote's branch has it, as far as the last fetch knows: rewriting
    /// it here would leave the two histories apart.
    pub pushed: bool,
}

/// Who the next commit is by: Git's `user.name` and `user.email` where
/// the repository is, either one empty where it is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Identity {
    pub name: String,
    pub email: String,
}

impl Identity {
    /// The picture GitHub shows for the address, `size` pixels square, as
    /// GitHub Desktop asks for it: by the account's id (or login) for one
    /// of GitHub's private `noreply` addresses, by the address otherwise.
    /// `None` without an address.
    pub(crate) fn avatar_url(&self, size: u32) -> Option<String> {
        const AVATARS: &str = "https://avatars.githubusercontent.com";
        let email = self.email.trim();
        if email.is_empty() {
            return None;
        }
        let lower = email.to_ascii_lowercase();
        if let Some(user) = lower.strip_suffix("@users.noreply.github.com") {
            let url = match user.split_once('+') {
                Some((id, _)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("{AVATARS}/u/{id}?s={size}")
                }
                _ => format!("{AVATARS}/{}?s={size}", url_encoded(user)),
            };
            return Some(url);
        }
        Some(format!(
            "{AVATARS}/u/e?email={}&s={size}",
            url_encoded(email)
        ))
    }
}

/// `text` as one part of a URL: every byte but the unreserved ones
/// percent-encoded.
fn url_encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

impl LastCommit {
    /// Why it is not to be amended or undone, where it is not: both rewrite
    /// it, and the app never forces a push nor takes a merge apart.
    pub(crate) fn fixed(&self) -> Option<&'static str> {
        if self.parents > 1 {
            Some("merge commit")
        } else if self.pushed {
            Some("already pushed")
        } else {
            None
        }
    }
}

/// `git diff-tree --name-status -z` read back: a status, then its path, a
/// rename's or a copy's followed by the path it has now.
fn parse_files(output: &str) -> Vec<CommitFile> {
    let mut entries = output.split('\0').filter(|entry| !entry.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (entries.next(), entries.next()) {
        let letter = status.chars().next().unwrap_or('M');
        let kind = ChangeKind::of_letter(letter);
        let file = if matches!(letter, 'R' | 'C') {
            let Some(now) = entries.next() else { break };
            CommitFile {
                path: now.to_owned(),
                orig_path: (letter == 'R').then(|| path.to_owned()),
                kind,
                held_by: None,
            }
        } else {
            CommitFile {
                path: path.to_owned(),
                orig_path: None,
                kind,
                held_by: None,
            }
        };
        files.push(file);
    }
    files
}

impl Repo {
    /// Up to `limit` commits reachable from what is checked out (or from
    /// the filter's branches) that the filter keeps, after the first
    /// `skip`. Where it keeps them all, parents come after all their
    /// children, as the graph needs them; a search that leaves commits out
    /// has no graph, and is not made to wait for that order. A branch with
    /// no commit yet has none.
    pub(crate) fn log(&self, filter: &LogFilter, skip: usize, limit: usize) -> Result<Vec<Commit>> {
        let mut args: Vec<String> = vec![
            "log".to_owned(),
            "-z".to_owned(),
            FORMAT.to_owned(),
            DATE.to_owned(),
            format!("--skip={skip}"),
            format!("--max-count={limit}"),
        ];
        if !filter.narrows() {
            args.push("--topo-order".to_owned());
        }
        if !filter.authors.is_empty() || !filter.text.is_empty() {
            args.extend(["-i", "--fixed-strings", "--all-match"].map(str::to_owned));
        }
        args.extend(
            filter
                .authors
                .iter()
                .map(|author| format!("--author={author}")),
        );
        args.extend(filter.text.iter().map(|term| format!("--grep={term}")));
        args.extend(filter.after.iter().map(|after| format!("--since={after}")));
        args.extend(
            filter
                .before
                .iter()
                .map(|before| format!("--until={before}")),
        );
        // A single file is followed through its renames.
        if filter.paths.len() == 1 {
            args.push("--follow".to_owned());
        }
        args.push("--end-of-options".to_owned());
        args.extend(filter.branches.iter().cloned());
        args.push("--".to_owned());
        args.extend(filter.paths.iter().cloned());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run::run(self.root(), &args, None)?;
        if output.code != 0 {
            let unborn = output.stderr.contains("does not have any commits yet");
            return if unborn {
                Ok(Vec::new())
            } else {
                Err(run::failure(&output))
            };
        }
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(text.split('\0').filter_map(Commit::parse).collect())
    }

    /// What is checked out and what every branch and tag points at, as one
    /// number: while it stays the same, so does the history. A repository
    /// with no commit yet has nothing to number.
    pub(crate) fn refs(&self) -> Result<Option<u64>> {
        let output = run::run(self.root(), &["show-ref", "--head"], None)?;
        Ok((output.code == 0).then(|| {
            let mut hasher = DefaultHasher::new();
            output.stdout.hash(&mut hasher);
            hasher.finish()
        }))
    }

    /// The commit `id` names.
    pub(crate) fn commit_named(&self, id: &str) -> Result<Commit> {
        let output = run::text(self.root(), &["log", "-1", "-z", FORMAT, DATE, id, "--"])?;
        Commit::parse(output.trim_end_matches('\0'))
            .ok_or_else(|| Error::new(format!("There is no commit {id}.")))
    }

    /// Who commits here, by Git's config: the repository's own, else the
    /// user's.
    pub(crate) fn identity(&self) -> Result<Identity> {
        let read = |key: &str| -> Result<String> {
            let output = run::run(self.root(), &["config", "--get", key], None)?;
            // 1: it is not set.
            Ok(if output.code == 0 {
                String::from_utf8_lossy(&output.stdout).trim().to_owned()
            } else {
                String::new()
            })
        };
        Ok(Identity {
            name: read("user.name")?,
            email: read("user.email")?,
        })
    }

    /// The commit that is checked out, or `None` on a branch with no commit
    /// yet.
    pub(crate) fn last_commit(&self) -> Result<Option<LastCommit>> {
        let output = run::run(
            self.root(),
            &["log", "-1", "--format=%H%x1f%P%x1f%at%x1f%B"],
            None,
        )?;
        if output.code != 0 {
            let unborn = output.stderr.contains("does not have any commits yet");
            return if unborn {
                Ok(None)
            } else {
                Err(run::failure(&output))
            };
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut fields = text.splitn(4, FIELD);
        let (Some(id), Some(parents), Some(time), Some(message)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Ok(None);
        };
        let message = message.trim();
        let (summary, description) = message.split_once('\n').unwrap_or((message, ""));
        // Any remote's branch that holds it: the upstream's, or the one the
        // branch was made from.
        let on_remote = run::text(
            self.root(),
            &[
                "for-each-ref",
                "--count=1",
                "--contains",
                id,
                "--format=%(refname)",
                "refs/remotes",
            ],
        )?;
        Ok(Some(LastCommit {
            id: id.to_owned(),
            summary: summary.trim().to_owned(),
            description: description.trim().to_owned(),
            time: time.parse().unwrap_or(0),
            parents: parents.split(' ').filter(|id| !id.is_empty()).count(),
            pushed: !on_remote.trim().is_empty(),
        }))
    }

    /// Takes `last`, the commit checked out, back: the branch is where it
    /// was before it, and what it changed is staged again. The working tree
    /// is not touched. Refused when the branch has moved since `last` was
    /// read, and for a commit that is not to be rewritten
    /// ([`LastCommit::fixed`]).
    pub(crate) fn undo_commit(&self, last: &LastCommit) -> Result<()> {
        if let Some(why) = last.fixed() {
            return Err(Error::new(format!(
                "This commit is not undone here: {why}."
            )));
        }
        let head = run::text(self.root(), &["rev-parse", "--verify", "HEAD"])?;
        if head.trim() != last.id {
            return Err(Error::new(
                "The branch has moved since: there is another commit to undo now.",
            ));
        }
        if last.parents > 0 {
            return run::git(self.root(), &["reset", "--quiet", "--soft", "HEAD~1"]).map(drop);
        }
        // The first commit has none before it to go back to: its branch is
        // taken away instead, which leaves it as it was before the commit,
        // with everything still staged.
        let branch = run::text(self.root(), &["symbolic-ref", "--quiet", "HEAD"])
            .map_err(|_| Error::new("The first commit of a history is only undone on a branch."))?;
        run::git(self.root(), &["update-ref", "-d", branch.trim(), &last.id]).map(drop)
    }

    /// The rest of `commit`'s message and the files it changed, against its
    /// first parent (a merge shows what it brought into the branch).
    pub(crate) fn commit_detail(&self, commit: &Commit) -> Result<CommitDetail> {
        let body = run::text(
            self.root(),
            &["show", "--no-patch", "--format=%b", &commit.id],
        )?;
        let files = run::text(
            self.root(),
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-status",
                "-r",
                "-z",
                "--find-renames",
                "--root",
                "--diff-merges=first-parent",
                &commit.id,
            ],
        )?;
        Ok(CommitDetail {
            commit: commit.clone(),
            body: body.trim().to_owned(),
            files: parse_files(&files),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_identity_asks_github_for_its_picture_as_desktop_does() {
        let of = |email: &str| {
            Identity {
                name: String::new(),
                email: email.to_owned(),
            }
            .avatar_url(40)
        };
        assert_eq!(of(" "), None);
        assert_eq!(
            of("12345+ada@users.noreply.github.com").as_deref(),
            Some("https://avatars.githubusercontent.com/u/12345?s=40")
        );
        assert_eq!(
            of("Ada@users.noreply.github.com").as_deref(),
            Some("https://avatars.githubusercontent.com/ada?s=40")
        );
        assert_eq!(
            of("ada+git@example.com").as_deref(),
            Some("https://avatars.githubusercontent.com/u/e?email=ada%2Bgit%40example.com&s=40")
        );
    }

    #[test]
    fn a_log_record_reads_as_a_commit() {
        let record = [
            "3f0c1e2a9b8d7c6e5f4a3b2c1d0e9f8a7b6c5d4e",
            "aaaa bbbb",
            "Ada Lovelace",
            "ada@example.com",
            "1765000000",
            "2026-12-05 21:06",
            "feat: add the engine",
            "HEAD -> main, origin/main, tag: v0.1.0",
        ]
        .join("\u{1f}");
        let commit = Commit::parse(&record).unwrap();
        assert_eq!(commit.short_id(), "3f0c1e2");
        assert_eq!(commit.parents, ["aaaa", "bbbb"]);
        assert_eq!(commit.author, "Ada Lovelace");
        assert_eq!(commit.time, 1_765_000_000);
        assert_eq!(commit.summary, "feat: add the engine");
        assert_eq!(commit.refs, ["main", "origin/main", "v0.1.0"]);
        assert_eq!(commit.tags, ["v0.1.0"]);
        assert_eq!(Commit::parse(""), None);
    }

    #[test]
    fn a_search_reads_as_its_terms() {
        let filter = LogFilter::parse(
            r#"fix  author:"Ada L" after:2026-01-01 path:src/a.rs branch:origin/main "a crash" before:yesterday nope:x"#,
        );
        assert_eq!(filter.branches, ["origin/main"]);
        assert_eq!(filter.authors, ["Ada L"]);
        assert_eq!(filter.after.as_deref(), Some("2026-01-01"));
        assert_eq!(filter.before.as_deref(), Some("yesterday"));
        assert_eq!(filter.paths, ["src/a.rs"]);
        assert_eq!(filter.text, ["fix", "a crash", "nope:x"]);
        assert!(LogFilter::parse("").is_empty());
        assert!(LogFilter::parse("  ").is_empty());
        assert!(!LogFilter::parse("branch:x").narrows());
        assert!(LogFilter::parse("x").narrows());
        // A key with nothing after it is text.
        assert_eq!(LogFilter::parse("Author:").text, ["Author:"]);
        assert_eq!(LogFilter::term("path", "a b.rs"), r#"path:"a b.rs""#);
        assert_eq!(LogFilter::term("path", "a.rs"), "path:a.rs");
    }

    #[test]
    fn the_files_of_a_commit_read_with_their_renames() {
        let files =
            parse_files("M\0src/lib.rs\0R087\0old.rs\0new.rs\0A\0docs/a b.md\0D\0gone.rs\0");
        let named: Vec<(&str, Option<&str>, ChangeKind)> = files
            .iter()
            .map(|file| (file.path.as_str(), file.orig_path.as_deref(), file.kind))
            .collect();
        assert_eq!(
            named,
            [
                ("src/lib.rs", None, ChangeKind::Modified),
                ("new.rs", Some("old.rs"), ChangeKind::Renamed),
                ("docs/a b.md", None, ChangeKind::Added),
                ("gone.rs", None, ChangeKind::Deleted),
            ]
        );
    }
}
