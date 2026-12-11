use super::*;

fn here<'a>(root: &'a Path) -> Place<'a> {
    Place { dir: root, root, env: None, unchecked: false }
}

const FILE: &str = r#"@host = localhost:8080
### List users
GET http://{{host}}/users
  ?page=2
  &size=10
Accept: application/json

###
# @name create
# @no-redirect
POST http://{{host}}/users HTTP/1.1
Content-Type: application/json

{
  "name": "{{name}}"
}

> {%
  client.test("ok", () => {});
%}
###
example.com/health
"#;

#[test]
fn a_file_is_its_requests_parted_by_three_hashes() {
    let (requests, variables) = parse(FILE);
    assert_eq!(variables.get("host").map(String::as_str), Some("localhost:8080"));
    assert_eq!(requests.len(), 3);
    let list = &requests[0];
    assert_eq!(list.name.as_deref(), Some("List users"));
    assert_eq!((list.method.as_str(), list.url.as_str()), ("GET", "http://{{host}}/users?page=2&size=10"));
    assert_eq!(list.headers, [("Accept".to_string(), "application/json".to_string())]);
    assert!(list.body.is_empty());
    let create = &requests[1];
    assert_eq!(create.name.as_deref(), Some("create"));
    assert!(create.no_redirect);
    assert_eq!(create.url, "http://{{host}}/users");
    assert_eq!(create.body, [BodyPart::Text("{\n  \"name\": \"{{name}}\"\n}".into())]);
    assert!(create.post_script.contains("client.test(\"ok\""), "{}", create.post_script);
    assert!(create.skipped.is_empty());
    let health = &requests[2];
    assert_eq!((health.method.as_str(), health.url.as_str(), health.title().as_str()), ("GET", "example.com/health", "GET example.com/health"));
    assert_eq!(&FILE[health.line.clone()], "example.com/health");
}

#[test]
fn the_cursor_picks_the_request_it_is_in() {
    let (requests, _) = parse(FILE);
    assert_eq!(at(&requests, FILE.find("Accept").unwrap()).unwrap().name.as_deref(), Some("List users"));
    assert_eq!(at(&requests, FILE.find("\"name\"").unwrap()).unwrap().name.as_deref(), Some("create"));
    assert_eq!(at(&requests, FILE.len()).unwrap().url, "example.com/health");
    assert!(at(&requests, 0).is_none_or(|r| r.name.as_deref() == Some("List users")));
}

#[test]
fn variables_come_from_the_environment_and_the_file() {
    let (requests, file_vars) = parse("@base = {{host}}/api\nGET {{base}}/x?id={{$uuid}}\n");
    let env = BTreeMap::from([("host".to_string(), "https://example.com".to_string())]);
    let all = |env: &BTreeMap<String, String>| env.iter().chain(&file_vars).map(|(k, v)| (k.clone(), v.clone())).collect::<BTreeMap<_, _>>();
    let ready = prepare(&requests[0], &all(&env), &here(Path::new(".")), &Options::default()).unwrap();
    assert!(ready.url.starts_with("https://example.com/api/x?id="), "{}", ready.url);
    assert_eq!(ready.url.len(), "https://example.com/api/x?id=".len() + 36);
    let missing = prepare(&requests[0], &all(&BTreeMap::new()), &here(Path::new(".")), &Options::default()).unwrap_err();
    assert!(missing.starts_with("Not set: host"), "{missing}");
}

#[test]
fn environments_are_read_from_the_nearest_folder_the_private_one_over() {
    let dir = std::env::temp_dir().join(format!("ideae-http-env-{}", std::process::id()));
    let api = dir.join("api");
    std::fs::create_dir_all(&api).unwrap();
    std::fs::write(dir.join(ENV_FILE), r#"{"dev": {"host": "localhost", "port": 8080}, "$shared": {"v": "1"}, "prod": {"host": "example.com"}}"#).unwrap();
    std::fs::write(dir.join(PRIVATE_ENV_FILE), r#"{"dev": {"token": "secret"}}"#).unwrap();
    // A folder's own file, over the project's: its secrets still come from above.
    std::fs::write(api.join(ENV_FILE), r#"{"dev": {"port": 9090}, "local": {}}"#).unwrap();
    let (envs, errors) = environments(&api.join("a.http"), &dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(envs.names, ["dev", "local", "prod"]);
    let dev = envs.variables(Some("dev"));
    assert_eq!((dev["host"].as_str(), dev["port"].as_str(), dev["token"].as_str(), dev["v"].as_str()), ("localhost", "9090", "secret", "1"));
    assert_eq!(envs.variables(None).len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_timestamp_is_told_in_utc() {
    assert_eq!(iso(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso(1_714_564_800), "2024-05-01T12:00:00Z");
    assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
}

#[test]
fn a_request_goes_and_its_answer_comes_back() {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            head.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let answer = format!("{{\"got\": {}}}", String::from_utf8(body).unwrap());
        write!(&stream, "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        head
    });
    let text = format!("GET http://127.0.0.1:{port}/q\nX-Test: {{{{who}}}}\n\n{{\"a\": 1}}\n");
    let (requests, _) = parse(&text);
    let env = BTreeMap::from([("who".to_string(), "me".to_string())]);
    let answer = send(&prepare(&requests[0], &env, &here(Path::new(".")), &Options::default()).unwrap(), &agent(true)).unwrap();
    let head = server.join().unwrap();
    assert!(head.starts_with("GET /q HTTP/1.1"), "{head}");
    assert!(head.to_ascii_lowercase().contains("x-test: me"), "{head}");
    assert_eq!((answer.status, answer.reason.as_str()), (201, "Created"));
    assert_eq!(answer.content_type(), Some("application/json"));
    assert_eq!(String::from_utf8(answer.body).unwrap(), "{\"got\": {\"a\": 1}}");
}

/// Answers each request with its path and headers, as JSON.
fn echo(requests: usize) -> u16 {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for _ in 0..requests {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut signed) = (String::new(), String::new());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if first.is_empty() {
                    first = line.split_whitespace().nth(1).unwrap_or_default().to_string();
                }
                if let Some(v) = line.strip_prefix("x-sig: ").or_else(|| line.strip_prefix("X-Sig: ")) {
                    signed = v.trim().to_string();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let answer = format!("{{\"path\": \"{first}\", \"sig\": \"{signed}\", \"token\": \"t-7\"}}");
            write!(&stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    port
}

#[test]
fn a_request_s_script_hands_what_it_read_to_the_next() {
    let port = echo(2);
    let text = format!(
        r#"### login
GET http://127.0.0.1:{port}/login

> {{%
    client.test("ok", () => client.assert(response.status === 200, "got " + response.status));
    client.global.set("token", response.body.token);
%}}

### signed
< {{%
    request.variables.set("sig", crypto.hmac.sha256().withTextSecret(request.environment.get("secret")).updateWithText(client.global.get("token")).digest().toHex());
%}}
GET http://127.0.0.1:{port}/me?token={{{{token}}}}
X-Sig: {{{{sig}}}}

> {{%
    client.test("the path", () => client.assert(response.body.path === "/me?token=t-7", response.body.path));
    client.test("wrong on purpose", () => client.assert(response.body.sig === "", "signed with " + response.body.sig.length + " characters"));
%}}
"#
    );
    let (requests, file_vars) = parse(&text);
    assert_eq!(requests.len(), 2);
    let scope = std::env::temp_dir().join(format!("ideae-http-chain-{}", std::process::id()));
    // There: what is kept for a worktree that is gone is dropped.
    std::fs::create_dir_all(&scope).unwrap();
    let env = BTreeMap::from([("secret".to_string(), "key".to_string())]);
    let first = run(&requests[0], &file_vars, &env, &here(&scope), &Options::default());
    assert!(!first.failed(), "{first:?}");
    assert_eq!(globals(&scope).get("token"), Some(&serde_json::json!("t-7")));
    let second = run(&requests[1], &file_vars, &env, &here(&scope), &Options::default());
    assert_eq!(second.script_error, None);
    assert_eq!(second.tests.iter().map(|t| (t.name.as_str(), t.ok)).collect::<Vec<_>>(), [("the path", true), ("wrong on purpose", false)]);
    assert_eq!(second.tests[1].message, "signed with 64 characters");
    assert!(second.failed());
    // With scripts off the variable they would set is missing: nothing goes.
    forget(&scope);
    let off = run(&requests[1], &file_vars, &env, &here(&scope), &Options { scripts: false, ..Default::default() });
    assert!(off.answer.unwrap_err().starts_with("Not set: token, sig"));
    std::fs::remove_dir_all(&scope).unwrap();
}

#[test]
fn what_follows_a_handler_is_not_the_body() {
    let text = "POST http://x/a\nContent-Type: application/json\n\n{\"a\": 1}\n\n> {%\n  client.log(\"100%} done\");\n%}\n\n# a note\n<> 2024-05-01T120000.200.json\n\nGET http://x/b\nAccept: */*\n\n<> 2024-05-01T120001.200.json\n\n> {% client.log(2) %}\n";
    let (requests, _) = parse(text);
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0].body, [BodyPart::Text("{\"a\": 1}".into())]);
    assert!(requests[0].post_script.contains("100%} done"), "{}", requests[0].post_script);
    assert_eq!((requests[1].url.as_str(), requests[1].body.len(), requests[1].post_script.trim()), ("http://x/b", 0, "client.log(2)"));
    // The cursor in the second is in the second.
    assert_eq!(at(&requests, text.find("Accept").unwrap()).unwrap().url, "http://x/b");

    let (requests, _) = parse("# @connectTimeout=1200000\n# @timeout 600 ms\n# @no-cookie-jar\nget http://x/a HTTP/2\n\n<root>\n  < 5\n</root>\n");
    let request = &requests[0];
    assert_eq!((request.method.as_str(), request.url.as_str()), ("GET", "http://x/a"));
    assert_eq!((request.connect_timeout, request.timeout, request.no_cookies), (Some(LONGEST), Some(Duration::from_millis(600)), true));
    assert_eq!(request.body, [BodyPart::Text("<root>\n  < 5\n</root>".into())]);
}

#[test]
fn an_environment_s_objects_are_read_by_their_paths() {
    let dir = std::env::temp_dir().join(format!("ideae-http-nested-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(ENV_FILE), r#"{"dev": {"card": {"id": 7, "tags": ["a", "b"]}, "SSLConfiguration": {"verifyHostCertificate": false}}, "prod": {"x": "1"}}"#).unwrap();
    std::fs::write(dir.join(PRIVATE_ENV_FILE), r#"{"prod": {"SSLConfiguration": {"verifyHostCertificate": false}}}"#).unwrap();
    let (envs, errors) = environments(&dir.join("a.http"), &dir);
    assert!(errors.is_empty(), "{errors:?}");
    let dev = envs.variables(Some("dev"));
    let mut unknown = Vec::new();
    assert_eq!(substitute("{{card.id}} {{card.tags.1}} {{card.tags[0]}} {{card}}", &dev, &mut unknown), r#"7 b a {"id":7,"tags":["a","b"]}"#);
    assert!(unknown.is_empty() && !dev.contains_key("SSLConfiguration"));
    // Only the file kept out of git may say a certificate goes unchecked.
    assert_eq!((envs.unchecked(Some("dev")), envs.unchecked(Some("prod")), envs.unchecked(None)), (false, true, false));
    assert!(is_production("prod") && is_production("Production-EU") && is_production("live") && !is_production("dev") && !is_production("staging"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_request_is_made_ready_as_it_is_meant() {
    let root = std::env::temp_dir().join(format!("ideae-http-ready-{}", std::process::id()));
    std::fs::create_dir_all(root.join("api")).unwrap();
    std::fs::write(root.join("api/a.bin"), [1u8, 2, 3]).unwrap();
    let place = Place { dir: &root.join("api"), root: &root, env: None, unchecked: false };
    let ready = |text: &str, variables: &[(&str, &str)], options: &Options| {
        let (requests, file_vars) = parse(text);
        let mut all: BTreeMap<String, String> = variables.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        all.extend(file_vars);
        prepare(&requests[0], &all, &place, options)
    };
    let plain = Options::default();

    // A form: CR LF between its lines and after a file.
    let form = ready("POST http://x/up\nContent-Type: multipart/form-data; boundary=b\n\n--b\nContent-Disposition: form-data; name=\"f\"; filename=\"a.bin\"\n\n< ./a.bin\n--b--\n", &[], &plain).unwrap();
    assert_eq!(form.body, b"--b\r\nContent-Disposition: form-data; name=\"f\"; filename=\"a.bin\"\r\n\r\n\x01\x02\x03\r\n--b--\r\n");

    // A file outside the project is not read.
    assert!(ready("POST http://x/up\n\n< ../../outside.txt\n", &[], &plain).unwrap_err().contains("outside the project"));

    // A name nothing set: in the URL the request does not go, in the body it goes as written.
    assert!(ready("GET http://x/{{id}}\n", &[], &plain).unwrap_err().starts_with("Not set: id"));
    let template = ready("POST http://x/t\n\n{\"tpl\": \"Hello {{user.name}}\", \"id\": \"{{id}}\"}\n", &[("id", "7")], &plain).unwrap();
    assert_eq!((String::from_utf8(template.body).unwrap().as_str(), template.left.as_slice()), ("{\"tpl\": \"Hello {{user.name}}\", \"id\": \"7\"}", ["user.name".to_string()].as_slice()));

    // One that names itself is not known, and does not grow without end.
    assert!(ready("@a = {{a}}{{a}}\nGET http://x/{{a}}\n", &[], &plain).unwrap_err().starts_with("Not set: a"));

    // The URL: its own scheme in a query is not the request's; other scripts and spaces are encoded.
    assert_eq!(ready("GET 127.0.0.1:8080/cb?next=http://o/привет мир\n", &[], &plain).unwrap().url, "http://127.0.0.1:8080/cb?next=http://o/%D0%BF%D1%80%D0%B8%D0%B2%D0%B5%D1%82%20%D0%BC%D0%B8%D1%80");

    // Basic written by hand is encoded; one encoded already is left.
    let auth = |value: &str| ready(&format!("GET http://x/\nAuthorization: {value}\n"), &[("u", "me"), ("p", "secret")], &plain).unwrap().headers[0].1.clone();
    assert_eq!((auth("Basic {{u}} {{p}}"), auth("Basic {{u}}:{{p}}"), auth("Basic bWU6c2VjcmV0"), auth("Bearer a:b c")), ("Basic bWU6c2VjcmV0".into(), "Basic bWU6c2VjcmV0".into(), "Basic bWU6c2VjcmV0".into(), "Bearer a:b c".into()));

    // A certificate goes unchecked only at home, or where the environment's private file says so.
    let loose = Options { verify_local_tls: false, ..plain };
    let checked = |url: &str, options: &Options| ready(&format!("GET {url}\n"), &[], options).unwrap().verify_tls;
    assert!(checked("https://example.com/", &loose) && checked("https://localhost:8443/", &plain));
    assert!(!checked("https://localhost:8443/", &loose) && !checked("https://client.app.localhost/", &loose) && !checked("https://10.0.0.5/", &loose) && !checked("https://[::1]:8443/", &loose));
    let unchecked = Place { unchecked: true, ..place };
    let (requests, _) = parse("GET https://example.com/\n");
    assert!(!prepare(&requests[0], &BTreeMap::new(), &unchecked, &plain).unwrap().verify_tls);
    std::fs::remove_dir_all(&root).unwrap();

    let mut unknown = Vec::new();
    let made = substitute("{{$random.integer(5, 7)}} {{$random.alphabetic(4)}} {{$random.hexadecimal(6)}}", &BTreeMap::new(), &mut unknown);
    let parts: Vec<&str> = made.split(' ').collect();
    assert!(unknown.is_empty() && matches!(parts[0], "5" | "6") && parts[1].len() == 4 && parts[2].len() == 6, "{made}");
}

#[test]
fn a_cookie_an_answer_set_goes_with_the_next_request() {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..3 {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut cookie = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("cookie:") {
                    cookie = value.trim().to_string();
                }
                if line == "\r\n" {
                    break;
                }
            }
            seen.push(cookie);
            write!(&stream, "HTTP/1.1 200 OK\r\nSet-Cookie: session=s-1; Path=/\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
        }
        seen
    });
    let text = format!("GET http://127.0.0.1:{port}/login\n\n###\nGET http://127.0.0.1:{port}/me\n\n###\n# @no-cookie-jar\nGET http://127.0.0.1:{port}/anonymous\n");
    let (requests, file_vars) = parse(&text);
    let root = std::env::temp_dir().join(format!("ideae-http-cookies-{}", std::process::id()));
    // There: what is kept for a worktree that is gone is dropped.
    std::fs::create_dir_all(&root).unwrap();
    let place = Place { dir: &root, root: &root, env: Some("dev"), unchecked: false };
    for request in &requests {
        assert!(!run(request, &file_vars, &BTreeMap::new(), &place, &Options::default()).failed());
    }
    assert_eq!(server.join().unwrap(), ["", "session=s-1", ""]);
    forget(&root);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn scripts_keep_what_they_set_as_it_was_and_beside_each_other() {
    let root = std::env::temp_dir().join(format!("ideae-http-kept-{}", std::process::id()));
    // There: what is kept for a worktree that is gone is dropped.
    std::fs::create_dir_all(&root).unwrap();
    let before = globals(&root);
    // Two runs that began from the same state: neither undoes the other.
    keep_globals(&root, &before, &BTreeMap::from([("token".to_string(), serde_json::json!("t"))]));
    keep_globals(&root, &before, &BTreeMap::from([("id".to_string(), serde_json::json!(42))]));
    let kept = globals(&root);
    assert_eq!((kept.get("token"), kept.get("id")), (Some(&serde_json::json!("t")), Some(&serde_json::json!(42))));
    assert_eq!((global_text(&kept["token"]), global_text(&kept["id"])), ("t".to_string(), "42".to_string()));
    // One cleared is gone.
    keep_globals(&root, &kept, &BTreeMap::from([("id".to_string(), serde_json::json!(42))]));
    assert_eq!(globals(&root).keys().collect::<Vec<_>>(), ["id"]);
    forget(&root);
    std::fs::remove_dir_all(&root).unwrap();
}
