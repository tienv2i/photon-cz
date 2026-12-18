# Plan: CLI & MCP Parity Polish

> **Status**: Planned (backlog).
> **Baseline**: 517 registered commands (`0` missing `label`/`summary`, `267/517` currently with bare `{"type": "object"}` `params_schema`).

## Wave 1 — CLI Ergonomics & MCP Search / Sandbox

1. **CLI flags (`apps/photon-painter-cli/src/lib.rs`)**:
   - Enable `--version` / `-V` via `#[command(version)]`.
   - Add `commands --query <kw>` and `--names-only` filters (works both standalone and with `--attach`).
   - Add optional `convert <in> <out>` (or `export`) convenience wrapper over `painter.doc.open` + `painter.doc.export`.
2. **MCP `search` & Sandbox (`crates/mcp/src/`)**:
   - Upgrade `tool_search` to support multi-term matching (AND across whitespace-separated tokens), `prefix`, and `enabled_only: bool`, ranking `id` matches ahead of `summary`.
   - Expose configurable `SandboxLimits` overrides on `photon-painter-cli mcp` (`--max-commands`, `--max-operations`) and document defaults (`256` / `50_000`).

**DoD**: Unit tests in `photon-painter-cli` and `photon-painter-mcp`; `cargo xtask ci` green; 1 atomic commit.

---

## Wave 2 — `params_schema` Completion & Guard

1. **High-traffic parameterized commands**: Fill explicit `properties` (types, `enum`, bounds, `required`) and strict `InvalidParams` validation for:
   - `painter.doc.*` (starting with `painter.doc.new`, `open`, `save`, etc.)
   - `painter.tool.*` (`outlineFill`, etc.) and `painter.stroke.*`
   - `painter.layer.*`, `painter.select.*`, `painter.edit.*`, `painter.text.*`
   - `painter.ai.*` (9 commands)
   - `painter.adjust.*` (19) and `painter.filter.*` (48) — split into sub-waves if large.
2. **Regression guard**: Add a unit test listing the allowlist of intentionally zero-arg commands (`painter.dialog.*`, `undo`/`redo`, etc.) so new parameterized commands cannot slip in with bare `{"type": "object"}` schemas.

**DoD**: Schema coverage tracked cleanly; `cargo xtask ci` green; 1 atomic commit per sub-wave.

---

## Wave 3 — MCP Image Screenshot & Stub Cleanup

1. **MCP `screenshot` tool (`crates/mcp/src/protocol.rs`)**:
   - When attached to a live GUI backend (`RemoteTcpBackend`), allow returning a captured PNG directly as an MCP `image` content block (`mimeType: "image/png"`, base64) or optional output path, returning a clear error in standalone headless mode.
2. **Stub cleanup**:
   - Remove or isolate `painter.menu.placeholder` and replace `painter.menu.saveStub` with a clean `L6` shortcut/menu dispatch to `painter.doc.save` (or Save As dialog when untitled) so no dead stubs leak into CLI/MCP listings.

**DoD**: Integration test for MCP `screenshot` error in headless mode and protocol JSON shape; `cargo xtask ci` green; 1 atomic commit.
