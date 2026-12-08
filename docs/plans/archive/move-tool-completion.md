# Move Tool completion

Both phases passed `cargo xtask ci`. The live Painter smoke test covered group opacity, rollback when switching documents, and EN/VI toolbar screenshots. Shell tests exercised pointer gestures and Free Transform handles.

## Phase 1 — Drag lifecycle and hit testing

Restore the original document on cancel, discard zero-distance moves, respect effective visibility and mask targeting, and keep the Move overlay synchronized with canvas previews.

DoD: Regression tests and `cargo xtask ci` pass.

## Phase 2 — Canvas interactions and arrangement

Complete transform controls, layer marquee, alignment and distribution. Keep floating selections editable and expose arrangement actions through the menu and command registry.

DoD: Headless and shell regression tests, EN/VI visual checks, and `cargo xtask ci` pass.
