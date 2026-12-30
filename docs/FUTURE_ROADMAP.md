# Future Roadmap

This file is intentionally non-binding for the PoC.

## Framework coverage after NestJS

The opt-in 0.1.2 catalog records top-level TS/TSX declarations, Next.js file conventions and selected Rails routes, controller methods and association declarations. See the [supported forms](../README.md). Runtime resolution, Rails resource expansion, engines, concerns and custom inflections remain open. The dependency graph still reports a coverage gap for Rails routes. No project Ruby executes.

Future targets include JavaScript, React, Express, Fastify, Python, FastAPI, Go, and Rust.

## v0.1 — System Canvas
- Repository analysis
- Architecture visualization
- Dependency inspection
- Context export

## v0.2 — Change Canvas
- Git path input and bounded incoming traversal are available. `cycle-diff` compares recorded and current cyclic member sets. General base/head graph comparison remains open.
- Symbol-level diff
- Architecture change visualization
- Blast radius

## v0.3 — Failure Canvas
- GitHub Actions
- Test failures
- Stack traces
- Failure-path visualization
- Context export for user's LLM

## v0.4 — Health Canvas
- Duplicate logic
- Near-duplicate logic
- Circular dependencies
- High coupling
- Large classes
- Excessive fan-in / fan-out
- Change coupling

## v0.5 — Agent Integration
- Local MCP server and optional prompt prefetch (available for current static coverage)
- Query graph from coding agents
- Retrieve scoped context
- No bundled LLM required

## v1+
- Runtime tracing
- OpenTelemetry
- Sentry integration
- Cross-repository analysis
- Non-engineer product lens
- Visual architecture editing
- Expected architecture vs actual implementation

The v0.1 boundary is the [versioned snapshot contract](DATA_MODEL.md). Later change views must not assume its IDs survive moves/refactors or introduce silent version migration. Health analysis is optional after the required PoC, as tracked separately by #29.
