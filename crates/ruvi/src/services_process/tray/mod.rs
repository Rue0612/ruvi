//! The icon in the system's tray while the services run: a
//! `StatusNotifierItem` with a menu, over the user's session bus.
//!
//! It has threads of its own and nothing waits for it. Without a bus or a bar
//! that shows such icons, the services go on as before. A sandbox has no way
//! to that bus, so only programs outside one can use the menu.

mod dbusmenu;
mod icon;
mod item;
mod menu;

use std::sync::{Arc, Mutex, PoisonError};

use zbus::Connection;
use zbus::connection::Builder;
use zbus::export::ordered_stream::OrderedStreamExt as _;
use zbus::fdo::DBusProxy;

use self::dbusmenu::{DbusMenu, Shown};
use super::server::note;
use super::table::{Project, Table};

/// Who collects the icons of a bar.
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

/// Shows the icon until the process ends.
pub(super) fn show(table: Arc<Table>) {
    spawn("services-tray", move || follow_table(&table));
}

fn spawn(name: &str, work: impl FnOnce() -> zbus::Result<()> + Send + 'static) {
    let thread = std::thread::Builder::new().name(name.to_owned());
    let spawned = thread.spawn(move || {
        if let Err(err) = work() {
            note(&format!("no tray icon: {err}"));
        }
    });
    if let Err(err) = spawned {
        note(&format!("no tray icon: {err}"));
    }
}

/// The icon and its menu, on the bus.
struct Tray {
    bus: Connection,
    shown: Arc<Mutex<Shown>>,
}

/// Keeps the menu as the table says. It waits outside `block_on`: inside, it
/// would keep the bus from answering.
fn follow_table(table: &Arc<Table>) -> zbus::Result<()> {
    let mut projects = table.projects();
    let tray = zbus::block_on(put_on_bus(table, &projects))?;
    loop {
        projects = table.next_projects(&projects);
        zbus::block_on(publish(&tray.bus, &tray.shown, &projects))?;
    }
}

async fn put_on_bus(table: &Arc<Table>, projects: &[Project]) -> zbus::Result<Tray> {
    let shown = Arc::new(Mutex::new(Shown {
        revision: 1,
        root: menu::menu(projects),
    }));
    let served = DbusMenu {
        shown: Arc::clone(&shown),
        table: Arc::clone(table),
    };
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let bus = Builder::session()
        .name(name.clone())
        .serve_at(item::PATH, item::Item)
        .serve_at(dbusmenu::PATH, served)
        .build()
        .await?;
    follow_watcher(bus.clone(), name);
    Ok(Tray { bus, shown })
}

async fn publish(bus: &Connection, shown: &Mutex<Shown>, projects: &[Project]) -> zbus::Result<()> {
    let revision = {
        let mut shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
        shown.revision = shown.revision.wrapping_add(1);
        shown.root = menu::menu(projects);
        shown.revision
    };
    let changed = (revision, menu::ROOT);
    bus.emit_signal(
        None::<()>,
        dbusmenu::PATH,
        dbusmenu::INTERFACE,
        "LayoutUpdated",
        &changed,
    )
    .await
}

/// Gives the icon to the bar, and again to each one that starts later.
fn follow_watcher(bus: Connection, name: String) {
    spawn("services-tray-bar", move || {
        zbus::block_on(async {
            let daemon = DBusProxy::new(&bus).await?;
            // Before the first try, so that no bar slips between.
            let only_watcher = [(0, WATCHER)];
            let mut owners = daemon
                .receive_name_owner_changed_with_args(&only_watcher)
                .await?;
            register(&bus, &name).await;
            while let Some(changed) = owners.next().await {
                if changed.args()?.new_owner().is_some() {
                    register(&bus, &name).await;
                }
            }
            Ok(())
        })
    });
}

async fn register(bus: &Connection, name: &str) {
    let asked = bus
        .call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &name,
        )
        .await;
    if let Err(err) = asked {
        note(&format!("no bar shows the tray icon yet: {err}"));
    }
}
