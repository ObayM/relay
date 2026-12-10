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

Relay is a single-user email client you run on your own server in front of your existing mailbox. It's for anyone who wants an offline-ready web app and a terminal CLI without handing their mail login to a hosted client.

It's built and tested on Purelymail. Any mail provider with IMAP over port 993 (supporting `QRESYNC` for incremental sync and `COMPRESS=DEFLATE` for compression) and SMTP submission on port 587 with STARTTLS should work. Gmail and Outlook won't work because neither supports `QRESYNC`.

## Features

The web app is an installable PWA that keeps a local copy of your mail in the browser (shared across open tabs), so it opens right away and works offline. Keyboard shortcuts and a command palette cover most actions. Images and PDFs preview inline, and remote images load through your own server so senders can't track opens.

Relay sorts incoming mail before notifying you. First-time senders wait in New senders until you let them in, newsletters and receipts go to their own folders, and you can add your own rules. Web push alerts only fire for mail that lands in your inbox (plus due follow-ups and failed sends), and you can mute noisy senders. Mailing lists that support one-click unsubscribe get a button right in the reader.

Sending has a 3-second undo window (configurable in Settings), send later with a Scheduled view, and follow-up reminders ("remind me if nobody replies in 3d"). Snooze hides a conversation until you want it back. Multiple sending identities with their own signatures, contacts autocomplete, and system `mailto:` handling (with a Linux `.desktop` helper in `deploy/desktop`) are built in.

Search supports filters like `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `in:`, `newer_than:30d`, and `before:`. For automation, hooks (`deploy/hooks.example.toml`) can run a local command or call a webhook when mail arrives, goes out, fails, wakes from snooze, or hits a follow-up. Scoped API tokens (`read`, `write`, `send`) give scripts and tools limited access, and OpenAPI docs live at `/api/docs` on your instance.

## The CLI

`relay` lets you read, search, triage, and send mail from the terminal, scripts, or agents. It's also built into the Docker image so hooks can call it directly.

Prebuilt binaries for Linux (x86_64 and ARM64) and macOS are on the [Releases](https://github.com/ObayM/relay/releases) page. Download the tarball for your platform, extract it, and put `relay` on your `PATH`:

```sh
tar -xzf relay-*.tar.gz
sudo mv relay /usr/local/bin/
```

Create an API token in the web app (Settings or the command palette, under API tokens), then log in and paste it:

```sh
relay login --url https://mail.example.com
```

The token goes into your desktop keyring via `secret-tool` when available, or `~/.config/relay/token` otherwise. You can set `RELAY_URL` and `RELAY_TOKEN` in the environment instead.

```sh
# list inbox or another folder, read a conversation (ID) or message (mID)
relay ls
relay ls Sent --unread
relay read 42
relay read m128 --raw

# search with the same filters as the web app
relay search 'from:stripe newer_than:30d'

# send or reply (body comes from stdin)
printf "Shipping this afternoon.\n" | relay send \
  --to alice@example.com --subject "Release" --md \
  --at "tomorrow 9am" --follow-up 3d
echo "Sounds good." | relay reply 42 --all

# triage, attachments, and live stream
relay archive 42 43
relay snooze 45 "mon 8am"
relay att 42 -o ./downloads
relay watch --json
```

Other commands include `forward`, `mv`, `trash`, `spam`, `star`, `unstar`, `mark-read`, `unread`, `outbox` (`cancel`, `send-now`), `folders`, `contacts`, and `hooks` (`runs`, `test`). Most list and read commands accept `--json`, and `send`, `reply`, and `forward` also take `--html` and `--attach FILE`.

Exit codes for scripts: `0` success, `1` error, `2` not found, `3` auth failure.

## Self-hosting

The server (`relayd`) syncs your mailbox into SQLite, sends mail, runs scheduled jobs, and serves the web app and API.

1. Copy the env template and set `MAIL_USER` and `MAIL_PASSWORD` (your mailbox login):
   ```sh
   cp .env.example .env
   ```
2. Copy the server config and set `owner`, `public_url`, and your IMAP and SMTP hosts (plus `timezone` if you don't want UTC):
   ```sh
   mkdir config && cp deploy/relay.example.toml config/relay.toml
   ```
3. Build and start the container:
   ```sh
   docker compose up -d --build
   ```
   `relayd` listens on `127.0.0.1:8110`.
4. Put it behind a reverse proxy with forward auth. Working Caddy and Authelia configs are in `deploy/Caddyfile.snippet` and `deploy/authelia.snippet.yml`.

> [!WARNING]
> Relay has no login of its own. It trusts browser requests when the proxy's `Remote-User` header matches `owner`, while the CLI uses bearer tokens. Never expose `relayd`'s port directly to the internet. Keep it behind your auth proxy, and make sure the proxy strips any client-sent `Remote-User` header (the Caddy snippet does this).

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

`npm run dev` in `web/` starts Vite and proxies `/api` to `relayd` on `127.0.0.1:8110`.

## License

[MIT](LICENSE)
