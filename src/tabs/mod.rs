//! Список вкладок: порядок, активная вкладка, недавно закрытые.

pub mod sleep;
mod tab;

use std::time::Instant;

pub use tab::{Tab, TabId, TabView};

/// Сколько закрытых вкладок помнить для ⌘⇧T.
const CLOSED_LIMIT: usize = 25;

struct ClosedTab {
    url: String,
    title: String,
    index: usize,
}

pub struct TabManager {
    tabs: Vec<Tab>,
    active: TabId,
    next_id: TabId,
    closed: Vec<ClosedTab>,
}

impl TabManager {
    pub fn new() -> Self {
        Self { tabs: Vec::new(), active: 0, next_id: 1, closed: Vec::new() }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.tabs.iter_mut()
    }

    pub fn active_id(&self) -> TabId {
        self.active
    }

    pub fn active(&self) -> Option<&Tab> {
        self.get(self.active)
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active;
        self.get_mut(id)
    }

    pub fn active_index(&self) -> usize {
        self.index_of(self.active).unwrap_or(0)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Добавить вкладку (без страницы) в позицию `index` или в конец.
    pub fn insert(&mut self, index: Option<usize>, url: String, title: String) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let index = index.unwrap_or(self.tabs.len()).min(self.tabs.len());
        self.tabs.insert(index, Tab::new(id, url, title));
        if self.tabs.len() == 1 {
            self.select(id);
        }
        id
    }

    /// Добавить вкладку сразу после активной.
    pub fn insert_after_active(&mut self, url: String, title: String) -> TabId {
        let index = if self.tabs.is_empty() { 0 } else { self.active_index() + 1 };
        self.insert(Some(index), url, title)
    }

    /// Сделать вкладку активной. Возвращает `false`, если такой нет.
    pub fn select(&mut self, id: TabId) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        let previous = self.active;
        if previous != id {
            if let Some(prev) = self.get_mut(previous) {
                prev.hidden_since = Some(Instant::now());
            }
        }
        if let Some(tab) = self.get_mut(id) {
            tab.hidden_since = None;
        }
        self.active = id;
        true
    }

    pub fn select_index(&mut self, index: usize) -> bool {
        match self.tabs.get(index).map(|t| t.id) {
            Some(id) => self.select(id),
            None => false,
        }
    }

    pub fn select_last(&mut self) -> bool {
        self.select_index(self.tabs.len().saturating_sub(1))
    }

    /// Соседняя вкладка по кругу: `step` = 1 — следующая, -1 — предыдущая.
    pub fn select_relative(&mut self, step: isize) -> bool {
        let len = self.tabs.len() as isize;
        if len == 0 {
            return false;
        }
        let index = (self.active_index() as isize + step).rem_euclid(len) as usize;
        self.select_index(index)
    }

    /// Закрыть вкладку. Если она была активной — активной становится соседняя справа
    /// (или слева, если закрыта последняя). Возвращает закрытую вкладку.
    pub fn close(&mut self, id: TabId) -> Option<Tab> {
        let index = self.index_of(id)?;
        let tab = self.tabs.remove(index);
        if !crate::assets::is_internal(&tab.url) {
            self.closed.push(ClosedTab { url: tab.url.clone(), title: tab.title.clone(), index });
            if self.closed.len() > CLOSED_LIMIT {
                self.closed.remove(0);
            }
        }
        if self.active == id && !self.tabs.is_empty() {
            let next = self.tabs[index.min(self.tabs.len() - 1)].id;
            self.select(next);
        }
        Some(tab)
    }

    /// Вернуть последнюю закрытую вкладку на её место.
    pub fn reopen(&mut self) -> Option<TabId> {
        let closed = self.closed.pop()?;
        Some(self.insert(Some(closed.index), closed.url, closed.title))
    }

    pub fn views(&self) -> Vec<TabView> {
        self.tabs.iter().map(Tab::view).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::TabManager;

    fn manager(n: usize) -> TabManager {
        let mut m = TabManager::new();
        for i in 0..n {
            m.insert(None, format!("https://site{i}.com"), String::new());
        }
        m
    }

    #[test]
    fn close_active_selects_right_neighbour() {
        let mut m = manager(3);
        let ids: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        m.select(ids[1]);
        m.close(ids[1]);
        assert_eq!(m.active_id(), ids[2]);
        m.close(ids[2]);
        assert_eq!(m.active_id(), ids[0]);
    }

    #[test]
    fn reopen_restores_position() {
        let mut m = manager(3);
        let ids: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        m.close(ids[1]);
        let id = m.reopen().unwrap();
        assert_eq!(m.tabs()[1].id, id);
        assert_eq!(m.tabs()[1].url, "https://site1.com");
        assert!(m.reopen().is_none());
    }

    #[test]
    fn relative_wraps_around() {
        let mut m = manager(3);
        m.select_index(0);
        m.select_relative(-1);
        assert_eq!(m.active_index(), 2);
        m.select_relative(1);
        assert_eq!(m.active_index(), 0);
    }

    #[test]
    fn insert_after_active() {
        let mut m = manager(3);
        m.select_index(0);
        let id = m.insert_after_active("x".into(), String::new());
        assert_eq!(m.tabs()[1].id, id);
    }
}
