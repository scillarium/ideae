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

#[std::prelude::v1::test]
fn what_saves_is_asked_about() {
    let asks = |it: &Judged, l: &Limits| matches!(gate(it, l, "site.test"), Gate::Ask { .. });
    let clean = limits(true);
    let dirty = Limits { dirty: true, ..limits(true) };
    // A name that says nothing of it, in any language, after something was written.
    for name in ["Done", "Next", "Готово", "Weiter", "完成"] {
        assert!(!asks(&button(name), &clean), "{name}");
        assert!(asks(&button(name), &dirty), "{name}");
    }
    for name in ["Delete", "Удалить блок", "Löschen", "支付", "Publish now", "Kup teraz"] {
        assert!(matches!(gate(&button(name), &clean, "site.test"), Gate::Ask { may_free: false, .. }), "{name}");
    }
    for name in ["Save", "Сохранить", "Create ad unit"] {
        assert!(asks(&button(name), &clean), "{name}");
    }
    assert!(asks(&button(""), &clean));
    assert!(asks(&Judged { role: "switch".into(), name: "Ads".into(), ..Default::default() }, &clean));
    // Those that only leave, or open.
    for name in ["Cancel", " Отмена "] {
        assert!(!asks(&button(name), &dirty), "{name}");
    }
    assert!(asks(&button("Cancel subscription"), &clean));
    assert!(!asks(&Judged { menu: true, ..button("More") }, &dirty));
    // Asked no more of one button, and of that one alone.
    let mut free = Limits { dirty: true, ..limits(true) };
    free.free.insert(key_of("site.test", &button("Next")));
    assert!(!asks(&button("Next"), &free));
    assert!(asks(&button("Finish"), &free));
    assert!(asks(&button("Next"), &Limits { free: free.free.clone(), hosts: vec!["other.test".into()], ..dirty.clone() }) == false);
    // A link goes where it says: only to a site allowed.
    let link = |href: &str| Judged { role: "link".into(), name: "Apps".into(), href: href.into(), ..Default::default() };
    assert_eq!(gate(&link("https://site.test/apps"), &limits(false), "site.test"), Gate::Free);
    assert_eq!(gate(&link("https://other.test/"), &limits(false), "site.test"), Gate::LookOnly);
    assert_eq!(gate(&button("Save"), &limits(false), "site.test"), Gate::LookOnly);
    assert_eq!(gate(&button("Next"), &limits(true), "other.test"), Gate::LookOnly);
    // One that leads nowhere is a button; one that does something when gone to is asked about.
    assert!(asks(&Judged { here: true, name: "Save".into(), ..link("https://site.test/#") }, &clean));
    assert!(asks(&link("https://site.test/users/log-out"), &clean));
    assert_eq!(gate(&link("https://site.test/users/logout"), &limits(false), "site.test"), Gate::LookOnly);
    // Gone to while only looking, whatever it is called; followed, asked about once at most.
    let orders = Judged { name: "Orders".into(), ..link("https://site.test/orders") };
    assert_eq!(gate(&orders, &limits(false), "site.test"), Gate::Free);
    assert_eq!(gate(&Judged { role: "menuitem".into(), ..orders.clone() }, &limits(false), "site.test"), Gate::Free);
    assert!(matches!(gate(&orders, &clean, "site.test"), Gate::Ask { may_free: true, .. }));
    let mut free = limits(true);
    free.free.insert(key_of("site.test", &orders));
    assert_eq!(gate(&orders, &free, "site.test"), Gate::Free);
    // A row whose clock goes on is the same row; another is not.
    assert_eq!(steady("Unit 5 42 s ago 13:05 7%"), steady("Unit 5 3 min ago 13:06 9%"));
    assert_ne!(steady("Unit 5"), steady("Unit 6"));
    // What a page of one site made is that site's.
    assert!(!clean.allows("blob:https://other.test/1") && clean.allows("blob:https://site.test/1") && !clean.allows("data:text/html,x") && clean.allows("about:blank"));
    assert_eq!(gate(&Judged { role: "tab".into(), ..button("Settings") }, &limits(false), "site.test"), Gate::Free);
}

#[std::prelude::v1::test]
fn keys_that_send_are_asked_about() {
    let field = Judged { role: "textbox".into(), name: "Name".into(), editable: true, ..Default::default() };
    assert!(matches!(gate_key("Enter", Some(&field), &limits(true), "site.test"), Gate::Ask { .. }));
    assert_eq!(gate_key("Enter", Some(&Judged { search: true, ..field.clone() }), &limits(true), "site.test"), Gate::Free);
    assert_eq!(gate_key("Tab", None, &limits(false), "site.test"), Gate::Free);
    assert_eq!(gate_key("Backspace", Some(&field), &limits(true), "site.test"), Gate::Free);
    assert!(matches!(gate_key("d", None, &limits(true), "site.test"), Gate::Ask { .. }));
    assert_eq!(gate_key("Enter", None, &limits(false), "site.test"), Gate::LookOnly);
    // An arrow chooses in a list: not while only looking, nor at another site than the one let act at.
    let list = Judged { role: "combobox".into(), takes: true, ..Default::default() };
    assert_eq!(gate_key("ArrowDown", Some(&list), &limits(false), "site.test"), Gate::LookOnly);
    assert_eq!(gate_key("ArrowDown", Some(&list), &limits(true), "other.test"), Gate::LookOnly);
    assert_eq!(gate_key("ArrowDown", Some(&list), &limits(true), "site.test"), Gate::Free);
    assert_eq!(gate_key("ArrowDown", None, &limits(false), "site.test"), Gate::Free);
}

#[std::prelude::v1::test]
fn steps_are_read_and_refused() {
    let steps = steps_of(&json!({ "steps": [
        { "do": "click", "ref": "e12" }, { "do": "type", "ref": 7, "text": "a", "enter": true }, { "do": "choose", "ref": "[e3]", "option": "One" }, { "do": "wait", "text": "Done" }, { "do": "go", "url": "localhost:3000/x" },
    ] }))
    .unwrap();
    assert_eq!(steps[0], Do::Click { n: 12, times: 1, right: false });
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
        let ran = page.run(steps, 0, None, None, Some(&files));
        assert_eq!(ran.end, End::Done, "{:?}", ran.told);
        page.after(None).unwrap()
    };
    let click = |n: u32| Do::Click { n, times: 1, right: false };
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
    let ran = page.run(&[Do::Upload { n: numbered(&text, "Pick a file"), paths: vec!["../nope".into()] }], 0, None, None, Some(&files));
    assert!(matches!(ran.end, End::Failed(_)));
    // A dialog holds the page: told, then answered.
    let said = run(&[click(numbered(&text, "\"Question\""))]);
    assert!(said.contains("Sure?"), "{said}");
    let said = run(&[Do::Dialog { accept: true, text: None }]);
    assert!(said.contains("\"yes\""), "{said}");
    assert!(image::load_from_memory(&page.picture(0, None).unwrap()).unwrap().width() <= 1400);

    // With the user's logins: the frame's site is not allowed, what saves waits for them.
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
    let ran = page.run(&steps, 0, Some(&mut limits), None, None);
    let End::Held(commit) = ran.end else { panic!("{ran:?}") };
    assert_eq!((ran.at, ran.told.len()), (3, 3));
    let fields: Vec<_> = commit.fields.iter().map(|f| (f.old.as_str(), f.new.as_str())).collect();
    assert_eq!(fields, [("Old", "New"), ("Banner", "Native"), ("off", "on")]);
    assert!(page.show_held(&steps[3], &limits).is_some());
    // What they saw is not what is there any more: asked again.
    page.eval(&page.frames(None).unwrap()[0], "document.querySelector('[name=name]').value = 'Other'").unwrap();
    let ran = page.run(&steps, 3, Some(&mut limits), Some(*commit), None);
    let End::Held(again) = ran.end else { panic!("{ran:?}") };
    assert!(again.again && again.fields[0].new == "Other");
    let ran = page.run(&steps, 3, Some(&mut limits), Some(*again), None);
    let saved = ran.saved.expect("saved");
    assert_eq!((ran.end, ran.at), (End::Done, 4));
    assert!(saved.sent.iter().any(|s| s.starts_with("POST ") && s.ends_with("/save")), "{:?}", saved.sent);
    assert!(!limits.dirty && limits.touched.is_empty() && saved.after.is_some());
    let ran = page.run(&steps, 4, Some(&mut limits), None, None);
    assert_eq!(ran.end, End::Done);
    // An element of the page before is not of this one.
    let ran = page.run(&steps, 0, Some(&mut limits), None, None);
    assert!(matches!(&ran.end, End::Failed(e) if e.contains("not on the page any more")), "{ran:?}");
    // Another site, and a sign-in: not for the agent.
    assert!(matches!(page.run(&[Do::Go(format!("{other}/"))], 0, Some(&mut limits), None, None).end, End::Failed(_)));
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
    let ran = page.run(&[click(numbered(&text, "New tab"))], 0, Some(&mut limits), None, None);
    assert_eq!(ran.end, End::Done);
    assert!(page.url().ends_with("/away"));

    // Pages as they are made. Only looked at: nothing pressed, not by an arrow either.
    page.go(&format!("{site}/hard")).unwrap();
    page.ready(Duration::from_secs(10)).unwrap();
    let mut look_only = Limits { acts: Vec::new(), ..limits.clone() };
    let text = page.tell(&Asked::default(), Some(&look_only)).unwrap();
    assert!(text.contains("THE END") && text.contains("- one\n-   two") && !text.contains("hunter2"), "{text}");
    let title = |limits: &Limits| page.tell(&Asked::default(), Some(limits)).unwrap().lines().next().unwrap().to_string();
    let ran = page.run(&[click(numbered(&text, "\"Save it\""))], 0, Some(&mut look_only), None, None);
    assert_eq!(ran.end, End::Done);
    assert!(title(&look_only).contains("Hard"));
    page.eval(&page.frames(None).unwrap()[0], "document.querySelector('select').focus()").unwrap();
    assert!(matches!(page.run(&[Do::Press("ArrowDown".into())], 0, Some(&mut look_only), None, None).end, End::Failed(_)));
    let ran = page.run(&[Do::Press("ArrowDown".into())], 0, Some(&mut limits), None, None);
    assert!(ran.end == End::Done && limits.dirty && limits.touched[0].old == "One", "{ran:?}");
    limits.cleared();
    let ran = page.run(&[click(numbered(&text, "\"Save it\""))], 0, Some(&mut limits), None, None);
    assert!(matches!(ran.end, End::Held(_)), "{ran:?}");
    // The frame closed to it is not in its pictures.
    let picture = image::load_from_memory(&page.picture(0, Some(&limits)).unwrap()).unwrap().to_rgb8();
    assert!(!picture.pixels().any(|p| p[0] > 200 && p[1] < 60 && p[2] < 60));
    let whole = image::load_from_memory(&page.picture(0, None).unwrap()).unwrap().to_rgb8();
    assert!(whole.pixels().any(|p| p[0] > 200 && p[1] < 60 && p[2] < 60));
    // Under the header that stays; the button in a card its own; a row pressed.
    page.eval(&page.frames(None).unwrap()[0], "(low.scrollIntoView(), 1)").unwrap();
    assert!(run(&[click(numbered(&text, "\"Low\""))]).contains("pressed low"));
    assert!(page.run(&[click(numbered(&text, "\"Unit"))], 0, None, None, None).end != End::Stopped);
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
    let run = |step: Do| page.run(&[step], 0, None, None, None);
    let press = |words: &str, right: bool| {
        let started = Instant::now();
        let ran = run(Do::Click { n: numbered(&text, words), times: 1, right });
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
    assert!(matches!(run(Do::Hover(numbered(&text, "In a shadow"))).end, End::Failed(why) if why.contains("no pointer")));
}
