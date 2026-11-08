use std::io::{BufRead, BufReader, Read, Write};

use anyhow::{Result, bail};
use serde::Serialize;

use crate::imap::{sasl_plain, tcp_connect, tls_connect, tls_wrap};

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub accepted: bool,
    /// Stage that failed, or "done".
    pub stage: String,
    pub reply: String,
}

struct Smtp<S: Read + Write> {
    s: BufReader<S>,
}

impl<S: Read + Write> Smtp<S> {
    fn reply(&mut self) -> Result<(u16, String)> {
        let mut text = String::new();
        loop {
            let mut l = String::new();
            if self.s.read_line(&mut l)? == 0 {
                bail!("smtp connection closed");
            }
            let done = l.as_bytes().get(3) != Some(&b'-');
            text.push_str(l.trim_end());
            text.push(' ');
            if done {
                let code = l.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
                return Ok((code, text.trim_end().to_string()));
            }
        }
    }

    fn cmd(&mut self, c: &str) -> Result<(u16, String)> {
        let w = self.s.get_mut();
        w.write_all(c.as_bytes())?;
        w.write_all(b"\r\n")?;
        w.flush()?;
        self.reply()
    }
}

fn fail(stage: &str, (code, reply): (u16, String)) -> Outcome {
    Outcome { accepted: false, stage: stage.to_string(), reply: format!("{code} {reply}") }
}

/// Port 465 uses implicit TLS, anything else STARTTLS.
pub fn send(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    from: &str,
    to: &str,
    message: &str,
) -> Result<Outcome> {
    if port == 465 {
        let mut s = Smtp { s: BufReader::new(tls_connect(host, port)?) };
        let r = s.reply()?;
        if r.0 != 220 {
            return Ok(fail("greeting", r));
        }
        return deliver(s, user, pass, from, to, message);
    }
    let mut plain = Smtp { s: BufReader::new(tcp_connect(host, port)?) };
    let r = plain.reply()?;
    if r.0 != 220 {
        return Ok(fail("greeting", r));
    }
    let r = plain.cmd("EHLO relay-spike")?;
    if r.0 != 250 {
        return Ok(fail("ehlo", r));
    }
    let r = plain.cmd("STARTTLS")?;
    if r.0 != 220 {
        return Ok(fail("starttls", r));
    }
    if !plain.s.buffer().is_empty() {
        bail!("unexpected data after STARTTLS");
    }
    let s = Smtp { s: BufReader::new(tls_wrap(host, plain.s.into_inner())?) };
    deliver(s, user, pass, from, to, message)
}

fn deliver<S: Read + Write>(
    mut s: Smtp<S>,
    user: &str,
    pass: &str,
    from: &str,
    to: &str,
    message: &str,
) -> Result<Outcome> {
    let r = s.cmd("EHLO relay-spike")?;
    if r.0 != 250 {
        return Ok(fail("ehlo", r));
    }
    let r = s.cmd(&format!("AUTH PLAIN {}", sasl_plain(user, pass)))?;
    if r.0 != 235 {
        return Ok(fail("auth", (r.0, String::new())));
    }
    let r = s.cmd(&format!("MAIL FROM:<{from}>"))?;
    if r.0 != 250 {
        return Ok(fail("mail_from", r));
    }
    let r = s.cmd(&format!("RCPT TO:<{to}>"))?;
    if !(r.0 == 250 || r.0 == 251) {
        return Ok(fail("rcpt_to", r));
    }
    let r = s.cmd("DATA")?;
    if r.0 != 354 {
        return Ok(fail("data", r));
    }
    let mut body = String::new();
    for line in message.lines() {
        if line.starts_with('.') {
            body.push('.');
        }
        body.push_str(line);
        body.push_str("\r\n");
    }
    body.push_str(".");
    let r = s.cmd(&body)?;
    let _ = s.cmd("QUIT");
    if r.0 != 250 {
        return Ok(fail("message", r));
    }
    Ok(Outcome { accepted: true, stage: "done".into(), reply: format!("{} {}", r.0, r.1) })
}
