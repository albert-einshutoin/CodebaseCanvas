# Future Roadmap

This file is intentionally non-binding for the PoC.

## Framework coverage after NestJS

Planned targets include TypeScript and JavaScript, React and Next.js, Express and Fastify, **Ruby on Rails**, Python and FastAPI, Go, and Rust. Expand only after measuring accuracy and usefulness on unfamiliar NestJS projects.

For Rails, start with literal HTTP routes in `config/routes.rb` and unambiguous controller action declarations. Require source locations for both ends. Track resource expansion, namespaces, engines, concerns and Active Record separately. Dynamic dispatch, conditional routing and unverified autoloading stay unknown. Do not boot the application or evaluate project Ruby.

Currently the analyzer reports `unsupported_rails_routes` when it encounters a conventional `config/routes.rb` file. This records a coverage gap. No Rails routes or actions are inferred. Absence of this notice cannot exclude a Rails component.

## v0.1 — System Canvas
- Repository analysis
- Architecture visualization
- Dependency inspection
- Context export

## v0.2 — Change Canvas
- Git base/head comparison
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
