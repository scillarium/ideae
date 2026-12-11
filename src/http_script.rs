//! The JavaScript of a `.http` file (`< {% … %}` before a request, `> {% … %}`
//! on its answer), run in QuickJS with the part of JetBrains' HTTP Client API
//! such scripts use: `client` (global, test, assert, log), `request`
//! (variables, environment, body), `response`, `crypto`. A script sees
//! nothing else: no files, no network. Never on the UI thread.

use std::collections::BTreeMap;

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt as _, CaughtError, Coerced, Context, Ctx, FromJs as _, Function, Runtime};

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Test {
    pub name: String,
    pub ok: bool,
    #[serde(default)]
    pub message: String,
}

/// What a script left behind.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Ran {
    /// As the script left them: a number stays a number for the next script.
    pub globals: BTreeMap<String, serde_json::Value>,
    pub variables: BTreeMap<String, String>,
    #[serde(default)]
    pub tests: Vec<Test>,
    #[serde(default)]
    pub logs: Vec<String>,
    /// It threw, or could not be read.
    #[serde(skip)]
    pub error: Option<String>,
}

/// What a script is given. `response` is there for a handler only.
#[derive(serde::Serialize)]
pub struct Given<'a> {
    pub env: &'a BTreeMap<String, String>,
    pub globals: &'a BTreeMap<String, serde_json::Value>,
    pub variables: &'a BTreeMap<String, String>,
    pub request: Call<'a>,
    pub response: Option<Reply<'a>>,
}

#[derive(serde::Serialize)]
pub struct Call<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a str,
}

#[derive(serde::Serialize)]
pub struct Reply<'a> {
    pub status: u16,
    pub headers: &'a [(String, String)],
    pub body: &'a str,
    pub mime: &'a str,
    pub charset: &'a str,
}

const PRELUDE: &str = r#"
(function (input) {
  const { stringify, parse } = JSON;
  const out = { globals: input.globals, variables: input.variables, tests: [], logs: [] };
  const str = (v) => (typeof v === "string" ? v : stringify(v));
  const utf8Hex = (s) => {
    const e = encodeURIComponent(String(s));
    let h = "";
    for (let i = 0; i < e.length; i++) {
      if (e[i] === "%") { h += e.slice(i + 1, i + 3).toLowerCase(); i += 2; }
      else h += e.charCodeAt(i).toString(16).padStart(2, "0");
    }
    return h;
  };
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const hexToB64 = (hex) => {
    const bytes = [];
    for (let i = 0; i + 1 < hex.length; i += 2) bytes.push(parseInt(hex.slice(i, i + 2), 16));
    let s = "";
    for (let i = 0; i < bytes.length; i += 3) {
      const n = (bytes[i] << 16) | ((bytes[i + 1] || 0) << 8) | (bytes[i + 2] || 0);
      s += B64[(n >> 18) & 63] + B64[(n >> 12) & 63];
      s += i + 1 < bytes.length ? B64[(n >> 6) & 63] : "=";
      s += i + 2 < bytes.length ? B64[n & 63] : "=";
    }
    return s;
  };
  const b64ToHex = (b64) => {
    const clean = String(b64).replace(/-/g, "+").replace(/_/g, "/").replace(/[^A-Za-z0-9+/]/g, "");
    let bits = 0, n = 0, h = "";
    for (const c of clean) {
      n = (n << 6) | B64.indexOf(c);
      bits += 6;
      if (bits >= 8) { bits -= 8; h += ((n >> bits) & 255).toString(16).padStart(2, "0"); }
    }
    return h;
  };
  const hasher = (alg, key) => {
    let data = "";
    const h = {
      updateWithText(t) { data += utf8Hex(t); return h; },
      updateWithHex(x) { data += String(x).toLowerCase(); return h; },
      updateWithBase64(b) { data += b64ToHex(b); return h; },
      digest() {
        const hex = key === null ? __hash(alg, data) : __hmac(alg, key, data);
        return { toHex: () => hex, toBase64: () => hexToB64(hex) };
      },
    };
    return h;
  };
  const crypto = { hmac: {} };
  for (const alg of ["md5", "sha1", "sha256", "sha384", "sha512"]) {
    crypto[alg] = () => hasher(alg, null);
    crypto.hmac[alg] = () => ({
      withTextSecret: (s) => hasher(alg, utf8Hex(s)),
      withHexSecret: (s) => hasher(alg, String(s).toLowerCase()),
      withBase64Secret: (s) => hasher(alg, b64ToHex(s)),
    });
  }
  const plain = (value) => { const text = stringify(value); return text === undefined ? null : parse(text); };
  const store = (kept, typed) => ({
    set(name, value) { kept[name] = typed ? plain(value) : (value === undefined || value === null ? "" : str(value)); },
    get(name) { return Object.prototype.hasOwnProperty.call(kept, name) ? kept[name] : undefined; },
    isEmpty() { return Object.keys(kept).length === 0; },
    clear(name) { delete kept[name]; },
    clearAll() { for (const name of Object.keys(kept)) delete kept[name]; },
  });
  const headers = (list) => {
    const named = (name) => list.filter((h) => h[0].toLowerCase() === String(name).toLowerCase());
    const one = (h) => ({ name: h[0], value: () => h[1], getRawValue: () => h[1], tryGetSubstitutedValue: () => h[1] });
    return {
      valueOf(name) { const found = named(name); return found.length ? found[0][1] : null; },
      valuesOf(name) { return named(name).map((h) => h[1]); },
      findByName(name) { const found = named(name); return found.length ? one(found[0]) : null; },
      all() { return list.map(one); },
    };
  };
  const client = {
    global: store(out.globals, true),
    test(name, check) {
      try { check(); out.tests.push({ name: String(name), ok: true, message: "" }); }
      catch (e) { if (e && e.__exit) throw e; out.tests.push({ name: String(name), ok: false, message: String(e && e.message !== undefined ? e.message : e) }); }
    },
    assert(condition, message) { if (!condition) throw new Error(message || "Assertion failed"); },
    log(...said) { if (out.logs.length < 1000) out.logs.push(said.map((v) => (v === undefined ? "undefined" : str(v))).join(" ")); },
    exit() { throw { __exit: true }; },
  };
  const asked = (text) => Object.assign(() => text, { getRaw: () => text, tryGetSubstituted: () => text });
  const request = {
    variables: store(out.variables, false),
    environment: { get(name) { return Object.prototype.hasOwnProperty.call(input.env, name) ? input.env[name] : undefined; } },
    method: input.request.method,
    url: asked(input.request.url),
    body: asked(input.request.body),
    headers: headers(input.request.headers),
  };
  globalThis.client = client;
  globalThis.request = request;
  globalThis.crypto = crypto;
  globalThis.console = { log: client.log, info: client.log, warn: client.log, error: client.log };
  if (input.response) {
    const r = input.response;
    let body = r.body;
    try { if (/json/i.test(r.mime) || /^\s*[\[{]/.test(r.body)) body = parse(r.body); } catch (e) {}
    globalThis.response = { status: r.status, body, headers: headers(r.headers), contentType: { mimeType: r.mime, charset: r.charset } };
  }
  globalThis.__finish = () => stringify(out);
})
"#;

fn from_hex(hex: &str) -> Vec<u8> {
    hex.as_bytes().chunks_exact(2).filter_map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(alg: String, data: String) -> String {
    use sha2::Digest as _;
    let data = from_hex(&data);
    match alg.as_str() {
        "md5" => to_hex(&md5::Md5::digest(&data)),
        "sha1" => to_hex(&sha1::Sha1::digest(&data)),
        "sha384" => to_hex(&sha2::Sha384::digest(&data)),
        "sha512" => to_hex(&sha2::Sha512::digest(&data)),
        _ => to_hex(&sha2::Sha256::digest(&data)),
    }
}

fn hmac(alg: String, key: String, data: String) -> String {
    use hmac::{Hmac, Mac as _};
    let (key, data) = (from_hex(&key), from_hex(&data));
    macro_rules! mac {
        ($hash:ty) => {{
            let mut mac = Hmac::<$hash>::new_from_slice(&key).expect("a key of any length");
            mac.update(&data);
            to_hex(&mac.finalize().into_bytes())
        }};
    }
    match alg.as_str() {
        "md5" => mac!(md5::Md5),
        "sha1" => mac!(sha1::Sha1),
        "sha384" => mac!(sha2::Sha384),
        "sha512" => mac!(sha2::Sha512),
        _ => mac!(sha2::Sha256),
    }
}

/// How long a script, and then the promises it left, may run.
const MOST_TIME: Duration = Duration::from_secs(5);
/// What reading back what it left may take: its values are plain by then.
const FINISH_TIME: Duration = Duration::from_secs(1);
const MOST_MEMORY: usize = 256 << 20;
/// Under the thread's own stack: QuickJS throws before it runs out.
const MOST_STACK: usize = 8 << 20;

/// Runs `code` with what it is given; what it set and tested comes back
/// even when it threw.
pub fn run(code: &str, given: &Given) -> Ran {
    run_for(code, given, MOST_TIME)
}

fn run_for(code: &str, given: &Given, most_time: Duration) -> Ran {
    // A worker's stack is small (512 KB on macOS): on a thread of its own, with room.
    std::thread::scope(|scope| {
        let ran = std::thread::Builder::new().stack_size(MOST_STACK * 2).spawn_scoped(scope, || run_here(code, given, most_time));
        match ran.map(|thread| thread.join()) {
            Ok(Ok(ran)) => ran,
            _ => Ran { globals: given.globals.clone(), variables: given.variables.clone(), error: Some("the script could not be run".into()), ..Default::default() },
        }
    })
}

fn said<'js>(ctx: &Ctx<'js>, error: CaughtError<'js>) -> String {
    match error {
        CaughtError::Exception(e) => e.message().filter(|m| !m.is_empty()).unwrap_or_else(|| e.to_string()),
        CaughtError::Value(v) => Coerced::<String>::from_js(ctx, v).map(|s| s.0).unwrap_or_else(|_| "the script threw".into()),
        CaughtError::Error(e) => e.to_string(),
    }
}

fn run_here(code: &str, given: &Given, most_time: Duration) -> Ran {
    let failed = |error: String| Ran { globals: given.globals.clone(), variables: given.variables.clone(), error: Some(error), ..Default::default() };
    let Ok(runtime) = Runtime::new() else { return failed("the script could not be run".into()) };
    runtime.set_memory_limit(MOST_MEMORY);
    runtime.set_max_stack_size(MOST_STACK);
    let deadline = Rc::new(Cell::new(Instant::now() + most_time));
    let late = Rc::new(Cell::new(false));
    runtime.set_interrupt_handler(Some(Box::new({
        let (deadline, late) = (deadline.clone(), late.clone());
        move || {
            let over = Instant::now() > deadline.get();
            if over {
                late.set(true);
            }
            over
        }
    })));
    let Ok(context) = Context::full(&runtime) else { return failed("the script could not be run".into()) };
    // JSON is JavaScript: the input goes in as a literal.
    let input = match serde_json::to_string(given) {
        Ok(input) => input,
        Err(e) => return failed(e.to_string()),
    };
    let late_error = || format!("the script ran longer than {} s and was stopped", most_time.as_secs_f32());
    let error = context.with(|ctx| {
        let globals = ctx.globals();
        let native = Function::new(ctx.clone(), hash)
            .and_then(|f| globals.set("__hash", f))
            .and_then(|_| Function::new(ctx.clone(), hmac))
            .and_then(|f| globals.set("__hmac", f));
        if let Err(e) = native.catch(&ctx).and_then(|_| ctx.eval::<(), _>(format!("{PRELUDE}({input});")).catch(&ctx)) {
            return Err(said(&ctx, e));
        }
        Ok(ctx.eval::<(), _>(code).catch(&ctx).err().and_then(|e| {
            // client.exit() ends a script by throwing: not an error.
            let exit = matches!(&e, CaughtError::Value(v) if v.as_object().is_some_and(|o| o.contains_key("__exit").unwrap_or(false)));
            (!exit).then(|| if late.get() { late_error() } else { said(&ctx, e) })
        }))
    });
    let error = match error {
        Ok(error) => error,
        Err(e) => return failed(e),
    };
    // What it left for later (a `then`, the rest of an async function).
    context.with(|ctx| while !late.get() && ctx.drain_jobs().is_err() {});
    let error = error.or_else(|| late.get().then(late_error));
    deadline.set(Instant::now() + FINISH_TIME);
    let finished = context.with(|ctx| ctx.eval::<String, _>("__finish()").ok());
    let mut ran: Ran = match finished.as_deref().map(serde_json::from_str) {
        Some(Ok(ran)) => ran,
        _ => return failed(error.unwrap_or_else(|| "the script left nothing to read".into())),
    };
    ran.error = error;
    ran
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given<'a>(env: &'a BTreeMap<String, String>, empty: &'a BTreeMap<String, String>, response: Option<Reply<'a>>) -> Given<'a> {
        static NONE: BTreeMap<String, serde_json::Value> = BTreeMap::new();
        Given { env, globals: &NONE, variables: empty, request: Call { method: "POST", url: "http://x/y", headers: &[], body: "{\"email\":\"a@b.c\"}" }, response }
    }

    #[test]
    fn a_handler_tests_the_answer_and_keeps_what_the_next_request_needs() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let headers = [("Content-Type".to_string(), "application/json".to_string())];
        let reply = Reply { status: 200, headers: &headers, body: r#"{"clientId": 42, "token": "t-1", "list": [1, 2]}"#, mime: "application/json", charset: "utf-8" };
        let code = r#"
            client.test("registered", function () {
                client.assert(response.status === 200, "expected 200, got " + response.status);
            });
            client.test("has three", () => client.assert(response.body.list.length === 3, "only " + response.body.list.length));
            client.global.set("clientId", response.body.clientId);
            client.global.set("email", JSON.parse(request.body()).email);
            client.log("type", response.headers.valueOf("content-type"), response.contentType.mimeType);
        "#;
        let ran = run(code, &given(&env, &empty, Some(reply)));
        assert_eq!(ran.error, None);
        assert_eq!(ran.globals, BTreeMap::from([("clientId".to_string(), serde_json::json!(42)), ("email".to_string(), serde_json::json!("a@b.c"))]));
        assert_eq!(ran.tests, [Test { name: "registered".into(), ok: true, message: String::new() }, Test { name: "has three".into(), ok: false, message: "only 2".into() }]);
        assert_eq!(ran.logs, ["type application/json application/json"]);
    }

    #[test]
    fn a_script_before_a_request_signs_it() {
        let env = BTreeMap::from([("secret".to_string(), "key".to_string())]);
        let empty = BTreeMap::new();
        let code = r#"
            const sig = crypto.hmac.sha256().withTextSecret(request.environment.get("secret"))
                .updateWithText("The quick brown fox jumps over the lazy dog").digest();
            request.variables.set("sig", sig.toHex());
            request.variables.set("sig64", sig.toBase64());
            request.variables.set("sum", crypto.sha256().updateWithText("жук").digest().toHex());
            request.variables.set("md5", crypto.md5().updateWithText("").digest().toHex());
        "#;
        let ran = run(code, &given(&env, &empty, None));
        assert_eq!(ran.error, None);
        assert_eq!(ran.variables["sig"], "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8");
        assert_eq!(ran.variables["sig64"], "97yD9DBThCSxMpjmqm+xQ+9NWaFJRhdZl0edvC0aPNg=");
        use sha2::Digest as _;
        assert_eq!(from_hex(&ran.variables["sum"]), sha2::Sha256::digest("жук".as_bytes()).to_vec());
        assert_eq!(ran.variables["md5"], "d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn a_script_that_throws_or_never_ends_says_so() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let ran = run("client.global.set('a', 1); client.assert(false, 'no');", &given(&env, &empty, None));
        assert_eq!((ran.error.as_deref(), ran.globals.get("a")), (Some("no"), Some(&serde_json::json!(1))));
        assert!(run("while (true) {}", &given(&env, &empty, None)).error.is_some());
        assert_eq!(run("client.log('a'); client.exit(); client.log('b');", &given(&env, &empty, None)).logs, ["a"]);
        assert!(run("let x = ;", &given(&env, &empty, None)).error.is_some());
    }

    #[test]
    fn globals_carry_over_and_keep_their_types() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let globals = BTreeMap::from([("n".to_string(), serde_json::json!(41)), ("gone".to_string(), serde_json::json!("x"))]);
        let mut given = given(&env, &empty, None);
        given.globals = &globals;
        let code = r#"
            client.global.set("n", client.global.get("n") + 1);
            client.global.set("o", { a: [1, "b"], u: undefined });
            client.global.set("nothing", undefined);
            client.global.clear("gone");
            client.log(client.global.isEmpty(), client.global.get("missing"));
            request.variables.set("num", 7);
            request.variables.set("none", null);
            request.variables.set("obj", { k: 1 });
        "#;
        let ran = run(code, &given);
        assert_eq!(ran.error, None);
        assert_eq!(
            ran.globals,
            BTreeMap::from([("n".to_string(), serde_json::json!(42)), ("o".to_string(), serde_json::json!({ "a": [1, "b"] })), ("nothing".to_string(), serde_json::Value::Null)])
        );
        assert_eq!(ran.variables, BTreeMap::from([("num".to_string(), "7".to_string()), ("none".to_string(), String::new()), ("obj".to_string(), r#"{"k":1}"#.to_string())]));
        assert_eq!(ran.logs, ["false undefined"]);
    }

    #[test]
    fn a_handler_reads_the_answer_s_headers_and_body() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let headers = [("Set-Cookie".to_string(), "a=1".to_string()), ("set-cookie".to_string(), "b=2".to_string()), ("X-Name".to_string(), "Жанна 名前".to_string())];
        let reply = Reply { status: 404, headers: &headers, body: r#" [{"id": "ü"}]"#, mime: "text/plain", charset: "utf-8" };
        let code = r#"
            client.log(response.headers.valuesOf("SET-COOKIE").join(","), response.headers.valueOf("x-name"), response.headers.valueOf("nope"));
            client.log(response.headers.findByName("x-name").value(), response.headers.all().map((h) => h.name).join(","));
            client.log(response.body[0].id, response.status, response.contentType.charset);
            client.test("found", () => client.assert(response.status === 200, "status " + response.status));
            client.test("thrown", () => { throw "a string"; });
        "#;
        let ran = run(code, &given(&env, &empty, Some(reply)));
        assert_eq!(ran.error, None);
        assert_eq!(ran.logs, ["a=1,b=2 Жанна 名前 null", "Жанна 名前 Set-Cookie,set-cookie,X-Name", "ü 404 utf-8"]);
        assert_eq!(ran.tests, [Test { name: "found".into(), ok: false, message: "status 404".into() }, Test { name: "thrown".into(), ok: false, message: "a string".into() }]);
        let reply = Reply { status: 200, headers: &[], body: "{not json", mime: "application/json", charset: "" };
        assert_eq!(run("client.log(typeof response.body, response.body)", &given(&env, &empty, Some(reply))).logs, ["string {not json"]);
    }

    #[test]
    fn every_digest_and_hmac_matches_its_known_value() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let code = r#"
            const fox = "The quick brown fox jumps over the lazy dog";
            const out = [
                crypto.md5().updateWithText(fox).digest().toHex(),
                crypto.sha1().updateWithText(fox).digest().toHex(),
                crypto.sha256().updateWithText("abc").digest().toBase64(),
                crypto.sha384().updateWithText("").digest().toHex().slice(0, 16),
                crypto.sha512().updateWithHex("616263").digest().toHex().slice(0, 16),
                crypto.hmac.md5().withTextSecret("key").updateWithText(fox).digest().toHex(),
                crypto.hmac.sha1().withHexSecret("6B6579").updateWithBase64(btoaFox).digest().toHex(),
                crypto.hmac.sha512().withBase64Secret("a2V5").updateWithText(fox).digest().toHex().slice(0, 16),
                crypto.sha256().updateWithText("ab").updateWithHex("63").digest().toHex(),
            ];
            client.log(out.join("\n"));
        "#;
        let fox64 = "VGhlIHF1aWNrIGJyb3duIGZveCBqdW1wcyBvdmVyIHRoZSBsYXp5IGRvZw==";
        let ran = run(&format!("const btoaFox = {fox64:?};\n{code}"), &given(&env, &empty, None));
        assert_eq!(ran.error, None);
        assert_eq!(
            ran.logs[0].lines().collect::<Vec<_>>(),
            [
                "9e107d9d372bb6826bd81d3542a419d6",
                "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
                "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=",
                "38b060a751ac9638",
                "ddaf35a193617aba",
                "80070713463e7749b90c2dc24911e275",
                "de7c9b85b8b78aa6bc8a7a36f70a90701c9db4d9",
                "b42af09057bac1e2",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ]
        );
    }

    #[test]
    fn what_a_script_left_for_later_runs_before_it_is_read() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let code = r#"
            (async () => { await null; client.global.set("later", 1); })();
            Promise.resolve().then(() => { throw new Error("in a then"); });
            JSON.stringify = () => { while (true) {} };
        "#;
        let ran = run(code, &given(&env, &empty, None));
        assert_eq!((ran.error, ran.globals.get("later")), (None, Some(&serde_json::json!(1))));
    }

    #[test]
    fn a_script_has_no_files_no_network_and_bounds() {
        let (env, empty) = (BTreeMap::new(), BTreeMap::new());
        let code = "client.log(typeof require, typeof std, typeof os, typeof fetch, typeof XMLHttpRequest, typeof process)";
        assert_eq!(run(code, &given(&env, &empty, None)).logs, ["undefined undefined undefined undefined undefined undefined"]);
        assert!(run("import('os').then(() => client.global.set('os', 1))", &given(&env, &empty, None)).globals.is_empty());

        let short = Duration::from_millis(200);
        let started = Instant::now();
        let ran = run_for("client.log('before'); while (true) {}", &given(&env, &empty, None), short);
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!((ran.error.as_deref(), ran.logs.as_slice()), (Some("the script ran longer than 0.2 s and was stopped"), &["before".to_string()][..]));
        let ran = run_for("client.test('t', () => { for (;;) {} })", &given(&env, &empty, None), short);
        assert_eq!(ran.error.as_deref(), Some("the script ran longer than 0.2 s and was stopped"));
        let ran = run_for("Promise.resolve().then(() => { for (;;) {} }); client.global.set('a', 1)", &given(&env, &empty, None), short);
        assert_eq!((ran.error.as_deref(), ran.globals.get("a")), (Some("the script ran longer than 0.2 s and was stopped"), Some(&serde_json::json!(1))));

        let ran = run("const a = []; while (true) a.push('x'.repeat(1000) + a.length);", &given(&env, &empty, None));
        assert!(ran.error.is_some_and(|e| e.contains("memory")));
        assert!(run("const f = (n) => f(n + 1); f(0);", &given(&env, &empty, None)).error.is_some_and(|e| e.contains("stack")));
    }
}
