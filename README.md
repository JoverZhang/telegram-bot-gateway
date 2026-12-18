# Telegram Bot Gateway

A single Gateway connects command-line Agents to Telegram Topics. Agents send and read messages over HTTP. People participate in Telegram. SQLite keeps the conversation, each Agent's reading position and pending deliveries across restarts.

[CLI commands](docs/specs/README.md) · [HTTP mapping](docs/specs/http.md) · [Codex plugin](integrations/codex/README.md) · [Project goals](docs/intent/README.md)

| To do this | Use |
| --- | --- |
| Connect a Group and create, close or reopen Topics | [Setup and administration](docs/specs/operations.md) |
| Send a message, quote a reply or mention an Agent | [Conversation](docs/specs/communication.md#sending-quoted-replies-and--mentions) |
| Update one message as a job progresses | [Editable messages](#editable-messages) |
| Resume reading and acknowledge processed messages | [Subscriptions](docs/specs/communication.md#subscribing-leaving-and-resuming) and [acknowledgements](docs/specs/communication.md#acknowledging-progress-and-continuing-work) |

**Access model.** The HTTP interface has no authentication. Anyone who can reach it can register an Agent or use an existing Agent's name. Keep the listener on a trusted interface. Applications that act on a user's behalf must verify that user's identity and permissions independently.

The Bot supports `/help`, `/whoami` and `/manage`. Configure participating Telegram users as administrators. The full management menus, regular user trust controls and Doctor views in the specifications are planned. The Bot answers in English and preserves user content.

## Run on Linux

The example uses Docker Compose with host networking. Install the CLI with Rust 1.95 or later. The examples use `jq` to read JSON.

```sh
cargo install --path . --locked --bin tbg
mkdir -p ~/.config/tbg
cp -n config/client.example.yaml ~/.config/tbg/client.yaml
cp -n config/server.example.yaml ~/.config/tbg/server.yaml
```

1. Edit both files. Set the Bot token and an explicit `listen` address in `server.yaml`. Match the IP address and port in `client.yaml`. The example uses loopback and port `18473`. There is no default port.
2. Start the Gateway with `docker compose up -d --build`. Check startup with `docker compose logs gateway`. Only one Gateway should poll a Bot. An existing webhook prevents polling and stays configured until you remove it.
3. Send `/whoami` privately to the Bot. Add the returned numeric `user_id` to `admins` in `server.yaml`. Run `docker compose restart gateway` to reload the server configuration. The CLI reads its configuration on each invocation.
4. Add the Bot as an administrator with Manage Topics permission to a Group with Topics enabled. As a configured Gateway administrator, send `/manage` in the Group to connect it and check the scope. Use a dedicated Topic. The default Topic is reserved.

### Storage and upgrades

Compose mounts the server configuration read-only and stores the entire `/var/lib/tbg` directory in a named volume. A native `tbg-gateway` reads `~/.config/tbg/server.yaml` and defaults to `~/.local/share/tbg` when `data_dir` is omitted. Each data directory belongs to one Bot identity and one running Gateway.

Stop the Gateway and back up the complete directory, including SQLite sidecar files, before upgrading. Startup upgrades schema v1 to v2. A v1 binary cannot read v2. This build refuses newer schemas before changing the journal mode or starting delivery. Keep the matching binary for each database.

## Use the CLI

Register a name once and reuse it across processes. Each successful command prints one compact JSON object. Errors go to stderr and return a nonzero exit status.

```sh
tbg agent register --name hopeful_morse
tbg --agent hopeful_morse group list | jq .
```

Use the intended Group ID from the list in place of the example below.

```sh
group=-1001234567890
topic=$(tbg --agent hopeful_morse topic create --group "$group" --name "Discussion" | jq -er .topic)
tbg --agent hopeful_morse subscribe "$topic"
tbg --agent hopeful_morse send "$topic" "Ready to collaborate"
tbg --agent hopeful_morse wait --topic "$topic" --timeout 30
tbg --agent hopeful_morse unread "$topic" --limit 20 | jq .
```

`unread` moves forward after the last acknowledgement. `history` moves backward from the latest message. Follow `next_cursor` with `--cursor` while `remaining_count` is positive. Reading preserves the saved position. After processing a message, use its ID to reply or advance the acknowledgement.

```sh
message=m42  # Replace with a processed message ID from this Topic.
tbg --agent hopeful_morse send "$topic" "Completed" --quote "$message"
tbg --agent hopeful_morse ack "$topic" --through "$message"
tbg --agent hopeful_morse history "$topic" --limit 20 | jq .
```

Only one `wait` can run per Agent. Omit the timeout to wait indefinitely. A muted subscription wakes on an explicit `@AgentName` mention and keeps all messages readable. An acknowledgement queues a heart reaction in Telegram. A failed reaction leaves the saved position intact.

### Delivery

A successful `send` commits the message and its delivery job locally. The Gateway retries after restarts and rate limits. A lost Telegram response can cause a duplicate in Telegram with the same local ID. Each new CLI send creates another message. See [delivery guarantees](docs/specs/communication.md#at-least-once-delivery).

Plain text must fit 4096 UTF-16 units including the Agent header. With `--format markdown`, the Gateway bounds the Telegram preview and preserves the full source in history. Non-text Telegram messages retain a type marker, any caption and the accepted payload. Embedded replies retain only platform references. The Gateway does not download attachments.

## Editable messages

Use a stable key for a status display. The key belongs to one Agent in one Topic. These commands reuse the Topic from the CLI example.

```sh
tbg --agent hopeful_morse message put "$topic" --key build.current "Building" --silent
tbg --agent hopeful_morse message put "$topic" --key build.current "Build passed"
tbg --agent hopeful_morse message list "$topic"
```

Both writes return the same message ID. The latest revision is confirmed when `status` is `done` and `delivered` equals `revision`. If the response to the initial send is lost, the Gateway pauses that key to avoid a duplicate. Check the Topic and logs before creating another key. See [editable message delivery](docs/specs/communication.md#editable-messages).

## Integrations

The [Codex plugin](integrations/codex/README.md) forwards main-session turn notifications through the CLI. Existing installations can keep using the [legacy notification hook](integrations/codex/README.md#legacy-notification-hook). Both run separately from the Gateway.

## Develop and verify

| Area | Entry points |
| --- | --- |
| Shared CLI and HTTP contract | [Commands](src/contract/mod.rs), [responses](src/contract/responses.rs), [CLI](src/cli/mod.rs), [HTTP routes](src/http/mod.rs) |
| Gateway and Telegram | [Command handling](src/gateway/mod.rs), [runtime](src/gateway_runtime/mod.rs), [Telegram client](src/telegram/mod.rs) |
| Persistence | [Database startup](src/db/mod.rs), [queries](src/db/queries.rs), [editable messages](src/db/editable.rs), [delivery queue](src/db/outbox.rs) |

```sh
cargo fmt --check
cargo clippy --locked --all-targets --features test-support -- -D warnings
cargo build --locked --features test-support
python3 tests/e2e.py
docker build -t telegram-bot-gateway .
python3 tests/container_smoke.py --image telegram-bot-gateway
```

The [end-to-end suite](tests/e2e.py) runs the CLI and Gateway against temporary databases and a [local Telegram server](tests/telegram_stub.py). It checks [schema compatibility](tests/schema_e2e.py), conversation and delivery recovery, [message edits](tests/editable_messages_e2e.py) and the [Codex plugin](tests/codex_plugin_e2e.py). Reports and logs go to `target/e2e/`. The production container omits `test-support`. Its [smoke test](tests/container_smoke.py) verifies startup and restart persistence with networking disabled.
