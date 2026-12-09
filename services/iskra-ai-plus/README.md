# iskra-ai-plus

The server of **Iskra AI Plus**, the optional subscription (docs/AI.md, SONNET-PLAN P9). It is a
small Rust program (axum, rustls; no OpenSSL, no C database). It is **not** part of the OS image.

What it does: checks a user's token, counts a monthly quota, adds the upstream provider's key, and
passes the request through (streaming too). It stores no prompts and no answers. Bring-your-own-key
and local models never need it.

**Status: not deployed, never run against a real provider.** Tests use fake keys and a mock upstream.
Deploying it is the maintainer's step, after the outside security review (PLAN.md section 11) if real
customers will pay.

## Run it here, with fake keys

```sh
# a mock upstream is not included: this only shows the service starting and /v1/info
export ISKRA_PLUS_DATA=/tmp/iskra-plus-data
export ANTHROPIC_API_KEY=sk-test-not-a-key
cargo run --release
curl http://127.0.0.1:8787/v1/info
```

In the OrbStack VM (Arch chroot, shared lock): `orb -m r1-build sudo /home/mattryznar/iskra/services/iskra-ai-plus/dev.sh test`
(also `build` and `tree`, which lists the dependencies: there must be no `openssl-sys` and no `aws-lc-sys`).

## Settings

From the environment, or a file (`ISKRA_PLUS_SECRETS=/path`, `KEY=value` lines, mode 0600; the
environment wins). Keys are read once at start and never logged or returned.

| Name | Meaning |
|---|---|
| `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `MISTRAL_API_KEY` | Upstream keys. Anthropic serves `/v1/messages`; OpenAI and Mistral serve `/v1/chat/completions` and `/v1/audio/transcriptions`. Only Mistral counts as European. |
| `ISKRA_PLUS_ANTHROPIC_URL`, `…_OPENAI_URL`, `…_MISTRAL_URL` | Override an upstream's base URL (tests; a gateway). |
| `ISKRA_PLUS_EU_HOSTED=1` | You run this service in the EU. `/v1/info` says `eu: true` only if this is set **and** a Mistral key exists. |
| `ISKRA_PLUS_DATA` | Folder for `events.jsonl` (subscriptions, hashed tokens) and `usage-YYYY-MM.jsonl`. Default `./data`. Back it up. |
| `ISKRA_PLUS_URL` | The public address, no trailing slash: used in sign-in links. |
| `ISKRA_PLUS_BIND` | Listen address, default `127.0.0.1:8787`. There is no TLS here: put a TLS-terminating reverse proxy in front. |
| `ISKRA_PLUS_QUOTA_TOKENS`, `ISKRA_PLUS_QUOTA_AUDIO_SECS` | Monthly limits per user (input + output tokens; transcription seconds). Defaults 3,000,000 and 7,200. Months are UTC. |
| `ISKRA_PLUS_WEBHOOK_SECRET` | The billing webhook's signing secret. Without it the webhook answers 503. |
| `ISKRA_PLUS_CHECKOUT_URL`, `ISKRA_PLUS_PORTAL_URL` | The payment provider's hosted checkout and customer portal links (shown by `/v1/info`). The service holds no card data. |
| `ISKRA_PLUS_MODEL_CHAT`, `ISKRA_PLUS_MODEL_QUICK` | Model ids the apps use first (in `/v1/info`). |

## Endpoints

- `POST /v1/messages`, `POST /v1/chat/completions`, `POST /v1/audio/transcriptions`: pass-through. Header
  `Authorization: Bearer <token>` or `x-api-key: <token>`. 401 bad token, 403 `subscription_inactive`,
  402 `quota_exceeded` with `resets`. With `X-Iskra-EU-Only: 1` only an EU upstream is used, else 503
  `eu_only_unavailable`. There is never a fallback to another provider.
- `GET /v1/usage` (token), `GET /v1/info`, `POST /v1/signout` (token).
- `POST /v1/device`, `POST /v1/device/token`, `GET|POST /device`, `GET|POST /device/confirm`: device sign-in.
- `POST /webhook/billing`: Paddle's signature (`Paddle-Signature: ts=…;h1=…`, HMAC-SHA256 over `ts:body`),
  compared in constant time; older than 5 minutes is refused. The event must carry the customer's email
  (`data.customer.email`, or `data.custom_data.email`): set it when creating the checkout.

## Email

`signin::Mailer` is a trait. This build has only `LogMailer`, which **prints the link to stderr**
(development only). Before deploying, add a real sender (SMTP or a mail API) and use it in `main.rs`.

## Not done, on purpose

Lemon Squeezy's signature (no timestamp: add it with an event-id check if you pick that provider),
rate limits on `/v1/device` beyond a cap, fsync per usage line, TLS, and a models list.
