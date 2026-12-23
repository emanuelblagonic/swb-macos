//! Subresource Integrity (ADR 0076) for scripts, style sheets, preloads, modules,
//! import maps and `fetch()`. The expected values are Chromium 159's, measured
//! with the same steps on two origins of a local server. The metadata and the
//! check have their tests in `swb-net` (`integrity.rs`, `loader/tests/integrity.rs`).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use swb_net::{Headers, Request, Response};

mod common;
use common::{on_page_thread, open_site, settle, until, value};

/// Answers by the file name; `closed` in it: no CORS header. A script of
/// `redirect.js` comes from `/a.js` after a visit to another origin.
fn serve(request: &Request) -> Option<Response> {
    let name = request.url.path();
    let extension = name.rsplit('.').next();
    let (kind, body) = match name {
        "/redirect.js" | "/hop.js" => {
            let to = if name == "/redirect.js" {
                "http://b.test/hop.js"
            } else {
                "http://a.test/a.js"
            };
            return Some(Response {
                url: request.url.clone(),
                status: 302,
                headers: [("location", to)].into_iter().collect(),
                body: Vec::new(),
                redirected: false,
            });
        }
        "/dep.js" => ("text/javascript", "log('dep')"),
        "/root.js" => ("text/javascript", "import '/dep.js';log('root')"),
        _ if extension == Some("js") => ("text/javascript", "log('ran')"),
        _ if extension == Some("css") => ("text/css", "p{color:red}"),
        _ => return None,
    };
    let mut headers: Headers = [("content-type", kind)].into_iter().collect();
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

/// `el(tag, attributes)` adds an element and gives the name of its event; `G` are
/// the hashes of the files, `BAD` is that of another text.
const HEAD: &str = "<!DOCTYPE html><script>const T=[];const log=x=>T.push(x);\
const G={js:'sha256-2eFk1of6GLuk7hmN9GwP4MdUJ0ous/nBJrgIRLfvc5U=',js512:'sha512-BNOe0eo1blLvmrotwSmrKf9mjti0mO5Ebtarz8KqvRlIFwF8eczODFqqTMkgNxMtvhS+NuYUf/BgxR2MFNj4jw==',dep:'sha256-vpm2wgAy2Ly6Ya4sCVdUaU12JzkM8bQnxK+s2AXFNko=',root:'sha256-PL2KOJu57ySqzzH11IGJk51UusZon53kNCB1nmQGgpw=',css:'sha256-p0bF+un5yUb9MBO6xRb8kPHlY2BdpHVtLiFkDrZPF64='};\
const BAD='sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o=',O='http://b.test';\
const el=(t,a,p)=>new Promise(r=>{const e=document.createElement(t);\
for(const k in a)if(a[k]!=null)e.setAttribute(k,a[k]);e.onload=()=>r('load');e.onerror=()=>r('error');document.head.append(e);p&&p(e)});\
const script=(src,integrity,crossorigin)=>el('script',{src,integrity,crossorigin});\
const sheet=(href,integrity,crossorigin)=>{const rel='stylesheet';return el('link',{rel,href,integrity,crossorigin})};\
const get=(u,o)=>fetch(u,o).then(async r=>r.type+' '+(await r.text()).length,e=>e.name);\
const w=ms=>new Promise(r=>setTimeout(r,ms||100))</script>";

/// Runs `body` after [`HEAD`]; the log of the page and the names of the files that
/// it asked for.
fn run(body: &str) -> (String, String) {
    let html = format!("{HEAD}{body}");
    on_page_thread(move || {
        let (mut page, site) = open_site(&html, serve);
        settle(&mut page);
        until(
            &mut page,
            "!T.busy||T.includes('END')",
            Duration::from_secs(20),
            |page| {
                page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
            },
        );
        settle(&mut page);
        let log = value(&mut page, "T.join(' ')");
        let requests = site.requests.lock().unwrap();
        let names: Vec<&str> = requests
            .iter()
            .filter_map(|url| url.rsplit('/').next())
            .filter(|name| *name != "page.html" && *name != "favicon.ico")
            .collect();
        (log.trim_matches('"').to_owned(), names.join(" "))
    })
}

/// [`run`] of the steps `script`, an async function body.
fn steps(script: &str) -> (String, String) {
    let (log, requests) = run(&format!(
        "<body><script>T.busy=1;(async()=>{{{script};log('END')}})()</script>"
    ));
    (log.trim_end_matches("END").trim_end().to_owned(), requests)
}

/// The log of [`steps`].
fn log_of(script: &str) -> String {
    steps(script).0
}

#[test]
fn a_script_runs_only_with_its_hash() {
    assert_eq!(
        log_of(
            "log(await script('a.js',G.js));log(await script('a.js',BAD));\
             log(await script('a.js',BAD+' '+G.js512));log(await script('a.js',G.js+' sha512-YWJj'));\
             log(await script('a.js','md5-abcd'));log(await script('gone.js',G.js))"
        ),
        "ran load error ran load error ran load error"
    );
}

/// The parser goes on after a script that it had to wait for.
#[test]
fn a_script_of_the_parser_with_another_hash() {
    let (log, _) = run(
        "<script src=a.js integrity='sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o=' onload=\"log('load')\" \
         onerror=\"log('error')\"></script><script>log('next')</script>",
    );
    assert_eq!(log, "error next");
}

/// Without CORS the page would learn from the event what is in the file.
#[test]
fn another_origin_needs_cors() {
    assert_eq!(
        log_of(
            "log(await script(O+'/a.js',G.js));log(await script(O+'/a.js',G.js,''));\
             log(await script(O+'/closed.js',G.js,''));log(await script(O+'/a.js',BAD,''));\
             log(await script(O+'/a.js','md5-abcd'));log(await script('redirect.js',G.js))"
        ),
        "error ran load error error ran load error"
    );
    assert_eq!(
        log_of(
            "for(const [i,c] of [[G.css],[G.css,''],[BAD,''],['md5-abcd']])log(await sheet(O+'/s.css',i,c));\
             log(await sheet(O+'/closed.css',G.css,''))"
        ),
        "error load error load error"
    );
}

/// Bytes that failed the check style nothing, and scripts see no rules.
#[test]
fn a_style_sheet_applies_only_with_its_hash() {
    let color = "log(getComputedStyle(document.querySelector('p')).color.replace(/ /g,''))";
    assert_eq!(
        log_of(&format!(
            "document.body.append(document.createElement('p'));\
             log(await sheet('s.css',BAD));{color};log(document.styleSheets.length&&\
             document.styleSheets[document.styleSheets.length-1].cssRules.length);\
             log(await sheet('s.css',G.css));{color}"
        )),
        "error rgb(0,0,0) 0 load rgb(255,0,0)"
    );
}

/// The rules of a sheet of another origin can be read after a CORS request, and
/// only then.
#[test]
fn the_rules_of_a_cors_sheet_can_be_read() {
    assert_eq!(
        log_of(
            "const read=()=>{const s=document.styleSheets;try{log(s[s.length-1].cssRules.length)}\
             catch(e){log(e.name)}};\
             await sheet(O+'/s.css');read();await sheet(O+'/s.css',null,'');read()"
        ),
        "SecurityError 1"
    );
}

#[test]
fn a_fetch_gives_only_a_body_with_its_hash() {
    assert_eq!(
        log_of(
            "log(await get('a.js',{integrity:G.js}));log(await get('a.js',{integrity:BAD}));\
             log(await get('gone.js',{integrity:G.js}));log(await get('a.js',{integrity:'md5-abcd'}));\
             log(await get('data:,abc',{integrity:BAD}));\
             log(await get(O+'/a.js',{integrity:G.js}));log(await get(O+'/a.js',{integrity:BAD}))"
        ),
        "basic 10 TypeError basic 10 basic 10 TypeError cors 10 TypeError"
    );
    // An opaque answer, also for metadata that asks for nothing.
    assert_eq!(
        log_of(
            "for(const integrity of ['',G.js,'md5-abcd',' '])\
             log(await get(O+'/a.js',{integrity,mode:'no-cors'}));\
             for(const integrity of ['',G.js,'md5-abcd'])\
             log(await get('redirect.js',{integrity,redirect:'manual'}))"
        ),
        "opaque 0 TypeError TypeError TypeError opaqueredirect 0 TypeError TypeError"
    );
    // The metadata of a `Request` goes with it, until another one replaces it.
    assert_eq!(
        log_of(
            "const r=new Request('a.js',{integrity:BAD});log(await get(r));log(await get(r.clone()));\
             log(await get(new Request(r)));log(await get(r,{integrity:G.js}));\
             log(await get(r,{integrity:''}))"
        ),
        "TypeError TypeError TypeError basic 10 basic 10"
    );
}

/// A Blob is not on the network: the runtime answers and checks.
#[test]
fn a_blob_has_its_hash_too() {
    assert_eq!(
        log_of(
            "const u=URL.createObjectURL(new Blob([\"log('ran')\"]));\
             log(await get(u,{integrity:G.js}));log(await get(u,{integrity:BAD}))"
        ),
        "basic 10 TypeError"
    );
}

#[test]
fn a_worker_checks_its_fetches() {
    assert_eq!(
        log_of(
            "const k=`(async()=>{for(const integrity of ['${G.js}','${BAD}'])\
             await fetch('http://a.test/a.js',{integrity}).then(r=>postMessage(r.status),e=>postMessage(e.name));\
             postMessage(0)})()`;\
             const x=new Worker(URL.createObjectURL(new Blob([k])));\
             await new Promise(r=>x.onmessage=e=>{e.data?log(e.data):r()})"
        ),
        "200 TypeError"
    );
}

/// The preload, its use, what both give and the number of requests.
#[test]
fn a_preload_and_its_use() {
    // `N` none, `G` the hash, `B` a wrong one, `S` the hash of SHA-512, `U` unknown.
    let cases = [
        ("N", "G", "load load", 2),
        ("N", "B", "load error", 2),
        // The use without metadata takes the failure of the preload.
        ("B", "N", "error error", 1),
        ("B", "G", "error load", 2),
        ("B", "B", "error error", 1),
        ("G", "N", "load load", 1),
        ("G", "G", "load load", 1),
        ("G", "B", "load error", 2),
        ("G", "S", "load load", 2),
        ("U", "N", "load load", 1),
        ("N", "U", "load load", 1),
        ("U", "G", "load load", 2),
    ];
    for (kind, file) in [("script", "a.js"), ("style", "s.css")] {
        for (preload, usage, events, requests) in cases {
            if kind == "style" && usage == "S" {
                continue;
            }
            let (log, seen) = steps(&format!(
                "const g='{kind}'=='script'?G.js:G.css,M={{G:g,B:BAD,S:G.js512,U:'md5-a'}};\
                 T.push=x=>x=='ran'?0:[].push.call(T,x);\
                 log(await el('link',{{rel:'preload',as:'{kind}',href:'{file}',integrity:M.{preload}}}));\
                 log(await ('{kind}'=='script'?script:sheet)('{file}',M.{usage}))"
            ));
            let seen = seen.split(' ').count();
            assert_eq!(
                (log.as_str(), seen),
                (events, requests),
                "{kind} {preload} {usage}"
            );
        }
    }
}

/// The metadata of such a preload does not count; the `fetch()` checks its own.
#[test]
fn a_preload_of_a_fetch() {
    for (preload, usage, expected) in [
        ("BAD", "", "load basic 10"),
        ("BAD", "G.js", "load basic 10"),
        ("G.js", "BAD", "load TypeError"),
        ("null", "BAD", "load TypeError"),
    ] {
        let usage = if usage.is_empty() { "''" } else { usage };
        let (log, requests) = steps(&format!(
            "log(await el('link',{{rel:'preload',as:'fetch',crossorigin:'',href:'a.js',integrity:{preload}}}));\
             log(await get('a.js',{{integrity:{usage}}}))"
        ));
        assert_eq!((log.as_str(), requests.as_str()), (expected, "a.js"));
    }
}

/// Two preloads of one file with other hashes: each has its own answer.
#[test]
fn two_preloads_with_other_hashes() {
    let (log, _) = steps(
        "const p=i=>el('link',{rel:'preload',as:'script',href:'a.js',integrity:i});\
         log((await Promise.all([p(BAD),p(G.js)])).join());log(await script('a.js',G.js));\
         log((await Promise.all([p(G.js),p(BAD)])).join());log(await script('a.js'))",
    );
    assert_eq!(log, "error,load ran load load,error error");
}

/// Two scripts of one file at the same time, and one after the other.
#[test]
fn scripts_of_one_file_have_their_own_hashes() {
    assert_eq!(
        log_of(
            "T.push=x=>x=='ran'?0:[].push.call(T,x);\
             log((await Promise.all([script('a.js',G.js),script('a.js',BAD),script('a.js')])).join());\
             log(await script('a.js'));log(await script('a.js',BAD))"
        ),
        "load,error,load load error"
    );
}

/// The attribute counts when the script is prepared.
#[test]
fn a_change_after_the_insertion() {
    assert_eq!(
        log_of(
            "log(await el('script',{src:'a.js'},e=>e.integrity=BAD));\
                log(await el('script',{src:'a.js',integrity:BAD},e=>e.removeAttribute('integrity')))"
        ),
        "ran load error"
    );
}

/// A page with the import map `map` and `body`; its log.
fn with_map(map: &str, body: &str) -> String {
    run(&format!("<script type=importmap>{map}</script>{body}")).0
}

const EVENTS: &str = "onload=\"log('load')\" onerror=\"log('error')\"";

#[test]
fn a_module_and_its_import_map() {
    let root = |map: &str, attribute: &str| {
        with_map(
            map,
            &format!("<script type=module src=/root.js {attribute} {EVENTS}></script>"),
        )
    };
    let (good, bad) = (
        "sha256-PL2KOJu57ySqzzH11IGJk51UusZon53kNCB1nmQGgpw=",
        "sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o=",
    );
    let ran = "dep root load";
    let of = |url: &str, hash: &str| format!("{{\"integrity\":{{\"{url}\":\"{hash}\"}}}}");
    assert_eq!(root("{}", &format!("integrity='{good}'")), ran);
    assert_eq!(root("{}", &format!("integrity='{bad}'")), "error");
    assert_eq!(root(&of("/root.js", bad), ""), "error");
    assert_eq!(root(&of("/root.js", good), ""), ran);
    // A module that the root imports.
    assert_eq!(root(&of("/dep.js", bad), ""), "error");
    assert_eq!(
        root(
            &of(
                "./dep.js",
                "sha256-vpm2wgAy2Ly6Ya4sCVdUaU12JzkM8bQnxK+s2AXFNko="
            ),
            ""
        ),
        ran
    );
    // The attribute wins, also an empty one.
    assert_eq!(
        root(&of("/root.js", bad), &format!("integrity='{good}'")),
        ran
    );
    assert_eq!(
        root(&of("/root.js", good), &format!("integrity='{bad}'")),
        "error"
    );
    assert_eq!(root(&of("/root.js", bad), "integrity"), ran);
    // An inline module, whose own attribute means nothing.
    let inline = format!(
        "<script type=module integrity='{bad}' {EVENTS}>import '/dep.js';log('in')</script>"
    );
    assert_eq!(with_map("{}", &inline), "dep in");
    assert_eq!(with_map(&of("/dep.js", bad), &inline), "error");
    // A classic script has only its attribute.
    let classic = format!("<script src=/a.js {EVENTS}></script>");
    assert_eq!(with_map(&of("/a.js", bad), &classic), "ran load");
}

#[test]
fn dynamic_imports_and_the_keys_of_the_map() {
    let import = |map: &str, specifiers: &str| {
        steps_with_map(
            map,
            &format!(
                "for(const s of {specifiers})await import(s).then(()=>log('ok'),e=>log(e.name))"
            ),
        )
    };
    let bad = "sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o=";
    let one = "['/dep.js']";
    assert_eq!(
        import(&format!("{{\"integrity\":{{\"/dep.js\":\"{bad}\"}}}}"), one),
        "TypeError"
    );
    assert_eq!(
        import(
            &format!(
                "{{\"imports\":{{\"x\":\"/dep.js\"}},\"integrity\":{{\"/dep.js\":\"{bad}\"}}}}"
            ),
            "['x']"
        ),
        "TypeError"
    );
    // The keys are URLs, not specifiers.
    for key in ["dep.js", "x"] {
        assert_eq!(
            import(&format!("{{\"integrity\":{{\"{key}\":\"{bad}\"}}}}"), one),
            "dep ok"
        );
    }
    // With the fragment, and never shared with the module of another fragment.
    for (key, specifiers, expected) in [
        ("/dep.js", "['/dep.js#f']", "dep ok"),
        ("/dep.js#f", "['/dep.js','/dep.js#f']", "dep ok TypeError"),
    ] {
        let map = format!("{{\"integrity\":{{\"{key}\":\"{bad}\"}}}}");
        assert_eq!(import(&map, specifiers), expected);
    }
    let both = "Promise.all(['/dep.js','/dep.js#f'].map(s=>import(s).then(()=>'ok',e=>e.name))).then(x=>log(x.join()))";
    let map = format!("{{\"integrity\":{{\"/dep.js#f\":\"{bad}\"}}}}");
    assert_eq!(
        steps_with_map(&map, &format!("await {both}")),
        "dep ok,TypeError"
    );
    assert_eq!(import("{\"integrity\":{\"/dep.js\":5}}", one), "dep ok");
}

/// [`log_of`] with an import map before the steps.
fn steps_with_map(map: &str, script: &str) -> String {
    log_of(&format!(
        "const m=document.createElement('script');m.type='importmap';m.textContent={map:?};\
         document.head.append(m);{script}"
    ))
}

/// A later map cannot take back what an earlier one wants, and a module that is
/// there stays.
#[test]
fn several_import_maps() {
    let add = |hash: &str| {
        format!(
            "{{const m=document.createElement('script');m.type='importmap';\
             m.textContent=JSON.stringify({{integrity:{{'/dep.js':{hash}}}}});document.head.append(m)}}"
        )
    };
    let load = "await import('/dep.js').then(()=>log('ok'),e=>log(e.name));";
    let (good, bad, none) = (add("G.dep"), add("BAD"), add("''"));
    assert_eq!(log_of(&format!("{bad}{good}{load}")), "TypeError");
    assert_eq!(log_of(&format!("{good}{bad}{load}")), "dep ok");
    assert_eq!(log_of(&format!("{none}{bad}{load}")), "dep ok");
    assert_eq!(log_of(&format!("{load}{bad}{load}")), "dep ok ok");
}

#[test]
fn a_module_preload() {
    let page = |map: &str, attribute: &str| {
        with_map(
            map,
            &format!(
                "<link rel=modulepreload href=/dep.js {attribute} {EVENTS}>\
                 <script type=module>import '/dep.js';log('in')</script>"
            ),
        )
    };
    let bad = "integrity='sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o='";
    let map =
        "{\"integrity\":{\"/dep.js\":\"sha256-2SmKENGwc1g33EvYXaxkGw887yekfl1TpU8vP1svz/o=\"}}";
    let sorted = |log: String| {
        let mut words: Vec<&str> = log.split(' ').collect();
        words.sort_unstable();
        words.join(" ")
    };
    assert_eq!(
        sorted(page(
            "{}",
            "integrity='sha256-vpm2wgAy2Ly6Ya4sCVdUaU12JzkM8bQnxK+s2AXFNko='"
        )),
        "dep in load"
    );
    // The module map keeps the failure.
    assert_eq!(page("{}", bad), "error");
    assert_eq!(page(map, ""), "error");
    assert_eq!(
        sorted(page(
            map,
            "integrity='sha256-vpm2wgAy2Ly6Ya4sCVdUaU12JzkM8bQnxK+s2AXFNko='"
        )),
        "dep in load"
    );
}
