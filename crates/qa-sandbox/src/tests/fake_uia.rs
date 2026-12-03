// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A made-up desktop for the UI Automation commands: a tree of elements, the programs' processes, a clock that
//! moves only when they sleep, and a log of what they pressed.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::uia::{Condition, Desktop, Element, Failure, Scope, CANNOT_FOCUS, UNSUPPORTED_PATTERN};

/// An element of the made-up tree.
#[derive(Clone, Default)]
pub struct Node {
    /// What the log calls it.
    pub name: String,
    pub id: String,
    pub class: String,
    pub pid: u32,
    pub kind: i32,
    pub password: bool,
    pub invoke: bool,
    pub value: bool,
    pub focusable: bool,
    /// The time it shows up at.
    pub from: f64,
    /// Its searches fail.
    pub broken: bool,
    pub children: Vec<Rc<Node>>,
}

impl Node {
    /// An element with an automation ID (also its name in the log), a Button.
    pub fn new(id: &str) -> Node {
        Node {
            name: id.into(),
            id: id.into(),
            kind: 50000,
            ..Node::default()
        }
    }

    pub fn named(mut self, name: &str) -> Node {
        self.name = name.into();
        self
    }

    pub fn class(mut self, class: &str) -> Node {
        self.class = class.into();
        self
    }

    pub fn pid(mut self, pid: u32) -> Node {
        self.pid = pid;
        self
    }

    pub fn kind(mut self, kind: i32) -> Node {
        self.kind = kind;
        self
    }

    pub fn password(mut self) -> Node {
        self.password = true;
        self
    }

    pub fn invokable(mut self) -> Node {
        self.invoke = true;
        self
    }

    pub fn with_value(mut self) -> Node {
        self.value = true;
        self
    }

    pub fn focusable(mut self) -> Node {
        self.focusable = true;
        self
    }

    pub fn from(mut self, seconds: f64) -> Node {
        self.from = seconds;
        self
    }

    pub fn broken(mut self) -> Node {
        self.broken = true;
        self
    }

    pub fn with(mut self, children: Vec<Node>) -> Node {
        self.children = children.into_iter().map(Rc::new).collect();
        self
    }
}

/// What the commands did: the clock, the sleeps and the log.
#[derive(Default)]
pub struct State {
    pub clock: Cell<f64>,
    pub slept: RefCell<Vec<f64>>,
    pub log: RefCell<Vec<String>>,
}

/// The made-up desktop: its windows are the root's children.
pub struct World {
    pub root: Rc<Node>,
    pub pids: HashMap<String, HashSet<u32>>,
    pub state: Rc<State>,
}

impl World {
    pub fn new(windows: Vec<Node>) -> World {
        World {
            root: Rc::new(Node::new("").with(windows)),
            pids: HashMap::new(),
            state: Rc::new(State::default()),
        }
    }

    /// The processes of a program (Get-Process's name).
    pub fn process(mut self, name: &str, pids: &[u32]) -> World {
        self.pids.insert(name.into(), pids.iter().copied().collect());
        self
    }

    pub fn log(&self) -> Vec<String> {
        self.state.log.borrow().clone()
    }

    pub fn slept(&self) -> Vec<f64> {
        self.state.slept.borrow().clone()
    }
}

/// An element of the made-up tree.
pub struct Fake {
    node: Rc<Node>,
    state: Rc<State>,
}

impl Fake {
    fn shown(&self, node: &Node) -> bool {
        self.state.clock.get() >= node.from
    }

    fn matches(node: &Node, condition: Condition) -> bool {
        match condition {
            Condition::True => true,
            Condition::AutomationId(id) => node.id == id,
            Condition::NotAutomationId(id) => node.id != id,
            Condition::ClassName(class) => node.class == class,
        }
    }

    /// The elements in the scope, in the tree's order (depth first, as UI Automation walks it).
    fn walk(&self, node: &Rc<Node>, scope: Scope, found: &mut Vec<Rc<Node>>) {
        for child in node.children.iter().filter(|c| self.shown(c)) {
            found.push(child.clone());
            if scope == Scope::Descendants {
                self.walk(child, scope, found);
            }
        }
    }

    fn search(&self, scope: Scope, condition: Condition) -> Result<Vec<Fake>, Failure> {
        if self.node.broken {
            return Err(Failure::new("FindAll", 2, "the element is gone"));
        }
        let mut found = Vec::new();
        self.walk(&self.node, scope, &mut found);
        Ok(found
            .into_iter()
            .filter(|n| Fake::matches(n, condition))
            .map(|node| Fake {
                node,
                state: self.state.clone(),
            })
            .collect())
    }

    fn note(&self, what: String) {
        self.state.log.borrow_mut().push(what);
    }
}

impl Element for Fake {
    fn find_first(&self, scope: Scope, condition: Condition) -> Result<Option<Fake>, Failure> {
        Ok(self.search(scope, condition)?.into_iter().next())
    }

    fn find_all(&self, scope: Scope, condition: Condition) -> Result<Vec<Fake>, Failure> {
        self.search(scope, condition)
    }

    fn process_id(&self) -> Result<u32, Failure> {
        Ok(self.node.pid)
    }

    fn automation_id(&self) -> Result<String, Failure> {
        Ok(self.node.id.clone())
    }

    fn control_type(&self) -> Result<i32, Failure> {
        Ok(self.node.kind)
    }

    fn is_password(&self) -> Result<bool, Failure> {
        Ok(self.node.password)
    }

    fn invoke(&self) -> Result<(), Failure> {
        if !self.node.invoke {
            return Err(Failure::new("GetCurrentPattern", 1, UNSUPPORTED_PATTERN));
        }
        self.note(format!("invoke {}", self.node.name));
        Ok(())
    }

    fn set_focus(&self) -> Result<(), Failure> {
        if !self.node.focusable {
            return Err(Failure::new("SetFocus", 0, CANNOT_FOCUS));
        }
        self.note(format!("focus {}", self.node.name));
        Ok(())
    }

    fn set_value(&self, value: &str) -> Result<(), Failure> {
        if !self.node.value {
            return Err(Failure::new("GetCurrentPattern", 1, UNSUPPORTED_PATTERN));
        }
        self.note(format!("value {}={value}", self.node.name));
        Ok(())
    }
}

impl Desktop for World {
    type Element = Fake;

    fn root(&self) -> Result<Fake, Failure> {
        Ok(Fake {
            node: self.root.clone(),
            state: self.state.clone(),
        })
    }

    fn pids(&self, name: &str) -> HashSet<u32> {
        self.pids.get(name).cloned().unwrap_or_default()
    }

    fn enter(&self) -> Result<(), Failure> {
        self.state.log.borrow_mut().push("enter".into());
        Ok(())
    }

    fn sleep(&self, seconds: f64) {
        self.state.slept.borrow_mut().push(seconds);
        self.state.clock.set(self.state.clock.get() + seconds);
    }

    fn now(&self) -> f64 {
        self.state.clock.get()
    }
}
