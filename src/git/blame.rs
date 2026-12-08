//! Blame: who last changed each line of a file, and in which commit.

use std::{collections::HashMap, sync::Arc};

use super::{
    Repo, Result,
    diff::{MOST_LINES, shown},
    run,
};

/// How far into what Git wrote a NUL is looked for, as Git does to tell a
/// binary.
const BINARY_PROBE: usize = 8000;

/// Which lines are blamed: a file's, as a commit has it or as the working
/// tree does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlameOf {
    /// The commit that has the file; `None` for the working tree's.
    pub rev: Option<String>,
    /// Where the file is in the history.
    pub path: String,
    /// Where the working tree has it, for a file renamed and not committed
    /// yet: Git does not follow such a rename itself, so the lines there
    /// are the ones blamed, in `path`'s history.
    pub renamed_to: Option<String>,
}

impl BlameOf {
    /// The file at `path` as the working tree has it.
    pub(crate) fn working_tree(path: &str) -> Self {
        Self {
            rev: None,
            path: path.to_owned(),
            renamed_to: None,
        }
    }

    /// The file at `path` as the commit `rev` has it.
    pub(crate) fn at(rev: &str, path: &str) -> Self {
        Self {
            rev: Some(rev.to_owned()),
            path: path.to_owned(),
            renamed_to: None,
        }
    }
}

/// A commit some line was last changed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlameCommit {
    pub id: String,
    pub author: String,
    /// When it was authored, in seconds since the Unix epoch.
    pub time: i64,
    pub summary: String,
}

impl BlameCommit {
    /// Git's all-zero id: the line is not committed yet.
    pub(crate) fn uncommitted(&self) -> bool {
        self.id.bytes().all(|byte| byte == b'0')
    }

    /// Its id as it is usually written: the first seven characters.
    pub(crate) fn short_id(&self) -> &str {
        super::short_id(&self.id)
    }
}

/// A line of the file, and the commit that last changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlameLine {
    /// Where its commit is in [`Blame::commits`].
    pub commit: u32,
    /// Its number in the file.
    pub number: u32,
    /// The line as it is drawn (tabs as spaces).
    pub text: Arc<str>,
}

/// A file's lines, each with the commit that last changed it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Blame {
    pub lines: Vec<BlameLine>,
    /// Shared: a row that shows a line does not copy its commit.
    pub commits: Vec<Arc<BlameCommit>>,
    /// The file is not text: it has no lines to show.
    pub binary: bool,
    /// It was longer than [`MOST_LINES`]; these are its first lines.
    pub truncated: bool,
}

/// Whether `field` is a commit's id as Git writes it whole.
fn is_id(field: &str) -> bool {
    field.len() >= 40 && field.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Blame {
    /// `git blame --porcelain` read back: a header line (`<id> <old line>
    /// <line> [<count>]`), the commit's details the first time it is named
    /// (`author …`, `author-time …`, `summary …`), then the line itself
    /// after a tab.
    fn parse(output: &[u8]) -> Self {
        if output.iter().take(BINARY_PROBE).any(|&byte| byte == 0) {
            return Self {
                binary: true,
                ..Self::default()
            };
        }
        let text = String::from_utf8_lossy(output);
        let (mut lines, mut truncated) = (Vec::new(), false);
        let mut commits: Vec<BlameCommit> = Vec::new();
        let mut known: HashMap<&str, u32> = HashMap::new();
        // The commit of the header read last, and the line's number.
        let mut current: Option<(u32, u32)> = None;
        for line in text.lines() {
            if let Some(content) = line.strip_prefix('\t') {
                let Some((commit, number)) = current.take() else {
                    continue;
                };
                if lines.len() == MOST_LINES {
                    truncated = true;
                    break;
                }
                lines.push(BlameLine {
                    commit,
                    number,
                    text: shown(content).into(),
                });
                continue;
            }
            let mut fields = line.split(' ');
            let first = fields.next().unwrap_or("");
            if is_id(first) {
                let number = fields.nth(1).and_then(|number| number.parse().ok());
                let Some(number) = number else { continue };
                let commit = *known.entry(first).or_insert_with(|| {
                    commits.push(BlameCommit {
                        id: first.to_owned(),
                        author: String::new(),
                        time: 0,
                        summary: String::new(),
                    });
                    // No more commits than lines, of which there are at
                    // most `MOST_LINES`.
                    (commits.len() - 1) as u32
                });
                current = Some((commit, number));
                continue;
            }
            let Some(commit) = current.and_then(|(commit, _)| commits.get_mut(commit as usize))
            else {
                continue;
            };
            if let Some(author) = line.strip_prefix("author ") {
                author.clone_into(&mut commit.author);
            } else if let Some(time) = line.strip_prefix("author-time ") {
                commit.time = time.trim().parse().unwrap_or(0);
            } else if let Some(summary) = line.strip_prefix("summary ") {
                summary.clone_into(&mut commit.summary);
            }
        }
        lines.shrink_to_fit();
        Self {
            lines,
            commits: commits.into_iter().map(Arc::new).collect(),
            binary: false,
            truncated,
        }
    }
}

impl Repo {
    /// Who last changed each line of the file `of` names.
    pub(crate) fn blame(&self, of: &BlameOf) -> Result<Blame> {
        let mut args = vec!["blame", "--porcelain"];
        if let Some(contents) = &of.renamed_to {
            args.extend(["--contents", contents]);
        }
        args.extend(of.rev.as_deref());
        args.extend(["--", &of.path]);
        run::git(self.root(), &args).map(|output| Blame::parse(&output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blame_reads_its_lines_and_their_commits() {
        let first = "1".repeat(40);
        let second = "2".repeat(40);
        let zero = "0".repeat(40);
        let output = [
            format!("{first} 1 1 1"),
            "author Ada".to_owned(),
            "author-mail <ada@example.com>".to_owned(),
            "author-time 1700000000".to_owned(),
            "summary First".to_owned(),
            "filename a.rs".to_owned(),
            "\tfn main() {".to_owned(),
            format!("{second} 2 2 1"),
            "author Grace".to_owned(),
            "author-time 1700000100".to_owned(),
            "summary Second".to_owned(),
            "previous 1111 a.rs".to_owned(),
            "filename a.rs".to_owned(),
            "\t\tbody();".to_owned(),
            format!("{first} 3 3 1"),
            "filename a.rs".to_owned(),
            "\t}".to_owned(),
            format!("{zero} 4 4 1"),
            "author Not Committed Yet".to_owned(),
            "author-time 1700000200".to_owned(),
            "summary Version of a.rs from a.rs".to_owned(),
            "filename a.rs".to_owned(),
            "\t// new".to_owned(),
        ]
        .join("\n");
        let blame = Blame::parse(output.as_bytes());
        let lines: Vec<(u32, u32, &str)> = blame
            .lines
            .iter()
            .map(|line| (line.commit, line.number, &*line.text))
            .collect();
        assert_eq!(
            lines,
            [
                (0, 1, "fn main() {"),
                (1, 2, "    body();"),
                (0, 3, "}"),
                (2, 4, "// new"),
            ]
        );
        assert_eq!(blame.commits.len(), 3);
        assert_eq!(blame.commits[0].author, "Ada");
        assert_eq!(blame.commits[0].time, 1_700_000_000);
        assert_eq!(blame.commits[1].summary, "Second");
        assert_eq!(blame.commits[0].short_id(), "1111111");
        assert!(!blame.commits[0].uncommitted());
        assert!(blame.commits[2].uncommitted());
        assert!(!blame.binary && !blame.truncated);

        assert!(Blame::parse(b"x\0y").binary);
    }
}
