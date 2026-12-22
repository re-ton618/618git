<p align="center">
  <img src="assets/icon.png" width="112" height="112" alt="618git" />
</p>

<h1 align="center">618git</h1>

<p align="center">
  <strong>A native Git client that runs the Git you already have.</strong><br />
  <a href="https://the618.app/618git">the618.app/618git</a>
</p>

<p align="center">
  <a href="https://github.com/re-ton618/618git/releases/latest"><img src="https://img.shields.io/github/v/release/re-ton618/618git?include_prereleases&style=flat-square&logo=github&logoColor=white&label=Release&labelColor=17191c&color=d3eb6f" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Windows-10%2B-0078d4?style=flat-square&logo=windows&logoColor=white&labelColor=17191c" alt="Windows 10+" />
  <img src="https://img.shields.io/badge/Linux-x86_64-fcc624?style=flat-square&logo=linux&logoColor=black&labelColor=17191c" alt="Linux x86_64" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-d3eb6f?style=flat-square&labelColor=17191c" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/github/downloads/re-ton618/618git/total?style=flat-square&logo=github&logoColor=white&label=Downloads&labelColor=17191c&color=d3eb6f" alt="Downloads" />
  <img src="https://img.shields.io/badge/NSH-0.10.1-6366f1?style=flat-square&labelColor=17191c" alt="Native Shell 0.10.1" />
  <a href="https://ko-fi.com/theton618"><img src="https://img.shields.io/badge/Ko--fi-Support%20me-ff5e5b?style=flat-square&logo=kofi&logoColor=white&labelColor=17191c" alt="Ko-fi: support me" /></a>
</p>

<p align="center">
  <img src="assets/screenshots/main.png" width="900" alt="618git's main window: the Changes tab with staged files, the diff of the selected file and the commit form" />
</p>

---

## Platforms

| Platform | Minimum | Install |
| --- | --- | --- |
| Windows | 10 1809+, x86_64 | Installer `.exe` or portable `.zip` from [Releases](https://github.com/re-ton618/618git/releases/latest) |
| Linux | x86_64, GTK 4.14+ | `.deb`, `.rpm`, `.tar.gz`, or AUR — see [Install](#install) |
| macOS | Source only | `cargo run` — no release yet |

## Why 618git

- **It is your Git.** 618git runs the `git` installed on your machine, as
  GitHub Desktop does. Your config, hooks, credential helper, signing and
  LFS all apply, and a repository is never left in a state the command line
  would not have left it in.
- **It is native.** Rust on [Native Shell](https://nsh.dev) (NSH), with no
  browser inside. Every `git` runs off the UI thread, and long lists (a
  history of thousands of commits, a diff of thousands of lines) only draw
  the rows on screen.
- **It is careful.** It never forces a push. It will not amend or undo a
  commit a remote already has. Whatever cannot be undone asks again, in
  place, before it happens.
- **It stays out of the way.** One window: messages are strips in the
  sidebar, and every control is where the thing it acts on is. The one
  prompt is for a new version, once, and you choose what happens to it.

## What it does

### Changes and staging

- Every file that differs from the last commit, with how it changed (`A`
  `M` `D` `R` `!`).
- Stage or unstage a whole file, one hunk, or just the lines you pick
  (Shift picks a range).
- A file with both staged and unstaged changes shows each as its own diff.
- In a line edited in place, the words that changed are highlighted.
- Long lines never wrap: a wide diff scrolls sideways under its line
  numbers.
- Discard a file's changes, after it has asked again.

### Commit

- A summary, a description, and one row that commits what is staged.
- **Amend** the last commit, or **Undo** it and get its changes back
  staged, with its message in the form. Neither is offered once the commit
  is pushed, nor for a merge.

### History

- The commits behind what is checked out, beside their **graph**, read 300
  at a time as you scroll.
- Open a commit to see its message, its files and each file's diff.
- **Search** by words in the message, author, date, path or branch ([the
  terms](#searching-the-history)).
- **Blame**: the `Diff` / `Blame` switch over a file shows who last changed
  each line, in which commit and when. A press on a line opens that commit.
- **File history**: a file's menu lists the commits that changed it.
- **Revert** a commit, or **cherry-pick** one from another branch.
- **Tag** a commit, and push its tags.

### Branches

- Switch, create, rename, merge and delete from one filterable panel.
- A branch with commits of its own is only deleted after the panel has
  asked, in Git's words. A remote's branch never is.

### Conflicts

- A merge, rebase, cherry-pick, revert or `git am` that stops in conflict
  shows a strip that stays, whether it was begun in the app, by a pull, or
  on the command line.
- The strip counts the files still in conflict and has **Continue**,
  **Skip** and **Abort**. Skip and Abort lose what you settled, so both ask
  again first.
- A merge is concluded by its commit: the form already holds Git's message
  for it.

### Stashes

- Stash every change, untracked files too, under a name.
- An opened stash shows its files and diffs as a commit does. Apply it,
  pop it, or drop it.

### Remotes

- **Clone** from a URL with Git's progress shown (it can be stopped), or
  make a repository of a folder that is none yet.
- One cell does the next step: publish the branch, pull what is behind,
  push what is ahead, else fetch.

### Themes

- 26 bundled, Dark Modern (618player's default) first, switched live from
  Settings.

### Updates

- 618git checks for a newer version when it starts and every hour after.
  Settings › **Check** changes that to 6, 12 or 24 hours, or turns it off;
  **Check now** asks at once.
- A new version is offered with what changed in it: **Ignore** it,
  **Restart later** (it installs when you quit), or **Install now**. A
  restart waits for a running Git command to finish.
- Updates download in the background and install when you quit. With
  Settings › **Install** on **When asked**, nothing downloads before you
  choose.
- Every update is checked against 618git's signing key. The `.deb`, `.rpm`
  and AUR packages belong to your package manager: there, 618git tells you
  of a new version and opens its download.

## Install

Every release has the builds for Windows and Linux on
[its page](https://github.com/re-ton618/618git/releases/latest). 618git runs
the Git on your machine, so **Git 2.31** or newer has to be on `PATH` (on
Windows, [Git for Windows](https://git-scm.com/download/win)).

### Windows (10 1809+, 64-bit)

- **`618git-setup.exe`** installs for your user, with no admin needed, and
  adds a Start menu entry.
- **`618git-<version>-windows-x86_64.zip`** is portable: unzip it anywhere
  you can write to and run `618git.exe`.

### Linux (x86_64, GTK 4.14 or newer)

- **`.deb`** for Debian and Ubuntu 24.04+: `sudo apt install ./618git-*.deb`
- **`.rpm`** for Fedora and openSUSE: `sudo dnf install ./618git-*.rpm`
- **`.tar.gz`** is portable, for any distribution: `tar -xzf 618git-*.tar.gz`
  and run `618git/618git`. The `.tar.xz` holds the same and is smaller:
  `tar -xf 618git-*.tar.xz`.

There is also `packaging/aur/PKGBUILD` for `makepkg -si`.

Each file's SHA-256 is in the release's `SHA256SUMS.txt`, and
`gh attestation verify <file> --repo re-ton618/618git` checks that this
repository's Release workflow built it.

### Build it on Linux

You need:

- **Git 2.31** or newer on `PATH`
- **GTK 4**
- **Rust 1.97** or newer
- the **`nsh`** command, version 0.10.1 ([nsh.dev](https://nsh.dev))

```sh
git clone https://github.com/re-ton618/618git
cd 618git
sh scripts/install-linux.sh
```

That builds the release and installs it for your user, with no root needed:
the app goes to `~/.local/opt/618git`, `~/.local/bin/618git` links to it,
and it gets an entry and an icon in your app launcher.

Start it from the launcher, or from a terminal:

```sh
618git                      # reopens the repository you had open last
618git path/to/repository   # opens that one
```

It then [updates itself](#updates) to newer releases; to update to the
newest source, pull and run the script again. To **remove** it (your
settings are kept):

```sh
sh scripts/install-linux.sh --uninstall
```

### Other platforms

The same source also builds against NSH's macOS backend (`cargo run`), but
there is no installer for it yet.

## Using it

### Searching the history

Type in the field over the History list and press `Return`. Terms combine,
and letter case does not matter.

| Term | Finds |
| --- | --- |
| `fix crash` | commits whose message has both words, in any order |
| `"fix crash"` | commits whose message has that phrase |
| `author:ada` | commits by an author whose name or address has `ada` |
| `after:2026-01-01` `before:"2 weeks ago"` | commits in that time, in any form Git reads a date |
| `path:src/main.rs` | commits that changed that file or folder; one file is followed through its renames |
| `branch:origin/main` | that branch's commits, instead of what is checked out |

### Keyboard

| Key | Does |
| --- | --- |
| `Ctrl+O` | Open a repository |
| `Ctrl+1` `Ctrl+2` `Ctrl+3` | Changes, History, Stashes |
| `Return` in the summary, or `Ctrl+Return` | Commit |
| `F5` | Read the repository again |
| `↑` `↓` `PageUp` `PageDown` `Home` `End` | Scroll the list the pointer is over |

The window also reads the repository again whenever it gets the focus
back, and after everything it does.

### Good to know

- Conflicts are settled in your own editor; 618git shows which files are
  left, stages them, and moves the operation on.
- A rebase is continued, skipped or aborted here, but begun on the command
  line (or by a pull set to rebase).
- Tags are lightweight ones.
- New, binary and conflicted files are staged whole.

## Development

```sh
cargo run                        # the desktop build
cargo run -- path/to/repository  # opening that repository
nsh run                          # the same app on NSH's development host, with hot reload
cargo test                       # the Git backend, the themes and the UI, headless
```

The tests make their repositories in temporary folders with the machine's
own `git`, and none needs the network.

### Layout

| Module | Holds |
| --- | --- |
| `src/git.rs`, `src/git/` | The backend: running `git` and reading it back. No UI. |
| `src/store.rs` | The app's state, and everything the user can do. Each action runs its `git` off the UI thread; the controls wait until the repository has been read again after it. |
| `src/updates.rs` | The app's own updates: the check, its schedule, the download and the install. |
| `src/shell.rs`, `src/shell/` | The window: the app bar, the sidebar (Changes, History, Stashes), the content (diff, blame, commit), the entry form, the panels and the update prompt. |
| `src/ui.rs`, `src/ui/` | The shared controls, and the scrolling of long lists. |
| `src/theme.rs`, `themes/*.json` | The color roles, and one file per theme. |
| `assets/fonts/ibm-plex-mono/` | IBM Plex Mono (SIL OFL 1.1, `OFL.txt`). |
| `scripts/install-linux.sh` | Builds this checkout on Linux and installs it. |
| `.github/workflows/release.yml` | Builds and publishes a release when a version tag is pushed. |
| `scripts/sign-windows.ps1` | Signs the Windows build, when the release has a certificate. |

### Releasing

1. Set `"version"` in `nsh.json` (and `Cargo.toml`), and write what
   changed in `RELEASE_NOTES.txt`: it opens the release's page.
2. Commit, then `git tag v0.2.0 && git push origin main v0.2.0`.

The tag starts `.github/workflows/release.yml`, which builds the Windows
installer and zip and the Linux archives, `.deb` and `.rpm`, signs the
update manifest (`latest.json`) that installed apps check, and publishes
them. Run it by hand (Actions > Release > Run workflow) to try the build
without releasing: the files are attached to the run.

It needs the secret `NSH_UPDATE_KEY`: the `update.secret` of `nsh.json`'s
`"publicKey"` (`nsh keygen`). Installed apps only trust that key, so it must
not change.

Windows code signing is off until the repository has the secrets
`WINDOWS_CERTIFICATE` (the `.pfx`, base64) and
`WINDOWS_CERTIFICATE_PASSWORD`; the exe and the installer are then signed.

### The design rules

The UI follows the 618 style: everything is a block, dividers are edges,
nothing floats, and every color is a theme role. When changing it:

- A color is a role (`theme::SURFACE`), never a literal. Git's own meanings
  have roles too: `ADDED`, `REMOVED`, `MODIFIED`.
- A size is a named constant at the top of the file that uses it.
- A control is the cell of its row: no border, background or corner of its
  own, and no gap to its neighbour.
- A message is a strip; what cannot be undone asks again in place. No
  toasts, and no dialog but the update prompt (`ui::modal`).
- A long list is a virtual list of rows all one height, whose scrolling the
  app drives itself (`ui::RowScroll`), so its rows are never blank.
- Every `nsh_base` part is wrapped once in `src/ui/`; none is used as it
  comes.

To add a theme, add its file to `themes/` and its id to `BUNDLED` in
`src/theme.rs`. `cargo test` then checks that it gives every role a color
and that the fills that meet can be told apart.

## License

[GPL-3.0](LICENSE).
