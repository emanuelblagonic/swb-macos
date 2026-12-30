//! The menu bar, the context menu and the URLs of other applications on macOS
//! (`swb-macos`, ADR 0162).

use std::rc::Rc;

use swb_engine::{
    ChoiceItem, ChoiceRequest, ChosenFile, DateFormat, Dialog, DialogAnswer, DialogHandler,
    DialogKind, FileRequest, NewWindow, Picked, PickerKind, PickerRequest, Url, read_files,
};
use swb_macos::{
    Application, DatePanel, Item, Line, Menu, Panel, Pick, Picker, Question, Standard,
};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::window::WindowAttributes;

use super::command::{Command, TABLE};
use super::host::ContextMenu;
use super::profile::{MenuLists, Profile};
use super::{App, UserEvent};
use crate::url_input::{parse_address, search_url};

/// The first numbers of the menu items of tabs, of the last pages and of
/// bookmarks.
const TAB_IDS: u32 = 1000;
const RECENT_IDS: u32 = 2000;
const BOOKMARK_IDS: u32 = 3000;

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
    app: Rc<Application>,
    /// The panels for dates and colors.
    picker: Picker,
    /// What the menu bar shows.
    shown: Option<MenuState>,
    /// What the items of the open context menu act on.
    context: Context,
}

/// The most characters and lines of a dialog: the panel has no scrollbar.
const DIALOG_CHARS: usize = 1500;
const DIALOG_LINES: usize = 20;

/// The most characters of the default text of a `prompt()`.
const MAX_DEFAULT: usize = 10_000;

/// The part of the text of a script that fits in a panel.
fn dialog_text(message: &str) -> String {
    let cut = message.chars().nth(DIALOG_CHARS).is_some();
    // All that AppKit takes for the end of a line.
    let line_end = |c| {
        matches!(
            c,
            '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    let start: String = message
        .replace("\r\n", "\n")
        .chars()
        .take(DIALOG_CHARS)
        .map(|c| if line_end(c) { '\n' } else { c })
        .collect();
    let mut lines: Vec<&str> = start.split('\n').collect();
    let long = lines.len() > DIALOG_LINES;
    lines.truncate(DIALOG_LINES);
    let mut text = lines.join("\n");
    if cut || long {
        text.push('\u{2026}');
    }
    text
}

/// Asks the user what a script asks. The title names the site: the text is not swb's.
fn ask_for_page(app: &Application, dialog: &Dialog<'_>) -> DialogAnswer {
    let title = match dialog.origin {
        Some(origin) => format!("{} says", dialog_text(origin)),
        None => "This page says".to_owned(),
    };
    let (mut buttons, field) = match dialog.kind {
        DialogKind::Alert => (vec!["OK"], None),
        DialogKind::Confirm => (vec!["OK", "Cancel"], None),
        DialogKind::Prompt { default } => {
            let end = default.char_indices().nth(MAX_DEFAULT).map(|(at, _)| at);
            let shown = end.and_then(|end| default.get(..end)).unwrap_or(default);
            (vec!["OK", "Cancel"], Some(shown))
        }
    };
    let block = buttons.len();
    if dialog.may_block {
        buttons.push("Block Dialogs");
    }
    let answer = app.ask(&Question {
        text: &title,
        detail: &dialog_text(dialog.message),
        buttons: &buttons,
        field,
    });
    DialogAnswer {
        accepted: (answer.button == 0).then(|| answer.text.unwrap_or_default()),
        block: dialog.may_block && answer.button == block,
    }
}

/// What the panel for files lets the user choose: extensions and the type identifiers of
/// macOS. Empty (all files) if swb does not know one of the kinds that the page names.
fn panel_kinds(accept: &[String]) -> Vec<String> {
    let mut kinds = Vec::new();
    for kind in accept {
        let before = kinds.len();
        match kind.as_str() {
            "image/*" => kinds.push("public.image".to_owned()),
            "audio/*" => kinds.push("public.audio".to_owned()),
            "video/*" => kinds.push("public.movie".to_owned()),
            kind => match kind.strip_prefix('.') {
                // The panel takes no extension with a dot ("tar.gz"), only its end.
                Some(extension) => kinds.extend(extension.rsplit('.').next().map(str::to_owned)),
                None => kinds.extend(FileRequest::extensions_of(kind).map(str::to_owned)),
            },
        }
        if kinds.len() == before {
            return Vec::new();
        }
    }
    kinds.retain(|kind| !kind.is_empty());
    kinds
}

/// The width of the place for the check mark, and the height of a line, of a menu of
/// macOS in points.
const CHECK_MARK: f32 = 12.0;
const CHOICE_LINE: f32 = 24.0;

fn choice_line(item: &ChoiceItem) -> Line {
    match item {
        ChoiceItem::Option {
            index,
            label,
            enabled,
            selected,
            grouped,
        } => Line {
            title: label.clone(),
            id: enabled.then_some(*index),
            checked: *selected,
            indented: *grouped,
            separator: false,
        },
        ChoiceItem::Group(label) => Line {
            title: label.clone(),
            ..Line::default()
        },
        ChoiceItem::Separator => Line {
            separator: true,
            ..Line::default()
        },
    }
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
    /// Shows the dialogs of scripts.
    pub(super) fn dialogs(&self) -> DialogHandler {
        let app = Rc::clone(&self.app);
        Rc::new(move |dialog| ask_for_page(&app, dialog))
    }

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
        let picked = proxy.clone();
        let picker = Picker::new(move |request, pick| {
            let _ = picked.send_event(UserEvent::Picked(request, pick));
        })?;
        let (date, time) = swb_macos::date_patterns();
        match DateFormat::from_patterns(&date, &time) {
            Some(format) => swb_engine::set_date_format(format),
            None => log::warn!("the format of dates is unknown: {date:?}"),
        }
        Some(Native {
            app: Rc::new(app),
            picker,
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
            starred: self.toolbar.look.starred,
            keeps: self.profile.is_some(),
            can_restore: self.profile.as_ref().is_some_and(Profile::has_last_session),
            lists: self
                .profile
                .as_ref()
                .map(Profile::menu_lists)
                .unwrap_or_default(),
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
        } else if let Some(url) = self.listed_page(id) {
            self.toolbar.focused = false;
            self.page.navigate(url);
            self.sync_address();
        } else if let Some(command) = from_id(id) {
            self.run_command(event_loop, command);
        }
    }

    /// The page of an item in the History or Bookmarks menu.
    fn listed_page(&self, id: u32) -> Option<Url> {
        let lists = &self.native.as_ref()?.shown.as_ref()?.lists;
        let (url, _) = if id >= BOOKMARK_IDS {
            lists.bookmarks.get((id - BOOKMARK_IDS) as usize)?
        } else {
            lists.recent.get(id.checked_sub(RECENT_IDS)? as usize)?
        };
        Url::parse(url).ok()
    }

    /// The files that the user chooses for the page; `None` if they cancel, or if swb cannot
    /// read what they chose (it says so).
    pub(super) fn ask_for_files(&self, request: &FileRequest) -> Option<Vec<ChosenFile>> {
        let app = &self.native.as_ref()?.app;
        let paths = app.choose_files(request.multiple, &panel_kinds(&request.accept))?;
        match read_files(&paths) {
            Ok(files) => Some(files),
            Err(e) => {
                self.say_files_refused(&e.to_string());
                None
            }
        }
    }

    /// The page has no room for the files that the user chose.
    pub(super) fn say_files_too_large(&self) {
        self.say_files_refused(
            "The page holds too many files already. Load it again to free them.",
        );
    }

    fn say_files_refused(&self, detail: &str) {
        if let Some(native) = &self.native {
            native.app.ask(&Question {
                text: "The files cannot be used",
                detail,
                buttons: &["OK"],
                field: None,
            });
        }
    }

    /// Shows the list of a select over it, and returns the option that the user chose.
    pub(super) fn choose(&self, request: &ChoiceRequest) -> Option<usize> {
        let (native, gfx) = (self.native.as_ref()?, self.gfx.as_ref()?);
        let lines: Vec<Line> = request.items.iter().map(choice_line).collect();
        let rect = self.page_rect_in_window(request.rect);
        // The text of the selected line covers the text of the select.
        let x = rect.x - CHECK_MARK;
        let y = rect.y + rect.height / 2.0 - CHOICE_LINE / 2.0;
        let at = (f64::from(x), f64::from(y));
        let width = f64::from(rect.width + CHECK_MARK);
        native.app.choose(&*gfx.window, &lines, at, width)
    }

    /// Shows the panel for a date or a color at its field in the page of the tab `id`.
    pub(super) fn show_picker(&mut self, id: u32, request: &PickerRequest) {
        self.end_lock();
        // The page already counts the panel before as closed; `show` closes it.
        self.picking = None;
        let (Some(native), Some(gfx)) = (&self.native, &self.gfx) else {
            return;
        };
        let panel = match &request.kind {
            PickerKind::Color(color) => Panel::Color(*color),
            PickerKind::Date(date) => Panel::Date(DatePanel {
                day: date.day,
                time: date.time,
                value: date.value,
                min: date.min,
                max: date.max,
            }),
        };
        let rect = self.page_rect_in_window(request.rect);
        let place = [rect.x, rect.y, rect.width, rect.height].map(f64::from);
        let request = request.id;
        if native.picker.show(&*gfx.window, place, (request, &panel)) {
            self.picking = Some((id, request));
        } else {
            self.page
                .tell(move |h| h.page.give_picked(request, Picked::Closed));
        }
    }

    /// Closes the panel for a date or a color.
    pub(super) fn close_picker(&mut self) {
        if let Some(native) = &self.native {
            native.picker.close();
        }
        // Going to another tab closes the panel: its page is the one that shows.
        let active = self.tabs.slots.active_id();
        if let Some((_, request)) = self.picking.take().filter(|&(tab, _)| tab == active) {
            self.page
                .tell(move |h| h.page.give_picked(request, Picked::Closed));
        }
    }

    /// The user did `pick` in the panel for the request `request`.
    pub(super) fn picked(&mut self, request: u32, pick: Pick) {
        // What comes from the panel before the open one is late.
        if self.picking != Some((self.tabs.slots.active_id(), request)) {
            return;
        }
        let picked = match pick {
            Pick::Color(color) => Picked::Color(color),
            Pick::Time(time) => Picked::Time(time),
            Pick::Nothing => Picked::Nothing,
            Pick::Closed => {
                self.picking = None;
                Picked::Closed
            }
        };
        self.page.tell(move |h| h.page.give_picked(request, picked));
    }

    /// Clears the data of the browser if the user confirms it.
    pub(super) fn ask_to_clear_data(&mut self) {
        let Some(native) = &self.native else {
            return;
        };
        let answer = native.app.ask(&Question {
            text: "Clear the history and the data of all sites?",
            detail: "swb forgets the pages that you visited, and all sites sign you out. \
                     Bookmarks and downloaded files stay. This cannot be undone.",
            buttons: &["Cancel", "Clear"],
            field: None,
        });
        if answer.button == 1 {
            self.clear_data();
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

    /// Shows the context menu for a press of the secondary button in the page. The
    /// release goes to the menu: the page gets it here.
    pub(super) fn show_context_menu(&mut self, menu: ContextMenu) {
        let ContextMenu {
            at: (x, y),
            link,
            window,
            selection,
            editing,
        } = menu;
        let context = Context {
            link,
            window,
            selection,
        };
        let items = context_items(
            &context,
            editing,
            (self.page.can_go_back(), self.page.can_go_forward()),
        );
        let (Some(native), Some(gfx)) = (&mut self.native, &self.gfx) else {
            return;
        };
        native.context = context;
        native
            .app
            .show_context_menu(&*gfx.window, &items, (f64::from(x), f64::from(y)));
        self.release_secondary_button();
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
    if (TAB_IDS..RECENT_IDS).contains(&id) {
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
    /// The page is a bookmark.
    pub(super) starred: bool,
    /// The browser has a profile.
    pub(super) keeps: bool,
    pub(super) can_restore: bool,
    pub(super) lists: Rc<MenuLists>,
}

/// Items for pages, with the numbers from `first`.
fn pages(pages: &[(String, String)], first: u32) -> impl Iterator<Item = Item> {
    pages
        .iter()
        .zip(first..)
        .map(|((url, title), id)| Item::Command {
            title: shortened(if title.is_empty() { url } else { title }, 60),
            id,
            key: "",
            shift: false,
            option: false,
            enabled: true,
            checked: false,
        })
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
        command(Command::ShowDownloads),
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
    let mut history = vec![
        checked(Command::Back, state.can_go_back, false),
        checked(Command::Forward, state.can_go_forward, false),
        Item::Separator,
        checked(Command::ReopenSession, state.can_restore, false),
        Item::Separator,
    ];
    history.extend(pages(&state.lists.recent, RECENT_IDS));
    if !state.lists.recent.is_empty() {
        history.push(Item::Separator);
    }
    history.push(command(Command::ClearData));
    let mut bookmarks = vec![
        checked(Command::Bookmark, state.keeps, state.starred),
        Item::Separator,
    ];
    bookmarks.extend(pages(&state.lists.bookmarks, BOOKMARK_IDS));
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
                command(Command::ReloadAroundCache),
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
        menu("History", history),
        menu("Bookmarks", bookmarks),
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
