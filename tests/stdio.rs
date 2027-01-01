//! Exercise the actual linked binary. Unit tests alone cannot detect premature
//! UI DLL loads that make the isolated QuickJS process refuse to start.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
fn exchange(args: &[&str], requests: &[Value]) -> Vec<Value> {
    let mut p = Command::new(env!("CARGO_BIN_EXE_rustotube"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = p.stdin.take().unwrap();
    for message in requests {
        writeln!(input, "{message}").unwrap();
    }
    drop(input);
    let result = p.wait_with_output().unwrap();
    assert!(result.status.success());
    let rows = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), requests.len());
    rows
}
#[test]
fn isolated_worker_preserves_element_identity() {
    let rows = exchange(
        &["--script-worker"],
        &[
            json!(["<span id=city>City</span><input aria-labelledby=city><button type=button>Remove</button><input name=other><input type=password>","https://example.test/",["document.querySelector('button').onclick=()=>document.querySelector('input').remove()"],{"agent":true}]),
            json!({"op":"run","steps":[{"op":"fill","label":"City","value":"Boston"}]}),
            json!({"op":"run","steps":[{"op":"click","index":1},{"op":"fill","index":0,"value":"wrong"}]}),
            json!({"op":"query","css":"span","from":0,"limit":2}),
        ],
    );
    assert_eq!(rows[0][3]["controls"].as_array().unwrap().len(), 3);
    assert_eq!(rows[1][3]["controls"][0][4], "Boston");
    assert_eq!(rows[2][3]["failure"], "step 2: Unavailable control");
    assert_eq!(rows[2][3]["controls"][1][4], "");
    assert_eq!(rows[3][3]["extracted"]["rows"], json!([["span", "City"]]));
}
#[test]
fn compact_stdio_is_smaller_and_still_denies_unlisted_hosts() {
    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"browse","arguments":{"op":"tab","slot":2}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"browse","arguments":{"op":"open","url":"https://example.test/"}}}),
    ];
    let normal = exchange(&["--mcp"], &requests[..1]);
    let compact = exchange(&["--mcp", "--compact"], &requests);
    let size = |v: &Value| v["result"].to_string().len();
    assert!(size(&compact[0]) * 2 < size(&normal[0]));
    assert_eq!(compact[1]["result"]["isError"], false);
    assert_eq!(compact[2]["result"]["isError"], true);
}
