//! Behaviour checks independent of third-party feature detectors.
use super::*;
const PAGE: &str = "https://site.test/a/b";
fn check(code: &str, expected: &str) -> String {
    let code = format!("try {{ {code} }} catch (e) {{document.title=String(e)+' '+e.stack}}");
    let result =
        evaluate("<!doctype html><body></body>", PAGE, &[code], &[]).expect("worker failed");
    let parts: V = serde_json::from_str(&result).unwrap();
    assert_eq!(parts[0], expected, "{result}");
    parts[1].as_str().unwrap().to_owned()
}
#[test]
fn deferred_order_and_data_urls() {
    let markup = r#"<script defer src="d.js"></script><script src="data:text/javascript,a%2Bb"></script><script src="data:text/html,no"></script><script>z</script>"#;
    let scripts = plan(markup, &Url::parse(PAGE).unwrap(), |u, _| {
        Some(u.path().to_owned())
    })
    .unwrap();
    assert_eq!(scripts, ["a+b", "z", "/a/d.js"]);
    assert!(inline_data("data:text/javascript;base64,QUJD", 2).is_none());
    assert!(inline_data("data:text/javascript,%FF", 4).is_none());
}
#[test]
fn css_tracks_the_current_tree() {
    check(
        r#"document.body.innerHTML='<style>section > i:first-child{color:red} @media (min-width: 500px){#b{font-size:18px}}</style><section><i></i><i id=b></i></section>';
    const b=document.getElementById('b');const old=getComputedStyle(b).color;b.previousSibling.remove();document.title=[old,getComputedStyle(b).color,getComputedStyle(b).fontSize].join('/')"#,
        "/red/18px",
    );
}
#[test]
fn frame_documents_are_local() {
    check(
        r#"const f=document.createElement('iframe');document.body.append(f);const d=f.contentDocument;d.open();d.write('<body><b>safe</b>');d.close();
    const s=d.body.textContent;f.src='https://other.test';const denied=f.contentDocument===null;f.src='about:blank';f.sandbox='allow-scripts';document.title=[s,denied,f.contentDocument===null,document.querySelector('b')===null].join('/')"#,
        "safe/true/true/true",
    );
}
#[test]
fn live_range_and_iterator() {
    check(
        r#"const p=document.body;p.innerHTML='<b>hello</b><em>world</em>';
    const t=p.firstChild.firstChild,r=document.createRange();r.setStart(t,1);r.setEnd(t,4);t.insertData(0,'x');const s=getSelection();s.addRange(r);
    const it=document.createNodeIterator(p,NodeFilter.SHOW_ELEMENT);it.nextNode();const node=it.nextNode();document.title=s.toString();node.remove();document.title+=':'+it.nextNode().tagName+':'+s.isCollapsed"#,
        "ell:EM:true",
    );
}
#[test]
fn dates_numbers_and_selection() {
    check(
        r#"const f=document.createElement('input');f.type='date';f.value='2023-02-29';const rejected=f.value;f.value='2024-02-28';f.stepUp();const leap=f.value;
    f.type='number';f.min='1';f.step='2';f.value='4';const invalid=f.validity.stepMismatch;f.type='text';f.value='ac';f.setRangeText('b',1,1,'select');document.title=[rejected,leap,invalid,f.value,f.selectionEnd].join('/')"#,
        "/2024-02-29/true/abc/2",
    );
}
#[test]
fn component_reactions_and_projection() {
    let html = check(
        r#"document.body.innerHTML='<x-box><i>hello</i></x-box>';
    class Box extends HTMLElement{static observedAttributes=['kind'];constructor(){super();this.attachShadow({mode:'open'}).innerHTML='<b>Box</b><slot></slot>'}connectedCallback(){document.title+='+'}disconnectedCallback(){document.title+='-'}attributeChangedCallback(k,a,b){document.title+=b}}
    customElements.define('x-box',Box);const x=document.querySelector('x-box');x.setAttribute('kind','ok');x.remove();document.body.append(x);document.title+=x.shadowRoot.querySelector('slot').assignedElements()[0].textContent+':'+(document.querySelector('b')===null)"#,
        "+ok-+hello:true",
    );
    assert!(
        html.contains("<b>Box</b><slot><i>hello</i></slot>"),
        "{html}"
    );
}
#[test]
fn canvas_pixels_reach_native_document() {
    let html = check(
        r##"const canvas=document.createElement('canvas');canvas.width=64;canvas.height=64;document.body.append(canvas);const ctx=canvas.getContext('2d');
    ctx.fillStyle='#ff0000';ctx.fillRect(0,0,20,20);ctx.globalCompositeOperation='screen';ctx.fillStyle='#0000ff';ctx.fillRect(0,0,10,10);
    const pix=ctx.getImageData(1,1,1,1);ctx.putImageData(pix,40,40);ctx.clearRect(0,0,5,5);
    document.title=ctx.getImageData(40,40,1,1).data.join(',')+':'+ctx.getImageData(1,1,1,1).data[3];"##,
        "255,0,255,255:0",
    );
    let d = crate::engine::Document::html(&html);
    assert_eq!(d.pictures.len(), 1);
    let pic = &d.pictures[0];
    assert!(pic.src.is_empty());
    let pixels = tiny_skia::Pixmap::decode_png(pic.encoded.as_ref().unwrap()).unwrap();
    assert_eq!(pixels.pixel(40, 40).unwrap().blue(), 255);
    assert_eq!(pixels.pixel(1, 1).unwrap().alpha(), 0);
}
#[test]
fn surface_quota_is_reusable() {
    let mut s = canvas::Surfaces::default();
    let sample = "[\"get\",0,0,1,1]";
    assert!(s.command(1, 1024, 1024, sample.into()).is_some());
    assert!(s.command(2, 1024, 1024, sample.into()).is_some());
    assert!(s.command(3, 2, 2, sample.into()).is_none());
    s.command(1, 0, 0, "release".into());
    assert!(s.command(3, 2, 2, sample.into()).is_some());
    assert!(s.command(4, u32::MAX, 0, sample.into()).is_none());
}
#[test]
fn binary_stream_round_trip() {
    check(
        r#"const url=URL.createObjectURL(new Blob(['🙂hello']));const r=fetch(url);URL.revokeObjectURL(url);
    const decoder=new TextDecoder();r.then(response=>response.body.pipeTo(new WritableStream({write(chunk){document.title+=decoder.decode(chunk)},close(){document.title+='!'}})))"#,
        "🙂hello!",
    );
}
#[test]
fn transactional_rollback_and_cloning() {
    check(
        r#"const open=indexedDB.open('store',1);open.onupgradeneeded=()=>open.result.createObjectStore('items');open.onsuccess=()=>{
        const db=open.result,t=db.transaction('items','readwrite'),a=new Uint8Array([7]);t.objectStore('items').add(a,'x');a[0]=9;
        t.oncomplete=()=>{const next=db.transaction('items','readwrite');next.objectStore('items').put(1,'x');next.objectStore('items').add(2,'x');next.onabort=()=>{
            const read=db.transaction('items').objectStore('items').get('x');read.onsuccess=()=>document.title=next.error.name+':'+read.result[0]}}}"#,
        "ConstraintError:7",
    );
}
#[test]
fn history_does_not_cross_origin() {
    check(
        r#"history.pushState({n:2},'', '../c');history.pushState({n:3},'', '#hash');try{history.replaceState(null,'','https://evil.test/')}catch(e){document.title=e.name}
    window.onpopstate=e=>document.title+=':'+location.href+':'+e.state.n;history.back()"#,
        "SecurityError:https://site.test/c:2",
    );
}
#[test]
fn observer_animation_and_cancel() {
    check(
        r#"const b=document.body;b.style.width='10px';const seen=[];const observer=new ResizeObserver(a=>seen.push(a[0].contentRect.width));observer.observe(b);
    const anim=b.animate([{width:'10px'},{width:'20px'}],{duration:32,fill:'forwards'});const other=b.animate([{height:'0px'},{height:'100px'}],100);other.cancel();
    anim.finished.then(()=>setTimeout(()=>{observer.disconnect();document.title=seen.join('/')+':'+b.style.width+':'+b.getAnimations().length},1))"#,
        "10/15/20:20px:0",
    );
}
