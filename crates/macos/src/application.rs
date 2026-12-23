//! The menu bar, context menus, and the URLs that other applications open.
//!
//! An item of a menu has a number. The application gets it in its callback, on
//! the main thread, during the event that `AppKit` handles: the callback only
//! notes it for the event loop.

use std::cell::Cell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSModalResponseOK, NSOpenPanel, NSTextField, NSView,
};
use objc2_core_graphics::CGAssociateMouseAndMouseCursorPosition;
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSArray, NSPoint, NSRect, NSSize, NSString,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `kInternetEventClass` and `kAEGetURL` of Apple Events: "open this URL".
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
/// `keyDirectObject`: the parameter with the URL.
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

/// A menu with a title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    /// The title in the menu bar or of the item that opens the menu.
    pub title: String,
    /// The items, from the top.
    pub items: Vec<Item>,
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A command of the application.
    Command {
        /// The text.
        title: String,
        /// The number that the callback gets.
        id: u32,
        /// The key with Command, in lower case; empty without a key.
        key: &'static str,
        /// Shift belongs to the key.
        shift: bool,
        /// Option belongs to the key.
        option: bool,
        /// False shows the item gray.
        enabled: bool,
        /// A check mark.
        checked: bool,
    },
    /// A line.
    Separator,
    /// An action of `AppKit`.
    Standard(Standard),
    /// A menu in the menu.
    Submenu(Menu),
}

/// The actions of `AppKit` in a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard {
    /// Hides the application.
    Hide,
    /// Hides the other applications.
    HideOthers,
    /// Shows all applications.
    ShowAll,
    /// Minimizes the window.
    Minimize,
    /// Zooms the window.
    Zoom,
    /// Makes the window fullscreen and back.
    FullScreen,
}

impl Standard {
    fn parts(self) -> (&'static str, Sel, &'static str, NSEventModifierFlags) {
        let command = NSEventModifierFlags::Command;
        match self {
            Standard::Hide => ("Hide swb", sel!(hide:), "h", command),
            Standard::HideOthers => (
                "Hide Others",
                sel!(hideOtherApplications:),
                "h",
                command | NSEventModifierFlags::Option,
            ),
            Standard::ShowAll => ("Show All", sel!(unhideAllApplications:), "", command),
            Standard::Minimize => ("Minimize", sel!(performMiniaturize:), "m", command),
            Standard::Zoom => ("Zoom", sel!(performZoom:), "", command),
            Standard::FullScreen => (
                "Enter Full Screen",
                sel!(toggleFullScreen:),
                "f",
                command | NSEventModifierFlags::Control,
            ),
        }
    }
}

/// A question for the user ([`Application::ask`]).
#[derive(Clone, Copy, Debug)]
pub struct Question<'a> {
    /// The question in one line.
    pub text: &'a str,
    /// What the answers do.
    pub detail: &'a str,
    /// The titles of the buttons, from the right; the first one is the default.
    pub buttons: &'a [&'a str],
    /// The text of a field that the user can edit, if there is one.
    pub field: Option<&'a str>,
}

/// A line of a list ([`Application::choose`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The text.
    pub title: String,
    /// The number of the choice; `None` if the user cannot choose the line.
    pub id: Option<usize>,
    /// It has a check mark.
    pub checked: bool,
    /// It belongs to the title above it.
    pub indented: bool,
    /// It is a line between others, without a text.
    pub separator: bool,
}

/// The answer to a [`Question`].
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The index of the button; one past the last if the panel closed without one.
    pub button: usize,
    /// The text of the field.
    pub text: Option<String>,
}

struct Callbacks {
    /// The number of the last choice in a list ([`Application::choose`]).
    chosen: Cell<Option<usize>>,
    command: Box<dyn Fn(u32)>,
    open_url: Box<dyn Fn(String)>,
}

define_class!(
    // SAFETY: `NSObject` has no rules for subclasses, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Callbacks]
    struct Target;

    impl Target {
        #[unsafe(method(swbCommand:))]
        fn command(&self, sender: &NSMenuItem) {
            if let Ok(id) = u32::try_from(sender.tag()) {
                (self.ivars().command)(id);
            }
        }

        #[unsafe(method(swbChoose:))]
        fn choose(&self, sender: &NSMenuItem) {
            self.ivars().chosen.set(usize::try_from(sender.tag()).ok());
        }

        #[unsafe(method(swbOpenUrl:withReply:))]
        fn open_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // SAFETY: the method takes a four-character code and returns a descriptor
            // or nil.
            let url: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            if let Some(url) = url.and_then(|url| url.stringValue()) {
                (self.ivars().open_url)(url.to_string());
            }
        }
    }
);

impl Target {
    fn new(callbacks: Callbacks, main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(callbacks);
        // SAFETY: the designated initializer of `NSObject`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The application as macOS sees it: its menus and the URLs that it opens.
pub struct Application {
    target: Retained<Target>,
    main_thread: MainThreadMarker,
}

impl std::fmt::Debug for Application {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Application").finish_non_exhaustive()
    }
}

impl Application {
    /// Takes the menu commands (their numbers) and the URLs of other applications.
    /// Call it on the main thread before the event loop runs, so that the URL that
    /// started the application comes too. `None` on another thread.
    pub fn new(
        command: impl Fn(u32) + 'static,
        open_url: impl Fn(String) + 'static,
    ) -> Option<Application> {
        let main_thread = MainThreadMarker::new()?;
        let target = Target::new(
            Callbacks {
                chosen: Cell::new(None),
                command: Box::new(command),
                open_url: Box::new(open_url),
            },
            main_thread,
        );
        let app = Application {
            target,
            main_thread,
        };
        app.take_urls();
        Some(app)
    }

    /// Registers for the event "open this URL". `NSApplication` registers its own
    /// handler when it finishes launching: call it again then.
    pub fn take_urls(&self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: the target has the method with these arguments and stays alive as
        // long as `self`, whose `drop` removes the handler.
        unsafe {
            let () = msg_send![
                &*manager,
                setEventHandler: &*self.target,
                andSelector: sel!(swbOpenUrl:withReply:),
                forEventClass: GET_URL,
                andEventID: GET_URL
            ];
        };
    }

    /// Shows `menus` in the menu bar. The first one is the application's.
    pub fn set_menu_bar(&self, menus: &[Menu]) {
        let bar = NSMenu::new(self.main_thread);
        for menu in menus {
            bar.addItem(&self.submenu(menu));
        }
        NSApplication::sharedApplication(self.main_thread).setMainMenu(Some(&bar));
    }

    /// Asks the user in a panel over all windows and waits for the answer.
    pub fn ask(&self, question: &Question<'_>) -> Answer {
        // A page that locked the pointer can ask: the mouse must reach the buttons. The
        // lock ends when the window hears that it lost the focus.
        CGAssociateMouseAndMouseCursorPosition(true);
        let alert = NSAlert::new(self.main_thread);
        alert.setMessageText(&NSString::from_str(question.text));
        alert.setInformativeText(&NSString::from_str(question.detail));
        for (index, title) in question.buttons.iter().enumerate() {
            let button = alert.addButtonWithTitle(&NSString::from_str(title));
            if index == 0 && question.buttons.len() > 1 && question.field.is_none() {
                // Return and Escape choose the first button, the one that changes
                // nothing.
                button.setKeyEquivalent(&NSString::from_str("\r"));
            }
        }
        let field = question.field.map(|text| {
            let field =
                NSTextField::textFieldWithString(&NSString::from_str(text), self.main_thread);
            field.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(300.0, 24.0),
            ));
            alert.setAccessoryView(Some(&field));
            alert.window().setInitialFirstResponder(Some(&field));
            field
        });
        let response = alert.runModal();
        let button = usize::try_from(response - NSAlertFirstButtonReturn);
        let button = button.unwrap_or(question.buttons.len());
        Answer {
            button,
            text: field.map(|field| field.stringValue().to_string()),
        }
    }

    /// Lets the user choose files in the panel of macOS and waits for them. `kinds` are the
    /// files that can be chosen: extensions without a dot, or uniform type identifiers;
    /// empty for all. `None` if the user canceled.
    pub fn choose_files(&self, multiple: bool, kinds: &[String]) -> Option<Vec<PathBuf>> {
        let panel = NSOpenPanel::openPanel(self.main_thread);
        panel.setCanChooseFiles(true);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(multiple);
        if !kinds.is_empty() {
            let kinds: Vec<_> = kinds.iter().map(|kind| NSString::from_str(kind)).collect();
            // `allowedContentTypes` needs one more framework, for the same result.
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&kinds)));
        }
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        let urls = panel.URLs();
        let paths = urls.iter().filter_map(|url| url.path());
        Some(paths.map(|path| path.to_string().into()).collect())
    }

    /// Shows a context menu at (x, y), in points from the top left of the window's
    /// content, and waits until it closes. A choice goes to the callback.
    pub fn show_context_menu(&self, window: &impl HasWindowHandle, items: &[Item], at: (f64, f64)) {
        Self::pop_up(window, &self.menu("", items), None, at);
    }

    /// Shows the list `lines` with the one numbered `selected` over (x, y), in points from
    /// the top left of the window's content, `width` points wide at least, and waits until
    /// it closes. Returns the number of the line that the user chose.
    pub fn choose(
        &self,
        window: &impl HasWindowHandle,
        lines: &[Line],
        at: (f64, f64),
        width: f64,
    ) -> Option<usize> {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(self.main_thread), &NSString::new());
        menu.setAutoenablesItems(false);
        menu.setMinimumWidth(width);
        let mut first = None;
        for line in lines {
            if line.separator {
                menu.addItem(&NSMenuItem::separatorItem(self.main_thread));
                continue;
            }
            let item = self.new_item(&line.title, sel!(swbChoose:), "");
            item.setTag(line.id.and_then(|id| id.try_into().ok()).unwrap_or(-1));
            item.setEnabled(line.id.is_some());
            item.setState(isize::from(line.checked));
            item.setIndentationLevel(isize::from(line.indented));
            let target: &AnyObject = &self.target;
            // SAFETY: the target has the action's method. The item keeps a weak
            // reference to it; the target lives longer than this menu.
            unsafe { item.setTarget(Some(target)) };
            menu.addItem(&item);
            if line.checked && first.is_none() {
                first = Some(item);
            }
        }
        let chosen = &self.target.ivars().chosen;
        chosen.set(None);
        Self::pop_up(window, &menu, first.as_deref(), at);
        chosen.take()
    }

    fn pop_up(
        window: &impl HasWindowHandle,
        menu: &NSMenu,
        item: Option<&NSMenuItem>,
        at: (f64, f64),
    ) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: an `AppKit` window handle holds a valid `NSView`, which lives as
        // long as the borrow of the window; this is the main thread.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let height = view.frame().size.height;
        let y = if view.isFlipped() {
            at.1
        } else {
            height - at.1
        };
        menu.popUpMenuPositioningItem_atLocation_inView(item, NSPoint::new(at.0, y), Some(view));
    }

    fn submenu(&self, menu: &Menu) -> Retained<NSMenuItem> {
        let item = NSMenuItem::new(self.main_thread);
        item.setTitle(&NSString::from_str(&menu.title));
        item.setSubmenu(Some(&self.menu(&menu.title, &menu.items)));
        item
    }

    fn menu(&self, title: &str, items: &[Item]) -> Retained<NSMenu> {
        let title = NSString::from_str(title);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(self.main_thread), &title);
        menu.setAutoenablesItems(false);
        for item in items {
            menu.addItem(&self.item(item));
        }
        menu
    }

    fn item(&self, item: &Item) -> Retained<NSMenuItem> {
        match item {
            Item::Separator => NSMenuItem::separatorItem(self.main_thread),
            Item::Submenu(menu) => self.submenu(menu),
            Item::Standard(standard) => {
                let (title, action, key, modifiers) = standard.parts();
                let item = self.new_item(title, action, key);
                item.setKeyEquivalentModifierMask(modifiers);
                item
            }
            Item::Command {
                title,
                id,
                key,
                shift,
                option,
                enabled,
                checked,
            } => {
                let item = self.new_item(title, sel!(swbCommand:), key);
                let mut modifiers = NSEventModifierFlags::Command;
                if *shift {
                    modifiers |= NSEventModifierFlags::Shift;
                }
                if *option {
                    modifiers |= NSEventModifierFlags::Option;
                }
                item.setKeyEquivalentModifierMask(modifiers);
                item.setTag(*id as isize);
                item.setEnabled(*enabled);
                item.setState(isize::from(*checked));
                let target: &AnyObject = &self.target;
                // SAFETY: the target has the action's method. The item keeps a weak
                // reference to it; the target lives as long as the menus are used.
                unsafe { item.setTarget(Some(target)) };
                item
            }
        }
    }

    fn new_item(&self, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
        let title = NSString::from_str(title);
        let key = NSString::from_str(key);
        // SAFETY: the action is a selector with one argument, the sender.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.main_thread),
                &title,
                Some(action),
                &key,
            )
        }
    }
}

impl Drop for Application {
    fn drop(&mut self) {
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: the method takes two four-character codes.
        unsafe {
            let () =
                msg_send![&*manager, removeEventHandlerForEventClass: GET_URL, andEventID: GET_URL];
        };
        NSApplication::sharedApplication(self.main_thread).setMainMenu(None);
    }
}
