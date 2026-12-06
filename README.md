# 618git

A Git client in the 618 style, written in Rust on **Native Shell (NSH) 0.8.1**:
the working tree's changes, a diff, a commit form, the history, branches and
the remote, in one dense window of blocks that meet edge to edge.

It runs the Git that is installed on the machine (as GitHub Desktop does),
so the user's config, hooks, credential helper, signing and LFS all apply,
and a repository is never left in a state the command line would not have
left it in. Git 2.31 or newer must be on `PATH`.

## What it does

- **Repositories.** Opens one by its path or from a folder dialog
  (`Ctrl+O`), from any folder inside it; remembers the ones opened and
  reopens the last. `618git <folder>` opens that one.
- **Changes.** Lists every file that differs from the last commit with how
  it changed (`A` `M` `D` `R` `!`), and shows the selected file's diff
  against the last commit, staged or not. A file's mark stages or unstages
  it (partly staged files show it); the title's mark does all of them.
  Discarding a change asks again in place.
- **Commit.** A summary, a description, and the row that commits what is
  staged to the branch (`Return` in the summary, or `Ctrl+Return`).
- **History.** The commits behind what is checked out, read 300 at a time
  as the list is scrolled. An opened commit shows its message, the files it
  changed and each file's diff against its first parent.
- **Branches.** The branch cell opens the panel that lists local branches
  and the remotes' untracked ones, filters them, switches to one and makes a
  new one.
- **Remote.** One cell does the next step: publish the branch, pull what is
  behind, push what is ahead, else fetch.
- **Themes.** 25 bundled, Dark first, switched live from Settings.

The window reads the repository again whenever it gets the focus back, after
everything it does, and on `F5`.

## Run it

```sh
cargo run                        # the desktop build, on this machine's backend
cargo run -- path/to/repository  # opening that repository
nsh run                          # the same root on NSH's development host
cargo test                       # the Git backend, the themes and the UI, headless
```

The tests make their repositories in temporary folders with the machine's
own `git`.

## How it is built

| Module | Holds |
| --- | --- |
| `src/git.rs`, `src/git/` | The backend: running `git` and reading it back. Status, staging, discarding, committing, diffs, the log, branches, the remote. No UI. |
| `src/store.rs` | The app's state as signals, and everything the user can do. Each action runs its `git` off the UI thread, one at a time in the order asked. |
| `src/shell.rs`, `src/shell/` | The window: the app bar, the sidebar (Changes, History), the content (the diff, the commit), the entry form, the panels. |
| `src/ui.rs`, `src/ui/` | The shared 618 controls: field, button, strip, tooltip, menu, panel, dropdown, check mark, icons, the scroll bar. |
| `src/theme.rs`, `src/theme/` | The color roles and the theme loader. |
| `themes/*.json` | One file per theme: a color for every role. |
| `assets/fonts/ibm-plex-mono/` | IBM Plex Mono, Regular to Bold (SIL OFL 1.1, `OFL.txt`). |

## The design language

The UI follows `docs/618-style.md` (the 618 style: everything is a block,
dividers are edges, nothing floats, every color is a theme role). Its rules
that matter most when changing this app:

- A color is a role (`theme::SURFACE`), never a literal. Git's own meanings
  have roles of their own: `ADDED`, `REMOVED`, `MODIFIED`.
- A size is a named constant at the top of the file that uses it.
- A control is the cell of its row: no border, background or corner of its
  own, and no gap to its neighbour. The row draws the line.
- A message is a strip in the stack; what cannot be undone asks again in
  place. No dialogs, no toasts.
- Every `nsh_base` part is wrapped once in `src/ui/`; none is used as it
  comes.

Adding a theme is adding its file to `themes/` and its id to `BUNDLED` in
`src/theme.rs`; `cargo test` then checks that it gives every role a color
and that the fills that meet tell apart.
