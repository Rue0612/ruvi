//! The menu as a bar reads it (`com.canonical.dbusmenu`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use zbus::Variant;
use zbus::interface;

use super::super::table::Table;
use super::menu::{Item, QUIT, ROOT};

pub(super) const PATH: &str = "/MenuBar";
pub(super) const INTERFACE: &str = "com.canonical.dbusmenu";
/// The version of that interface.
const VERSION: u32 = 3;
const CLICKED: &str = "clicked";

type Properties = HashMap<String, Variant<'static>>;
/// An item, its properties and its children.
type Layout = (i32, Properties, Vec<Variant<'static>>);

/// The menu now, and how often it changed.
#[derive(Debug)]
pub(super) struct Shown {
    pub revision: u32,
    pub root: Item,
}

pub(super) struct DbusMenu {
    pub shown: Arc<Mutex<Shown>>,
    pub table: Arc<Table>,
}

impl DbusMenu {
    fn with<T>(&self, read: impl FnOnce(&Shown) -> T) -> T {
        read(&self.shown.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn click(&self, id: i32, event: &str) {
        let is_quit = id == QUIT && event == CLICKED;
        // Only what the menu shows now.
        if is_quit && self.with(|shown| shown.root.find(id).is_some()) {
            self.table.quit();
        }
    }
}

fn properties(item: &Item) -> Properties {
    let mut properties = Properties::new();
    if item.id == ROOT || !item.children.is_empty() {
        properties.insert("children-display".to_owned(), Variant::from("submenu"));
    }
    if item.label.is_empty() {
        if item.id != ROOT {
            properties.insert("type".to_owned(), Variant::from("separator"));
        }
    } else {
        properties.insert("label".to_owned(), Variant::from(item.label.clone()));
        properties.insert("enabled".to_owned(), Variant::from(item.enabled));
    }
    properties
}

/// `item` with `depth` levels below it, all of them when negative.
fn layout(item: &Item, depth: i32) -> Layout {
    let below = if depth == 0 { &[][..] } else { &item.children };
    let children = below
        .iter()
        .map(|child| Variant::new(layout(child, depth.saturating_sub(1))))
        .collect();
    (item.id, properties(item), children)
}

// The bus calls every method on the object, with values of its own.
#[expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    unused_variables,
    reason = "the shape D-Bus gives them"
)]
#[interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, Layout)> {
        self.with(|shown| {
            let item = shown.root.find(parent_id).ok_or_else(no_item)?;
            Ok((shown.revision, layout(item, recursion_depth)))
        })
    }

    /// The properties of the items in `ids`, of every item when it is empty.
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        self.with(|shown| {
            let items = shown.root.all().into_iter();
            let asked = items.filter(|item| ids.is_empty() || ids.contains(&item.id));
            asked.map(|item| (item.id, properties(item))).collect()
        })
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<Variant<'static>> {
        self.with(|shown| {
            let item = shown.root.find(id).ok_or_else(no_item)?;
            properties(item).remove(name).ok_or_else(no_item)
        })
    }

    fn event(&self, id: i32, event_id: &str, data: Variant<'_>, timestamp: u32) {
        self.click(id, event_id);
    }

    fn event_group(&self, events: Vec<(i32, String, Variant<'_>, u32)>) -> Vec<i32> {
        for (id, event, _, _) in events {
            self.click(id, &event);
        }
        Vec::new()
    }

    /// The menu is always up to date.
    fn about_to_show(&self, id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        VERSION
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

fn no_item() -> zbus::fdo::Error {
    zbus::fdo::Error::InvalidArgs("no such item or property".to_owned())
}
