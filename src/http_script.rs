//! The JavaScript of a `.http` file (`< {% … %}` before a request, `> {% … %}`
//! on its answer), run in QuickJS with the part of JetBrains' HTTP Client API
//! such scripts use: `client` (global, test, assert, log), `request`
//! (variables, environment, body), `response`, `crypto`. A script sees
//! nothing else: no files, no network. Never on the UI thread.

use std::cell::Cell;
use std::collections::BTreeMap;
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
  // A lone surrogate read back would make the whole of it unreadable.
  const toWellFormed = String.prototype.toWellFormed;
  globalThis.__finish = () => stringify(out, (k, v) => (typeof v === "string" ? toWellFormed.call(v) : v));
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
/// What a script may take beside its input: an answer of 32 MB parsed takes
/// many times that.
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
    let most_memory = MOST_MEMORY + 16 * input.len();
    runtime.set_memory_limit(most_memory);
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
    // QuickJS throws null when it has no memory left even for an error.
    let full = || usize::try_from(runtime.memory_usage().malloc_size).unwrap_or(0) > most_memory / 2;
    let told = |e: String| if e == "null" && full() { "the script ran out of memory".to_string() } else { e };
    let error = match error {
        Ok(error) => error.map(told),
        Err(e) => return failed(told(e)),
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
mod tests;
