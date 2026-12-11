use super::{Arc, Duration, Instant, Model, Rope, http, prompt, server};
use gpui_kit::component::input::RopeExt as _;

/// llama-server with the model of `IDEAE_PREDICT_SERVER` and
/// `IDEAE_PREDICT_MODEL`, ended when dropped.
struct Local {
    child: std::process::Child,
    port: u16,
    format: prompt::Format,
    gpu: bool,
    loaded: Duration,
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn local() -> Option<Local> {
    let (Some(server), Some(model)) = (std::env::var_os("IDEAE_PREDICT_SERVER"), std::env::var_os("IDEAE_PREDICT_MODEL")) else {
        eprintln!("IDEAE_PREDICT_SERVER and IDEAE_PREDICT_MODEL are not set: skipped");
        return None;
    };
    let (server, model) = (std::path::PathBuf::from(server), std::path::PathBuf::from(model));
    let format = if model.to_string_lossy().contains("zeta") { prompt::Format::Zeta } else { prompt::Format::Sweep };
    let devices = server::list_devices(&server).unwrap();
    let device = server::choose(Some(Model::Sweep05), &devices).1;
    let port = server::free_port().unwrap();
    let child = std::process::Command::new(&server)
        .args(server::server_args(&model, port, device.as_ref()))
        .current_dir(server.parent().unwrap())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let since = Instant::now();
    let mut local = Local { child, port, format, gpu: device.is_some(), loaded: Duration::ZERO };
    while !matches!(http::status(port, "/health"), Ok(200)) {
        assert!(local.child.try_wait().unwrap().is_none(), "llama-server ended");
        assert!(since.elapsed() < Duration::from_secs(60), "llama-server not ready in a minute");
        std::thread::sleep(Duration::from_millis(50));
    }
    local.loaded = since.elapsed();
    Some(local)
}

impl Local {
    /// The model asked about `text` at `cursor`, `before` being the file
    /// before the change being made; its answer, and how long it took.
    fn ask(&self, path: &str, before: &str, text: &str, cursor: usize) -> (Option<prompt::Prediction>, Duration) {
        let text = Rope::from(text);
        let mut tracker = prompt::Tracker::default();
        let line = text.offset_to_point(cursor).row;
        let path: Arc<str> = path.into();
        let seen = tracker.see(&path, &text, line, Some(Rope::from(before)), Instant::now());
        let ask = prompt::Ask { format: self.format, path: &path, root: "demo", text: &text, cursor, seen: &seen, with_context: self.gpu };
        let built = prompt::build(&ask);
        let body = serde_json::to_vec(&serde_json::json!({
            "prompt": built.text, "n_predict": 512, "temperature": 0, "cache_prompt": true, "id_slot": 0, "stream": true, "stop": self.format.stops(),
        }))
        .unwrap();
        let asked = Instant::now();
        let answer = http::complete(self.port, &body, &http::Cancel::default(), || true).unwrap();
        let took = asked.elapsed();
        let answer = prompt::parse(&built, &text, &answer.content).expect("an answer in the format");
        (prompt::prediction(&text, cursor, answer), took)
    }
}

/// A real llama-server and model, given by `IDEAE_PREDICT_SERVER` and
/// `IDEAE_PREDICT_MODEL` (nothing is downloaded): it starts, predicts
/// the body of a function, and stops generating when a request is
/// dropped. Without the two, it passes without doing anything.
#[test]
#[ignore]
fn a_local_model_predicts_at_the_cursor() {
    let Some(local) = local() else { return };
    let before = "struct Point {\n    x: f64,\n    y: f64,\n}\n\nimpl Point {\n}\n";
    let file = "struct Point {\n    x: f64,\n    y: f64,\n}\n\nimpl Point {\n    fn new(x: f64, y: f64) -> Self {\n        \n    }\n}\n";
    let cursor = file.find("        \n").unwrap() + 8;
    let mut timings = Vec::new();
    let mut shown = None;
    for _ in 0..3 {
        let (prediction, took) = local.ask("src/point.rs", before, file, cursor);
        timings.push(took.as_millis());
        shown = prediction.and_then(|p| p.ghost);
    }
    let shown = shown.expect("a suggestion at the cursor");
    assert!(shown.insert.contains("Self") || shown.insert.contains("Point"), "{shown:?}");
    eprintln!("loaded in {:?}; predictions in {timings:?} ms; gpu {}: {shown:?}", local.loaded, local.gpu);

    // Dropped after a moment: the server is free again soon after.
    let cancel = Arc::new(http::Cancel::default());
    let dropper = {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            cancel.cancel();
        })
    };
    let long = serde_json::to_vec(&serde_json::json!({
        "prompt": "// the numbers from 1 to 5000, one per line\n1\n2\n3\n", "n_predict": 4000, "temperature": 0, "stream": true, "id_slot": 0,
    }))
    .unwrap();
    assert!(http::complete(local.port, &long, &cancel, || true).is_err());
    dropper.join().unwrap();
    let (_, after) = local.ask("src/point.rs", before, file, cursor);
    eprintln!("the next prediction after a dropped one: {after:?}");
    assert!(after < Duration::from_secs(10));
}

/// What the local model predicts after a change: the next edits it
/// offers, printed for a person to judge; one at least away from the
/// cursor. Without the model, skipped.
#[test]
#[ignore]
fn a_local_model_predicts_the_next_edits() {
    let Some(local) = local() else { return };
    let cases: [(&str, &str, &str, &str, &str); 7] = [
        (
            "a parameter renamed",
            "src/area.rs",
            "fn area(w: f64, h: f64) -> f64 {\n    let a = w * h;\n    println!(\"{} {}\", w, h);\n    a\n}\n",
            "fn area(width: f64, h: f64) -> f64 {\n    let a = w * h;\n    println!(\"{} {}\", w, h);\n    a\n}\n",
            "width",
        ),
        (
            "a field added",
            "src/point.rs",
            "pub struct Point {\n    pub x: f64,\n    pub y: f64,\n}\n\nimpl Point {\n    pub fn new(x: f64, y: f64) -> Self {\n        Self { x, y }\n    }\n}\n",
            "pub struct Point {\n    pub x: f64,\n    pub y: f64,\n    pub z: f64,\n}\n\nimpl Point {\n    pub fn new(x: f64, y: f64) -> Self {\n        Self { x, y }\n    }\n}\n",
            "pub z: f64,",
        ),
        (
            "the start of a line fixed",
            "src/show.rs",
            "fn show(user: &User) {\n    let name = user.name();\n    println!(\"{name}\");\n}\n",
            "fn show(user: &User) {\n    let email = user.name();\n    println!(\"{name}\");\n}\n",
            "email",
        ),
        (
            "a variable renamed",
            "src/shop.py",
            "def total(items):\n    count = 0\n    for item in items:\n        count += item.price\n    return count\n",
            "def total(items):\n    amount = 0\n    for item in items:\n        count += item.price\n    return count\n",
            "amount",
        ),
        (
            "a parameter added",
            "src/greet.rs",
            "fn greet(name: &str) {\n    println!(\"hi {name}\");\n}\n\nfn main() {\n    greet(\"ann\");\n    greet(\"bob\");\n}\n",
            "fn greet(name: &str, loud: bool) {\n    println!(\"hi {name}\");\n}\n\nfn main() {\n    greet(\"ann\");\n    greet(\"bob\");\n}\n",
            "loud: bool",
        ),
        (
            "a list renamed",
            "src/cart.js",
            "const items = [];\nfunction add(item) {\n  items.push(item);\n}\nfunction count() {\n  return items.length;\n}\n",
            "const list = [];\nfunction add(item) {\n  items.push(item);\n}\nfunction count() {\n  return items.length;\n}\n",
            "list",
        ),
        (
            "a type changed",
            "src/id.rs",
            "pub struct User {\n    pub id: u32,\n}\n\npub fn id(user: &User) -> u32 {\n    user.id\n}\n",
            "pub struct User {\n    pub id: u64,\n}\n\npub fn id(user: &User) -> u32 {\n    user.id\n}\n",
            "u64",
        ),
    ];
    let mut elsewhere = 0;
    for (name, path, before, after, typed) in cases {
        let cursor = after.find(typed).unwrap() + typed.len();
        let (prediction, took) = local.ask(path, before, after, cursor);
        elsewhere += usize::from(prediction.as_ref().is_some_and(|p| p.edits.iter().any(|(r, _)| r.start != cursor)));
        let shown = prediction.map(|p| {
            let edits: Vec<String> = p.edits.iter().map(|(r, s)| format!("{:?} -> {s:?}", &after[r.clone()])).collect();
            format!("ghost {:?}; edits {edits:?}", p.ghost.map(|g| g.insert))
        });
        eprintln!("{name}: {} ms: {shown:?}", took.as_millis());
    }
    assert!(elsewhere > 0, "no edit away from the cursor was offered");
}
