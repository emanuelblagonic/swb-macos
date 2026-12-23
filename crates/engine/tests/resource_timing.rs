//! Resource Timing and the `stack` of a `DOMException` (ADR 0178). The
//! expected values are Chromium 159's, measured with pages from local
//! servers on two origins.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use swb_net::{Headers, Request, Response};

mod common;
use common::{on_page_thread, open_site, png_response, settle, until, value};

/// Answers by the file name; `gone` is a 404. `tao` allows the origin of
/// the page to see the details.
fn serve(request: &Request) -> Option<Response> {
    let name = request.url.path().trim_start_matches('/').to_owned();
    let extension = name.rsplit('.').next().unwrap();
    if extension == "png" {
        return Some(png_response(&request.url, false));
    }
    let (kind, body) = match extension {
        "js" if name.starts_with("worker") => (
            "text/javascript",
            "importScripts('imported.js');fetch('w.json').then(r=>r.text()).then(()=>setTimeout(\
             ()=>postMessage(performance.getEntriesByType('resource')\
             .map(e=>e.name.split('/').pop()+' '+e.initiatorType).join())))",
        ),
        "js" => ("text/javascript", ""),
        "css" => ("text/css", "p { background-image: url(bg.png) }"),
        "json" => ("application/json", "{}"),
        "html" if name.starts_with("moves") => (
            "text/html",
            "<meta http-equiv=refresh content='0;url=secret.html'><script>\
             if(location.search)location.href='secret.html'</script>",
        ),
        "html" => ("text/html", "<p>frame</p>"),
        _ => return None,
    };
    let mut headers: Headers = [("content-type", kind), ("access-control-allow-origin", "*")]
        .into_iter()
        .collect();
    if name.contains("tao") {
        headers.append("timing-allow-origin", "*");
    }
    Some(Response {
        url: request.url.clone(),
        status: if name.contains("gone") { 404 } else { 200 },
        headers,
        body: body.as_bytes().to_vec(),
        redirected: false,
    })
}

/// Runs `script` (an async function body whose result is logged) in a page
/// with `head` after it loaded.
fn run(head: &str, script: &str) -> String {
    let html = format!(
        "<!DOCTYPE html>{head}<body><p>x</p><script>window.OUT='';\
         const w=ms=>new Promise(r=>setTimeout(r,ms||50));\
         const list=()=>performance.getEntriesByType('resource');\
         const short=e=>e.name.split('/').pop();\
         addEventListener('load',async()=>{{try{{{script}}}catch(e){{OUT='threw '+e}}\
         finally{{window.END=1}}}})</script>"
    );
    on_page_thread(move || {
        let (mut page, _site) = open_site(&html, serve);
        settle(&mut page);
        until(
            &mut page,
            "window.END===1",
            Duration::from_secs(20),
            |page| {
                page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
            },
        );
        value(&mut page, "OUT").trim_matches('"').to_owned()
    })
}

#[test]
fn elements_and_calls_have_entries_with_their_initiators() {
    let out = run(
        "<link rel=stylesheet href=a.css><script src=a.js></script><img src=i.png>\
         <iframe src=f.html></iframe>",
        "await fetch('d.json').then(r=>r.text());\
         await new Promise(r=>{const x=new XMLHttpRequest();x.open('GET','x.json');\
         x.onload=r;x.send()});\
         await fetch('gone.json').then(r=>r.text());\
         await fetch('data:text/plain,no');\
         await w(200);\
         OUT=list().map(e=>short(e)+':'+e.initiatorType).sort().join(' ')",
    );
    assert_eq!(
        out,
        "a.css:link a.js:script bg.png:css d.json:fetch f.html:iframe gone.json:fetch \
         i.png:img x.json:xmlhttprequest"
    );
}

/// The page sees the document that its `iframe` asks for, not where that
/// document goes; and not what a style sheet of another origin loads
/// (measured in Chrome 159).
#[test]
fn what_foreign_documents_and_sheets_load_has_no_entry() {
    let script = "const other=location.origin.replace('//','//other.');\
         const add=(tag,values)=>new Promise(r=>{const e=document.createElement(tag);\
         Object.assign(e,values,{onload:r});document.body.append(e)});\
         await add('iframe',{src:other+'/moves.html'});\
         await add('iframe',{src:other+'/moves.html?now'});\
         await add('link',{rel:'stylesheet',href:other+'/a.css',CROSS});\
         document.body.offsetWidth;await w(400);document.body.offsetWidth;\
         OUT=list().map(e=>short(e)+':'+e.initiatorType).sort().join(' ')";
    let frames = "moves.html:iframe moves.html?now:iframe";
    let out = run("", &script.replace("CROSS", ""));
    assert_eq!(out, format!("a.css:link {frames}"));
    let out = run("", &script.replace("CROSS", "crossOrigin:'anonymous'"));
    assert_eq!(out, format!("a.css:link bg.png:css {frames}"));
}

#[test]
fn a_text_read_of_a_fetch_sees_its_entry_and_the_times_are_in_order() {
    let out = run(
        "",
        "await w(20);const r=await fetch('d.json');await r.text();const e=list()[0];\
         OUT=[list().length,e.startTime>0,e.fetchStart==e.startTime,\
         e.responseStart>=e.startTime,e.responseEnd>=e.responseStart,\
         e.duration==e.responseEnd-e.startTime,e.decodedBodySize,e.encodedBodySize,\
         e.transferSize,e.responseStatus,e.contentType,e.entryType,e.toJSON().name.endsWith('d.json')].join()",
    );
    assert_eq!(
        out,
        "1,true,true,true,true,true,2,2,302,200,application/json,resource,true"
    );
}

#[test]
fn a_foreign_origin_shows_its_details_only_with_timing_allow_origin() {
    let out = run(
        "",
        "await w(20);const other=location.origin.replace('//','//other.');\
         for(const f of ['d.json','tao.json'])await fetch(other+'/'+f).then(r=>r.text());\
         OUT=list().map(e=>[short(e),e.transferSize>0,e.responseStart>0,e.nextHopProtocol,\
         e.responseStatus,e.responseEnd>0].join(',')).join(' ')",
    );
    // The bytes of the entry without the header: the name and two times.
    assert_eq!(
        out,
        "d.json,false,false,,200,true tao.json,true,true,http/1.1,200,true"
    );
}

#[test]
fn the_buffer_fills_and_an_observer_counts_what_it_dropped() {
    let out = run(
        "",
        "const full=[];performance.onresourcetimingbufferfull=e=>\
         full.push(e.type+' '+e.bubbles+' '+list().length);\
         performance.setResourceTimingBufferSize(2);\
         for(let i=0;i<4;i++){await fetch('b'+i+'.json').then(r=>r.text());await w()}\
         const seen=await new Promise(r=>new PerformanceObserver((l,o,opts)=>\
         r([l.getEntries().length,opts.droppedEntriesCount])).observe({type:'resource',buffered:true}));\
         performance.clearResourceTimings();\
         OUT=[full.length>0,full[0],seen.join(),list().length].join(';')",
    );
    assert_eq!(out, "true;resourcetimingbufferfull false 2;2,2;0");
}

#[test]
fn a_worker_has_its_own_entries() {
    let out = run(
        "",
        "const worker=new Worker('worker.js');\
         OUT=await new Promise(r=>worker.onmessage=e=>r(e.data))",
    );
    assert_eq!(out, "imported.js other,w.json fetch");
}

#[test]
fn a_thrown_dom_exception_has_a_stack_and_a_constructed_one_none() {
    let out = run(
        "",
        "function f(){document.createElement('a b')}\
         let t;try{f()}catch(e){t=e}\
         const d=new DOMException('m','n');\
         OUT=[t.stack.split('\\n')[0].startsWith('InvalidCharacterError: '),\
         /\\n {4}at f /.test(t.stack),'stack' in d,'stack' in structuredClone(t),\
         Object.keys(t).includes('stack')].join()",
    );
    assert_eq!(out, "true,true,false,false,false");
}
