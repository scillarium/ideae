/// The key a click opens a link in a tab of its own with, as CDP's modifiers count it:
/// Ctrl, Meta (Cmd) on macOS.
const NEW_TAB: u32 = if cfg!(target_os = "macos") { 4 } else { 2 };
use super::*;

/// A profile's lock names a Chrome while that Chrome lives; not a program that took its number since.
#[cfg(unix)]
#[std::prelude::v1::test]
fn a_profile_is_held_by_the_chrome_of_its_lock() {
    let dir = crate::testing::fresh("holder-test");
    let sleep = crate::procs::which("sleep").unwrap();
    // A copy, named so to ps on every system (a link is its target's name on macOS).
    let chrome = dir.join("chrome-stand-in");
    std::fs::copy(&sleep, &chrome).unwrap();
    let lock = dir.join("SingletonLock");
    let held = |program: &Path| {
        // The copy just written is held open a moment by any fork of another test's thread until it execs.
        let started = Instant::now();
        let mut child = loop {
            match std::process::Command::new(program).arg("30").spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && started.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(20)),
                spawned => break spawned.unwrap(),
            }
        };
        let _ = std::fs::remove_file(&lock);
        std::os::unix::fs::symlink(format!("some-host-name-{}", child.id()), &lock).unwrap();
        let holder = profile_holder(&dir);
        child.kill().unwrap();
        child.wait().unwrap();
        (child.id(), holder, profile_holder(&dir))
    };
    let (pid, while_alive, after) = held(&chrome);
    assert_eq!(while_alive, Some(pid));
    assert_eq!(after, None);
    let (_, other, _) = held(&sleep);
    assert_eq!(other, None, "a lock's number taken by another program");
    let _ = std::fs::remove_dir_all(&dir);
}

#[std::prelude::v1::test]
fn a_tab_has_the_page_asked_for_or_one_under_it() {
    let pr = "https://github.com/o/r/pull/61";
    assert!(same_page(pr, pr));
    assert!(same_page("https://github.com/o/r/pull/61/", pr));
    assert!(same_page("https://github.com/o/r/pull/61#issuecomment-1", pr));
    assert!(same_page("https://github.com/o/r/pull/61/files", pr));
    assert!(same_page("https://github.com/o/r/pull/61?w=1", pr));
    assert!(!same_page("https://github.com/o/r/pull/612", pr));
    assert!(!same_page("https://github.com/o/r/pull", pr));
    assert!(!same_page(pr, "https://github.com/o/r"), "a site's first page is not every page of it");
    assert!(!same_page("https://example.com/?a=1&b=2", "https://example.com/?a=1"));
    assert!(same_page("https://example.com/?a=1", "https://example.com/?a=1"));
    assert!(!same_page("about:blank", ""));
}

/// Ends the pictures' Chrome however a test ends: on macOS nothing else does.
/// Ends the owner's Chrome as a test ends, failed or not, and only then
/// removes its profile: a Chrome ending writes its profile out, and one
/// removed before it would be made again.
pub(crate) struct Quit(pub(crate) Owner);
impl Drop for Quit {
    fn drop(&mut self) {
        if let Some(chrome) = slot(&self.0).chrome.lock().ok().and_then(|mut c| c.take()) {
            end(chrome);
        }
        let (profile, all) = match &self.0 {
            // Its waker too, which a call at its port would start it again by.
            Owner::Task(root) => {
                forget(root);
                (profile_of(root), profiles_dir())
            }
            Owner::User(browser) => (user_profile_path(browser), user_profiles_dir()),
            Owner::Pictures => return,
        };
        // What Chrome still writes as it ends makes it again: removed until it stays gone half a second.
        let (started, mut gone) = (Instant::now(), None::<Instant>);
        while started.elapsed() < Duration::from_secs(4) && gone.is_none_or(|at| at.elapsed() < Duration::from_millis(500)) {
            if profile.exists() {
                let _ = std::fs::remove_dir_all(&profile);
                gone = None;
            } else if gone.is_none() {
                gone = Some(Instant::now());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir(all);
    }
}

fn end(mut chrome: Arc<Chrome>) {
    let started = Instant::now();
    // A page's writer lets go of it once the page is closed.
    while started.elapsed() < Duration::from_secs(3) {
        match Arc::try_unwrap(chrome) {
            Ok(owned) => return drop(owned),
            Err(shared) => chrome = shared,
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Still held by a page's thread: ended all the same, or it is left
    // running when the test is over, a gigabyte each time.
    chrome.close();
}

#[core::prelude::v1::test]
fn a_task_s_link_opens_where_its_settings_say() {
    let (tab, system) = (Path::new("/tasks/links-in-tabs"), Path::new("/tasks/links-in-system"));
    // A tab of the user's browser unless set otherwise.
    let mut own = crate::layers::Overrides::default();
    own.links_open_in = Some("system".into());
    crate::layers::set_project(system, Arc::new(crate::layers::resolve(&Default::default(), None, None, &own)));
    assert!(opens_in_tab(tab, "https://jira.example.com/browse/DEV-1") || !cfg!(unix));
    assert!(!opens_in_tab(tab, "http://localhost:3000/"), "a stand's: the task's own browser");
    assert!(!opens_in_tab(tab, "http://127.0.0.1:8080/x"));
    assert!(!opens_in_tab(tab, "mailto:someone@example.com"));
    assert!(!opens_in_tab(system, "https://jira.example.com/browse/DEV-1"), "the system's browser where set so");
}

#[core::prelude::v1::test]
fn a_site_named_for_the_system_s_browser() {
    assert!(host_named("example.com", "https://example.com/x"));
    assert!(host_named("*.example.com", "https://sso.EXAMPLE.com:8443/login"));
    assert!(host_named("*.example.com", "https://example.com/"));
    assert!(!host_named("example.com", "https://sso.example.com/"));
    assert!(!host_named("*.example.com", "https://notexample.com/"));
    assert_eq!(host_of("https://u:p@[::1]:8080/x"), Some("::1".into()));
}

#[core::prelude::v1::test]
fn an_address_without_its_secrets() {
    assert_eq!(without_secrets("https://jira.example.com/browse/DEV-1?focusedId=5#comment-1"), "https://jira.example.com/browse/DEV-1?focusedId=5#comment-1");
    assert_eq!(without_secrets("https://app.example/cb?code=abc&state=x&tab=2"), "https://app.example/cb?tab=2");
    assert_eq!(without_secrets("https://b.s3.example/f?X-Amz-Signature=1&X-Amz-Credential=2"), "https://b.s3.example/f");
    assert_eq!(without_secrets("https://app.example/#access_token=xyz&type=bearer"), "https://app.example/");
    assert_eq!(without_secrets("https://пример.example/путь?токен=1&csrf_token=2"), "https://пример.example/путь?токен=1");
}

#[core::prelude::v1::test]
fn an_ordinary_chrome_s_version_and_agent() {
    assert_eq!(major_in("Google Chrome 158.0.8127.36 "), Some("158".into()));
    assert_eq!(major_in("Chromium 158.0.8127.36 snap"), Some("158".into()));
    assert_eq!(major_in("158.0.8127.36"), Some("158".into()));
    assert_eq!(major_in("Chromium"), None);
    assert_eq!(major_of_product("HeadlessChrome/158.0.8127.36"), "158");
    let agent = ordinary_agent("158", false);
    assert!(agent.starts_with("Mozilla/5.0 (") && agent.ends_with(") AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36"), "{agent}");
    assert!(ordinary_agent("158", true).ends_with(" Safari/537.36 Edg/158.0.0.0"));
}

#[core::prelude::v1::test]
fn a_task_keeps_its_port() {
    // By its key, not its path: the key has the state's folder in it, which
    // tests running beside this one change (IDEAE_STATE).
    let port = super::port_of("/state\0/w/a");
    assert_eq!(port, super::port_of("/state\0/w/a"));
    assert!((21000..30000).contains(&port));
    assert_ne!(port, super::port_of("/state\0/w/b"));
    assert_ne!(port, super::port_of("/other\0/w/a"), "another state, another port");
    assert!(super::task_key(Path::new("/w/a")).ends_with("\0/w/a"));
}

#[core::prelude::v1::test]
fn problems_of_a_page() {
    let thrown =
        json!({ "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: x is undefined\n    at f (app.js:3:5)" } } });
    assert_eq!(problem("Runtime.exceptionThrown", &thrown).unwrap(), "TypeError: x is undefined\n    at f (app.js:3:5)");
    let logged = json!({ "type": "error", "args": [{ "type": "string", "value": "bad" }, { "type": "number", "value": 3 }],
        "stackTrace": { "callFrames": [{ "url": "http://x/app.js", "lineNumber": 9 }] } });
    assert_eq!(problem("Runtime.consoleAPICalled", &logged).unwrap(), "console.error: bad 3 (http://x/app.js:10)");
    assert!(problem("Runtime.consoleAPICalled", &json!({ "type": "log", "args": [] })).is_none());
    let failed = json!({ "entry": { "level": "error", "text": "Failed to load resource: 500", "url": "http://x/api" } });
    assert_eq!(problem("Log.entryAdded", &failed).unwrap(), "Failed to load resource: 500 (http://x/api)");
}

/// Needs Chrome (or `IDEAE_CHROME`): `cargo test -- --ignored pictures`.
#[core::prelude::v1::test]
#[ignore]
fn pictures_a_page_at_the_size_asked() {
    let _quit = Quit(Owner::Pictures);
    let out = std::env::temp_dir().join(format!("ideae-shot-test-{}.png", std::process::id()));
    shot("data:text/html,<body style='margin:0;background:rgb(0,128,0)'>", 640, 400, &out).unwrap();
    let image = image::open(&out).unwrap().into_rgba8();
    assert_eq!(image.dimensions(), (640, 400));
    assert!(image.pixels().all(|p| p.0 == [0, 128, 0, 255]), "the page, all of the picture");
    assert!(shot("http://127.0.0.1:9/", 640, 400, &out).is_err(), "nothing serves there");
    let _ = std::fs::remove_file(&out);
}

/// Needs Chrome (or `IDEAE_CHROME`): `cargo test -- --ignored picks`.
#[core::prelude::v1::test]
#[ignore]
fn picks_an_element_out_of_a_scrolled_page() {
    let page = "data:text/html,<body style='margin:0'><div style='height:1500px'></div>\
            <ul id='users'><li class='row'>Ada</li><li class='row'>\
            <a class='name' href='/b' style='display:inline-block;width:120px;height:30px;background:rgb(255,0,0);color:rgb(255,0,0)'>Grace Hopper</a>\
            </li></ul><div style='height:1500px'></div>";
    let _quit = Quit(Owner::Pictures);
    let (frames, _kept) = async_channel::bounded(64);
    let out = spawn_page(Owner::Pictures, Source::Url(page.into()), frames);
    let eval = |expression: &str| {
        call(&out, "Runtime.evaluate", json!({ "expression": expression, "returnByValue": true })).map(|r| r["result"]["value"].clone())
    };
    call(&out, "Emulation.setDeviceMetricsOverride", json!({ "width": 800, "height": 600, "deviceScaleFactor": 2, "mobile": false }));
    let started = Instant::now();
    while eval("!!document.querySelector('a.name')") != Some(json!(true)) {
        assert!(started.elapsed() < Duration::from_secs(20), "the page loads");
        std::thread::sleep(Duration::from_millis(50));
    }
    eval("window.scrollTo(0, 1400)");
    let at = eval("(() => { const r = document.querySelector('a.name').getBoundingClientRect(); return [r.left + 5, r.top + 5] })()").unwrap();
    let (x, y) = (at[0].as_f64().unwrap() as f32, at[1].as_f64().unwrap() as f32);
    assert!(y > 0. && y < 600., "the link is in view at {y}");

    let hover = element_box(&out, x, y).expect("an element there");
    assert_eq!((hover.size.width, hover.size.height), (px(120.), px(30.)));
    assert_eq!((hover.origin.x + px(5.), hover.origin.y + px(5.)), (px(x), px(y)));

    let dir = std::env::temp_dir().join(format!("ideae-pick-test-{}", std::process::id()));
    let message = pick(&out, x, y, &dir).expect("the element, described").text;
    assert!(message.contains("the element `a.name`:"), "the shortest selector that finds it alone: {message}");
    assert!(message.contains("<a class=\"name\" href=\"/b\"") && message.contains("text: \"Grace Hopper\""), "{message}");
    let picture = message.lines().find_map(|l| l.strip_prefix("picture: ")).expect("a picture");
    let image = image::open(picture).unwrap().into_rgba8();
    assert_eq!(image.dimensions(), (240, 60));
    assert!(image.pixels().all(|p| p.0 == [255, 0, 0, 255]), "the picture is the link and nothing around it");

    let at = eval("(() => { const r = document.querySelector('li').getBoundingClientRect(); return [r.right - 5, r.top + 5] })()").unwrap();
    let message = pick(&out, at[0].as_f64().unwrap() as f32, at[1].as_f64().unwrap() as f32, &dir).expect("the first row").text;
    assert!(message.contains("the element `li.row:nth-of-type(1)`:"), "one of two alike: {message}");
    let _ = std::fs::remove_dir_all(&dir);
    drop(out);
}

/// What headless Chrome would show nowhere or keep to itself comes to
/// the tab: a dialog, a select's list, the cursor, the page's errors, a
/// page it opens, its title and the address of a page of an app.
/// On a screen of two pixels to one Chrome sends the frames of a page in
/// motion with one pixel to each CSS pixel and the sharp one after them
/// with two: both are drawn as large, and as large as the page's place.
#[core::prelude::v1::test]
fn a_frame_is_as_wide_as_the_page_s_place_whatever_its_pixels() {
    let moving = frame_drawn(623., (623., 518.));
    let sharp = frame_drawn(623., (1246., 1036.));
    assert_eq!((moving, sharp), ((623., 518.), (623., 518.)));
    assert_eq!(frame_drawn(934.5, (623., 518.)), (934.5, 777.), "zoomed, by the zoom");
    // The place made narrower, and the frame of the new size not come yet: smaller, in shape.
    assert_eq!(frame_drawn(500., (1246., 1036.)).1.round(), 416.);
}

/// As headless Chrome sent them, by hand: the page made 700×1000 from
/// 1150×430, then given a phone's size by another client.
#[core::prelude::v1::test]
fn a_page_sized_by_another_is_shown_whole() {
    assert!(!in_shape((700., 262.), (700, 1000)), "cut out of the page's size of before");
    for (pixels, page) in [((700., 1000.), (700, 1000)), ((199., 430.), (390, 844)), ((680., 430.), (780, 493)), ((1869., 1036.), (934, 518)), ((50., 50.), (0, 0))] {
        assert!(in_shape(pixels, page), "{pixels:?} of {page:?}");
    }
    let mut asked = vec![(1150, 430), (900, 700), (700, 1000)];
    assert_eq!(whose_size(&mut asked, (1150, 430)), None, "of before, on its way out");
    assert_eq!(whose_size(&mut asked, (700, 1000)), None);
    assert_eq!(asked, [(700, 1000)]);
    assert_eq!(whose_size(&mut asked, (390, 844)), Some((390, 844)));
    // There and back: the one between is still on its way after a frame of the first.
    let mut back = vec![(700, 1000), (900, 700), (700, 1000)];
    assert_eq!([(700, 1000), (900, 700), (700, 1000)].map(|page| whose_size(&mut back, page)), [None; 3]);
    assert_eq!(back, [(700, 1000)]);
    let area = size(px(1150.), px(430.));
    let (w, _, factor, offset, _) = fit_all(area, Some((390, 844, false)), 1.);
    let drawn = frame_drawn(w as f32 * factor, (199., 430.));
    assert!(drawn.1 <= 431. && offset > 400., "{drawn:?} at {offset}");
}

mod sized {
    // The macro below writes `#[test]`, which gpui's own name would take.
    use core::prelude::v1::test;
    use super::*;

    /// Another client of a page that stands still (an agent's Playwright) gives
    /// it a phone's size: the tab shows all of it, and has its own size back
    /// once that client leaves. Needs Chrome:
    /// `cargo test -- --ignored a_page_another_sizes_is_whole_and_its_own_again`.
    #[gpui_kit::test]
    #[ignore]
    fn a_page_another_sizes_is_whole_and_its_own_again(cx: &mut gpui_kit::TestAppContext) {
        if no_chrome() {
            return;
        }
        let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let root = std::env::temp_dir().join(format!("ideae-sized-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let owner = Owner::Task(root.clone());
        let _quit = Quit(owner.clone());
        let (handle, view) = {
            let (owner, made) = (owner.clone(), std::rc::Rc::new(std::cell::RefCell::new(None)));
            let kept = made.clone();
            let handle = crate::testing::open_window(cx, move |cx| {
                let bounds = Bounds { origin: Point::default(), size: size(px(1000.), px(600.)) };
                let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
                gpui_kit::open_window(options, cx, move |window, cx| {
                    let view = cx.new(|cx| BrowserView::new(Source::Url("data:text/html,<h1>Still</h1>".into()), owner, window, cx));
                    view.update(cx, |v, cx| v.set_visible(true, cx));
                    *kept.borrow_mut() = Some(view.clone());
                    view
                })
            })
            .0;
            let view = made.borrow_mut().take().unwrap();
            (handle, view)
        };
        let until = |cx: &mut gpui_kit::TestAppContext, what: &str, done: &dyn Fn(&BrowserView) -> bool| {
            let started = Instant::now();
            loop {
                cx.run_until_parked();
                cx.update_window(handle, |_, window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx)).unwrap();
                if view.read_with(cx, |v, _| done(v)) {
                    return;
                }
                assert!(started.elapsed() < Duration::from_secs(20), "{what}: {:?}, asked {:?}", view.read_with(cx, |v, _| v.other_size), view.read_with(cx, |v, _| v.asked.borrow().clone()));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        until(cx, "a frame at the tab's size", &|v| v.frame.is_some() && v.asked.borrow().len() == 1 && v.other_size.is_none());
        let (target, own) = view.read_with(cx, |v, _| (v.target.clone().unwrap(), *v.asked.borrow().last().unwrap()));
        let chrome = slot(&owner).chrome.lock().unwrap().clone().unwrap();
        let mut other = connect(&chrome).unwrap();
        drop(chrome);
        let session = other.call("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), &mut Vec::new()).unwrap();
        other.session = session["sessionId"].as_str().map(str::to_string);
        other.call("Emulation.setDeviceMetricsOverride", json!({ "width": 390, "height": 844, "deviceScaleFactor": 1, "mobile": false }), &mut Vec::new()).unwrap();
        until(cx, "another's size", &|v| v.other_size == Some((390, 844)));
        view.read_with(cx, |v, _| {
            let (area, pixels) = (v.bounds.get().size, v.frame.as_ref().unwrap().size(0));
            let (factor, offset) = v.layout.get();
            let drawn = frame_drawn(390. * factor, (pixels.width.0 as f32, pixels.height.0 as f32));
            assert!(drawn.1 <= f32::from(area.height) + 2. && offset > 0., "all of it in the tab: {drawn:?} at {offset} in {area:?}");
        });
        drop(other);
        until(cx, "its own size again", &|v| v.other_size.is_none());
        let out = view.read_with(cx, |v, _| v.out.clone());
        let started = Instant::now();
        while call(&out, "Runtime.evaluate", json!({ "expression": "innerWidth + 'x' + innerHeight", "returnByValue": true })).is_none_or(|r| r["result"]["value"] != json!(format!("{}x{}", own.0, own.1))) {
            assert!(started.elapsed() < Duration::from_secs(5), "the page told the tab's size again");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// On a screen of two pixels to one the frames of a page's stream have
/// two to one as well, like the picture taken when it rests: with one
/// they were drawn stretched, and the page was soft whenever it moved.
/// Needs Chrome: `cargo test -- --ignored a_stream_has_the_screen_s_pixels`.
#[core::prelude::v1::test]
#[ignore]
fn a_stream_has_the_screen_s_pixels() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("ideae-stream-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let owner = Owner::Task(root.clone());
    let _quit = Quit(owner.clone());
    SCREEN_SCALE.store(200, std::sync::atomic::Ordering::Relaxed);
    let (frames, kept) = async_channel::bounded(64);
    let out = spawn_page(owner, Source::Url("data:text/html,<body style='margin:0'><h1>Sharp</h1>".into()), frames);
    let started = Instant::now();
    while !matches!(kept.try_recv(), Ok(In::Ready { .. })) {
        assert!(started.elapsed() < Duration::from_secs(20), "the page connects");
        std::thread::sleep(Duration::from_millis(20));
    }
    call(&out, "Emulation.setDeviceMetricsOverride", json!({ "width": 800, "height": 600, "deviceScaleFactor": 2, "mobile": false }));
    call(&out, "Page.startScreencast", json!({ "format": "jpeg", "quality": 95, "maxWidth": 1600, "maxHeight": 1200 }));
    let size = |bytes: &[u8], format| image::load_from_memory_with_format(bytes, format).map(|picture| (picture.width(), picture.height())).ok();
    let began = Instant::now();
    let stream = loop {
        call(&out, "Runtime.evaluate", json!({ "expression": "document.body.style.background = '#' + Math.floor(Math.random() * 900 + 100)" }));
        match kept.try_recv() {
            Ok(In::Frame(bytes, ..)) if size(&bytes, image::ImageFormat::Jpeg) != Some((800, 600)) || began.elapsed() > Duration::from_secs(3) => break size(&bytes, image::ImageFormat::Jpeg),
            _ => assert!(began.elapsed() < Duration::from_secs(10), "a frame comes"),
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    let shot = call(&out, "Page.captureScreenshot", json!({ "format": "png" })).and_then(|r| base64::engine::general_purpose::STANDARD.decode(r["data"].as_str()?).ok()).unwrap_or_default();
    assert_eq!((stream, size(&shot, image::ImageFormat::Png)), (Some((1600, 1200)), Some((1600, 1200))));
    let _ = std::fs::remove_dir_all(&root);
}

/// One at a time: three Chromes starting at once, beside all the check
/// runs then, take longer to answer than a test waits for one.
pub(crate) static ONE_CHROME: Mutex<()> = Mutex::new(());

/// A machine with no Chrome cannot run these, and says so: the check
/// before a push goes on with the rest instead of ending there.
pub(crate) fn no_chrome() -> bool {
    let none = std::env::var_os("IDEAE_CHROME").is_none() && find_chrome().is_none();
    if none {
        eprintln!("SKIPPED: no Chrome or Chromium here (name one in IDEAE_CHROME)");
    }
    none
}

/// Needs Chrome: `cargo test -- --ignored a_page_tells_the_tab`.
#[core::prelude::v1::test]
#[ignore]
fn a_page_tells_the_tab() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("ideae-web-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let owner = Owner::Task(root.clone());
    let _quit = Quit(owner.clone());
    let adopted = page_events(&root);
    let html = "<title>Shop</title><body style='margin:0'>\
            <select id='s' style='position:absolute;left:10px;top:10px;width:100px;height:20px'>\
            <optgroup label='Fruit'><option>Apple</option><option disabled>Pear</option></optgroup><option>Other</option></select>\
            <a href='#x' id='l' style='position:absolute;left:10px;top:100px;width:100px;height:20px;display:block'>link</a>\
            <input id='d' type='date' value='2026-01-02' style='position:absolute;left:10px;top:200px;width:160px;height:24px'>\
            <script>document.getElementById('s').onchange = (e) => console.error('chose', e.target.value); \
            document.getElementById('d').onchange = (e) => console.error('dated', e.target.value)</script>";
    // A server of its own: a data: page may not go anywhere, not even to its #fragment.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let page = format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port());
    std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        for mut stream in server.incoming().flatten() {
            let mut asked = [0u8; 2048];
            let _ = stream.read(&mut asked);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
        }
    });
    let (tx, rx) = async_channel::bounded(64);
    let out = spawn_page(owner, Source::Url(page.clone()), tx);
    let started = Instant::now();
    let wait = |what: &str, found: &mut dyn FnMut(&In) -> bool| loop {
        assert!(started.elapsed() < Duration::from_secs(30), "waited for {what}");
        match rx.try_recv() {
            Ok(message) if found(&message) => return message,
            Ok(In::Error(e)) => panic!("waiting for {what}: {e}"),
            Ok(_) => {}
            Err(async_channel::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => panic!("the page ended waiting for {what}"),
        }
    };
    wait("the title", &mut |m| matches!(m, In::Title(t) if t == "Shop"));
    // To its sites an ordinary Chrome: Google's sign-in, on a stand's "Sign in with Google", refuses a headless one.
    let said = call(&out, "Runtime.evaluate", json!({ "expression": "navigator.userAgent + ' ' + navigator.webdriver", "returnByValue": true })).unwrap();
    let said = said["result"]["value"].as_str().unwrap().to_string();
    assert!(said.contains(" Chrome/") && !said.contains("Headless") && said.ends_with(" false"), "{said}");
    // A size of its own, as a tab gives its page: the window Chrome starts with is as many
    // pixels whatever its screen, and on one of two to one too low for the date field below.
    let _ = out.send(Out::Resize(800, 600, 1., false, None, String::new()));
    std::thread::sleep(Duration::from_millis(300));
    let mouse = |kind: &str, x: f32, y: f32| {
        let _ = out.send(Out::Command(
            "Input.dispatchMouseEvent",
            json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": u32::from(kind == "mousePressed"), "clickCount": 1 }),
        ));
    };
    let _ = out.send(Out::Move(json!({ "type": "mouseMoved", "x": 20., "y": 110. })));
    wait("the link's cursor", &mut |m| matches!(m, In::Cursor(c) if c == "pointer"));
    // A link Ctrl+clicked (Cmd on macOS, where Ctrl+click is the right button's), or with
    // the middle button: a tab of its own, behind.
    for (button, bit, modifiers) in [("left", 1, NEW_TAB), ("middle", 4, 0)] {
        for kind in ["mousePressed", "mouseReleased"] {
            let _ = out.send(Out::Command(
                "Input.dispatchMouseEvent",
                json!({ "type": kind, "x": 20., "y": 110., "button": button, "buttons": if kind == "mousePressed" { bit } else { 0 }, "clickCount": 1, "modifiers": modifiers }),
            ));
        }
        let asked = Instant::now();
        loop {
            assert!(asked.elapsed() < Duration::from_secs(15), "the link opened by the {button} button, offered to the task");
            match adopted.try_recv() {
                Ok(PageEvent::Opened { target, .. }) => {
                    let _ = call(&out, "Target.closeTarget", json!({ "targetId": target }));
                    break;
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    mouse("mousePressed", 20., 15.);
    mouse("mouseReleased", 20., 15.);
    let In::Select(menu) = wait("the select's list", &mut |m| matches!(m, In::Select(_))) else { unreachable!() };
    let labels: Vec<(&str, bool, Option<&str>)> = menu.choices.iter().map(|c| (c.label.as_str(), c.disabled, c.group.as_deref())).collect();
    assert_eq!(labels, [("Apple", false, Some("Fruit")), ("Pear", true, Some("Fruit")), ("Other", false, None)]);
    assert_eq!((menu.bounds.origin.x, menu.bounds.size.width), (px(10.), px(100.)));
    let choose = "((i) => { const s = window.__ideaeSelect; s.selectedIndex = i; s.dispatchEvent(new Event('change', { bubbles: true })); })(2)";
    let _ = out.send(Out::Command("Runtime.evaluate", json!({ "expression": choose, "contextId": menu.context })));
    wait("the error the page logs", &mut |m| matches!(m, In::Problem(p) if p.starts_with("console.error: chose Other")));

    // Keys open the list too: Alt+Down on the select, which has the focus.
    let key = |kind: &str, key: &str, code: &str, vk: u32, modifiers: u32| {
        let _ = out.send(Out::Command("Input.dispatchKeyEvent", json!({ "type": kind, "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers })));
    };
    key("rawKeyDown", "ArrowDown", "ArrowDown", 40, 1);
    key("keyUp", "ArrowDown", "ArrowDown", 40, 1);
    let In::Select(menu) = wait("the list from the keyboard", &mut |m| matches!(m, In::Select(_))) else { unreachable!() };
    assert_eq!(menu.selected, Some(2), "the choice made is the list's");

    // A date's calendar mark opens a picker the tab draws, and the value comes back into the field.
    mouse("mousePressed", 160., 212.);
    mouse("mouseReleased", 160., 212.);
    let In::Picker(picker) = wait("the date's picker", &mut |m| matches!(m, In::Picker(_))) else { unreachable!() };
    assert_eq!((picker.kind.as_str(), picker.value.as_str()), ("date", "2026-01-02"));
    let set = "((v) => { const e = window.__ideaePicker; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, v); \
            e.dispatchEvent(new Event('change', { bubbles: true })); })('2026-03-04')";
    let _ = out.send(Out::Command("Runtime.evaluate", json!({ "expression": set, "contextId": picker.context })));
    wait("the date set", &mut |m| matches!(m, In::Problem(p) if p.starts_with("console.error: dated 2026-03-04")));
    // Its own fields still take a click.
    mouse("mousePressed", 20., 212.);
    mouse("mouseReleased", 20., 212.);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!std::iter::from_fn(|| rx.try_recv().ok()).any(|m| matches!(m, In::Picker(_))), "a click on the day is the field's");

    // An area of the page, as a picture.
    let dir = std::env::temp_dir().join(format!("ideae-area-test-{}", std::process::id()));
    let area = pick_area(&out, (10., 10.), (110., 30.), &dir).expect("the area");
    assert_eq!(area.label, "area 100×20");
    let picture = area.text.lines().find_map(|l| l.strip_prefix("picture: ")).expect("a picture");
    assert_eq!(image::open(picture).unwrap().into_rgba8().dimensions(), (100, 20));
    let _ = std::fs::remove_dir_all(&dir);

    mouse("mousePressed", 20., 110.);
    mouse("mouseReleased", 20., 110.);
    wait("the address within the page", &mut |m| matches!(m, In::Url(u) if *u == format!("{page}#x")));

    let _ = out.send(Out::Command("Runtime.evaluate", json!({ "expression": "setTimeout(() => window.__answer = confirm('Sure?'))" })));
    let In::Dialog(dialog) = wait("the dialog", &mut |m| matches!(m, In::Dialog(_))) else { unreachable!() };
    assert_eq!((dialog.kind.as_str(), dialog.message.as_str()), ("confirm", "Sure?"));
    let _ = out.send(Out::Command("Page.handleJavaScriptDialog", json!({ "accept": true })));
    let answered = call(&out, "Runtime.evaluate", json!({ "expression": "window.__answer", "returnByValue": true })).unwrap();
    assert_eq!(answered["result"]["value"], json!(true), "the page has the answer and goes on");

    // A phone's size says it is a phone, to the page's scripts too.
    let pixel = user_agent("Pixel 8", "130");
    let _ = out.send(Out::Resize(412, 915, 1., true, pixel, String::new()));
    let started_ua = Instant::now();
    loop {
        let said = call(&out, "Runtime.evaluate", json!({ "expression": "navigator.userAgent + ' ' + screen.width + ' ' + (navigator.userAgentData || {}).mobile", "returnByValue": true }));
        let said = said.and_then(|r| r["result"]["value"].as_str().map(str::to_string)).unwrap_or_default();
        if said.contains("Android 14; Pixel 8") && said.ends_with(" 412 true") {
            break;
        }
        assert!(started_ua.elapsed() < Duration::from_secs(10), "the page as a phone's: {said}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = out.send(Out::Resize(800, 600, 1., false, None, String::new()));
    let ready_target = loop {
        // The DevTools of the page connects to it.
        let port = slot(&Owner::Task(root.clone())).chrome.lock().unwrap().as_ref().map(|c| c.port).unwrap();
        let id = call(&out, "Target.getTargetInfo", json!({})).and_then(|r| r["targetInfo"]["targetId"].as_str().map(str::to_string));
        if let Some(id) = id {
            break (port, id);
        }
    };
    let (devtools_tx, devtools_rx) = async_channel::bounded(64);
    let devtools_url = format!("http://127.0.0.1:{0}/devtools/inspector.html?ws=127.0.0.1:{0}/devtools/page/{1}", ready_target.0, ready_target.1);
    let devtools = spawn_page(Owner::Task(root.clone()), Source::Url(devtools_url), devtools_tx);
    let started_dt = Instant::now();
    loop {
        // Its Elements panel shows the page's select once connected.
        let shown = call(&devtools, "Runtime.evaluate", json!({ "expression": "document.deepText ? 0 : (() => { const walk = (n) => n.shadowRoot ? walk(n.shadowRoot) + [...n.shadowRoot.querySelectorAll('*')].map(walk).join('') : ''; return [...document.querySelectorAll('*')].map((e) => (e.shadowRoot ? walk(e) : '') + (e.textContent || '')).join('').includes('optgroup') })()", "returnByValue": true }));
        if shown.is_some_and(|r| r["result"]["value"] == json!(true)) {
            break;
        }
        assert!(started_dt.elapsed() < Duration::from_secs(20), "DevTools shows the page's elements");
        std::thread::sleep(Duration::from_millis(200));
    }
    // The page still draws with DevTools open: its window is its own.
    let frames = || {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            match rx.try_recv() {
                Ok(In::Frame(..)) => return true,
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        false
    };
    let _ = out.send(Out::Resize(700, 500, 1., false, None, String::new()));
    std::thread::sleep(Duration::from_millis(300));
    let _ = out.send(Out::Command("Runtime.evaluate", json!({ "expression": "document.body.style.background = 'red'" })));
    assert!(frames(), "frames with DevTools open");
    drop((devtools, devtools_rx));

    let _ = out.send(Out::Command("Runtime.evaluate", json!({ "expression": "window.open('about:blank#opened')", "userGesture": true })));
    let asked = Instant::now();
    let opened = loop {
        assert!(asked.elapsed() < Duration::from_secs(15), "the page it opened, offered to the task");
        match adopted.try_recv() {
            Ok(PageEvent::Opened { target, by_page, .. }) => {
                assert!(by_page, "opened by the page, so shown in front");
                break target;
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let (tx2, rx2) = async_channel::bounded(64);
    let other = spawn_page(Owner::Task(root.clone()), Source::Target(opened), tx2);
    let started = Instant::now();
    let wait2 = |what: &str, found: &dyn Fn(&In) -> bool| loop {
        assert!(started.elapsed() < Duration::from_secs(10), "waited for {what}");
        match rx2.try_recv() {
            Ok(message) if found(&message) => return,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    wait2("the opened page's address", &|m| matches!(m, In::Navigated { url, .. } if url.ends_with("#opened")));
    let _ = other.send(Out::Command("Runtime.evaluate", json!({ "expression": "window.close()" })));
    wait2("the opened page to close itself", &|m| matches!(m, In::Closed));
    drop((out, other));
    let _ = std::fs::remove_dir_all(&root);
}

/// A task's Chrome ended a while after its last page; a call at the
/// task's port, as an agent's Playwright makes one, starts it again.
/// Needs Chrome: `cargo test -- --ignored a_task_s_browser_wakes`.
#[core::prelude::v1::test]
#[ignore]
fn a_task_s_browser_wakes_when_called() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("ideae-wake-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let owner = Owner::Task(root.clone());
    let _quit = Quit(owner.clone());
    let (tx, rx) = async_channel::bounded(64);
    let out = spawn_page(owner.clone(), Source::Url("about:blank".into()), tx);
    let started = Instant::now();
    while !matches!(rx.try_recv(), Ok(In::Ready { .. })) {
        assert!(started.elapsed() < Duration::from_secs(20), "the page connects");
        std::thread::sleep(Duration::from_millis(20));
    }
    let first = slot(&owner).chrome.lock().unwrap().as_ref().map(|c| c.child.lock().unwrap().id()).unwrap();
    drop((out, rx));
    while slot(&owner).waker.lock().unwrap().is_none() {
        assert!(started.elapsed() < Duration::from_secs(20), "Chrome ends and the port waits");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(slot(&owner).chrome.lock().unwrap().is_none(), "no Chrome while the port waits");
    // As long as a call is held while Chrome starts: on a busy machine that takes seconds.
    let version = devtools_version_within(task_port(&root), Duration::from_secs(20)).expect("the call answered, by a Chrome started for it");
    assert!(version["webSocketDebuggerUrl"].is_string(), "{version}");
    let chrome = slot(&owner).chrome.lock().unwrap().clone().expect("a Chrome again");
    let second = chrome.child.lock().unwrap().id();
    assert_ne!(first, second);
    // An agent's Playwright, at the port itself, drives a page no tab shows.
    let mut agent = connect(&chrome).unwrap();
    drop(chrome);
    let page = agent.call("Target.createTarget", json!({ "url": "about:blank" }), &mut Vec::new()).unwrap();
    agent.call("Target.attachToTarget", json!({ "targetId": page["targetId"], "flatten": true }), &mut Vec::new()).unwrap();
    std::thread::sleep(CHROME_IDLE * 4);
    let still = slot(&owner).chrome.lock().unwrap().as_ref().map(|c| c.child.lock().unwrap().id());
    assert_eq!(still, Some(second), "Chrome kept while an agent drives it");
    drop(agent);
    let started = Instant::now();
    while slot(&owner).waker.lock().unwrap().is_none() {
        assert!(started.elapsed() < Duration::from_secs(20), "Chrome ends once the agent lets go, and the port waits");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&root);
}


/// The sockets of `pid` and its children's that listen for a TCP connection.
#[cfg(target_os = "linux")]
fn listening(pid: u32) -> Vec<String> {
    use ideae_core::procs::table;
    let pids: Vec<i32> = std::iter::once(pid as i32).chain(table::descendants(pid as i32)).collect();
    assert!(pids.len() > 1, "Chrome's processes found: {pids:?}");
    let inodes: HashSet<String> = pids.iter().flat_map(|&p| table::socket_inodes(p)).collect();
    table::tcp_sockets().into_iter().filter(|s| s.listens() && inodes.contains(&s.inode)).map(|s| format!("{} {}", s.local, s.inode)).collect()
}

#[cfg(target_os = "macos")]
fn listening(pid: u32) -> Vec<String> {
    let tree = std::process::Command::new("pgrep").args(["-P", &pid.to_string()]).output().unwrap();
    let mut pids = vec![pid.to_string()];
    pids.extend(String::from_utf8_lossy(&tree.stdout).lines().map(str::to_string));
    let out = std::process::Command::new("lsof").args(["-a", "-p", &pids.join(","), "-iTCP", "-sTCP:LISTEN", "-Fn"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with('n')).map(str::to_string).collect()
}

/// The user's Chrome, over its pipe: pages shown and driven as a task's
/// are, two at once on the one connection; no port of it listens, no
/// DevToolsActivePort says where one is, and a site sees an ordinary
/// Chrome. Needs Chrome: `cargo test -- --ignored a_user_browser_has_no_port`.
#[core::prelude::v1::test]
#[ignore]
fn a_user_browser_has_no_port() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("test-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    // A page of this machine is a secure context, as a site's is: navigator.credentials is there.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port());
    std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        let html = "<title>One</title><h1 style='font-size:60px'>One</h1>";
        for mut stream in server.incoming().flatten() {
            let mut asked = [0u8; 2048];
            let _ = stream.read(&mut asked);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
        }
    });
    let open = |title: &str| {
        let (tx, rx) = async_channel::bounded(256);
        let url = if title == "One" { site.clone() } else { format!("data:text/html,<title>{title}</title><h1 style='font-size:60px'>{title}</h1>") };
        let out = spawn_page(owner.clone(), Source::Url(url), tx);
        (out, rx)
    };
    let wait = |rx: &async_channel::Receiver<In>, what: &str, found: &mut dyn FnMut(&In) -> bool| {
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < Duration::from_secs(30), "waited for {what}");
            match rx.try_recv() {
                Ok(message) if found(&message) => return message,
                Ok(In::Error(e)) => panic!("waiting for {what}: {e}"),
                Ok(_) => {}
                Err(async_channel::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => panic!("the page ended waiting for {what}"),
            }
        }
    };
    let (one, one_rx) = open("One");
    let (two, two_rx) = open("Two");
    let In::Ready { port, .. } = wait(&one_rx, "the page", &mut |m| matches!(m, In::Ready { .. })) else { unreachable!() };
    assert_eq!(port, 0);
    wait(&one_rx, "the first title", &mut |m| matches!(m, In::Title(t) if t == "One"));
    wait(&two_rx, "the second title", &mut |m| matches!(m, In::Title(t) if t == "Two"));
    let _ = two.send(Out::Resize(640, 480, 1., false, None, String::new()));
    let In::Frame(frame, ..) = wait(&two_rx, "a frame", &mut |m| matches!(m, In::Frame(bytes, ..) if !bytes.is_empty())) else { unreachable!() };
    assert!(image::load_from_memory(&frame).is_ok());

    let said = call(&one, "Runtime.evaluate", json!({ "expression": "navigator.userAgent + ' ' + navigator.webdriver", "returnByValue": true })).unwrap();
    let said = said["result"]["value"].as_str().unwrap().to_string();
    assert!(said.contains(" Chrome/") && !said.contains("Headless") && said.ends_with(" false"), "{said}");
    // A passkey asked for is refused at once, not left waiting for a dialog nobody sees, and the tab is told.
    let refused = call(
        &one,
        "Runtime.evaluate",
        json!({ "expression": "navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32) } }).then(() => 'given', (e) => e.name)", "awaitPromise": true, "returnByValue": true }),
    )
    .unwrap();
    assert_eq!(refused["result"]["value"], "NotAllowedError");
    wait(&one_rx, "the tab told of the passkey", &mut |m| matches!(m, In::Passkey));

    let chrome = slot(&owner).chrome.lock().unwrap().clone().unwrap();
    assert!(chrome.pipe.is_some() && chrome.port == 0);
    assert!(!chrome.profile.join("DevToolsActivePort").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&chrome.profile).unwrap().permissions().mode() & 0o777, 0o700);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let pid = chrome.child.lock().unwrap().id();
        assert_eq!(listening(pid), Vec::<String>::new());
    }
    drop(chrome);

    // A page closed ends its reader, and the other goes on.
    let _ = one.send(Out::Close);
    let ended = Instant::now();
    while !one_rx.is_closed() {
        assert!(ended.elapsed() < Duration::from_secs(10), "the closed page's reader ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    let title = call(&two, "Runtime.evaluate", json!({ "expression": "document.title", "returnByValue": true })).unwrap();
    assert_eq!(title["result"]["value"], "Two");
    let _ = two.send(Out::Close);
}

/// A new task's Chrome starts signed in to the project's stands as its
/// last task's was, and to no other site: a stand's cookies and local
/// storage carried, a company's left. Needs Chrome:
/// `cargo test -- --ignored a_new_task_is_signed_in_to_its_stands_only`.
#[core::prelude::v1::test]
#[ignore]
fn a_new_task_is_signed_in_to_its_stands_only() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::temp_dir().join(format!("ideae-seed-test-{}", std::process::id()));
    let repo = base.join("repo");
    let root = |name: &str| {
        let dir = base.join(name);
        std::fs::create_dir_all(repo.join(".git/worktrees").join(name)).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".git"), format!("gitdir: {}", repo.join(".git/worktrees").join(name).display())).unwrap();
        dir
    };
    let (a, b) = (root("a"), root("b"));
    // The stand: a site of this machine that signs you in.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://127.0.0.1:{}/", server.local_addr().unwrap().port());
    std::thread::spawn(move || {
        use std::io::{Read as _, Write as _};
        let html = "<title>Stand</title><script>if (!localStorage.getItem('token')) localStorage.setItem('token', 'stand-token')</script>";
        for mut stream in server.incoming().flatten() {
            let mut asked = [0u8; 2048];
            let _ = stream.read(&mut asked);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nSet-Cookie: session=stand; Max-Age=3600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
        }
    });
    let open = |owner: &Owner| {
        let (tx, rx) = async_channel::bounded(256);
        let out = spawn_page(owner.clone(), Source::Url(site.clone()), tx);
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < Duration::from_secs(30), "the stand's page");
            match rx.try_recv() {
                Ok(In::Title(t)) if t == "Stand" => break,
                Ok(In::Error(e)) => panic!("{e}"),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        (out, rx)
    };
    let set_cookie = |out: &mpsc::Sender<Out>, name: &str, domain: &str| {
        let set = call(out, "Network.setCookie", json!({ "name": name, "value": "1", "domain": domain, "path": "/", "expires": 4102444800i64 })).unwrap();
        assert_eq!(set["success"], true, "{name} on {domain}");
    };

    let task_a = Owner::Task(a.clone());
    let quit_a = Quit(task_a.clone());
    let (out, rx) = open(&task_a);
    set_cookie(&out, "jira", "jira.example.com");
    set_cookie(&out, "seen", "app.stand.test");
    set_cookie(&out, "named", "api.corp-dev.test");
    set_cookie(&out, "parent", ".stand.test");
    // A host its pages were served from by this machine, as its tabs note them.
    // Its Chrome's own: a profile's name holds the state's folder, which tests running beside this one change.
    let running = |owner: &Owner| slot(owner).chrome.lock().unwrap().as_ref().map(|c| c.profile.clone()).unwrap();
    let profile_a = running(&task_a);
    std::fs::write(profile_a.join(seed::STAND_HOSTS), "app.stand.test\n").unwrap();
    let _ = out.send(Out::Close);
    while !rx.is_closed() {
        std::thread::sleep(Duration::from_millis(20));
    }
    // Ended as a task's Chrome ends, its profile written out.
    if let Some(chrome) = slot(&task_a).chrome.lock().unwrap().take() {
        end(chrome);
    }
    assert!(profile_a.join("Default/Cookies").is_file() || profile_a.join("Default/Network/Cookies").is_file());

    let mut own = crate::layers::Overrides::default();
    own.stand_hosts = Some("*.corp-dev.test".into());
    crate::layers::set_project(&b, Arc::new(crate::layers::resolve(&Default::default(), None, None, &own)));
    let task_b = Owner::Task(b.clone());
    let _quit_b = Quit(task_b.clone());
    let (out, _rx) = open(&task_b);
    let all = call(&out, "Network.getAllCookies", json!({})).unwrap();
    let mut names: Vec<String> = all["cookies"].as_array().unwrap().iter().map(|c| format!("{}@{}", c["name"].as_str().unwrap(), c["domain"].as_str().unwrap())).collect();
    names.sort();
    assert_eq!(names, ["named@api.corp-dev.test", "parent@.stand.test", "seen@app.stand.test", "session@127.0.0.1"]);
    let token = call(&out, "Runtime.evaluate", json!({ "expression": "localStorage.getItem('token')", "returnByValue": true })).unwrap();
    assert_eq!(token["result"]["value"], "stand-token", "the stand's local storage came along");
    assert_eq!(std::fs::read_to_string(running(&task_b).join(seed::STAND_HOSTS)).unwrap(), "app.stand.test\n");
    let _ = out.send(Out::Close);
    drop(quit_a);
    let _ = std::fs::remove_dir_all(&base);
}

/// A user's Chrome serves the tabs of many tasks: a page one of them
/// opens comes up in that task, not in another with a tab of the same
/// Chrome. Needs Chrome: `cargo test -- --ignored a_page_opened_by_a_user_tab_goes_to_its_task`.
#[core::prelude::v1::test]
#[ignore]
fn a_page_opened_by_a_user_tab_goes_to_its_task() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let browser = UserBrowser::Space(format!("route-{}", std::process::id()));
    let owner = Owner::User(browser.clone());
    let _quit = Quit(owner.clone());
    let (a, b) = (PathBuf::from("/tasks/a"), PathBuf::from("/tasks/b"));
    let (to_a, to_b) = (user_page_events(&browser, &a), user_page_events(&browser, &b));
    let open = |root: &Path, title: &str| {
        let (tx, rx) = async_channel::bounded(256);
        let out = spawn_page(owner.clone(), Source::Url(format!("data:text/html,<title>{title}</title>")), tx);
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < Duration::from_secs(30), "the page {title}");
            match rx.try_recv() {
                // As a tab of the task tells its page's id.
                Ok(In::Ready { target, .. }) => note_task_page(&owner, &target, root),
                Ok(In::Title(t)) if t == title => break,
                Ok(In::Error(e)) => panic!("{e}"),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        (out, rx)
    };
    let (in_a, _rx_a) = open(&a, "A");
    let (_in_b, _rx_b) = open(&b, "B");
    let _ = in_a.send(Out::Command("Runtime.evaluate", json!({ "expression": "window.open('about:blank#from-a')", "userGesture": true })));
    let started = Instant::now();
    let opened = loop {
        assert!(started.elapsed() < Duration::from_secs(10), "the page A opened came to A");
        if let Ok(PageEvent::Opened { target, by_page, .. }) = to_a.try_recv() {
            assert!(by_page);
            break target;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(to_b.try_recv().is_err(), "nothing of A's went to B");
    // Whatever the opened page opens is A's too.
    assert_eq!(slot(&owner).page_tasks.lock().unwrap().get(&opened), Some(&a));
    // A link Ctrl+clicked in A (Cmd on macOS): Chrome tells no opener, it is A's all the same, behind.
    let link = "document.body.innerHTML = \"<a href='about:blank#ctrl' style='position:fixed;left:0;top:0;width:200px;height:50px;display:block'>link</a>\"";
    let _ = in_a.send(Out::Command("Runtime.evaluate", json!({ "expression": link })));
    std::thread::sleep(Duration::from_millis(200));
    for kind in ["mousePressed", "mouseReleased"] {
        let _ = in_a.send(Out::Command("Input.dispatchMouseEvent", json!({ "type": kind, "x": 20., "y": 20., "button": "left", "buttons": u32::from(kind == "mousePressed"), "clickCount": 1, "modifiers": NEW_TAB })));
    }
    let started = Instant::now();
    loop {
        assert!(started.elapsed() < Duration::from_secs(10), "the page A's link opened came to A");
        if let Ok(PageEvent::Opened { by_page, .. }) = to_a.try_recv() {
            assert!(!by_page, "behind, as a browser opens it");
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(to_b.try_recv().is_err(), "nothing of A's went to B");
}

/// DevTools for a page of the user's Chrome, which has no port to serve
/// them: loaded from inside Chrome, carried over its pipe to the page
/// inspected, and kept from its other pages. Needs Chrome:
/// `cargo test -- --ignored devtools_without_a_port`.
#[core::prelude::v1::test]
#[ignore]
fn devtools_without_a_port() {
    if no_chrome() {
        return;
    }
    let _one = ONE_CHROME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = Owner::User(UserBrowser::Space(format!("devtools-{}", std::process::id())));
    let _quit = Quit(owner.clone());
    let ready = |rx: &async_channel::Receiver<In>, what: &str| {
        let started = Instant::now();
        loop {
            assert!(started.elapsed() < Duration::from_secs(30), "{what}");
            match rx.try_recv() {
                Ok(In::Ready { target, .. }) => return target,
                Ok(In::Error(e)) => panic!("{e}"),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    };
    let (tx, rx) = async_channel::bounded(256);
    let _page = spawn_page(owner.clone(), Source::Url("data:text/html,<title>Inspected</title>".into()), tx);
    let inspected = ready(&rx, "the page");
    let (tx, dev_rx) = async_channel::bounded(256);
    let devtools = spawn_page(owner.clone(), Source::DevTools(inspected), tx);
    ready(&dev_rx, "DevTools' page");
    // As DevTools does: a command through its WebSocket, its answer back by its id.
    let ask = |message: &str| {
        let expression = format!(
            "new Promise((done) => {{ const wait = () => {{ if (!window.__ideaeDevtools) return setTimeout(wait, 50); \
                 const deliver = window.__ideaeDevtools.deliver; \
                 window.__ideaeDevtools.deliver = (list) => {{ for (const m of list) if (m.id === 999999) done(JSON.stringify(m)); deliver(list); }}; \
                 window.__ideaeDevtoolsSend(JSON.stringify({message})); }}; wait(); }})"
        );
        let started = Instant::now();
        loop {
            if let Some(said) = call(&devtools, "Runtime.evaluate", json!({ "expression": expression, "awaitPromise": true, "returnByValue": true })) {
                if let Some(text) = said["result"]["value"].as_str() {
                    return serde_json::from_str::<Value>(text).unwrap();
                }
            }
            assert!(started.elapsed() < Duration::from_secs(20), "DevTools answered: {message}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let title = ask(r#"{ id: 999999, method: "Runtime.evaluate", params: { expression: "document.title", returnByValue: true } }"#);
    assert_eq!(title["result"]["result"]["value"], "Inspected", "{title}");
    let denied = ask(r#"{ id: 999999, method: "Target.createTarget", params: { url: "about:blank" } }"#);
    assert!(denied["error"]["message"].as_str().is_some_and(|m| m.contains("not given")), "{denied}");
}

/// A Chrome that finds every `*.test` host at this machine, as its users' own sites would be found: a script in `dir`.
#[cfg(unix)]
pub(crate) fn chrome_of_test_hosts(dir: &Path) -> PathBuf {
    let chrome = std::env::var_os("IDEAE_CHROME").map(PathBuf::from).or_else(find_chrome).unwrap();
    let script = dir.join("chrome-test-hosts");
    crate::testing::script(&script, &format!("#!/bin/sh\nexec '{}' --host-resolver-rules='MAP *.test 127.0.0.1' \"$@\"", chrome.display()));
    script
}
