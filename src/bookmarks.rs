//! Закладки: дерево папок с двумя корнями — «Панель закладок» и «Другие закладки».

use serde::{Deserialize, Serialize};

use crate::storage;

const FILE: &str = "bookmarks.json";

pub type NodeId = u64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    Link { id: NodeId, title: String, url: String },
    Folder { id: NodeId, title: String, children: Vec<Node> },
}

impl Node {
    pub fn id(&self) -> NodeId {
        match self {
            Node::Link { id, .. } | Node::Folder { id, .. } => *id,
        }
    }
}

/// Узел без идентификатора — так приходят закладки из импорта.
#[derive(Debug, Clone, PartialEq)]
pub enum NewNode {
    Link { title: String, url: String },
    Folder { title: String, children: Vec<NewNode> },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bookmarks {
    next_id: NodeId,
    pub bar: Vec<Node>,
    pub other: Vec<Node>,
}

impl Default for Bookmarks {
    fn default() -> Self {
        Self { next_id: 1, bar: Vec::new(), other: Vec::new() }
    }
}

/// Сколько закладок добавлено при импорте.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Added {
    pub links: usize,
    pub folders: usize,
}

impl Bookmarks {
    pub fn load() -> Self {
        storage::read_json(FILE).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(e) = storage::write_private_json(FILE, self) {
            eprintln!("druid: не удалось сохранить закладки: {e}");
        }
    }

    fn take_id(&mut self) -> NodeId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn contains(&self, url: &str) -> bool {
        fn walk(nodes: &[Node], url: &str) -> bool {
            nodes.iter().any(|n| match n {
                Node::Link { url: u, .. } => u == url,
                Node::Folder { children, .. } => walk(children, url),
            })
        }
        !url.is_empty() && (walk(&self.bar, url) || walk(&self.other, url))
    }

    /// Все ссылки подряд (для поиска в адресной строке).
    pub fn links(&self) -> Vec<(&str, &str)> {
        fn walk<'a>(nodes: &'a [Node], out: &mut Vec<(&'a str, &'a str)>) {
            for n in nodes {
                match n {
                    Node::Link { title, url, .. } => out.push((url, title)),
                    Node::Folder { children, .. } => walk(children, out),
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.bar, &mut out);
        walk(&self.other, &mut out);
        out
    }

    /// Звёздочка: добавить страницу в конец панели закладок или убрать все её закладки.
    /// Возвращает true, если закладка теперь есть.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if self.contains(url) {
            self.remove_url(url);
            false
        } else {
            let id = self.take_id();
            let title = if title.trim().is_empty() { url } else { title.trim() };
            self.bar.push(Node::Link { id, title: title.to_string(), url: url.to_string() });
            true
        }
    }

    fn remove_url(&mut self, url: &str) {
        fn walk(nodes: &mut Vec<Node>, url: &str) {
            nodes.retain(|n| !matches!(n, Node::Link { url: u, .. } if u == url));
            for n in nodes {
                if let Node::Folder { children, .. } = n {
                    walk(children, url);
                }
            }
        }
        walk(&mut self.bar, url);
        walk(&mut self.other, url);
    }

    /// Удалить закладку или папку целиком.
    pub fn remove(&mut self, id: NodeId) -> bool {
        fn walk(nodes: &mut Vec<Node>, id: NodeId) -> bool {
            let before = nodes.len();
            nodes.retain(|n| n.id() != id);
            if nodes.len() != before {
                return true;
            }
            nodes.iter_mut().any(|n| match n {
                Node::Folder { children, .. } => walk(children, id),
                Node::Link { .. } => false,
            })
        }
        walk(&mut self.bar, id) || walk(&mut self.other, id)
    }

    /// Переименовать закладку или папку.
    pub fn rename(&mut self, id: NodeId, new_title: &str) -> bool {
        fn walk(nodes: &mut [Node], id: NodeId, new_title: &str) -> bool {
            nodes.iter_mut().any(|n| match n {
                Node::Link { id: i, title, .. } if *i == id => {
                    *title = new_title.to_string();
                    true
                }
                Node::Folder { id: i, title, children } => {
                    if *i == id {
                        *title = new_title.to_string();
                        true
                    } else {
                        walk(children, id, new_title)
                    }
                }
                Node::Link { .. } => false,
            })
        }
        let title = new_title.trim();
        !title.is_empty() && (walk(&mut self.bar, id, title) || walk(&mut self.other, id, title))
    }

    /// Добавить импортированные закладки. Ссылки, которые уже есть, пропускаются,
    /// папки, которые после этого опустели, не создаются — повторный импорт ничего не дублирует.
    pub fn import(&mut self, bar: Vec<NewNode>, other: Vec<NewNode>) -> Added {
        let mut added = Added::default();
        let bar = self.adopt(bar, &mut added);
        let other = self.adopt(other, &mut added);
        self.bar.extend(bar);
        self.other.extend(other);
        added
    }

    fn adopt(&mut self, nodes: Vec<NewNode>, added: &mut Added) -> Vec<Node> {
        let mut out = Vec::new();
        for node in nodes {
            match node {
                NewNode::Link { title, url } => {
                    let seen = self.contains(&url)
                        || out.iter().any(|n: &Node| matches!(n, Node::Link { url: u, .. } if *u == url));
                    if url.is_empty() || seen {
                        continue;
                    }
                    added.links += 1;
                    out.push(Node::Link { id: self.take_id(), title, url });
                }
                NewNode::Folder { title, children } => {
                    let children = self.adopt(children, added);
                    if children.is_empty() {
                        continue;
                    }
                    added.folders += 1;
                    out.push(Node::Folder { id: self.take_id(), title, children });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(t: &str, u: &str) -> NewNode {
        NewNode::Link { title: t.into(), url: u.into() }
    }

    #[test]
    fn toggle_and_remove() {
        let mut b = Bookmarks::default();
        assert!(b.toggle("https://a.ru/", "A"));
        assert!(b.contains("https://a.ru/"));
        assert!(!b.toggle("https://a.ru/", "A"));
        assert!(!b.contains("https://a.ru/") && b.bar.is_empty());
        b.toggle("https://b.ru/", "");
        assert_eq!(b.bar[0], Node::Link { id: 2, title: "https://b.ru/".into(), url: "https://b.ru/".into() });
        assert!(b.rename(2, " Б ") && b.remove(2) && !b.remove(2));
    }

    #[test]
    fn import_is_idempotent() {
        let mut b = Bookmarks::default();
        let bar = || vec![link("A", "https://a.ru/"), NewNode::Folder { title: "Работа".into(), children: vec![link("B", "https://b.ru/"), link("B2", "https://b.ru/")] }];
        let other = || vec![NewNode::Folder { title: "Пусто".into(), children: vec![] }, link("C", "https://c.ru/")];
        assert_eq!(b.import(bar(), other()), Added { links: 3, folders: 1 });
        assert_eq!(b.import(bar(), other()), Added::default());
        assert_eq!(b.bar.len(), 2);
        assert_eq!(b.links().len(), 3);
        let Node::Folder { children, .. } = &b.bar[1] else { panic!() };
        assert_eq!(children.len(), 1);
    }
}
