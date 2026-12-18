# Iskra AI: any provider, any agent, one set of tools

Written 2026-12-09. Status: **done** for P3 (T3.1 to T3.8 and this page; the installer's AI choice,
T3.9, comes after P1). Tasks are in docs/SONNET-PLAN.md, phase P3. The section "Where it stands" below
is the starting point, from before P3; "What differs from the design" lists where the code went another way.

## Local AI, one click (D6: downloaded on request, nothing in the image)

Settings › AI › "Local AI (this computer)" shows the download size and free space; one button
downloads mistral.rs and a model, starts the engine, sends one test message and only then makes
`mistralrs:<model>` the assistant and the quick model. A failed step is named and the AI settings
stay as they were. Code: `apps/iskra-ai/src/local.rs`; only the Settings button calls it (there is
no agent tool).

- **Files:** one pinned table in local.rs (URL, size, SHA-256). Size and hash are checked before a
  file is unpacked, made executable or run; a mismatch deletes it.
  - Engine: mistral.rs v0.9.5 (MIT). CPU build (x86_64; aarch64 ARMv8.0), or the CUDA 12.8 build on
    x86_64 with an NVIDIA card of compute capability 8.0, 8.6, 8.9, 9.0, 10.0 or 12.0 (Ampere or
    newer).
  - Model: Qwen3.5-2B Q4_K_M (1.28 GB, Apache 2.0), the default. Qwen3.5-4B (2.74 GB) is offered
    with 12 GB of RAM (MemTotal of 11 GiB or more) or one of those NVIDIA cards with about 6 GB.
- **Download:** its own path, not the provider gate (which follows no redirect): HTTPS only, hosts
  github.com, release-assets.githubusercontent.com, objects.githubusercontent.com, huggingface.co
  and `*.hf.co`. Resumable `.part` files in `~/.local/share/iskra/ai/`; free space is checked first
  (the files, four times the engine archive for unpacking, 500 MB). These are US companies, also
  with "European AI only" on, and the card says so. No text is sent in a download.
- **Engine:** `~/.config/systemd/user/iskra-local-ai.service`, on `127.0.0.1:1235` only. It is
  local, so allowed with "European AI only". Choosing another provider and saving stops it; Remove
  stops it and deletes the unit and the files.
- **Not tested yet with the real files:** the archive's layout; whether the engine loads this GGUF
  by itself or also fetches the original tokenizer and config from Hugging Face on first start (then
  those must join the pinned table); the CUDA build's libraries; a real answer, Polish, tool
  calling, RAM use and speed.

## What differs from the design

- **`stream()` returns the answer's content blocks**, in Anthropic's shape (thinking with its
  signature, text, tool calls), to be appended to the history. The Hub runs the tool loop itself,
  because it runs the tools. `Event::Failed` exists for callers that forward an `Err`; `stream()`
  returns the error and does not send it as an event.
- **`ask()` streams too:** there is one code path per wire format, so a quick answer is a streamed
  one that is collected. The 100k character cap stays in the apps.
- **One gate:** `iskra-ai/src/http.rs::request()` is the only function that sends a request. It
  checks cloud on/off and European AI only, reads the key, makes the call with no redirects, and
  removes the key from any error text.
- **Keys of loopback providers:** a key file is sent if there is one, local or not; only a provider
  that is not marked `local` must have one. A custom provider's key is optional.
- **European AI only** is true for a provider that is marked `local` with a loopback URL, for a
  European preset (Mistral AI) on its own host or on loopback, and for AI Plus when its `eu` is
  true. Anything else is refused before any network call, so Anthropic or OpenAI at a loopback
  address (a tunnel, a test stub) is refused too: only the name and the host decide, not the
  address alone.
- **Settings › AI** edits everything in memory and writes with one primary button, Save (ai.toml,
  then the keys). Test saves first. Models are listed from `GET /models` (loopback servers at
  once, the others when you press Test or Save); a provider without a list gets a "type a model id"
  field. With European AI only on, a non-European provider is greyed with the reason, and the
  pickers do not offer its models.
- **Coding agents:** goose's YAML is edited line by line (no YAML crate); JSON and TOML are parsed and
  written back with the other entries kept (JSON keeps its key order, TOML its comments).
  "Run" starts `cosmic-term` with the key in its environment only if "Use my Iskra key" is ticked.
  If cosmic-term is already running and takes the window itself, the key does not arrive and the
  agent uses its own login.
- **The terminal `ai` command** is `iskra-agent ai_ask` with the question and, when something is
  piped in, `text=@-` (iskra-agent reads stdin: no limit on the size of an argument). `ai.env` is
  imported once and renamed `ai.env.migrated`.
- **`iskra-agent ai_settings`** shows the AI switches and can turn `eu_only=true` on (never off: only Settings › AI turns it off).


## Where it stands (before P3)

Before P3, Iskra's AI was tied to Anthropic, in three separate places:

| Where | What it does | Provider |
|---|---|---|
| `apps/iskra-desktop/src/ai.rs` | The Hub's assistant. It streams, and it calls the desktop tools through iskra-agent | Anthropic Messages API only. It reads `~/.config/iskra/ai-key` itself |
| `apps/iskra-agent/src/ai.rs` (`ai_ask`) | One question, one answer, for the chips in Writer, Photos, PDF and Player | Anthropic only, same key file |
| `apps/iskra-tools/bin/ai` | The terminal `ai "question"` command | Already multi-provider: Anthropic, OpenAI, Gemini, OpenRouter, Groq, LM Studio, Ollama, custom. It uses its own `~/.config/iskra/ai.env`, and it isn't in the image |
| `iskra-agent mcp` | Desktop tools for an outside agent | Any MCP client. The docs only describe Claude Code (`claude mcp add iskra -- iskra-agent mcp`) |
| Settings › AI | One text field: "Paste your Anthropic API key" | Anthropic only |

So there are two key files, two request formats written three times, and one settings field that
only knows one provider.

## Goals

1. **One settings place:** Settings › AI. It chooses the provider and model for each job, stores
   the keys, connects coding agents, and has one switch for cloud use.
2. **Keys live only in `~/.config/iskra/`:**
   - one file per provider, `keys/<provider>`, mode 0600, in a 0700 folder;
   - never in `ai.toml`, the image, the repository, logs, command lines or another program's
     config file.
3. **One tool surface:** every model and every agent gets the same tools: iskra-agent's tool
   list, over its socket or over MCP.
4. **Local is a real option:**
   - Ollama, LM Studio, a llama.cpp server and mistral.rs work through one OpenAI-compatible
     adapter;
   - nothing is downloaded or started without asking (PLAN.md section 9).
5. **Two wire formats cover almost everything:**
   - Anthropic Messages;
   - OpenAI-compatible Chat Completions, which covers OpenAI, Gemini's OpenAI endpoint, Mistral,
     OpenRouter, Groq, Ollama, LM Studio, llama.cpp `server`, mistral.rs and vLLM.

   **Not doing:** a third format, or each vendor's own SDK.

## The config: `~/.config/iskra/ai.toml`

The file holds no secrets, but it is still written with mode 0600, because it shows which services
the user has.

```toml
# Which model does which job. "provider:model".
[use]
chat  = "anthropic:claude-opus-5-5"     # the Hub's assistant, with the desktop tools
quick = "anthropic:claude-haiku-5-5"    # ai_ask: chips in Writer, Photos, PDF, Player
# false: only providers marked local may be used; cloud ones show as "off".
cloud = true
# true: only European providers (EU headquarters and EU data processing) and local models.
eu_only = false

[[provider]]
id   = "anthropic"
kind = "anthropic"                        # anthropic | openai
url  = "https://api.anthropic.com/v1"
# The key is ~/.config/iskra/keys/anthropic.

[[provider]]
id    = "ollama"
kind  = "openai"
url   = "http://127.0.0.1:11434/v1"
local = true                              # no key; only loopback addresses count as local
tools = true                              # false if a probe shows the model cannot call tools

[[agent]]                                 # coding CLIs: see "Agents" below
id  = "claude-code"
mcp = true                                # Iskra's tools are registered with it
```

**Presets** are written when the user picks a provider, so they never type URLs.

They live in **one data table** in the code (`iskra-ai/src/providers.rs`, `PROVIDERS`). Nothing
else names a provider, so updating a country or a data location is a one-line change. Check each
row's facts against the provider's own terms before each release.

| Provider | Kind | URL | Key | HQ | Data processed | EU-only eligible |
|---|---|---|---|---|---|---|
| Anthropic | anthropic | `api.anthropic.com/v1` | yes | US | US (by default) | no |
| OpenAI | openai | `api.openai.com/v1` | yes | US | US | no |
| Google Gemini | openai | `generativelanguage.googleapis.com/v1beta/openai` | yes | US | US/global | no |
| Mistral AI | openai | `api.mistral.ai/v1` | yes | France | EU | **yes** |
| OpenRouter | openai | `openrouter.ai/api/v1` | yes | US | depends on the routed model | no |
| Groq | openai | `api.groq.com/openai/v1` | yes | US | US | no |
| Iskra AI Plus | pass-through | from `ai.toml` | sign-in token | n/a | from `/v1/info` | only if `/v1/info` says `eu: true` |
| Ollama (this computer) | openai | `127.0.0.1:11434/v1` | no | n/a | this computer | **yes** (loopback) |
| LM Studio (this computer) | openai | `127.0.0.1:1234/v1` | no | n/a | this computer | **yes** (loopback) |
| mistral.rs (this computer, Rust) | openai | `127.0.0.1:1235/v1` | no | n/a | this computer | **yes** (loopback) |
| Custom (OpenAI-compatible) | openai | as typed | optional | unknown | unknown | only if loopback |

**Models:**
- The model list comes from the provider's `GET /models`, with the user's key.
- If that fails, the user types a model id.
- Iskra never keeps its own model list for cloud providers, because those lists go stale.

**Migration** happens once, when the crate first loads:
- If `ai-key` exists and `ai.toml` does not, write the Anthropic preset, move the key to
  `keys/anthropic`, and delete `ai-key`.
- If `ai.env` exists (the shell tool's file), import its provider, model and key the same way,
  then rename it to `ai.env.migrated`.

## The code: one crate, `apps/iskra-ai`

`apps/iskra-ai` is a library with no UI and no async runtime. Like the other apps it has its own
lockfile, and other apps use it as a path dependency. It uses `ureq`, which is already in
iskra-agent.

```text
iskra-ai/src/
  lib.rs        Config::load/save, migrate(), Job { Chat, Quick }, pick(job) -> (Provider, model)
  keys.rs       read/write/remove ~/.config/iskra/keys/<id> (0600, folder 0700); nothing else touches keys
  anthropic.rs  Messages API: request, SSE stream -> Event
  openai.rs     Chat Completions: request, SSE stream -> Event; tool calls <-> Anthropic shape
  tools.rs      iskra-agent tool list -> JSON Schema for both formats
  probe.rs      GET /models, a 1-token test call, a tool-call test ("can this model use tools?")
```

The common shape is close to Anthropic's, because the Hub already keeps its history that way:

```rust
pub enum Event { Text(String), ToolCall { id: String, name: String, input: Value }, Done(Stop), Failed(String) }
pub enum Stop { End, ToolUse, MaxTokens, Refused }
pub fn stream(job: Job, system: &str, history: &[Value], tools: &[Value], on: &mut dyn FnMut(Event) -> bool) -> Result<Vec<Value>, String>;
pub fn ask(job: Job, prompt: &str, text: Option<&str>, images: &[PathBuf], json: bool) -> Result<Answer, String>;
```

**Who calls it:**

| Caller | Before | After |
|---|---|---|
| iskra-agent `ai_ask` | its own Anthropic client | `iskra_ai::ask(Job::Quick, …)` |
| iskra-desktop's Hub assistant | its own Anthropic client, reads the key | `iskra_ai::stream(Job::Chat, …)`, with tools from `iskra-agent tools --json`, as now |
| `iskra-tools/bin/ai` (shell) | its own curl code for each provider | `iskra-agent ai_ask prompt=…`. The shell script becomes a few lines, and `ai.env` goes |
| Writer, Photos, PDF, Player | `ai_ask` over the socket | Unchanged. They never see a provider or a key |

**Thinking and history:**
- Anthropic's thinking blocks stay in the history, as now: Opus rejects history that was edited.
- OpenAI-compatible providers get the same history with thinking blocks removed.
- A conversation is tied to the provider it started on. Switching provider starts a new
  conversation, and the panel says so.

## European AI only

**What the switch does:** "European AI only" in Settings › AI (and `ai_settings eu_only=true` in
iskra-agent) allows only:
- **providers that are both headquartered in the EU and process the data in the EU**; today that
  is Mistral AI (France), through its API;
- **models on this computer**, through any loopback provider: for example Mistral's open-weight
  models, or other open models in Ollama.

Dictation is already local (Whisper on the CPU), so the switch doesn't affect it.

**US providers are blocked even in their EU regions.** An EU-region host run by a US company is a
weaker, different promise: the company is still under US law. The UI says so in one line under the
switch. That option isn't offered under this switch.

**It is enforced in `iskra-ai`,** in the one function every request passes through, **before any
network call**. It isn't only greyed out in the UI.
- The Hub, Writer, Grid, Stage, the terminal `ai` command and every agent tool use `iskra-ai`, so
  all of them refuse a non-EU provider with the same message: "European AI only is on: <provider>
  is not a European provider. Choose Mistral or a local model in Settings › AI."
- A test proves that no request reaches a non-EU endpoint when the switch is on (SONNET-PLAN T3.8).

**AI Plus counts as European only when** its `/v1/info` reports `eu: true`, meaning the service
is hosted in the EU and routes to EU upstreams only. The client then sends `X-Iskra-EU-Only: 1` on
every request (SONNET-PLAN T9.5).

**In the installer:** AI is off after install (no `ai.toml`). Quick install and Advanced setup
show "AI: off until you turn it on in Settings", with an unticked box, "When I turn AI on, use
European AI only" (SONNET-PLAN T3.9).

## Iskra AI Plus (optional, later)

Iskra AI Plus is an optional paid subscription that works without the user's own key (SONNET-PLAN
P9).
- **To the client it is one more provider:**
  - the token is in `~/.config/iskra/ai-plus-token` (0600, through `keys.rs`);
  - it has the same tools and the same rules;
  - when the monthly quota is used up there is no silent fallback: the message points to the
    user's own key or a local model.
- **On the server:** a small Rust service (`services/iskra-ai-plus`) holds the upstream keys
  server-side, checks the user's token, counts usage, and passes requests through.
- **It is never required:** your own key and local models stay free and first-class.

## Agents (coding CLIs)

Iskra does not ship these agents (most are Node or Python, and every one has its own release
cycle). It **finds** them and **connects** them. The connection is iskra-agent's MCP server, so every
agent gets the same desktop tools.

| Agent | Found by | How Iskra's tools are registered | Key it can take from Iskra |
|---|---|---|---|
| Claude Code | `claude` on PATH | `claude mcp add --scope user iskra -- iskra-agent mcp` | `ANTHROPIC_API_KEY` |
| OpenAI Codex CLI (Rust) | `codex` | `[mcp_servers.iskra]` in `~/.codex/config.toml` | `OPENAI_API_KEY` |
| Gemini CLI | `gemini` | `mcpServers.iskra` in `~/.gemini/settings.json` | `GEMINI_API_KEY` |
| opencode | `opencode` | `mcp.iskra` in `~/.config/opencode/opencode.json` | the provider's own variable |
| goose (Rust) | `goose` | `extensions.iskra` in `~/.config/goose/config.yaml` | the provider's own variable |
| Any other MCP client | n/a | Settings shows the command `iskra-agent mcp` to copy | n/a |

**Rules:**
- Registering only adds an `iskra` entry, using the agent's own CLI where it has one. Iskra edits a
  config file only by parsing it and writing it back with that one key changed, and it keeps a
  `.bak` copy first.
- **Keys are never written into an agent's config.** "Use my Iskra key" passes the key in the
  environment, and only when Iskra starts the agent (the Hub's "Run in Claude Code" or "Run in
  Codex", or the terminal launcher). Otherwise the agent uses its own login.
- Settings shows each agent as found or not found, and connected or not, with a Connect /
  Disconnect button and a "Run" button that opens cosmic-term in the chosen folder.
- Until PLAN.md L2/L4 (task VMs) exist, a coding agent runs as the user, with no sandbox. Settings
  says so, in one line, next to Connect.

## Settings › AI (one page)

1. **Cloud AI:** on/off. Off means only local providers can be chosen, and every chip says
   "Local AI only".
2. **Providers:** one row per configured provider, with:
   - a status ("key saved", "no key", "running" or "not running" for local ones);
   - "Sends data to: api.openai.com" for cloud ones;
   - Add, Remove and Test buttons.

   Add opens the presets. A key field (password-style) saves to `keys/<id>`.
3. **Models:** two pickers, "Assistant (Hub)" and "Quick actions (apps)". Each lists the models of
   every usable provider, marks local ones, and gives a "Can use tools: yes/no" result from the probe.
4. **Coding agents:** the table above, as rows.
5. **Local models:** shows which local servers it finds. Nothing is installed from here in the
   first version: the row links to docs/AI.md. Shipping mistral.rs (Rust) as Iskra's own local
   engine needs our own signed repository (PLAN.md section 11), so it comes after that.

Per DESIGN.md, AI controls use the ember tint, and nothing on the page is a primary ember button
except Save.

## Safety and privacy

- Only `keys.rs` reads key files. The key goes into one HTTP header, to the URL of the provider it
  belongs to.
- **Redirects:** the HTTP client follows none (`max_redirects(0)`), so a redirect can't carry the
  key to another host.
- **Local means loopback only:** a provider counts as local only if its URL is a loopback address.
  A LAN address counts as cloud.
- **No telemetry:** with no `ai.toml` there are no AI calls at all, and nothing is configured by
  default.
- Errors never echo a key. The tests check this: a fake key must not appear in any error string.
- Tool calls from any model go through iskra-agent's tools. Their confirmation rules stay the same,
  whichever model asked.

## Tests (run in the OrbStack Arch chroot, no network)

- `cargo test` in `apps/iskra-ai`:
  - both adapters parse recorded SSE streams in `tests/fixtures/`, with text, tool calls and a
    refusal;
  - tool schemas convert both ways;
  - migration from `ai-key` and from `ai.env`;
  - key files are 0600;
  - errors never contain the key.
- A local stub server (a `std::net::TcpListener` in the test) answers like OpenAI and like
  Anthropic. `ask` and `stream` run against it end to end.
- In a QEMU VM (OrbStack), with Ollama replaced by the same stub on 127.0.0.1:11434:
  - Settings › AI picks "Ollama";
  - the Writer chip "Shorten" returns the stub's text;
  - the screenshot shows it.
