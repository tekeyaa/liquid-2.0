use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Queue {
    items: Vec<PathBuf>,
    active: Option<usize>,
}

impl Queue {
    pub fn items(&self) -> &[PathBuf] { &self.items }
    pub fn active(&self) -> Option<usize> { self.active }
    pub fn extend(&mut self, files: impl IntoIterator<Item = PathBuf>) -> Option<usize> {
        let start = self.items.len();
        self.items.extend(files);
        (self.items.len() > start).then_some(start)
    }
    pub fn select(&mut self, index: usize) -> Option<PathBuf> {
        let path = self.items.get(index)?.clone();
        self.active = Some(index);
        Some(path)
    }
    pub fn adjacent(&self, forward: bool) -> Option<usize> {
        let i = self.active?;
        let next = if forward { i.checked_add(1)? } else { i.checked_sub(1)? };
        (next < self.items.len()).then_some(next)
    }
    /// Removes only the queue entry. Never touches the filesystem.
    /// The playing item remains selected when an earlier entry is removed.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.items.len() { return false; }
        self.items.remove(index);
        if let Some(active) = self.active {
            self.active = if active == index { None } else if active > index { Some(active - 1) } else { Some(active) };
        }
        true
    }
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() { return false; }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.active = self.active.map(|i| {
            if i == from { to } else if from < i && i <= to { i - 1 } else if to <= i && i < from { i + 1 } else { i }
        });
        true
    }
}
