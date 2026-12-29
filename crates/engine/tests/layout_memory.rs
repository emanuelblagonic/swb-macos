//! Layouts that take results of the layout before (ADR 0190), in a page that
//! lives: scripts change styles, content and form values and read sizes, the
//! user types and scrolls, the viewport and the zoom change, and paint-only
//! refreshes come in between. With the check mode on (debug builds), every
//! such layout is compared with one from nothing, and every paint-only frame
//! too; the counters say that this happened.

#![cfg(debug_assertions)]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, NodeId, Page, PageClock, Size, Url};

mod common;
use common::{CASE_PAGE, OnePage, new_page, on_page_thread, render_viewport, value};

const HTML: &str = "<!DOCTYPE html><style>
  body { margin: 0; font: 16px/20px sans-serif }
  .on .c { color: red } .wide .w { padding: 3px } .c:hover { color: blue }
  .row { display: flex; gap: 4px } .grid { display: grid; grid-template-columns: 1fr 2fr }
  .cols { columns: 2 } .abs { position: absolute; right: 0; top: 10px }
  .list { counter-reset: n } .list p::before { counter-increment: n; content: counter(n) ' ' }
  @container (min-width: 300px) { .q { color: green } }
  </style>
  <p id=first class=c>first <b>bold</b></p>
  <div class=row><div class=w><p class=c>one</p></div><div style='container-type:inline-size;flex:1'>
  <p class='q w'>two</p></div></div>
  <div class=grid><p class=w>three</p><p class=c>four <span class=abs>placed</span></p></div>
  <div class=list><p>a</p><p class=c>b</p></div>
  <div class=cols><p class=w>one two three four five six seven</p><p class=c>eight nine ten</p></div>
  <input id=field value=text class=w> <textarea id=area rows=2>a\nb\nc\nd\ne</textarea>
  <svg id=svg width=40 height=20><path class=c d='M0 0h20v10z'/></svg>
  <div id=more></div><table class=w><tr><td class=c>cell<td id=cell>cell</table>
  <p id=last>last</p>";

/// The changes: each one is followed by a frame or by a read of a size.
const CHANGES: [&str; 22] = [
    "document.body.className = 'on'",
    "document.body.className = 'on wide'",
    "document.body.className = 'wide'",
    "document.body.className = ''",
    "first.style.marginTop = '5px'",
    "first.firstChild.data = 'other text '",
    "first.style.marginTop = ''; last.style.color = 'red'",
    "more.innerHTML = '<p>new</p><div class=row><p class=c>new</p></div>'",
    "more.firstChild.remove()",
    "more.prepend(last)",
    "document.body.append(last)",
    "more.textContent = ''",
    "field.value = 'a longer value than before'",
    "field.focus(); field.setSelectionRange(3, 3)",
    "area.value += '\\nf\\ng'; area.scrollTop = 30",
    "area.focus()",
    "svg.firstElementChild.setAttribute('d', 'M0 0h9v9z')",
    "svg.firstElementChild.style.strokeWidth = '3'",
    "document.querySelector('.row').style.display = 'block'",
    "document.querySelector('.row').style.display = ''",
    "document.querySelector('.cols').style.columns = '1'",
    "cell.style.borderLeft = '7px solid'; cell.insertAdjacentHTML('afterend', '<td>new')",
];

fn live_page() -> Page {
    swb_engine::set_restyle_check(true);
    let mut page = new_page(Arc::new(OnePage::new(HTML)), 1, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(10)));
    render_viewport(&mut page);
    page
}

fn node(page: &mut Page, id: &str) -> NodeId {
    page.change_dom(|dom| dom.element_by_id(id).unwrap())
        .unwrap()
}

#[test]
fn a_page_that_changes_is_laid_out_like_a_new_one() {
    on_page_thread(|| {
        let mut page = live_page();
        let before = (swb_engine::layout_checks(), swb_engine::paint_checks());
        // Each change with a frame after it, and a frame that only paints: it
        // looks for the fragments of the last layout by their styles.
        for (i, change) in CHANGES.into_iter().enumerate() {
            value(&mut page, &format!("{change}; 0"));
            render_viewport(&mut page);
            for id in ["first", "last", "cell"] {
                value(&mut page, &format!("{id}.style.color = 'rgb({i}, 0, 0)'"));
                render_viewport(&mut page);
            }
        }
        // Each change with a read in the same turn.
        for change in CHANGES {
            value(&mut page, &format!("{change}; document.body.offsetHeight"));
        }
        // The user: the text and the caret of a field, the pointer, the wheel.
        for id in ["field", "area"] {
            let field = node(&mut page, id);
            page.focus(Some(field), true);
            render_viewport(&mut page);
            page.insert_text("typed ");
            render_viewport(&mut page);
        }
        for y in [10.0, 40.0, 10.0, 200.0] {
            page.mouse_move(20.0, y);
            render_viewport(&mut page);
            page.wheel(20.0, y, 0.0, 15.0);
            render_viewport(&mut page);
        }
        // Everything has another size, and then the old one again.
        for (width, zoom) in [(250.0, 1.0), (250.0, 1.5), (400.0, 1.5), (400.0, 1.0)] {
            page.set_viewport(Size::new(width, 300.0), 1.0);
            page.set_zoom(zoom);
            render_viewport(&mut page);
            value(&mut page, "first.style.marginTop = '1px'; first.offsetTop");
            value(&mut page, "first.style.marginTop = ''; first.offsetTop");
        }
        let layouts = swb_engine::layout_checks() - before.0;
        let paints = swb_engine::paint_checks() - before.1;
        assert!(layouts >= 40, "{layouts} layouts");
        assert!(paints >= 50, "{paints} paint-only frames");
    });
}
