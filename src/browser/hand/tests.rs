use std::{
    io::{Read as _, Write as _},
    net::TcpListener,
};

use super::super::{
    Owner, Source, UserBrowser, spawn_page_for,
    tests::{ONE_CHROME, Quit, no_chrome},
};
use super::*;

fn limits(act: bool) -> Limits {
    Limits { hosts: vec!["site.test".into()], acts: if act { vec!["site.test".into()] } else { Vec::new() }, ..Default::default() }
}

fn button(name: &str) -> Judged {
    Judged { role: "button".into(), name: name.into(), tag: "button".into(), ..Default::default() }
}

/// Let act at a site, an agent presses what it likes there, in whatever language; only looking, it follows links and opens what folds.
#[std::prelude::v1::test]
fn looking_presses_nothing() {
    let (look, act) = (limits(false), limits(true));
    let link = |href: &str| Judged { role: "link".into(), name: "Apps".into(), href: href.into(), ..Default::default() };
    for it in [button("Save"), button("删除"), button(""), Judged { role: "switch".into(), ..Default::default() }, link("https://other.test/")] {
        assert!(may_press(&it, &act, "site.test") && !may_press(&it, &look, "site.test"), "{it:?}");
        assert!(!may_press(&it, &Limits { hosts: vec!["site.test".into()], ..act.clone() }, "frame.test"), "a site it was not let act at: {it:?}");
    }
    for it in [link("https://site.test/apps"), Judged { role: "tab".into(), ..button("Settings") }, Judged { menu: true, ..button("More") }] {
        assert!(may_press(&it, &look, "site.test"), "{it:?}");
    }
    // What a page of one site made is that site's.
    assert!(!act.allows("blob:https://other.test/1") && act.allows("blob:https://site.test/1") && !act.allows("data:text/html,x") && act.allows("about:blank"));
    let list = Judged { role: "combobox".into(), takes: true, ..Default::default() };
    assert!(may_key("ArrowDown", None, &look, "site.test") && may_key("Tab", Some(&list), &look, "site.test"));
    assert!(!may_key("ArrowDown", Some(&list), &look, "site.test") && !may_key("Enter", None, &look, "site.test") && !may_key("ArrowDown", Some(&list), &act, "other.test"));
    assert!(may_key("Enter", Some(&list), &act, "site.test"));
}

#[std::prelude::v1::test]
fn steps_are_read_and_refused() {
    let steps = steps_of(&json!({ "steps": [
        { "do": "click", "ref": "e12" }, { "do": "type", "ref": 7, "text": "a", "enter": true }, { "do": "choose", "ref": "[e3]", "option": "One" }, { "do": "wait", "text": "Done" }, { "do": "go", "url": "localhost:3000/x" },
    ] }))
    .unwrap();
    assert_eq!(steps[0], Do::Click { on: Spot::Element(12), times: 1, right: false });
    assert_eq!(step_of(&json!({ "do": "click", "at": [10, 20.5] })), Ok(Do::Click { on: Spot::At(10., 20.5), times: 1, right: false }));
    assert_eq!(step_of(&json!({ "do": "drag", "ref": "e4", "onto_at": [1, 2] })), Ok(Do::Drag { from: Spot::Element(4), to: Spot::At(1., 2.) }));
    for wrong in [json!({ "do": "click", "at": [1] }), json!({ "do": "drag", "ref": "e4" }), json!({ "do": "drag", "onto": "e4" }), json!({ "do": "click", "at": "1,2" })] {
        assert!(step_of(&wrong).is_err(), "{wrong}");
    }
    assert_eq!(steps[1], Do::Type { n: 7, text: "a".into(), enter: true });
    assert_eq!(steps[2], Do::Choose { n: 3, options: vec!["One".into()] });
    assert_eq!(steps[4], Do::Go("http://localhost:3000/x".into()));
    let refused = |step: Value| steps_of(&json!({ "steps": [step] })).unwrap_err();
    assert!(refused(json!({ "do": "click" })).contains("ref"));
    assert!(refused(json!({ "do": "fly" })).contains("no step"));
    assert!(refused(json!({ "do": "go", "url": "javascript:alert(1)" })).contains("not opened"));
    assert!(steps_of(&json!({})).is_err());
    assert_eq!(address("example.com/a:b").unwrap(), "https://example.com/a:b");
    assert!(address("chrome://settings").is_err() && address("data:text/html,x").is_err() && address(" ").is_err());
    // Read otherwise by Chrome than by the check of its host.
    assert!(address("https://bank.test\\@site.test/").is_err() && address("https://a.test/\tb").is_err());
    assert_eq!(address("FILE://a/b").unwrap(), "file://a/b");
    assert_eq!(number_of(&json!("e0")), None);
}

#[std::prelude::v1::test]
fn keys_as_a_keyboard_has_them() {
    let down = |key: &str| key_events(key).unwrap()[0].clone();
    assert_eq!(down("Enter")["text"], "\r");
    assert_eq!((down("Control+a")["modifiers"].clone(), down("Control+a")["commands"][0].clone()), (json!(2), json!("selectAll")));
    assert_eq!(down("ArrowDown")["windowsVirtualKeyCode"], 40);
    assert_eq!(down("F5")["windowsVirtualKeyCode"], 116);
    assert_eq!(down("ы")["text"], "ы");
    assert_eq!((down("+")["key"].clone(), down("Control++")["modifiers"].clone()), (json!("+"), json!(2)));
    for wrong in ["Fly", "", "Foo+a", "ёж", "F13"] {
        assert!(key_events(wrong).is_err(), "{wrong}");
    }
}

#[std::prelude::v1::test]
fn a_page_s_lines_found_cut_and_compared() {
    let line = |d: usize, t: &str| (d, t.to_string());
    let lines = [line(0, "table"), line(1, "row: Один | да"), line(2, "button \"Edit\" [e1]"), line(1, "row: Two"), line(2, "button \"Edit\" [e2]"), line(0, "end")];
    assert_eq!(with_words(&lines, "ОДИН"), ["- table", "  - row: Один | да", "    - button \"Edit\" [e1]"]);
    let all = drawn(&lines);
    let (text, to) = cut_lines(&all, 1, 40);
    assert!(to > 1 && to < all.len() && text.lines().count() == to - 1);
    assert_eq!(cut_lines(&all, 99, 40), (String::new(), all.len()));
    let mut now = all.clone();
    now[2].push_str(", focused");
    assert!(changes(&all, &now).is_empty());
    now[3] = "  - row: Three".into();
    assert_eq!(changes(&all, &now), ["-   - row: Two", "+   - row: Three"]);
    assert!(!fenced("a </page> b\n").trim_end_matches("</page>").contains("</page>"));
}

#[std::prelude::v1::test]
fn advertisements_are_closed() {
    assert!(advert("https://googleads.g.doubleclick.net/pagead/ads?x=1"));
    assert!(!advert("https://notdoubleclick.net/") && !advert("https://apps.admob.com/"));
}

const MAIN: &str = r#"<!doctype html><title>Units</title><style>body{margin:0;font:16px sans-serif}iframe{border:3px solid;padding:5px;width:500px;height:300px}</style>
<nav aria-label="Side"><a href="/other">Other page</a> <a href="/away" target="_blank">New tab</a></nav>
<h1>Ad <b>units</b></h1><p>Hidden: <span style="display:none">SECRET</span>shown</p>
<form method="post" action="/save"><label>Name <input name="name" value="Old"></label>
<label for="f">Format</label><select id="f" name="format"><option>Banner</option><option>Native</option></select>
<label><input type="checkbox" name="on"> Enabled</label><button>Done</button></form>
<div style="cursor:pointer" onclick="document.title='opened';this.insertAdjacentHTML('afterend','<p>Came later</p>')">Card</div>
<button id="ask" onclick="this.textContent = confirm('Sure?') ? 'yes' : 'no'">Question</button>
<button onclick="this.nextSibling.click()">Pick a file</button><input type="file" style="display:none" onchange="document.title=this.files[0].name">
<div id="host"></div><script>
const root = host.attachShadow({mode:'open'}); root.innerHTML = '<button>In a shadow</button>';
root.querySelector('button').onclick = (e) => { e.target.textContent = 'pressed in a shadow'; console.error('it broke') };
</script>
<div style="height:1500px"></div><iframe title="Editor" src="FRAME"></iframe>"#;
const FRAME: &str = r#"<!doctype html><body style="margin:0"><div style="height:600px"></div><input aria-label="Inner" onkeydown="if(event.key=='Enter')document.body.append('entered')" oninput="out.textContent='typed '+value"><button onclick="out.textContent='clicked inside'">Inside</button><p id="out"></p>"#;

/// What real pages do: a header that stays, a list of a dialog's beside it, a button in a card, a row that is pressed, long words, a field that was a password's.
const HARD: &str = r##"<!doctype html><title>Hard</title><style>body{margin:0;font:16px sans-serif}header{position:fixed;top:0;left:0;right:0;height:60px;background:#eee}</style>
<header>Stays</header><div style="height:900px"></div>
<button id="low" onclick="this.textContent='pressed low'">Low</button><div style="height:900px"></div>
<div style="cursor:pointer;width:200px;height:60px;text-align:center" onclick="document.title='card'">Unit<br><button onclick="document.title='gone'">x</button></div>
<table><tr style="cursor:pointer" onclick="document.title='row'"><td>First row</td><td>5</td></tr></table>
<pre>one
  two</pre><p id="long"></p><script>long.textContent = 'word '.repeat(300) + 'THE END'</script>
<a href="#" onclick="document.title='saved'">Save it</a>
<select aria-label="Pick"><option>One</option><option>Two</option></select>
<input aria-label="Shown" type="password" value="hunter2" style="display:none">
<button onclick="dlg.style.display=list.style.display='block'">Open</button><div id="dlg" role="dialog" aria-modal="true" style="display:none;position:fixed;inset:80px;background:#fff"><p>In the dialog</p></div>
<div id="list" role="listbox" style="display:none;position:fixed;top:200px;left:100px;background:#ddd"><div role="option">Choice</div></div>
<iframe src="FRAME" style="position:fixed;right:0;top:100px;width:200px;height:200px;border:0;background:#f00"></iframe>"##;

/// Two sites of this machine, by two names of it: the frame of the other has a process of its own.
fn serve() -> (String, String) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            std::thread::spawn(move || {
                let mut asked = [0u8; 4096];
                let n = stream.read(&mut asked).unwrap_or(0);
                let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
                let html = match asked.split_whitespace().nth(1).unwrap_or_default() {
                    "/" => MAIN.replace("FRAME", &format!("http://localhost:{port}/frame")),
                    "/hard" => HARD.replace("FRAME", &format!("http://localhost:{port}/red")),
                    // Drawn, not made of elements; dragged by the pointer's moves, by the browser's own dragging, by a finger.
                    "/draw" => format!("<title>Draw</title><style>body{{margin:0;height:3000px}}body>*{{position:absolute}}</style><canvas id=c width=300 height=200 style='left:20px;top:20px;background:#ddd'></canvas><div id=knob role=slider aria-label=Knob style='left:20px;top:250px;width:30px;height:30px;background:#00f;touch-action:none'></div><div id=card draggable=true style='left:20px;top:320px;width:80px;height:40px;background:#0a0'>Card</div><div id=bin style='left:400px;top:320px;width:200px;height:80px;background:#fc0'>Bin</div><iframe src='http://localhost:{port}/frame' style='left:400px;top:20px;width:300px;height:200px;border:0'></iframe><button id=far style='left:20px;top:2500px'>Far</button><div id=tab role=tab style='left:700px;top:320px;width:200px;height:40px;background:#ccc'>Units<span id=x style='position:absolute;right:0;top:0;width:30px;height:40px;background:#f00'></span></div><input id=named aria-label=Name value=Old style='left:700px;top:400px'><p id=said style='left:20px;top:450px'></p><script>x.addEventListener('click',e=>{{e.stopPropagation();say('unit deleted')}});tab.addEventListener('click',()=>say('tab shown'));named.onkeydown=e=>{{if(e.key=='Enter')fetch('/save',{{method:'POST'}})}};const say=t=>said.textContent+=t+'; ';c.onclick=e=>say(`canvas ${{e.offsetX}},${{e.offsetY}}`);let d=0;knob.onpointerdown=e=>{{d=1;knob.setPointerCapture(e.pointerId)}};knob.onpointermove=e=>{{if(d)d++}};knob.onpointerup=e=>{{say(`knob ${{Math.round(e.clientX)}} ${{d>5?'moved':'jumped'}}`);d=0}};knob.onpointercancel=()=>say('knob let go');card.ondragstart=e=>e.dataTransfer.setData('text/plain','card');bin.ondragover=e=>e.preventDefault();bin.ondrop=e=>{{e.preventDefault();say('dropped '+e.dataTransfer.getData('text/plain'))}}</script>"),
                    "/still" => "<title>Still</title><div style='position:fixed;left:400px;top:200px;width:100px;height:100px;background:#e00000'></div><p id=t></p><button>Press</button><script>let n=0;setInterval(()=>t.textContent=++n,16)</script>".into(),
                    "/red" => "<body style='background:#f00'>".into(),
                    "/frame" => FRAME.to_string(),
                    "/save" => "<title>Saved</title><p>Saved it</p>".into(),
                    "/login" => "<title>In</title><input type=password>".into(),
                    path => format!("<title>{path}</title><p>Page {path}</p>"),
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
            });
        }
    });
    (format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"))
}

/// The number in the line of `text` that has `words`.
fn numbered(text: &str, words: &str) -> u32 {
    let line = text.lines().find(|l| l.contains(words) && l.contains("[e")).unwrap_or_else(|| panic!("no {words} in\n{text}"));
    line.split("[e").nth(1).and_then(|l| l.split(']').next()).and_then(|n| n.parse().ok()).unwrap()
}

/// A page of the user's Chrome (over its pipe) as an agent works in it: a
/// frame of another site, a shadow root, a field, a list, a dialog, a file,
/// a link for a new tab; what saves held for the user, and done once allowed.
#[std::prelude::v1::test]
#[ignore = "needs Chrome"]
fn an_agent_s_hand_in_a_page() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("hand-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    let (site, other) = serve();
    let files = crate::testing::fresh("hand-files");
    std::fs::write(files.join("banner.txt"), "x").unwrap();
    let (tx, rx) = async_channel::bounded(256);
    let hand: Arc<Hand> = Default::default();
    let out = spawn_page_for(owner, Source::Url(format!("{site}/")), tx, hand.clone());
    std::thread::spawn(move || while rx.recv_blocking().is_ok() {});
    let page = Page { out: out.clone(), hand, stop: Default::default() };
    page.ready(Duration::from_secs(30)).unwrap();
    page.hear_requests();
    // A tab sizes its page, here as one zoomed out: Chrome then gives the other site's frame a window of a wrong size.
    page.ask("Emulation.setDeviceMetricsOverride", json!({ "width": 1200, "height": 800, "deviceScaleFactor": 0.8, "mobile": false })).unwrap();

    let look = || page.tell(&Asked::default(), None).unwrap();
    let text = look();
    println!("{text}");
    assert!(text.contains("heading 1 \"Ad units\"") && !text.contains("SECRET"), "{text}");
    assert!(text.contains("navigation \"Side\"") && text.contains("combobox \"Format\"") && text.contains("options: \"Banner\", \"Native\""), "{text}");
    assert!(text.contains("clickable \"Card\"") && text.contains("In a shadow") && text.contains("= \"Old\""), "{text}");
    assert!(text.contains("\"Inside\""), "the other site's frame: {text}");

    let run = |steps: &[Do]| {
        let ran = page.run(steps, 0, None, Some(&files));
        assert_eq!(ran.end, End::Done, "{:?}", ran.told);
        page.after(None).unwrap()
    };
    let click = |n: u32| Do::Click { on: Spot::Element(n), times: 1, right: false };
    // In the frame of another process, below the fold of both.
    let said = run(&[click(numbered(&text, "\"Inside\""))]);
    assert!(said.contains("clicked inside") && said.contains("What changed"), "{said}");
    let said = run(&[Do::Type { n: numbered(&text, "\"Inner\""), text: "Привет".into(), enter: true }]);
    assert!(said.contains("typed Привет") && said.contains("entered"), "{said}");
    let said = run(&[click(numbered(&text, "In a shadow"))]);
    assert!(said.contains("pressed in a shadow") && said.contains("it broke"), "{said}");
    assert!(page.problems(None).contains("it broke"));
    let said = run(&[click(numbered(&text, "\"Card\""))]);
    assert!(said.contains("Came later"), "{said}");
    let said = run(&[Do::Upload { n: numbered(&text, "Pick a file"), paths: vec!["banner.txt".into()] }]);
    assert!(said.contains("banner.txt"), "{said}");
    let ran = page.run(&[Do::Upload { n: numbered(&text, "Pick a file"), paths: vec!["../nope".into()] }], 0, None, Some(&files));
    assert!(matches!(ran.end, End::Failed(_)));
    // A dialog holds the page: told, then answered.
    let said = run(&[click(numbered(&text, "\"Question\""))]);
    assert!(said.contains("Sure?"), "{said}");
    let said = run(&[Do::Dialog { accept: true, text: None }]);
    assert!(said.contains("\"yes\""), "{said}");
    assert!(image::load_from_memory(&page.picture(0, None).unwrap()).unwrap().width() <= 1400);

    // With the user's logins: the frame's site is not allowed.
    let mut limits = Limits { hosts: vec!["127.0.0.1".into()], acts: vec!["127.0.0.1".into()], ..Default::default() };
    let text = page.tell(&Asked::default(), Some(&limits)).unwrap();
    assert!(text.contains("frame of localhost, closed to you") && !text.contains("\"Inside\""), "{text}");
    let steps = [
        Do::Type { n: numbered(&text, "\"Name\""), text: "New".into(), enter: false },
        Do::Choose { n: numbered(&text, "\"Format\""), options: vec!["native".into()] },
        Do::Check { n: numbered(&text, "\"Enabled\""), on: true },
        click(numbered(&text, "\"Done\"")),
        Do::Wait { text: Some("Saved".into()), gone: false, secs: 5. },
    ];
    let ran = page.run(&steps, 0, Some(&mut limits), None);
    assert_eq!(ran.end, End::Done, "{ran:?}");
    // Nothing asked; what was sent is put down, with what was changed before it.
    let saved = ran.saved.iter().find(|s| !s.fields.is_empty()).expect("saved");
    let fields: Vec<_> = saved.fields.iter().map(|f| (f.old.as_str(), f.new.as_str())).collect();
    assert_eq!((saved.line, fields), (3, vec![("Old", "New"), ("Banner", "Native"), ("off", "on")]));
    assert!(saved.after.is_some() && saved.sent.iter().any(|s| s.starts_with("POST ") && s.ends_with("/save")), "{:?}", saved.sent);
    assert!(limits.touched.is_empty(), "gone with their page");
    // An element of the page before is not of this one.
    let ran = page.run(&steps, 0, Some(&mut limits), None);
    assert!(matches!(&ran.end, End::Failed(e) if e.contains("not on the page any more")), "{ran:?}");
    // Another site, and a sign-in: not for the agent.
    assert!(matches!(page.run(&[Do::Go(format!("{other}/"))], 0, Some(&mut limits), None).end, End::Failed(_)));
    page.go(&format!("{other}/")).unwrap();
    page.ready(Duration::from_secs(10)).unwrap();
    assert_eq!(page.tell(&Asked::default(), Some(&limits)), Err(End::Off("localhost".into())));
    page.go(&format!("{site}/login")).unwrap();
    page.ready(Duration::from_secs(10)).unwrap();
    assert_eq!(page.tell(&Asked::default(), Some(&limits)), Err(End::SignIn));
    limits.not_signin.insert(format!("{site}/login"));
    assert!(page.back_in(&limits).is_ok());
    // A link meant for a tab of its own opens in this one.
    page.go(&format!("{site}/")).unwrap();
    page.ready(Duration::from_secs(10)).unwrap();
    let text = page.tell(&Asked::default(), Some(&limits)).unwrap();
    let ran = page.run(&[click(numbered(&text, "New tab"))], 0, Some(&mut limits), None);
    assert_eq!(ran.end, End::Done);
    assert!(page.url().ends_with("/away"));

    // Pages as they are made. Only looked at: nothing pressed, not by an arrow either.
    page.go(&format!("{site}/hard")).unwrap();
    page.ready(Duration::from_secs(10)).unwrap();
    let mut look_only = Limits { acts: Vec::new(), ..limits.clone() };
    let text = page.tell(&Asked::default(), Some(&look_only)).unwrap();
    assert!(text.contains("THE END") && text.contains("- one\n-   two") && !text.contains("hunter2"), "{text}");
    let title = |limits: &Limits| page.tell(&Asked::default(), Some(limits)).unwrap().lines().next().unwrap().to_string();
    let ran = page.run(&[click(numbered(&text, "\"Save it\""))], 0, Some(&mut look_only), None);
    assert_eq!(ran.end, End::Done);
    assert!(title(&look_only).contains("Hard"));
    page.eval(&page.frames(None).unwrap()[0], "document.querySelector('select').focus()").unwrap();
    assert!(matches!(page.run(&[Do::Press("ArrowDown".into())], 0, Some(&mut look_only), None).end, End::Failed(_)));
    let ran = page.run(&[Do::Press("ArrowDown".into())], 0, Some(&mut limits), None);
    assert!(ran.end == End::Done && limits.touched[0].old == "One", "{ran:?}");
    // The frame closed to it is not in its pictures.
    let picture = image::load_from_memory(&page.picture(0, Some(&limits)).unwrap()).unwrap().to_rgb8();
    assert!(!picture.pixels().any(|p| p[0] > 200 && p[1] < 60 && p[2] < 60));
    let whole = image::load_from_memory(&page.picture(0, None).unwrap()).unwrap().to_rgb8();
    assert!(whole.pixels().any(|p| p[0] > 200 && p[1] < 60 && p[2] < 60));
    // Under the header that stays; the button in a card its own; a row pressed.
    page.eval(&page.frames(None).unwrap()[0], "(low.scrollIntoView(), 1)").unwrap();
    assert!(run(&[click(numbered(&text, "\"Low\""))]).contains("pressed low"));
    assert!(page.run(&[click(numbered(&text, "\"Unit"))], 0, None, None).end != End::Stopped);
    assert!(!title(&limits).contains("\"gone\""));
    run(&[click(numbered(&text, "First row"))]);
    assert!(title(&limits).contains("\"row\""));
    let said = run(&[click(numbered(&text, "\"Open\""))]);
    let text = page.tell(&Asked::default(), None).unwrap();
    let view = page.eval(&page.frames(None).unwrap()[0], "[__hand.view(), JSON.stringify(list.getBoundingClientRect()), JSON.stringify(dlg.getBoundingClientRect())]").unwrap();
    assert!(text.contains("In the dialog") && text.contains("option \"Choice\"") && !text.contains("First row"), "{said}\n{text}\n{view}");
    let _ = out.send(Out::Close);
    let _ = std::fs::remove_dir_all(&files);
}

/// A page at a phone's size is touched: pressed in the page and in a frame of
/// another site, a long press for the right button, no pointer to hover with.
#[std::prelude::v1::test]
#[ignore = "needs Chrome"]
fn an_agent_s_hand_on_a_phone() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("phone-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    let (site, _) = serve();
    let (tx, rx) = async_channel::bounded(256);
    let hand: Arc<Hand> = Default::default();
    let out = spawn_page_for(owner, Source::Url(format!("{site}/")), tx, hand.clone());
    std::thread::spawn(move || while rx.recv_blocking().is_ok() {});
    let page = Page { out: out.clone(), hand, stop: Default::default() };
    page.ready(Duration::from_secs(30)).unwrap();
    // As a tab draws it, made to fit: at a scale that is not the screen's.
    out.send(Out::Resize(393, 852, 0.8, true, None, format!("{site}/"))).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !lock(&page.hand.state).touch {
        assert!(Instant::now() < until, "the page is a phone's");
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = page.tell(&Asked::default(), None).unwrap();
    let run = |step: Do| page.run(&[step], 0, None, None);
    let press = |words: &str, right: bool| {
        let started = Instant::now();
        let ran = run(Do::Click { on: Spot::Element(numbered(&text, words)), times: 1, right });
        assert_eq!(ran.end, End::Done, "{:?}", ran.told);
        assert!(started.elapsed() < Duration::from_secs(6), "a press is not waited for in vain");
        page.after(None).unwrap()
    };
    let said = press("\"Inside\"", false);
    assert!(said.contains("clicked inside"), "{said}");
    page.eval(&page.frames(None).unwrap()[0], "(window.was = [], addEventListener('contextmenu', () => document.title = 'Held', true), addEventListener('touchstart', () => was.push('touch'), true), addEventListener('click', () => was.push('click'), true))").unwrap();
    let said = press("In a shadow", false);
    assert!(said.contains("pressed in a shadow") && !said.contains("Held"), "{said}");
    let said = press("In a shadow", true);
    let was = page.eval(&page.frames(None).unwrap()[0], "was.join()").unwrap();
    assert!(said.contains("Held") && was == "touch,click,touch", "a long press opens a menu and presses nothing: {was} {said}");
    assert!(matches!(run(Do::Hover(Spot::Element(numbered(&text, "In a shadow")))).end, End::Failed(why) if why.contains("no pointer")));
    page.run(&[Do::Go(format!("{site}/draw"))], 0, None, None);
    page.picture(0, None).unwrap();
    let ran = run(Do::Drag { from: Spot::At(35., 265.), to: Spot::At(200., 265.) });
    let said = page.tell(&Asked::default(), None).unwrap();
    assert!(ran.end == End::Done && said.contains("knob 200 moved"), "{ran:?} {said}");
}

/// What is drawn is worked by a place in the last picture; things are dragged as a hand does.
#[std::prelude::v1::test]
#[ignore = "needs Chrome"]
fn an_agent_s_hand_points_and_drags() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("draw-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    let (site, _) = serve();
    let (tx, rx) = async_channel::bounded(256);
    let hand: Arc<Hand> = Default::default();
    let out = spawn_page_for(owner, Source::Url(format!("{site}/draw")), tx, hand.clone());
    std::thread::spawn(move || while rx.recv_blocking().is_ok() {});
    let page = Page { out: out.clone(), hand, stop: Default::default() };
    page.ready(Duration::from_secs(30)).unwrap();
    page.hear_requests();
    // Wider than a picture is, denser than the page's pixels: a place in the one is not the same number in the other.
    out.send(Out::Resize(1750, 900, 1.5, false, None, format!("{site}/draw"))).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while page.eval(&page.frames(None).unwrap()[0], "innerWidth").unwrap() != 1750 {
        assert!(Instant::now() < until, "the page has its size");
        std::thread::sleep(Duration::from_millis(20));
    }
    let click = |x: f64, y: f64| Do::Click { on: Spot::At(x, y), times: 1, right: false };
    let host = host_of(&site).unwrap();
    let mut limits = Limits { hosts: vec![host.clone()], acts: vec![host.clone()], ..Default::default() };
    let failed = |ran: Ran| if let End::Failed(why) = ran.end { why } else { panic!("{ran:?}") };
    let said = || page.tell(&Asked::default(), None).unwrap();

    assert!(failed(page.run(&[click(10., 10.)], 0, Some(&mut limits), None)).contains("no picture"));
    let picture = image::load_from_memory(&page.picture(0, Some(&limits)).unwrap()).unwrap();
    assert_eq!((picture.width(), picture.height()), (1400, 720));
    let ran = page.run(&[click(96., 56.)], 0, Some(&mut limits), None);
    assert!(ran.end == End::Done && ran.told[0].contains("[e"), "{ran:?}");
    assert!(said().contains("canvas 100,50"), "{}", said());

    // In a picture of the canvas alone, a place is in that.
    let text = said();
    let ran = page.run(&[Do::Hover(Spot::At(96., 56.))], 0, Some(&mut limits), None);
    let canvas = numbered(&format!("- {}", ran.told[0]), "[e");
    page.picture(canvas, Some(&limits)).unwrap();
    assert_eq!(page.run(&[click(30., 40.)], 0, Some(&mut limits), None).end, End::Done);
    assert!(said().contains("canvas 30,40"), "{} {text}", said());
    assert!(failed(page.run(&[click(301., 40.)], 0, Some(&mut limits), None)).contains("out of the last picture"));

    // A frame of a site it was not let into is not pressed through the picture.
    page.picture(0, Some(&limits)).unwrap();
    assert!(failed(page.run(&[click(400., 80.)], 0, Some(&mut limits), None)).contains("closed to you"));
    let into = Do::Drag { from: Spot::At(28., 212.), to: Spot::At(400., 80.) };
    assert!(failed(page.run(&[into], 0, Some(&mut limits), None)).contains("closed to you"));

    // By the pointer's moves, and by the browser's own dragging.
    let ran = page.run(&[Do::Drag { from: Spot::At(28., 212.), to: Spot::At(160., 212.) }], 0, Some(&mut limits), None);
    assert!(ran.end == End::Done && said().contains("knob 200 moved"), "{ran:?} {}", said());
    let ran = page.run(&[Do::Drag { from: Spot::At(48., 272.), to: Spot::At(400., 288.) }], 0, Some(&mut limits), None);
    assert!(ran.end == End::Done && said().contains("dropped card"), "{ran:?} {}", said());
    let text = said();
    let knob = Spot::Element(numbered(&text, "\"Knob\""));
    let ran = page.run(&[Do::Drag { from: knob, to: Spot::At(240., 212.) }], 0, Some(&mut limits), None);
    assert!(ran.end == End::Done && said().contains("knob 300 moved"), "{ran:?} {}", said());

    // Only looking, neither.
    let mut look = Limits { hosts: vec![host], ..Default::default() };
    assert_eq!(failed(page.run(&[click(96., 56.)], 0, Some(&mut look), None)), LOOK_ONLY);
    assert_eq!(failed(page.run(&[Do::Drag { from: knob, to: Spot::At(240., 212.) }], 0, Some(&mut look), None)), LOOK_ONLY);

    // A frame is not dragged as an element, closed as it is.
    let frames = page.frames(Some(&limits)).unwrap();
    let frame = page.number(&frames[0], |start| format!("__hand.hit(500, 100, {start})")).unwrap().unwrap();
    assert!(failed(page.run(&[Do::Drag { from: Spot::Element(frame), to: knob }], 0, Some(&mut limits), None)).contains("is a frame"));

    // Only looking, a tab is shown, and what is in it for something else is not pressed through the picture.
    page.picture(0, Some(&look)).unwrap();
    assert_eq!(page.run(&[click(710., 270.)], 0, Some(&mut look), None).end, End::Done);
    assert!(said().contains("tab shown") && !said().contains("unit deleted"), "{}", said());

    // Changed and sent by one step: kept with what was there before.
    let named = numbered(&said(), "\"Name\"");
    let ran = page.run(&[Do::Type { n: named, text: "New".into(), enter: true }], 0, Some(&mut limits), None);
    let saved = ran.saved.first().unwrap_or_else(|| panic!("{ran:?}"));
    assert_eq!(saved.fields, vec![Change { label: "Name".into(), old: "Old".into(), new: "New".into() }]);
    // Written in since, the page is not that of the picture; nor is it another agent's to point in.
    assert!(failed(page.run(&[click(96., 56.)], 0, Some(&mut limits), None)).contains("no picture"));

    // Dropped on what is out of view, the page moves from under the place pointed at.
    page.picture(0, Some(&limits)).unwrap();
    let far = Spot::Element(numbered(&said(), "\"Far\""));
    let before = said().matches("knob").count();
    assert!(failed(page.run(&[Do::Drag { from: Spot::At(28., 212.), to: far }], 0, Some(&mut limits), None)).contains("scrolled elsewhere"));
    assert_eq!(said().matches("knob").count(), before, "nothing was pressed");
    page.run(&[Do::Scroll { n: 0, dx: 0., dy: -1e6 }], 0, Some(&mut limits), None);
    page.picture(0, Some(&limits)).unwrap();

    // Scrolled since, by the user too, the picture is of another place.
    page.eval(&page.frames(None).unwrap()[0], "scrollTo(0, 300)").unwrap();
    assert!(failed(page.run(&[click(96., 56.)], 0, Some(&mut limits), None)).contains("take a new one"));
}

/// What an agent does and sees moves nothing under the user's eyes: the page's stream, drawn at a scale of its
/// own, shows it in one place and size while pictures are taken of it.
#[std::prelude::v1::test]
#[ignore = "needs Chrome"]
fn an_agent_s_hand_takes_pictures_unseen() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("still-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    // A page is told apart by its scale only on such a screen.
    super::super::SCREEN_SCALE.store(150, std::sync::atomic::Ordering::Relaxed);
    let (site, _) = serve();
    let (tx, rx) = async_channel::bounded(256);
    let hand: Arc<Hand> = Default::default();
    let out = spawn_page_for(owner, Source::Url(format!("{site}/still")), tx, hand.clone());
    let seen: Arc<Mutex<Vec<((u32, u32), (u32, u32), u32, u32)>>> = Default::default();
    let (kept, acks) = (seen.clone(), out.clone());
    std::thread::spawn(move || {
        while let Ok(message) = rx.recv_blocking() {
            if let super::super::In::Frame(bytes, ack, told) = message {
                let _ = acks.send(Out::Ack(ack));
                let Ok(frame) = image::load_from_memory(&bytes) else { continue };
                let frame = frame.to_rgb8();
                let red: Vec<(u32, u32)> = frame.enumerate_pixels().filter(|(_, _, p)| p[0] > 180 && p[1] < 80 && p[2] < 80).map(|(x, y, _)| (x, y)).collect();
                let (left, right) = (red.iter().map(|p| p.0).min().unwrap_or(0), red.iter().map(|p| p.0).max().unwrap_or(0));
                kept.lock().unwrap().push((told, frame.dimensions(), left, right));
            }
        }
    });
    let page = Page { out: out.clone(), hand, stop: Default::default() };
    page.ready(Duration::from_secs(30)).unwrap();
    out.send(Out::Resize(1000, 700, 1.5, false, None, format!("{site}/still"))).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    seen.lock().unwrap().clear();
    let button = numbered(&page.tell(&Asked::default(), None).unwrap(), "Press");
    for _ in 0..6 {
        let picture = image::load_from_memory(&page.picture(0, None).unwrap()).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (1000, 700));
        assert!(picture.get_pixel(450, 250)[0] > 180 && picture.get_pixel(390, 250)[1] > 200, "in its place");
        std::thread::sleep(Duration::from_millis(80));
        let part = image::load_from_memory(&page.picture(button, None).unwrap()).unwrap();
        assert!(part.width() < 100 && part.height() < 60);
        std::thread::sleep(Duration::from_millis(80));
    }
    super::super::SCREEN_SCALE.store(100, std::sync::atomic::Ordering::Relaxed);
    let seen = seen.lock().unwrap().clone();
    assert!(seen.len() > 8, "the page moves: {seen:?}");
    let first = seen[0];
    assert!(seen.iter().all(|f| (f.0, f.1) == (first.0, first.1) && f.2.abs_diff(first.2) <= 3 && f.3.abs_diff(first.3) <= 3), "{seen:?}");
}
