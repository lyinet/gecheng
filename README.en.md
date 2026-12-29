<p align="center">
  <img src="assets/banner.svg" alt="Gecheng isometric pixel-city banner" width="100%">
</p>

<p align="center">
  <a href="https://github.com/lyinet/gecheng/blob/main/LICENSE"><img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green.svg"></a>
  <a href="VERSION"><img alt="Package version 0.0.1.0" src="https://img.shields.io/badge/package-0.0.1.0-blue.svg"></a>
  <a href="docs/roadmap.md"><img alt="0.0.14.0 complete" src="https://img.shields.io/badge/development-0.0.14.0%20complete-teal.svg"></a>
  <img alt="Platform macOS arm64" src="https://img.shields.io/badge/platform-macOS%20arm64-lightgrey.svg">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB.svg">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.100.1-dea584.svg">
  <img alt="Three.js" src="https://img.shields.io/badge/Three.js-rendering-black.svg">
  <img alt="Status in development" src="https://img.shields.io/badge/status-in%20development-orange.svg">
</p>

<p align="center"><a href="README.md">简体中文</a> ｜ <strong>English</strong></p>

# GECHENG

Gecheng is a lightweight city builder for macOS. Lay roads, zone districts and connect utilities on a 64×64 map to give residents homes and jobs. At the end of each month, review the budget and use the pollution and land value layers to find neighborhoods that need attention.

> **0.0.14.0 is complete.** Local playtest metrics stay on the device in `playtest-metrics.json` with zero network reporting. The Settings drawer's "Export diagnostics" action lets the player choose a location through the system save dialog, using osascript on macOS and zenity on Linux, then exports a ZIP diagnostic archive containing a version manifest, redacted numbered logs (no logs in HTTP mode), save checksums without slot names and playtest metrics. The export scans before writing and aborts without leaving a file when a match is found. Success, cancellation, scan abort and failure all use fixed notices. See the [local playtest metrics and diagnostic export IPC notes](docs/ipc-v0.0.14.0.md).
>
> **0.0.13.1 is complete.** The desktop app and `sim_http` show local headlines and proposals first. Opening the opinion drawer or council card fetches the latest text. The app checks up to three more times for rewrites while either panel is open and stops when both close. If the model is unavailable or the request fails, the local text stays visible. See the [background rewrite API notes](docs/ipc-v0.0.13.1.md).
>
> **[0.0.13.0 Language model gateway and online city advisor](docs/ipc-v0.0.13.0.md) is complete and playable from source.** Open Settings → AI Model to choose a provider or enter a custom endpoint. Save your API key, test the connection to see its latency, check today’s usage or clear the key in one click.
> Once your city reaches 100 residents at month-end (MS1), open the AI Advisor and ask a question in your own words. The advisor uses your configured model. If a request fails, it quietly falls back to local rules and shows the specific reason, such as an authentication failure or a timeout, in the mode badge.
>
> No installer has been released yet. The package version in [`VERSION`](VERSION) remains `0.0.1.0`.

## Features

Status reflects the current source tree. To see why a home hasn't upgraded, open the building inspector. It breaks the happiness score down into taxes, utilities, pollution, employment, parks and policy.

| Feature | Description | Status |
| :--- | :--- | :--- |
| Launch lobby | [`0.0.8.0`](docs/ipc-v0.0.8.0.md) Name a new city, continue your most recent city or load a save slot. The HUD shows the city name. Returning to the lobby with unsaved progress requires confirmation. | ✅ Implemented |
| Preset maps | Coastal Plain (滨海平原) and River Valley (河谷盆地) use deterministic terrain generation. The map renders water and mountains separately. Hover hints flag these tiles as unbuildable, and the game rejects attempts to build on them. | ✅ Implemented |
| Starter checklist | [`0.0.9.1`](docs/browser-acceptance.md#0091-起步清单) Follow the collapsible checklist at the top left of the map. Lay a road → build a power plant and a water tower → zone R / C / I → grow past 100 residents → earn your first monthly profit. Each step gets a check mark automatically. Skip anytime. Your browser remembers when you skip or collapse the checklist. It stays hidden in the lobby. | ✅ Implemented |
| Core loop | Lay roads, zone residential, commercial and industrial districts, and track occupancy, jobs and demand. Taxes accrue each tick and appear in the monthly budget. | ✅ Implemented |
| Power & water | `0.0.2.0–0.0.3.0` Roads and power lines carry electricity. Water towers supply buildings along roads. Check coverage on the map. Homes get priority during shortages. | ✅ Implemented |
| Fiscal management | [`0.0.4.0`](docs/ipc-v0.0.4.0.md) Set tax rates by zone and fund utilities. Deficit warnings flag trouble, and emergency aid is available once per city at bankruptcy. City restart awaits a unified reset across HTTP, Tauri and `SimBridge`. | ✅ Implemented |
| Environment & happiness | [`0.0.5.0`](docs/ipc-v0.0.5.0.md) Build pocket parks, check pollution and land value layers, monitor citywide happiness and inspect buildings for upgrades, abandonment and recovery. | ✅ Implemented |
| Heatmaps & alerts | [`0.0.9.0`](docs/ipc-v0.0.9.0.md) Use the 48px strip on the left to switch between power, water, land value and pollution heatmaps and view their legends. With any layer active, buildings appear as opaque white models at 0.35× their normal height. The top-right strip groups alerts by type under [simulation rules §15](docs/sim-rules.md#15-条件预警阈值p0-23). “Locate” centers the camera on the affected tile for building alerts and opens the finance drawer for a fiscal deficit. | ✅ Implemented |
| Population milestones | [`0.0.10.0`](docs/ipc-v0.0.10.0.md) At month-end, reaching 100, 300, 800 and 1,500 residents triggers MS1–MS4. A banner lists each new grant and reward. The completed starter checklist shows the next population target. | ✅ Implemented |
| Compute centers | Unlock at 300 residents. For a full month of operation, the first center earns ¥1,500 in AI surtax, the second ¥1,050 and each additional center ¥750. Upkeep continues during outages. | ✅ Implemented |
| AI automated factories | Unlock at 800 residents. Each operating factory adds 10 jobs and displaces up to 60 industrial jobs. Compare raw industrial jobs, displaced jobs and effective citywide jobs with unemployment in the inspector. | ✅ Implemented |
| AI city advisor | [`0.0.11.0`](docs/ipc-v0.0.11.0.md) After reaching MS1, click “AI 顾问”. The right-hand drawer shows the “本地规则模式” (local rules) badge and three preset questions about bottlenecks, taxes and cash flow, or expansion sites. Each answer includes up to three action cards. Compare current and proposed tax rates and utility funding, then confirm or ignore each draft. A draft can take effect only once. It expires after 3 game months (900 ticks) or becomes invalid when you switch cities. Click “定位查看” to fly to a recommended site (cyan outline) or an alert hotspot (orange-red outline). You can switch or clear highlights and keep them visible over heatmaps. | ✅ Complete |
| Trending topics and council proposals | [`0.0.12.0`](docs/ipc-v0.0.12.0.md) Each issue in Citizen Opinion features two or three local headlines. A badge and a three-second notice announce new proposals. After a vote, the top bar immediately shows active policies and the months remaining. Loading a save restores active policies and discards pending proposals. | ✅ Done |
| Free-form advisor questions | [`0.0.13.0`](docs/ipc-v0.0.13.0.md) Ask questions such as “How can I improve the power supply?” The advisor uses local rules if no model is configured. Online requests have an eight-second deadline. Switching cities or loading a save discards answers from the previous session. | ✅ Done |
| Saves | [`0.0.7.0`](docs/ipc-v0.0.7.0.md) provides three manual slots, `slot-1..slot-3`, autosaves every five minutes, skips unchanged progress and keeps up to five autosaves. A corrupt save offers an explicit “Restore latest autosave” fallback, and unsaved progress triggers close confirmation. The [`0.0.6.0`](docs/ipc-v0.0.6.0.md) single-slot interface remains compatible. | ✅ Implemented |

Design goals include offline play, zero telemetry and an installer under 25 MB. The city uses a fixed isometric view and procedurally generated buildings.

## Roadmap at a glance

The [full roadmap](docs/roadmap.md) includes acceptance criteria for each milestone. The AI city advisor passed [end-to-end tests in both Mock and Rust core HTTP modes](tests/e2e/specs/v00110-advisor.spec.ts).

| Phase | Milestones | Status | Scope |
| :--- | :--- | :--- | :--- |
| Core loop | 0.0.0.1–0.0.0.4 | ✅ Done | Roads, housing, residents and monthly taxes |
| Subsystems | 0.0.1.0–0.0.10.0 | ✅ Implemented | Commerce, industry, jobs, utilities, finance, environment, happiness, multiple-slot manual save/load, autosave, corrupt-save recovery, the launch lobby, preset maps, heatmaps, alerts, the starter checklist, population milestones and AI buildings. |
| AI city advisor (local rules) | [0.0.11.0](docs/ipc-v0.0.11.0.md) | ✅ Complete | Local diagnostic rules A01–A20, financial draft previews and single-use confirmation, command replay, tile highlights and camera movement. |
| Trending topics and council proposals (local templates) | [0.0.12.0](docs/ipc-v0.0.12.0.md) | ✅ Done | 12 proposal templates, 44 headline templates, current and past issues, two-option votes, automatic shelving, temporary policies, saves and replay. |
| Language models | [0.0.13.0](docs/ipc-v0.0.13.0.md)–[0.0.13.1](docs/ipc-v0.0.13.1.md) | ✅ 0.0.13.1 complete | OpenAI-compatible gateway, model settings, free-form advisor questions, local fallback, daily request limits and per-city token budgets. Headline and proposal rewrites run one at a time and share the B6 limit of 15 remote calls per rolling hour. The shell discards stale replies. |
| Polish & playtest prep | 0.0.14.0–0.0.14.2 | ✅ 0.0.14.0 complete | Playtest metrics and diagnostic export are complete. Next are balance, visual and control polish. |
| MVP test release | 0.1.0.0 | Planned | Distribute a macOS arm64 installer to early testers once all checks pass |

## Tech stack & architecture

| Layer | Choice |
| :--- | :--- |
| Desktop shell | Tauri 2 targeting macOS arm64 |
| Simulation core | Rust `sim-core` runs a deterministic simulation at a fixed timestep with no file or network I/O |
| Rendering & UI | Three.js orthographic isometric rendering and a React HUD that reads state and sends commands through `SimBridge` |
| Types | Rust `sim-protocol` uses ts-rs to export a checked-in `generated.ts` |
| Toolchain | Rust, TypeScript, pnpm workspace and Vite (port 1420) |

```mermaid
flowchart LR
    UI["React + Three.js"] --> BR["SimBridge"]
    BR -->|Desktop| IPC["Tauri IPC"]
    BR -->|?backend=http| HTTP["sim_http"]
    BR -->|?e2e=1| MOCK["MockSimBridge"]
    IPC --> CORE["sim-core"]
    HTTP --> CORE
```

See the [architecture](docs/tech-architecture.md), [simulation rules](docs/sim-rules.md) and [project overview](docs/final-plan.md). IPC notes cover [local playtest metrics and diagnostic export](docs/ipc-v0.0.14.0.md), [background rewrites for headlines and council proposals](docs/ipc-v0.0.13.1.md), [AI model settings and free-form advisor questions](docs/ipc-v0.0.13.0.md), [trending topics and council proposals](docs/ipc-v0.0.12.0.md), the [AI city advisor](docs/ipc-v0.0.11.0.md), [population milestones and AI buildings](docs/ipc-v0.0.10.0.md), [heatmaps and alerts](docs/ipc-v0.0.9.0.md), the [launch lobby and preset maps](docs/ipc-v0.0.8.0.md), [multiple slots, autosave and corrupt-save recovery](docs/ipc-v0.0.7.0.md), [single-slot save/load](docs/ipc-v0.0.6.0.md) and [environment and happiness](docs/ipc-v0.0.5.0.md).

## Versioning (four segments, A.B.C.D)

- Milestones start at `0.0.0.1`. A patch increments D, a minor version increments C and a major version increments B. Each bump resets the following segments to zero. A is reserved for a formal release.
- The root [`VERSION`](VERSION) file sets the package version. Cargo, npm and Tauri use `A.B.(C×1000+D)` (C ≤ 64, D ≤ 999), so `0.0.1.0` maps to `0.0.1000`. The UI and logs show all four segments.
- Features on `main` can advance ahead of the package version. Release tags follow `v<A.B.C.D>`. See [`docs/iterations`](docs/iterations) for iteration notes.

## Build & verification

Install Node.js, pnpm 10 and Rust 1.100.1 as pinned in [`rust-toolchain.toml`](rust-toolchain.toml). Desktop development also requires the Tauri 2 system dependencies.

```bash
git clone https://github.com/lyinet/gecheng.git
cd gecheng
pnpm install
pnpm dev              # Start Vite and the Tauri desktop window
```

Run these commands as needed from the repository root.

```bash
pnpm exec playwright install chromium   # Install Chromium before the first browser test
pnpm typecheck                         # Check workspace types
pnpm check                             # Select a gate based on the version change
pnpm check:full                        # Full local gate, including browser and core performance tests
pnpm package:build                     # Build an arm64 installer locally on macOS
```

### Verification results for 0.0.6.0

| Check | Verified result |
| :--- | :--- |
| Rust workspace (`cargo test --workspace`) | 442 passed, 0 ignored |
| Vitest (`pnpm test:unit`) | All 267 tests passed across 26 files |
| Playwright default (`pnpm exec playwright test`) | 84 discovered, 80 passed, 4 HTTP-only tests skipped |
| Playwright with the Rust core (`SIMCITY_BROWSER_HTTP=1`) | 12 tests across the three files below: 11 passed, 1 skipped (the Mock-only save-failure injection test) |

The release build measured p95 save latency at 12.162 ms and p95 load latency at 5.032 ms for a mid-sized city on Linux x86_64. The roadmap-required M4 machine has not been remeasured. The corruption fuzz smoke test covers 250 cases with fixed seed `0x00600019c0def00d`. `pnpm check:full` passed. With `SIMCITY_SIMCLI_CMD` unset, the gate marked F1 as pending integration and did not run its S1–S6 scenarios. A full run with the Rust core (`SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test`) discovered 84 tests: 83 passed and 1 skipped.

### 0.0.7.0 Verification notes

This milestone adds Mock and real-kernel browser coverage for multiple slots, autosave, corrupt-save
recovery and unsaved progress, plus a close-guard regression test in
`tests/unit/v0070-save-slots-ui.test.ts`. The inter-round gate commands are as follows.

```bash
pnpm typecheck
pnpm test:unit
pnpm exec playwright test \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts
```

### Verification results for 0.0.8.0

| Check | Verified result |
| :--- | :--- |
| `pnpm check:full` | Passed (full tier) |
| Rust workspace (`cargo test --workspace`) | 489 passed, 0 failed, 0 ignored |
| Vitest (`pnpm test:unit`) | All 326 tests passed across 31 files |
| Playwright default (`pnpm exec playwright test`) | 94 discovered, 90 passed, 4 HTTP-only tests skipped |
| Lobby and preset maps, Mock (`tests/e2e/specs/v0080-lobby-maps.spec.ts`) | 6 passed |
| Lobby and preset maps, Rust core HTTP (`SIMCITY_BROWSER_HTTP=1` with `SIMCITY_SAVE_DIR`) | 6 passed |
| Full Playwright run with the Rust core (`SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test`) | 94 discovered, 93 passed, 1 skipped |

`VERSION` remains `0.0.1.0`. `SAVE_SCHEMA_VERSION` is 2 and `ENGINE_RULES_VERSION` is 5. With `SIMCITY_SIMCLI_CMD` unset, the gate marked F1 as pending integration.

### Verification results for 0.0.9.0

| Check | Result |
| :--- | :--- |
| `pnpm check:full` | Passed (full tier) |
| Rust workspace (`cargo test --workspace`) | 53 test suites, 503 passed, 0 failed, 0 ignored |
| Vitest (`pnpm test:unit`) | 33 files, 354 passed, 0 failed |
| Playwright default (Mock) | 98 discovered, 94 passed, 4 HTTP-only tests skipped |
| [Heatmaps and alerts](tests/e2e/specs/v0090-heatmap-alerts.spec.ts), Mock | 2 passed |
| Heatmaps and alerts, Rust core HTTP | 2 passed |
| Full Playwright run with the Rust core (`SIMCITY_BROWSER_HTTP=1`) | 98 discovered, 97 passed, 1 skipped |

`VERSION` remains `0.0.1.0`. `SAVE_SCHEMA_VERSION` is 2 and `ENGINE_RULES_VERSION` is 5.

### Verification results for 0.0.9.1

| Check | Result |
| :--- | :--- |
| `pnpm check:full` | Passed (full tier) |
| Rust workspace (`cargo test --workspace`) | 53 test suites, 503 passed, 0 failed, 0 ignored |
| Vitest (`pnpm test:unit`) | 35 files, 389 passed, 0 failed |
| Playwright default (Mock) | 102 discovered, 98 passed, 4 HTTP-only tests skipped |
| [Starter checklist](tests/e2e/specs/v0091-starter-checklist.spec.ts), Mock | 4 passed |
| Starter checklist, Rust core HTTP | 4 passed |
| Full Playwright run with the Rust core (`SIMCITY_BROWSER_HTTP=1`) | 102 discovered, 101 passed, 1 skipped |

`VERSION` remains `0.0.1.0`. `SAVE_SCHEMA_VERSION` is 2 and `ENGINE_RULES_VERSION` is 5.

### Verification results for 0.0.10.0

Verified on the host with `VERSION = 0.0.1.0`, `SAVE_SCHEMA_VERSION = 2` and `ENGINE_RULES_VERSION = 5`.

| Check | Result |
| :--- | :--- |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `pnpm typecheck` | All passed |
| `cargo test --workspace` | 56 test suites, 535 passed, 0 failed, 0 ignored (including the committed full-build fixture check) |
| `pnpm test:unit` | 36 files, 417 passed, 0 failed |
| `pnpm check:full` | All steps 1–11 and F1–F4 passed at the full tier. F3 measured 25 µs per tick on average and 177 µs maximum for `opening_standard`. F4 took 997 ms of wall time for 10 game years. |
| Playwright (Mock) | 108 discovered, 104 passed, 4 HTTP-only tests skipped |
| Playwright (`SIMCITY_BROWSER_HTTP=1`) | 34 tests across 8 real-kernel suites: 28 passed, 6 Mock-only skipped, 0 failed (including the [population milestones and AI buildings suite](tests/e2e/specs/v00100-milestones-ai.spec.ts)) |
| S5 first compute center | With full utilities, the center operated for 300/300 ticks and earned 82,000 cents (¥820) net per month. Including 45% of power plant construction and upkeep, payback took 22.68 months, meeting the 12-month minimum. |
| S2 initial run (record only) | With seed 1 over 30 months of `opening_standard`, month 1 reached 360 residents and `milestone=3` (MS1 and MS2). Month 2 reached 800 residents and `milestone=7` (adding MS3). |

The [fully built fixture](tests/fixtures/fullbuild.simsave) (716 KB) uses Coastal Plain (`coastal_plain`). It occupies 2991/3216 buildable tiles (93% against a 90% minimum). All 642 residential, 242 commercial and 11 industrial tiles are level 3. Two compute centers and two AI automated factories operate with `jobs_ai=60` and `milestone_mask=15` (MS1–MS4). There are no power or water shortages.

`state_hash=fa1a9f7da6bd6f610d059de44c5598757df9d92c06806991fff1a00558ab36d2`

The [fixture benchmarks](docs/ipc-v0.0.10.0.md#满建夹具与跑批) used a **Linux x86_64 release build**. No M4 measurements were taken.

| Metric | Measured | Threshold |
| :--- | :--- | :--- |
| 3,600 ticks from the fixture (1 game year) | Mean 0.738 ms (738 µs), maximum 1.884 ms (1,884 µs) | Mean ≤ 2 ms, maximum ≤ 8 ms |
| Save including readback verification | p95 12.254 ms, maximum 12.572 ms | < 30 ms |
| Load including full validation | p95 8.481 ms, maximum 8.489 ms | < 30 ms |

Run the population milestones and AI buildings suite in Mock mode with the following command.

```bash
pnpm exec playwright test tests/e2e/specs/v00100-milestones-ai.spec.ts
```

### Verification results for 0.0.11.0

The [advisor E2E suite](tests/e2e/specs/v00110-advisor.spec.ts) covers the MS1 unlock, A02 utility funding, A01 taxes, ignoring drafts, double-clicking confirm, reopening previews, draft expiry, and locating, switching and clearing both kinds of highlights.

| Host check | Result |
| :--- | :--- |
| `cargo fmt --all --check`, Clippy (`-D warnings`) and `pnpm typecheck` | All passed |
| `cargo test --workspace` | 59 suites, 569 passed |
| `pnpm test:unit` | 39 files, 496 passed |
| Full Playwright suite (Mock) | 108 passed, 4 skipped |
| Full Playwright suite (Rust core over HTTP) | 106 passed, 6 skipped (all Mock-only tests; dedicated `SIMCITY_SAVE_DIR` set) |
| Playwright advisor suite | 4 passed, 0 skipped in each mode (Mock and Rust core over HTTP) |
| `pnpm check:full` | Passed; regenerating `generated.ts` produced no diff |

Run just the advisor suite in Mock mode with the following command.

```bash
pnpm exec playwright test tests/e2e/specs/v00110-advisor.spec.ts
```

### 0.0.12.0 verification

| Host check | Result |
| :--- | :--- |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm typecheck` | All passed |
| `cargo test --workspace` | 602 passed across 61 suites, 0 failed |
| Vitest (`pnpm test:unit`) | 521 passed across 41 files, 0 failed |
| Full Playwright suite (Mock) | 111 passed, 4 skipped (including all 3 0.0.12.0 tests: 1 in [council card](tests/e2e/specs/v00120-council-card.spec.ts) and 2 in [proposals and citizen opinion](tests/e2e/specs/v00120-proposals.spec.ts)) |
| Playwright 0.0.12.0 suite (Rust core over HTTP) | All 4 passed, covering citizen opinion, voting and duplicate vote rejection, discarding pending proposals on load and restoring active policies (dedicated `SIMCITY_SAVE_DIR` set) |
| `pnpm check:full` | Passed (gates 1–11 and F1–F4 green; regenerating `generated.ts` produced no diff) |

Run just the proposals and citizen opinion suite in Mock mode with the following command.

```bash
pnpm exec playwright test tests/e2e/specs/v00120-proposals.spec.ts
```

### Verification results for 0.0.13.0

| Host check | Result |
| :--- | :--- |
| Rust formatting, Clippy and TypeScript type checks | All passed (`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `pnpm typecheck`) |
| `cargo test --workspace` | 651 passed across 63 suites, 0 failed |
| Vitest (`pnpm test:unit`) | 579 passed across 44 files, 0 failed |
| Full Playwright suite (Mock) | 113 passed, 4 skipped |
| [Model gateway and advisor suite](tests/e2e/specs/v00130-ai-gateway.spec.ts) (Mock) | 2 passed |
| Model gateway and advisor suite (Rust core over HTTP) | 6 passed, covering key redaction after saving, connection test usage counts, key removal, model summaries, HTTP 401 and 429, dropped connections, non-JSON responses, timeouts, epoch isolation when switching cities with and without a pending question, and per-city token exhaustion |
| `pnpm check:full` | Passed (steps 1–11 and F1–F4 all green, zero matches in the full key scan, no diff after regenerating `generated.ts`) |

### Verification for 0.0.14.0

| Host check | Result |
| :--- | :--- |
| `cargo test --workspace` | 63 suites, 729 passed |
| Vitest (`pnpm test:unit`) | 46 files, 604 passed |
| Mock E2E | 119 passed, 9 skipped |
| Rust core E2E | 124 passed, 9 skipped, 1 failed. The failure is the existing `v00110-advisor.spec.ts:240` invokeCount assertion |
| `pnpm check` | Passed at the full tier |

### Browser verification with the Rust core

Playwright uses `MockSimBridge` by default and skips tests that require the Rust core. To test against the Rust core, set `SIMCITY_SAVE_DIR` to **the same dedicated test directory** in both terminals. The lobby suite clears saves and resets the city before and after each test. Without this variable, the Rust core run skips `v0080-lobby-maps` and the tests in `v0060-save-load` and `v0070-multi-slot` that require empty slots or damaged files.

Also set `SIMCITY_AI_DIR` to **the same dedicated AI test directory** in both terminals, separate from the save directory. The gateway suite saves and clears a test key and temporarily changes the city quota before restoring the file. Keep these tests away from your regular game data. The suite runs its own local model server, so you can leave personal credentials out of the setup.

Run `pnpm dev:browser` in the first terminal. Wait for the simulation service on port 8787 and Vite on port 1420, then run the following in the second terminal. If you change the kernel port, set the same `SIMCITY_HTTP_PORT` in both terminals.

```bash
SIMCITY_BROWSER_HTTP=1 pnpm exec playwright test \
  tests/e2e/specs/browser-http.spec.ts \
  tests/e2e/specs/v0050-environment.spec.ts \
  tests/e2e/specs/v0060-save-load.spec.ts \
  tests/e2e/specs/v0070-multi-slot.spec.ts \
  tests/e2e/specs/v0080-lobby-maps.spec.ts \
  tests/e2e/specs/v0090-heatmap-alerts.spec.ts \
  tests/e2e/specs/v0091-starter-checklist.spec.ts \
  tests/e2e/specs/v00100-milestones-ai.spec.ts \
  tests/e2e/specs/v00110-advisor.spec.ts \
  tests/e2e/specs/v00120-proposals.spec.ts \
  tests/e2e/specs/v00130-ai-gateway.spec.ts
```

Use a dedicated test instance. The environment, heatmaps and alerts, starter checklist, population milestones and AI buildings, AI city advisor, and council proposals and citizen opinion suites reset the local service's city before and after each test. The council save/load tests also write to and clear `slot-1`. The [browser acceptance guide](docs/browser-acceptance.md) covers port settings and manual playtesting.

## Contributing

Issues and pull requests are welcome. Read the acceptance criteria in the [roadmap](docs/roadmap.md) and review [project decisions](docs/decisions.md) first. Document any change to a settled decision before implementing it. Work on your own branch, keep `pnpm check` green and never commit secrets, tokens, personal email addresses or absolute local paths.

## License

[MIT](LICENSE) © lyinet
