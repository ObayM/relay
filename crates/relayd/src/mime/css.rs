use super::sanitize::{SanitizeCtx, resolve_url};

#[derive(Debug)]
enum Tok {
    Ws,
    Ident(String, String),
    Func(String, String),
    At(String),
    Str(String),
    Url(String),
    Punct(char),
    Other(String),
    Bad,
}

const ALLOWED_FUNCS: &[&str] = &[
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "calc",
    "min",
    "max",
    "clamp",
    "var",
    "env",
    "attr",
    "counter",
    "counters",
    "linear-gradient",
    "radial-gradient",
    "conic-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "-webkit-linear-gradient",
    "-webkit-radial-gradient",
    "translate",
    "translatex",
    "translatey",
    "translate3d",
    "scale",
    "scalex",
    "scaley",
    "rotate",
    "skew",
    "skewx",
    "skewy",
    "matrix",
    "cubic-bezier",
    "steps",
    "format",
    "local",
    "not",
    "is",
    "where",
    "nth-child",
    "nth-last-child",
    "nth-of-type",
    "nth-last-of-type",
    "lang",
    "dir",
    "selector",
];

const KEPT_AT_RULES: &[&str] = &["media", "supports", "keyframes", "-webkit-keyframes"];
const BAD_PROPS: &[&str] = &["behavior", "-ms-behavior", "-moz-binding", "binding"];
const MAX_NESTING: usize = 6;

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || !c.is_ascii()
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_nonprintable(c: char) -> bool {
    matches!(c, '\0'..='\x08' | '\x0b' | '\x0e'..='\x1f' | '\x7f')
}

struct Lexer {
    c: Vec<char>,
}

impl Lexer {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(k).copied()
    }

    fn valid_escape(&self, k: usize) -> bool {
        self.at(k) == Some('\\') && !matches!(self.at(k + 1), None | Some('\n' | '\r' | '\x0c'))
    }

    // k points at a backslash for which valid_escape holds
    fn escape(&self, k: usize) -> (char, usize) {
        let mut j = k + 1;
        let first = self.c[j];
        if !first.is_ascii_hexdigit() {
            return (first, j + 1);
        }
        let mut v = 0u32;
        let mut n = 0;
        while n < 6 {
            let Some(d) = self.at(j).and_then(|c| c.to_digit(16)) else {
                break;
            };
            v = v * 16 + d;
            j += 1;
            n += 1;
        }
        if self.at(j) == Some('\r') && self.at(j + 1) == Some('\n') {
            j += 2;
        } else if self.at(j).is_some_and(is_ws) {
            j += 1;
        }
        let ch = if v == 0 || v > 0x10FFFF || (0xD800..0xE000).contains(&v) {
            '\u{FFFD}'
        } else {
            char::from_u32(v).unwrap_or('\u{FFFD}')
        };
        (ch, j)
    }

    fn would_start_ident(&self, k: usize) -> bool {
        match self.at(k) {
            Some('-') => match self.at(k + 1) {
                Some(c) if is_name_start(c) || c == '-' => true,
                _ => self.valid_escape(k + 1),
            },
            Some(c) if is_name_start(c) => true,
            Some('\\') => self.valid_escape(k),
            _ => false,
        }
    }

    fn name(&self, mut k: usize) -> (String, usize) {
        let mut s = String::new();
        while let Some(c) = self.at(k) {
            if is_name(c) {
                s.push(c);
                k += 1;
            } else if self.valid_escape(k) {
                let (ch, nk) = self.escape(k);
                s.push(ch);
                k = nk;
            } else {
                break;
            }
        }
        (s, k)
    }

    fn string(&self, k: usize) -> Option<(String, usize)> {
        let quote = self.c[k];
        let mut j = k + 1;
        let mut s = String::new();
        loop {
            match self.at(j)? {
                c if c == quote => return Some((s, j + 1)),
                '\n' | '\r' | '\x0c' => return None,
                '\\' => match self.at(j + 1)? {
                    '\n' | '\x0c' => j += 2,
                    '\r' => {
                        j += 2;
                        if self.at(j) == Some('\n') {
                            j += 1;
                        }
                    }
                    _ => {
                        let (ch, nj) = self.escape(j);
                        s.push(ch);
                        j = nj;
                    }
                },
                c => {
                    s.push(c);
                    j += 1;
                }
            }
        }
    }

    fn skip_ws(&self, mut k: usize) -> usize {
        while self.at(k).is_some_and(is_ws) {
            k += 1;
        }
        k
    }

    fn bad_url(&self, mut k: usize) -> (Tok, usize) {
        while let Some(c) = self.at(k) {
            k += 1;
            if c == ')' {
                break;
            }
            if c == '\\' && self.at(k).is_some() {
                k += 1;
            }
        }
        (Tok::Bad, k)
    }

    // k is just past "url("
    fn url(&self, k: usize) -> (Tok, usize) {
        let mut j = self.skip_ws(k);
        if matches!(self.at(j), Some('"' | '\'')) {
            if let Some((s, nj)) = self.string(j) {
                let m = self.skip_ws(nj);
                if self.at(m) == Some(')') {
                    return (Tok::Url(s), m + 1);
                }
            }
            return self.bad_url(j);
        }
        let mut s = String::new();
        loop {
            match self.at(j) {
                Some(')') => return (Tok::Url(s), j + 1),
                None => return (Tok::Bad, j),
                Some(c) if is_ws(c) => {
                    j = self.skip_ws(j);
                    if self.at(j) == Some(')') {
                        return (Tok::Url(s), j + 1);
                    }
                    return self.bad_url(j);
                }
                Some('"' | '\'' | '(') => return self.bad_url(j),
                Some(c) if is_nonprintable(c) => return self.bad_url(j),
                Some('\\') => {
                    if !self.valid_escape(j) {
                        return self.bad_url(j);
                    }
                    let (ch, nj) = self.escape(j);
                    s.push(ch);
                    j = nj;
                }
                Some(c) => {
                    s.push(c);
                    j += 1;
                }
            }
        }
    }

    fn starts_with(&self, k: usize, pat: &str) -> bool {
        pat.chars().enumerate().all(|(n, p)| self.at(k + n) == Some(p))
    }

    fn lex(&self) -> Vec<Tok> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(c) = self.at(i) {
            if is_ws(c) {
                i = self.skip_ws(i);
                out.push(Tok::Ws);
            } else if c == '/' && self.at(i + 1) == Some('*') {
                i += 2;
                while i < self.c.len() && !self.starts_with(i, "*/") {
                    i += 1;
                }
                i = (i + 2).min(self.c.len());
                out.push(Tok::Ws);
            } else if c == '"' || c == '\'' {
                match self.string(i) {
                    Some((_, nj)) => {
                        out.push(Tok::Str(self.c[i..nj].iter().collect()));
                        i = nj;
                    }
                    None => {
                        out.push(Tok::Bad);
                        while self.at(i).is_some_and(|c| !matches!(c, '\n' | '\r' | '\x0c')) {
                            i += 1;
                        }
                    }
                }
            } else if self.starts_with(i, "<!--") {
                i += 4;
                out.push(Tok::Ws);
            } else if self.starts_with(i, "-->") {
                i += 3;
                out.push(Tok::Ws);
            } else if c == '@' && self.would_start_ident(i + 1) {
                let (name, ni) = self.name(i + 1);
                out.push(Tok::At(name.to_ascii_lowercase()));
                i = ni;
            } else if matches!(c, ':' | ';' | ',' | '!' | '{' | '}' | '(' | ')' | '[' | ']') {
                out.push(Tok::Punct(c));
                i += 1;
            } else if self.would_start_ident(i) {
                let (name, ni) = self.name(i);
                let lower = name.to_ascii_lowercase();
                let raw: String = self.c[i..ni].iter().collect();
                if self.at(ni) == Some('(') {
                    if lower == "url" {
                        let (tok, nj) = self.url(ni + 1);
                        out.push(tok);
                        i = nj;
                    } else {
                        out.push(Tok::Func(lower, raw + "("));
                        i = ni + 1;
                    }
                } else {
                    out.push(Tok::Ident(lower, raw));
                    i = ni;
                }
            } else {
                out.push(Tok::Other(c.to_string()));
                i += 1;
            }
        }
        out
    }
}

fn lex(css: &str) -> Vec<Tok> {
    Lexer {
        c: css.chars().collect(),
    }
    .lex()
}

#[derive(PartialEq)]
enum Term {
    Block,
    Semi,
    Eof,
}

struct Parser<'a> {
    t: Vec<Tok>,
    p: usize,
    ctx: &'a SanitizeCtx<'a>,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.t.get(self.p), Some(Tok::Ws)) {
            self.p += 1;
        }
    }

    fn rules(&mut self, nested: bool, depth: usize) -> String {
        let mut out = String::new();
        loop {
            self.skip_ws();
            match self.t.get(self.p) {
                None => break,
                Some(Tok::Punct('}')) => {
                    self.p += 1;
                    if nested {
                        break;
                    }
                }
                Some(Tok::At(_)) => self.at_rule(&mut out, depth),
                Some(_) => self.qualified(&mut out),
            }
        }
        out
    }

    fn prelude(&mut self, semi_ends: bool) -> (usize, usize, Term) {
        let start = self.p;
        let mut depth = 0i32;
        while let Some(t) = self.t.get(self.p) {
            match t {
                Tok::Func(..) | Tok::Punct('(' | '[') => depth += 1,
                Tok::Punct(')' | ']') => depth = (depth - 1).max(0),
                Tok::Punct('{') => {
                    let end = self.p;
                    self.p += 1;
                    return (start, end, Term::Block);
                }
                Tok::Punct(';') if depth == 0 && semi_ends => {
                    let end = self.p;
                    self.p += 1;
                    return (start, end, Term::Semi);
                }
                _ => {}
            }
            self.p += 1;
        }
        (start, self.p, Term::Eof)
    }

    // p is just past the opening brace; returns the index of the matching close
    fn block_end(&self) -> usize {
        let mut depth = 1;
        let mut q = self.p;
        while let Some(t) = self.t.get(q) {
            match t {
                Tok::Punct('{') => depth += 1,
                Tok::Punct('}') => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            q += 1;
        }
        q
    }

    fn skip_block(&mut self) {
        self.p = (self.block_end() + 1).min(self.t.len());
    }

    fn at_rule(&mut self, out: &mut String, depth: usize) {
        let Some(Tok::At(name)) = self.t.get(self.p) else {
            return;
        };
        let name = name.clone();
        self.p += 1;
        let (s, e, term) = self.prelude(true);
        if term != Term::Block {
            return;
        }
        let keep = KEPT_AT_RULES.contains(&name.as_str()) && depth < MAX_NESTING;
        let Some(prelude) = keep.then(|| prelude_text(&self.t[s..e])).flatten() else {
            self.skip_block();
            return;
        };
        let inner = self.rules(true, depth + 1);
        if !inner.is_empty() {
            out.push_str(&format!("@{name} {prelude}{{{inner}}}"));
        }
    }

    fn qualified(&mut self, out: &mut String) {
        let (s, e, term) = self.prelude(false);
        if term != Term::Block {
            return;
        }
        let end = self.block_end();
        let body = &self.t[self.p..end];
        let nested_rules = body.iter().any(|t| matches!(t, Tok::Punct('{')));
        let selector = prelude_text(&self.t[s..e]);
        let decls = if nested_rules {
            String::new()
        } else {
            declarations(body, self.ctx)
        };
        self.p = (end + 1).min(self.t.len());
        if let Some(sel) = selector
            && !sel.is_empty()
            && !decls.is_empty()
        {
            out.push_str(&format!("{sel}{{{decls}}}"));
        }
    }
}

fn prelude_text(toks: &[Tok]) -> Option<String> {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Ws => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            Tok::Ident(_, raw) | Tok::Func(_, raw) | Tok::Str(raw) => out.push_str(raw),
            Tok::Punct(c) => out.push(*c),
            Tok::Other(s) => out.push_str(s),
            Tok::At(name) => {
                out.push('@');
                out.push_str(name);
            }
            Tok::Url(_) | Tok::Bad => return None,
        }
    }
    Some(out.trim().to_string())
}

fn declarations(toks: &[Tok], ctx: &SanitizeCtx) -> String {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Func(..) | Tok::Punct('(' | '[') => depth += 1,
            Tok::Punct(')' | ']') => depth = (depth - 1).max(0),
            Tok::Punct(';') if depth == 0 => {
                out.extend(declaration(&toks[start..i], ctx));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.extend(declaration(&toks[start..], ctx));
    out.join(";")
}

fn css_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\x0c' => out.push_str("\\a "),
            c => out.push(c),
        }
    }
    out
}

fn declaration(toks: &[Tok], ctx: &SanitizeCtx) -> Option<String> {
    let first = toks.iter().position(|t| !matches!(t, Tok::Ws))?;
    let Tok::Ident(name, _) = &toks[first] else {
        return None;
    };
    if !name
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        || BAD_PROPS.contains(&name.as_str())
    {
        return None;
    }
    let rest = &toks[first + 1..];
    let colon = rest.iter().position(|t| !matches!(t, Tok::Ws))?;
    if !matches!(rest[colon], Tok::Punct(':')) {
        return None;
    }

    let mut out = String::new();
    let mut stack: Vec<char> = Vec::new();
    for t in &rest[colon + 1..] {
        match t {
            Tok::Ws => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            Tok::Ident(_, raw) => out.push_str(raw),
            Tok::Func(fname, raw) => {
                if !ALLOWED_FUNCS.contains(&fname.as_str()) {
                    return None;
                }
                stack.push(')');
                out.push_str(raw);
            }
            Tok::Str(raw) => {
                let lower = raw.to_ascii_lowercase();
                if lower.contains("javascript:") || lower.contains("vbscript:") {
                    return None;
                }
                out.push_str(raw);
            }
            Tok::Url(u) => {
                let resolved = resolve_url(u, ctx)?;
                out.push_str(&format!("url(\"{}\")", css_string(&resolved)));
            }
            Tok::Punct(c) => {
                match c {
                    '(' => stack.push(')'),
                    '[' => stack.push(']'),
                    ')' | ']' => {
                        if stack.pop() != Some(*c) {
                            return None;
                        }
                    }
                    '{' | '}' | ';' => return None,
                    _ => {}
                }
                out.push(*c);
            }
            Tok::Other(s) => out.push_str(s),
            Tok::At(_) | Tok::Bad => return None,
        }
    }
    if !stack.is_empty() {
        return None;
    }
    let value = out.trim();
    if value.is_empty() {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if ["expression(", "javascript:", "vbscript:", "-moz-binding", "@import"]
        .iter()
        .any(|bad| lower.contains(bad))
    {
        return None;
    }
    Some(format!("{name}:{value}"))
}

fn finish(out: String) -> String {
    out.replace('<', "\\3c ")
}

pub fn clean_stylesheet(css: &str, ctx: &SanitizeCtx) -> String {
    let mut parser = Parser {
        t: lex(css),
        p: 0,
        ctx,
    };
    finish(parser.rules(false, 0))
}

pub fn clean_style_attr(css: &str, ctx: &SanitizeCtx) -> Option<String> {
    let out = declarations(&lex(css), ctx);
    (!out.is_empty()).then(|| finish(out))
}
