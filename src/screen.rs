// SPDX-License-Identifier: MIT
//! Coarse, parser-independent screen heuristics and ANSI stripping.

/// Removes ANSI CSI/OSC/Fe escape sequences from terminal output.
pub fn strip_ansi_sequences(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            // ESC
            if i + 1 >= bytes.len() {
                break;
            }
            match bytes[i + 1] {
                b'[' => {
                    i += 2;
                    while i < bytes.len() {
                        let b = bytes[i];
                        i += 1;
                        if (0x40..=0x7e).contains(&b) {
                            break;
                        }
                    }
                }
                b']' => {
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 2;
                }
            }
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn tail_lines(screen: &str) -> Vec<String> {
    let stripped = strip_ansi_sequences(screen);
    let mut lines: Vec<String> = stripped
        .split('\n')
        .map(|line| line.trim_end().to_string())
        .filter(|line| !line.trim().is_empty())
        .collect();
    if lines.len() > 18 {
        lines = lines.split_off(lines.len() - 18);
    }
    lines
}

fn is_selected_option(line: &str) -> bool {
    let t = line.trim_start();
    let t = t
        .strip_prefix('│')
        .or_else(|| t.strip_prefix('|'))
        .unwrap_or(t);
    let t = t.trim_start();
    let mut chars = t.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '❯' | '›' | '>' | '▶' | '➜') {
        return false;
    }
    let rest = chars.as_str().trim_start();
    let mut digits = 0usize;
    for c in rest.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if (c == '.' || c == ')') && digits > 0 {
            let after = rest[digits + 1..].trim_start();
            return !after.is_empty();
        } else {
            return false;
        }
    }
    false
}

fn is_option_line(line: &str) -> bool {
    let t = line.trim_start();
    let t = t
        .strip_prefix('│')
        .or_else(|| t.strip_prefix('|'))
        .unwrap_or(t);
    let t = t.trim_start();
    let t = t
        .strip_prefix(['❯', '›', '>', '▶', '➜', '●', '◉', '○'])
        .unwrap_or(t)
        .trim_start();
    let mut digits = 0usize;
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits += 1;
        } else if (c == '.' || c == ')') && digits > 0 {
            return !t[digits + 1..].trim().is_empty();
        } else {
            return false;
        }
    }
    false
}

fn is_checkbox_line(line: &str) -> bool {
    let t = line.trim_start();
    let t = t
        .strip_prefix('│')
        .or_else(|| t.strip_prefix('|'))
        .unwrap_or(t);
    let t = t.trim_start();
    let t = t.strip_prefix(['❯', '›', '>']).unwrap_or(t).trim_start();
    if let Some(rest) = t.strip_prefix('[') {
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            if matches!(c, ' ' | 'x' | 'X' | '✓') && chars.next() == Some(']') {
                return !chars.as_str().trim().is_empty();
            }
        }
    }
    for mark in ['☐', '☑', '☒', '◻', '◼'] {
        if let Some(rest) = t.strip_prefix(mark) {
            return !rest.trim().is_empty();
        }
    }
    false
}

fn has_hint(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("esc to cancel")
        || lower.contains("esc to go back")
        || lower.contains("enter to select")
        || lower.contains("enter to confirm")
        || lower.contains("enter to submit")
        || lower.contains("press enter")
        || line.contains("↑/↓")
        || lower.contains("(y/n)")
        || lower.contains("[y/n]")
        || lower.contains("(yes/no)")
        || lower.contains("[yes/no]")
        || lower.trim_end().ends_with("y/n?")
        || lower.trim_end().ends_with("y/n")
}

/// Plain-text last non-empty line of a tmux screen capture, with ANSI escape
/// sequences stripped, for compact session-list previews.
pub fn summarize_screen_tail(screen: &str) -> String {
    tail_lines(screen)
        .last()
        .map(|l| l.trim().to_string())
        .unwrap_or_default()
}

/// True when the bottom of the screen looks like an interactive menu or question.
pub fn looks_like_interactive_prompt(screen: &str) -> bool {
    let lines = tail_lines(screen);
    if lines.is_empty() {
        return false;
    }
    let selected = lines.iter().any(|l| is_selected_option(l));
    let options = lines.iter().filter(|l| is_option_line(l)).count();
    if selected && options >= 2 {
        return true;
    }
    if lines.iter().filter(|l| is_checkbox_line(l)).count() >= 2 {
        return true;
    }
    lines.iter().rev().take(3).any(|l| has_hint(l))
}
