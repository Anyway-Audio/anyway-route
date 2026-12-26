// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What scripts/page.sh does to the routing page's files beside building them: a module without its
//! comments ([`without_comments`]), a third of what page.mjs weighs gzipped, and gzip copies
//! (`main.rs`).

/// The words after which a `/` begins a regular expression, not a division.
const BEFORE_REGEX: [&str; 14] = [
    "return",
    "typeof",
    "case",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "else",
    "do",
    "await",
    "yield",
    "instanceof",
];

/// The code of a JavaScript module as it is, without its comments, the space before them and the
/// lines that are blank then. The comment lines it begins with stay (the licence), and one says where
/// the others are.
pub fn without_comments(source: &str) -> String {
    let head = source.lines().take_while(|l| l.starts_with("// ")).count();
    let mut out = String::with_capacity(source.len());
    for line in source.lines().take(head) {
        out.push_str(line);
        out.push('\n');
    }
    if head > 0 {
        out.push_str("// Its comments are in the source: page/page.mjs.\n");
    }
    let at: usize = source.split_inclusive('\n').take(head).map(str::len).sum();
    let mut code = Code {
        out,
        line: 0,
        templates: Vec::new(),
    };
    code.line = code.out.len();
    code.take(&source[at..]);
    code.end_line();
    code.out
}

struct Code {
    out: String,
    /// Where the line under way begins, or the code after a template literal that ends on it.
    line: usize,
    /// For each `${` that is open, the braces open in it.
    templates: Vec<usize>,
}

impl Code {
    fn take(&mut self, source: &str) {
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            let used = match c {
                '\n' => {
                    self.end_line();
                    1
                }
                '/' if rest.starts_with("//") => {
                    self.trim();
                    rest.find('\n').unwrap_or(rest.len())
                }
                '/' if rest.starts_with("/*") => {
                    let end = rest.find("*/").map_or(rest.len(), |n| n + 2);
                    let lines = rest[..end].contains('\n');
                    // Two words stay two, and an end of a line in it is one still.
                    if lines && !self.is_blank() {
                        self.end_line();
                    } else if !self.is_blank() && !self.out.ends_with(' ') {
                        self.out.push(' ');
                    }
                    end
                }
                '"' | '\'' => self.copy(rest, quoted(rest, c)),
                '/' if self.may_be_regex() => self.copy(rest, regex(rest)),
                '`' => self.template(rest, 1),
                '{' => {
                    if let Some(n) = self.templates.last_mut() {
                        *n += 1;
                    }
                    self.copy(rest, 1)
                }
                '}' if self.templates.last() == Some(&0) => {
                    self.templates.pop();
                    self.template(rest, 1)
                }
                '}' => {
                    if let Some(n) = self.templates.last_mut() {
                        *n -= 1;
                    }
                    self.copy(rest, 1)
                }
                _ => self.copy(rest, c.len_utf8()),
            };
            rest = &rest[used..];
        }
    }

    fn copy(&mut self, rest: &str, used: usize) -> usize {
        self.out.push_str(&rest[..used]);
        used
    }

    /// The text of a template literal from `from` on, to its end or its next `${`.
    fn template(&mut self, rest: &str, from: usize) -> usize {
        let b = rest.as_bytes();
        let mut n = from;
        while n < b.len() {
            match b[n] {
                b'\\' => n += 2,
                b'`' => {
                    n += 1;
                    break;
                }
                b'$' if b.get(n + 1) == Some(&b'{') => {
                    self.templates.push(0);
                    n += 2;
                    break;
                }
                _ => n += 1,
            }
        }
        let n = n.min(b.len());
        self.copy(rest, n);
        if rest[..n].contains('\n') {
            // What stands before is the literal's own.
            self.line = self.out.len();
        }
        n
    }

    fn is_blank(&self) -> bool {
        self.begins_line() && self.out[self.line..].trim().is_empty()
    }

    fn begins_line(&self) -> bool {
        self.line == 0 || self.out[..self.line].ends_with('\n')
    }

    fn trim(&mut self) {
        let kept = self.out[self.line..].trim_end().len();
        self.out.truncate(self.line + kept);
    }

    fn end_line(&mut self) {
        self.trim();
        if self.out.len() > self.line || !self.begins_line() {
            self.out.push('\n');
        }
        self.line = self.out.len();
    }

    /// By what stands before: a value is divided, anything else is followed by a regular expression.
    fn may_be_regex(&self) -> bool {
        let before = self.out.trim_end();
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let word = before.rsplit(|c| !is_word(c)).next().unwrap_or("");
        match before.chars().next_back() {
            None => true,
            Some(c) if is_word(c) => BEFORE_REGEX.contains(&word),
            Some(c) => !matches!(c, ')' | ']' | '}' | '"' | '\'' | '`' | '.'),
        }
    }
}

fn quoted(rest: &str, quote: char) -> usize {
    let b = rest.as_bytes();
    let mut n = 1;
    while n < b.len() && b[n] != quote as u8 {
        n += if b[n] == b'\\' { 2 } else { 1 };
    }
    (n + 1).min(b.len())
}

fn regex(rest: &str) -> usize {
    let b = rest.as_bytes();
    let (mut n, mut class) = (1, false);
    while n < b.len() && b[n] != b'\n' && (class || b[n] != b'/') {
        match b[n] {
            b'\\' => n += 1,
            b'[' => class = true,
            b']' => class = false,
            _ => {}
        }
        n += 1;
    }
    (n + 1).min(b.len())
}

#[cfg(test)]
mod tests {
    use super::without_comments;

    #[test]
    fn comments_go_and_the_code_stays_as_it_is() {
        for (source, want) in [
            ("a(); // b\n", "a();\n"),
            ("  // b\na();\n", "a();\n"),
            (
                "/** b\n * c */\nexport const a = 1;\n",
                "export const a = 1;\n",
            ),
            ("a /* b */ c\n", "a  c\n"),
            ("return /* b\n */ c\n", "return\n c\n"),
            ("a();\n\n\nb();\n", "a();\nb();\n"),
            (
                "const u = \"http://a\"; // b\n",
                "const u = \"http://a\";\n",
            ),
            ("const q = '\\'//'; // b\n", "const q = '\\'//';\n"),
            (
                "s.replace(/\\/$/, \"\") // b\n",
                "s.replace(/\\/$/, \"\")\n",
            ),
            ("s.split(/[/'\"]/) // b\n", "s.split(/[/'\"]/)\n"),
            ("return /'/.test(a); // b\n", "return /'/.test(a);\n"),
            ("a / b; // '\nc / d;\n", "a / b;\nc / d;\n"),
            ("(a) / 2 // '\n", "(a) / 2\n"),
            ("`ws://${a /* b */}//` // c\n", "`ws://${a }//`\n"),
            ("`a  \n\n  // b\n` // c\n", "`a  \n\n  // b\n`\n"),
            (
                "`${{ a: `//${b}` }}//`; // c\n",
                "`${{ a: `//${b}` }}//`;\n",
            ),
            ("`\\`//` // c\n", "`\\`//`\n"),
            ("a", "a\n"),
        ] {
            assert_eq!(without_comments(source), want, "{source:?}");
        }
    }

    #[test]
    fn the_licence_stays_and_says_where_the_comments_are() {
        let got = without_comments("// SPDX\n// Copyright\n\n// The page.\na();\n");
        let want =
            "// SPDX\n// Copyright\n// Its comments are in the source: page/page.mjs.\na();\n";
        assert_eq!(got, want);
    }

    /// The page itself: nothing is left to take out, and every line that is left is one of its own.
    #[test]
    fn the_routing_page_without_its_comments() {
        let source = include_str!("../../../page/page.mjs");
        let got = without_comments(source);
        assert_eq!(
            without_comments(&got).len(),
            got.len() + "// Its comments are in the source: page/page.mjs.\n".len()
        );
        let mut lines = source.lines().map(str::trim_end);
        for line in got.lines().filter(|l| !l.starts_with("// Its comments")) {
            assert!(
                lines.any(|l| l == line
                    || l.starts_with(line) && l[line.len()..].trim_start().starts_with("//")),
                "{line}"
            );
        }
        assert!(got.len() * 10 < source.len() * 9);
    }
}
