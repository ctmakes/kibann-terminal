//! Whether a screen file is right: every mistake, each saying where.

use std::collections::HashSet;

use super::*;

/// Everything wrong with `screen` that reading it didn't catch, given
/// which parts there are (`part` says why one can't be used).
pub fn check(screen: &Screen, part: &dyn Fn(&str) -> Result<(), String>) -> Vec<String> {
    let mut c = Checker {
        problems: Vec::new(),
        ids: HashSet::new(),
        terminals: 0,
        natives: HashSet::new(),
        part,
    };
    if screen.root.hidden {
        c.problems.push("root: can't be hidden".into());
    }
    c.node(&screen.root, "root", None);
    for (i, f) in screen.floating.iter().enumerate() {
        let at = format!("floating[{i}] ({})", f.id);
        c.id(&f.id, &at);
        c.content(&f.content, &at);
        c.style(&f.style, &at);
        if !(f.depth.is_finite() && f.depth > 0.0 && f.depth <= 4000.0) {
            c.problems
                .push(format!("{at}: depth must be 1 to 4000 pixels"));
        }
        if let Some(l) = f.length
            && !(l.is_finite() && l > 0.0 && l <= 8000.0)
        {
            c.problems
                .push(format!("{at}: length must be 1 to 8000 pixels"));
        }
        if !(f.peek.is_finite() && f.peek >= 0.0 && f.peek <= f.depth) {
            c.problems
                .push(format!("{at}: peek must be 0 to its depth"));
        }
    }
    for (k, v) in &screen.chrome.colors {
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            c.problems.push(format!("chrome.colors: bad name {k:?}"));
        }
        if !safe_css(v) {
            c.problems
                .push(format!("chrome.colors.{k}: not a color: {v:?}"));
        }
    }
    for v in [&screen.chrome.background, &screen.chrome.font]
        .into_iter()
        .flatten()
    {
        if !safe_css(v) {
            c.problems.push(format!("chrome: can't use {v:?}"));
        }
    }
    c.problems
}

/// A CSS value that can't reach outside the window or escape its
/// property: no `url(`, no `;` or braces.
pub(super) fn safe_css(v: &str) -> bool {
    let low = v.to_ascii_lowercase();
    v.len() <= 300
        && !v.contains([';', '{', '}', '<', '>', '\\', '\n'])
        && !low.contains("url(")
        && !low.contains("image-set(")
        && !low.contains("expression(")
        && !low.contains("@import")
}

struct Checker<'a> {
    problems: Vec<String>,
    ids: HashSet<String>,
    terminals: usize,
    natives: HashSet<String>,
    part: &'a dyn Fn(&str) -> Result<(), String>,
}

impl Checker<'_> {
    fn id(&mut self, id: &str, at: &str) {
        if id.is_empty()
            || id.len() > 64
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            self.problems
                .push(format!("{at}: id {id:?} must be letters, digits, - and _"));
        } else if !self.ids.insert(id.to_owned()) {
            self.problems
                .push(format!("{at}: another node has the id {id:?}"));
        }
    }

    fn style(&mut self, style: &BTreeMap<String, String>, at: &str) {
        for (k, v) in style {
            if !STYLE_PROPERTIES.contains(&k.as_str()) {
                self.problems.push(format!(
                    "{at}: style can't set {k:?} (it can set {})",
                    STYLE_PROPERTIES.join(", ")
                ));
            } else if !safe_css(v) {
                self.problems
                    .push(format!("{at}: style {k} can't be {v:?}"));
            }
        }
    }

    fn node(&mut self, n: &Node, at: &str, parent: Option<NodeKind>) {
        let at = match &n.id {
            Some(id) => format!("{at} ({id})"),
            None => at.to_owned(),
        };
        if let Some(id) = &n.id {
            self.id(id, &at);
        }
        self.style(&n.style, &at);
        match n.size {
            Some(Size::Px { px }) if !(px.is_finite() && (0.0..=10000.0).contains(&px)) => {
                self.problems.push(format!("{at}: px must be 0 to 10000"));
            }
            Some(Size::Weight { weight })
                if !(weight.is_finite() && weight > 0.0 && weight <= 1000.0) =>
            {
                self.problems
                    .push(format!("{at}: weight must be more than 0, up to 1000"));
            }
            _ => {}
        }
        for (what, v) in [("min", n.min), ("max", n.max)] {
            if let Some(v) = v
                && !(v.is_finite() && (0.0..=10000.0).contains(&v))
            {
                self.problems
                    .push(format!("{at}: {what} must be 0 to 10000"));
            }
        }
        if let (Some(a), Some(b)) = (n.min, n.max)
            && a > b
        {
            self.problems.push(format!("{at}: min is more than max"));
        }
        if n.resizable {
            if !matches!(n.size, Some(Size::Px { .. })) {
                self.problems
                    .push(format!("{at}: resizable needs a px size"));
            }
            if n.id.is_none() {
                self.problems.push(format!(
                    "{at}: resizable needs an id (its size is kept by it)"
                ));
            }
            if !matches!(parent, Some(NodeKind::Row | NodeKind::Column)) {
                self.problems
                    .push(format!("{at}: only a row's or column's child is resizable"));
            }
        }
        match n.kind {
            NodeKind::Block => {
                if !n.children.is_empty() {
                    self.problems
                        .push(format!("{at}: a block has no children (it has content)"));
                }
                if n.active.is_some() {
                    self.problems.push(format!("{at}: active is a stack's"));
                }
                match &n.content {
                    Some(c) => self.content(c, &at),
                    None => self.problems.push(format!(
                        "{at}: a block needs content: {{\"tab\": \"active\"}}, {{\"pane\": \"focused\"}} or {{\"part\": NAME}}"
                    )),
                }
            }
            kind => {
                if n.content.is_some() {
                    self.problems.push(format!("{at}: content is a block's"));
                }
                if n.children.is_empty() {
                    self.problems.push(format!("{at}: needs children"));
                }
                if kind != NodeKind::Stack && n.active.is_some() {
                    self.problems.push(format!("{at}: active is a stack's"));
                }
                if let Some(a) = &n.active
                    && !n.children.iter().any(|c| c.id.as_deref() == Some(a))
                {
                    self.problems
                        .push(format!("{at}: no child has the id {a:?} (active)"));
                }
                for (i, ch) in n.children.iter().enumerate() {
                    self.node(ch, &format!("{at}.children[{i}]"), Some(kind));
                }
            }
        }
    }

    fn content(&mut self, c: &Content, at: &str) {
        let set = [c.tab.is_some(), c.pane.is_some(), c.part.is_some()]
            .iter()
            .filter(|x| **x)
            .count();
        if set != 1 {
            self.problems
                .push(format!("{at}: content is one of tab, pane or part"));
            return;
        }
        if c.props.is_some() && c.part.is_none() {
            self.problems.push(format!("{at}: props are a part's"));
        }
        if let Some(t) = &c.tab {
            if t != "active" {
                self.problems.push(format!("{at}: tab can be \"active\""));
            }
            self.terminals += 1;
        }
        if let Some(p) = &c.pane {
            if p != "focused" {
                self.problems.push(format!("{at}: pane can be \"focused\""));
            }
            self.terminals += 1;
        }
        if self.terminals > 1 && (c.tab.is_some() || c.pane.is_some()) {
            self.problems.push(format!(
                "{at}: the terminals are in another block already (a screen shows them once)"
            ));
        }
        if let Some(name) = &c.part {
            if NATIVE_PARTS.iter().any(|(n, _)| n == name) {
                if !self.natives.insert(name.clone()) {
                    self.problems
                        .push(format!("{at}: {name} is in another block already"));
                }
            } else if let Err(e) = (self.part)(name) {
                self.problems.push(format!("{at}: {e}"));
            }
        }
    }
}
