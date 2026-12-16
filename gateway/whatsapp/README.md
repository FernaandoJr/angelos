# Angelos WhatsApp gateway

Chat with the agent CLIs Angelos supports (Claude Code, Codex, Gemini) from WhatsApp, and let one agent consult another. Related proposal: #27.

This first version is a standalone Node process. It runs each CLI headlessly (`claude -p`, `codex exec`, `gemini -p`), so it works with every supported CLI, including those that cannot receive Angelos MCP delegation yet. It does not require the desktop app to be open.

> WhatsApp is reached with [Baileys](https://github.com/WhiskeySockets/Baileys), an unofficial WhatsApp Web client. Use a number you can afford to lose, and keep the allowlist tight.

## Setup

Requires Node 20+ and the CLIs you want to use on `PATH`, already signed in.

```sh
cd gateway/whatsapp
npm install
node gateway.mjs pair 5511999999999   # your number, country code first, digits only
```

Enter the printed code in WhatsApp under **Linked devices → Link with phone number instead**. No QR code is needed. Then start it:

```sh
node gateway.mjs
```

Data lives in `%LOCALAPPDATA%\Angelos\whatsapp` (Linux: `~/.local/share/angelos/whatsapp`, override with `ANGELOS_WHATSAPP_DIR`). Edit `config.json` there:

| Key | Meaning |
| --- | --- |
| `allowed` | Phone numbers (digits, with country code) that may use the gateway. Everyone else is ignored. Your own "message yourself" chat is always allowed. Groups are not supported. |
| `cwd` | Directory the agents work in. |
| `timeoutSeconds` | Per-agent time limit. |
| `maxPeerRounds` | How many times the lead agent may consult peers. |
| `env` | Extra environment per CLI, for example `{"claude": {"CLAUDE_CONFIG_DIR": "..."}}` to use a specific profile. |

## Commands

Start a message with `/<cli>_<model>[_<effort>]`:

```
/claude_opus_medium refactor the parser in src/foo.rs
/codex_gpt-5_high find the bug in the login flow
/gemini_flash summarize this text: ...
```

Model and effort are passed to the CLI as written, so use names that CLI accepts. Effort (`minimal`, `low`, `medium`, `high`, `xhigh`, `max`) is optional and ignored by CLIs without it, such as Gemini.

Name more than one agent and the first leads:

```
/claude_opus_medium connect to /gemini_flash_low and review task X together
```

The lead may reply `ASK /gemini_flash_low: <question>`; the gateway runs the peer and hands the answer back. Only agents named in your message can be consulted.

Other commands: `/nova` clears the chat context, `/status`, `/ajuda`.

## Security

Agents run with edit permissions inside `cwd` (`acceptEdits` for Claude, `workspace-write` for Codex, `auto_edit` for Gemini). Anyone in `allowed` can use your CLI subscriptions and edit files in `cwd`. Point `cwd` at a disposable or reviewed workspace.

## Tests

```sh
npm test
```
