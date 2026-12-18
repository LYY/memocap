use crate::activity::{ActivityDetail, ActivityEvent};

const REDACTED: &str = "[redacted]";
const SENSITIVE_SEGMENTS: &[&str] = &[
    "passphrase",
    "password",
    "passwd",
    "apikey",
    "secret",
    "token",
    "pwd",
];
const SENSITIVE_PAIRS: &[(&str, &str)] = &[("api", "key"), ("secret", "key"), ("private", "key")];

pub(crate) fn contains(text: &str) -> bool {
    !intervals(text).is_empty()
}

pub fn mask(text: &str) -> String {
    let ranges = intervals(text);
    if ranges.is_empty() {
        return text.to_string();
    }
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    for (start, end) in ranges {
        output.push_str(&text[cursor..start]);
        output.push_str(REDACTED);
        cursor = end;
    }
    output.push_str(&text[cursor..]);
    output
}

pub(crate) fn redact_query_terms(event: &mut ActivityEvent) {
    if let ActivityDetail::Recall(recall) = &mut event.detail {
        if contains(&recall.query_terms.join(" ")) {
            recall.query_terms.clear();
        }
    }
}

pub(crate) fn redact_event(event: &mut ActivityEvent) {
    redact_query_terms(event);
    let context = &mut event.context;
    context.actor = mask(&context.actor);
    if let Some(session) = &mut context.session_id {
        *session = mask(session);
    }
    if let Some(message) = &mut context.message_id {
        *message = mask(message);
    }
    if let Some(receipt) = &mut event.receipt {
        if let Some(code) = &mut receipt.error_code {
            *code = mask(code);
        }
    }
    if let ActivityDetail::CaptureReview(review) = &mut event.detail {
        review.reason = mask(&review.reason);
    }
}

fn intervals(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    private_key_ranges(bytes, &mut ranges);
    bearer_ranges(bytes, &mut ranges);
    assignment_ranges(bytes, &mut ranges);
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

fn private_key_ranges(bytes: &[u8], ranges: &mut Vec<(usize, usize)>) {
    let mut cursor = 0;
    while let Some(offset) = find(bytes, cursor, b"-----BEGIN ") {
        let line_end = bytes[offset..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |position| offset + position);
        if find(&bytes[..line_end], offset + 11, b"PRIVATE KEY-----").is_some() {
            let end = find(bytes, line_end, b"-----END ")
                .and_then(|start| {
                    find(&bytes[start..], 9, b"PRIVATE KEY-----")
                        .map(|position| start + 9 + position + b"PRIVATE KEY-----".len())
                })
                .unwrap_or(bytes.len());
            ranges.push((offset, end));
            cursor = end;
        } else {
            cursor = offset + 11;
        }
    }
}

fn bearer_ranges(bytes: &[u8], ranges: &mut Vec<(usize, usize)>) {
    let needle = b"bearer";
    let mut cursor = 0;
    while cursor + needle.len() <= bytes.len() {
        let Some(offset) = find_case_insensitive(&bytes[cursor..], needle) else {
            return;
        };
        let start = cursor + offset;
        cursor = start + needle.len();
        if start > 0 && is_word(bytes[start - 1]) {
            continue;
        }
        let mut position = start + needle.len();
        if position >= bytes.len() || !bytes[position].is_ascii_whitespace() {
            continue;
        }
        while position < bytes.len() && bytes[position].is_ascii_whitespace() {
            position += 1;
        }
        let token_start = position;
        while position < bytes.len() && is_token(bytes[position]) {
            position += 1;
        }
        let token = &bytes[token_start..position];
        let lower = String::from_utf8_lossy(token).to_ascii_lowercase();
        let prose = matches!(
            lower.as_str(),
            "of" | "the"
                | "and"
                | "for"
                | "with"
                | "from"
                | "token"
                | "tokens"
                | "auth"
                | "header"
                | "headers"
                | "scheme"
                | "format"
                | "prefix"
        );
        if token.len() >= 4 && !prose {
            ranges.push((start, position));
        }
    }
}

fn assignment_ranges(bytes: &[u8], ranges: &mut Vec<(usize, usize)>) {
    for start in 0..bytes.len() {
        if !bytes[start].is_ascii_alphabetic() {
            continue;
        }
        if start > 0 && is_word(bytes[start - 1]) {
            continue;
        }
        let mut key_end = start;
        while key_end < bytes.len() && is_key_char(bytes[key_end]) {
            key_end += 1;
        }
        if !is_sensitive_key(&bytes[start..key_end]) {
            continue;
        }
        if let Some(end) = assigned_value_end(bytes, key_end) {
            ranges.push((start, end));
        }
    }
}

fn is_sensitive_key(token: &[u8]) -> bool {
    let mut segments: Vec<String> = Vec::new();
    let mut current = String::new();
    for (index, byte) in token.iter().copied().enumerate() {
        if matches!(byte, b'_' | b'-' | b'.') {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
            continue;
        }
        let previous = index > 0 && is_uppercase_boundary(token, index);
        if byte.is_ascii_uppercase() && previous && !current.is_empty() {
            segments.push(std::mem::take(&mut current));
        }
        current.push((byte as char).to_ascii_lowercase());
    }
    if !current.is_empty() {
        segments.push(current);
    }
    let Some(last) = segments.last().map(String::as_str) else {
        return false;
    };
    if SENSITIVE_SEGMENTS.contains(&last) {
        return true;
    }
    let Some(pair) = segments.len().checked_sub(2).and_then(|index| {
        Some((
            segments.get(index)?.as_str(),
            segments.get(index + 1)?.as_str(),
        ))
    }) else {
        return false;
    };
    SENSITIVE_PAIRS.contains(&pair)
}

fn is_uppercase_boundary(token: &[u8], index: usize) -> bool {
    if token[index - 1].is_ascii_lowercase() {
        return true;
    }
    token[index - 1].is_ascii_uppercase()
        && token.get(index + 1).is_some_and(u8::is_ascii_lowercase)
}

fn is_key_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')
}

fn assigned_value_end(bytes: &[u8], key_end: usize) -> Option<usize> {
    let mut position = key_end;
    while position < bytes.len() && bytes[position].is_ascii_whitespace() {
        position += 1;
    }
    if position < bytes.len() && matches!(bytes[position], b'"' | b'\'') {
        position += 1;
        while position < bytes.len() && bytes[position].is_ascii_whitespace() {
            position += 1;
        }
    }
    if position >= bytes.len() || !matches!(bytes[position], b'=' | b':') {
        return None;
    }
    position += 1;
    if position < bytes.len() && bytes[position] == b'=' {
        position += 1;
    }
    while position < bytes.len() && bytes[position].is_ascii_whitespace() {
        position += 1;
    }
    if position >= bytes.len() || bytes[position] == b'\n' || bytes[position] == b'\r' {
        return None;
    }
    let quote = if matches!(bytes[position], b'"' | b'\'') {
        let quote = bytes[position];
        position += 1;
        if position >= bytes.len() {
            return None;
        }
        Some(quote)
    } else {
        None
    };
    if quote.is_none() && matches!(bytes[position], b'"' | b'\'') {
        return None;
    }
    let value_start = position;
    if let Some(quote) = quote {
        while position < bytes.len() && bytes[position] != quote && bytes[position] != b'\n' {
            position += 1;
        }
        if position == value_start {
            return None;
        }
        if position < bytes.len() && bytes[position] == quote {
            position += 1;
        }
    } else {
        while position < bytes.len() && !bytes[position].is_ascii_whitespace() {
            position += 1;
        }
    }
    Some(position)
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_token(byte: u8) -> bool {
    !byte.is_ascii_whitespace() && !matches!(byte, b'"' | b'\'' | b',' | b';' | b')' | b']')
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= bytes.len() || needle.is_empty() {
        return None;
    }
    bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| from + position)
}

fn find_case_insensitive(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}
