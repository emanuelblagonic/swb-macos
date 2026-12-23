//! Images with `crossorigin` (ADR 0176): the request, the check of the answer, and
//! which images a page may read back from a canvas. Every test of the second part
//! is a way in which a page could try to read pixels that it may not read. The
//! expected values are Chromium 159's, measured with the same steps on two origins
//! of a local server.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use swb_net::{Headers, Request, RequestMode, Response, Url};

mod common;
use common::{on_page_thread, open_site, settle, tiny_png, until, value};

/// The `Origin` that the network sends for `request`; empty without CORS.
fn origin_of(request: &Request) -> String {
    if request.mode != RequestMode::Cors {
        String::new()
    } else if request.tainted_origin {
        "null".to_owned()
    } else {
        let origin = request.initiator.as_ref().unwrap();
        origin.ascii_serialization()
    }
}

/// Answers by the words of the file name: `star`, `origin` (the request's
/// `Origin`), `cred` (with credentials), `wrong`; else no CORS header. The files
/// `/to-...` redirect: `/to-star-b-x.png` has the header of `star` and goes to
/// `http://b.test/x.png`.
fn serve(request: &Request) -> Option<Response> {
    let name = request.url.path().trim_start_matches('/');
    let mut headers = Headers::new();
    let origin = origin_of(request);
    let first = name.trim_start_matches("to-").split(['-', '.']).next()?;
    match first {
        "star" => headers.append("Access-Control-Allow-Origin", "*"),
        "origin" => headers.append("Access-Control-Allow-Origin", &origin),
        "cred" => {
            headers.append("Access-Control-Allow-Origin", &origin);
            headers.append("Access-Control-Allow-Credentials", "true");
        }
        "wrong" => headers.append("Access-Control-Allow-Origin", "http://x.test"),
        _ => {}
    }
    let mut response = Response {
        url: request.url.clone(),
        status: 200,
        headers,
        body: Vec::new(),
        redirected: false,
    };
    if name.starts_with("to-") {
        let (host, file) = name.splitn(4, '-').skip(2).collect::<Vec<_>>()[..]
            .split_first()
            .map(|(host, rest)| ((*host).to_owned(), rest.join("-")))?;
        response.status = 302;
        response
            .headers
            .append("Location", format!("http://{host}.test/{file}"));
    } else if name.starts_with("frame") {
        response.headers.append("Content-Type", "text/html");
        response.body = FRAME.as_bytes().to_vec();
    } else {
        response.headers.append("Content-Type", "image/png");
        response.body = tiny_png();
    }
    Some(response)
}

const TOOLS: &str = "<script>const T=[];const log=x=>T.push(x);const O='http://b.test/';\
const ev=i=>new Promise(r=>{i.addEventListener('load',()=>r('load'),{once:true});\
i.addEventListener('error',()=>r('error'),{once:true})});\
const read=s=>{const c=document.createElement('canvas');c.width=c.height=4;const x=c.getContext('2d');\
try{x.drawImage(s,0,0)}catch(e){return e.name}\
try{x.getImageData(0,0,1,1);return 'clean'}catch(e){return e.name=='SecurityError'?'tainted':e.name}};\
const img=async(src,cross)=>{const i=new Image();if(cross!=null)i.crossOrigin=cross;const p=ev(i);\
i.src=src;const e=await p;return e=='load'?read(i):e};\
const w=ms=>new Promise(r=>setTimeout(r,ms||100))</script>";

const FRAME: &str = "<!DOCTYPE html><script>const t=(u,c)=>new Promise(r=>{const i=new Image();\
if(c!=null)i.crossOrigin=c;i.onload=()=>{const x=document.createElement('canvas').getContext('2d');\
x.drawImage(i,0,0);try{x.getImageData(0,0,1,1);r('clean')}catch(e){r(e.name)}};\
i.onerror=()=>r('error');i.src=u});\
(async()=>parent.postMessage([await t('http://a.test/x.png',null),await t('http://a.test/x.png',''),\
await t('http://a.test/star.png','')].join(' '),'*'))()</script>";

/// Runs `script`, an async function body, in a page of `http://a.test`; its log, and
/// the images that it asked for.
fn steps(script: &str) -> (String, String) {
    let html = format!(
        "<!DOCTYPE html><body>{TOOLS}<script>(async()=>{{{script};log('END')}})()\
         .catch(e=>{{log(e.stack);log('END')}})</script>"
    );
    on_page_thread(move || {
        let (mut page, site) = open_site(&html, serve);
        until(
            &mut page,
            "T.includes('END')",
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
            .filter(|url| !url.ends_with("page.html") && !url.ends_with("favicon.ico"))
            .map(|url| url.trim_start_matches("http://"))
            .collect();
        let log = log.trim_matches('"').trim_end_matches("END").trim_end();
        (log.to_owned(), names.join(" "))
    })
}

fn log_of(script: &str) -> String {
    steps(script).0
}

/// The attribute decides the request, the header of the answer the event.
#[test]
fn an_image_with_crossorigin_passes_the_check_or_fails() {
    assert_eq!(
        log_of(
            "for(const c of [null,'','use-credentials','xyz'])\
             for(const f of ['none','star','origin','cred','wrong'])log(await img(O+f+'.png?'+c,c))"
        ),
        "tainted tainted tainted tainted tainted \
         error clean clean clean error \
         error error error clean error \
         error clean clean clean error"
    );
    // The page's own images need no header.
    assert_eq!(log_of("log(await img('none.png',''))"), "clean");
}

#[test]
fn every_hop_of_a_redirect_is_checked() {
    assert_eq!(
        log_of(
            "for(const u of ['/to-none-b-star.png','/to-none-b-none.png',O+'to-none-b-star.png',\
             O+'to-star-b-star.png',O+'to-star-a-none.png',O+'to-star-a-star.png'])\
             log(await img(u,''));\
             for(const u of [O+'to-star-a-none.png',O+'to-star-b-star.png','/to-star-b-star.png'])\
             log(await img(u,null))"
        ),
        "clean error error clean error clean tainted tainted tainted"
    );
}

/// `srcset`, `<picture>`, patterns and `createImageBitmap`.
#[test]
fn the_other_ways_to_draw() {
    assert_eq!(
        log_of(
            "const pat=s=>{const x=document.createElement('canvas').getContext('2d');\
             x.fillStyle=x.createPattern(s,'repeat');x.fillRect(0,0,4,4);\
             try{x.getImageData(0,0,1,1);return 'clean'}catch(e){return e.name}};\
             for(const c of ['',null]){const i=new Image();i.crossOrigin=c;const p=ev(i);\
             i.srcset=O+'star.png?set 1x';log(await p);log(read(i));log(pat(i));\
             log(read(await createImageBitmap(i)))}\
             for(const c of ['crossorigin','']){const d=document.createElement('div');\
             d.innerHTML=`<picture><source srcset=\"${O}star.png?pic\"><img ${c} src=x></picture>`;\
             document.body.append(d);const i=d.querySelector('img');await ev(i);log(read(i))}"
        ),
        "load clean clean clean load tainted SecurityError tainted clean tainted"
    );
}

#[test]
fn decode_fails_with_the_check() {
    assert_eq!(
        log_of(
            "for(const f of ['none','star']){const i=new Image();i.src=O+f+'.png';i.crossOrigin='';\
             log(await i.decode().then(()=>read(i),e=>e.name))}"
        ),
        "EncodingError clean"
    );
}

/// The same URL with and without CORS, in both orders and at the same time: two
/// requests, and the image without CORS stays unclean.
#[test]
fn one_url_with_and_without_cors() {
    let (log, requests) = steps(
        "const u=O+'star.png';log(await img(u,null));log(await img(u,''));log(await img(u,null));\
         const v=O+'star.png?2';log(await img(v,''));log(await img(v,null));log(await img(v,''));\
         const x=O+'star.png?3';log((await Promise.all([null,'','use-credentials',null].map(c=>img(x,c)))).join())",
    );
    assert_eq!(
        log,
        "tainted clean tainted clean tainted clean tainted,clean,error,tainted"
    );
    assert_eq!(requests.split(' ').count(), 7, "{requests}");
    // Without the header the request with CORS fails, whatever is there already.
    assert_eq!(
        log_of(
            "const u=O+'none.png';log(await img(u,null));log(await img(u,''));log(await img(u,null))"
        ),
        "tainted error tainted"
    );
}

/// A change of the attribute asks again; until the answer the element draws
/// nothing, and the image that came without CORS stays unclean.
#[test]
fn crossorigin_after_src() {
    let (log, requests) = steps(
        "for(const doc of [0,1]){const i=new Image();if(doc)document.body.append(i);let n=0;const u=O+'star.png?'+doc;\
         i.src=u;await ev(i);i.onload=()=>n++;log(read(i));i.crossOrigin='';log(i.complete);await w();log(read(i)+n);\
         i.crossOrigin='anonymous';await w();log(n);i.crossOrigin=null;await w();log(read(i)+n)}",
    );
    assert_eq!(
        log,
        "tainted false clean1 1 tainted2 tainted false clean1 1 tainted2"
    );
    assert_eq!(requests.split(' ').count(), 4, "{requests}");
    // In one task: one request.
    let (log, requests) =
        steps("const i=new Image();i.src=O+'star.png';i.crossOrigin='';await ev(i);log(read(i))");
    assert_eq!(
        (log.as_str(), requests.as_str()),
        ("clean", "b.test/star.png")
    );
}

/// The attribute says nothing about pixels that are there: it changes the request,
/// and one that fails gives no readable image.
#[test]
fn a_refused_request_does_not_make_the_old_image_readable() {
    assert_eq!(
        log_of(
            "for(const doc of [0,1]){const i=new Image();if(doc)document.body.append(i);i.src=O+'none.png?'+doc;await ev(i);\
             i.crossOrigin='';log(read(i)!='clean'||!i.complete);const e=await ev(i);log(e+(read(i)!='clean'))}"
        ),
        "true errortrue true errortrue"
    );
}

/// A preload that came without CORS is not the answer of a request with CORS.
#[test]
fn a_preload_is_used_with_the_same_attribute() {
    for (link, usage, expected, requests) in [
        ("null", "null", "tainted", 1),
        ("''", "''", "clean", 1),
        ("null", "''", "clean", 2),
        ("''", "null", "tainted", 2),
        ("''", "'use-credentials'", "clean", 2),
        ("'use-credentials'", "'use-credentials'", "clean", 1),
    ] {
        let (log, seen) = steps(&format!(
            "const l=document.createElement('link');l.rel='preload';l.as='image';l.crossOrigin={link};\
             l.href=O+'cred.png';const p=ev(l);document.head.append(l);log(await p);\
             log(await img(O+'cred.png',{usage}))"
        ));
        assert_eq!(log, format!("load {expected}"), "{link} {usage}");
        assert_eq!(seen.split(' ').count(), requests, "{link} {usage}: {seen}");
    }
}

/// A CSS background of the same URL is a request without CORS.
#[test]
fn a_background_does_not_lend_its_image() {
    assert_eq!(
        log_of(
            "document.body.style.backgroundImage=`url(${O}none.png)`;await w();\
             log(await img(O+'none.png',''));log(await img(O+'none.png',null))"
        ),
        "error tainted"
    );
}

/// The size of an image that has no box, with which a script sizes the canvas that it
/// reads back (the world map of stripe.com).
#[test]
fn the_size_of_an_image_without_a_box() {
    assert_eq!(
        log_of(
            "const size=async f=>{const i=new Image();f(i);const p=ev(i);i.src='star.png';await p;\
             log([i.width==i.naturalWidth&&i.width>0,i.height==i.naturalHeight&&i.height>0,\
             i.width,i.height].map(Number).join())};\
             for(const f of [i=>0,i=>{i.width=20;i.height=30},i=>{i.style.display='none';document.body.append(i)},\
             i=>{i.style.width='20px'},i=>i.setAttribute('width','50%')])await size(f);\
             const b=new Image();log([b.width,b.height].join());b.width=7;log([b.width,b.height].join())"
        ),
        "1,1,2,3 0,0,20,30 1,1,2,3 1,1,2,3 0,1,50,3 0,0 7,0"
    );
}

/// A canvas that took an unclean image stays unclean, also for another canvas.
#[test]
fn a_canvas_passes_the_taint_on() {
    assert_eq!(
        log_of(
            "const plain=new Image();plain.src=O+'star.png';await ev(plain);\
             const cors=new Image();cors.crossOrigin='';cors.src=O+'star.png';await ev(cors);\
             const c=document.createElement('canvas');const x=c.getContext('2d');\
             x.drawImage(cors,0,0);log(read(c));x.drawImage(plain,0,0);x.drawImage(cors,0,0);log(read(c));\
             try{c.toDataURL();log('data')}catch(e){log(e.name)}"
        ),
        "clean tainted SecurityError"
    );
}

/// In a sandboxed frame every origin is another one, also the page's own.
#[test]
fn a_sandboxed_frame() {
    assert_eq!(
        log_of(
            "const f=document.createElement('iframe');f.sandbox='allow-scripts';f.src='/frame';\
             const m=new Promise(r=>onmessage=e=>r(e.data));document.body.append(f);log(await m)"
        ),
        "SecurityError error clean"
    );
}

/// The poster of a video asks as the attribute says.
#[test]
fn a_poster_has_the_mode_of_its_video() {
    let html = "<!DOCTYPE html><video crossorigin poster=http://b.test/origin.png></video>\
        <video poster=http://b.test/none.png></video>";
    on_page_thread(move || {
        let modes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&modes);
        let (mut page, _site) = open_site(html, move |request| {
            if request.url.path() != "/page.html" && request.url.path() != "/favicon.ico" {
                let of = (request.url.path().to_owned(), origin_of(request));
                seen.lock().unwrap().push(of);
            }
            serve(request)
        });
        settle(&mut page);
        let mut modes = modes.lock().unwrap().clone();
        modes.sort();
        assert_eq!(
            modes,
            [
                ("/none.png".to_owned(), String::new()),
                ("/origin.png".to_owned(), "http://a.test".to_owned()),
            ]
        );
    });
}

/// The image of an image document has the origin of its document, that of the
/// final URL: scripts of the same origin may read it.
#[test]
fn an_image_document() {
    on_page_thread(|| {
        let (mut page, _site) = open_site("<!DOCTYPE html>", serve);
        for url in ["http://a.test/none.png", "http://a.test/to-none-b-x.png"] {
            page.navigate(Url::parse(url).unwrap());
            assert!(page.wait_until_loaded(Duration::from_secs(30)));
            settle(&mut page);
            let read = "(()=>{const x=document.createElement('canvas').getContext('2d');\
                        x.drawImage(document.images[0],0,0);\
                        try{x.getImageData(0,0,1,1);return 'clean'}catch(e){return e.name}})()";
            assert_eq!(value(&mut page, read), "\"clean\"", "{url}");
        }
    });
}
