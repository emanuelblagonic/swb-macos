//! Layout of M20 step 5 (ADR 0046, last sections): `-webkit-line-clamp` on a
//! vertical `-webkit-box`, the ellipsis of a clamped line and of
//! `text-overflow: ellipsis`, and white space between the items of flex and
//! grid containers. The boxes are those that Chromium 148 measured in the
//! cases of `tools/probes/webkit-line-clamp.json` and
//! `tools/probes/flex-whitespace.json`.

use crate::FragmentRef;
use crate::test_support::{TestLayout, layout_html};

const HEAD: &str = "<!DOCTYPE html><style>body { margin: 0; font: 16px/20px sans-serif } \
    .k { display: -webkit-box; -webkit-box-orient: vertical; overflow: hidden; width: 200px } \
    p { margin: 0 }</style>";
/// Six lines, whatever the font.
const TEXT: &str = "one<br>two<br>three<br>four<br>five<br>six";

fn page(body: &str) -> TestLayout {
    layout_html(&format!("{HEAD}{body}"))
}

#[test]
fn the_box_ends_at_the_clamped_line() {
    // `basic-1`, `basic-2`, `basic-3`, `basic-20`, `short-text`, `exact-lines`.
    for (clamp, height) in [(1, 20.0), (2, 40.0), (3, 60.0), (100_000, 120.0)] {
        let l = page(&format!(
            "<div class=k id=a style='-webkit-line-clamp:{clamp}'>{TEXT}</div>"
        ));
        assert_eq!(l.rect("a").height, height, "clamp {clamp}");
    }
    let l = page("<div class=k id=a style='-webkit-line-clamp:3'>one two</div>");
    assert_eq!(l.rect("a").height, 20.0);
}

#[test]
fn padding_and_border_are_added() {
    // `pad-border`: 40 + 7 + 9 + 6.
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2;padding:7px 5px 9px;\
         border:3px solid'>{TEXT}</div>"
    ));
    assert_eq!(l.rect("a").height, 62.0);
}

#[test]
fn only_a_vertical_box_with_a_number_clamps() {
    // `no-clamp-vertical`, `clamp-horizontal`, `block-clamp`,
    // `clamp-none`, `clamp-zero`.
    let vertical = "-webkit-box-orient:vertical;overflow:hidden;width:200px";
    for (style, height) in [
        // No number, or a number that is not valid: 6 lines.
        ("display:-webkit-box", 120.0),
        ("display:-webkit-box;-webkit-line-clamp:none", 120.0),
        ("display:-webkit-box;-webkit-line-clamp:0", 120.0),
        // Another display.
        ("display:block;-webkit-line-clamp:2", 120.0),
        (
            "display:flex;flex-direction:column;-webkit-line-clamp:2",
            120.0,
        ),
        // Clamps.
        ("display:-webkit-box;-webkit-line-clamp:2", 40.0),
        ("display:-webkit-inline-box;-webkit-line-clamp:2", 40.0),
    ] {
        let l = page(&format!(
            "<div id=a style='{vertical};{style}'>{TEXT}</div>"
        ));
        assert_eq!(l.rect("a").height, height, "{style}");
    }
    // A horizontal box does not clamp.
    let l = page(&format!(
        "<div id=a style='display:-webkit-box;overflow:hidden;width:200px;\
         -webkit-line-clamp:2'>{TEXT}</div>"
    ));
    assert_eq!(l.rect("a").height, 120.0);
}

#[test]
fn lines_count_through_nested_blocks() {
    // `block-children`, `block-children-short`, `nested-block-pad`.
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2'><p>{TEXT}</p><p id=b>second</p></div>"
    ));
    assert_eq!(l.rect("a").height, 40.0);
    assert_eq!(l.rect("b").y, 40.0, "after the clamped line, no height");
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:3'><p>one</p><p>two</p><p>three</p>\
         <p id=b>four</p></div>",
    );
    assert_eq!((l.rect("a").height, l.rect("b").y), (60.0, 60.0));
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:3'><div id=d style='padding:5px;\
         border:1px solid'>{TEXT}</div>after</div>"
    ));
    assert_eq!(l.rect("a").height, 72.0, "the block keeps its edges");
}

#[test]
fn a_block_with_a_height_keeps_it() {
    // `block-between`: line 2 is in the block of 30 px.
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:2'>one two\
         <div id=d style='height:30px'>block</div>three four</div>",
    );
    assert_eq!((l.rect("a").height, l.rect("d").y), (50.0, 20.0));
}

#[test]
fn the_lines_after_the_clamp_are_laid_out() {
    // `basic-no-overflow`: Chromium paints them (the line at 100 px).
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2'>{TEXT}</div>"
    ));
    let last = l.texts().last().map_or(0.0, |(rect, _)| rect.y);
    assert!(last >= 100.0, "{last}");
    // The ellipsis ends line 2.
    assert!(
        l.texts().iter().any(|(_, text)| text == "\u{2026}"),
        "{:?}",
        l.texts()
    );
}

#[test]
fn a_nested_box_with_its_own_clamp_is_not_counted() {
    // `nested-box`: the outer clamp of 2 does not count the lines of the
    // inner box, which has a formatting context of its own.
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2'><div class=k id=d \
         style='-webkit-line-clamp:3'>{TEXT}</div></div>"
    ));
    assert_eq!((l.rect("a").height, l.rect("d").height), (60.0, 60.0));
}

#[test]
fn text_overflow_ellipsis_cuts_a_wide_line_and_keeps_its_boxes() {
    // The inline box of the cut line keeps its width (Chromium's client
    // rects), the box grows to the ellipsis only when that ends after it.
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:1;text-overflow:ellipsis'>\
         <b id=b>supercalifragilisticexpialidocious_supercalifragilisticexpialidocious</b></div>",
    );
    assert_eq!(l.rect("a").height, 20.0);
    assert!(l.rect("b").width > 200.0, "{}", l.rect("b").width);
}

#[test]
fn white_space_only_text_is_not_an_item_of_a_flex_or_grid_container() {
    // `flex-pre-spaces`, `grid-pre-spaces`, `flex-pre-contents-text`.
    for display in ["flex", "grid", "inline-flex", "inline-grid"] {
        for white_space in ["normal", "pre", "pre-wrap", "pre-line", "break-spaces"] {
            let l = layout_html(&format!(
                "<!DOCTYPE html><style>body {{ margin: 0; font: 16px/20px sans-serif }} \
                 b {{ display: block; width: 50px; height: 20px }}</style>\
                 <div id=c style='display:{display};width:400px;white-space:{white_space}'>\
                 <b id=a>a</b>   \n\t <b id=b>b</b>   </div>"
            ));
            let grid = display.ends_with("grid");
            let (x, y) = (l.rect("b").x, l.rect("b").y);
            assert_eq!(
                (x, y),
                if grid { (0.0, 20.0) } else { (50.0, 0.0) },
                "{display} {white_space}"
            );
        }
    }
    // A no-break space is not white space: it is an item.
    let l = layout_html(
        "<!DOCTYPE html><style>body { margin: 0; font: 16px/20px sans-serif } \
         b { display: block; width: 50px; height: 20px }</style>\
         <div style='display:flex;width:400px'><b>a</b>&nbsp;<b id=b>b</b></div>",
    );
    assert!(l.rect("b").x > 50.0);
}

/// The `ellipsized` text of the layout, in tree order.
fn hidden_texts(l: &TestLayout) -> Vec<String> {
    let mut out = Vec::new();
    l.tree.walk(|f, _| {
        if let FragmentRef::Text(t) = f
            && t.ellipsized
        {
            out.push(t.text.to_string());
        }
    });
    out
}

/// True if a box fragment of the element `id` is `ellipsized`.
fn box_is_hidden(l: &TestLayout, id: &str) -> bool {
    let node = Some(l.node(id));
    let mut hidden = false;
    l.tree.walk(|f, _| {
        if let FragmentRef::Box(b) = f
            && b.node == node
        {
            hidden |= b.ellipsized;
        }
    });
    hidden
}

const NARROW: &str = "<style>.t { width: 100px; overflow: hidden; text-overflow: ellipsis; \
    white-space: nowrap }</style>";

#[test]
fn the_ellipsis_keeps_the_boxes_after_the_cut() {
    // `ell-abs`, `ell-img`, `ell-ib-across`, `ell-ib-after`, `ell-span-rects`:
    // Chromium 148 keeps the boxes; only the paint of the text and of the
    // atomic inlines that do not fit before the ellipsis is skipped.
    let img = "<img id=i width=10 height=10 \
        src='data:image/gif;base64,R0lGODlhAQABAIAAAAUEBAAAACwAAAAAAQABAAACAkQBADs='>";
    let l = page(&format!(
        "{NARROW}<div class=t style='position:relative'>long long long long text here\
         <span id=ab style='position:absolute;width:10px;height:10px'></span>\
         <span id=s>after the cut</span>{img}\
         <span id=ib style='display:inline-block;width:30px;height:10px'></span></div>"
    ));
    for id in ["ab", "s", "i", "ib"] {
        assert!(l.rect(id).width > 0.0, "#{id} has a box");
    }
    assert!(l.rect("ab").x > 100.0, "the static position stays");
    assert!(!box_is_hidden(&l, "ab"), "an absolute box is not hidden");
    assert!(box_is_hidden(&l, "i") && box_is_hidden(&l, "ib"));
    assert!(!box_is_hidden(&l, "s"), "an inline box paints its own box");
    assert!(
        hidden_texts(&l).iter().any(|t| t == "after the cut"),
        "{:?}",
        hidden_texts(&l)
    );
    // `ell-ib-across`: an inline block that crosses the cut is hidden whole.
    let l = page(&format!(
        "{NARROW}<div class=t>hello <span id=ib style='display:inline-block;\
         width:80px;height:10px'></span></div>"
    ));
    assert_eq!(l.rect("ib").width, 80.0);
    assert!(box_is_hidden(&l, "ib"));
}

#[test]
fn an_atomic_inline_that_starts_the_line_stays_visible() {
    // `ib-first`, `ib-first2`, `clamp-img-alone`.
    let l = page(&format!(
        "{NARROW}<div class=t><span id=ib style='display:inline-block;width:150px;\
         height:10px'></span> more</div>\
         <div class=t>a<span id=jb style='display:inline-block;width:150px;\
         height:10px'></span> more</div>"
    ));
    assert!(!box_is_hidden(&l, "ib"));
    assert!(box_is_hidden(&l, "jb"));
}

#[test]
fn blocks_after_line_n_stack_in_normal_flow() {
    // `st-5`: Chromium y = 0, 20, 40, 60, 90.
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:1'><p id=p1>one</p><p id=p2>two</p>\
         <p id=p3>three</p><div id=d style='height:30px'>four</div><p id=p5>five</p></div>\
         <div id=n>n</div>",
    );
    let ys: Vec<f32> = ["p1", "p2", "p3", "d", "p5"]
        .iter()
        .map(|id| l.rect(id).y)
        .collect();
    assert_eq!(ys, [0.0, 20.0, 40.0, 60.0, 90.0]);
    assert_eq!((l.rect("a").height, l.rect("n").y), (20.0, 20.0));
    // `st-ul`: the first item ends at line 2, the third is at 60.
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:2'><ul style='margin:0'>\
         <li>one<br>two<br>three</li><li>b</li><li id=c>c</li></ul></div>",
    );
    assert_eq!((l.rect("a").height, l.rect("c").y), (40.0, 60.0));
}

#[test]
fn the_next_block_starts_where_the_holder_ends() {
    // `st-nest-m`: the block that holds line N ends at line N (40 px); the
    // block after it starts there, and the blocks inside it stack below
    // the margin of the holder.
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2'><div id=h><p id=p1 \
         style='margin-bottom:30px'>{TEXT}</p><p id=p2>x</p></div><p id=b>y</p></div>"
    ));
    assert_eq!(l.rect("h").height, 40.0);
    assert_eq!((l.rect("p2").y, l.rect("b").y), (70.0, 40.0));
    assert_eq!(l.rect("a").height, 40.0);
    // `st-multi-m`: the margin of the holder itself stays before the next.
    let l = page(&format!(
        "<div class=k id=a style='-webkit-line-clamp:2'><div id=h style='margin-bottom:7px'>\
         {TEXT}</div><p id=b style='margin:5px 0'>next</p></div>"
    ));
    assert_eq!((l.rect("a").height, l.rect("b").y), (40.0, 47.0));
}

#[test]
fn floats_and_trailing_margins_after_line_n_do_not_count() {
    // `m-after`, `f-after`, `f-first`, `m-cut-nofollow`, `m-exact-text`:
    // 40 px in Chromium.
    for body in [
        format!("<p style='margin:0 0 30px'>{TEXT}</p><p style='margin:20px 0'>tail</p>"),
        format!("{TEXT}<div style='float:left;width:50px;height:50px'></div>"),
        format!("<div style='float:right;width:20px;height:100px'></div>{TEXT}"),
        format!("<p style='margin:0 0 30px'>{TEXT}</p>"),
        "one<br>two<div style='height:0;margin-bottom:30px'></div>".to_string(),
    ] {
        let l = page(&format!(
            "<div class=k id=a style='-webkit-line-clamp:2'>{body}</div><div id=n>n</div>"
        ));
        assert_eq!((l.rect("a").height, l.rect("n").y), (40.0, 40.0), "{body}");
    }
}

#[test]
fn nothing_after_line_n_keeps_the_normal_height() {
    // `f-exact`, `m-exact`, `f-blk-exact`, `f-big-clamp`: with no content
    // after line N the clamp does not act.
    for (body, height) in [
        (
            "one<br>two<div style='float:left;width:50px;height:50px'></div>",
            70.0,
        ),
        ("<p style='margin:0 0 30px'>one<br>two</p>", 70.0),
        (
            "<p>one<br>two</p><div style='float:left;width:50px;height:50px'></div>",
            90.0,
        ),
    ] {
        let l = page(&format!(
            "<div class=k id=a style='-webkit-line-clamp:2'>{body}</div>"
        ));
        assert_eq!(l.rect("a").height, height, "{body}");
    }
    let l = page(
        "<div class=k id=a style='-webkit-line-clamp:5'>one<br>two\
         <div style='float:left;width:50px;height:80px'></div></div>",
    );
    assert_eq!(l.rect("a").height, 100.0);
}
