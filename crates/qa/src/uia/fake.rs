// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A made-up desktop for the tests of what uses UI Automation: a tree of elements, the programs' processes, a
//! clock that moves only when they sleep, and a log of what they pressed. Nothing of the real desktop is touched.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::{Condition, Desktop, Element, Failure, Rect, Scope, CANNOT_FOCUS, NO_HANDLE, UNSUPPORTED_PATTERN};

/// An element of the made-up tree.
#[derive(Clone, Default)]
pub struct Node {
    /// Its name (`Current.Name`), also what the log calls it.
    pub name: String,
    pub id: String,
    pub class: String,
    pub pid: u32,
    pub kind: i32,
    /// Where it is (left, top, width, height); none: `Rect.Empty`.
    pub rect: Option<[f64; 4]>,
    pub password: bool,
    pub invoke: bool,
    /// Its Invoke fails.
    pub invoke_fails: bool,
    pub value: bool,
    pub focusable: bool,
    /// The time it shows up at.
    pub from: f64,
    /// It is gone once Enter was pressed or an element invoked this many times, counted over the whole desktop
    /// (any Enter and any invoke count: a dialog that closes).
    pub gone_after_presses: Option<usize>,
    /// Its searches fail.
    pub broken: bool,
    /// It is gone once found: reading its name, its control type or its rectangle fails.
    pub vanished: bool,
    /// Its window handle (0: none), what `FromHandle` finds it by.
    pub handle: isize,
    /// Its TogglePattern's state; none: it has no TogglePattern.
    pub toggle: Option<i32>,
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

    /// Where it is on the screen.
    pub fn at(mut self, left: f64, top: f64, width: f64, height: f64) -> Node {
        self.rect = Some([left, top, width, height]);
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

    /// It has Invoke, which fails.
    pub fn invoke_fails(mut self) -> Node {
        self.invoke = true;
        self.invoke_fails = true;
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

    pub fn gone_after_presses(mut self, presses: usize) -> Node {
        self.gone_after_presses = Some(presses);
        self
    }

    pub fn broken(mut self) -> Node {
        self.broken = true;
        self
    }

    pub fn vanished(mut self) -> Node {
        self.vanished = true;
        self
    }

    /// A window with this handle.
    pub fn handle(mut self, handle: isize) -> Node {
        self.handle = handle;
        self
    }

    /// A TogglePattern in this state (0 Off, 1 On, 2 Indeterminate).
    pub fn toggled(mut self, state: i32) -> Node {
        self.toggle = Some(state);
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
    /// How many searches were made.
    pub searches: Cell<usize>,
    /// How many times Enter was pressed or an element invoked.
    pub presses: Cell<usize>,
}

/// The made-up desktop: its windows are the root's children.
pub struct World {
    pub root: Rc<Node>,
    pub pids: HashMap<String, HashSet<u32>>,
    pub state: Rc<State>,
    /// Its root cannot be had.
    pub no_root: bool,
}

impl World {
    pub fn new(windows: Vec<Node>) -> World {
        World {
            root: Rc::new(Node::new("").with(windows)),
            pids: HashMap::new(),
            state: Rc::new(State::default()),
            no_root: false,
        }
    }

    /// The processes of a program (Get-Process's name).
    pub fn process(mut self, name: &str, pids: &[u32]) -> World {
        self.pids.insert(name.into(), pids.iter().copied().collect());
        self
    }

    /// A desktop whose root cannot be had.
    pub fn without_root(mut self) -> World {
        self.no_root = true;
        self
    }

    pub fn log(&self) -> Vec<String> {
        self.state.log.borrow().clone()
    }

    pub fn slept(&self) -> Vec<f64> {
        self.state.slept.borrow().clone()
    }

    pub fn searches(&self) -> usize {
        self.state.searches.get()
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
            && node
                .gone_after_presses
                .is_none_or(|presses| self.state.presses.get() < presses)
    }

    fn matches(node: &Node, condition: Condition) -> bool {
        match condition {
            Condition::True => true,
            Condition::AutomationId(id) => node.id == id,
            Condition::NotAutomationId(id) => node.id != id,
            Condition::ClassName(class) => node.class == class,
            Condition::ProcessId(pid) => node.pid == pid,
            Condition::ControlType(kind) => node.kind == kind,
            Condition::And(a, b) => Fake::matches(node, *a) && Fake::matches(node, *b),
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
        self.state.searches.set(self.state.searches.get() + 1);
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

    fn read<T>(&self, property: &'static str, value: T) -> Result<T, Failure> {
        if self.node.vanished {
            return Err(Failure::new(property, 0, "The element is not available."));
        }
        Ok(value)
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

    fn name(&self) -> Result<String, Failure> {
        self.read("get_Name", self.node.name.clone())
    }

    fn class_name(&self) -> Result<String, Failure> {
        self.read("get_ClassName", self.node.class.clone())
    }

    fn control_type(&self) -> Result<i32, Failure> {
        self.read("get_ControlType", self.node.kind)
    }

    fn bounding_rectangle(&self) -> Result<Rect, Failure> {
        self.read("get_BoundingRectangle", ())?;
        match self.node.rect {
            Some([left, top, width, height]) => Rect::new(left, top, width, height),
            None => Ok(Rect::EMPTY),
        }
    }

    fn is_password(&self) -> Result<bool, Failure> {
        Ok(self.node.password)
    }

    fn invoke(&self) -> Result<(), Failure> {
        if !self.node.invoke {
            return Err(Failure::new("GetCurrentPattern", 1, UNSUPPORTED_PATTERN));
        }
        self.note(format!("invoke {}", self.node.name));
        if self.node.invoke_fails {
            return Err(Failure::new("Invoke", 0, "Operation is not valid."));
        }
        self.state.presses.set(self.state.presses.get() + 1);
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

    fn toggle_state(&self) -> Result<i32, Failure> {
        self.node
            .toggle
            .ok_or_else(|| Failure::new("GetCurrentPattern", 1, UNSUPPORTED_PATTERN))
    }
}

/// The node with this window handle, in the tree's order.
fn with_handle(node: &Rc<Node>, handle: isize) -> Option<Rc<Node>> {
    node.children.iter().find_map(|child| {
        if child.handle == handle {
            Some(child.clone())
        } else {
            with_handle(child, handle)
        }
    })
}

impl Desktop for World {
    type Element = Fake;

    fn root(&self) -> Result<Fake, Failure> {
        if self.no_root {
            return Err(Failure::new("get_RootElement", 0, "no desktop"));
        }
        Ok(Fake {
            node: self.root.clone(),
            state: self.state.clone(),
        })
    }

    fn window_element(&self, window: isize) -> Result<Fake, Failure> {
        if window == 0 {
            return Err(Failure::new("FromHandle", 1, NO_HANDLE));
        }
        match with_handle(&self.root, window).filter(|node| self.state.clock.get() >= node.from) {
            Some(node) => Ok(Fake {
                node,
                state: self.state.clone(),
            }),
            None => Err(Failure::new("FromHandle", 1, "The element is not available.")),
        }
    }

    fn pids(&self, name: &str) -> HashSet<u32> {
        self.pids.get(name).cloned().unwrap_or_default()
    }

    fn enter(&self) -> Result<(), Failure> {
        self.state.presses.set(self.state.presses.get() + 1);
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
