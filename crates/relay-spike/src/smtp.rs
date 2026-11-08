use std::io::{BufRead, BufReader, Write};

use anyhow::{Result, bail};
use serde::Serialize;

use crate::imap::{sasl_plain, tls_connect};

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub accepted: bool,
    /// Stage that failed, or "done".
    pub stage: String,
    pub reply: String,
}

struct Smtp {
    s: BufReader<crate::imap::Tls>,
}

impl Smtp {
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

pub fn send(
    host: &str,
    port: u16,
    user: &str,
    pass: &str,
    from: &str,
    to: &str,
    message: &str,
) -> Result<Outcome> {
    let mut s = Smtp { s: BufReader::new(tls_connect(host, port)?) };
    let fail = |stage: &str, (code, reply): (u16, String)| Outcome {
        accepted: false,
        stage: stage.to_string(),
        reply: format!("{code} {reply}"),
    };

    let r = s.reply()?;
    if r.0 != 220 {
        return Ok(fail("greeting", r));
    }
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
