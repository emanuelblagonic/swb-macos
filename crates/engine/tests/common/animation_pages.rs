//! Pages with rotating boxes for the tests of the frame loop and of the
//! visibility of animations (M20 step 7c, ADR 0044 section 22):
//! `animation_frames.rs`, `frame_outdated.rs` and `frame_oracle.rs`. Each
//! page has a body of 5000 px, so that its boxes can be below the viewport.

/// A 100 px box (`.b`) at `top` that turns once in `seconds` about
/// `origin` (the viewport is 300 px high): about its center, its disc has
/// the radius 72 px.
pub(crate) fn turning_box(top: u32, origin: &str, seconds: u32) -> String {
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .b {{ position: absolute; left: 100px; top: {top}px; width: 100px; height: 100px; \
           background: blue; transform-origin: {origin}; animation: t {seconds}s linear infinite }} \
         @keyframes t {{ to {{ transform: rotate(1turn) }} }}</style><div class=b></div>"
    )
}

/// A 20 px box at `top` that turns about its center (absolutely positioned,
/// or static with `static_outer`), with a 300 px bar whose origin is 100 px
/// below that center and that turns back about it: the bar keeps pointing
/// up while its origin circles, so it reaches 400 px from the center of the
/// box, farther than any of its corners now (the review of M20 step 7c).
pub(crate) fn nested_turning(top: u32, static_outer: bool) -> String {
    let place = if static_outer {
        format!("margin: {top}px 0 0 100px;")
    } else {
        format!("position: absolute; top: {top}px; left: 100px;")
    };
    format!(
        "<!DOCTYPE html><style>body {{ margin: 0; height: 5000px }} \
         .o {{ {place} width: 20px; height: 20px; background: red; \
           animation: k 1s linear infinite }} \
         .i {{ position: absolute; left: 10px; top: -190px; width: 10px; height: 300px; \
           background: blue; transform-origin: 0 100%; animation: b 1s linear infinite }} \
         @keyframes k {{ to {{ transform: rotate(1turn) }} }} \
         @keyframes b {{ to {{ transform: rotate(-1turn) }} }}</style>\
         <div class=o><div class=i></div></div>"
    )
}
