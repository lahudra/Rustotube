//! Keep refs and indexes local. Only ship requested rows or the changed ranges.
use super::*;
use std::time::{Duration, Instant};

fn short(s: &str) -> String {
    clean(s, 100)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn control(v: &V) -> String {
    let mut parts = Vec::new();
    let kind = if v[0] == "input" { &v[1] } else { &v[0] };
    for field in [kind, &v[3], &v[2], &v[4]] {
        if let Some(raw) = field.as_str() {
            let part = short(raw);
            if !part.is_empty() && !parts.contains(&part) {
                parts.push(part)
            }
        }
    }
    parts.join(" ")
}
fn snippet(a: &V, k: &str) -> Result<String, String> {
    a[k].as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.contains(char::is_control))
        .map(str::to_owned)
        .ok_or_else(|| format!("Expected {k}: 1..256 bytes"))
}
fn ref_index(a: &V, version: u64, len: usize) -> Result<usize, String> {
    let (v, i) = a["ref"]
        .as_str()
        .and_then(|s| s.split_once('.'))
        .ok_or("Use controls for current refs")?;
    let i = i
        .parse::<usize>()
        .ok()
        .filter(|i| *i > 0 && *i <= len && v == version.to_string())
        .ok_or("Stale ref; use controls")?;
    Ok(i)
}
fn batch(a: &V, version: u64, len: usize) -> Result<V, String> {
    let steps = a["steps"]
        .as_array()
        .filter(|s| (1..=8).contains(&s.len()))
        .ok_or("Expected 1..8 steps")?;
    let mut checked = Vec::new();
    for step in steps {
        let op = step["op"].as_str().ok_or("Missing op")?;
        let mut item = json!({"op":op});
        match (step.get("label"), step.get("css"), step.get("ref")) {
            (Some(_), None, None) => item["label"] = V::String(snippet(step, "label")?),
            (None, Some(_), None) => item["css"] = V::String(snippet(step, "css")?),
            (None, None, Some(_)) => item["index"] = json!(ref_index(step, version, len)? - 1),
            _ => return Err("Use one ref, label or css per step".into()),
        }
        match op {
            "click" | "check" | "uncheck" | "focus" | "hover" | "submit" => {}
            "fill" | "press" => {
                let value = step["value"]
                    .as_str()
                    .filter(|v| v.len() <= 2048)
                    .ok_or("Missing or oversized value")?;
                if op == "press"
                    && !matches!(
                        value,
                        "Enter"
                            | "Space"
                            | "Escape"
                            | "ArrowUp"
                            | "ArrowDown"
                            | "ArrowLeft"
                            | "ArrowRight"
                            | "Home"
                            | "End"
                    )
                {
                    return Err("Unsupported key".into());
                }
                item["value"] = json!(value);
            }
            _ => return Err("Unsupported local action".into()),
        }
        checked.push(item)
    }
    Ok(json!({"op":"run","steps":checked}))
}
// A single splice, independent of the size of the unchanged prefix and suffix.
fn splice<T: PartialEq>(old: &[T], new: &[T]) -> (usize, usize, usize) {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[first..]
        .iter()
        .rev()
        .zip(new[first..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (first, old.len() - first - tail, new.len() - first - tail)
}
fn row(out: &mut String, line: &str) -> bool {
    if out.len() + line.len() + 1 > 2450 {
        return false;
    }
    out.push_str(line);
    out.push('\n');
    true
}
impl Session {
    pub(super) fn overview(&self, a: &V, start: usize, limit: usize) -> Result<String, String> {
        let filter = if a.get("q").is_some() {
            snippet(a, "q")?.to_lowercase()
        } else {
            String::new()
        };
        let mut out = format!(
            "v{} · {} text {} controls {} links\n",
            self.version,
            self.page.lines.len(),
            self.elements().len(),
            self.page.links.len()
        );
        let controls = self
            .elements()
            .iter()
            .enumerate()
            .map(|(i, v)| format!("{}.{} {}", self.version, i + 1, control(v)));
        let links = self.page.links.iter().enumerate().map(|(i, (url, label))| {
            let host = Url::parse(url)
                .ok()
                .and_then(|v| v.domain().map(str::to_owned))
                .unwrap_or_default();
            let hint = if label.is_empty() {
                clean(url, 100)
            } else if self.page.url.as_ref().and_then(Url::domain) == Some(&host) {
                short(label)
            } else {
                format!("{} @{host}", short(label))
            };
            format!("@{} {hint}", i + 1)
        });
        let mut count = 0;
        for (i, line) in controls.chain(links).enumerate().skip(start) {
            if !filter.is_empty() && !line.to_lowercase().contains(&filter) {
                continue;
            }
            if count == limit || !row(&mut out, &line) {
                out += &format!("next:{}", i + 1);
                break;
            }
            count += 1;
        }
        if count == 0 {
            out += "No matching actions"
        }
        Ok(out)
    }
    fn changes(
        &self,
        old: &[V],
        text: (usize, usize, usize),
        links: (usize, usize, usize),
    ) -> String {
        let mut out = format!("v{}\n", self.version);
        let mut changed = false;
        if old.len() != self.elements().len() {
            out += &format!("controls:{}\n", self.elements().len());
            changed = true;
        }
        for (i, v) in self.elements().iter().enumerate() {
            if old.get(i) == Some(v) {
                continue;
            }
            changed = true;
            if !row(
                &mut out,
                &format!("{}.{} {}", self.version, i + 1, control(v)),
            ) {
                out += &format!("controls from:{}\n", i + 1);
                break;
            }
        }
        for (kind, (first, removed, added)) in [("text", text), ("links", links)] {
            if removed + added == 0 {
                continue;
            }
            changed = true;
            out += &format!("{kind} at:{} -{removed} +{added}\n", first + 1);
            if kind == "text" {
                for (i, line) in self.page.lines.iter().enumerate().skip(first).take(added) {
                    if i - first >= 6 || !row(&mut out, &format!("{} {}", i + 1, line)) {
                        out += &format!("read from:{}\n", i + 1);
                        break;
                    }
                }
            }
        }
        if !changed {
            out += "unchanged"
        }
        out
    }
    fn extracted(&self, start: usize, count: usize) -> Result<String, String> {
        let data = &self.page.live.as_ref().ok_or("Static page")?.snapshot.extra["extracted"];
        let rows = data["rows"].as_array().ok_or("No result")?;
        let total = data["total"].as_u64().ok_or("No count")?;
        let mut out = format!("v{} · {total} matches\n", self.version);
        let mut next = start;
        for v in rows.iter().take(count) {
            let tag = clean(v[0].as_str().unwrap_or_default(), 22);
            let text = clean(v[1].as_str().unwrap_or_default(), 320);
            if !row(&mut out, &format!("{} {tag} {text}", next + 1)) {
                break;
            }
            next += 1;
        }
        if (next as u64) < total {
            out += &format!("next:{}", next + 1)
        }
        Ok(out)
    }
    fn text_found(&self, q: &str) -> bool {
        self.page.lines.iter().any(|s| s.to_lowercase().contains(q))
    }
    pub(super) fn perform(
        &mut self,
        name: &str,
        a: &V,
        start: usize,
        count: usize,
    ) -> Result<String, String> {
        let url = self.page.url.clone().ok_or("Open a page first")?;
        let mut until = None;
        let mut duration = Duration::ZERO;
        let cmd = match name {
            "query" => json!({"op":"query","css":snippet(a,"css")?,"from":start,"limit":count}),
            "run" => batch(a, self.version, self.elements().len())?,
            "wait" => {
                if a.get("until").is_some() {
                    let q = snippet(a, "until")?.to_lowercase();
                    if self.text_found(&q) {
                        return Ok(format!("v{} matched", self.version));
                    }
                    until = Some(q);
                }
                duration = Duration::from_millis(match a.get("ms") {
                    None if until.is_some() => 2000,
                    None => 200,
                    Some(v) => v
                        .as_u64()
                        .filter(|&ms| ms <= 2000)
                        .ok_or("Invalid duration")?,
                });
                json!({"op":"timer"})
            }
            _ => {
                let i = ref_index(a, self.version, self.elements().len())?;
                let value = if name == "fill" {
                    a["value"]
                        .as_str()
                        .filter(|s| s.len() <= 2048)
                        .ok_or("Expected value <=2048 bytes")?
                } else {
                    ""
                };
                json!({"op":name,"index":i-1,"value":value})
            }
        };
        let vm = self.page.live.as_mut().ok_or("Static page")?;
        let title = vm.snapshot.title.clone();
        let old = vm.snapshot.extra["controls"].take();
        self.version += 1;
        self.page.proposal = None;
        let mut original = None;
        let deadline = Instant::now() + duration;
        loop {
            let vm = self.page.live.as_mut().ok_or("Static page")?;
            if name == "wait" {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let delay = if until.is_some() {
                    Duration::from_millis(
                        vm.snapshot.extra["wait"]
                            .as_u64()
                            .unwrap_or(2000)
                            .clamp(16, 2000),
                    )
                    .min(remaining)
                } else {
                    remaining
                };
                std::thread::sleep(delay);
            }
            let Some(changed) = vm.action(cmd.clone(), || false) else {
                self.page.live = None;
                return Err("DOM expired; reopen page".into());
            };
            let proposal = vm.snapshot.extra["proposal"].take();
            let failure = vm.snapshot.extra["failure"]
                .as_str()
                .map(|s| clean(s, 100))
                .unwrap_or_default();
            if changed {
                let d = Document::filtered(&vm.snapshot.html, &url);
                if original.is_none() {
                    original = Some((
                        std::mem::take(&mut self.page.lines),
                        std::mem::take(&mut self.page.links),
                    ))
                }
                self.snapshot(&url, d);
            }
            if !failure.is_empty() {
                return Err(format!(
                    "{failure} (v{}; earlier edits may remain)",
                    self.version
                ));
            }
            if !proposal.is_null() {
                let p = self.prepare(&url, &proposal)?;
                let summary = p.summary.clone();
                self.page.proposal = Some(p);
                return Ok(summary);
            }
            if until.as_ref().is_none_or(|q| self.text_found(q)) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!("v{} text not found before timeout", self.version));
            }
        }
        if name == "query" {
            return self.extracted(start, count);
        }
        let (text, links) = original
            .map(|(l, u)| (splice(&l, &self.page.lines), splice(&u, &self.page.links)))
            .unwrap_or_default();
        let mut out = self.changes(old.as_array().map_or(&[], Vec::as_slice), text, links);
        if let Some(vm) = &self.page.live
            && vm.snapshot.title != title
        {
            out = out.trim_end_matches("unchanged").to_owned();
            out += &format!("title:{}\n", short(&vm.snapshot.title));
        }
        if until.is_some() {
            out += "\nmatched"
        }
        Ok(out)
    }
}
#[test]
fn delta_ranges_and_untrusted_steps() {
    let batch = |v: &V| batch(v, 2, 3);
    assert!(batch(&json!({"steps":[{"op":"check","ref":"1.1"}]})).is_err());
    assert_eq!(
        batch(&json!({"steps":[{"op":"click","ref":"2.3"}]})).unwrap()["steps"][0]["index"],
        2
    );
    assert_eq!(splice(&[1, 2, 3], &[1, 2, 4, 3]), (2, 0, 1));
    assert_eq!(splice(&[1, 2], &[2]), (0, 1, 0));
    assert_eq!(splice(&[1], &[1]), (1, 0, 0));
    for step in [
        json!({"op":"send","label":"x"}),
        json!({"op":"click","css":"#x","label":"x"}),
        json!({"op":"fill","label":"x"}),
    ] {
        assert!(batch(&json!({"steps":[step]})).is_err());
    }
    let v = batch(&json!({"steps":[{"op":"fill","label":"x","value":"ok","index":33}]})).unwrap();
    assert!(v["steps"][0]["index"].is_null());
}
