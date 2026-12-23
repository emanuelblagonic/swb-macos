//! 3D transforms (ADR 0075): `perspective`, `transform-style: preserve-3d`
//! and `backface-visibility`. The rectangles, the hits and the colors are
//! Chrome 159's (headless, 800 x 600 px).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size, Url};

mod common;
use common::{OnePage, finish_loading, new_page, on_page_thread, render_viewport, rgb, value};

fn load(html: &str) -> Page {
    let fetcher = Arc::new(OnePage::new(format!("<!DOCTYPE html>{html}")));
    let mut page = new_page(fetcher, 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

/// Each `T(name, html, f)` puts `html` into a 100 x 100 px box at (300, 300)
/// and logs what `f` reads.
const CASES: &str = r#"<style>body{margin:0}.sc{position:absolute;width:100px;height:100px}
.f{position:absolute;inset:0;width:100px;height:100px}</style><body><script>
const out=[];const log=(...a)=>out.push(a.join(' '));
const R=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height].map(v=>+v.toFixed(3)).join(',')};
let n=0;
function T(name,html,fn){const d=document.createElement('div');d.className='sc';d.style.left='300px';d.style.top='300px';d.innerHTML=html;document.body.append(d);
 let r;try{r=fn(d)}catch(e){r=String(e)}log(name,'|',r);d.remove()}
const el=(x,y)=>document.elementFromPoint(x,y)?.id;
const card=(css,a='',b='')=>`<div id=p style="${css}" class=f><div id=c class=f style="transform-style:preserve-3d;${a}"><div id=f1 class=f style="backface-visibility:hidden;background:red"></div><div id=f2 class=f style="backface-visibility:hidden;transform:rotateY(180deg);background:blue;${b}"></div></div></div>`;
for(const a of ['','transform:rotateY(180deg)','transform:rotateY(60deg)','transform:rotateY(120deg)','transform:rotateX(180deg)','transform:rotateY(180deg);overflow:hidden','transform:rotateY(180deg);opacity:.9','transform:rotateY(180deg);filter:blur(0)','transform:rotateY(180deg);clip-path:inset(0)','transform:rotateY(180deg);will-change:opacity','transform:rotateY(180deg);isolation:isolate','transform:rotateY(180deg);mix-blend-mode:multiply','transform:rotateY(180deg);overflow:clip','transform:rotateY(180deg);transform-style:flat','transform:rotateY(180deg);contain:paint'])
 T('card '+a,card('perspective:500px',a),d=>el(350,350)+' '+el(330,350)+' '+R(f1)+' / '+R(f2)+' '+getComputedStyle(c).transformStyle);
T('persp rotY45',card('perspective:200px','transform:rotateY(45deg)'),d=>R(f1)+' / '+R(f2)+' c '+R(c));
T('persp translateZ','<div class=f style="perspective:200px"><div id=c class=f style="transform:translateZ(100px)"></div></div>',d=>R(c));
T('persp translateZ behind','<div class=f style="perspective:200px"><div id=c class=f style="transform:translateZ(300px)"></div></div>',d=>R(c)+' '+el(350,350));
T('persp rot partly behind','<div class=f style="perspective:50px"><div id=c class=f style="width:400px;transform:rotateY(80deg)"></div></div>',d=>R(c)+' '+el(350,350));
T('persp origin','<div class=f style="perspective:200px;perspective-origin:0 0"><div id=c class=f style="transform:translateZ(100px)"></div></div>',d=>R(c));
T('persp not direct child','<div class=f style="perspective:200px"><div class=f><div id=c class=f style="transform:translateZ(100px)"></div></div></div>',d=>R(c));
T('flat nested','<div class=f style="transform:rotateY(60deg)"><div id=c class=f style="transform:rotateY(-60deg)"></div></div>',d=>R(c));
T('3d nested','<div class=f style="transform-style:preserve-3d;transform:rotateY(60deg)"><div id=c class=f style="transform:rotateY(-60deg)"></div></div>',d=>R(c));
T('3d nested via plain div','<div class=f style="transform-style:preserve-3d;transform:rotateY(60deg)"><div><div id=c class=f style="transform:rotateY(-60deg)"></div></div></div>',d=>R(c));
T('90/-90','<div class=f style="transform-style:preserve-3d;transform:rotateY(90deg)"><div id=c class=f style="transform:rotateY(-90deg)"></div></div>',d=>R(c)+' '+el(350,350));
T('origin z','<div id=c class=f style="transform-origin:50% 50% -50px;transform:rotateY(90deg)"></div>',d=>R(c));
T('origin z 45','<div id=c class=f style="transform-origin:50% 50% -50px;transform:rotateY(45deg)"></div>',d=>R(c));
T('depth',`<div class=f style="transform-style:preserve-3d"><div id=a class=f style="transform:translateZ(10px);background:red"></div><div id=b class=f style="background:blue"></div><div id=e class=f style="transform:translateZ(5px);z-index:9"></div></div>`,d=>el(350,350)+' '+document.elementsFromPoint(350,350).map(e=>e.id));
T('depth neg behind parent',`<div id=p class=f style="transform-style:preserve-3d;background:green"><div id=a class=f style="transform:translateZ(-10px);background:red"></div></div>`,d=>el(350,350)+' '+document.elementsFromPoint(350,350).map(e=>e.id));
T('depth flat',`<div class=f><div id=a class=f style="transform:translateZ(10px);background:red"></div><div id=b class=f style="background:blue"></div></div>`,d=>el(350,350));
T('backface own','<div id=c class=f style="transform:rotateY(180deg);backface-visibility:hidden"></div>',d=>el(350,350));
T('backface parent flat','<div class=f style="transform:rotateY(180deg)"><div id=c class=f style="backface-visibility:hidden"></div></div>',d=>el(350,350));
T('backface scale -1','<div id=c class=f style="transform:scaleX(-1);backface-visibility:hidden"></div>',d=>el(350,350));
T('backface rotateY90','<div id=c class=f style="transform:rotateY(90deg);backface-visibility:hidden"></div>',d=>R(c));
T('inline child','<div class=f style="perspective:100px"><span id=c style="display:inline-block;width:10px;height:10px;transform:translateZ(50px)"></span></div>',d=>R(c));
T('preserve is cb','<div class=f style="position:static;transform-style:preserve-3d;margin-left:7px"><div id=c style="position:absolute;left:0;top:0;width:5px;height:5px"></div></div>',d=>R(c));
T('perspective is cb','<div class=f style="position:static;perspective:9px;margin-left:7px"><div id=c style="position:fixed;left:0;top:0;width:5px;height:5px"></div></div>',d=>R(c));
T('backface cb','<div class=f style="position:static;backface-visibility:hidden;margin-left:7px"><div id=c style="position:absolute;left:0;top:0;width:5px;height:5px"></div></div>',d=>R(c));
T('matrix3d','<div id=c class=f style="transform:matrix3d(1,0,0,0,0,1,0,0,0,0,1,-0.01,0,0,50,1)"></div>',d=>R(c)+' '+getComputedStyle(c).transform);
T('scroll overflow','<div id=s class=f style="overflow:auto;perspective:200px"><div id=c class=f style="transform:translateZ(100px)"></div></div>',d=>s.scrollWidth+','+s.scrollHeight);
</script>"#;

/// Chrome's answers. The marked lines depart (see the test).
const CHROME: &str = r"card  | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg) | f2 f2 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(60deg) | f1 f1 322.63,295.259,50.378,109.481 / 322.63,295.259,50.378,109.481 preserve-3d
card transform:rotateY(120deg) | f2 f2 326.992,295.259,50.378,109.481 / 326.992,295.259,50.378,109.481 preserve-3d
card transform:rotateX(180deg) | f2 f2 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);overflow:hidden | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);opacity:.9 | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);filter:blur(0) | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);clip-path:inset(0) | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);will-change:opacity | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);isolation:isolate | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);mix-blend-mode:multiply | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);overflow:clip | f1 f1 300,300,100,100 / 300,300,100,100 preserve-3d
card transform:rotateY(180deg);transform-style:flat | f1 f1 300,300,100,100 / 300,300,100,100 flat
card transform:rotateY(180deg);contain:paint | f2 f2 300,300,100,100 / 300,300,100,100 preserve-3d
persp rotY45 | 307.053,289.263,72.992,121.474 / 307.053,289.263,72.992,121.474 c 307.053,289.263,72.992,121.474
persp translateZ | 250,250,200,200
persp translateZ behind | 250,250,200,200
persp rot partly behind | 310.782,332.989,76.618,34.023
persp origin | 300,300,200,200
persp not direct child | 300,300,100,100
flat nested | 337.5,300,25,100
3d nested | 300,300,100,100
3d nested via plain div | 337.5,300,25,100
90/-90 | 300,300,100,100 c
origin z | 400,300,0,100
origin z 45 | 350,300,70.711,100
depth | a e,b,a,,,
depth neg behind parent | p a,p,,
depth flat | b
backface own |
backface parent flat | c
backface scale -1 | c
backface rotateY90 | 350,300,0,100
inline child | 250,258,20,20
preserve is cb | 307,300,5,5
perspective is cb | 307,300,5,5
backface cb | 300,300,5,5
matrix3d | 300,300,100,100 matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -0.01, 0, 0, 50, 1)
scroll overflow | 150,150";

/// The cases in which swb departs from Chrome, with swb's answer.
const DEPARTURES: &[(&str, &str)] = &[
    // Paint containment flattens the space in swb.
    (
        "card transform:rotateY(180deg);contain:paint",
        "card transform:rotateY(180deg);contain:paint | f1 f1 300,300,100,100 / \
         300,300,100,100 preserve-3d",
    ),
    // swb hits in the order in which the planes paint. Chrome paints the
    // planes in this order too, but `elementsFromPoint` has another one, and
    // the first one is not always the answer of `elementFromPoint`.
    ("depth", "depth | a a,e,b,,,"),
    (
        "depth neg behind parent",
        "depth neg behind parent | p p,a,,",
    ),
    // The scrollable overflow does not have the parent's perspective.
    ("scroll overflow", "scroll overflow | 100,100"),
];

/// True if the texts are equal with numbers that differ by less than 0.02.
fn close(a: &str, b: &str) -> bool {
    let split =
        |s: &str| -> Vec<String> { s.split([' ', ',', '(', ')']).map(str::to_owned).collect() };
    let (a, b) = (split(a), split(b));
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(x, y)| match (x.parse::<f64>(), y.parse::<f64>()) {
                (Ok(x), Ok(y)) => (x - y).abs() < 0.02,
                _ => x == y,
            })
}

#[test]
fn rectangles_and_hits_as_in_chrome() {
    on_page_thread(|| {
        let mut page = load(CASES);
        let text: Vec<String> = serde_json::from_str(&value(&mut page, "out")).unwrap();
        let mut failures = Vec::new();
        for (got, chrome) in text.iter().zip(CHROME.lines()) {
            let name = chrome.split(" |").next().unwrap();
            let want = DEPARTURES
                .iter()
                .find(|d| d.0 == name)
                .map_or(chrome, |d| d.1);
            if !close(got.trim_end(), want) {
                failures.push(format!("got  {got}\nwant {want}"));
            }
        }
        assert_eq!(text.len(), CHROME.lines().count());
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// The planes of a 3D rendering context paint by depth, planes at one depth
/// in paint order; without `preserve-3d` the paint order alone decides.
#[test]
fn planes_paint_by_depth_as_in_chrome() {
    const RED: (u8, u8, u8) = (255, 0, 0);
    const GREEN: (u8, u8, u8) = (0, 128, 0);
    const BLUE: (u8, u8, u8) = (0, 0, 255);
    let cases = [
        (
            "<div class='f s' style='background:green'><div class='f n' style='transform:translateZ(-10px);background:red'></div></div>",
            GREEN,
        ),
        (
            "<div class='f s'><div class='f s' style='transform:translateZ(1px);background:green'><div class='f n' style='transform:translateZ(-10px);background:red'></div></div></div>",
            GREEN,
        ),
        (
            "<div class='f s' style='background:green;transform:rotateY(180deg)'><div class='f n' style='transform:translateZ(10px);background:red'></div></div>",
            GREEN,
        ),
        (
            "<div class='f s'><div class='f s' style='transform:translateZ(1px)'><div class=f style='transform:translateZ(5px);background:red'></div></div><div class='f n' style='transform:translateZ(3px);background:blue'></div></div>",
            RED,
        ),
        (
            "<div class='f s'><div class=f style='transform:translateZ(1px);background:red'></div><div class='f n' style='z-index:5;background:blue'></div></div>",
            RED,
        ),
        (
            "<div class='f s'><div class=f style='z-index:2;transform:translateZ(0);background:red'></div><div class='f n' style='transform:translateZ(0);background:blue'></div></div>",
            RED,
        ),
        (
            "<div class='f s'><div class=f style='background:red'></div><div class='f n' style='transform:translateZ(-3px);background:blue'></div></div>",
            RED,
        ),
        (
            "<div class='f s'><div style='width:60px;height:60px;background:red'></div><div class='f n' style='transform:translateZ(-3px);background:blue'></div></div>",
            RED,
        ),
        (
            "<div class=f style='perspective:500px'><div class=f style='transform:translateZ(5px);background:red'></div><div class='f n' style='transform:translateZ(1px);background:blue'></div></div>",
            BLUE,
        ),
        (
            "<div class='f s' style='transform:rotateY(90deg)'><div class=f style='transform:rotateY(-90deg);background:red'></div></div>",
            RED,
        ),
    ];
    on_page_thread(move || {
        let html = cases
            .iter()
            .enumerate()
            .map(|(i, c)| format!("<div class=c style='left:{}px'>{}</div>", i * 80, c.0))
            .collect::<Vec<_>>()
            .concat();
        let mut page = load(&format!(
            "<style>body {{ margin: 0 }} .c {{ position: absolute; top: 0 }} .f {{ position: absolute; \
             left: 0; top: 0; width: 60px; height: 60px }} .n {{ width: 40px }} \
             .s {{ transform-style: preserve-3d }}</style>{html}"
        ));
        let pixels = render_viewport(&mut page);
        for (i, case) in cases.iter().enumerate() {
            assert_eq!(rgb(&pixels, i as u32 * 80 + 30, 30), case.1, "{}", case.0);
        }
    });
}

/// A plane in perspective has the shape that Chrome draws: 100 x 100 px,
/// turned by 45 degrees, 200 px from the eye.
#[test]
fn a_perspective_draws_a_trapezoid() {
    on_page_thread(|| {
        let mut page = load(
            "<style>body { margin: 0 } #p { position: absolute; left: 300px; top: 300px; \
             width: 100px; height: 100px; perspective: 200px } #c { height: 100px; \
             background: linear-gradient(90deg, red 50%, blue 50%); transform: rotateY(45deg) }\
             </style><div id=p><div id=c></div></div>",
        );
        let pixels = render_viewport(&mut page);
        let at = |x, y| rgb(&pixels, x, y);
        let (red, blue, white) = ((255, 0, 0), (0, 0, 255), (255, 255, 255));
        for (x, y, color) in [
            (310, 292, red),
            (310, 288, white),
            (310, 406, red),
            (310, 412, white),
            (376, 310, blue),
            (376, 303, white),
            (376, 388, blue),
            (376, 396, white),
            (347, 350, red),
            (353, 350, blue),
            (305, 350, white),
            (382, 350, white),
        ] {
            assert_eq!(at(x, y), color, "({x}, {y})");
        }
    });
}

/// Hostile values: huge numbers, a plane through the eye, deep spaces.
#[test]
fn hostile_3d_transforms() {
    on_page_thread(|| {
        let deep = "<div style='transform:rotateY(3deg) translateZ(1e9px)'>".repeat(300);
        let flat = (0..3000)
            .map(|i| format!("<b style='transform:rotateX({i}deg) translateZ({i}px)'>x</b>"))
            .collect::<Vec<_>>()
            .concat();
        let mut page = load(&format!(
            "<style>div {{ transform-style: preserve-3d; perspective: 1px; width: 99px; \
             height: 9px; background: red }} b {{ position: absolute; background: blue; \
             backface-visibility: hidden }}</style>{deep}{flat}</div>\
             <p style='transform:matrix3d({});background:red'>x</p>\
             <p style='perspective:0;transform:perspective(1e-30px) rotateX(1e38deg)'>x</p>",
            ["1e38"; 16].join(",")
        ));
        let started = std::time::Instant::now();
        render_viewport(&mut page);
        assert!(started.elapsed() < Duration::from_secs(20));
    });
}
