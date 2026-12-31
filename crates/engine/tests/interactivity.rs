//! Inert elements and the focus against Chrome 159 (ADR 0211): dialogs and popovers that leave the
//! top layer, the `inert` attribute, and the focus when elements hide or dialogs close.

#![allow(clippy::unwrap_used)] // Test code.

mod common;

use common::script_lines::compare;

macro_rules! data {
    ($test:ident, $name:literal, $departures:expr) => {
        #[test]
        fn $test() {
            compare(
                include_str!(concat!("data/", $name, ".html")),
                include_str!(concat!("data/", $name, ".js")),
                include_str!(concat!("data/", $name, ".txt")),
                $departures,
            );
        }
    };
}

data!(dialogs_and_popovers_leave, "dialogs-leaving", &[]);
data!(
    dialogs_that_leave_are_inert,
    "dialogs-leaving-styles",
    // Chrome keeps `user-select: text` of `dialog:modal` while the dialog leaves.
    &[("closing", "auto | auto | text", "auto | auto | auto")]
);
data!(
    elements_that_a_transition_shows_are_inert,
    "hidden-shown-by-transition",
    // `innerText` of the contents of a closed `details` that a transition shows.
    &[("details", "text \"\"", "text \"x\"")]
);
data!(animations_of_hidden_elements, "hidden-with-animation", &[]);
data!(the_inert_attribute, "inert", &[]);
data!(inert_in_the_cascade, "inert-cascade", &[]);
data!(a_removed_dialog_leaves_a_live_page, "dialog-removed", &[]);
data!(
    a_removed_dialog_leaves_a_live_page_after_queries,
    "dialog-removed-queries",
    &[]
);
data!(focus_of_elements_just_hidden, "focus-after-close", &[]);
data!(
    the_focused_element_hides,
    "focus-of-hidden",
    // swb takes the focus from a disabled element at once (measured in Chromium 148).
    &[
        ("disabled", "= b", "= body"),
        ("disabled focus", "= b", "= body"),
    ]
);
data!(
    observers_see_into_shadow_trees,
    "observers-in-shadow-trees",
    &[]
);
data!(dialogs_give_the_focus_back, "focus-of-dialogs", &[]);
