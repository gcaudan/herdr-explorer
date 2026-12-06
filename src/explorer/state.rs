//! The explorer's state: the rows of the tree, folders expanded and the selection, the root set, the state saved
//! for the next start, and the next changed file.

use super::tree::{Entry, Settings, holds, parent_of, tree_before};
use super::watch::AfterGit;
use super::{Act, Explorer, Run, later, rel_of};
use crate::core::actions;
use crate::core::exec::{self};
use crate::core::paths;
use crate::core::ui::{Ask, Confirm, Field, HelpState, Menu};
use crate::json::{self, Value};
use std::rc::Rc;
use std::time::Instant;

/// An item of the menu as menu_items makes it: its label, what it runs, the action whose key runs it too ("" for
/// none), red when it destroys.
pub struct It {
    pub(super) label: String,
    pub(super) run: Run,
    pub(super) action: Option<&'static str>,
    pub(super) danger: bool,
}

impl It {
    pub(super) fn new(label: &str, run: Run, action: &'static str) -> Option<It> {
        Some(It { label: label.into(), run, action: (!action.is_empty()).then_some(action), danger: false })
    }

    pub(super) fn danger(label: &str, run: Run) -> Option<It> {
        Some(It { danger: true, ..It::new(label, run, "")? })
    }
}

/// What a prompt does with the name typed.
type Named = Rc<dyn Fn(&mut Explorer, String) -> Act>;

/// A menu item's payload: what it runs, and the action whose key runs it too.
#[derive(Clone)]
pub struct Item {
    pub(super) action: Option<&'static str>,
    pub(super) run: Run,
}

/// A name typed: label, field, what it does (done), whether an empty answer is accepted, and where it shows.
pub struct Prompt {
    pub(super) label: String,
    pub(super) field: Field,
    pub(super) done: Named,
    pub(super) empty: bool,
    pub(super) inline: Option<Inline>,
}

/// A name typed in the tree: on the row renamed, or on a new row at the top of its folder.
#[derive(Clone)]
pub enum Inline {
    Rename { rel: String },
    New { dir: String, folder: bool },
}

/// The filter: the field, and whether it is being typed (else kept, Tab).
pub struct Filter {
    pub(super) field: Field,
    pub(super) active: bool,
}

/// A question with several answers, and what each answer's key runs.
pub struct Choice {
    pub(super) ask: Ask,
    pub(super) on: Vec<(String, Run)>,
}

pub struct State {
    /// The folders unfolded, in the order they were unfolded, each once.
    pub(super) expanded: Vec<String>,
    pub(super) rows: Vec<Entry>,
    pub(super) cursor: i64,
    pub(super) top: i64,
    pub(super) selected: Option<String>,
    pub(super) focused: bool,
    pub(super) menu: Option<Menu<Item>>,
    pub(super) help: Option<HelpState>,
    /// The settings view in place of the tree, and the page opened from it.
    pub(super) settings: Option<super::settings::View>,
    pub(super) flash: Option<String>,
    /// The last click, to detect double-clicks: its row and when.
    pub(super) last_click: Option<(i64, Instant)>,
    pub(super) filter: Option<Filter>,
    /// Rows limited to the changed files and their folders, all unfolded.
    pub(super) changed: bool,
    pub(super) prompt: Option<Prompt>,
    pub(super) confirm: Option<(Confirm, Run)>,
    pub(super) choice: Option<Choice>,
}

/// The settings of the tree, from the explorer's.
pub(super) fn tree_settings(s: &Value) -> Settings {
    let on = |k| s.get(k).is_some_and(Value::truthy);
    Settings { hidden: on("hidden"), ignored: on("ignored"), compact: on("compact") }
}

impl Explorer {
    pub(super) fn has(&self, rel: &str) -> bool {
        self.state.expanded.iter().any(|e| e == rel)
    }

    pub(super) fn expand(&mut self, rel: &str) {
        if !self.has(rel) {
            self.state.expanded.push(rel.to_string());
        }
    }

    pub(super) fn abs_of(&self, rel: &str) -> String {
        paths::join(&[&self.root, rel])
    }

    pub(super) fn current(&self) -> Option<&Entry> {
        usize::try_from(self.state.cursor).ok().and_then(|i| self.state.rows.get(i))
    }

    /// The rows of the tree as the view shows them, the selection kept on its entry (else on the first match, or at
    /// the same place).
    pub(super) fn build_rows(&mut self) {
        let query = self.state.filter.as_ref().map(|f| f.field.value.to_lowercase());
        let expanded = self.state.expanded.clone();
        self.state.rows = self.tree.rows(query.as_deref(), self.state.changed, &expanded);
        let rows = &self.state.rows;
        // An entry within a compact folder row: that row.
        let at = self.state.selected.as_deref().and_then(|s| rows.iter().position(|r| holds(r, s)));
        let i = match at {
            Some(i) => i as i64,
            None if query.as_deref().is_some_and(|q| !q.is_empty()) => {
                rows.iter().position(|r| r.hit.is_some()).map_or(-1, |i| i as i64)
            }
            None => self.state.cursor,
        };
        self.select(i);
    }

    pub(super) fn select(&mut self, i: i64) {
        self.state.cursor = i.min(self.state.rows.len() as i64 - 1).max(0);
        self.state.selected = self.current().map(|r| r.rel.clone());
    }

    pub(super) fn toggle(&mut self, row: Option<Entry>, open: Option<bool>) {
        let Some(row) = row.filter(|r| r.dir) else { return };
        if self.state.filter.is_some() || self.state.changed {
            return;
        }
        let open = open.unwrap_or(!row.open);
        // Opened, a compact folder row unfolds each folder of its chain, as they show when the setting is off;
        // closed, it folds them all.
        let first = row.from.clone().filter(|f| !f.is_empty()).unwrap_or_else(|| row.rel.clone());
        let stop = parent_of(&first).map(String::from);
        let mut a = Some(row.rel.clone());
        while let Some(at) = a.filter(|a| !a.is_empty() && Some(a) != stop.as_ref()) {
            if open {
                self.expand(&at);
            } else {
                self.state.expanded.retain(|e| *e != at);
            }
            a = parent_of(&at).map(String::from);
        }
        self.build_rows();
        self.save();
    }

    /// Expands the folders above an entry and selects it.
    pub(super) fn reveal_rel(&mut self, rel: &str) {
        let mut a = parent_of(rel).map(String::from);
        while let Some(at) = a.filter(|a| !a.is_empty()) {
            self.expand(&at);
            a = parent_of(&at).map(String::from);
        }
        self.state.selected = Some(rel.to_string());
        self.build_rows();
        self.reveal();
        self.save();
    }

    /// Expanded folders, per space folder, restored when the explorer is reopened.
    pub(super) fn load(&mut self) {
        let Some(file) = &self.save_file else { return };
        let Some(all) = exec::read_text(file).ok().and_then(|t| json::parse(&t).ok()) else { return };
        let list: Vec<String> = match all.get(&self.root) {
            Some(Value::Arr(items)) => items.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            // A string: its characters, as for…of reads it.
            Some(Value::Str(s)) => s.chars().map(String::from).collect(),
            _ => Vec::new(),
        };
        for rel in list {
            self.expand(&rel);
        }
    }

    /// Shared by every explorer: written to a temporary file then renamed, so that another one never reads it
    /// half-written; left alone when unreadable rather than overwritten with this space only.
    pub(super) fn save(&self) {
        let Some(file) = &self.save_file else { return };
        let mut all = match exec::read_text(file) {
            Ok(text) => match json::parse(&text) {
                // A value that is not an object (null, an array) leaves the file alone.
                Ok(v @ Value::Obj(_)) => v,
                _ => return,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Obj(Vec::new()),
            Err(_) => return,
        };
        let list = self.state.expanded.iter().filter(|e| !e.is_empty()).map(|e| Value::Str(e.clone())).collect();
        all.set(&self.root, Value::Arr(list));
        exec::write_atomic(file, json::stringify_pretty(&all, 1));
    }

    pub(super) fn write_pane_state(&self) {
        let mut state = crate::obj! { "home" => self.home.clone(), "root" => self.root.clone() };
        if let Some(back) = &self.back {
            state.set("back", Value::Str(back.clone()));
        }
        exec::write_pane_state(&self.pane, &state);
    }

    /// Another folder as the root of the tree: from the menu (Set as root), or its parent (Backspace). It leaves a
    /// folder revealed outside the space folder.
    pub(super) fn set_root(&mut self, dir: &str) {
        self.move_root(dir, None);
    }

    /// Another folder as the root of the tree, and the root to go back to when it is a folder revealed outside the
    /// space folder (back).
    fn move_root(&mut self, dir: &str, back: Option<String>) {
        let dir = paths::resolve(&[dir]);
        // Without case on Windows (paths::relative), unlike the JS: the same folder written another way is no move.
        if self.stopped || paths::relative(&self.root, &dir).is_empty() {
            return;
        }
        self.back = back;
        let from = self.root.clone();
        self.save();
        self.root = dir.clone();
        self.write_pane_state();
        self.announce();
        self.state.expanded = vec![String::new()];
        self.state.filter = None;
        self.state.top = 0;
        self.state.cursor = 0;
        self.state.selected = None;
        self.load();
        self.tree.reset(&dir);
        self.repos.clear();
        self.git_watcher = None;
        // Going up: the folder left is selected.
        let left = rel_of(&self.root, &from);
        if !left.is_empty() && !paths::leaves(&left) {
            self.reveal_rel(&left);
        }
        self.watch_root();
        self.build_rows();
        self.render();
        self.init_git(AfterGit::Refresh);
    }

    /// A folder peek asked for, revealed once no question is open (a name being typed, a confirmation, a choice):
    /// looked at each tick.
    pub(super) fn reveal_pending(&mut self) {
        let s = &self.state;
        if self.pending_reveal.is_none() || s.prompt.is_some() || s.confirm.is_some() || s.choice.is_some() {
            return;
        }
        if let Some(folder) = self.pending_reveal.take() {
            self.reveal_folder(&folder);
        }
    }

    /// A folder peek asked for (a link clicked, an agent): every other folder folded, the folders down to it and the
    /// folder itself unfolded, and it selected. Under the root, in the tree as it is; else under the space folder,
    /// back at the space folder; elsewhere, the folder becomes the root for a while, the line at the bottom saying so
    /// and leading back to the root it had (back).
    pub(super) fn reveal_folder(&mut self, folder: &str) {
        let dir = paths::resolve(&[folder]);
        // A folder gone meanwhile, on a network share (\\host\share, its name read before anything reaches it) or
        // behind a link to one, is left alone.
        let share = dir.starts_with("\\\\");
        if self.stopped || share || exec::remote_link(&dir, "") || !std::fs::metadata(&dir).is_ok_and(|m| m.is_dir()) {
            return;
        }
        // Its name as on disk (peek src, the folder Src: Windows finds it, but the tree compares names exactly).
        let dir = on_disk(dir);
        self.state.menu = None;
        let rel = match (super::rel_under(&dir, &self.root), super::rel_under(&dir, &self.home)) {
            (Some(rel), None) => rel,
            // Under a folder shown for a while (back), one of the space folder's parents: the space folder first.
            (Some(rel), Some(_)) if self.back.is_none() => rel,
            (_, Some(rel)) => {
                let home = self.home.clone();
                self.set_root(&home);
                rel
            }
            (None, None) => {
                // Already away: still back to the root left first; none when that is the folder itself.
                let back = self.back.clone().unwrap_or_else(|| self.root.clone());
                let same = paths::relative(&back, &dir).is_empty();
                self.move_root(&dir, (!same).then_some(back));
                String::new()
            }
        };
        self.state.filter = None;
        self.state.changed = false;
        self.state.expanded = vec![String::new()];
        if rel.is_empty() {
            self.state.selected = None;
            self.state.cursor = 0;
            self.state.top = 0;
            self.build_rows();
            self.save();
        } else {
            self.expand(&rel);
            self.reveal_rel(&rel);
        }
        self.render();
    }

    /// Leaves a folder revealed outside the space folder: back to the root it had, or to the space folder when that
    /// one is gone.
    pub(super) fn leave_back(&mut self) {
        let Some(back) = self.back.clone() else { return };
        let to = if std::fs::metadata(&back).is_ok_and(|m| m.is_dir()) { back } else { self.home.clone() };
        self.set_root(&to);
        // Already the root (a saved state's back): the line goes all the same.
        if self.back.take().is_some() {
            self.write_pane_state();
            self.render();
        }
    }

    pub(super) fn reveal(&mut self) {
        let list_h = self.body_height();
        if self.state.cursor < self.state.top {
            self.state.top = self.state.cursor;
        }
        if self.state.cursor >= self.state.top + list_h {
            self.state.top = self.state.cursor - list_h + 1;
        }
    }

    /// The changed files only, or the whole tree again with the selected entry shown.
    pub(super) fn show_changed(&mut self, on: bool) {
        if on && !self.tree.git.on() {
            return self.flash(Some("Not a git repository".into()));
        }
        let sel = self.state.selected.clone();
        self.state.changed = on;
        self.state.top = 0;
        match sel {
            Some(sel) if !on => self.reveal_rel(&sel),
            _ => {
                self.build_rows();
                self.reveal();
            }
        }
        self.render();
    }

    /// ] and [: the next or previous changed file after the selected entry, unfolded, selected and previewed; past
    /// the last one, back to the first.
    pub(super) fn next_change(&mut self, dir: i64) {
        if !self.tree.git.on() {
            return self.flash(Some("Not a git repository".into()));
        }
        let list = self.tree.changed_files();
        if list.is_empty() {
            return self.flash(Some("No changes".into()));
        }
        let i = match self.current() {
            None if dir > 0 => 0,
            None => list.len() - 1,
            Some(r) if dir > 0 => list.iter().position(|f| tree_before(&r.rel, r.dir, f, false)).unwrap_or(0),
            Some(r) => list.iter().rposition(|f| tree_before(f, false, &r.rel, r.dir)).unwrap_or(list.len() - 1),
        };
        let rel = list[i].clone();
        if !self.tree.git.gone.contains(&rel) {
            self.reveal_rel(&rel);
        } else {
            // A deleted file shows only among the changed files, every folder unfolded there.
            self.state.changed = true;
            self.state.selected = Some(rel.clone());
            self.build_rows();
            self.reveal();
        }
        self.render();
        let (abs, root, pane) = (self.abs_of(&rel), self.root.clone(), self.pane.clone());
        // Among the changed files, and for a deleted one, the preview shows the changes.
        if self.state.changed {
            let shown = actions::Shown { view: "diff".into(), ..Default::default() };
            self.run_action(move |_| later(move || actions::preview(&abs, &root, &pane, 0.0, false, true, &shown)));
        } else if actions::can_preview(&abs) {
            let shown = actions::Shown::default();
            self.run_action(move |_| later(move || actions::preview(&abs, &root, &pane, 0.0, false, true, &shown)));
        }
    }
}

/// A folder's path with its names as on disk, Windows' file names ignoring case; as given elsewhere, or when a link
/// along it leads elsewhere (canonicalize follows links).
fn on_disk(dir: String) -> String {
    if !cfg!(windows) {
        return dir;
    }
    let Ok(real) = std::fs::canonicalize(&dir) else { return dir };
    let real = exec::strip_verbatim(real.to_string_lossy().into_owned());
    if real.to_lowercase() == dir.to_lowercase() { real } else { dir }
}

#[cfg(all(test, windows))]
mod tests {
    use super::on_disk;

    #[test]
    fn on_disk_gives_the_names_as_on_disk() {
        let tmp = std::env::temp_dir().join(format!("hx-on-disk-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("Src")).unwrap();
        let real = std::fs::canonicalize(&tmp).unwrap();
        let real = crate::core::exec::strip_verbatim(real.to_string_lossy().into_owned());
        assert_eq!(on_disk(format!(r"{real}\src")), format!(r"{real}\Src"));
        // Missing: as given.
        assert_eq!(on_disk(format!(r"{real}\gone")), format!(r"{real}\gone"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
