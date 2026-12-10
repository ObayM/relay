<h1 align="center">
  <img src="./web/public/icons/icon.svg" alt="Relay logo" width="96" />
  <br />
  Relay
</h1>
<h3 align="center">A fast, self-hosted email client for your own mailbox</h3>
<div align="center">
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/ObayM/relay?label=License"></a>
</div>

<br />

Relay is a single-user email client you run on your own server in front of your existing mailbox (IMAP + SMTP). It gives you an offline-first web app and a terminal CLI without handing your mail over to a hosted client.

Built and tested against Purelymail. Any IMAP server with `QRESYNC` and `COMPRESS=DEFLATE` over IMAPS (port 993) and SMTP submission on 587 with STARTTLS should work. Gmail and Outlook won't work because neither supports `QRESYNC`.

## Features

- **Offline-first PWA**: keeps a local SQLite copy in the browser (`sqlite-wasm`), so it opens right away and works offline (multiple tabs share one DB). Keyboard shortcuts everywhere, plus a command palette.
- **Search operators**: filter with `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `in:`, `newer_than:30d`, `before:`, and more.
- **Send timing & follow-ups**: 3s undo send, send later with a Scheduled view, snooze, and follow-up reminders ("remind me if nobody replies in 3d").
- **Inbox sorting**: first-time senders wait in New senders until you let them in, newsletters and receipts get their own folders, plus your own rules.
- **Web push notifications**: new Inbox mail pings you once sorting is done (so newsletters and receipts stay quiet), you can mute anyone noisy, and you get alerts for due follow-ups and failed sends.
- **One-click unsubscribe**: native RFC 8058 support when a mailing list offers it.
- **Identities & contacts**: multiple aliases with signatures, plus contacts autocomplete.
- **Previews & image proxy**: inline image and PDF previews, with remote images loaded through your server so senders can't track you.
- **Hooks, tokens & mailto**: trigger a script or webhook when mail arrives, is sent, fails, a follow-up is due, or a snooze wakes (`deploy/hooks.example.toml`), create scoped API tokens (`read`, `write`, `send`), and register Relay as your system `mailto:` handler (installable PWA, plus a Linux `.desktop` helper in `deploy/desktop`).

## The CLI

`relay` is a Rust CLI for working with your mail from the terminal, scripts, and AI agents. It's also baked into the Docker image so hooks can call it directly.

Create an API token in the web app (command palette -> API tokens), then log in and paste it:

```sh
relay login --url https://mail.example.com
```

The token goes into your system keyring via `secret-tool` when available (otherwise `~/.config/relay/token`). You can also set `RELAY_URL` and `RELAY_TOKEN` in the environment instead.

```sh
# list inbox (or pass a folder), read a conversation (ID) or one message (mID)
relay ls
relay ls Sent --unread
relay read 42
relay read m128 --raw

# search with the app's operators
relay search 'from:stripe newer_than:30d'

# send, reply, forward (body comes from stdin)
printf "Shipping this afternoon.\n" | relay send \
  --to alice@example.com --subject "Release" --md \
  --at "tomorrow 9am" --follow-up 3d

echo "Sounds good." | relay reply 42 --all
relay forward 42 --to bob@example.com

# triage and attachments
relay archive 42 43
relay mv 44 Receipts
relay snooze 45 "mon 8am"
relay att 42 -o ./downloads

# outbox, folders, contacts, hooks, and live stream
relay outbox
relay outbox cancel <id>
relay outbox send-now <id>
relay folders
relay contacts alice
relay hooks
relay hooks runs
relay hooks test invoices-to-telegram m128
relay watch --json
```

The other triage commands work like `archive`: `trash`, `spam`, `star`, `unstar`, `mark-read`, and `unread` (all take one or more IDs). Most read/list commands accept `--json`, `send`/`reply`/`forward` also accept `--html` and `--attach FILE`, and `relay watch` prints new mail as it arrives (one line or JSON object each).

Exit codes are predictable for scripts: `1` error, `2` not found, `3` auth.

## How it works

- `relayd` (Rust): syncs your mailbox into SQLite on the server, sends mail, runs the scheduler, and serves the web app, REST API, and WebSocket sync feed. OpenAPI docs live at `/api/docs` on your instance.
- Web app (Svelte 5 PWA): keeps its own SQLite copy in the browser (`sqlite-wasm`), so it opens right away and works offline across tabs.
- `relay` (Rust CLI): talks to the same REST API with a bearer token.

## Self-hosting

1. Copy the env template and set `MAIL_USER` and `MAIL_PASSWORD` (your mailbox login):
   ```sh
   cp .env.example .env
   ```
2. Copy the server config and set `owner`, `public_url`, and your IMAP/SMTP hosts (plus `timezone` if you don't want UTC):
   ```sh
   mkdir config && cp deploy/relay.example.toml config/relay.toml
   ```
3. Build and start it:
   ```sh
   docker compose up -d --build
   ```
   `relayd` listens on `127.0.0.1:8110`.
4. Put it behind your reverse proxy with forward auth. There's a working Caddy + Authelia setup in `deploy/Caddyfile.snippet` and `deploy/authelia.snippet.yml`.

> [!WARNING]
> Relay has no login screen of its own. Browser requests are trusted when the proxy's `Remote-User` header matches `owner`, and the CLI/scripts use bearer tokens. Never expose `relayd`'s port directly to the internet, only through your proxy, which must strip any client-sent `Remote-User` header (the Caddy snippet does).

## Development

```text
crates/relayd       server: IMAP sync, sending, API, web push, hooks
crates/relay-cli    relay CLI
crates/relay-proto  types shared by the server and CLI
web/                the PWA (Svelte 5, Vite)
deploy/             Dockerfile, proxy/auth snippets, example configs
test/fixtures/      MIME test mail
```

Run the tests:

```sh
cargo test --workspace
cd web && npm ci && npm test
```

`npm run dev` in `web/` starts Vite and proxies `/api` to a `relayd` on `127.0.0.1:8110`.

## License

[MIT](LICENSE)
