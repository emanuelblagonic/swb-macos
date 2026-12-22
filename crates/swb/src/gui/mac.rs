//! The menu bar, the context menu and the URLs of other applications on macOS
//! (`swb-macos`, ADR 0062).

use swb_engine::{NewWindow, Url};
use swb_macos::{Application, Item, Menu, Standard};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::WindowAttributes;

use super::command::{Command, TABLE};
use super::{App, UserEvent};
use crate::url_input::{parse_address, search_url};

/// The first number of the menu items of tabs.
const TAB_IDS: u32 = 1000;

/// The window with the page's area under a transparent title bar.
pub(super) fn window_attributes(attributes: WindowAttributes) -> WindowAttributes {
    attributes
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_min_inner_size(winit::dpi::LogicalSize::new(420.0, 300.0))
}

/// The application as macOS sees it.
pub(super) struct Native {
    app: Application,
    /// What the menu bar shows.
    shown: Option<MenuState>,
    /// What the items of the open context menu act on.
    context: Context,
}

/// What a context menu acts on.
#[derive(Default)]
struct Context {
    link: Option<Url>,
    /// The link as a new tab, if the page may open it.
    window: Option<NewWindow>,
    selection: String,
}

/// The items of the context menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ContextItem {
    OpenLink,
    CopyLink,
    Search,
}

const CONTEXT_ITEMS: [(u32, ContextItem); 3] = [
    (500, ContextItem::OpenLink),
    (501, ContextItem::CopyLink),
    (502, ContextItem::Search),
];

impl Native {
    /// Call it before the event loop runs: a URL that starts the application comes
    /// early.
    pub(super) fn new(proxy: &EventLoopProxy<UserEvent>) -> Option<Native> {
        let (menu, url) = (proxy.clone(), proxy.clone());
        // The event loop may already be gone at shutdown.
        let app = Application::new(
            move |id| {
                let _ = menu.send_event(UserEvent::Menu(id));
            },
            move |text| {
                let _ = url.send_event(UserEvent::OpenUrl(text));
            },
        )?;
        Some(Native {
            app,
            shown: None,
            context: Context::default(),
        })
    }
}

impl App {
    /// Shows the state of the browser in the menu bar if it changed.
    pub(super) fn sync_menu(&mut self) {
        let state = MenuState {
            can_go_back: self.page.can_go_back(),
            can_go_forward: self.page.can_go_forward(),
            can_reopen: self.tabs.can_reopen(),
            javascript: self.page.javascript(),
            tabs: self
                .toolbar
                .look
                .tabs
                .iter()
                .map(|t| t.title.clone())
                .collect(),
            active: self.toolbar.look.active,
        };
        let Some(native) = &mut self.native else {
            return;
        };
        if native.shown.as_ref() != Some(&state) {
            if native.shown.is_none() {
                native.app.take_urls();
            }
            native.app.set_menu_bar(&menus(&state));
            native.shown = Some(state);
        }
    }

    /// The user chose a menu item.
    pub(super) fn run_menu(&mut self, event_loop: &ActiveEventLoop, id: u32) {
        let context = CONTEXT_ITEMS.iter().find(|item| item.0 == id);
        if let Some(&(_, item)) = context {
            self.run_context_item(item);
        } else if let Some(command) = from_id(id) {
            self.run_command(event_loop, command);
        }
    }

    fn run_context_item(&mut self, item: ContextItem) {
        let Some(native) = &mut self.native else {
            return;
        };
        let context = std::mem::take(&mut native.context);
        match item {
            ContextItem::OpenLink => {
                if let Some(window) = context.window {
                    self.open_window(window);
                }
            }
            ContextItem::CopyLink => {
                if let Some(link) = context.link {
                    self.copy(link.as_str().to_owned(), false);
                }
            }
            ContextItem::Search => {
                if let Some(url) = search_url(&context.selection) {
                    self.open_tab(url);
                }
            }
        }
    }

    /// Another application opens a URL (or macOS a file).
    pub(super) fn open_from_outside(&mut self, text: &str) {
        match parse_address(text) {
            Ok(url) if matches!(url.scheme(), "http" | "https" | "file") => self.open_tab(url),
            Ok(url) => log::warn!("not opened: a URL with the scheme {}", url.scheme()),
            Err(e) => log::warn!("not opened: {e}"),
        }
        if let Some(gfx) = &self.gfx {
            gfx.window.focus_window();
        }
    }

    /// Shows the context menu for a press of the secondary button in the page at
    /// (x, y), in CSS px of the window, unless the page canceled it.
    /// Returns true if the menu was open.
    pub(super) fn show_context_menu(&mut self, x: f32, y: f32) -> bool {
        if !self.page.allows_context_menu() {
            return false;
        }
        let context = Context {
            link: self.page.hovered_link().cloned(),
            window: self.page.hovered_link_window(),
            selection: self.page.selected_text().trim().to_owned(),
        };
        let editing = self.page.has_editable_focus();
        let items = context_items(
            &context,
            editing,
            (self.page.can_go_back(), self.page.can_go_forward()),
        );
        let (Some(native), Some(gfx)) = (&mut self.native, &self.gfx) else {
            return false;
        };
        native.context = context;
        native
            .app
            .show_context_menu(&*gfx.window, &items, (f64::from(x), f64::from(y)));
        true
    }
}

fn context_items(context: &Context, editing: bool, (back, forward): (bool, bool)) -> Vec<Item> {
    let own = |title: String, item: ContextItem| Item::Command {
        title,
        id: CONTEXT_ITEMS
            .iter()
            .find(|row| row.1 == item)
            .map_or(0, |row| row.0),
        key: "",
        shift: false,
        option: false,
        enabled: true,
        checked: false,
    };
    let mut items = Vec::new();
    if context.link.is_some() {
        if context.window.is_some() {
            items.push(own(
                "Open Link in New Tab".to_owned(),
                ContextItem::OpenLink,
            ));
        }
        items.push(own("Copy Link".to_owned(), ContextItem::CopyLink));
    }
    if !context.selection.is_empty() || editing {
        if !items.is_empty() {
            items.push(Item::Separator);
        }
        let selected = !context.selection.is_empty();
        if editing {
            items.push(checked(Command::Cut, selected, false));
        }
        items.push(checked(Command::Copy, selected, false));
        if editing {
            items.push(command(Command::Paste));
            items.push(command(Command::SelectAll));
        } else {
            let text = shortened(&context.selection, 30);
            items.push(own(format!("Search for “{text}”"), ContextItem::Search));
        }
    }
    if items.is_empty() {
        items.push(checked(Command::Back, back, false));
        items.push(checked(Command::Forward, forward, false));
        items.push(command(Command::Reload));
    }
    items
}

/// The first `count` characters of `text` on one line, with an ellipsis if there are
/// more.
fn shortened(text: &str, count: usize) -> String {
    let line = text.replace(['\n', '\r', '\t'], " ");
    if line.chars().count() > count {
        line.chars().take(count - 1).chain(['…']).collect()
    } else {
        line
    }
}

/// The number of the command's menu item.
fn id_of(command: Command) -> u32 {
    match command {
        Command::SelectTab(index) => TAB_IDS + index,
        _ => TABLE
            .iter()
            .position(|row| row.0 == command)
            .map_or(0, |k| k as u32 + 1),
    }
}

/// The command of a menu item.
fn from_id(id: u32) -> Option<Command> {
    if id >= TAB_IDS {
        return Some(Command::SelectTab(id - TAB_IDS));
    }
    let index = id.checked_sub(1)? as usize;
    TABLE.get(index).map(|row| row.0)
}

/// What the menu bar shows of the state of the browser.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MenuState {
    pub(super) can_go_back: bool,
    pub(super) can_go_forward: bool,
    pub(super) can_reopen: bool,
    pub(super) javascript: bool,
    /// The titles of the tabs and the active one.
    pub(super) tabs: Vec<String>,
    pub(super) active: usize,
}

fn command(command: Command) -> Item {
    checked(command, true, false)
}

fn checked(command: Command, enabled: bool, checked: bool) -> Item {
    let (title, key, shift, option) = TABLE
        .iter()
        .find(|row| row.0 == command)
        .map_or(("", "", false, false), |r| (r.1, r.2, r.3, r.4));
    Item::Command {
        title: title.to_owned(),
        id: id_of(command),
        key,
        shift,
        option,
        enabled,
        checked,
    }
}

/// The menu bar.
pub(super) fn menus(state: &MenuState) -> Vec<Menu> {
    let menu = |title: &str, items: Vec<Item>| Menu {
        title: title.to_owned(),
        items,
    };
    let mut window = vec![
        Item::Standard(Standard::Minimize),
        Item::Standard(Standard::Zoom),
        Item::Separator,
        command(Command::NextTab),
        command(Command::PreviousTab),
        Item::Separator,
    ];
    window.extend(
        state
            .tabs
            .iter()
            .enumerate()
            .map(|(k, title)| Item::Command {
                title: shortened(title, 60),
                id: TAB_IDS + 100 + k as u32,
                key: "",
                shift: false,
                option: false,
                enabled: true,
                checked: k == state.active,
            }),
    );
    vec![
        menu(
            "swb",
            vec![
                Item::Standard(Standard::Hide),
                Item::Standard(Standard::HideOthers),
                Item::Standard(Standard::ShowAll),
                Item::Separator,
                command(Command::Quit),
            ],
        ),
        menu(
            "File",
            vec![
                command(Command::NewTab),
                command(Command::FocusAddress),
                Item::Separator,
                checked(Command::ReopenTab, state.can_reopen, false),
                command(Command::CloseTab),
            ],
        ),
        menu(
            "Edit",
            vec![
                command(Command::Cut),
                command(Command::Copy),
                command(Command::Paste),
                command(Command::SelectAll),
                Item::Separator,
                command(Command::Find),
                command(Command::FindNext),
                command(Command::FindPrevious),
            ],
        ),
        menu(
            "View",
            vec![
                command(Command::Reload),
                Item::Separator,
                command(Command::ZoomIn),
                command(Command::ZoomOut),
                command(Command::ZoomReset),
                Item::Separator,
                checked(Command::ToggleJavaScript, true, state.javascript),
                Item::Separator,
                Item::Standard(Standard::FullScreen),
            ],
        ),
        menu(
            "History",
            vec![
                checked(Command::Back, state.can_go_back, false),
                checked(Command::Forward, state.can_go_forward, false),
            ],
        ),
        menu("Window", window),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_own_menu_number() {
        for row in TABLE {
            assert_eq!(from_id(id_of(row.0)), Some(row.0), "{}", row.1);
        }
        assert_eq!(from_id(0), None);
        assert_eq!(from_id(999), None);
        assert_eq!(from_id(1103), Some(Command::SelectTab(103)));
    }

    #[test]
    fn the_context_menu_follows_what_is_under_the_pointer() {
        let titles = |context: &Context, editing| -> Vec<String> {
            context_items(context, editing, (true, false))
                .iter()
                .filter_map(|item| match item {
                    Item::Command { title, .. } => Some(title.clone()),
                    _ => None,
                })
                .collect()
        };
        let mut context = Context::default();
        assert_eq!(titles(&context, false), ["Back", "Forward", "Reload"]);
        assert_eq!(
            titles(&context, true),
            ["Cut", "Copy", "Paste", "Select All"]
        );
        context.link = Url::parse("https://a.test/").ok();
        context.selection = "a\nb".to_owned();
        assert_eq!(
            titles(&context, false),
            ["Copy Link", "Copy", "Search for “a b”"]
        );
    }
}
