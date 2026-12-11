use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSegment {
    pub text: String,
    pub color: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedMcText {
    pub plain: String,
    pub segments: Vec<ChatSegment>,
}

fn color_for_code(c: char) -> Option<&'static str> {
    match c.to_ascii_lowercase() {
        '0' => Some("#475569"),
        '1' => Some("#3b82f6"),
        '2' => Some("#22c55e"),
        '3' => Some("#06b6d4"),
        '4' => Some("#ef4444"),
        '5' => Some("#a855f7"),
        '6' => Some("#f59e0b"),
        '7' => Some("#cbd5e1"),
        '8' => Some("#94a3b8"),
        '9' => Some("#60a5fa"),
        'a' => Some("#4ade80"),
        'b' => Some("#22d3ee"),
        'c' => Some("#f87171"),
        'd' => Some("#f472b6"),
        'e' => Some("#facc15"),
        'f' => Some("#f8fafc"),
        'g' => Some("#fde047"),
        _ => None,
    }
}

fn named_color(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "black" => Some("#475569"),
        "dark_blue" => Some("#3b82f6"),
        "dark_green" => Some("#22c55e"),
        "dark_aqua" => Some("#06b6d4"),
        "dark_red" => Some("#ef4444"),
        "dark_purple" => Some("#a855f7"),
        "gold" => Some("#f59e0b"),
        "gray" => Some("#cbd5e1"),
        "dark_gray" => Some("#94a3b8"),
        "blue" => Some("#60a5fa"),
        "green" => Some("#4ade80"),
        "aqua" => Some("#22d3ee"),
        "red" => Some("#f87171"),
        "light_purple" => Some("#f472b6"),
        "yellow" => Some("#facc15"),
        "white" => Some("#f8fafc"),
        _ => None,
    }
}

pub fn clean_pua(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            let cp = ch as u32;
            !((0xE000..=0xF8FF).contains(&cp) || (0xF0000..=0xFFFFD).contains(&cp))
        })
        .collect()
}

pub fn parse_mc_text(raw: &str, params: &[String]) -> ParsedMcText {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(arr) = val.get("rawtext").and_then(|v| v.as_array()) {
                let mut all_segs = Vec::new();
                let mut plain = String::new();
                for item in arr {
                    let t = item.get("text").and_then(|v| v.as_str()).unwrap_or("");
                    let col_override = item
                        .get("color")
                        .and_then(|v| v.as_str())
                        .and_then(|c| named_color(c).map(String::from).or_else(|| if c.starts_with('#') { Some(c.to_string()) } else { None }));
                    let sub = parse_legacy_codes(t, col_override.as_deref());
                    plain.push_str(&sub.plain);
                    all_segs.extend(sub.segments);
                }
                return ParsedMcText { plain, segments: all_segs };
            }
        }
    }

    let expanded = if raw == "chat.type.text" && params.len() >= 2 {
        format!("<{}> {}", params[0], params[1])
    } else if !params.is_empty() && raw.contains("%s") {
        let mut s = raw.to_string();
        for p in params {
            if let Some(pos) = s.find("%s") {
                s.replace_range(pos..pos + 2, p);
            }
        }
        s
    } else {
        raw.to_string()
    };

    parse_legacy_codes(&expanded, None)
}

fn parse_legacy_codes(raw: &str, default_color: Option<&str>) -> ParsedMcText {
    let cleaned = clean_pua(raw);
    let mut segments: Vec<ChatSegment> = Vec::new();
    let mut plain = String::new();
    let mut cur_color = default_color.unwrap_or("#f8fafc").to_string();
    let mut bold = false;
    let mut italic = false;
    let mut buf = String::new();

    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '§' && i + 1 < chars.len() {
            if !buf.is_empty() {
                plain.push_str(&buf);
                segments.push(ChatSegment {
                    text: std::mem::take(&mut buf),
                    color: cur_color.clone(),
                    bold,
                    italic,
                });
            }
            let code = chars[i + 1].to_ascii_lowercase();
            if let Some(c) = color_for_code(code) {
                cur_color = c.to_string();
            } else if code == 'l' {
                bold = true;
            } else if code == 'o' {
                italic = true;
            } else if code == 'r' {
                cur_color = default_color.unwrap_or("#f8fafc").to_string();
                bold = false;
                italic = false;
            }
            i += 2;
            continue;
        }
        buf.push(chars[i]);
        i += 1;
    }

    if !buf.is_empty() {
        plain.push_str(&buf);
        segments.push(ChatSegment {
            text: buf,
            color: cur_color,
            bold,
            italic,
        });
    }

    ParsedMcText { plain, segments }
}

pub fn parse_money_token(text: &str) -> Option<i64> {
    let clean = parse_mc_text(text, &[]).plain;
    let bytes = clean.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'$' {
            let mut j = i + 1;
            // Skip spaces after `$` (e.g. DonutSMP `/bal` returns `"You have $ 128,166"`)
            while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                j += 1;
            }
            let mut num_s = String::new();
            while j < bytes.len() {
                let c = bytes[j] as char;
                if c.is_ascii_digit() || c == '.' || c == ',' {
                    if c != ',' { num_s.push(c); }
                    j += 1;
                } else {
                    break;
                }
            }
            if num_s.is_empty() { continue; }
            let mut mult = 1.0f64;
            if j < bytes.len() {
                match (bytes[j] as char).to_ascii_lowercase() {
                    'k' => mult = 1e3,
                    'm' => mult = 1e6,
                    'b' => mult = 1e9,
                    't' => mult = 1e12,
                    _ => {}
                }
            }
            if let Ok(v) = num_s.parse::<f64>() {
                return Some((v * mult).round() as i64);
            }
        }
    }
    None
}
