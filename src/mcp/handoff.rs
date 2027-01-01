//! One-way handoff. No debugging port, inherited MCP streams, shared profile
//! or callback URL. The only result from the manual window is an exit code.
use super::*;
use std::{
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub(crate) const DONE: i32 = 20;
pub(crate) const CLOSED: i32 = 21;
pub(crate) const DECLINED: i32 = 22;
#[derive(Default)]
pub(super) struct Manual {
    child: Option<Child>,
    result: Option<&'static str>,
}
impl Manual {
    fn status(&mut self) -> Result<&'static str, String> {
        if let Some(child) = &mut self.child {
            let Some(exit) = child.try_wait().map_err(|_| "Window status unavailable")? else {
                return Ok("pending");
            };
            self.result = Some(match exit.code() {
                Some(DONE) => "user_done (self-reported; session not shared)",
                Some(CLOSED) => "closed",
                Some(DECLINED) => "declined",
                _ => "failed",
            });
            self.child = None;
        }
        Ok(self.result.unwrap_or("idle"))
    }
}
impl Session {
    fn manual_target(&self, args: &V) -> Result<Url, String> {
        let mut url = match args.get("url") {
            None => self
                .page
                .url
                .clone()
                .ok_or("Provide an allowed HTTPS url or open a page first")?,
            Some(V::String(s)) => net::web(s, None)?,
            _ => return Err("Invalid URL".into()),
        };
        if !self.allowed(&url) {
            return Err("Handoff requires --allow=host and standard HTTPS".into());
        }
        url.set_fragment(None);
        url.set_query(None);
        if url.as_str().len() > 1024 {
            return Err("Use a shorter sign-in path".into());
        }
        Ok(url)
    }
    pub(super) fn handoff(&mut self, args: &V) -> Result<String, String> {
        let status = self.manual.status()?;
        match args["op"].as_str() {
            Some("status") => return Ok(status.into()),
            Some("open") if status == "pending" => return Ok("pending".into()),
            Some("open") => {}
            _ => return Err("Use open or status".into()),
        }
        let url = self.manual_target(args)?;
        let mut child =
            Command::new(std::env::current_exe().map_err(|_| "Executable unavailable")?)
                .arg("--mcp-window")
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "Unable to open manual window")?;
        if child
            .stdin
            .take()
            .unwrap()
            .write_all(url.as_str().as_bytes())
            .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Window unavailable".into());
        }
        self.manual.child = Some(child);
        self.page.proposal = None;
        self.other.proposal = None;
        Ok("pending: wait for the user, then check status. No password, cookies or signed-in DOM will return.".into())
    }
}
#[test]
fn manual_window_is_explicit_and_restricted() {
    let mut s = Session::default();
    s.hosts.push("example.org".into());
    assert_eq!(s.handoff(&json!({"op":"status"})).unwrap(), "idle");
    assert!(s.manual_target(&json!({})).is_err());
    for url in [
        "https://example.org.evil.test",
        "https://user@example.org/",
        "http://example.org/",
        "https://example.org:8080/",
        "file:///test",
    ] {
        assert!(s.handoff(&json!({"op":"open","url":url})).is_err());
    }
    s.page.url = Some(Url::parse("https://example.org/register?token=ignored#fragment").unwrap());
    assert_eq!(
        s.manual_target(&json!({})).unwrap().as_str(),
        "https://example.org/register"
    );
}
