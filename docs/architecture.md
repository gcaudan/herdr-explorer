# How it works

The plugin is one binary, `bin/herdr-explorer`, written in Rust with no crate beyond the standard library (`src/`).
`herdr-plugin.toml` runs the binary for every command, with a subcommand: `pane <id>` for the panes, `hook` for the
startup, the events and three actions, `peek` for the other two; `setup` adds the key bindings and links the skill
([Setup](installation.md#setup)). herdr resolves the relative path `bin/herdr-explorer`
from the plugin's folder (`bin\herdr-explorer.exe` on Windows). The manifest's `[[build]]` steps run
`scripts/fetch-bin` for `herdr plugin install` and `update` ([The binary](installation.md#the-binary)).

`herdr-explorer --version` (or `-V`) prints the version that `build.rs` embeds from the manifest. `build.rs` also embeds the commit built, when the
folder is a git checkout (`core::update::BUILD`, `v0.8.0 · 7807fc4`), shown at the foot of each pane's key help: a
development build keeps the version of the release it started from. A command line it
does not know prints the usage and exits with code 2. Each start of `hook`, `peek` or `pane` deletes the binaries
set aside next to it (`herdr-explorer.old-*`) by fetch-bin and dev-build; Windows keeps one that still
runs until a later start.

| Kind    | Id                               | Command                             | Placement            |
| ------- | -------------------------------- | ----------------------------------- | -------------------- |
| startup |                                  | `bin/herdr-explorer hook --restore` |                      |
| event   | `tab.created`                    | `bin/herdr-explorer hook`           |                      |
| event   | `tab.closed`, `workspace.closed` | `bin/herdr-explorer hook --closed`  |                      |
| event   | `pane.agent_status_changed`      | `bin/herdr-explorer hook --agent`   |                      |
| event   | `tab.focused`                    | `bin/herdr-explorer hook --focused` |                      |
| pane    | `tree`                           | `bin/herdr-explorer pane tree`      | split                |
| pane    | `preview`                        | `bin/herdr-explorer pane preview`   | split                |
| pane    | `search`                         | `bin/herdr-explorer pane search`    | tab                  |
| pane    | `scm`                            | `bin/herdr-explorer pane scm`       | tab                  |
| pane    | `diff`                           | `bin/herdr-explorer pane diff`      | split                |
| pane    | `edit`                           | `bin/herdr-explorer pane edit`      | tab                  |
| action  | `toggle`                         | `bin/herdr-explorer hook --toggle`  | tab context          |
| action  | `search`                         | `bin/herdr-explorer hook --search`  | tab context          |
| action  | `scm`                            | `bin/herdr-explorer hook --scm`     | tab context          |
| action  | `peek`                           | `bin/herdr-explorer peek --last`    | tab context          |
| action  | `open-link`                      | `bin/herdr-explorer peek --url`     | link handler `file`  |
| link    | `file`                           | `^file://` → `open-link`            | ctrl+click on a link |

In `src/`, `cli.rs` reads the subcommand; `hook.rs`, `peek.rs`, `launch.rs` (the launcher of the explorer and
preview, see [Launcher and self-restart](#launcher-and-self-restart)) and `edit.rs` are entries of their own, and each
pane has its folder: `explorer/`, `preview/`, `search/`, `scm/` and `changes/`. Shared modules are in `diff/` (the
diff collection, parser and layout that the Changes pane, the preview's Diff view and source control use), `core/`
(programs and state files, actions, terminal UI, the editing buffer, preview tabs, review notes, icons, updates,
regular expressions, paths), `render/` (syntax highlighting, Markdown, images, branch graph), `codec/` (inflate,
deflate, SHA-1, SHA-256, base64), `sys/` (the terminal, signals and file watching of each system), `unicode/` and
`json.rs`.

The modules form four layers, and an import only goes to the same layer or a lower one:

| Layer   | Modules                                                   | May import                          |
| ------- | --------------------------------------------------------- | ----------------------------------- |
| entries | `cli`, `hook`, `peek`, `launch`, `edit`, `main`, `lib`    | everything                          |
| panes   | `explorer`, `preview`, `search`, `scm`, `changes`         | shared and base, never another pane |
| shared  | `core`, `render`, `diff` (the diff library)               | shared and base                     |
| base    | `codec`, `unicode`, `json`, `sys`                         | base                                |

`tests/layers.rs` reads the `crate::…` paths of every file and fails on one that goes up a layer or across
panes; it has no exception. What two panes need goes down to `core/`.

The binary was ported from the plugin's JavaScript (0.8.0 and earlier): its state files, settings, screens and
messages are the same, which the tests check against fixtures recorded from it ([CONTRIBUTING.md](../CONTRIBUTING.md#tests)).

The binary talks to herdr through its CLI (`herdr pane …`, `herdr plugin pane open …`), whose JSON
answers it parses. It recognises the plugin's panes by their label (Explorer, Preview, Search, Source Control,
Changes, Editor), which the user can also give any pane: before closing one, or counting it as the plugin's, it checks
the state file each pane writes when it starts (`panes/<pane id>.json`), else its foreground process
(`exec::own_pane`). Each pane also reports a [pane token](#pane-token) for other plugins.
[CONTRIBUTING.md](../CONTRIBUTING.md#project-structure) gives the role of each source file, and
[SECURITY.md](../SECURITY.md) how git and the other programs are run.

## Placement

**Explorer** (`hook`, which exits at once when herdr is not found). When a tab is created, the hook skips the
tab unless `autoOpen` is on and the tab has a single pane that is not already an explorer. `--toggle` opens the
tab's explorer when it has none, and closes it, with its preview, when it has one. The hook and `--toggle` open no
explorer in a tab holding only the plugin's panes (the editor's).

1. The hook takes the top-left pane, or the top-right pane when docked on the right.
2. It opens the `tree` pane as a split to the right of that pane, without focus. The root is the
   workspace folder, or the pane's own folder.
3. It resizes the split right away to the saved width plus the 2-column border. The explorer then
   corrects any rounding itself, at 300 ms, 1 s and 2.5 s after starting, and again whenever the
   window size changes.
4. herdr only splits to the right or downwards, so when docked on the left, the hook swaps the
   explorer with the pane to move it left. When the tab still has a preview and a single terminal, the hook moves
   the preview out of the tab and back beside the terminal, at the same width, so that the explorer has a
   split of its own at the side of the tab (`settle_preview`).
5. It gives the focus back to the terminal. If the tab was created in the background, the display
   briefly switches to it, then returns to the tab you were viewing.

**Preview** (`actions::preview`). The first file opens the `preview` pane as a split to the right of
the terminal next to the explorer, giving `explorer | terminal | preview`.

**Side panes, tabs of their own and the editor**. The search opens in a tab of its own (`EXPLORER_ORIGIN`: the tab
it was opened from, recorded in `search-<tab id>.json`, `actions::hold_tab`), beside a preview of the result selected,
which keeps its share of the width (`searchShare`, the setting it keeps); the result opened goes to the origin's preview. The changes
pane opens on the right of the terminal, in place of the preview (`actions::side_pane`). Source control opens a review
in a tab of its own (`actions::scm`, `EXPLORER_REVIEW`: the tab reviewed), renamed `(SC <label>)`, and records it in
`review-<tab id>.json`; the `tab.focused` event leads from the tab reviewed to its review (`hook --focused`), and
the review's exit, whatever its cause, removes the record and closes the review's previews, so its tab. The selection there shows in
a preview on the right of source control (`beside`, which also tells it that `q` closes it; a commit as a `show`
request, `diff::show_args`; another line as a blank one), opened by the first selection and then by `Enter` only, which keeps its share of the width (`keep_share`,
`reviewShare` setting). The editor opens in a tab of its own, in the explorer's workspace, renamed `(Editor <label>)` and recorded in
`edit-<tab id>.json` as the search (`EXPLORER_ORIGIN`, `actions::hold_tab`); closing it closes the tab. `z` zooms the preview,
source control and the changes pane, which take the zoom off when they lose the focus (focus reports,
`actions::unzoom`): herdr's zoom belongs to the tab and follows the focus, so a zoom left on would show the agent alone
once the focus comes back to it, the explorer hidden. `--search` and `--scm` use the
explorer's saved root, else the focused terminal's folder, else the workspace folder, and pass the explorer's pane
(`EXPLORER_PANE`), so that the files they open go to that tab's preview.

The plugin finds "the terminal next to the explorer" by walking `herdr pane neighbor` up to 4 steps
on the docked side, then on the other side, and skips the plugin's own panes.

**Right-click**. herdr keeps right-clicks for its own menu unless a pane asks for them; the explorer
does so at startup (`herdr pane input <pane> --right-click pane`).

**Closing**. When the tab's terminal exits and only the explorer is left, it closes too, and the tab
with it. The tab's preview always closes with the explorer.

## Pane environment

Inputs reach a pane through `--env` variables of `herdr plugin pane open`:

| Variable | Read by | Meaning |
|---|---|---|
| `EXPLORER_ROOT` | explorer, preview, search, scm, diff | the pane's folder |
| `EXPLORER_TREE` | explorer | the tree root, when *Set as root* or a reveal moved it |
| `EXPLORER_BACK` | explorer | the root to go back to, while the tree shows a revealed folder outside it |
| `EXPLORER_REVEAL` | explorer | a folder to reveal once the tree is loaded (`peek <folder>` opening the explorer) |
| `EXPLORER_FILE` | preview, scm, diff, edit | the file to show, select or edit |
| `EXPLORER_LINE` | preview | the line to scroll to (1-based) |
| `EXPLORER_MARKS` | preview | the parts to highlight (JSON, see [Preview requests](#preview-requests)) |
| `EXPLORER_VIEW` | preview | `diff`: the file opens in the Diff view |
| `EXPLORER_KEEP` | preview | `1`: the file opens in a kept tab rather than the temporary one |
| `EXPLORER_TABS` | preview | the tabs to restore, `{ list, current }` (JSON), after a herdr restart or a self-restart |
| `EXPLORER_TAB` | preview | the tab id, which names its request file |
| `EXPLORER_SEEN` | preview, explorer | the last request handled, across a restart; on opening, the request file as it was, to take the requests made while the pane starts |
| `EXPLORER_SHOW` | preview | a commit, stash or tag of source control to show (JSON), also across a self-restart |
| `EXPLORER_REVIEW` | scm, preview | for source control, the tab reviewed; for a preview, `1` when it sits beside source control |
| `EXPLORER_ORIGIN` | search | the tab the search was opened from, whose preview gets the result opened |
| `EXPLORER_PANE` | search, scm, diff | the pane to act from (the diff's notes go to the terminal next to it) |
| `EXPLORER_HISTORY` | scm | a file whose history to show, in place of `EXPLORER_FILE` |
| `EXPLORER_MODE`, `EXPLORER_QUERY` | search | `files` or `content`, and the first query |
| `EXPLORER_EDITOR` | edit | the terminal editor command of the settings |

## Pane token

Each pane reports the token `herdr_explorer` to herdr once, when it starts (`herdr pane report-metadata`, source:
the plugin's id, `gcaudan.explorer`). Its value is the pane's entrypoint: `tree`, `preview`, `search`, `diff`,
`scm` or `edit`. Other plugins read it in the `tokens` of `herdr pane list`, `herdr pane get` and pane events, to
tell the explorer's panes without relying on their label, which a user can give any pane.

The token is a hint, not a proof: any other source can overwrite or clear it, and it does not outlive a herdr
restart (the restored panes report it again when they start). A pane open before an update to a version that
reports it, restarted on the new code, gets it only once opened again. The plugin itself does not read it.

The `paneToken` setting (**Settings → Pane token**, [configuration.md](configuration.md#settings)) turns it off: a
pane started then reports none, and the tokens already reported stay. The token's name and values are fixed, as
other plugins rely on them.

## Review notes

The notes of a tab are kept in `notes-<tab id>.json` in the state folder, written to a temporary file then renamed:
a list of `{ file, from, to, kind, text, t, anchor, stale }`, the file's real path (symbolic links resolved) and the
lines 1-based (0 for the whole file). `anchor` holds the text of the lines when the note was taken (up to 200 lines);
`notes::current`, called when the notes or the file are read again, looks for it in the file as it is (the nearest
place to the old one), moves the note there, or marks it `stale`, and saves the list when a note changed. The preview and the Changes pane add to it and watch it (`core::watch`: its folder watched, the file read again when its name changes there), so that
a note taken in one shows in the other. Sending (`notes::send`) finds the terminal next to the explorer as **Insert into terminal** does,
builds one line with the paths relative to that terminal's folder, types it with `herdr pane send-text` (no newline,
so nothing is submitted, and control characters are removed from the notes), then removes the notes sent. Copying
(`notes::copy`) puts them on the clipboard, one per line, and keeps them. The diff pane finds its tab with
`herdr pane get`.

## Theme

`ui::DARK` and `ui::LIGHT` hold the colours of each theme; `ui::use_theme` makes one current, and the modules that
work styles out once (syntax colours, Markdown, diff colours, scrollbars…) take it again. A pane
reads the `theme` setting at start (`ui::setting_theme`): on `auto`, the `background` file of the state folder, dark
without it. The pane then asks the terminal its background colour (OSC 11, `ESC ] 11 ; ? BEL`; herdr answers for
the outer terminal) when the setting is `auto`. `screen::Splitter` passes the answer (`ESC ] 11 ; rgb:rrrr/gggg/bbbb`) to the
pane's `reply`; a luminance above one half means light. The pane writes `background` when it changed, so that the next
panes open in the right theme at once, and, when its own theme differs, swaps it and redraws everything (its `theme`
handler, else `resize`). A terminal that does not answer leaves the theme as it was.

## Images

The preview asks the terminal, at start, whether it handles the Kitty graphics protocol (`a=q` query) and the size of
a cell in pixels (`CSI 16 t`); `screen::Splitter` passes the answers to a `reply` handler instead of reading them as keys.
herdr answers for the outer terminal. The `images` setting chooses: pixels when the terminal answered (`auto`, the
default: until the answer, or for 500 ms, an image is not drawn), half blocks (`blocks`), or pixels without waiting
(`pixels`); `p` overrides it in one pane, and each preview watches `settings.json` for a new value. The
explorer sends the same query, only to tell in its settings whether the terminal has the protocol. In pixels, the
image is decoded, scaled to the pane's size in pixels (box filter), sent once as zlib-compressed RGBA in 4096-byte
chunks (`a=t`, image id `0x4846`), then placed over blank rows (`a=p`, `C=1` so that the cursor stays); it is placed
again when its place changes, and deleted when another file shows, under the key help and at exit. In rendered
Markdown, each image gets an id of its own and blank rows tagged with it (`figure`); after each frame the images in
view are placed cut to their visible rows (source rectangle `x,y,w,h`, computed by `image::crop`), a placement is
removed when its image scrolls out, and an image is deleted when it leaves the rows (another file, the source or
Diff view, a resize, `p`). Without the
protocol, it is drawn with half blocks. WebP files go through `dwebp <absolute path> -o -`, whose PNG output is then
decoded like any PNG.

## Preview requests

Each tab has at most one preview, reused for every file. To show a file, the explorer, the search, `peek` and
`hook --restore` call `actions::preview`, which looks for a pane labelled *Preview* in the tab (source control and
the Changes pane show files only through the search they open). If there is one, it writes `{ file, root, line, marks, view, keep, t }` to
`preview-<tab id>.json` in the state folder, which the preview watches (`core::watch`), loading each
new request at its line; otherwise it opens a new preview pane with the file in its environment. Calls run one at a time, so that clicks made
while a preview opens find it rather than each opening their own. `marks`, from
`peek` only, are the parts to highlight, `{ from, to, a, b }` (lines, and columns, 0 for whole lines): the preview
keeps at most 200 well-formed ones (`EXPLORER_MARKS` for a new pane). `view: 'diff'` opens the Diff view
(`EXPLORER_VIEW`), whose changes come from `diff::collect`, the function the Changes pane uses too, run from the
nearest folder of the file still on disk. `keep` opens the file in a kept tab; otherwise it replaces the temporary
tab. The tab list itself (`src/core/tabs.rs`: open, keep, close, next, the strip's layout for a width) is pure and
tested; the preview keeps each tab's scroll, view and marks beside it, and saves the list with its pane state, which
`hook --restore` gives back as `EXPLORER_TABS`. At most 50 tabs: past it, the one furthest from the new tab goes.

`peek <folder>` goes through `hook::reveal` instead: if the tab has an explorer, it writes `{ folder }` to
`explorer-<tab id>.json`, which the explorer watches like the preview its file; otherwise it opens an explorer, on
the folder of the pane peek runs in, with `EXPLORER_REVEAL`, and `EXPLORER_SEEN` the request file's time then. The
explorer handles a request once no prompt, confirmation or choice is open (an open menu is closed; `reveal_folder`):
a folder under the root, or under the tab folder (the root goes back to it), is shown with only its ancestors expanded; any
other folder becomes the root, and the root it replaced is kept as `back` (in the pane state, so a restart keeps it)
for the *Outside* line at the bottom of the tree, which `escape`, `q` or a click leave. A separate request file keeps
the preview from ever taking a folder for a file to show.

Editing (`i`) keeps a `buffer::Editor` in the tab: the lines, the cursor and selection, and the undo history. Its
pure logic is in `src/core/buffer.rs` and tested: reading (UTF-8 only, at most 2 MB, line endings detected),
cursor columns over wide characters and tabs, the changed lines (Myers' diff of the lines' hashes against the text
at opening, at most 1000 differences), find and replace, and saving (a temporary file with the same mode, renamed
over the file, after checking that its mtime and size have not changed). Only the visible lines and 200 around them
are highlighted again after an edit.

The preview watches the folder of the file it shows rather than the file itself, because editors and
agents often replace a file by renaming a new one over it. It reloads 80 ms after a change, keeping
the scroll position.

`peek` (an agent's call, or the **peek** action) makes the same request from outside the plugin. It runs in the
agent's pane, where herdr gives `HERDR_PANE_ID` but not the plugin's state folder: it reads that folder's path from
`state-dir` in the config folder (`herdr plugin config-dir`), which every hook run saves, else takes herdr's usual
place. As the action, it takes the focused pane of the tab from `HERDR_PLUGIN_CONTEXT_JSON`, or the tab's first
terminal when the focus is on one of the plugin's panes. Its argument's places (`file:12-14,42:5-18`) are read by
`src/core/places.rs`, pure and tested.

## Restore after a herdr restart

herdr restores plugin panes as plain shells, keeping only their label and folder. To recover what
they showed, each pane writes its state to `panes/<pane id>.json`, `{}` at its start for the panes that keep
nothing, which marks it as the plugin's:

- the explorer: the tab folder (`home`) and the current tree root (`root`);
- the preview: `file`, `root` and `line`, and its tabs (`tabs`: `{ list, current }`, each tab's file, kept flag,
  scroll and view).

At startup, `hook --restore` closes, in every workspace, the panes labelled and marked as the plugin's whose
foreground process is neither `herdr-explorer` nor, in a pane opened by a manifest of 0.8.0 or earlier, `node`; a
pane the user gave one of those labels has no state file and stays. In each tab that had an explorer, it opens a
new one, at the saved root when both saved folders still exist; in each tab that had a preview, it reopens the saved tabs whose file still exists, on the
current one. The other plugin panes are not reopened. It then deletes the state files of tabs and panes that no longer exist, as `--closed` does on the
`tab.closed` and `workspace.closed` events.
herdr keeps pane ids across a restart, which is what lets each pane find its saved state.

`hook --agent` follows the agents' turns for the [Last agent turn](usage/changes.md#diff-scope) scope
(`core/scope.rs`): when an agent starts working after having been idle or done, or another agent of the tab does, it
writes the tree of the repository's working tree to `turn-<tab id>.json`. The tree is made from a copy of the index
(`GIT_INDEX_FILE`, `git add -A`, `git write-tree`), so the real index is left alone and git rehashes only the files
changed since; its objects stay in the repository until `git gc` prunes them. The copy is kept in `index/` in the
state folder, not in the git folder, which a repository received as an archive could fill with a symbolic link; the
copies unused for a week are removed at startup.

## Updates

The startup and `tab.created` hooks, never the panes, run the update check (`update::check`, through `curl`): unless
`updateCheck` is off, at most once a day, it asks the GitHub releases API for the latest release and saves it in
`update.json`, with the changes its text lists (`update::release_notes`: the bullets of release-please's notes, links
and emphasis dropped) and its page. The explorers poll it to show `↑` and the version when it is newer than the
version in `herdr-plugin.toml` and not the one skipped (`skip`). The plugin installs no update itself: the explorer
copies `herdr plugin update gcaudan.explorer` (`update::herdr_update`), herdr's plugin index being the only channel. At
each start, an explorer notes the version it runs (`update::note_version`, `seen`); one newer than the last seen
writes `updated` (`{ from, to, t }`; a file checked for updates but without `seen` comes from the JavaScript
versions, which noted none, and counts as 0.8.0), so that the explorers show `✓ what's new` for a while. A linked clone's panes
restart on the new code when its version changes (see [Launcher and self-restart](#launcher-and-self-restart)).

## Refresh and watchers

| Pane            | What triggers a refresh                                                                     |
| --------------- | ------------------------------------------------------------------------------------------- |
| Explorer        | a watch on the root (`sys::watch`: inotify, FSEvents, ReadDirectoryChangesW), recursive unless the root is `$HOME`, a parent of it or the filesystem root (then top level only, or when the recursive watch fails). Changes inside `.git` or in collapsed ignored folders are skipped |
| Explorer        | a watch on the git folder for `index` and `HEAD` (commit, stage, branch switch); outside a repository, on that of each repository of the root's folders, whose status alone is read again, as after a change in its folder |
| Explorer        | a 30 s safety rescan, every repository read again. A `.git` appearing later (`git init`, clone), in the root or one of its folders, is detected |
| Explorer        | `settings.json`, `keys.json` and `update.json`, watched through their folder (`core::watch`: one watch per folder for the process, made again once when the system tells it lost the folder, removed or moved away, or when a look at the folder every 30 s finds another one there) |
| Explorer        | the tab's request file (`explorer-<tab id>.json`, a folder `peek` asks to reveal), watched through its folder (`core::watch`) |
| Explorer        | the folder of the neighbouring terminal, polled every 2 s when **Follow** is on and herdr shows the explorer's tab (`shown-tab`, below) |
| Preview         | the file shown, the tab's request file and `settings.json` (Images), watched through their folder (`core::watch`, so a folder removed and made again, by a build or a branch switch, is watched again). The file is reloaded 80 ms after its first change not reloaded yet, so a file written without a pause is reloaded too |
| Source control  | the git folder (`index`, `HEAD`, `ORIG_HEAD`, `FETCH_HEAD`, `MERGE_HEAD`, `packed-refs`, `stash`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`), the common git folder and `refs/` (worktrees), the working tree on macOS and Windows (`.git` left out: `git status` 250 ms after a change, at most once a second), a 30 s poll (5 s without the working tree's watch, always on Linux, where inotify would take a watch per folder), and focus |

The tab herdr shows is noted by the hook in `shown-tab` in the state folder (`core::shown`): at each `tab.focused`
event and at the toggle action, the session's socket (`HERDR_SOCKET_PATH`) and the tab's id, written only when they
change. Each explorer watches the file: **Follow** asks herdr nothing while another tab of its session is shown, and
looks at once when its own is. Its tab is learned at its first look once the file exists, and asked again when another tab is shown, as
its pane may have moved there. Without the file, or with another session's, every explorer follows.

Refreshes are debounced to one every 250 ms and never overlap. A file written continuously, such as a
log, cannot postpone them forever. Git status runs with `GIT_OPTIONAL_LOCKS=0`, so it never takes
`index.lock` and a concurrent `git commit` does not fail.

Screens are painted line by line. Only the lines that changed since the last frame are written,
inside synchronized-update sequences. The panes use the alternate screen, SGR mouse reports, focus
reports and bracketed paste. `ui::text_width` counts terminal columns (wide characters, emoji, combining marks), so
that each line fills the pane exactly, and control characters from names, files and git never reach the terminal
(`ui::clean`, `ui::clean_line`).

## Pane widths

herdr keeps the ratio of each split, so resizing the window or another pane rescales the explorer and the
preview. After each resize, `actions::WidthKeeper` sets back the ratio of the split of which the pane is a whole
side (`side_split`, `herdr pane resize`), at least 10 columns and leaving 20 to the other side. With panes stacked
above or below it in its column (another plugin's pane, say: splits `down` of the same x and width), that side is
the column, and herdr applies the pane's resize to the split that holds the column. When the pane's own split changed
ratio (its border dragged), it keeps the new width instead, which the explorer saves in `width`.
`<` and `>` change the width kept; the other kept panes this moves are named in the `resizing` file for 500 ms and
put back by the same pane, so that they are not moved twice (herdr resizes by a relative amount).

## Launcher and self-restart

The explorer and preview panes run through a small launcher. The pane's first process, the binary started by the
manifest without `EXPLORER_IPC_FILE`, stays as the launcher and runs the binary as a child process, with `EXPLORER_IPC_FILE` naming the
file where the child writes its messages, a line of JSON each, `EXPLORER_LAUNCHER` giving the launcher's pid, and on
Unix `EXPLORER_LIFELINE`, the read end of a pipe whose write end only the launcher holds.
The file sits in a new folder of its own (mode 0700 on Unix), so that another user cannot write the messages first.
The launcher polls nothing: a thread waits for the child, the folder is watched for new messages, and the
signals come from a thread of their own.

- The launcher keeps the terminal in raw mode between children, so a `ctrl+c` typed during a restart
  cannot kill the pane, and forwards `SIGTERM`, `SIGHUP` and `SIGINT` to the child. If it is killed, the child
  exits too: it sees the end of the pipe on Unix, the end of the launcher's process on Windows, without polling.
- `update::VersionWatch` watches the `version` line of `herdr-plugin.toml`, and `bin/.dev`, which dev-build writes
  again once each build is in place. When either differs from what the process started with (a removed `bin/.dev`
  aside), the pane waits 2 s, so that an update has written every file. Then
  it checks every second until the pane is idle (see [Pane restart](installation.md#pane-restart)).
- To restart, the child releases the terminal and sends the launcher what the next process must show
  (`EXPLORER_TREE`, `EXPLORER_BACK`, `EXPLORER_REVEAL` and `EXPLORER_SEEN` for the explorer; `EXPLORER_FILE`, `EXPLORER_ROOT`, `EXPLORER_LINE` and
  `EXPLORER_SEEN`, `EXPLORER_MARKS`, `EXPLORER_VIEW` and `EXPLORER_TABS` for the preview), then exits with code
  **75**. The launcher starts the binary again with that environment, in the same terminal, so the pane keeps its
  id, place and width. It starts `bin/herdr-explorer` by its path, which after an update is the new binary (the old
  one renamed aside).
- Before that restart, the launcher runs `scripts/fetch-bin` when the binary's `--version` is not
  the manifest's (never with `bin/.dev`): `herdr plugin update` and a `git pull` change the manifest before
  the binary is put there, and fetch-bin waits for their `bin/.fetch.lock`, then fetches only what is still missing.
  When fetch-bin fails, the binary there starts all the same. A restart that cannot start the binary (being renamed
  into place) tries again 5 times, 1 s apart, before it ends the pane.
- A `{cwd}` message (after *Set as root*) has the launcher move to that folder, since herdr reads a pane's folder
  from its first process.
- Any other exit code ends the launcher, and the pane with it.

A process cannot replace itself on Windows, and one that only waited for its successor would keep its memory,
one more at each update. The launcher does nothing else, so it stays on the code it started with.

The search, source control, changes and editor panes are short-lived and have no launcher: the binary runs once,
as the pane's first process, and first moves to `EXPLORER_ROOT` so that herdr reads that folder (the editor, without
one, to its file's folder). A pane opened by a manifest of 0.8.0 or earlier still runs `node src/explorer.js` (or
another `src/*.js`) from the previous version's folder, which herdr removes once no server uses it: close and
reopen it. A pane started by a version without the launcher
(0.4.0 and earlier) is the exception, see [Limitations](troubleshooting.md#limitations).
