// Undo and redo by whole copies of the project (a few KB each), so every edit
// is undoable without any per-edit undo code.

use crate::project::Project;

const LIMIT: usize = 500;

#[derive(Default)]
pub struct History {
    past: Vec<Project>,
    future: Vec<Project>,
}

impl History {
    /// Records the project as it was before an edit.
    pub fn record(&mut self, before: Project) {
        self.past.push(before);
        if self.past.len() > LIMIT {
            self.past.remove(0);
        }
        self.future.clear();
    }

    pub fn undo(&mut self, now: &mut Project) -> bool {
        let Some(p) = self.past.pop() else { return false };
        self.future.push(std::mem::replace(now, p));
        true
    }

    pub fn redo(&mut self, now: &mut Project) -> bool {
        let Some(p) = self.future.pop() else { return false };
        self.past.push(std::mem::replace(now, p));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;
    use crate::project::tests::media;
    use crate::time::Time;

    #[test]
    fn undo_redo() {
        let mut p = Project::new("t");
        let mut h = History::default();
        let m = p.add_media(media("a", 4.0));
        let start = p.clone();
        h.record(p.clone());
        edit::add(&mut p, m, None);
        let one = p.clone();
        h.record(p.clone());
        edit::split(&mut p, Time::from_secs(1.0));
        assert!(h.undo(&mut p));
        assert_eq!(p, one);
        assert!(h.undo(&mut p));
        assert_eq!(p, start);
        assert!(!h.undo(&mut p));
        assert!(h.redo(&mut p));
        assert_eq!(p, one);
        // A new edit drops what could be redone.
        h.record(p.clone());
        let first = p.tracks[0].clips[0].id;
        edit::delete(&mut p, first);
        assert!(!h.can_redo());
    }
}
