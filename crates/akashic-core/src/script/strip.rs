//! Removes Lua comments, lexically, for the view an AI reads.

/// Removes `--` line comments and `--[[ ]]` / `--[=[ ]=]` long comments, keeping strings
/// intact. Trims trailing whitespace on every line, drops lines that held only a comment, and
/// keeps lines that were blank.
pub fn strip_comments(source: &str) -> String {
    let b = source.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    // The output line being built, and whether it held anything but whitespace before stripping.
    let mut line: Vec<u8> = Vec::new();
    let mut had_text = false;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => {
                finish_line(&mut out, &mut line, had_text, true);
                had_text = false;
                i += 1;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                had_text = true;
                i += 2;
                if let Some(level) = long_open(b, i) {
                    i = long_close(b, i + level + 2, level);
                } else {
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                }
            }
            q @ (b'"' | b'\'') => {
                had_text = true;
                let start = i;
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                line.extend_from_slice(&b[start..i]);
            }
            b'[' if long_open(b, i).is_some() => {
                had_text = true;
                let level = long_open(b, i).expect("checked");
                let end = long_close(b, i + level + 2, level);
                line.extend_from_slice(&b[i..end]);
                i = end;
            }
            c => {
                had_text |= !c.is_ascii_whitespace();
                line.push(c);
                i += 1;
            }
        }
    }
    finish_line(&mut out, &mut line, had_text, false);
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// The level of a long bracket `[`, `=`*level, `[` starting at `i`.
fn long_open(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let level = b[i + 1..].iter().take_while(|&&c| c == b'=').count();
    (b.get(i + 1 + level) == Some(&b'[')).then_some(level)
}

/// The index just past the `]`, `=`*level, `]` that closes a long bracket, searching from `i`.
fn long_close(b: &[u8], i: usize, level: usize) -> usize {
    let mut j = i;
    while j < b.len() {
        if b[j] == b']' {
            let eq = b[j + 1..].iter().take_while(|&&c| c == b'=').count();
            if eq == level && b.get(j + 1 + level) == Some(&b']') {
                return j + level + 2;
            }
        }
        j += 1;
    }
    b.len()
}

fn finish_line(out: &mut Vec<u8>, line: &mut Vec<u8>, had_text: bool, newline: bool) {
    while line.last().is_some_and(|c| c.is_ascii_whitespace()) {
        line.pop();
    }
    if line.is_empty() && (had_text || !newline) {
        return;
    }
    out.append(line);
    if newline {
        out.push(b'\n');
    }
}

#[cfg(test)]
mod tests {
    use super::strip_comments;

    #[test]
    fn removes_line_comments() {
        assert_eq!(
            strip_comments("local x = 1 -- note\nreturn x\n"),
            "local x = 1\nreturn x\n"
        );
    }

    #[test]
    fn drops_comment_only_lines() {
        assert_eq!(strip_comments("-- header\nreturn {}\n"), "return {}\n");
    }

    #[test]
    fn removes_block_comments() {
        assert_eq!(strip_comments("a --[[ x\n y ]] b\n"), "a  b\n");
    }

    #[test]
    fn removes_leveled_block_comments() {
        assert_eq!(
            strip_comments("--[==[ ]] still ]==]\nreturn 1\n"),
            "return 1\n"
        );
    }

    #[test]
    fn bracket_without_long_open_is_line_comment() {
        assert_eq!(strip_comments("x --[ y\nz\n"), "x\nz\n");
    }

    #[test]
    fn keeps_dashes_in_strings() {
        assert_eq!(
            strip_comments("local s = \"a -- b\" -- c\n"),
            "local s = \"a -- b\"\n"
        );
    }

    #[test]
    fn keeps_escaped_quotes() {
        let src = "local s = 'it\\'s -- x'\n";
        assert_eq!(strip_comments(src), src);
    }

    #[test]
    fn keeps_long_strings() {
        let src = "local s = [==[ ]] -- ]==]\n";
        assert_eq!(strip_comments(src), src);
    }

    #[test]
    fn keeps_blank_lines() {
        assert_eq!(strip_comments("a\n\nb\n"), "a\n\nb\n");
    }

    #[test]
    fn comment_at_end_of_input() {
        assert_eq!(strip_comments("return 1 -- end"), "return 1");
    }
}
