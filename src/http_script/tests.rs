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

#[test]
fn an_answer_of_the_largest_size_is_still_parsed() {
    let (env, empty) = (BTreeMap::new(), BTreeMap::new());
    let one = r#"{"id":1,"name":"x"},"#;
    let body = format!("[{}{{\"id\":2}}]", one.repeat((32 << 20) / one.len() - 1));
    let reply = Reply { status: 200, headers: &[], body: &body, mime: "application/json", charset: "utf-8" };
    let ran = run("client.log(typeof response.body, response.body.length, response.body.at(-1).id)", &given(&env, &empty, Some(reply)));
    assert_eq!(ran.error, None);
    assert_eq!(ran.logs, [format!("object {} 2", (32 << 20) / one.len())]);
}

#[test]
fn a_lone_surrogate_does_not_lose_what_a_script_left() {
    let (env, empty) = (BTreeMap::new(), BTreeMap::new());
    let ran = run(r#"client.log("a\ud800b"); client.global.set("g", ["\udc00"]); request.variables.set("v", "x\ud800"); client.test("t\ud800", () => {});"#, &given(&env, &empty, None));
    assert_eq!(ran.error, None);
    assert_eq!(ran.logs, ["a\u{FFFD}b"]);
    assert_eq!(ran.globals["g"], serde_json::json!(["\u{FFFD}"]));
    assert_eq!(ran.variables["v"], "x\u{FFFD}");
    assert_eq!(ran.tests[0].name, "t\u{FFFD}");
}
