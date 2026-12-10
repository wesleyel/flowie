//! MCP JSON-RPC smoke test against a built `flowie` binary.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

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
        let value = parse_json(line).with_context(|| format!("parsing MCP reply line: {line}"))?;
        if let Some(id) = value.get("id").and_then(JsonValue::as_i64) {
            replies.insert(id, value);
        }
    }

    let server_name = replies
        .get(&1)
        .and_then(|v| v.get("result"))
        .and_then(|v| v.get("serverInfo"))
        .and_then(|v| v.get("name"))
        .and_then(JsonValue::as_str);
    let ping_ok = replies.get(&2).and_then(|v| v.get("result")).and_then(JsonValue::as_object).is_some_and(|obj| obj.is_empty());

    if server_name != Some("flowie") || !ping_ok {
        bail!("MCP smoke test failed");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency JSON parser for JSON-RPC smoke validation
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn get(&self, key: &str) -> Option<&JsonValue> {
        let JsonValue::Object(entries) = self else {
            return None;
        };
        entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            JsonValue::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

fn parse_json(input: &str) -> Result<JsonValue> {
    let mut parser = JsonParser { bytes: input.as_bytes(), pos: 0 };
    let val = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        bail!("trailing characters in JSON at byte {}", parser.pos);
    }
    Ok(val)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            bail!("unexpected end of JSON");
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => Ok(JsonValue::Str(self.parse_string()?)),
            b't' => {
                self.expect_bytes(b"true")?;
                Ok(JsonValue::Bool(true))
            }
            b'f' => {
                self.expect_bytes(b"false")?;
                Ok(JsonValue::Bool(false))
            }
            b'n' => {
                self.expect_bytes(b"null")?;
                Ok(JsonValue::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => bail!("unexpected byte '{}' at {}", other as char, self.pos),
        }
    }

    fn expect_bytes(&mut self, lit: &[u8]) -> Result<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            bail!("expected '{}' at byte {}", String::from_utf8_lossy(lit), self.pos);
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                bail!("expected string key at byte {}", self.pos);
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                bail!("expected ':' at byte {}", self.pos);
            }
            self.pos += 1;
            let val = self.parse_value()?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => bail!("expected ',' or '}}' at byte {}", self.pos),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => bail!("expected ',' or ']' at byte {}", self.pos),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String> {
        self.pos += 1; // '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(&esc) = self.bytes.get(self.pos) else {
                    bail!("unterminated escape in JSON string");
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = self.bytes.get(self.pos..self.pos + 4).context("truncated \\u escape")?;
                        let hex_str = std::str::from_utf8(hex)?;
                        let code = u16::from_str_radix(hex_str, 16).with_context(|| format!("invalid \\u escape {hex_str}"))?;
                        self.pos += 4;
                        if let Some(ch) = char::from_u32(u32::from(code)) {
                            out.push(ch);
                        } else {
                            out.push('\u{FFFD}');
                        }
                    }
                    other => bail!("invalid escape \\{}", other as char),
                }
                continue;
            }
            let rest = std::str::from_utf8(&self.bytes[self.pos..])?;
            let ch = rest.chars().next().context("unexpected EOF in string")?;
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        bail!("unterminated JSON string")
    }

    fn parse_number(&mut self) -> Result<JsonValue> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if matches!(b, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])?;
        if s.is_empty() || s == "-" {
            bail!("invalid JSON number at byte {start}");
        }
        Ok(JsonValue::Number(s.to_owned()))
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
        let v = parse_json(r#"{"arr":[true,false,null,-42],"ok":"a\u0020b"}"#).unwrap();
        assert_eq!(v.get("ok").and_then(JsonValue::as_str), Some("a b"));
    }
}
