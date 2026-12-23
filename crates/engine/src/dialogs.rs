//! The simple dialogs of scripts (`alert()`, `confirm()`, `prompt()`; HTML §8.8.2,
//! <https://html.spec.whatwg.org/multipage/timers-and-user-prompts.html#simple-dialogs>).
//!
//! A front end that can ask the user gives the page a [`DialogHandler`]
//! ([`Page::set_dialogs`](crate::Page::set_dialogs)). Without one every dialog is
//! dismissed at once. The script waits while the handler runs, and so does the page.
//!
//! A document may not ask ("cannot show simple dialogs") when
//!
//! - its sandbox has no `allow-modals`,
//! - it has another origin than the page (the user would take the question for the
//!   page's), or
//! - the user blocked the dialogs of the page: from the second one on, the handler can
//!   offer this. It ends when the page goes to another origin or the user to an address.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use swb_net::Origin;
pub use swb_web::DialogKind;

/// A dialog that a script asks for.
#[derive(Clone, Copy, Debug)]
pub struct Dialog<'a> {
    /// Which function the script called.
    pub kind: DialogKind<'a>,
    /// The text; the script chose it, and it has any length.
    pub message: &'a str,
    /// The origin of the document, for example `https://example.com` (a host in its ASCII
    /// form, so that a look-alike does not pass); `None` for one that
    /// has no name for the user (a local file).
    pub origin: Option<&'a str>,
    /// Not the first dialog of the page: offer to block further ones.
    pub may_block: bool,
}

/// What the user did with a [`Dialog`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogAnswer {
    /// The user agreed; the text is that of a `prompt()`. `None`: dismissed.
    pub accepted: Option<String>,
    /// The page may not ask again.
    pub block: bool,
}

/// Shows a dialog and waits for the answer.
pub type DialogHandler = Rc<dyn Fn(&Dialog<'_>) -> DialogAnswer>;

/// The dialogs of a page, shared by its documents.
#[derive(Default)]
pub(crate) struct Dialogs {
    handler: RefCell<Option<DialogHandler>>,
    /// The serialized origin of the page's own document.
    page_origin: RefCell<String>,
    shown: Cell<bool>,
    /// A dialog was open since the last look ([`Dialogs::take_asked`]).
    asked: Cell<bool>,
    blocked: Cell<bool>,
}

impl Dialogs {
    pub(crate) fn set_handler(&self, handler: Option<DialogHandler>) {
        self.handler.replace(handler);
    }

    /// The page has a new document of `origin`. A page that asks and loads itself again
    /// does not get rid of the block, so only another origin ends it.
    pub(crate) fn page_changed(&self, origin: &Origin) {
        let origin = origin.ascii_serialization();
        if self.page_origin.replace(origin.clone()) != origin {
            self.allow();
        }
    }

    /// True if a dialog was open since the last call.
    pub(crate) fn take_asked(&self) -> bool {
        self.asked.take()
    }

    /// The user goes to an address: pages may ask again.
    pub(crate) fn allow(&self) {
        self.shown.set(false);
        self.blocked.set(false);
    }

    /// Asks the user for a document of `origin`; `top`: the page's own one. `None`:
    /// dismissed.
    pub(crate) fn ask(
        &self,
        top: bool,
        origin: &Origin,
        kind: DialogKind<'_>,
        message: &str,
    ) -> Option<String> {
        let own =
            || origin.is_tuple() && *self.page_origin.borrow() == origin.ascii_serialization();
        if self.blocked.get() || !(top || own()) {
            return None;
        }
        let handler = self.handler.borrow().clone()?;
        let name = origin.is_tuple().then(|| origin.ascii_serialization());
        self.asked.set(true);
        let answer = handler(&Dialog {
            kind,
            message,
            origin: name.as_deref(),
            may_block: self.shown.replace(true),
        });
        self.blocked.set(answer.block);
        answer.accepted
    }
}
