//! `link rel=preload` (ADR 0172 section 1): the request, the events, and the
//! one download that a preload and its use share. The expected values are
//! Chromium 159's, measured with pages from a local server that forbids
//! storing every answer (`Cache-Control: no-store`), so that no cache helps.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_net::{Headers, Request, RequestMode, Response};

mod common;
use common::{on_page_thread, open_site, png_response, settle, until, value};

/// Answers by the file name: a script that logs, a sheet, an image, a font or
/// JSON; `gone` is a 404, `slow` takes two seconds. All answers allow CORS unless the name has `closed`.
fn serve(request: &Request) -> Option<Response> {
    let name = request.url.path().trim_start_matches('/').to_owned();
    if name.starts_with("slow") {
        std::thread::sleep(Duration::from_millis(2000));
    }
    if name.starts_with("redirect") {
        return Some(Response {
            url: request.url.clone(),
            status: 302,
            headers: [("location", "to.json")].into_iter().collect(),
            body: Vec::new(),
            redirected: false,
        });
    }
    let (kind, body) = match name.rsplit('.').next().unwrap() {
        "js" if name.contains("base") => (
            "text/javascript",
            "import('./m.js').then(()=>log('imported'),()=>log('refused'))",
        ),
        "js" => ("text/javascript", "log('ran')"),
        "css" => ("text/css", "p { color: rgb(1, 2, 3) }"),
        "png" => {
            let mut response = png_response(&request.url, false);
            response.headers.append("Access-Control-Allow-Origin", "*");
            return Some(response);
        }
        "json" => ("application/json", "{}"),
        "woff2" => ("font/woff2", "no font"),
        _ => return None,
    };
    let mut headers: Headers = [("content-type", kind), ("cache-control", "no-store")]
        .into_iter()
        .collect();
    if !name.contains("closed") {
        headers.append("Access-Control-Allow-Origin", "*");
    }
    Some(Response {
        url: request.url.clone(),
        status: if name.contains("gone") { 404 } else { 200 },
        headers,
        body: body.as_bytes().to_vec(),
        redirected: false,
    })
}

/// `link(attributes, name)` adds a link whose events log the name; `el(tag,
/// properties)` adds an element and waits for its event; `w()` waits.
const HEAD: &str = "<!DOCTYPE html><script>const T=[];function log(x){T.push(x)}
function link(a,n){const l=document.createElement('link');for(const k in a)l.setAttribute(k,a[k]);
l.onload=()=>log(n+':load');l.onerror=()=>log(n+':error');document.head.append(l);return l}
const el=(t,a)=>new Promise(r=>{const e=document.createElement(t);Object.assign(e,a);
e.onload=e.onerror=r;document.head.append(e)});
const w=ms=>new Promise(r=>setTimeout(r,ms||100));
addEventListener('load',()=>log('WINDOW'))</script>";

/// Runs `body` after [`HEAD`]; the log of the page and the subresource
/// requests as `destination mode name`.
fn run(body: &str) -> (String, Vec<String>) {
    let html = format!("{HEAD}{body}");
    on_page_thread(move || {
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&requests);
        let (mut page, _site) = open_site(&html, move |request| {
            let mode = match request.mode {
                RequestMode::NoCors => "no-cors",
                RequestMode::Cors => "cors",
                _ => "other",
            };
            let name = request.url.path().trim_start_matches('/');
            let line = format!("{} {mode} {name}", request.destination);
            seen.lock().unwrap().push(line);
            serve(request)
        });
        settle(&mut page);
        until(
            &mut page,
            "T.includes('END')||!T.busy",
            Duration::from_secs(20),
            |page| {
                page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
            },
        );
        settle(&mut page);
        let log = value(&mut page, "T.join(' ')");
        let requests = requests.lock().unwrap().clone();
        (log.trim_matches('"').to_owned(), requests)
    })
}

/// [`run`] of the steps `script`, an async function body.
fn steps(script: &str) -> (String, Vec<String>) {
    run(&format!(
        "<body><script>T.busy=1;(async()=>{{{script};log('END')}})()</script>"
    ))
}

/// The pattern of the pages that load their sheets late (loadCSS): the
/// `load` event of the preload turns the link into a style sheet.
#[test]
fn a_preloaded_sheet_becomes_a_style_sheet_with_one_download() {
    let (log, requests) = run("<link rel=preload as=style href=a.css \
         onload=\"this.onload=null;this.rel='stylesheet';log('switched')\"><p>x</p>\
         <script>T.busy=1;(async()=>{for(let i=0;i<50;i++){await w();\
         const c=getComputedStyle(document.querySelector('p')).color;\
         if(c=='rgb(1, 2, 3)'){log('styled');break}}log('END')})()</script>");
    let mut seen: Vec<&str> = log.split(' ').filter(|x| *x != "WINDOW").collect();
    seen.dedup();
    assert_eq!(seen, ["switched", "styled", "END"]);
    assert_eq!(requests, ["style no-cors a.css"]);
}

#[test]
fn each_use_takes_the_preload_once() {
    let (_, requests) = steps(
        "link({rel:'preload',as:'script',href:'a.js'},'a');await w();
         await el('script',{src:'a.js'});await el('script',{src:'a.js'});
         link({rel:'preload',as:'style',href:'b.css'},'b');await w();
         await el('link',{rel:'stylesheet',href:'b.css'});
         link({rel:'preload',as:'image',href:'c.png'},'c');await w();
         await el('img',{src:'c.png'});
         link({rel:'preload',as:'fetch',crossorigin:'',href:'d.json'},'d');await w();
         await fetch('d.json',{cache:'no-store',headers:{'x-v':'1'}});await fetch('d.json');
         link({rel:'preload',as:'script',crossorigin:'',href:'m.js'},'m');await w();
         await el('script',{src:'m.js',type:'module'});
         link({rel:'preload',as:'fetch',crossorigin:'',href:'x.json'},'x');await w();
         await new Promise(r=>{const x=new XMLHttpRequest;x.open('GET','x.json');x.onloadend=r;x.send()})",
    );
    assert_eq!(
        requests,
        [
            "script no-cors a.js",
            "script no-cors a.js",
            "style no-cors b.css",
            "image no-cors c.png",
            "other cors d.json",
            "other cors d.json",
            "script cors m.js",
            "other cors x.json",
        ]
    );
}

/// The use starts while the preload is in flight.
#[test]
fn a_use_in_flight_shares_the_download() {
    let (log, mut requests) = run("<link rel=preload as=script href=a.js>\
         <link rel=preload as=style href=b.css><link rel='preload stylesheet' as=style href=c.css \
         onload=\"log('c')\"><link rel=stylesheet href=b.css><script src=a.js></script>");
    // Two threads load: the order of requests at one time is chance.
    requests.sort();
    assert_eq!(
        requests,
        [
            "script no-cors a.js",
            "style no-cors b.css",
            "style no-cors c.css"
        ]
    );
    assert_eq!(log.matches("ran").count(), 1, "{log}");
    assert_eq!(log.matches('c').count(), 2, "{log}");
}

/// A request that does not follow redirects uses the preload up, but gets no
/// redirected response from it.
#[test]
fn a_redirected_preload_keeps_the_redirect_mode() {
    let (log, requests) = steps(
        "const f=async(u,m)=>{try{const r=await fetch(u,{redirect:m});return r.type+r.status}
           catch(e){return e.name}};
         for(const m of ['follow','error','manual']){const u='redirect-'+m+'.json';
           link({rel:'preload',as:'fetch',crossorigin:'',href:u},'p');await w();log(await f(u,m))}
         link({rel:'preload',as:'fetch',crossorigin:'',href:'a.json'},'p');await w();
         log(await f('a.json','error'));
         link({rel:'preload',as:'fetch',href:'redirect-x.json'},'p');await w();
         log(await fetch('redirect-x.json',{mode:'no-cors',redirect:'error'}).then(()=>'ok',e=>e.name))",
    );
    assert_eq!(
        log.replace("WINDOW ", ""),
        "p:load basic200 p:load TypeError p:load opaqueredirect0 p:load basic200 p:load TypeError END"
    );
    assert_eq!(
        requests[..7],
        [
            "other cors redirect-follow.json",
            "other cors to.json",
            "other cors redirect-error.json",
            "other cors to.json",
            "other cors redirect-manual.json",
            "other cors to.json",
            "other cors a.json",
        ]
    );
}

/// The element asks first, and the preload link comes while the file loads: one
/// download for an image and a script. A font is loaded twice, as in Chromium: here
/// because its request has not the mode of the preload. The links are in the task
/// of the use: a timer of the test waits for the requests in flight.
#[test]
fn a_preload_after_its_use_shares_the_download() {
    let (log, requests) = steps(
        "const all=async n=>{while(T.length<n)await w()};
         const i=new Image;i.onload=()=>log('img');i.src='slow.png';document.head.append(i);
         link({rel:'preload',as:'image',href:'slow.png'},'p');await all(3);
         document.head.append(Object.assign(document.createElement('style'),{textContent:
           '@font-face{font-family:zz;src:url(slow.woff2)}html{font-family:zz}'}));
         document.body.append('x');document.body.offsetWidth;
         link({rel:'preload',as:'font',crossorigin:'',href:'slow.woff2'},'f');await all(4);
         const s=document.createElement('script');s.src='slow.js';document.head.append(s);
         link({rel:'preload',as:'script',href:'slow.js'},'s');await all(6)",
    );
    for event in ["img", "p:load", "f:load", "ran", "s:load"] {
        assert_eq!(log.split(' ').filter(|x| *x == event).count(), 1, "{log}");
    }
    assert_eq!(requests.len(), 4, "{requests:?}");
}

/// `<script crossorigin>` is a CORS request, and what shares its download passed
/// the same check: no script of another origin becomes a readable module
/// without its header. The attribute counts when the script is prepared, also for
/// the base of its `import()` (all measured).
#[test]
fn a_script_with_crossorigin_is_a_cors_request() {
    let (log, requests) = steps(
        "const O='http://other.test/';
         const el2=(co,src,change)=>new Promise(r=>{const e=document.createElement('script');
           if(co!==null)e.setAttribute('crossorigin',co);
           e.onload=()=>{log('load');r()};e.onerror=()=>{log('error');r()};
           e.src=O+src;document.head.append(e);if(change)change(e)});
         const imp=src=>import(O+src).then(()=>log('module'),e=>log(e.name));
         await el2(null,'closed.js');await el2('','closed.js');
         await el2('','a.js');await el2('use-credentials','a.js');log('|');
         await el2(null,'base-closed.js',e=>e.setAttribute('crossorigin',''));await w();
         await el2('','base.js',e=>e.removeAttribute('crossorigin'));await w();log('|');
         await Promise.all([el2('','slow-closed.js'),imp('slow-closed.js')]);
         await Promise.all([el2(null,'slow-closed-2.js'),imp('slow-closed-2.js')]);log('|');
         await Promise.all([el2('','slow-3.js'),imp('slow-3.js')])",
    );
    let parts: Vec<Vec<&str>> = log
        .split('|')
        .map(|part| {
            let mut words: Vec<_> = part.split_whitespace().filter(|w| *w != "WINDOW").collect();
            if !part.contains("error") || part.contains("TypeError") {
                words.sort_unstable();
            }
            words
        })
        .collect();
    assert_eq!(
        parts,
        [
            vec!["ran", "load", "error", "ran", "load", "error"],
            vec!["imported", "load", "load", "ran", "refused"],
            vec!["TypeError", "TypeError", "error", "load", "ran"],
            vec!["END", "load", "module", "ran", "ran"],
        ]
    );
    let modes: Vec<&str> = requests
        .iter()
        .map(|r| r.split(' ').nth(1).unwrap())
        .collect();
    assert_eq!(
        modes[..6],
        ["no-cors", "cors", "cors", "cors", "no-cors", "cors"]
    );
}

/// Another mode or destination is another request.
#[test]
fn a_preload_of_another_mode_is_not_taken() {
    let (_, mut requests) = steps(
        "link({rel:'preload',as:'fetch',href:'a.json'},'a');
         link({rel:'preload',as:'script',href:'b.json'},'b');
         link({rel:'preload',as:'script',href:'m.js'},'m');await w();
         await fetch('a.json');await fetch('b.json');await el('script',{src:'m.js',type:'module'})",
    );
    // The preloads start at one time.
    requests[..3].sort();
    assert_eq!(
        requests,
        [
            "other no-cors a.json",
            "script no-cors b.json",
            "script no-cors m.js",
            "other cors a.json",
            "other cors b.json",
            "script cors m.js",
        ]
    );
}

#[test]
fn the_events_tell_whether_the_file_arrived() {
    let (log, _) = steps(
        "const X='https://other.test/';
         for(const [as,href,c] of [['style','a.css'],['script','gone.js'],['image','a.png'],
           ['image','a.json'],['script',X+'a.js'],['script',X+'closed.js',1],['script',X+'open.js',1],
           ['track','v.json'],['font','a.woff2',1]]){
           const a={rel:'preload',as,href};if(c)a.crossorigin='';link(a,as+'-'+href.split('/').pop());await w()}",
    );
    assert_eq!(
        log.replace("WINDOW ", ""),
        "style-a.css:load script-gone.js:error image-a.png:load image-a.json:error \
         script-a.js:load script-closed.js:error script-open.js:load track-v.json:load \
         font-a.woff2:load END"
    );
}

#[test]
fn links_that_ask_for_nothing_do_nothing() {
    let (log, requests) = steps(
        "for(const a of [{href:'a.js'},{as:'bogus',href:'a.js'},{as:'document',href:'a.js'},
           {as:'video',href:'a.js'},{as:'worker',href:'a.js'},{as:'script',href:''},{as:'script'},
           {as:'script',type:'module',href:'a.js'},{as:'script',type:'application/json',href:'a.js'},
           {as:'style',type:'text/plain',href:'a.css'},{as:'font',type:'application/font-woff',href:'a.woff2'},
           {as:'image',type:'text/html',href:'a.png'},{as:'track',type:'x/y',href:'a.json'},
           {as:'style',media:'print',href:'a.css'}])link({rel:'preload',...a},'no');
         const m=document.createElement('link');m.rel='preload';m.as='script';m.href='a.js';
         m.onload=()=>log('detached');await w()",
    );
    assert_eq!(log.replace("WINDOW ", ""), "END");
    assert_eq!(requests, Vec::<String>::new());
}

#[test]
fn types_and_image_candidates() {
    let (log, requests) = steps(
        "for(const [as,type,href] of [['script','text/javascript','a.js'],['style','text/css','a.css'],
           ['font','font/woff2','a.woff2'],['image','image/png','a.png'],['fetch','foo/bar','a.json']])
           {link({rel:'preload',as,type,href},as);await w()}
         link({rel:'preload',as:'image',imagesrcset:'s1.png 1x, s2.png 2x',href:'no.png'},'x');await w();
         link({rel:'preload',as:'image',imagesrcset:'w50.png 50w, w100.png 100w, w900.png 900w',
           imagesizes:'60px'},'w');await w()",
    );
    assert_eq!(
        log.replace("WINDOW ", ""),
        "script:load style:load font:load image:load fetch:load x:load w:load END"
    );
    assert_eq!(
        requests[5..],
        ["image no-cors s1.png", "image no-cors w100.png"]
    );
}

/// What makes a link load again, and which event a link misses.
#[test]
fn changes_of_the_link() {
    let (log, requests) = steps(
        "let l=link({rel:'preload',as:'script',href:'a.js'},'e');await w();
         log('again');l.remove();document.head.append(l);await w();
         log('href');l.href='b.js';await w();
         log('same');l.href='b.js';await w();
         log('media');l.media='print';await w();l.media='all';await w();
         log('type');l.type='text/css';await w();l.type='';await w();
         log('removed');link({rel:'preload',as:'script',href:'c.js'},'gone').remove();await w();
         log('two');link({rel:'preload',as:'script',href:'d.js'},'d1');
         link({rel:'preload',as:'script',href:'d.js'},'d2');await w()",
    );
    assert_eq!(
        log.replace("WINDOW ", ""),
        "e:load again e:load href e:load same media e:load type e:load removed two d1:load d2:load END"
    );
    // Measured: the link that left at once has a request too. In swb the
    // script ends first, and the link is not in the document then.
    assert_eq!(
        requests,
        [
            "script no-cors a.js",
            "script no-cors b.js",
            "script no-cors d.js"
        ]
    );
}

/// Without an HTTP cache, equal requests of elements stay two (the other
/// systems and the headless runs).
#[test]
fn equal_requests_without_a_preload_are_not_shared_without_a_cache() {
    let (_, requests) = steps(
        "await Promise.all([el('script',{src:'a.js'}),el('script',{src:'a.js'})]);
         link({rel:'prefetch',href:'p.js'},'p');await w()",
    );
    assert_eq!(requests, ["script no-cors a.js", "script no-cors a.js"]);
}

#[test]
fn many_preloads_are_bounded() {
    let (log, requests) = steps(
        "for(let i=0;i<20000;i++)link({rel:'preload',as:'script',href:'data:,'+i},'x');
         const n=()=>T.filter(x=>x=='x:load').length;
         for(let i=0;i<200&&n()<4096;i++)await w(50);await w();log('n'+n())",
    );
    assert!(log.ends_with("n4096 END"), "{}", &log[log.len() - 30..]);
    assert_eq!(requests.len(), 0);
}
