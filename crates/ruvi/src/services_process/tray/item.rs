//! The icon as a bar reads it (`org.kde.StatusNotifierItem`).

use zbus::ObjectPath;
use zbus::interface;

use super::dbusmenu;
use super::icon::{Pixmap, pixmaps};

pub(super) const PATH: &str = "/StatusNotifierItem";
const TITLE: &str = "Ruvi";
const TOOLTIP: &str = "Ruvi is running in the background";

pub(super) struct Item;

// The bus asks the object for each value, though they never change.
#[expect(
    clippy::unused_self,
    unused_variables,
    reason = "the shape D-Bus gives them"
)]
#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &'static str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "ruvi"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        TITLE
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        pixmaps()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (&str, Vec<Pixmap>, &str, &str) {
        ("", Vec::new(), TOOLTIP, "")
    }

    /// A click opens the menu: there is nothing else to open.
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(dbusmenu::PATH)
    }

    fn context_menu(&self, x: i32, y: i32) {}

    fn activate(&self, x: i32, y: i32) {}

    fn secondary_activate(&self, x: i32, y: i32) {}

    fn scroll(&self, delta: i32, orientation: &str) {}
}
