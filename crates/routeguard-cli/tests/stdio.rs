use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn routeguard_binary() -> PathBuf {
    std::env::var_os("ROUTEGUARD_TEST_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_routeguard")))
}

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    replies: Receiver<String>,
    id: u32,
}

impl Client {
    fn start(root: &Path) -> Self {
        let mut child = Command::new(routeguard_binary())
            .args(["mcp", "--root"])
            .arg(root)
            .env("RUST_LOG", "routeguard_core=debug")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        let (sender, replies) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else {
                    break;
                };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let mut client = Self {
            child,
            stdin,
            replies,
            id: 0,
        };
        let reply = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "routeguard-protocol-test", "version": "1.0.0" }
            }),
        );
        assert_eq!(
            reply["result"]["serverInfo"]["name"], "routeguard",
            "{reply}"
        );
        client.send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params}));
        let raw = self.replies.recv_timeout(Duration::from_secs(20)).unwrap();
        let reply: Value =
            serde_json::from_str(&raw).unwrap_or_else(|_| panic!("non-protocol stdout: {raw}"));
        assert_eq!(reply["id"], self.id, "{reply}");
        reply
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": arguments }))
    }

    fn finish(mut self) {
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                assert!(self.replies.recv_timeout(Duration::from_secs(1)).is_err());
                return;
            }
            assert!(Instant::now() < deadline, "MCP did not exit after EOF");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn structured(reply: &Value) -> &Value {
    let result = &reply["result"]["structuredContent"];
    assert!(result.is_object(), "{reply}");
    result
}

#[test]
fn stdio_tools_schemas_security_and_cli_agree() {
    let mut client = Client::start(&fixtures());
    let tools = client.request("tools/list", json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 6);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(
            tool["inputSchema"]["properties"]["project_path"]["type"],
            "string"
        );
    }
    let cli = Command::new(routeguard_binary())
        .arg("scan")
        .arg(fixtures().join("astro-broken-links"))
        .args(["--format", "json", "--fail-on", "error"])
        .output()
        .unwrap();
    assert_eq!(cli.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(report["diagnostics"][0]["rule_code"], "RG001");
    assert_eq!(
        report["diagnostics"][0]["evidence"][0]["target"],
        "/missing"
    );
    let scan = client.call("scan_project", json!({"project_path":"astro-broken-links"}));
    let scan = structured(&scan);
    assert_eq!(scan["diagnostics"]["items"], report["diagnostics"]);
    let id = &report["diagnostics"][0]["id"];
    let navigation = client.call(
        "check_navigation",
        json!({"project_path":"astro-broken-links"}),
    );
    assert_eq!(
        &structured(&navigation)["navigation"]["confirmed"][0]["id"],
        id
    );
    let fixes = client.call(
        "suggest_fixes",
        json!({"project_path":"astro-broken-links", "diagnostic_ids":[id, "RG009-unknown"]}),
    );
    assert_eq!(&structured(&fixes)["findings"]["items"][0]["id"], id);
    assert_eq!(
        structured(&fixes)["unknown_or_resolved_ids"],
        json!(["RG009-unknown"])
    );
    let graph = client.call(
        "analyze_route_graph",
        json!({"project_path":"astro-components","include_edges":true}),
    );
    assert_eq!(structured(&graph)["edges"]["returned"], 2);
    let sitemap = client.call("compare_sitemap", json!({"project_path":"astro-valid"}));
    assert_eq!(structured(&sitemap)["sitemap"]["status"], "not_configured");
    let summary = client.call(
        "get_scan_summary",
        json!({"project_path":"astro-broken-links"}),
    );
    assert_eq!(structured(&summary)["summary"], report["summary"]);

    for argument in [
        json!({"project_path": 42}),
        json!({"project_path": ".."}),
        json!({"project_path": "missing"}),
        json!({"unexpected":true}),
    ] {
        let response = client.call("scan_project", argument);
        assert!(
            response["error"].is_object() || response["result"]["isError"] == true,
            "{response}"
        );
    }
    client.finish();
}

#[test]
fn pages_findings_and_bounds_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::create_dir_all(path.join("src/pages")).unwrap();
    std::fs::write(
        path.join("package.json"),
        r#"{"dependencies":{"astro":"*"} }"#,
    )
    .unwrap();
    std::fs::write(path.join("routeguard.toml"), "[diagnostics]\nmax_results=1").unwrap();
    std::fs::write(
        path.join("src/pages/index.astro"),
        r#"<a href="/a">A</a><a href="/b">B</a>"#,
    )
    .unwrap();
    let mut client = Client::start(path);
    let first = client.call("scan_project", json!({}));
    let page = &structured(&first)["diagnostics"];
    assert_eq!(page["returned"], 1);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["next_offset"], 1);
    let next = client.call("scan_project", json!({"offset":1}));
    let next = &structured(&next)["diagnostics"];
    assert_eq!(next["returned"], 1);
    assert!(next["next_offset"].is_null());
    assert_ne!(page["items"][0]["id"], next["items"][0]["id"]);
    client.finish();
}

#[test]
fn cli_reports_execution_failure_on_stderr_with_code_two() {
    let output = Command::new(routeguard_binary())
        .args(["scan", "a-path-that-does-not-exist", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("routeguard:"));
}
