`relay` is the terminal client for Relay. You need your own Relay server running (see the [README](https://github.com/ObayM/relay#self-hosting)). This release is just the CLI.

### Install

Download the file for your system from the assets below:

| System | File |
|---|---|
| Linux x86_64 | `relay-{{tag}}-x86_64-unknown-linux-musl.tar.gz` |
| Linux ARM64 | `relay-{{tag}}-aarch64-unknown-linux-musl.tar.gz` |
| macOS Apple Silicon | `relay-{{tag}}-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `relay-{{tag}}-x86_64-apple-darwin.tar.gz` |

Then unpack it and put `relay` on your PATH:

```sh
tar -xzf relay-{{tag}}-*.tar.gz
sudo mv relay /usr/local/bin/
relay --version
```

The Linux builds are static, so they run on any distro. On macOS, if it says the app can't be verified, run `xattr -d com.apple.quarantine /usr/local/bin/relay`.

### Log in

1. In the Relay web app, open the command palette, go to API tokens and create one.
2. Run `relay login --url https://mail.example.com` and paste the token.

You can also set `RELAY_URL` and `RELAY_TOKEN` in your environment instead.

### Try it

```sh
relay ls
relay read 42
relay search 'from:stripe newer_than:30d'
echo "Sounds good." | relay reply 42
relay --help
```

The [README](https://github.com/ObayM/relay#the-cli) has the full command list.
