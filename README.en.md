<p align="center">
  <img src="assets/banner.svg" alt="Gecheng isometric pixel-city banner" width="100%">
</p>

<p align="center">
  <a href="https://github.com/lyinet/gecheng/blob/main/LICENSE"><img alt="License MIT" src="https://img.shields.io/badge/license-MIT-green.svg"></a>
  <a href="docs/roadmap.md"><img alt="Version 0.0.0.1" src="https://img.shields.io/badge/version-0.0.0.1-blue.svg"></a>
  <img alt="Platform macOS arm64" src="https://img.shields.io/badge/platform-macOS%20arm64-lightgrey.svg">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB.svg">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-1.100.1-dea584.svg">
  <img alt="Three.js" src="https://img.shields.io/badge/Three.js-rendering-black.svg">
  <img alt="Status in development" src="https://img.shields.io/badge/status-in%20development-orange.svg">
</p>

<p align="center"><a href="README.md">简体中文</a> ｜ <strong>English</strong></p>

# GECHENG

A lightweight city-builder strategy game for macOS: lay roads, zone residential, commercial and industrial districts, build power plants and water towers, watch buildings rise and residents move in — then balance taxes, upkeep, pollution and citizen happiness every month. Grow big enough and you can build a power-hungry compute center and an AI automated factory that takes industrial jobs away.

> **Core loop in one line**: lay roads → zone → connect water and power → residents move in and work → taxes settle at month end → adjust with heatmaps and citizen buzz, repeat until you unlock the AI-computing city.

> ⚠️ In development — no installer released yet. Current version `0.0.0.1` (first release) is underway: a 64×64 map, click to lay one road tile, live treasury deductions and a version readout in the top bar. No payments, no telemetry, fully playable offline without an AI key (online AI is planned).

## Features

“Planned” means frozen in the roadmap but not yet shipped. No mock screenshots — real ones land with the first playable build.

| Feature | Description | Status |
| :--- | :--- | :--- |
| Core loop | R/C/I zoning growth, residents moving in, taxes by simulated tick, monthly budget table | Planned (0.0.0.2–0.0.0.4) |
| Water & power networks | Roads carry water; plants feed buildings via roads and power lines; overload sheds load in a fixed order (homes last) | Planned |
| City finance | Category tax rates, power/water budgets, deficit warnings, bankruptcy rescue | Planned |
| Environment & happiness | Pollution and land-value decay, pocket parks, 5-dimensional satisfaction, upgrades and abandonment | Planned |
| Heatmaps & alerts | Four heatmaps; one click flies the camera to the problem tile | Planned |
| AI computing city | Population milestones unlock a compute center (rich but power-hungry) and an AI factory (rich, but takes industrial jobs); citizens buzz, council proposes | Planned |
| AI advisor | Reads your city's ledger and suggests — never acts without your confirmation; local rules first, LLM later (the model picks templates and writes copy, it **never decides numbers**) | Planned |
| Saves | Multiple slots, autosave, corrupt-save rollback; schema versioning and migrations from day one | Planned |
| Light & offline | Installer target under 25 MB, zero telemetry, zero remote services, fully playable offline | Design principle (from the first build) |
| Procedural art | Fixed isometric orthographic camera; all 16 building types generated in code, no bought assets | Design principle (from the first build) |

## Roadmap at a glance

Full per-version acceptance criteria: [`docs/roadmap.md`](docs/roadmap.md). 23 versions, 37 P0 items:

| Phase | Versions | What's playable |
| :--- | :--- | :--- |
| Core loop | 0.0.0.1–0.0.0.4 ✅ in progress | Roads, homes filling up, first monthly taxes — loop closed |
| Subsystems | 0.0.1.0–0.0.10.0 | Commerce/industry, water & power, finance, pollution & happiness, saves, heatmaps, both AI buildings |
| AI, local rules | 0.0.11.0–0.0.12.0 | AI advisor, citizen buzz and council proposals (local templates) |
| LLMs on | 0.0.13.0–0.0.13.1 | Model settings page; advisor/copy via any OpenAI-compatible endpoint, silent local fallback |
| Polish & playtest prep | 0.0.14.0–0.0.14.2 | Local playtest stats, diagnostic exports, balance tuning, look & feel |
| MVP test release | 0.1.0.0 | All gates green; macOS arm64 installer to seed testers |

## Tech stack & architecture

| Layer | Choice |
| :--- | :--- |
| Desktop shell | Tauri 2 (macOS arm64; one-command local gates, manual distribution, no remote CI) |
| Simulation core | Rust `sim-core`: zero-IO deterministic sim (fixed timestep, hash-checkable replays) |
| AI gateway | Rust `ai-gateway`: single-flight, quotas, strict parsing, silent local fallback |
| Rendering & UI | Three.js isometric orthographic rendering (instanced meshes) + React HUD, IPC only via Bridge |
| Types | Rust `sim-protocol` exports a single `generated.ts` via ts-rs, committed to the repo |
| Toolchain | Rust (pinned by `rust-toolchain.toml`), TypeScript, pnpm workspace, Vite (port 1420) |

```mermaid
flowchart LR
    P["Player input"] --> HUD["React HUD + Three.js<br/>isometric rendering"]
    HUD --> BR["SimBridge / AiBridge<br/>(only invoke entry)"]
    BR --> IPC["Tauri IPC"]
    IPC --> LOOP["Simulation thread<br/>(single writer, fixed step)"]
    LOOP --> CORE["sim-core<br/>deterministic kernel"]
    CORE -.->|"snapshots, 100 ms batch"| IPC
    IPC -.->|"Channel frames"| BR
    LOOP --> SAVE["SaveRepository<br/>atomic saves"]
    HUD -.-> AIGW["ai-gateway<br/>advisor / proposal copy"]
    AIGW -.->|"optional HTTPS"| LLM["Player-configured LLM"]
    AIGW -.->|"fallback"| LOCAL["Local template rules"]
```

Details: [`docs/tech-architecture.md`](docs/tech-architecture.md) · rules: [`docs/sim-rules.md`](docs/sim-rules.md) · overview: [`docs/final-plan.md`](docs/final-plan.md).

## Versioning (four segments, A.B.C.D)

- **First release** `0.0.0.1`; **patch** bumps D (`0.0.0.3 → 0.0.0.4`); **minor** bumps C and zeroes the rest (`0.0.0.4 → 0.0.1.0`); **major** bumps B and zeroes the rest (`0.0.14.2 → 0.1.0.0`); A changes only at a formal release.
- The single source of truth is the root `VERSION` file. Cargo/npm/Tauri only accept three segments, mapped as `A.B.(C×1000+D)` (validated C≤64, D≤999); UI and logs show four segments; git tags are `v<A.B.C.D>` (e.g. `v0.0.1.0` ↔ `0.0.1000`).
- Every version ships one iteration note (`docs/iterations/v<version>.md`) and one macOS arm64 installer; `pnpm check` tightens automatically by tier: base (patch) → full (minor) → release (major).

## Build from source

```bash
git clone https://github.com/lyinet/gecheng.git
cd gecheng
pnpm install          # install all workspace dependencies
pnpm dev              # local dev: Vite + Tauri desktop window
pnpm check            # one-command local gate, tier auto-selected, fail-fast
pnpm package:build    # build the macOS arm64 installer (runs tauri build --target aarch64-apple-darwin)
```

You need the Rust toolchain pinned in `rust-toolchain.toml` (currently `1.100.1`), `pnpm` 10 and Node.js; the gate verifies version consistency and toolchain first and fails fast otherwise. Test installers use free ad-hoc signing without notarization — see the playtest notes bundled with the first build.

## Contributing

Issues and PRs welcome. Read the acceptance criteria in [`docs/roadmap.md`](docs/roadmap.md) and [`docs/decisions.md`](docs/decisions.md) first: to change a frozen decision, add a decision row, then land it with a version. Work on your own branch (e.g. `dev/<version>-<role>`), keep `pnpm check` green, and never commit secrets, tokens, personal emails or absolute local paths.

## License

[MIT](LICENSE) © lyinet
