use super::web_agent::Say;
use super::{TabKind, TaskView, Who};
use crate::browser::tests::{ONE_CHROME, Quit, chrome_of_test_hosts, no_chrome};
use crate::browser::{AgentWord, Owner, UserBrowser};
use crate::mcp::Answer;
use crate::state::{ProjectState, State};
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Bounds, Entity, Point, TestAppContext, Window, WindowBounds, WindowOptions, px, size};
use serde_json::{Value, json};
use std::io::{Read as _, Write as _};
use std::time::{Duration, Instant};

const SITE: &str = r#"<!doctype html><title>Console</title><h1>Units</h1><a href="/other">Other</a>
<label>Name <input id="n" value="Old"></label><button onclick="fetch('/save',{method:'POST'}).then(()=>{document.title='Saved';out.textContent='Saved '+n.value})">Done</button><p id="out"></p>
<button onclick="window.open('/popup')">Preview</button>"#;

struct Run<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    task: Entity<TaskView>,
}

impl Run<'_> {
    fn frame<R>(&mut self, then: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let given = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                then(window, cx)
            })
            .unwrap();
        self.cx.run_until_parked();
        given
    }

    fn task<R>(&mut self, then: impl FnOnce(&mut TaskView, &mut Window, &mut gpui_kit::Context<TaskView>) -> R) -> R {
        let task = self.task.clone();
        self.frame(|window, cx| task.update(cx, |t, cx| then(t, window, cx)))
    }

    /// Chrome works in its own time: the app's timers go on no faster than it does.
    fn until<R>(&mut self, what: &str, mut so: impl FnMut(&mut TaskView) -> Option<R>) -> R {
        let began = Instant::now();
        loop {
            if let Some(found) = self.task(|t, _, _| so(t)) {
                return found;
            }
            assert!(began.elapsed() < Duration::from_secs(30), "never came: {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.cx.executor().advance_clock(Duration::from_millis(20));
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> async_channel::Receiver<Answer> {
        let (tx, rx) = async_channel::bounded(1);
        let tool = tool.to_string();
        self.task(move |t, window, cx| t.web_call(&tool, &args, Who::Main, tx, window, cx));
        rx
    }

    fn told(&mut self, call: &async_channel::Receiver<Answer>) -> Answer {
        self.until("the call's answer", |_| call.try_recv().ok())
    }

    fn ask(&mut self, tool: &str, args: Value) -> Answer {
        let call = self.call(tool, args);
        self.told(&call)
    }

    /// The one question asked, once it is.
    fn asked(&mut self) -> String {
        self.until("the question", |t| t.test_web_asks().first().map(|(_, told)| told.clone()))
    }

    fn say(&mut self, word: Say) {
        self.task(|t, window, cx| t.test_web_answer(word, window, cx));
    }
}

fn number(text: &str, words: &str) -> String {
    let line = text.lines().find(|l| l.contains(words) && l.contains("[e")).unwrap_or_else(|| panic!("no {words} in\n{text}"));
    format!("e{}", line.split("[e").nth(1).unwrap().split(']').next().unwrap())
}

/// An agent in Web tabs: a stand at once; a site only once the user lets it in, asked over whichever tab is in
/// front, and told by a message where they were away; then not asked again in the task; a sign-in theirs; Stop, and
/// what is kept of it all.
#[gpui_kit::test]
#[ignore]
fn an_agent_works_in_web_tabs(cx: &mut TestAppContext) {
    if no_chrome() {
        return;
    }
    let _chrome = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let _window = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = crate::testing::fresh("web-agents");
    crate::testing::new_repo(&dir, "echo one > f.txt; git add .; git commit -qm base");
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: under the locks of the tests that set or read them.
    unsafe {
        std::env::set_var("IDEAE_CHROME", chrome_of_test_hosts(&dir));
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let _quit = [Quit(Owner::User(UserBrowser::Shared)), Quit(Owner::Task(repo.clone()))];
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let signed_in = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let gate = signed_in.clone();
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let mut asked = [0u8; 4096];
                let n = stream.read(&mut asked).unwrap_or(0);
                let asked = String::from_utf8_lossy(&asked[..n]).into_owned();
                let html = match asked.split_whitespace().nth(1).unwrap_or_default() {
                    "/" => SITE.to_string(),
                    "/private" if !gate.load(std::sync::atomic::Ordering::SeqCst) => "<title>Sign in</title><p>SECRETWORD</p><input type=password><script>setTimeout(()=>location.reload(),1200)</script>".into(),
                    path => format!("<title>{path}</title><p>Page {path}</p>"),
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
            });
        }
    });
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (window, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1500.), px(900.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx)))
    });
    let main = workspace.clone();
    cx.update_window(window, |_, window, cx| main.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the main checkout in view"));
    let mut run = Run { cx, window, task };

    // A stand: at once, in a tab behind.
    let said = run.ask("browser_open", json!({ "url": format!("localhost:{port}") }));
    assert!(!said.error && said.text.contains("heading 1 \"Units\""), "{}", said.text);
    let said = run.ask("browser_act", json!({ "steps": [{ "do": "type", "ref": number(&said.text, "\"Name\""), "text": "New" }, { "do": "click", "ref": number(&said.text, "\"Done\"") }, { "do": "wait", "text": "Saved New" }], "picture": true }));
    assert!(!said.error && said.picture.is_some() && said.text.contains("+ - Saved New"), "{}", said.text);
    assert!(run.task(|t, _, _| t.test_web_asks().is_empty()));
    // What a page opens is told.
    let look = run.ask("browser_look", json!({})).text;
    let said = run.ask("browser_act", json!({ "steps": [{ "do": "click", "ref": number(&look, "\"Preview\"") }, { "do": "wait", "seconds": 1 }] }));
    assert!(said.text.contains("The page opened tab"), "{}", said.text);

    // A site: asked first, with a goal; to look, where the user says so.
    let site = format!("http://console.test:{port}/");
    assert!(run.ask("browser_open", json!({ "url": site })).text.contains("goal"));
    let call = run.call("browser_open", json!({ "url": site, "goal": "Rename the unit", "act": true }));
    assert_eq!(run.asked(), "open console.test act");
    assert!(run.task(|t, _, _| t.asks_web()));
    run.say(Say::Look);
    let look = run.told(&call);
    assert!(look.text.contains("the user's browser") && look.text.contains("\"Old\""), "{}", look.text);
    let (name, done) = (number(&look.text, "\"Name\""), number(&look.text, "\"Done\""));
    let said = run.ask("browser_act", json!({ "steps": [{ "do": "type", "ref": name, "text": "New" }] }));
    assert!(said.error && said.text.contains("look only"), "{}", said.text);
    let tab = run.task(|t, _, _| t.test_web_tab(Who::Main));

    // Let act there, the user away: the call is answered, and the agent told by a message.
    let call = run.call("browser_open", json!({ "tab": tab, "goal": "Rename the unit", "act": true }));
    assert_eq!(run.asked(), "open console.test act");
    // Whichever tab is in front, the question is over it.
    for ix in 0..run.task(|t, _, _| t.tabs.len()) {
        run.task(|t, window, cx| t.activate(ix, window, cx));
        assert!(run.frame(|window, _| window.try_find("web-strip").is_some()), "over tab {ix}");
    }
    for _ in 0..100 {
        run.cx.executor().advance_clock(Duration::from_millis(300));
        run.cx.run_until_parked();
    }
    let said = run.told(&call);
    assert!(said.text.contains("not answered yet"), "{}", said.text);
    assert!(run.ask("browser_look", json!({ "tab": tab })).text.contains("waits for the user's answer"));
    run.task(|t, _, _| t.agent.status = crate::agent::AgentStatus::Working);
    run.say(Say::Yes);
    let told = run.until("the message", |t| t.agent.test_queued().map(str::to_string));
    assert!(told.contains("the user's browser") && told.contains("Units"), "{told}");

    // It works there and is asked nothing more; what it had sent is told.
    let said = run.ask("browser_act", json!({ "steps": [{ "do": "type", "ref": name, "text": "New" }, { "do": "click", "ref": done }, { "do": "wait", "text": "Saved New" }] }));
    assert!(!said.error && said.text.contains("(sent POST console.test") && said.text.contains("Saved New"), "{}", said.text);
    // Done, and back again: let in still.
    assert!(!run.ask("browser_act", json!({ "tab": tab, "done": true })).error);
    assert!(run.ask("browser_look", json!({ "tab": tab })).error);
    let said = run.ask("browser_open", json!({ "url": site, "goal": "Once more", "act": true }));
    assert!(said.text.contains(&format!("Tab {tab}, ")), "in the tab it had: {}", said.text);
    assert!(!said.error && said.text.contains("the user's browser"), "{}", said.text);
    assert!(run.task(|t, _, _| t.test_web_asks().is_empty()));

    // A sign-in: nothing of it told; gone on with once the user is in.
    signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
    let call = run.call("browser_open", json!({ "url": format!("{site}private") }));
    run.until("the wait for them", |t| t.asks_web().then_some(()));
    assert!(call.try_recv().is_err());
    signed_in.store(true, std::sync::atomic::Ordering::SeqCst);
    let said = run.told(&call);
    assert!(said.text.contains("Page /private") && !said.text.contains("SECRETWORD"), "{}", said.text);

    // Another site is another question; given up on by the agent, taken back.
    let call = run.call("browser_open", json!({ "url": format!("http://other.test:{port}/"), "goal": "See" }));
    assert_eq!(run.asked(), "open other.test look");
    drop(call);
    run.until("the question gone", |t| t.test_web_asks().is_empty().then_some(()));

    // Without their logins: in the task's own browser, not asked.
    let said = run.ask("browser_open", json!({ "url": format!("http://other.test:{port}/x"), "logins": false }));
    assert!(said.text.contains("Page /x") && !said.text.contains("the user's browser"), "{}", said.text);

    // Stop closes it; what was done is kept, the pictures too.
    run.task(|t, window, cx| {
        let view = t.tabs.iter().find_map(|item| match &item.kind {
            TabKind::Browser(v) if item.id == tab => Some(v.clone()),
            _ => None,
        });
        t.web_word(&view.unwrap(), AgentWord::Stop, window, cx);
    });
    let said = run.ask("browser_look", json!({ "tab": tab }));
    assert!(said.error && said.text.contains("not open to you"), "{}", said.text);
    let call = run.call("browser_open", json!({ "url": site, "goal": "Again" }));
    assert_eq!(run.asked(), "open console.test look", "stopped, it is asked about anew");
    run.say(Say::No);
    assert!(run.told(&call).text.contains("did not let you"));

    // A tab the user opened is asked for, whatever the agent may in its own; done, its word is taken back all the same.
    let call = run.call("browser_open", json!({ "url": site, "goal": "Work", "act": true }));
    run.asked();
    run.say(Say::Yes);
    run.told(&call);
    let own = run.task(|t, _, _| t.test_web_tab(Who::Main));
    let theirs = run.task(|t, window, cx| {
        let mark = crate::browser::user_mark(&t.root);
        t.add_page(crate::browser::Source::Url(site.clone()), false, Some(mark), window, cx);
        t.tabs.last().unwrap().id
    });
    let call = run.call("browser_open", json!({ "tab": theirs, "url": site, "goal": "There", "act": true }));
    assert_eq!(run.asked(), "open console.test act");
    run.say(Say::No);
    run.told(&call);
    run.ask("browser_act", json!({ "tab": own, "done": true }));
    let stop = |t: &mut TaskView, word: AgentWord, window: &mut Window, cx: &mut gpui_kit::Context<TaskView>| {
        let view = t.tabs.iter().find_map(|item| match &item.kind {
            TabKind::Browser(v) if item.id == own => Some(v.clone()),
            _ => None,
        });
        t.web_word(&view.unwrap(), word, window, cx);
    };
    // To look only from now on: to act is asked for again.
    run.task(|t, window, cx| stop(t, AgentWord::Give(false), window, cx));
    run.ask("browser_act", json!({ "tab": own, "done": true }));
    let call = run.call("browser_open", json!({ "url": site, "goal": "Work", "act": true }));
    assert_eq!(run.asked(), "open console.test act");
    run.say(Say::No);
    run.told(&call);
    assert!(!run.ask("browser_open", json!({ "url": site, "goal": "See" })).error, "to look, it may still");
    run.ask("browser_act", json!({ "tab": own, "done": true }));
    run.task(|t, window, cx| stop(t, AgentWord::Stop, window, cx));
    let call = run.call("browser_open", json!({ "url": site, "goal": "See" }));
    assert_eq!(run.asked(), "open console.test look");
    run.say(Say::Yes);
    run.told(&call);
    // Its tab closed, it is over too.
    let own = run.task(|t, _, _| t.test_web_tab(Who::Main));
    run.task(|t, window, cx| {
        let ix = t.tabs.iter().position(|i| i.id == own).unwrap();
        t.close_tab(ix, window, cx);
    });
    let call = run.call("browser_open", json!({ "url": site, "goal": "See" }));
    assert_eq!(run.asked(), "open console.test look");
    run.say(Say::No);
    run.told(&call);
    let (kept, visit) = run.until("the visits written", |_| {
        let all = super::visits::read_all(&repo);
        all.iter().any(|(_, v)| v.ended == "You stopped it.").then(|| all.into_iter().find(|(_, v)| v.ended == "The agent said it was done." && v.lines.iter().any(|l| l.text.contains("\"Done\"")))).flatten()
    });
    let lines: Vec<&str> = visit.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(lines.iter().any(|l| l.contains("\"Done\"; Name: \"Old\" → \"New\" (sent POST console.test")), "{lines:?}");
    let pictures: Vec<_> = visit.lines.iter().flat_map(|l| &l.pictures).collect();
    assert!(!pictures.is_empty() && pictures.iter().all(|p| kept.join(p).is_file()), "{lines:?}");

    // Presenting, or turned off: closed.
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, web_agents_logins: false, ..Default::default() });
    assert!(run.ask("browser_open", json!({ "url": site, "goal": "See" })).text.contains("closed to agents"));
    run.task(|t, _, cx| t.shut_down(cx));
    unsafe { std::env::remove_var("IDEAE_CHROME") };
    crate::browser::forget(&repo);
    assert!(super::visits::read_all(&repo).is_empty());
}
