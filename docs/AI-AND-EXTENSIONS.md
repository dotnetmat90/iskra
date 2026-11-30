# Plan: extensions, the Iskra agent, AI usage, local speech

Draft, 2026-11-28. **[PLAN.md](PLAN.md) decides order and scope** (version 1: section 4.5);
this file has the details, most of them for later. Everything here is Rust, like the rest of Iskra (see design/apps.html).

## 1. Extensions (in the spirit of Omarchy)

Omarchy makes a desktop easy to reshape: one menu to install things, themes switched in one step,
small scripts and hooks anyone can share. Iskra does the same with one extension format.

**An extension is a folder** (or a git repository) with `iskra-extension.toml`:

```toml
name = "nord-theme"
version = "1.0.0"
description = "Nord colours for panel, windows and terminal"
provides = ["theme"]            # theme | panel-applet | command | agent-tool | hook | settings-page
permissions = []                # e.g. ["files:~/Notes", "net:api.github.com"]; shown before install
```

What extensions can add:

| Kind | Example | How it runs |
|---|---|---|
| Theme | colours, wallpaper, icon set, window style, terminal palette | data only (TOML, images) |
| Command bar command | “Convert video”, “Open GitHub PR” | WebAssembly module |
| Panel applet | weather, CPU graph, pomodoro | WebAssembly module, draws through a small UI API |
| Agent tool | “search my notes”, “create Jira ticket” | WebAssembly module, exposed to the agent as an MCP tool |
| Hook | on login, on theme change, on new file in Downloads | WebAssembly module |
| Settings page | options for the extension | declared in the manifest, rendered by Settings |

- **Sandbox:** extensions run as WebAssembly in a pure-Rust runtime (`wasmi`), inside their own Redox
  namespace. They see only the schemes their manifest lists, so an extension can't read files or reach the network
  without permission. This is where Redox's microkernel design pays off.
- **Install and manage:** the Store's Extensions tab, `iskra ext install <git-url>`, or the command bar
  (“install extension …”). Updates come from git tags; one-click disable and remove.
- **Themes switch live,** like Omarchy's theme menu: panel, windows, terminal, wallpaper and login
  screen change together.
- **Starter set:** 3 themes, weather applet, system-monitor applet, “screenshot to text” command,
  notes search agent tool.

## 2. The Iskra agent (`iskra-agent` daemon)

One background service that every part of the desktop talks to (command bar, voice, Files, Terminal,
selected-text toolbar, extensions). The `ai` command becomes a client of it.

**Providers: anything should work.** Settings → AI and voice; keys stored encrypted in the user's
keyring file. A provider is one of a few protocol adapters plus a base URL, key and model list, so new
services need no code:

| Adapter | Covers |
|---|---|
| OpenAI (Chat Completions and Responses API) | OpenAI, OpenRouter (hundreds of models, one key), Groq, Together, Mistral, DeepSeek, xAI, Fireworks, Perplexity, Azure OpenAI, LM Studio, Ollama, vLLM, llama.cpp server, LiteLLM, any company gateway with a custom URL |
| Anthropic Messages | Anthropic API, and gateways that speak it (e.g. AWS Bedrock or Vertex proxies) |
| Google Gemini | Gemini API, Vertex AI |
| Ollama native | model pull/list from Settings, for a local or LAN Ollama |
| Extension | an extension can add its own adapter for anything else |
| Claude subscription (Pro/Max) | see below |

- Presets for the common services fill in the URL; “Custom” takes any URL, header and model name.
- Model lists are fetched from the provider (`/models`) where it offers one, with capability tags
  (tools, vision, context size, price) so the agent can pick a suitable model per task.
- Several providers at once, with a default per task (quick edits, coding, long answers, vision) and
  automatic fallback to the next provider if one fails or hits its limit.

**Any REST API as agent tools:** import an OpenAPI (Swagger) spec by URL or file and each operation
becomes a tool the agent can call, with the same per-tool permissions (e.g. your company's API, GitHub,
a home-automation server).

**Claude subscription.** Anthropic lets Pro/Max subscriptions be used through its own apps (Claude,
Claude Code), not through third-party programs, so Iskra must not reuse subscription logins itself.
Two allowed ways to use a subscription:
1. **Hand off to Claude Code on another computer** you own (e.g. your Mac): the agent sends the task
   over SSH (`ssh mac claude -p "…"`) and streams the answer back. Iskra never handles the token.
2. **Claude Code on Iskra itself** once Node.js runs on Redox (not yet; research).
Before building this, re-check Anthropic's current terms; if they allow a supported sign-in for
third-party apps by then, add it as a provider.

**Agent abilities:**
- Tools through MCP (Model Context Protocol, Rust SDK `rmcp`): files, terminal, settings, apps,
  calendar/reminders, plus tools from extensions and any MCP server you add by URL.
- Permissions per area (Ask / Allow / Off), shown as the permission cards in the design; every action
  is logged and can be undone where possible (files go to Trash, settings keep the previous value).
- Runs in its own Redox namespace: it can only reach what you granted.
- Routing: a small local model for quick things (rewrite, summaries), the cloud for hard tasks,
  always asking first when “Use cloud for hard questions” is on.

## 3. AI usage

Settings → AI and voice → **Usage**, plus a small panel indicator.

- Per day, per provider, per model, per app (command bar, Files, Terminal, extensions): requests,
  input/output tokens, estimated cost (price table per model, editable).
- Budgets: monthly limit per provider with a warning at 80% and a hard stop option.
- Rate limits: shows remaining requests/tokens where the provider reports them in response headers.
- Local models show tokens and time, with no cost.
- Stored locally in `~/.local/share/iskra/usage.redb` (`redb`, pure Rust); export as CSV. Nothing is
  sent anywhere.

## 4. Local speech

| Part | Plan | Status |
|---|---|---|
| Speech to text | Whisper running locally via `candle` (pure Rust), quantized models: tiny/base (fast) and small (better); English and multilingual | build first; CPU only on Redox, measure speed on real hardware (emulation is far too slow to judge) |
| Microphone | capture from Redox's audio stack | research: Redox audio input support is limited; may need driver work in `ihdad` |
| Voice activity | simple energy-based detector in Rust, push-to-talk first | build with STT |
| Wake word (“Hey Iskra”) | small keyword model in `candle` | after push-to-talk works |
| Text to speech | pure-Rust TTS is immature; start with an optional network TTS (your own server), keep looking for a local Rust engine | research |

Audio never leaves the computer for speech recognition. If the computer is too slow, Settings offers
“run Whisper on another machine on my network” as an explicit choice, never a silent fallback.

## 5. Developer setup wizard

Iskra's own apps are Rust-only, but developers need Linux tools (Docker, Node, Python, databases).
The wizard sets up a **Linux VM inside Iskra**, running on Iskra's own hypervisor (`iskra-vmm`,
HYPERVISOR.md, which already boots Linux guests), so Linux software never has to be ported.

**Wizard steps** (Settings → Developer, or “set up development” in the command bar):

1. **What do you build?** Web (Node), Python, Rust, Go, Java, containers, databases. Multi-select;
   it decides what gets installed.
2. **Linux:** Debian (default) or Alpine; size of disk, memory and CPUs, with sensible defaults.
3. **Containers:** Docker Engine (default) or Podman, plus Compose. Optional: a local Kubernetes
   (k3s), registry login.
4. **Your files:** share folders between Iskra and the VM (e.g. `~/projects`), so the editor runs on
   Iskra and builds run in Linux.
5. **Network:** forward ports to Iskra automatically (open `localhost:3000` on Iskra and it reaches the
   container), SSH key generated and added, optional VPN.
6. **Git and accounts:** name/email, SSH key upload to GitHub/GitLab, credential helper.
7. **Review and create:** shows exactly what will be downloaded and installed, then builds the VM with
   a progress view; takes a few minutes.

**After setup:**
- Terminal gets a “Linux” profile that opens a shell in the VM; `docker`, `node`, `python` typed on
  Iskra run there transparently.
- Panel tray icon for the VM: start, stop, resource use, running containers.
- Files shows the VM's files and a Containers place (logs, start/stop, open port in Web).
- The agent can use the VM through tools (run tests, read logs, restart a container) with the usual
  permission cards; developer extensions can add templates (e.g. “Rust + Postgres”).
- Snapshots before risky changes; one-click reset.

**Alternative:** “Use an existing machine”, which connects the same Terminal profile, ports and agent tools to a
Linux box or cloud VM over SSH, for computers where the hypervisor isn't available (no AMD-V/VT-x).

**Depends on:** hypervisor steps for virtio disk, network and shared folders, a guest image builder
and the SSH client in Rust (`russh`).

## Order

1. `iskra-agent` with the protocol adapters, presets and custom URL, permissions, usage log
   (replaces the `ai` script).
2. Settings → AI and voice + Usage pages.
3. Extension format, `wasmi` runtime, themes first, then commands, agent tools and OpenAPI import;
   Store tab.
4. Local Whisper (push-to-talk) and microphone support.
5. Developer wizard: “use an existing machine” over SSH first, then the local Linux VM once the
   hypervisor has virtio disk, network and shared folders.
6. Claude Code hand-off over SSH.
7. Wake word, text to speech.
