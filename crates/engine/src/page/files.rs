//! The file chooser: a click on a file input, `input.click()` and
//! `input.showPicker()`.
//!
//! A front end that has a panel for files turns this on
//! ([`Page::set_chooses_files`]), takes the request of the page after its calls
//! into it ([`Page::take_file_request`]) and gives the files
//! ([`Page::give_files`]). Without it a file input does nothing.
//!
//! A script needs a transient activation of the user, and the answer of the
//! user consumes it: a page cannot open one panel after the other.
//! <https://html.spec.whatwg.org/multipage/input.html#show-the-picker,-if-applicable>

use std::sync::Arc;

use swb_dom::NodeId;
use swb_net::ClientId;
use swb_web::ChosenFile;

use super::Page;
use crate::forms::files::FileRequest;
use crate::frames::FrameId;

/// The state of the file chooser of a page.
#[derive(Debug, Default)]
pub(super) struct FileChooser {
    enabled: bool,
    /// The request that the front end did not take yet.
    asked: Option<FileRequest>,
    /// The input that gets the files. The client is the one of its document.
    target: Option<(FrameId, ClientId, NodeId)>,
}

impl FileChooser {
    /// The input of `frame` that waits for its files.
    pub(super) fn waiting_input(&self, frame: FrameId) -> Option<NodeId> {
        let (_, _, node) = self.target.filter(|(of, ..)| *of == frame)?;
        Some(node)
    }
}

impl Page {
    /// Says whether the front end lets the user choose files. Off by default.
    pub fn set_chooses_files(&mut self, enabled: bool) {
        self.file_chooser.enabled = enabled;
    }

    /// The files that the page asks for. The front end answers with
    /// [`Page::give_files`].
    pub fn take_file_request(&mut self) -> Option<FileRequest> {
        self.file_chooser.asked.take()
    }

    /// A script shows the picker of the control `node` of `frame`.
    pub(super) fn show_picker(&mut self, frame: FrameId, node: NodeId) {
        if !self.ask_files(frame, node) {
            self.in_frame(frame, |page| page.ask_choice(node) || page.ask_picker(node));
        }
    }

    /// The input `node` of `frame` asks for files. Returns true if the front end
    /// will show its panel.
    pub(super) fn ask_files(&mut self, frame: FrameId, node: NodeId) -> bool {
        let now = self.clock.now();
        if !self.file_chooser.enabled || self.file_chooser.asked.is_some() {
            return false;
        }
        if !self.frames.has_transient_activation(frame, now) {
            log::warn!("a file chooser needs a click or a key of the user");
            return false;
        }
        let doc = if frame == self.active_frame {
            self.doc.as_deref()
        } else {
            self.doc_of(frame)
        };
        let Some(doc) = doc.filter(|doc| doc.is_file_input(node)) else {
            return false;
        };
        let Some(request) = FileRequest::of(&doc.dom, node) else {
            return false;
        };
        self.file_chooser.target = Some((frame, doc.client, node));
        self.file_chooser.asked = Some(request);
        true
    }

    /// The user chose `files` for the last request, or `None` if they closed the
    /// panel. False if the files need more memory than a page can have; the page gets
    /// `cancel` then.
    pub fn give_files(&mut self, files: Option<Vec<ChosenFile>>) -> bool {
        let Some((frame, client, node)) = self.file_chooser.target.take() else {
            return true;
        };
        self.frames.activations.consume();
        let fits = self.in_frame(frame, |page| {
            let doc = page.doc.as_deref_mut().filter(|doc| doc.client == client)?;
            if !doc.is_file_input(node) {
                return None;
            }
            // The same files again are no change.
            let old = doc.forms.value().files(node);
            let files = files.filter(|files| !old.iter().map(|old| &**old).eq(files));
            let (kinds, fits): (&[&'static str], bool) = match files {
                None => (&["cancel"], true),
                Some(files) => {
                    let forms = doc.forms.value_mut();
                    let before = forms.files(node);
                    if forms.set_files(&doc.dom, node, files.into_iter().map(Arc::new).collect()) {
                        page.control_changed();
                        (&["input", "change"], true)
                    } else {
                        forms.set_files(&doc.dom, node, before);
                        (&["cancel"], false)
                    }
                }
            };
            if page.script_input() {
                page.run_task(|script| script.files_chosen(node, kinds));
            }
            Some(fits)
        });
        fits.flatten().unwrap_or(true)
    }
}
