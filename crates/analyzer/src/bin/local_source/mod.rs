use rustix::fs::{Mode, OFlags, open, openat};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_FILE: u64 = 1024 * 1024;
const CURSOR: &str = "/Applications/Cursor.app/Contents/MacOS/Cursor";
const CURSOR_CLI: &str = "/Applications/Cursor.app/Contents/Resources/app/out/cli.js";
const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const LEASE: Duration = Duration::from_secs(30);

#[derive(Clone, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Target {
    file: String,
    line: Option<usize>,
    #[serde(rename = "endLine")]
    end_line: Option<usize>,
}
struct Preview {
    target: Target,
    bytes: Vec<u8>,
    id: u64,
}
struct Session {
    root: PathBuf,
    root_file: File,
    allowed: bool,
    lease: Instant,
    preview: Option<Preview>,
    next_id: u64,
    client_id: Option<String>,
    request_sequences: HashMap<String, u64>,
    cursor_profile: Option<PathBuf>,
}

fn valid_target(t: &Target) -> bool {
    !t.file.is_empty()
        && t.file.len() <= 4096
        && !t.file.contains(['\\', ':'])
        && !t.file.chars().any(char::is_control)
        && t.file.split('/').all(|p| {
            !p.is_empty() && !p.starts_with('.') && !["node_modules", "target", "dist"].contains(&p)
        })
        && matches!(
            Path::new(&t.file).extension().and_then(|s| s.to_str()),
            Some("ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "prisma")
        )
        && t.line.is_none_or(|n| n > 0 && n <= 10_000_000)
        && t.end_line
            .is_none_or(|n| t.line.is_some_and(|start| n >= start && n <= 10_000_000))
}
fn identity(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}
impl Session {
    fn new(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|_| "Root is unavailable")?;
        if root.to_string_lossy().contains([':', '\n', '\r']) {
            return Err("Unsupported root path".into());
        }
        let root_file =
            File::from(open(&root, DIR, Mode::empty()).map_err(|_| "Root is not a directory")?);
        Ok(Self {
            root,
            root_file,
            allowed: false,
            lease: Instant::now(),
            preview: None,
            next_id: 0,
            client_id: None,
            request_sequences: HashMap::new(),
            cursor_profile: None,
        })
    }
    fn configure_profile(&mut self, profile: &Path) -> Result<(), String> {
        let profile = profile
            .canonicalize()
            .map_err(|_| "Explicit Cursor profile must be an existing directory")?;
        if profile.as_os_str().as_encoded_bytes().len() > 80 {
            return Err("Explicit Cursor profile path exceeds 80 bytes; choose a short disposable directory for macOS IPC".into());
        }
        if !profile.is_dir() || profile.starts_with(&self.root) || self.root.starts_with(&profile) {
            return Err("Cursor profile must be separate from the source repository".into());
        }
        self.cursor_profile = Some(profile);
        Ok(())
    }
    fn revoke(&mut self) {
        self.allowed = false;
        self.preview = None;
    }
    fn check_root(&self) -> Result<(), &'static str> {
        let current = fs::symlink_metadata(&self.root).map_err(|_| "root_changed")?;
        if current.file_type().is_symlink()
            || !identity(
                &current,
                &self.root_file.metadata().map_err(|_| "root_changed")?,
            )
        {
            return Err("root_changed");
        }
        Ok(())
    }
    fn file(&self, t: &Target) -> Result<File, &'static str> {
        if !valid_target(t) {
            return Err("invalid_target");
        }
        self.check_root()?;
        let mut directory = self.root_file.try_clone().map_err(|_| "read_failed")?;
        let components: Vec<_> = t.file.split('/').collect();
        for (i, component) in components.iter().enumerate() {
            let flags = if i + 1 == components.len() {
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
            } else {
                DIR
            };
            directory = File::from(
                openat(&directory, *component, flags, Mode::empty()).map_err(|e| {
                    if e == rustix::io::Errno::NOENT {
                        "missing"
                    } else {
                        "unsafe_or_unreadable_path"
                    }
                })?,
            );
        }
        if !directory.metadata().map_err(|_| "read_failed")?.is_file() {
            return Err("not_regular_file");
        }
        Ok(directory)
    }
    fn read(&self, t: &Target) -> Result<Vec<u8>, &'static str> {
        let mut file = self.file(t)?;
        let before = file.metadata().map_err(|_| "read_failed")?;
        if before.len() > MAX_FILE {
            return Err("oversize");
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "read_failed")?;
        if bytes.len() as u64 > MAX_FILE {
            return Err("oversize");
        }
        let after = file.metadata().map_err(|_| "read_failed")?;
        let again = self.file(t)?.metadata().map_err(|_| "read_failed")?;
        if !identity(&before, &again)
            || before.len() != after.len()
            || before.mtime() != after.mtime()
            || before.mtime_nsec() != after.mtime_nsec()
        {
            return Err("changed_during_read");
        }
        if bytes.contains(&0) || std::str::from_utf8(&bytes).is_err() {
            return Err("invalid_encoding");
        }
        Ok(bytes)
    }
    fn accept_request(
        &mut self,
        action: &str,
        client: &str,
        sequence: u64,
    ) -> Result<(), &'static str> {
        if client.len() != 36 || !client.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
            return Err("invalid_session");
        }
        if !self.request_sequences.contains_key(client) && self.request_sequences.len() >= 128 {
            return Err("session_limit_restart_helper");
        }
        let last = self
            .request_sequences
            .entry(client.to_string())
            .or_insert(0);
        if sequence <= *last {
            return Err("stale_request");
        }
        *last = sequence;
        if action == "allow" {
            if self.allowed
                && self.lease.elapsed() < LEASE
                && self.client_id.as_deref() != Some(client)
            {
                return Err("session_in_use");
            }
            self.client_id = Some(client.to_string());
        } else if self.client_id.as_deref() != Some(client) {
            return Err("session_not_owner");
        }
        Ok(())
    }
    fn api(&mut self, action: &str, body: &Value) -> Result<Value, &'static str> {
        if action == "revoke" {
            self.revoke();
            return Ok(json!({"status":"revoked"}));
        }
        if action == "allow" {
            self.revoke();
            self.check_root()?;
            self.allowed = true;
            self.lease = Instant::now();
            return Ok(
                json!({"status":"allowed", "rootLabel":self.root.file_name().unwrap_or_default().to_string_lossy(), "cursorAvailable":Path::new(CURSOR).is_file() && Path::new(CURSOR_CLI).is_file(), "cursorProfile":if self.cursor_profile.is_some(){"isolated"}else{"default"}}),
            );
        }
        if !self.allowed || self.lease.elapsed() >= LEASE {
            self.revoke();
            return Err("not_authorized");
        }
        self.lease = Instant::now();
        if action == "keepalive" {
            return Ok(json!({"status":"allowed"}));
        }
        if action == "read" {
            let previous = self.preview.take();
            let target: Target =
                serde_json::from_value(body.clone()).map_err(|_| "invalid_target")?;
            let bytes = self.read(&target)?;
            let changed = previous
                .as_ref()
                .is_some_and(|p| p.target.file == target.file && p.bytes != bytes);
            let text = std::str::from_utf8(&bytes).map_err(|_| "invalid_encoding")?;
            let lines: Vec<_> = text.lines().collect();
            if target.line.is_some_and(|n| n > lines.len())
                || target.end_line.is_some_and(|n| n > lines.len())
            {
                self.preview = None;
                return Err("line_absent");
            }
            let start = target.line.map(|n| n.saturating_sub(6)).unwrap_or(0);
            let end = target
                .line
                .map(|n| {
                    target
                        .end_line
                        .unwrap_or(n)
                        .saturating_add(5)
                        .min(start + 120)
                        .min(lines.len())
                })
                .unwrap_or(0);
            let selected = &lines[start..end];
            if selected.iter().map(|line| line.len()).sum::<usize>() > 65536 {
                self.preview = None;
                return Err("preview_oversize");
            }
            self.next_id += 1;
            let result = json!({"status":if target.line.is_some(){"ready"}else{"line_missing"}, "id":self.next_id, "file":target.file,"line":target.line,"endLine":target.end_line,"startLine":start+1,"lines":selected,"truncated":target.end_line.is_some_and(|n| n > end),"changed":changed,"sha256":codebasecanvas_analyzer::source_index::digest(&bytes)});
            if serde_json::to_vec(&result)
                .map_err(|_| "encode_failed")?
                .len()
                > 65536
            {
                return Err("preview_oversize");
            }
            self.preview = Some(Preview {
                target,
                bytes,
                id: self.next_id,
            });
            return Ok(result);
        }
        if action == "open" {
            let id = body
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("invalid_preview")?;
            let p = self
                .preview
                .as_ref()
                .filter(|p| p.id == id)
                .ok_or("invalid_preview")?;
            if self.read(&p.target)? != p.bytes {
                self.preview = None;
                return Err("source_changed_reload");
            }
            let args = cursor_args(&self.root, &p.target, self.cursor_profile.as_deref());
            if !Path::new(CURSOR).is_file() {
                return Err("cursor_unavailable");
            }
            let mut command = Command::new(CURSOR);
            command.arg(CURSOR_CLI).args(args);
            wait_for_exit(spawn_cursor_command(&mut command)?, Duration::from_secs(10))?;
            let running = Command::new("/usr/bin/pgrep")
                .args([
                    "-f",
                    "^/Applications/Cursor[.]app/Contents/MacOS/Cursor($| --)",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|_| "cursor_state_unknown")?;
            if !running.success() {
                return Err("cursor_not_running");
            }
            return Ok(json!({"status":"launch_requested"}));
        }
        Err("unsupported_action")
    }
}
fn spawn_cursor_command(command: &mut Command) -> Result<Child, &'static str> {
    command
        .env_remove("VSCODE_IPC_HOOK_CLI")
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_REPL_EXTERNAL_MODULE")
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "cursor_launch_failed")
}
fn wait_for_exit(mut child: Child, limit: Duration) -> Result<(), &'static str> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err("cursor_launch_failed")
                };
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("cursor_launch_failed");
            }
            Ok(None) => {}
        }
        if start.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cursor_launch_timeout");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn cursor_args(root: &Path, target: &Target, profile: Option<&Path>) -> Vec<String> {
    let path = root.join(&target.file).to_string_lossy().to_string();
    let mut args = Vec::new();
    if let Some(profile) = profile {
        args.extend([
            "--user-data-dir".into(),
            profile.to_string_lossy().into_owned(),
            "--extensions-dir".into(),
            profile.join("extensions").to_string_lossy().into_owned(),
            "--disable-extensions".into(),
        ]);
    }
    if let Some(line) = target.line {
        args.extend(["--goto".into(), format!("{path}:{line}")]);
    } else {
        args.extend(["--".into(), path]);
    }
    args
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
fn request(stream: &mut TcpStream) -> Result<Request, &'static str> {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| "read_failed")?;
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\r\n\r\n") {
        if bytes.len() >= 8192 || stream.read(&mut byte).map_err(|_| "bad_request")? != 1 {
            return Err("bad_request");
        }
        bytes.push(byte[0]);
    }
    let header = std::str::from_utf8(&bytes).map_err(|_| "bad_request")?;
    let mut rows = header.split("\r\n");
    let first: Vec<_> = rows.next().ok_or("bad_request")?.split(' ').collect();
    if first.len() != 3 || first[2] != "HTTP/1.1" {
        return Err("bad_request");
    }
    let method = first[0].to_string();
    let path = first[1].to_string();
    let mut headers = Vec::new();
    for row in rows.filter(|row| !row.is_empty()) {
        let (key, value) = row.split_once(':').ok_or("bad_request")?;
        let key = key.to_ascii_lowercase();
        if headers.iter().any(|(k, _)| k == &key) {
            return Err("duplicate_header");
        }
        headers.push((key, value.trim().to_string()));
    }
    if headers.iter().any(|(k, _)| k == "transfer-encoding") {
        return Err("bad_request");
    }
    let len = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .map(|(_, v)| v.parse::<usize>())
        .transpose()
        .map_err(|_| "bad_request")?
        .unwrap_or(0);
    if len > 8192 {
        return Err("bad_request");
    }
    let mut body = vec![0; len];
    stream.read_exact(&mut body).map_err(|_| "bad_request")?;
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}
fn header<'a>(r: &'a Request, key: &str) -> Option<&'a str> {
    r.headers
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}
fn authorized(r: &Request, origin: &str, token: &str) -> bool {
    header(r, "host") == origin.strip_prefix("http://")
        && header(r, "origin") == Some(origin)
        && header(r, "authorization") == Some(token)
        && header(r, "content-type") == Some("application/json")
}
fn response(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Response\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; connect-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(body);
}
fn serve(stream: &mut TcpStream, session: &mut Session, assets: &Path, origin: &str, token: &str) {
    let result = (|| {
        let r = request(stream)?;
        if header(&r, "host") != origin.strip_prefix("http://") {
            return Err("host_rejected");
        }
        if let Some(action) = r.path.strip_prefix("/local-source/") {
            if r.method != "POST" || !authorized(&r, origin, token) {
                return Err("request_rejected");
            }
            let client = header(&r, "x-local-source-client").ok_or("invalid_session")?;
            let sequence = header(&r, "x-local-source-sequence")
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or("invalid_sequence")?;
            session.accept_request(action, client, sequence)?;
            let body = serde_json::from_slice(&r.body).map_err(|_| "invalid_json")?;
            let value = session.api(action, &body)?;
            response(
                stream,
                200,
                "application/json",
                &serde_json::to_vec(&value).map_err(|_| "encode_failed")?,
            );
        } else {
            if r.method != "GET" {
                return Err("method_rejected");
            }
            let path = if r.path == "/" {
                "index.html"
            } else {
                r.path.trim_start_matches('/')
            };
            if path != "index.html"
                && !(path.starts_with("assets/")
                    && !path.contains("..")
                    && path
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c)))
            {
                return Err("not_found");
            }
            let file = assets.join(path).canonicalize().map_err(|_| "not_found")?;
            if !file.starts_with(assets) {
                return Err("not_found");
            }
            let bytes = fs::read(&file).map_err(|_| "not_found")?;
            let mime = match file.extension().and_then(|s| s.to_str()) {
                Some("js") => "text/javascript",
                Some("css") => "text/css",
                Some("html") => "text/html; charset=utf-8",
                _ => "application/octet-stream",
            };
            response(stream, 200, mime, &bytes);
        }
        Ok::<_, &'static str>(())
    })();
    if let Err(error) = result {
        response(
            stream,
            400,
            "application/json",
            json!({"error":error}).to_string().as_bytes(),
        );
    }
}
pub fn run() -> Result<(), String> {
    let matches=clap::Command::new("local-source").about("Read-only local source / fixed Cursor navigation; Unix only. Stop with Ctrl-C to revoke all access.")
        .arg(clap::Arg::new("root").long("root").required(true).value_parser(clap::value_parser!(PathBuf)))
        .arg(clap::Arg::new("assets").long("assets").required(true).value_parser(clap::value_parser!(PathBuf)))
        .arg(clap::Arg::new("cursor-profile").long("cursor-profile").value_parser(clap::value_parser!(PathBuf)).help("Explicit isolated evaluation profile directory, separate from source; no fallback"))
        .arg(clap::Arg::new("port").long("port").default_value("5204").value_parser(clap::value_parser!(u16))).get_matches();
    let mut session = Session::new(matches.get_one::<PathBuf>("root").unwrap())?;
    if let Some(profile) = matches.get_one::<PathBuf>("cursor-profile") {
        session.configure_profile(profile)?;
    }
    let assets = matches
        .get_one::<PathBuf>("assets")
        .unwrap()
        .canonicalize()
        .map_err(|_| "Assets unavailable")?;
    if !assets.join("index.html").is_file() {
        return Err("Built index.html required".into());
    }
    let listener = TcpListener::bind(("127.0.0.1", *matches.get_one::<u16>("port").unwrap()))
        .map_err(|e| e.to_string())?;
    let mut random = [0u8; 32];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut random))
        .map_err(|_| "Random unavailable")?;
    let token = random
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect::<String>();
    let origin = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().map_err(|e| e.to_string())?.port()
    );
    println!(
        "Local source root explicitly selected: {}",
        session.root.display()
    );
    println!("Open {origin}/#local-source={token}");
    for connection in listener.incoming() {
        match connection {
            Ok(mut stream) => serve(&mut stream, &mut session, &assets, &origin, &token),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    static TEMPORARY_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    struct Temporary(PathBuf);
    impl Temporary {
        fn new() -> Self {
            Self::at(std::env::temp_dir())
        }
        fn at(base: PathBuf) -> Self {
            let p = base.join(format!(
                "cbc-source-{}-{}-{}",
                std::process::id(),
                TEMPORARY_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn target(file: &str, line: Option<usize>) -> Target {
        Target {
            file: file.into(),
            line,
            end_line: None,
        }
    }
    #[test]
    fn rejects_untrusted_targets_before_read() {
        for path in [
            "../a.ts",
            "/a.ts",
            "src/../a.ts",
            "src//a.ts",
            ".env.ts",
            "src/.secret.ts",
            "a\\b.ts",
            "a:5.ts",
            "node_modules/a.ts",
            "target/a.ts",
            "dist/a.ts",
            "a.txt",
            "a.ts\n",
        ] {
            assert!(!valid_target(&target(path, Some(1))), "{path}");
        }
        assert!(valid_target(&target(
            "src/articles/article.controller.ts",
            Some(24)
        )));
        assert!(!valid_target(&target("a.ts", Some(0))));
        assert!(!valid_target(&Target {
            file: "a.ts".into(),
            line: None,
            end_line: Some(1)
        }));
    }
    #[test]
    fn permission_bounds_change_and_revoke_are_observable() {
        let tmp = Temporary::new();
        fs::write(tmp.0.join("a.ts"), "one\ntwo\nthree\n").unwrap();
        let mut s = Session::new(&tmp.0).unwrap();
        assert_eq!(
            s.api("read", &json!({"file":"a.ts","line":2})).unwrap_err(),
            "not_authorized"
        );
        s.api("allow", &json!({})).unwrap();
        let p = s.api("read", &json!({"file":"a.ts","line":2})).unwrap();
        assert_eq!(p["lines"], json!(["one", "two", "three"]));
        assert_eq!(p["sha256"].as_str().unwrap().len(), 64);
        fs::write(tmp.0.join("a.ts"), "changed\ntwo\nthree\n").unwrap();
        assert_eq!(
            s.api("open", &json!({"id":p["id"]})).unwrap_err(),
            "source_changed_reload"
        );
        let p = s.api("read", &json!({"file":"a.ts"})).unwrap();
        assert_eq!(p["status"], "line_missing");
        assert_eq!(p["lines"], json!([]));
        assert_eq!(
            s.api("read", &json!({"file":"a.ts","line":99}))
                .unwrap_err(),
            "line_absent"
        );
        assert_eq!(
            s.api("read", &json!({"file":"a.ts","line":2,"endLine":99}))
                .unwrap_err(),
            "line_absent"
        );
        s.api("revoke", &json!({})).unwrap();
        assert_eq!(
            s.api("read", &json!({"file":"a.ts","line":2})).unwrap_err(),
            "not_authorized"
        );
        assert!(s.preview.is_none());
        s.api("allow", &json!({})).unwrap();
        s.lease = Instant::now() - LEASE;
        assert_eq!(
            s.api("keepalive", &json!({})).unwrap_err(),
            "not_authorized"
        );
    }
    #[test]
    fn refuses_symlinks_root_replacement_size_encoding_and_special_files() {
        let tmp = Temporary::new();
        let outside = Temporary::new();
        fs::write(outside.0.join("a.ts"), "outside").unwrap();
        fs::create_dir(tmp.0.join("src")).unwrap();
        fs::write(tmp.0.join("src/a.ts"), "inside").unwrap();
        symlink(outside.0.join("a.ts"), tmp.0.join("link.ts")).unwrap();
        symlink(&outside.0, tmp.0.join("linked")).unwrap();
        symlink(tmp.0.join("src/a.ts"), tmp.0.join("internal.ts")).unwrap();
        let s = Session::new(&tmp.0).unwrap();
        for p in ["link.ts", "linked/a.ts", "internal.ts", "src"] {
            assert!(s.read(&target(p, Some(1))).is_err());
        }
        fs::write(tmp.0.join("huge.ts"), vec![b'a'; MAX_FILE as usize + 1]).unwrap();
        assert_eq!(s.read(&target("huge.ts", Some(1))).unwrap_err(), "oversize");
        fs::write(tmp.0.join("bad.ts"), [255]).unwrap();
        assert_eq!(
            s.read(&target("bad.ts", Some(1))).unwrap_err(),
            "invalid_encoding"
        );
        fs::write(tmp.0.join("bad.ts"), [0]).unwrap();
        assert_eq!(
            s.read(&target("bad.ts", Some(1))).unwrap_err(),
            "invalid_encoding"
        );
        fs::rename(&tmp.0, tmp.0.with_extension("moved")).unwrap();
        fs::create_dir(&tmp.0).unwrap();
        assert_eq!(
            s.read(&target("src/a.ts", Some(1))).unwrap_err(),
            "root_changed"
        );
        fs::remove_dir_all(tmp.0.with_extension("moved")).unwrap();
    }
    #[test]
    fn preview_is_bounded_and_launch_arguments_are_literal() {
        let tmp = Temporary::new();
        fs::write(
            tmp.0.join("a.ts"),
            (1..=500).map(|n| format!("line {n}\n")).collect::<String>(),
        )
        .unwrap();
        let mut s = Session::new(&tmp.0).unwrap();
        s.api("allow", &json!({})).unwrap();
        let p = s
            .api("read", &json!({"file":"a.ts","line":100,"endLine":400}))
            .unwrap();
        assert_eq!(p["lines"].as_array().unwrap().len(), 120);
        assert_eq!(p["startLine"], 95);
        assert_eq!(p["truncated"], true);
        assert_eq!(
            cursor_args(
                Path::new("/explicit root"),
                &target("$(touch x).ts", Some(24)),
                None,
            ),
            vec!["--goto", "/explicit root/$(touch x).ts:24"]
        );
        assert_eq!(
            cursor_args(Path::new("/root"), &target("--x.ts", None), None),
            vec!["--", "/root/--x.ts"]
        );
    }
    #[test]
    fn external_host_origin_and_unauthorized_requests_fail() {
        let origin = "http://127.0.0.1:5204";
        let mut r = Request {
            method: "POST".into(),
            path: "/local-source/read".into(),
            body: vec![],
            headers: vec![
                ("host".into(), "127.0.0.1:5204".into()),
                ("origin".into(), origin.into()),
                ("authorization".into(), "secret".into()),
                ("content-type".into(), "application/json".into()),
            ],
        };
        assert!(authorized(&r, origin, "secret"));
        for (index, bad) in [
            (0, "localhost:5204"),
            (0, "attacker.test:5204"),
            (1, "https://attacker.test"),
            (1, "null"),
            (2, "wrong"),
        ] {
            let old = r.headers[index].1.clone();
            r.headers[index].1 = bad.into();
            assert!(!authorized(&r, origin, "secret"));
            r.headers[index].1 = old;
        }
    }
    fn exchange(session: &mut Session, headers: &str, body: &str) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let origin = format!("http://{address}");
        let raw = format!(
            "POST /local-source/read HTTP/1.1\r\n{}Content-Length: {}\r\n\r\n{body}",
            headers
                .replace("$HOST", &address.to_string())
                .replace("$ORIGIN", &origin),
            body.len()
        );
        std::thread::scope(|scope| {
            let origin = &origin;
            scope.spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                serve(
                    &mut stream,
                    session,
                    Path::new("/nonexistent-assets"),
                    origin,
                    "secret",
                );
            });
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(raw.as_bytes()).unwrap();
            stream.shutdown(std::net::Shutdown::Write).unwrap();
            let mut result = String::new();
            if let Err(error) = stream.read_to_string(&mut result) {
                assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
            }
            result
        })
    }
    #[test]
    fn http_boundary_rejects_external_and_stale_requests_without_source_disclosure() {
        let tmp = Temporary::new();
        fs::write(tmp.0.join("a.ts"), "PRIVATE SOURCE").unwrap();
        let mut s = Session::new(&tmp.0).unwrap();
        s.api("allow", &json!({})).unwrap();
        s.client_id = Some("11111111-1111-1111-1111-111111111111".into());
        let headers = "Host: $HOST\r\nOrigin: $ORIGIN\r\nAuthorization: secret\r\nContent-Type: application/json\r\nX-Local-Source-Sequence: 10\r\nX-Local-Source-Client: 11111111-1111-1111-1111-111111111111\r\n";
        let body = r#"{"file":"a.ts","line":1}"#;
        for bad in [
            headers.replace("Origin: $ORIGIN", "Origin: https://external.test"),
            headers.replace("Host: $HOST", "Host: external.test"),
            headers.replace("Authorization: secret", "Authorization: wrong"),
            headers.replace("Origin: $ORIGIN\r\n", ""),
        ] {
            let result = exchange(&mut s, &bad, body);
            assert!(
                result.starts_with("HTTP/1.1 400"),
                "Unexpected denial response: {result}"
            );
            assert!(!result.contains("PRIVATE SOURCE"));
            assert!(!result.contains("Access-Control-Allow-Origin"));
        }
        let duplicate = exchange(&mut s, &format!("{headers}Host: $HOST\r\n"), "");
        assert!(duplicate.starts_with("HTTP/1.1 400"));
        assert!(!duplicate.contains("PRIVATE SOURCE"));
        assert!(exchange(&mut s, headers, body).contains("PRIVATE SOURCE"));
        let stale = exchange(&mut s, headers, body);
        assert!(stale.contains("stale_request"));
        assert!(!stale.contains("PRIVATE SOURCE"));
    }
    #[test]
    fn tab_identity_and_sequence_isolate_permission_lifecycle_without_clock() {
        let tmp = Temporary::new();
        let mut s = Session::new(&tmp.0).unwrap();
        let first = "11111111-1111-1111-1111-111111111111";
        let second = "22222222-2222-2222-2222-222222222222";
        // A cancelled allow arriving after its revoke cannot grant access.
        assert_eq!(
            s.accept_request("revoke", first, 2).unwrap_err(),
            "session_not_owner"
        );
        assert_eq!(
            s.accept_request("allow", first, 1).unwrap_err(),
            "stale_request"
        );
        s.accept_request("allow", first, 3).unwrap();
        s.api("allow", &json!({})).unwrap();
        assert_eq!(
            s.accept_request("allow", second, 1).unwrap_err(),
            "session_in_use"
        );
        s.accept_request("revoke", first, 4).unwrap();
        s.api("revoke", &json!({})).unwrap();
        s.accept_request("allow", second, 2).unwrap();
        s.api("allow", &json!({})).unwrap();
        assert_eq!(
            s.accept_request("revoke", first, 5).unwrap_err(),
            "session_not_owner"
        );
        assert!(s.allowed);
        assert_eq!(
            s.accept_request("keepalive", first, 6).unwrap_err(),
            "session_not_owner"
        );
        assert_eq!(
            s.accept_request("read", second, 1).unwrap_err(),
            "stale_request"
        );
        s.lease = Instant::now() - LEASE;
        s.accept_request("allow", first, 7).unwrap();
        s.api("allow", &json!({})).unwrap();
        assert_eq!(s.client_id.as_deref(), Some(first));
    }
    #[test]
    fn serialized_preview_body_including_escapes_fits_the_budget() {
        let tmp = Temporary::new();
        fs::write(tmp.0.join("a.ts"), "\\".repeat(40000)).unwrap();
        let mut s = Session::new(&tmp.0).unwrap();
        s.api("allow", &json!({})).unwrap();
        assert_eq!(
            s.api("read", &json!({"file":"a.ts","line":1})).unwrap_err(),
            "preview_oversize"
        );
        assert!(s.preview.is_none());
    }
    #[test]
    fn launch_reports_child_failure_and_timeout_instead_of_spawn_success() {
        assert!(
            wait_for_exit(
                Command::new("/usr/bin/true").spawn().unwrap(),
                Duration::from_secs(1)
            )
            .is_ok()
        );
        assert_eq!(
            wait_for_exit(
                Command::new("/usr/bin/false").spawn().unwrap(),
                Duration::from_secs(1)
            )
            .unwrap_err(),
            "cursor_launch_failed"
        );
        assert_eq!(
            wait_for_exit(
                Command::new("/bin/sleep").arg("1").spawn().unwrap(),
                Duration::from_millis(1)
            )
            .unwrap_err(),
            "cursor_launch_timeout"
        );
    }
    #[test]
    fn isolated_profile_is_explicit_separate_and_literal() {
        let tmp = Temporary::new();
        let profile = Temporary::at(PathBuf::from("/tmp"));
        let mut s = Session::new(&tmp.0).unwrap();
        assert!(s.cursor_profile.is_none());
        assert!(s.configure_profile(&tmp.0).is_err());
        fs::create_dir(tmp.0.join("profile")).unwrap();
        assert!(s.configure_profile(&tmp.0.join("profile")).is_err());
        let long = profile.0.join("x".repeat(81));
        fs::create_dir(&long).unwrap();
        assert!(s.configure_profile(&long).is_err());
        s.configure_profile(&profile.0).unwrap();
        let args = cursor_args(
            &tmp.0,
            &target("a.ts", Some(8)),
            s.cursor_profile.as_deref(),
        );
        assert_eq!(args[0], "--user-data-dir");
        assert_eq!(args[1], profile.0.canonicalize().unwrap().to_string_lossy());
        assert_eq!(args[4], "--disable-extensions");
        assert_eq!(args[5], "--goto");
    }
}
