# Tray icon

Ruvi's icon in the system's tray, with its menu, while the services of plugins run. Linux only. Pictures: `xfce4-panel` 4.18 with made-up services.

## What it is for

The services outlive Ruvi's windows. The icon shows that something still runs, whether it works, and ends it.

## States

### 1. The icon

![The icon](https://raw.githubusercontent.com/Rue0612/ruvi-media/4a1df355bcc94d97f072387b7b8d990e31f1094b/ruvi/tray-icon/icon.png)

### 2. The menu

A title, one row for each project with a service, and `Quit`. A row says `working`, `idle`, or `running` for a service that never said which.

![The menu](https://raw.githubusercontent.com/Rue0612/ruvi-media/4a1df355bcc94d97f072387b7b8d990e31f1094b/ruvi/tray-icon/menu.png)

### 3. Quitting while something may be lost

While a service works or may work, `Quit…` only opens a second item that says what will stop.

![Quitting while something works](https://raw.githubusercontent.com/Rue0612/ruvi-media/4a1df355bcc94d97f072387b7b8d990e31f1094b/ruvi/tray-icon/quit.png)

## Actions

| Action | Key |
| --- | --- |
| Open the menu | a click on the icon, as the bar does it |
| End every service | `Quit`, or `Quit…` and then the item below it |

`tray_icon = false` in `config.toml` turns the icon off (`:help tray-icon`).

## Colors

None of Ruvi's: the bar draws the menu, and the icon is Ruvi's mark in its own colors.

## Idea or terminal

Any front end keeps the menu and the two steps to stop something at work. Nothing here comes from the terminal: the icon belongs to the system.

## Choices

[Decision 0087](../decisions/0087-a-tray-icon-while-services-run.md).

## Not built yet

Other systems than Linux. GNOME shows it only with the AppIndicator extension. Not yet tried on Noctalia or KDE.
