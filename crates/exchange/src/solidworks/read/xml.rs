//! Small, bounded XML subset for the SOLIDWORKS indexes. No DTD or external entities

use crate::Refusal;
use eyre::{OptionExt, Result, bail, ensure};
use feruscad_kernel::check_budget;
use std::collections::BTreeMap;

pub(super) struct Element<'a> {
    pub tag: &'a str,
    pub parent: Option<usize>,
    pub text: String,
    attrs: BTreeMap<&'a str, String>,
}

impl Element<'_> {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    pub fn require(&self, key: &str) -> Result<&str> {
        self.get(key)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| eyre::eyre!("missing {} {key}", self.tag))
    }

    pub fn flag(&self, key: &str) -> Result<bool> {
        match self.get(key) {
            Some("YES") => Ok(true),
            Some("NO") | None => Ok(false),
            _ => bail!("unknown {key} flag"),
        }
    }
}

fn unescape(mut text: &str) -> Result<String> {
    let mut result = String::new();
    while let Some((prefix, rest)) = text.split_once('&') {
        result.push_str(prefix);
        let (code, tail) = rest.split_once(';').ok_or_eyre("unfinished XML escape")?;
        result.push(match code {
            "amp" => '&',
            "quot" => '"',
            "lt" => '<',
            "gt" => '>',
            "apos" => '\'',
            _ => {
                let digits = code.strip_prefix('#').ok_or_eyre("unknown XML escape")?;
                let n = if let Some(hex) = digits.strip_prefix('x') {
                    u32::from_str_radix(hex, 16)?
                } else {
                    digits.parse()?
                };
                char::from_u32(n).ok_or_eyre("invalid XML character")?
            }
        });
        text = tail;
    }
    result.push_str(text);
    Ok(result)
}

fn name<'a>(s: &mut &'a str) -> Result<&'a str> {
    let n = s
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(b))
        .count();
    ensure!((1..=128).contains(&n), "invalid XML name");
    let key = &s[..n];
    *s = &s[n..];
    Ok(key)
}

pub(super) fn parse<'a>(bytes: &'a [u8], root: &str) -> Result<Vec<Element<'a>>> {
    ensure!(bytes.len() <= 16 << 20, Refusal::LimitExceeded);
    let bytes = bytes.strip_prefix(&[0x86]).unwrap_or(bytes);
    let mut s = std::str::from_utf8(bytes)?
        .trim_start_matches('\u{feff}')
        .trim();
    if s.starts_with("<?xml ") {
        s = s
            .split_once("?>")
            .ok_or_eyre("bad XML declaration")?
            .1
            .trim_start();
    }
    let mut nodes: Vec<Element<'_>> = Vec::new();
    let mut attributes = 0;
    let mut stack: Vec<usize> = Vec::new();
    while !s.is_empty() {
        check_budget()?;
        let (text, rest) = s.split_once('<').ok_or_eyre("trailing XML content")?;
        if !text.trim().is_empty() {
            let i = *stack.last().ok_or_eyre("text outside root")?;
            nodes[i].text.push_str(&unescape(text.trim())?);
        }
        if let Some(comment) = rest.strip_prefix("!--") {
            let (body, tail) = comment
                .split_once("-->")
                .ok_or_eyre("unfinished XML comment")?;
            ensure!(
                !body.contains("--") && !body.ends_with('-'),
                "invalid XML comment"
            );
            s = tail;
            continue;
        }
        if let Some(close) = rest.strip_prefix('/') {
            let (tag, tail) = close.split_once('>').ok_or_eyre("unfinished XML close")?;
            let i = stack.pop().ok_or_eyre("unmatched XML close")?;
            ensure!(nodes[i].tag == tag.trim_end(), "mismatched XML close");
            s = tail;
            continue;
        }
        s = rest;
        let tag = name(&mut s)?;
        ensure!(
            !stack.is_empty() || (nodes.is_empty() && tag == root),
            "unexpected XML root"
        );
        ensure!(
            nodes.len() < 65536 && stack.len() < 64,
            Refusal::LimitExceeded
        );
        let mut attrs = BTreeMap::new();
        loop {
            let before = s.len();
            s = s.trim_start();
            if s.starts_with(['>', '/']) {
                break;
            }
            ensure!(
                s.len() < before && attrs.len() < 96,
                "invalid XML attribute"
            );
            let key = name(&mut s)?;
            attributes += 1;
            ensure!(attributes <= 262144, Refusal::LimitExceeded);
            s = s
                .trim_start()
                .strip_prefix('=')
                .ok_or_eyre("bad XML attribute")?
                .trim_start();
            let quote = s
                .chars()
                .next()
                .filter(|c| matches!(c, '\'' | '"'))
                .ok_or_eyre("unquoted attribute")?;
            let (value, tail) = s[1..]
                .split_once(quote)
                .ok_or_eyre("unfinished attribute")?;
            ensure!(
                !value.contains('<') && attrs.insert(key, unescape(value)?).is_none(),
                "invalid or repeated attribute"
            );
            s = tail;
        }
        nodes.push(Element {
            tag,
            parent: stack.last().copied(),
            attrs,
            text: String::new(),
        });
        if let Some(tail) = s.strip_prefix("/>") {
            s = tail;
        } else {
            s = s.strip_prefix('>').ok_or_eyre("unfinished XML element")?;
            stack.push(nodes.len() - 1);
        }
    }
    ensure!(!nodes.is_empty() && stack.is_empty(), "incomplete XML");
    Ok(nodes)
}
