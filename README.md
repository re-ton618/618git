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
  reopens the last. `618git <folder>` opens that one. The entry form also
  clones one from its URL into a folder, showing Git's progress as it
  goes (it can be stopped), and makes a repository of a folder that is
  none yet.
- **Changes.** Lists every file that differs from the last commit with how
  it changed (`A` `M` `D` `R` `!`). A file's mark stages or unstages all
  of it (partly staged files show it); the title's mark does all of them.
  Discarding a change asks again in place.
- **Diff.** A file has two changes, and each is a diff of its own: what is
  not staged yet, and what is. A file with both has the choice of two in
  the content's header. A hunk's header stages the hunk (or unstages it)
  by the cell where its line numbers would be; a changed line is picked by
  its numbers (Shift picks through to it), and the header's cell stages
  what is picked. A line's menu does both at once. Lines never wrap: a
  wide diff scrolls sideways under its line numbers. New, binary and
  conflicted files are staged whole.
- **Commit.** A summary, a description, and the row that commits what is
  staged to the branch (`Return` in the summary, or `Ctrl+Return`). The
  line over it names the last commit: `Amend` puts its message in the form
  and has the next commit take its place, `Undo` takes it back with its
  changes staged and its message in the form. Neither is offered for a
  commit a remote already has, nor for a merge: the app never forces a
  push.
- **History.** The commits behind what is checked out, read 300 at a time
  as the list is scrolled. An opened commit shows its message, the files it
  changed and each file's diff against its first parent.
- **Branches.** The branch cell opens the panel that lists local branches
  and the remotes' untracked ones, filters them, switches to one and makes a
  new one. A line's cells merge its branch into the one checked out, rename
  it and delete it. A branch with commits of its own is only deleted after
  the panel has asked, in Git's words; a remote's branch never is.
- **Merges.** A merge that stops in conflict (from the panel, or a pull)
  is said in a strip that stays, with the cell that gives it up. The
  commit form holds Git's message for it, and commits once every file in
  conflict has been settled and staged.
- **Stashes.** A tab of the sidebar: stash every change, untracked files
  too, under a name; an opened stash shows its files and diffs as a commit
  does, and is applied, popped or dropped (which asks again in place).
- **Remote.** One cell does the next step: publish the branch, pull what is
  behind, push what is ahead, else fetch. While the repository has no
  remote, it opens the panel that adds one.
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
own `git`. Two of them reach for a host on this machine that does not
answer (`127.0.0.1:9`, over HTTPS and SSH) to check that a clone fails in
Git's words instead of waiting; none needs the network.

## How it is built

| Module | Holds |
| --- | --- |
| `src/git.rs`, `src/git/` | The backend: running `git` and reading it back. Status, staging (`status`), diffs and the patches that stage a part of one (`diff`), the log, amending and undoing (`log`), branches and merges (`branch`), stashes (`stash`), cloning, `init` and remotes (`setup`). No UI. |
| `src/store.rs` | The app's state as signals, and everything the user can do. Each action runs its `git` off the UI thread, one at a time in the order asked; the controls wait until the repository has been read again after it. |
| `src/shell.rs`, `src/shell/` | The window: the app bar, the sidebar (Changes, History, Stashes), the content (the diff, the commit), the entry form, the panels (Branches, Remote, Settings). |
| `src/ui.rs`, `src/ui/` | The shared 618 controls: field, button, strip, progress strip, tooltip, menu, panel, dropdown, choice cell, check mark, icons, the scroll bar, and the scrolling of long lists (`row_scroll`). |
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
- A long list (the changes, the history, a commit's files, a diff) is a
  virtual list of rows all one height whose offset the app drives
  (`ui::RowScroll`): the wheel, the scroll keys while the pointer is over
  it, and its own bar. It never scrolls natively, so its rows are never
  blank.
- A list keeps three viewports of its rows made, so what a row holds is
  what the app weighs: a row is as few views as draw it, and the menu
  about a row is the list's one menu (`ui::RowMenu`), whose rows are made
  when it opens.
- A scroll bar is a block too: 6 points along the edge of what it scrolls,
  on the surface with its line, the thumb a square block as wide as it. It
  shows while its view scrolls or the pointer is on it, and fades half a
  second after. (The style doc's bar is 3 points with no track; this app's
  is the blockier one, on every list and scroll view alike.)
- Every `nsh_base` part is wrapped once in `src/ui/`; none is used as it
  comes.

Adding a theme is adding its file to `themes/` and its id to `BUNDLED` in
`src/theme.rs`; `cargo test` then checks that it gives every role a color
and that the fills that meet tell apart.
