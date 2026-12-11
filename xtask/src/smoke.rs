//! MCP JSON-RPC smoke test against a built `flowie` binary.

use std::collections::HashMap;

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tinyjson::JsonValue;

use anyhow::{bail, Context, Result};

const SMOKE_TIMEOUT: Duration = Duration::from_secs(60);
const MCP_REQUESTS: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"ping","params":{}}"#,
    "\n",
);

pub fn run_quiet(binary: &Path) -> Result<()> {
    run_inner(binary, true)
}

pub fn run(binary: &Path) -> Result<()> {
    run_inner(binary, false)
}

fn run_inner(binary: &Path, to_stderr: bool) -> Result<()> {
    let resolved = binary.canonicalize().with_context(|| format!("resolving binary {}", binary.display()))?;

    let mut child = Command::new(&resolved)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| format!("spawning {} mcp", resolved.display()))?;

    {
        let mut stdin = child.stdin.take().context("taking child stdin")?;
        stdin.write_all(MCP_REQUESTS.as_bytes())?;
        stdin.flush()?;
    }

    let deadline = Instant::now() + SMOKE_TIMEOUT;
    loop {
        if let Some(_status) = child.try_wait()? {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("MCP smoke test timed out after {}s", SMOKE_TIMEOUT.as_secs());
        }
        thread::sleep(Duration::from_millis(25));
    }

    let output = child.wait_with_output()?;
    let stdout = String::from_utf8(output.stdout).context("MCP stdout was not UTF-8")?;
    if to_stderr {
        eprint!("{stdout}");
    } else {
        print!("{stdout}");
    }

    if !output.status.success() {
        bail!("{} mcp exited with {}", resolved.display(), output.status);
    }
    validate_replies(&stdout)
}

fn validate_replies(stdout: &str) -> Result<()> {
    let mut replies: HashMap<i64, JsonValue> = HashMap::new();
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let value: JsonValue = line.parse().with_context(|| format!("parsing MCP reply line: {line}"))?;
        if let Some(id) = object(&value).and_then(|o| o.get("id")).and_then(JsonValue::number).map(|id| id as i64) {
            replies.insert(id, value);
        }
    }

    let server_name = replies.get(&1).and_then(|v| v.pointer("/result/serverInfo/name")).and_then(JsonValue::string);
    let ping_ok = replies.get(&2).and_then(|v| object(v)?.get("result")).and_then(JsonValue::object).is_some_and(HashMap::is_empty);

    if server_name.as_deref() != Some("flowie") || !ping_ok {
        bail!("MCP smoke test failed");
    }
    Ok(())
}

/// The object map of a JSON value, if it is one.
fn object(value: &JsonValue) -> Option<&HashMap<String, JsonValue>> {
    value.get::<HashMap<String, JsonValue>>()
}

trait JsonHelper {
    /// Follow a `/`-separated pointer through object keys (JSON-RPC replies are plain objects).
    fn pointer(&self, path: &str) -> Option<&JsonValue>;
    fn string(&self) -> Option<String>;
    fn number(&self) -> Option<f64>;
    fn object(&self) -> Option<&HashMap<String, JsonValue>>;
}

impl JsonHelper for JsonValue {
    fn pointer(&self, path: &str) -> Option<&JsonValue> {
        path.trim_start_matches('/').split('/').try_fold(self, |current, key| object(current)?.get(key))
    }

    fn string(&self) -> Option<String> {
        self.get::<String>().cloned()
    }

    fn number(&self) -> Option<f64> {
        self.get::<f64>().copied()
    }

    fn object(&self) -> Option<&HashMap<String, JsonValue>> {
        object(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_initialize_and_ping_replies() {
        let stdout = concat!(
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"flowie","version":"1.2.3"},"instructions":"Line1\n\"quoted\" [id:abc]"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"result":{}}"#,
            "\n",
        );
        validate_replies(stdout).unwrap();
    }

    #[test]
    fn rejects_missing_or_wrong_replies() {
        assert!(validate_replies(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_err());
        assert!(validate_replies(
            r#"{"jsonrpc":"2.0","id":1,"result":{"serverInfo":{"name":"other"}}}
{"jsonrpc":"2.0","id":2,"result":{}}"#
        )
        .is_err());
    }

    #[test]
    fn parses_arrays_booleans_and_escapes() {
        let v: JsonValue = r#"{"arr":[true,false,null,-42],"ok":"a\u0020b"}"#.parse().unwrap();
        assert_eq!(v.pointer("/ok").and_then(JsonValue::string).as_deref(), Some("a b"));
    }
}
